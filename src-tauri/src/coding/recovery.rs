//! Recover from failed collect: retry the proposal orb or discard agent-edited paths.

use super::council::AgreedPlan;
use super::{check_workspace, context, load_walk_and_repo, reconcile_walk};
use crate::error::{AppError, AppResult};
use crate::git;
use crate::state::AppState;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryFailedResult {
    pub success: bool,
    pub message: String,
    pub object_id: String,
    pub proposal_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardFailedResult {
    pub success: bool,
    pub message: String,
    pub object_id: String,
    pub proposal_id: String,
    pub restored_paths: Vec<String>,
}

fn path_scoped(path: &str, scopes: &HashSet<String>) -> bool {
    scopes.iter().any(|lock| {
        lock == "."
            || lock == path
            || path.starts_with(&(lock.trim_end_matches('/').to_string() + "/"))
    })
}

fn parse_plan_paths(raw: &str) -> AppResult<HashSet<String>> {
    let plan: AgreedPlan = serde_json::from_str(raw).map_err(|e| AppError::msg(e.to_string()))?;
    if plan.paths.is_empty() {
        return Err(AppError::msg("agreed plan has no paths"));
    }
    let paths = plan
        .paths
        .iter()
        .map(|p| crate::persistence::Database::normalize_lock_path(p))
        .collect::<AppResult<Vec<_>>>()?;
    Ok(context::with_lockfiles(&paths).into_iter().collect())
}

/// Path-scoped `git restore` / removal of new files under the plan paths only.
pub fn restore_scoped_paths(repo_path: &str, scopes: &HashSet<String>) -> AppResult<Vec<String>> {
    if scopes.is_empty() {
        return Ok(Vec::new());
    }
    let root = Path::new(repo_path);
    let mut restored = Vec::new();
    for entry in git::status_entries(root)? {
        if !path_scoped(&entry.path, scopes) {
            continue;
        }
        if entry.is_new_file() {
            if entry.x != '?' {
                // Staged, or left as intent-to-add by a commit that failed.
                git::run_git_bytes(
                    Some(root),
                    &[
                        "--literal-pathspecs",
                        "rm",
                        "--cached",
                        "-f",
                        "-q",
                        "--",
                        &entry.path,
                    ],
                )?;
            }
            let full = root.join(&entry.path);
            if full.is_dir() {
                fs::remove_dir_all(&full)?;
            } else {
                fs::remove_file(&full)?;
            }
            restored.push(entry.path);
            continue;
        }
        git::run_git_bytes(
            Some(root),
            &[
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
                "--",
                &entry.path,
            ],
        )?;
        restored.push(entry.path);
    }
    Ok(restored)
}

pub fn retry_failed_proposal(
    state: &AppState,
    session_id: &str,
    object_id: &str,
) -> AppResult<RetryFailedResult> {
    let proposal = {
        let db = state.db.lock();
        let proposal = db
            .get_proposal_by_object(object_id)?
            .ok_or_else(|| AppError::NotFound("proposal not found".into()))?;
        if proposal.walk_id != session_id {
            return Err(AppError::msg("proposal does not belong to this walk"));
        }
        if proposal.status != "failed" {
            return Ok(RetryFailedResult {
                success: false,
                message: format!("Proposal is {}, not failed", proposal.status),
                object_id: object_id.to_string(),
                proposal_id: proposal.id.clone(),
            });
        }
        proposal
    };
    {
        let db = state.db.lock();
        db.board_reset_failed_proposal(&proposal.id)?;
        db.board_post(
            &proposal.walk_id,
            "system",
            "recover",
            &format!("Retrying: {}", proposal.title),
        )?;
    }
    Ok(RetryFailedResult {
        success: true,
        message: format!("Ready to collect again: {}", proposal.title),
        object_id: object_id.to_string(),
        proposal_id: proposal.id,
    })
}

pub fn discard_failed_edits(
    state: &AppState,
    session_id: &str,
    object_id: &str,
) -> AppResult<DiscardFailedResult> {
    let (walk, repo) = load_walk_and_repo(state, session_id)?;
    let proposal = {
        let db = state.db.lock();
        let proposal = db
            .get_proposal_by_object(object_id)?
            .ok_or_else(|| AppError::NotFound("proposal not found".into()))?;
        if proposal.walk_id != walk.id {
            return Err(AppError::msg("proposal does not belong to this walk"));
        }
        if proposal.status != "failed" {
            return Ok(DiscardFailedResult {
                success: false,
                message: format!("Proposal is {}, not failed", proposal.status),
                object_id: object_id.to_string(),
                proposal_id: proposal.id.clone(),
                restored_paths: vec![],
            });
        }
        proposal
    };

    let scopes = {
        let db = state.db.lock();
        match db.board_get_fact(&walk.id, &format!("plan:{}", proposal.id))? {
            Some(raw) => parse_plan_paths(&raw)?,
            None => HashSet::new(),
        }
    };

    let (restored, blocked) = state.with_repo_lock(&repo.path, || {
        let restored = restore_scoped_paths(&repo.path, &scopes)?;
        let (current, ledger, locks) = {
            let db = state.db.lock();
            let current = db
                .get_walk(&walk.id)?
                .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
            (
                current,
                db.applied_ledger(&walk.id)?,
                db.board_active_lock_paths(&walk.id)?,
            )
        };
        let blocked = match check_workspace(&repo.path, &current, &ledger, &locks) {
            Err(error) => Some(error.to_string()),
            Ok(_) => reconcile_walk(state, &walk.id)?,
        };
        Ok((restored, blocked))
    })?;
    if let Some(error) = blocked {
        return Ok(DiscardFailedResult {
            success: false,
            message: format!(
                "Restored {} path(s) but workspace still blocked: {error}",
                restored.len()
            ),
            object_id: object_id.to_string(),
            proposal_id: proposal.id.clone(),
            restored_paths: restored,
        });
    }
    {
        let db = state.db.lock();
        db.board_post(
            &walk.id,
            "system",
            "recover",
            &format!(
                "Discarded agent edits for {} ({} path(s))",
                proposal.title,
                restored.len()
            ),
        )?;
    }

    let message = if restored.is_empty() {
        "No dirty paths under the failed plan (workspace clean)".to_string()
    } else {
        format!("Discarded agent changes to {} path(s)", restored.len())
    };

    Ok(DiscardFailedResult {
        success: true,
        message,
        object_id: object_id.to_string(),
        proposal_id: proposal.id,
        restored_paths: restored,
    })
}
