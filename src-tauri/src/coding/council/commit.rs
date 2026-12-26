//! Council accept → ledger-based source commit: freeze applied changes into a stable batch,
//! path-limited Git commit, strict verification, then finalize (+100 once). Triggered when the
//! agreed plan has `commit: true` after a successful verify — there is no world Commit portal.

use crate::coding::{
    check_workspace, load_walk_and_repo, reconcile_walk, repin_to_current_head_locked,
    sync_head_if_clean,
};
use crate::error::{AppError, AppResult};
use crate::git;
use crate::persistence::CodeCommitBatchRow;
use crate::state::{now_rfc3339, AppState};
use crate::world::COMMIT_REWARD;
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteActionResult {
    pub success: bool,
    pub commit_hash: Option<String>,
    pub message: String,
    pub score: Option<i64>,
    pub pending_count: Option<i64>,
}

pub const COMMIT_MESSAGE: &str = "onlyvibe: apply proposed code changes";

/// Test-only crash simulation points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitFault {
    /// Batch frozen and marked `committing`; Git never ran.
    BeforeGit,
    /// Git committed, but the DB was never finalized (lost response / crash).
    AfterGit,
}

pub fn trailer_for(batch_id: &str) -> String {
    format!("OnlyVibe-Batch: {batch_id}")
}

fn result(
    success: bool,
    hash: Option<String>,
    message: impl Into<String>,
    score: Option<i64>,
    pending: Option<i64>,
) -> ExecuteActionResult {
    ExecuteActionResult {
        success,
        commit_hash: hash,
        message: message.into(),
        score,
        pending_count: pending,
    }
}

