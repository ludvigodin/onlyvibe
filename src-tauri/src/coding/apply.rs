//! Journaled application of one proposal to the working tree.
//!
//! Sequence (repo lock held, DB only in short transactions):
//! reconcile -> revalidate -> journal `prepared` (committed BEFORE file IO) -> atomic replace ->
//! verify -> finalize (+10 points once, revision++, stale others). Anything ambiguous is blocked
//! and preserved rather than overwritten.

use super::{check_workspace, context, load_walk_and_repo, reconcile_walk};
use crate::error::{AppError, AppResult};
use crate::git;
use crate::persistence::CodeApplicationRow;
use crate::state::{now_rfc3339, AppState};
use crate::world::PROPOSAL_REWARD;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub success: bool,
    pub applied: bool,
    pub already_applied: bool,
    pub message: String,
    pub object_id: String,
    pub proposal_id: Option<String>,
    pub title: Option<String>,
    pub points_awarded: i64,
    pub score: Option<i64>,
    pub pending_count: Option<i64>,
    pub workspace_revision: Option<i64>,
}

impl ApplyResult {
    fn failure(object_id: &str, message: impl Into<String>) -> Self {
        Self {
            success: false,
            applied: false,
            already_applied: false,
            message: message.into(),
            object_id: object_id.to_string(),
            proposal_id: None,
            title: None,
            points_awarded: 0,
            score: None,
            pending_count: None,
            workspace_revision: None,
        }
    }
}

/// Test-only crash simulation: the journal/file state is left exactly as a crash would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    AfterJournal,
    AfterWrite,
}

pub fn apply_proposal(
    state: &AppState,
    session_id: &str,
    object_id: &str,
) -> AppResult<ApplyResult> {
    apply_proposal_with(state, session_id, object_id, None)
}

