use crate::error::{AppError, AppResult};
use crate::git;
use crate::persistence::{ActionExecutionRow, Database};
use crate::world::COMMIT_REWARD;
use chrono::Utc;
use serde::Serialize;
use serde_json::json;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteActionResult {
    pub success: bool,
    pub commit_hash: Option<String>,
    pub message: String,
    pub score: Option<i64>,
    pub pending_count: Option<i64>,
}

pub fn execute_action(
    db: &Database,
    session_id: &str,
    action_id: &str,
) -> AppResult<ExecuteActionResult> {
    let walk = db
        .get_walk(session_id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
    let repo = db
        .get_repository(&walk.repository_id)?
        .ok_or_else(|| AppError::NotFound("repository not found".into()))?;

    let action = db
        .get_object(action_id)?
        .ok_or_else(|| AppError::NotFound("action not found".into()))?;
    if action.walk_id != session_id {
        return Err(AppError::msg("action does not belong to this walk"));
    }
    if action.object_type != "action" || action.command.as_deref() != Some("commit") {
        return Err(AppError::msg("unsupported action"));
    }
    if action.status.as_deref() == Some("completed") {
        return Ok(ExecuteActionResult {
            success: true,
            commit_hash: None,
            message: "Commit action already completed".into(),
            score: Some(walk.score),
            pending_count: Some(db.pending_collections(session_id)?.len() as i64),
        });
    }
    if action.status.as_deref() == Some("running") {
        return Ok(ExecuteActionResult {
            success: false,
            commit_hash: None,
            message: "Commit already running".into(),
            score: None,
            pending_count: None,
        });
    }

    let pending = db.pending_collections(session_id)?;
    if pending.is_empty() {
        return Ok(ExecuteActionResult {
            success: false,
            commit_hash: None,
            message: "No pending collections to commit".into(),
            score: Some(walk.score),
            pending_count: Some(0),
        });
    }

    // Reconcile any prior interrupted executions first
    reconcile_pending(db, session_id, &repo.path)?;

    let batch_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    db.update_object_status(action_id, "running")?;
    db.assign_batch_to_pending(session_id, &batch_id)?;
    db.insert_action_execution(&ActionExecutionRow {
        id: Uuid::new_v4().to_string(),
        walk_id: session_id.to_string(),
        action_id: action_id.to_string(),
        batch_id: batch_id.clone(),
        status: "running".into(),
        error_message: None,
        commit_hash: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    })?;

    let repo_path = Path::new(&repo.path);
    match perform_commit(db, session_id, action_id, &batch_id, repo_path, &walk.seed) {
        Ok(result) => Ok(result),
        Err(e) => {
            let _ = db.fail_execution(&batch_id, &e.to_string(), &Utc::now().to_rfc3339());
            let _ = db.update_object_status(action_id, "available");
            Ok(ExecuteActionResult {
                success: false,
                commit_hash: None,
                message: e.to_string(),
                score: Some(walk.score),
                pending_count: Some(db.pending_collections(session_id)?.len() as i64),
            })
        }
    }
}

fn perform_commit(
    db: &Database,
    session_id: &str,
    action_id: &str,
    batch_id: &str,
    repo: &Path,
    seed: &str,
) -> AppResult<ExecuteActionResult> {
    let _status = git::assert_commit_safe(repo)?;
    let pending = db.pending_collections(session_id)?;
    if pending.is_empty() {
        return Err(AppError::ActionFailed("no pending collections".into()));
    }

    let texts: Vec<String> = pending.iter().map(|c| c.text.clone()).collect();
    let points: i64 = pending.iter().map(|c| c.points).sum();
    let walk = db
        .get_walk(session_id)?
        .ok_or_else(|| AppError::NotFound("walk missing".into()))?;

    let record = json!({
        "batchId": batch_id,
        "sessionId": session_id,
        "seed": seed,
        "texts": texts,
        "distance": walk.distance,
        "points": points,
    });
    git::append_batch_record(repo, &serde_json::to_string(&record)?)?;

    let hash = git::stage_and_commit_walkvibe(repo, "walkvibe: collect ideas")?;
    let now = Utc::now().to_rfc3339();
    db.complete_commit(session_id, batch_id, &hash, COMMIT_REWARD, &now, action_id)?;

    let walk = db.get_walk(session_id)?.unwrap();
    Ok(ExecuteActionResult {
        success: true,
        commit_hash: Some(hash),
        message: "Committed Walkvibe collection data".into(),
        score: Some(walk.score),
        pending_count: Some(0),
    })
}

pub fn reconcile_pending(db: &Database, session_id: &str, repo_path: &str) -> AppResult<()> {
    let pending_execs = db.list_pending_executions(session_id)?;
    let repo = Path::new(repo_path);
    for exec in pending_execs {
        // Do not blindly retry. Inspect file + history.
        if let Some(hash) = git::find_commit_for_batch(repo, &exec.batch_id)? {
            let now = Utc::now().to_rfc3339();
            db.complete_commit(
                session_id,
                &exec.batch_id,
                &hash,
                COMMIT_REWARD,
                &now,
                &exec.action_id,
            )?;
            continue;
        }
        if git::find_batch_in_file(repo, &exec.batch_id)? {
            // Partial write without commit — leave pending collections, mark failed for retry by user
            let now = Utc::now().to_rfc3339();
            db.fail_execution(
                &exec.batch_id,
                "Interrupted after writing batch; re-run Commit to finish safely",
                &now,
            )?;
            db.update_object_status(&exec.action_id, "available")?;
        } else {
            let now = Utc::now().to_rfc3339();
            db.fail_execution(&exec.batch_id, "Interrupted before commit", &now)?;
            db.update_object_status(&exec.action_id, "available")?;
        }
    }
    Ok(())
}