fn current_counts(state: &AppState, walk_id: &str) -> AppResult<(i64, i64)> {
    let db = state.db.lock();
    let walk = db
        .get_walk(walk_id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
    Ok((walk.score, db.pending_coding_applications(walk_id)?))
}

/// Tell the player why the queue is waiting on a commit. The HUD offers Retry for this status.
fn note_commit_waiting(state: &AppState, walk_id: &str, message: &str) -> AppResult<()> {
    let reason: String = message.trim().chars().take(400).collect();
    state.db.lock().set_recovery_status(
        walk_id,
        Some(&format!("Commit waiting for retry: {reason}")),
    )
}

/// Settle a commit that failed earlier so the queue can continue: retry it, or accept what the
/// user did about it in Git. Returns `None` when no commit is open.
pub fn settle_open_batch(
    state: &AppState,
    session_id: &str,
) -> AppResult<Option<ExecuteActionResult>> {
    let (walk, repo) = load_walk_and_repo(state, session_id)?;
    state.with_repo_lock(&repo.path, || {
        let open = state.db.lock().open_commit_batches(session_id)?;
        if walk.coding_paused || open.is_empty() {
            return Ok(None);
        }
        let outcome = if git::status_entries(Path::new(&repo.path))?.is_empty() {
            // Nothing left to commit: the edits were committed or thrown away by hand, or our own
            // commit landed right before a crash.
            let settled = repin_to_current_head_locked(state, session_id);
            let (score, pending) = current_counts(state, session_id)?;
            let message = match &settled {
                Ok(_) => "The pending commit was already settled in Git".to_string(),
                Err(e) => e.to_string(),
            };
            result(settled.is_ok(), None, message, Some(score), Some(pending))
        } else {
            commit_pending_under_lock(state, session_id, &repo.path, &repo.id)?
        };
        if !outcome.success {
            note_commit_waiting(state, session_id, &outcome.message)?;
        }
        let _ = state
            .db
            .lock()
            .board_post(session_id, "system", "commit", &outcome.message);
        Ok(Some(outcome))
    })
}

/// Commit the applied ledger. Caller must already hold the repo lock (e.g. from apply).
pub fn commit_pending_under_lock(
    state: &AppState,
    session_id: &str,
    repo_path: &str,
    repo_id: &str,
) -> AppResult<ExecuteActionResult> {
    commit_locked(state, session_id, repo_path, repo_id, None)
}

fn commit_locked(
    state: &AppState,
    session_id: &str,
    repo_path: &str,
    repo_id: &str,
    fault: Option<CommitFault>,
) -> AppResult<ExecuteActionResult> {
    let reply =
        |success: bool, hash: Option<String>, message: String| -> AppResult<ExecuteActionResult> {
            let (score, pending) = current_counts(state, session_id)?;
            Ok(result(success, hash, message, Some(score), Some(pending)))
        };

    // 1. Recover unfinished journals / batches first.
    if let Some(msg) = reconcile_walk(state, session_id)? {
        return reply(false, None, msg);
    }
    let walk = {
        let db = state.db.lock();
        db.get_walk(session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?
    };
    if !walk.consent_commit {
        return reply(false, None, "This walk is not authorized to commit".into());
    }
    if let Err(e) = sync_head_if_clean(state, &walk) {
        return reply(false, None, e.to_string());
    }
    let (walk, ledger, locks, open) = {
        let db = state.db.lock();
        let walk = db
            .get_walk(session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
        (
            walk,
            db.applied_ledger(session_id)?,
            db.board_active_lock_paths(session_id)?,
            db.open_commit_batches(session_id)?,
        )
    };
    if ledger.is_empty() && open.is_empty() {
        return reply(false, None, "No applied changes to commit".into());
    }

    // 2. Revalidate checkout, index, ownership, and final content hashes.
    let check = match check_workspace(repo_path, &walk, &ledger, &locks) {
        Ok(c) => c,
        Err(e) => return reply(false, None, e.to_string()),
    };

    // 3. Resume the same frozen batch, or freeze a new one.
    let batch = if let Some(existing) = open.into_iter().next() {
        let same_paths = check.dirty_paths
            == existing
                .expected_paths
                .iter()
                .cloned()
                .collect::<HashSet<_>>();
        let same_hashes = existing
            .expected_hashes
            .iter()
            .all(|(p, h)| ledger.get(p) == Some(h));
        if !same_paths || !same_hashes {
            let msg =
                "Pending commit no longer matches the working tree; resolve manually".to_string();
            block_batch(state, &existing, &msg)?;
            return reply(false, None, msg);
        }
        existing
    } else {
        if check.dirty_paths.is_empty() {
            {
                let db = state.db.lock();
                db.resolve_net_zero_applications(session_id, &now_rfc3339())?;
            }
            return reply(
                false,
                None,
                "Applied edits cancelled out; nothing to commit".into(),
            );
        }
        let db = state.db.lock();
        db.freeze_commit_batch(
            session_id,
            repo_id,
            &check.head,
            &check.branch_ref,
            None,
            &check.dirty_paths,
            &now_rfc3339(),
        )?
    };

    // 4. Mark committing (persisted before Git runs).
    {
        let db = state.db.lock();
        db.set_commit_batch_state(&batch.id, "committing", None, &now_rfc3339())?;
    }
    if fault == Some(CommitFault::BeforeGit) {
        return Err(AppError::msg("injected fault before git"));
    }

    // 5. Path-limited commit of exactly the frozen paths.
    let root = Path::new(repo_path);
    let committed = git::commit_owned_paths(
        root,
        COMMIT_MESSAGE,
        &trailer_for(&batch.id),
        &batch.expected_paths,
    );
    if fault == Some(CommitFault::AfterGit) {
        return Err(AppError::msg("injected fault after git"));
    }
    let hash = match committed {
        Ok(h) => h,
        Err(e) => {
            // A commit may have succeeded despite the error (lost response, hook output).
            match git::head_commit(root) {
                Ok(head) if head != batch.expected_parent => head,
                _ => {
                    {
                        let db = state.db.lock();
                        db.set_commit_batch_state(
                            &batch.id,
                            "frozen",
                            Some(&e.to_string()),
                            &now_rfc3339(),
                        )?;
                    }
                    let message = format!("Git commit failed: {e}");
                    note_commit_waiting(state, session_id, &message)?;
                    return reply(false, None, message);
                }
            }
        }
    };

    // 6. Verify strictly, then finalize once.
    match verify_batch_commit(root, &batch, &hash) {
        Ok(()) => {
            let finalized = {
                let db = state.db.lock();
                db.finalize_commit_batch(&batch.id, &hash, COMMIT_REWARD, &now_rfc3339())?
            };
            Ok(result(
                true,
                Some(hash),
                "Committed applied source changes",
                Some(finalized.score),
                Some(finalized.pending_count),
            ))
        }
        Err(e) => {
            let msg = format!("Commit verification failed: {e}");
            block_batch(state, &batch, &msg)?;
            reply(false, Some(hash), msg)
        }
    }
}

fn block_batch(state: &AppState, batch: &CodeCommitBatchRow, message: &str) -> AppResult<()> {
    let db = state.db.lock();
    db.set_commit_batch_state(&batch.id, "blocked", Some(message), &now_rfc3339())?;
    db.set_recovery_status(&batch.walk_id, Some(message))?;
    if let Some(action) = &batch.action_id {
        let _ = db.reset_action_available(action);
    }
    Ok(())
}

/// HEAD is exactly `hash` on the pinned ref; one parent == expected; exact paths and blob
/// contents; exact batch trailer; clean index and worktree.
pub fn verify_batch_commit(root: &Path, batch: &CodeCommitBatchRow, hash: &str) -> AppResult<()> {
    if git::head_ref(root)? != batch.expected_ref {
        return Err(AppError::ActionFailed(
            "pinned branch is not checked out".into(),
        ));
    }
    if git::head_commit(root)? != hash {
        return Err(AppError::ActionFailed(
            "HEAD is not the expected commit".into(),
        ));
    }
    git::verify_source_commit(
        root,
        hash,
        &batch.expected_parent,
        &batch.expected_paths,
        &batch.expected_hashes,
    )?;
    let message = git::commit_message(root, hash)?;
    let last = message
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if last != trailer_for(&batch.id) {
        return Err(AppError::ActionFailed(
            "commit is missing the batch trailer".into(),
        ));
    }
    if !git::status_entries(root)?.is_empty() {
        return Err(AppError::ActionFailed(
            "working tree or index is not clean after the commit".into(),
        ));
    }
    Ok(())
}

/// Reconcile open commit batches. Caller holds the repo lock.
/// * HEAD == expected parent: not committed; keep the same batch for retry on reentry.
/// * HEAD is a verified exact successor: finalize once.
/// * otherwise: block, preserving the journal.
pub fn reconcile_batches(state: &AppState, walk_id: &str) -> AppResult<Option<String>> {
    let (_walk, repo) = load_walk_and_repo(state, walk_id)?;
    let batches = {
        let db = state.db.lock();
        db.open_commit_batches(walk_id)?
    };
    let root = Path::new(&repo.path);
    for batch in batches {
        let observed = git::head_ref(root).and_then(|r| git::head_commit(root).map(|h| (r, h)));
        let (head_ref, head) = match observed {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("Commit recovery blocked: {e}");
                block_batch(state, &batch, &msg)?;
                return Ok(Some(msg));
            }
        };
        if head_ref != batch.expected_ref {
            let msg = "Commit recovery blocked: the pinned branch is not checked out".to_string();
            block_batch(state, &batch, &msg)?;
            return Ok(Some(msg));
        }
        if head == batch.expected_parent {
            let db = state.db.lock();
            if batch.state != "frozen" {
                db.set_commit_batch_state(&batch.id, "frozen", None, &now_rfc3339())?;
            }
            if let Some(action) = &batch.action_id {
                let _ = db.reset_action_available(action);
            }
            continue;
        }
        match verify_batch_commit(root, &batch, &head) {
            Ok(()) => {
                let db = state.db.lock();
                db.finalize_commit_batch(&batch.id, &head, COMMIT_REWARD, &now_rfc3339())?;
            }
            Err(e) => {
                let msg = format!(
                    "Commit recovery blocked: unexpected history on the branch ({e}). Nothing was reset."
                );
                block_batch(state, &batch, &msg)?;
                return Ok(Some(msg));
            }
        }
    }
    Ok(None)
}