pub(crate) fn apply_proposal_with(
    state: &AppState,
    session_id: &str,
    object_id: &str,
    fault: Option<Fault>,
) -> AppResult<ApplyResult> {
    let (walk, repo) = load_walk_and_repo(state, session_id)?;
    let proposal = {
        let db = state.db.lock();
        db.get_proposal_by_object(object_id)?
            .ok_or_else(|| AppError::NotFound("proposal not found".into()))?
    };
    if proposal.walk_id != walk.id {
        return Err(AppError::msg("proposal does not belong to this walk"));
    }
    if !walk.consent_upload || !walk.consent_apply {
        return Ok(ApplyResult::failure(
            object_id,
            "This walk is not authorized to apply code changes",
        ));
    }
    let proposal_id = proposal.id.clone();

    state.with_repo_lock(&repo.path, || {
        let fail = |msg: String| {
            let mut r = ApplyResult::failure(object_id, msg);
            r.proposal_id = Some(proposal_id.clone());
            r
        };

        // 1. Reconcile any unfinished journal first.
        if let Some(msg) = reconcile_walk(state, &walk.id)? {
            return Ok(fail(msg));
        }

        // 2. Re-read authoritative state (auto-repin when HEAD moved and the folder is clean).
        let walk = match super::sync_head_if_clean(state, &walk) {
            Ok(w) => w,
            Err(e) => return Ok(fail(e.to_string())),
        };
        let (walk, proposal, ledger, open_batches) = {
            let db = state.db.lock();
            let walk = db
                .get_walk(&walk.id)?
                .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
            let proposal = db
                .get_proposal(&proposal_id)?
                .ok_or_else(|| AppError::NotFound("proposal not found".into()))?;
            let ledger = db.applied_ledger(&walk.id)?;
            let open = db.open_commit_batches(&walk.id)?;
            (walk, proposal, ledger, open)
        };
        if proposal.status == "applied" {
            let db = state.db.lock();
            let mut r = ApplyResult::failure(object_id, "Already applied");
            r.success = true;
            r.already_applied = true;
            r.proposal_id = Some(proposal.id.clone());
            r.title = Some(proposal.title.clone());
            r.score = Some(walk.score);
            r.pending_count = Some(db.pending_coding_applications(&walk.id)?);
            r.workspace_revision = Some(walk.workspace_revision);
            return Ok(r);
        }
        if proposal.status != "ready" || proposal.base_revision != walk.workspace_revision {
            return Ok(fail(format!(
                "Proposal is {}; new options are being generated",
                if proposal.status == "ready" { "stale" } else { proposal.status.as_str() }
            )));
        }
        if !open_batches.is_empty() {
            return Ok(fail(
                "A commit is pending; walk into Commit before applying more changes".into(),
            ));
        }

        // 3. Revalidate checkout, ownership of dirty paths, and the target's before-hash.
        if let Err(e) = check_workspace(&repo.path, &walk, &ledger) {
            return Ok(fail(e.to_string()));
        }
        let root = Path::new(&repo.path);
        let tracked = git::ls_files_stage(root, Some(&[proposal.path.as_str()]))?;
        if tracked.len() != 1 || tracked[0].mode != "100644" || tracked[0].stage != "0" {
            mark(state, &proposal.id, "failed");
            return Ok(fail(format!("{} is not an ordinary tracked file", proposal.path)));
        }
        if !git::paths_with_conversion_attrs(root, &[proposal.path.clone()])?.is_empty() {
            mark(state, &proposal.id, "failed");
            return Ok(fail(format!(
                "{} uses Git filters or conversions, which are unsupported",
                proposal.path
            )));
        }
        let target = match context::resolve_regular_file(root, &proposal.path) {
            Ok(t) => t,
            Err(e) => {
                mark(state, &proposal.id, "failed");
                return Ok(fail(e.to_string()));
            }
        };
        let current = context::read_regular_file(root, &proposal.path, context::MAX_FILE_BYTES * 2)?;
        if git::sha256_hex(&current) != proposal.before_hash {
            mark(state, &proposal.id, "stale");
            return Ok(fail(format!("{} changed since this proposal was made", proposal.path)));
        }

        // 4. Journal (committed before any file IO).
        let app = {
            let db = state.db.lock();
            db.prepare_application(&walk.id, &proposal.id, &now_rfc3339())?
        };
        if fault == Some(Fault::AfterJournal) {
            return Err(AppError::msg("injected fault after journal"));
        }

        // 5. Atomic same-directory replacement.
        if let Err(e) = atomic_replace(&target, &app.after_bytes) {
            let msg = e.to_string();
            let _ = reconcile_applications(state, &walk.id);
            return Ok(fail(format!("Could not write {}: {msg}", proposal.path)));
        }
        if fault == Some(Fault::AfterWrite) {
            return Err(AppError::msg("injected fault after write"));
        }

        // 6. Verify, then finalize exactly once.
        let verified = verify_applied(&repo.path, &walk, &ledger, &app);
        if let Err(e) = verified {
            let blocked = reconcile_applications(state, &walk.id)?;
            return Ok(fail(blocked.unwrap_or_else(|| e.to_string())));
        }
        let finalized = {
            let db = state.db.lock();
            db.finalize_application(&app.id, PROPOSAL_REWARD, &now_rfc3339())?
        };
        Ok(ApplyResult {
            success: true,
            applied: !finalized.already_applied,
            already_applied: finalized.already_applied,
            message: format!("Applied: {}", proposal.title),
            object_id: object_id.to_string(),
            proposal_id: Some(proposal.id.clone()),
            title: Some(proposal.title.clone()),
            points_awarded: finalized.points_awarded,
            score: Some(finalized.score),
            pending_count: Some(finalized.pending_count),
            workspace_revision: Some(finalized.workspace_revision),
        })
    })
}

fn mark(state: &AppState, proposal_id: &str, status: &str) {
    let db = state.db.lock();
    let _ = db.mark_proposal(proposal_id, status, &now_rfc3339());
}

