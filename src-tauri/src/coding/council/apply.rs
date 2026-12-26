//! Collect a recommendation: enqueue → deliberate → agents implement/verify → ledger → optional commit.
//!
//! Walking into an idea always queues it. Up to [`MAX_COUNCILS`] jobs run at once; the rest wait
//! in `queued` until a slot frees.

use super::commit;
use super::{deliberate, MAX_COUNCILS};
use crate::coding::agents::implement;
use crate::coding::agents::recommender;
use crate::coding::agents::verify::{self, VerifyResult};
use crate::coding::context;
use crate::coding::recovery::save_accepted_files;
use crate::coding::{check_workspace, load_walk_and_repo, reconcile_walk, sync_head_if_clean};
use crate::error::{AppError, AppResult};
use crate::persistence::{BoardTask, Database};
use crate::state::{now_rfc3339, AppState};
use serde::Serialize;
use std::collections::HashSet;

/// Bounded verify-failure note stored as `verify_fail:{proposal_id}` for walk memory.
const VERIFY_FAIL_FACT_MAX: usize = 400;
/// Feedback passed into the single automatic implement retry.
const VERIFY_RETRY_FEEDBACK_MAX: usize = 1_500;
/// Walk-level hint so the next recommender batch prefers adjacent work.
pub(crate) const ADJACENT_HINT_FACT: &str = "adjacent_hint";
/// Walk-level follow-up after a permanent verify fail (recommender signal).
pub(crate) const FOLLOW_UP_FACT: &str = "follow_up";

fn bound_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let t: String = s.chars().take(max).collect();
    format!("{t}…")
}

fn verify_fail_key(proposal_id: &str) -> String {
    format!("verify_fail:{proposal_id}")
}

fn verify_error_summary(verified: &VerifyResult) -> String {
    let mut s = verified.summary.clone();
    if !verified.detail.trim().is_empty() {
        let tail = bound_chars(verified.detail.trim(), 280);
        s = format!("{s} | {tail}");
    }
    bound_chars(&s, VERIFY_FAIL_FACT_MAX)
}

fn retry_feedback(verified: &VerifyResult) -> String {
    let mut s = verified.summary.clone();
    if !verified.detail.trim().is_empty() {
        s.push('\n');
        s.push_str(verified.detail.trim());
    }
    bound_chars(&s, VERIFY_RETRY_FEEDBACK_MAX)
}

/// Post + store a verify failure so HUD/board and Fix 4 walk memory can see it.
pub(crate) fn note_verify_failure(
    db: &Database,
    walk_id: &str,
    proposal_id: &str,
    title: &str,
    summary: &str,
) -> AppResult<()> {
    let bounded = bound_chars(summary, VERIFY_FAIL_FACT_MAX);
    db.board_set_fact(walk_id, &verify_fail_key(proposal_id), &bounded, "verifier")?;
    db.board_post(
        walk_id,
        "verifier",
        "verify",
        &format!("Verify failed for “{title}”: {bounded}"),
    )?;
    Ok(())
}

/// After a permanent verify fail: leave a recommender follow-up signal (title + short reason).
pub(crate) fn note_verify_follow_up(
    db: &Database,
    walk_id: &str,
    title: &str,
    summary: &str,
) -> AppResult<()> {
    let bounded = bound_chars(summary, VERIFY_FAIL_FACT_MAX);
    let value = bound_chars(
        &format!("Fix verify for “{title}”: {bounded}"),
        VERIFY_FAIL_FACT_MAX,
    );
    db.board_set_fact(walk_id, FOLLOW_UP_FACT, &value, "verifier")?;
    db.board_post(
        walk_id,
        "system",
        "recommend",
        &format!("Follow-up needed after verify fail: {value}"),
    )?;
    Ok(())
}

/// Bias the next recommender batch toward work adjacent to a successful apply.
pub(crate) fn note_adjacent_success(
    db: &Database,
    walk_id: &str,
    title: &str,
    paths: &[String],
) -> AppResult<()> {
    let path_label = if paths.is_empty() {
        "(no paths)".to_string()
    } else {
        paths.iter().take(8).cloned().collect::<Vec<_>>().join(", ")
    };
    let value = bound_chars(
        &format!("{title}\npaths: {path_label}"),
        VERIFY_FAIL_FACT_MAX,
    );
    db.board_set_fact(walk_id, ADJACENT_HINT_FACT, &value, "system")?;
    let _ = db.board_clear_fact(walk_id, FOLLOW_UP_FACT);
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub success: bool,
    pub applied: bool,
    pub already_applied: bool,
    /// True when the idea was accepted onto the agent queue (may still be waiting for a slot).
    pub queued: bool,
    pub message: String,
    pub object_id: String,
    pub proposal_id: Option<String>,
    pub title: Option<String>,
    pub points_awarded: i64,
    pub score: Option<i64>,
    pub pending_count: Option<i64>,
    pub workspace_revision: Option<i64>,
    pub commit_hash: Option<String>,
}

