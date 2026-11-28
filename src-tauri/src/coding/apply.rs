//! Collect a recommendation: claim task → council → lock paths → implement → ledger.

use super::council::{self, MAX_COUNCILS};
use super::implement;
use super::{check_workspace, load_walk_and_repo, reconcile_walk};
use crate::error::{AppError, AppResult};
use crate::state::{now_rfc3339, AppState};
use serde::Serialize;
use std::collections::HashSet;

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

/// Test-only crash simulation (kept for API compat; unused in council pipeline).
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
    _fault: Option<Fault>,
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
    let title = proposal.title.clone();
    let summary = proposal.summary.clone();
    let object_id_owned = proposal.object_id.clone();

    // Already finished.
    if matches!(proposal.status.as_str(), "done" | "applied") {
        let db = state.db.lock();
        let mut r = ApplyResult::failure(object_id, "Already completed");
        r.success = true;
        r.already_applied = true;
        r.proposal_id = Some(proposal_id);
        r.title = Some(title);
        r.score = Some(walk.score);
        r.pending_count = Some(db.pending_coding_applications(&walk.id)?);
        r.workspace_revision = Some(walk.workspace_revision);
        return Ok(r);
    }

    // Synchronous council + implement under repo lock for correctness.
    state.with_repo_lock(&repo.path, || {
        let fail = |msg: String| {
            let mut r = ApplyResult::failure(object_id, msg);
            r.proposal_id = Some(proposal_id.clone());
            r.title = Some(title.clone());
            r
        };

        if let Some(msg) = reconcile_walk(state, &walk.id)? {
            return Ok(fail(msg));
        }

        let walk = match super::sync_head_if_clean(state, &walk) {
            Ok(w) => w,
            Err(e) => return Ok(fail(e.to_string())),
        };

        let (walk, proposal, ledger, locks, open_batches) = {
            let db = state.db.lock();
            let walk = db
                .get_walk(&walk.id)?
                .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
            let proposal = db
                .get_proposal(&proposal_id)?
                .ok_or_else(|| AppError::NotFound("proposal not found".into()))?;
            let ledger = db.applied_ledger(&walk.id)?;
            let locks = db.board_active_lock_paths(&walk.id)?;
            let open = db.open_commit_batches(&walk.id)?;
            (walk, proposal, ledger, locks, open)
        };

        if matches!(proposal.status.as_str(), "done" | "applied") {
            let db = state.db.lock();
            let mut r = ApplyResult::failure(object_id, "Already completed");
            r.success = true;
            r.already_applied = true;
            r.proposal_id = Some(proposal_id.clone());
            r.title = Some(title.clone());
            r.score = Some(walk.score);
            r.pending_count = Some(db.pending_coding_applications(&walk.id)?);
            r.workspace_revision = Some(walk.workspace_revision);
            return Ok(r);
        }
        if proposal.status != "ready" || proposal.base_revision != walk.workspace_revision {
            return Ok(fail(format!(
                "Recommendation is {}; new options are being generated",
                if proposal.status == "ready" {
                    "stale"
                } else {
                    proposal.status.as_str()
                }
            )));
        }
        if !open_batches.is_empty() {
            return Ok(fail(
                "A commit is pending; walk into Commit before collecting more".into(),
            ));
        }
        if let Err(e) = check_workspace(&repo.path, &walk, &ledger, &locks) {
            return Ok(fail(e.to_string()));
        }

        // Claim council slot.
        let task = {
            let db = state.db.lock();
            db.board_claim_task(&walk.id, &proposal_id, "council", MAX_COUNCILS)?
        };
        let Some(task) = task else {
            return Ok(fail(
                "Too many agents are already working (max 2). Try again shortly.".into(),
            ));
        };

        let plan = match council::deliberate(
            state,
            &walk.id,
            &walk.seed,
            &proposal_id,
            &title,
            &summary,
        ) {
            Ok(p) => p,
            Err(e) => {
                let db = state.db.lock();
                let _ = db.board_fail_task(&proposal_id, &e.to_string());
                return Ok(fail(format!("Council failed: {e}")));
            }
        };

        // Path locks then implement.
        if let Err(e) = {
            let db = state.db.lock();
            db.board_set_task_status(task.id, "implementing")?;
            db.set_proposal_status(&proposal_id, "implementing", &now_rfc3339())?;
            db.board_lock_paths(&walk.id, task.id, &plan.paths)
        } {
            let db = state.db.lock();
            let _ = db.board_fail_task(&proposal_id, &e.to_string());
            return Ok(fail(format!("Could not lock paths: {e}")));
        }

        let allowed: HashSet<String> = plan.paths.iter().cloned().collect();
        if let Err(e) = implement::write_changes(&repo.path, &walk.seed, &title, &plan) {
            let err = e.to_string();
            let db = state.db.lock();
            let _ = db.board_release_locks(task.id);
            let _ = db.board_fail_task(&proposal_id, &err);
            if err == "needs_opencode" {
                let _ = db.set_generation_status(&walk.id, Some("needs_opencode"));
                return Ok(fail(err));
            }
            return Ok(fail(format!("Implement failed: {err}")));
        }
        {
            let db = state.db.lock();
            let _ = db.board_post(
                &walk.id,
                "implementer",
                "build",
                &format!("Wrote changes for: {title}"),
            );
        }

        // Council verify: run the project (plan.verify or auto-detected) before awarding.
        let verified = match super::verify::run(state, &walk.id, &repo.path, &plan) {
            Ok(v) => v,
            Err(e) => {
                let db = state.db.lock();
                let _ = db.board_release_locks(task.id);
                let _ = db.board_fail_task(&proposal_id, &e.to_string());
                return Ok(fail(format!("Verify error: {e}")));
            }
        };
        if !verified.ok {
            let db = state.db.lock();
            let _ = db.board_release_locks(task.id);
            let _ = db.board_fail_task(&proposal_id, &verified.summary);
            return Ok(fail(format!(
                "Project check failed: {}. Agents left the working tree dirty for you to inspect.",
                verified.summary
            )));
        }

        let path_hashes = match implement::snapshot_dirty(&repo.path, &allowed) {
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
            &walk.id,
            &proposal_id,
            &object_id_owned,
            &path_hashes,
            walk.workspace_revision,
        );

        let db = state.db.lock();
        let _ = db.board_release_locks(task.id);
        match result {
            Ok(finalized) => {
                let _ = db.board_post(
                    &walk.id,
                    "verifier",
                    "verify",
                    &format!("Accepted: {title} ({})", verified.summary),
                );
                Ok(ApplyResult {
                    success: true,
                    applied: !finalized.already_applied,
                    already_applied: finalized.already_applied,
                    message: format!("Built + verified: {title}"),
                    object_id: object_id.to_string(),
                    proposal_id: Some(proposal_id.clone()),
                    title: Some(title.clone()),
                    points_awarded: finalized.points_awarded,
                    score: Some(finalized.score),
                    pending_count: Some(finalized.pending_count),
                    workspace_revision: Some(finalized.workspace_revision),
                })
            }
            Err(e) => {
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