fn ledger_with(
    ledger: &BTreeMap<String, String>,
    app: &CodeApplicationRow,
) -> BTreeMap<String, String> {
    let mut l = ledger.clone();
    l.insert(app.target_path.clone(), app.after_hash.clone());
    l
}

/// After-hash on disk and git status equal to the ledger including this application.
fn verify_applied(
    repo_path: &str,
    walk: &crate::persistence::WalkRow,
    ledger: &BTreeMap<String, String>,
    app: &CodeApplicationRow,
) -> AppResult<()> {
    check_workspace(repo_path, walk, &ledger_with(ledger, app)).map(|_| ())
}

/// Atomic same-directory replace of an existing regular file, preserving its permissions.
/// Temp file is created `create_new`, written, fsynced, and renamed; the parent dir is fsynced.
pub fn atomic_replace(target: &Path, bytes: &[u8]) -> AppResult<()> {
    let meta = fs::symlink_metadata(target)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(AppError::UnsafeGitState("target is not a regular file".into()));
    }
    let dir = target
        .parent()
        .ok_or_else(|| AppError::msg("target has no parent directory"))?;
    let temp = dir.join(format!(".onlyvibe-tmp-{}", uuid::Uuid::new_v4()));

    let result = (|| -> AppResult<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::set_permissions(&temp, meta.permissions())?;

        // Verify target identity immediately before rename (best effort vs. concurrent writers).
        let now_meta = fs::symlink_metadata(target)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if now_meta.ino() != meta.ino() || now_meta.dev() != meta.dev() {
                return Err(AppError::UnsafeGitState(
                    "target was replaced while writing".into(),
                ));
            }
        }
        if now_meta.file_type().is_symlink() {
            return Err(AppError::UnsafeGitState("target became a symlink".into()));
        }
        fs::rename(&temp, target)?;
        #[cfg(unix)]
        {
            if let Ok(d) = fs::File::open(dir) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    })();
    if result.is_err() {
        // Only the temp file this call created is removed.
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Recover `prepared`/`blocked` journals. Caller holds the repo lock.
///
/// * file == before-hash and tree consistent -> no write happened: drop journal, proposal ready.
/// * file == after-hash and tree consistent -> finalize once.
/// * anything else -> block, preserving bytes and content.
pub fn reconcile_applications(state: &AppState, walk_id: &str) -> AppResult<Option<String>> {
    let (walk, repo) = load_walk_and_repo(state, walk_id)?;
    let apps = {
        let db = state.db.lock();
        db.unfinished_applications(walk_id)?
    };
    for app in apps {
        let ledger = {
            let db = state.db.lock();
            db.applied_ledger(walk_id)?
        };
        let root = Path::new(&repo.path);
        let hash = context::read_regular_file(root, &app.target_path, context::MAX_FILE_BYTES * 2)
            .map(|b| git::sha256_hex(&b));
        let decision = match hash {
            Err(e) => Err(format!("cannot read {}: {e}", app.target_path)),
            Ok(h) if h == app.before_hash => check_workspace(&repo.path, &walk, &ledger)
                .map(|_| false)
                .map_err(|e| e.to_string()),
            Ok(h) if h == app.after_hash => {
                check_workspace(&repo.path, &walk, &ledger_with(&ledger, &app))
                    .map(|_| true)
                    .map_err(|e| e.to_string())
            }
            Ok(_) => Err(format!(
                "{} has unexpected contents; resolve it manually (OnlyVibe kept your file untouched)",
                app.target_path
            )),
        };
        let db = state.db.lock();
        match decision {
            Ok(true) => {
                db.finalize_application(&app.id, PROPOSAL_REWARD, &now_rfc3339())?;
            }
            Ok(false) => db.abort_prepared_application(&app.id, &now_rfc3339())?,
            Err(reason) => {
                let msg = format!("Recovery blocked: {reason}");
                db.block_application(&app.id, &msg, &now_rfc3339())?;
                return Ok(Some(msg));
            }
        }
    }
    Ok(None)
}