impl ApplyResult {
    fn failure(object_id: &str, message: impl Into<String>) -> Self {
        Self {
            success: false,
            applied: false,
            already_applied: false,
            queued: false,
            message: message.into(),
            object_id: object_id.to_string(),
            proposal_id: None,
            title: None,
            points_awarded: 0,
            score: None,
            pending_count: None,
            workspace_revision: None,
            commit_hash: None,
        }
    }
}

/// Outcome of settling an earlier commit; it belongs to the walk rather than to one idea.
impl From<commit::ExecuteActionResult> for ApplyResult {
    fn from(settled: commit::ExecuteActionResult) -> Self {
        Self {
            success: settled.success,
            score: settled.score,
            pending_count: settled.pending_count,
            commit_hash: settled.commit_hash,
            ..Self::failure("", settled.message)
        }
    }
}

/// Put a ready recommendation on the agent queue (idempotent if already queued).
pub fn enqueue_proposal(
    state: &AppState,
    session_id: &str,
    object_id: &str,
) -> AppResult<ApplyResult> {
    let db = state.db.lock();
    let walk = db
        .get_walk(session_id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
    let proposal = db
        .get_proposal_by_object(object_id)?
        .ok_or_else(|| AppError::NotFound("proposal not found".into()))?;
    if proposal.walk_id != walk.id {
        return Err(AppError::msg("proposal does not belong to this walk"));
    }
    if !walk.consent_upload || !walk.consent_apply {
        return Ok(ApplyResult::failure(
            object_id,
            "This walk is not authorized to apply code changes",
        ));
    }
    if matches!(proposal.status.as_str(), "done" | "applied") {
        let mut r = ApplyResult::failure(object_id, "Already completed");
        r.success = true;
        r.already_applied = true;
        r.proposal_id = Some(proposal.id.clone());
        r.title = Some(proposal.title.clone());
        r.score = Some(walk.score);
        r.pending_count = Some(db.pending_coding_applications(&walk.id)?);
        r.workspace_revision = Some(walk.workspace_revision);
        return Ok(r);
    }
    if proposal.status == "queued"
        || proposal.status == "discussing"
        || proposal.status == "implementing"
    {
        return Ok(ApplyResult {
            success: true,
            applied: false,
            already_applied: false,
            queued: true,
            message: format!("Already queued: {}", proposal.title),
            object_id: object_id.to_string(),
            proposal_id: Some(proposal.id),
            title: Some(proposal.title),
            points_awarded: 0,
            score: Some(walk.score),
            pending_count: None,
            workspace_revision: Some(walk.workspace_revision),
            commit_hash: None,
        });
    }
    if proposal.status != "ready" || proposal.base_revision != walk.workspace_revision {
        let mut receipt = ApplyResult::failure(
            object_id,
            format!(
                "Recommendation is {}; new options are being generated",
                if proposal.status == "ready" {
                    "stale"
                } else {
                    proposal.status.as_str()
                }
            ),
        );
        receipt.workspace_revision = Some(walk.workspace_revision);
        return Ok(receipt);
    }

    db.board_enqueue_collect(&walk.id, &proposal.id)?;
    let _ = db.board_post(
        &walk.id,
        "system",
        "queue",
        &format!("Queued: {}", proposal.title),
    );

    Ok(ApplyResult {
        success: true,
        applied: false,
        already_applied: false,
        queued: true,
        message: format!("Queued for agents: {}", proposal.title),
        object_id: object_id.to_string(),
        proposal_id: Some(proposal.id),
        title: Some(proposal.title),
        points_awarded: 0,
        score: Some(walk.score),
        pending_count: None,
        workspace_revision: Some(walk.workspace_revision),
        commit_hash: None,
    })
}

/// Claim the next queued idea (if under the concurrency cap) and run council → commit.
/// Returns `None` when the queue is empty or all slots are busy.
pub fn process_one_queued(state: &AppState, session_id: &str) -> AppResult<Option<ApplyResult>> {
    let (walk, repo) = load_walk_and_repo(state, session_id)?;
    let task = {
        let db = state.db.lock();
        if walk.coding_paused
            || walk.recovery_status.is_some()
            || !db.open_commit_batches(session_id)?.is_empty()
        {
            return Ok(None);
        }
        db.board_claim_next_queued(&walk.id, "council", MAX_COUNCILS)?
    };
    let Some(task) = task else {
        return Ok(None);
    };
    let proposal = {
        let db = state.db.lock();
        db.get_proposal(&task.proposal_id)?
            .ok_or_else(|| AppError::NotFound("proposal not found".into()))?
    };
    let object_id = proposal.object_id.clone();
    let result = match run_claimed_pipeline(state, &walk.id, &repo.path, &repo.id, &task, &proposal)
    {
        Ok(result) => result,
        Err(error) => {
            let message = error.to_string();
            let db = state.db.lock();
            if db
                .get_proposal(&proposal.id)?
                .is_some_and(|p| p.status != "done")
            {
                db.board_fail_task(&proposal.id, &message)?;
            }
            ApplyResult::failure(&object_id, message)
        }
    };
    Ok(Some(result))
}

/// Settle a commit left open by an earlier failure, then process queued proposals on the
/// background worker and report each completion.
pub fn drain_queue(
    state: &AppState,
    session_id: &str,
    mut on_result: impl FnMut(ApplyResult),
) -> AppResult<()> {
    if let Some(settled) = commit::settle_open_batch(state, session_id)? {
        let settled = ApplyResult::from(settled);
        let succeeded = settled.success;
        on_result(settled);
        if !succeeded {
            return Ok(());
        }
    }
    while let Some(result) = process_one_queued(state, session_id)? {
        if result.queued {
            break;
        }
        let succeeded = result.success;
        on_result(result);
        if !succeeded {
            let (_, repo) = load_walk_and_repo(state, session_id)?;
            let clean = state.with_repo_lock(&repo.path, || {
                let db = state.db.lock();
                let walk = db
                    .get_walk(session_id)?
                    .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
                let ledger = db.applied_ledger(session_id)?;
                let locks = db.board_active_lock_paths(session_id)?;
                drop(db);
                if let Err(error) = check_workspace(&repo.path, &walk, &ledger, &locks) {
                    if walk.recovery_status.is_none() {
                        state.db.lock().set_recovery_status(
                            session_id,
                            Some(&format!(
                                "The queue is waiting for repository recovery. {error}"
                            )),
                        )?;
                    }
                    return Ok(false);
                }
                Ok(true)
            })?;
            if !clean {
                break;
            }
        }
    }
    Ok(())
}

fn run_claimed_pipeline(
    state: &AppState,
    walk_id: &str,
    repo_path: &str,
    repo_id: &str,
    task: &BoardTask,
    proposal: &crate::persistence::CodeProposalRow,
) -> AppResult<ApplyResult> {
    let proposal_id = proposal.id.clone();
    let title = proposal.title.clone();
    let summary = proposal.summary.clone();
    let object_id = proposal.object_id.clone();

    state.with_repo_lock(repo_path, || {
        let fail = |msg: String| {
            let mut r = ApplyResult::failure(&object_id, msg);
            r.proposal_id = Some(proposal_id.clone());
            r.title = Some(title.clone());
            r
        };

        if let Some(msg) = reconcile_walk(state, walk_id)? {
            let db = state.db.lock();
            let _ = db.board_fail_task(&proposal_id, &msg);
            return Ok(fail(msg));
        }

        let walk = {
            let db = state.db.lock();
            db.get_walk(walk_id)?
                .ok_or_else(|| AppError::NotFound("walk not found".into()))?
        };
        if walk.coding_paused {
            let db = state.db.lock();
            db.board_set_task_status(task.id, "queued")?;
            db.set_proposal_status(&proposal_id, "queued", &now_rfc3339())?;
            let mut result = fail("The walk is paused".into());
            result.queued = true;
            return Ok(result);
        }
        let walk = match sync_head_if_clean(state, &walk) {
            Ok(w) => w,
            Err(e) => {
                let db = state.db.lock();
                let _ = db.board_fail_task(&proposal_id, &e.to_string());
                return Ok(fail(e.to_string()));
            }
        };

        let (ledger, locks, open_batches) = {
            let db = state.db.lock();
            (
                db.applied_ledger(walk_id)?,
                db.board_active_lock_paths(walk_id)?,
                db.open_commit_batches(walk_id)?,
            )
        };
        if !open_batches.is_empty() {
            let db = state.db.lock();
            // Put back on queue — commit recovery shouldn't lose the player's collect.
            let _ = db.board_set_task_status(task.id, "queued");
            let _ = db.set_proposal_status(&proposal_id, "queued", &now_rfc3339());
            return Ok(fail(
                "A previous Git commit is still recovering — agents will retry this idea shortly"
                    .into(),
            ));
        }
        if let Err(e) = check_workspace(repo_path, &walk, &ledger, &locks) {
            let db = state.db.lock();
            let _ = db.board_fail_task(&proposal_id, &e.to_string());
            return Ok(fail(e.to_string()));
        }

        // The map keeps growing from this state while the agents edit files.
        let _snapshot = recommender::read_project(state, &walk, repo_path)
            .ok()
            .map(|snapshot| state.share_build_snapshot(walk_id, snapshot));

        let plan = match deliberate(
            state,
            walk_id,
            repo_path,
            &walk.seed,
            &proposal_id,
            &title,
            &summary,
            &proposal.why,
            &proposal.likely_paths,
            &proposal.effort,
        ) {
            Ok(p) => p,
            Err(e) => {
                let db = state.db.lock();
                let _ = db.board_fail_task(&proposal_id, &e.to_string());
                return Ok(fail(format!("Council failed: {e}")));
            }
        };

        let owned = context::with_lockfiles(&plan.paths);
        if let Err(e) = {
            let db = state.db.lock();
            db.board_set_task_status(task.id, "implementing")?;
            db.set_proposal_status(&proposal_id, "implementing", &now_rfc3339())?;
            db.board_lock_paths(walk_id, task.id, &owned)
        } {
            let db = state.db.lock();
            let _ = db.board_fail_task(&proposal_id, &e.to_string());
            return Ok(fail(format!("Could not lock paths: {e}")));
        }

        let allowed: HashSet<String> = owned.into_iter().collect();
        if let Err(e) = save_accepted_files(state, walk_id, repo_path, &allowed, &ledger)
            .and_then(|()| implement::write_changes(repo_path, &walk.seed, &title, &plan, None))
        {
            let err = e.to_string();
            let db = state.db.lock();
            let _ = db.board_release_locks(task.id);
            let _ = db.board_fail_task(&proposal_id, &err);
            if err == "needs_opencode" {
                let _ = db.set_generation_status(walk_id, Some("needs_opencode"));
                return Ok(fail(err));
            }
            return Ok(fail(format!("Implement failed: {err}")));
        }
        {
            let db = state.db.lock();
            let _ = db.board_post(
                walk_id,
                "implementer",
                "build",
                &format!("Wrote changes for: {title}"),
            );
        }

        let mut verified = match verify::run(state, walk_id, repo_path, &plan) {
            Ok(v) => v,
            Err(e) => {
                let db = state.db.lock();
                let _ = note_verify_failure(
                    &db,
                    walk_id,
                    &proposal_id,
                    &title,
                    &e.to_string(),
                );
                let _ = db.board_release_locks(task.id);
                let _ = db.board_fail_task(&proposal_id, &e.to_string());
                return Ok(fail(format!("Verify error: {e}")));
            }
        };

        // At most one automatic retry: feed verify error into implement, then verify again.
        if !verified.ok {
            let summary = verify_error_summary(&verified);
            let feedback = retry_feedback(&verified);
            {
                let db = state.db.lock();
                let _ = note_verify_failure(&db, walk_id, &proposal_id, &title, &summary);
                let _ = db.board_post(
                    walk_id,
                    "implementer",
                    "build",
                    &format!(
                        "Retrying once after verify fail: {}",
                        bound_chars(&summary, 160)
                    ),
                );
            }
            if let Err(e) =
                implement::write_changes(repo_path, &walk.seed, &title, &plan, Some(&feedback))
            {
                let err = e.to_string();
                let db = state.db.lock();
                let _ = note_verify_follow_up(&db, walk_id, &title, &summary);
                let _ = db.board_release_locks(task.id);
                let _ = db.board_fail_task(&proposal_id, &format!("verify retry implement: {err}"));
                return Ok(fail(format!(
                    "Project check failed: {summary}. Retry implement failed: {err}. Working tree left dirty for inspect."
                )));
            }
            {
                let db = state.db.lock();
                let _ = db.board_post(
                    walk_id,
                    "implementer",
                    "build",
                    &format!("Rewrote changes for: {title} (verify retry)"),
                );
            }
            verified = match verify::run(state, walk_id, repo_path, &plan) {
                Ok(v) => v,
                Err(e) => {
                    let db = state.db.lock();
                    let _ = note_verify_failure(
                        &db,
                        walk_id,
                        &proposal_id,
                        &title,
                        &e.to_string(),
                    );
                    let _ = note_verify_follow_up(&db, walk_id, &title, &summary);
                    let _ = db.board_release_locks(task.id);
                    let _ = db.board_fail_task(&proposal_id, &e.to_string());
                    return Ok(fail(format!("Verify error after retry: {e}")));
                }
            };
            if !verified.ok {
                let summary = verify_error_summary(&verified);
                let db = state.db.lock();
                let _ = note_verify_failure(&db, walk_id, &proposal_id, &title, &summary);
                let _ = note_verify_follow_up(&db, walk_id, &title, &summary);
                let _ = db.board_release_locks(task.id);
                let _ = db.board_fail_task(&proposal_id, &summary);
                return Ok(fail(format!(
                    "Project check failed after retry: {summary}. Agents left the working tree dirty for you to inspect."
                )));
            }
        }

        // Clear first-attempt verify_fail note once verify ultimately passes.
        {
            let db = state.db.lock();
            let _ = db.board_clear_fact(walk_id, &verify_fail_key(&proposal_id));
        }

        let path_hashes = match implement::snapshot_dirty(repo_path, &allowed, &ledger) {
            Ok(h) => h,
            Err(e) => {
                let db = state.db.lock();
                let _ = db.board_release_locks(task.id);
                let _ = db.board_fail_task(&proposal_id, &e.to_string());
                return Ok(fail(format!("Implement failed: {e}")));
            }
        };

        let result = implement::finalize(
            state,
            walk_id,
            &proposal_id,
            &object_id,
            &path_hashes,
            walk.workspace_revision,
        );

        {
            let db = state.db.lock();
            let _ = db.board_release_locks(task.id);
        }
        match result {
            Ok(finalized) => {
                {
                    let db = state.db.lock();
                    let _ = db.board_post(
                        walk_id,
                        "verifier",
                        "verify",
                        &format!("Accepted: {title} ({})", verified.summary),
                    );
                    if !finalized.already_applied {
                        let _ = note_adjacent_success(&db, walk_id, &title, &plan.paths);
                    }
                }
                let mut out = ApplyResult {
                    success: true,
                    applied: !finalized.already_applied,
                    already_applied: finalized.already_applied,
                    queued: false,
                    message: format!("Built + verified: {title}"),
                    object_id: object_id.clone(),
                    proposal_id: Some(proposal_id.clone()),
                    title: Some(title.clone()),
                    points_awarded: finalized.points_awarded,
                    score: Some(finalized.score),
                    pending_count: Some(finalized.pending_count),
                    workspace_revision: Some(finalized.workspace_revision),
                    commit_hash: None,
                };
                if plan.commit && !finalized.already_applied {
                    let committed =
                        commit::commit_pending_under_lock(state, walk_id, repo_path, repo_id)?;
                    if committed.success {
                        out.commit_hash = committed.commit_hash;
                        out.score = committed.score.or(out.score);
                        out.pending_count = committed.pending_count.or(out.pending_count);
                        out.message = format!("Built + verified + committed: {title}");
                        let db = state.db.lock();
                        let _ = db.board_post(
                            walk_id,
                            "critic",
                            "commit",
                            &format!(
                                "Committed {}",
                                out.commit_hash
                                    .as_deref()
                                    .map(|h| &h[..h.len().min(8)])
                                    .unwrap_or("?")
                            ),
                        );
                    } else {
                        out.message = format!(
                            "Built + verified: {title}. Commit deferred: {}",
                            committed.message
                        );
                        out.pending_count = committed.pending_count.or(out.pending_count);
                        out.score = committed.score.or(out.score);
                    }
                } else if !plan.commit {
                    let db = state.db.lock();
                    let _ = db.board_post(
                        walk_id,
                        "critic",
                        "commit",
                        "Plan left changes uncommitted for a follow-up",
                    );
                    out.message = format!("Built + verified (uncommitted): {title}");
                }
                Ok(out)
            }
            Err(e) => {
                let db = state.db.lock();
                let _ = db.board_fail_task(&proposal_id, &e.to_string());
                Ok(fail(format!("Implement failed: {e}")))
            }
        }
    })
}

/// Recover unfinished prepared journals (legacy) and failed mid-council tasks.
pub fn reconcile_applications(state: &AppState, walk_id: &str) -> AppResult<Option<String>> {
    let apps = {
        let db = state.db.lock();
        db.unfinished_applications(walk_id)?
    };
    if !apps.is_empty() {
        let db = state.db.lock();
        for app in apps {
            db.abort_prepared_application(&app.id, &now_rfc3339())?;
        }
    }
    let db = state.db.lock();
    let expired = db.board_expire_stale_tasks(walk_id)?;
    for pid in expired {
        let _ = db.board_fail_task(&pid, "council lease expired");
    }
    Ok(None)
}
