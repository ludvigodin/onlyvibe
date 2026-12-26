use crate::coding;
use crate::error::AppError;
use crate::git;
use crate::persistence::{Database, WalkRow};
use crate::repository::{self, OpenRepositoryResult};
use crate::state::{now_rfc3339, AppState};
use crate::world::{self, WorldObjectDto};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRepositoryArgs {
    pub path: String,
}

/// Strict coding enrollment. Never initializes a repository and requires a clean named branch.
/// Opening is not authorization; consent is given when the walk is created. Git runs outside the
/// database lock.
#[tauri::command]
pub fn open_coding_repository(
    state: State<'_, AppState>,
    args: OpenRepositoryArgs,
) -> Result<OpenRepositoryResult, AppError> {
    let (info, status) = repository::enroll_coding_repository(&args.path)?;
    let db = state.db.lock();
    repository::register_coding_repository(&db, &info, status)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeCodingPathArgs {
    pub path: String,
}

/// Classify a chosen folder: ready to enroll, eligible for empty-folder bootstrap, or rejected.
#[tauri::command]
pub fn probe_coding_path(args: ProbeCodingPathArgs) -> Result<git::CodingPathProbe, AppError> {
    repository::probe_coding_path(&args.path)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapCodingRepositoryArgs {
    pub path: String,
    pub description: String,
}

/// Explicit empty-folder bootstrap: write `idea.txt`, `git init` only when needed, initial commit,
/// then register like `open_coding_repository`. Not silent auto-init on open.
#[tauri::command]
pub fn bootstrap_coding_repository(
    state: State<'_, AppState>,
    args: BootstrapCodingRepositoryArgs,
) -> Result<OpenRepositoryResult, AppError> {
    let (info, status) = repository::bootstrap_coding_repository(&args.path, &args.description)?;
    let db = state.db.lock();
    repository::register_coding_repository(&db, &info, status)
}

#[tauri::command]
pub fn get_repository_status(
    state: State<'_, AppState>,
    repository_id: String,
) -> Result<git::GitStatus, AppError> {
    let db = state.db.lock();
    repository::get_repository_status(&db, &repository_id)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWalkArgs {
    pub repository_id: String,
    pub seed: String,
    /// Consents (all required): send source to the provider, apply edits on collision, and
    /// create local Git commits.
    #[serde(default)]
    pub consent_upload: bool,
    #[serde(default)]
    pub consent_apply: bool,
    #[serde(default)]
    pub consent_commit: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WalkState {
    pub session_id: String,
    pub repository_id: String,
    pub path: String,
    pub branch: String,
    pub seed: String,
    pub score: i64,
    pub distance: f64,
    pub position: [f64; 3],
    pub pending_count: i64,
    pub objects: Vec<WorldObjectDto>,
    pub constants: GameConstants,
    pub workspace_revision: i64,
    pub generation_status: Option<String>,
    pub recovery_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_applied_title: Option<String>,
    pub coding_paused: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConstants {
    pub speed: f64,
    pub visibility_radius: f64,
    pub generation_radius: f64,
    pub interaction_radius: f64,
    pub chunk_size: f64,
    pub proposal_reward: i64,
    pub commit_reward: i64,
    /// Ready ideas the fog ring aims to keep around the player.
    pub target_ready_proposals: i64,
}

fn constants() -> GameConstants {
    GameConstants {
        speed: world::PLAYER_SPEED,
        visibility_radius: world::VISIBILITY_RADIUS,
        generation_radius: world::PROPOSAL_REFILL_RADIUS,
        interaction_radius: world::INTERACTION_RADIUS,
        chunk_size: world::CHUNK_SIZE,
        proposal_reward: world::PROPOSAL_REWARD,
        commit_reward: world::COMMIT_REWARD,
        target_ready_proposals: coding::TARGET_READY_PROPOSALS,
    }
}

/// Start (or coalesce) proposal generation without blocking the spatial query.
fn kick_generation(app: &AppHandle, walk: &WalkRow, x: f64, z: f64) {
    let handle = app.clone();
    let walk_id = walk.id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        let _ = coding::generate_if_needed(&state, &walk_id, x, z);
    });
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProposalResultEvent<'a> {
    session_id: &'a str,
    result: &'a coding::apply::ApplyResult,
}

fn kick_proposal_queue(app: &AppHandle, state: &AppState, session_id: &str) {
    if !state.request_queue_worker(session_id) {
        return;
    }
    let app = app.clone();
    let session_id = session_id.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        loop {
            if let Err(error) = coding::apply::drain_queue(&state, &session_id, |result| {
                let _ = app.emit(
                    "proposal-result",
                    ProposalResultEvent {
                        session_id: &session_id,
                        result: &result,
                    },
                );
            }) {
                let _ = state.db.lock().board_post(
                    &session_id,
                    "system",
                    "queue",
                    &format!("Queue stopped: {error}"),
                );
            }
            if !state.queue_worker_requested_again(&session_id) {
                break;
            }
        }
    });
}

fn build_walk_state(
    app: &AppHandle,
    state: &AppState,
    walk: &WalkRow,
) -> Result<WalkState, AppError> {
    // Recover interrupted work first (repo lock, then short DB transactions), then reread.
    // Keep the walk loadable but visibly blocked if recovery itself fails; never mutate while
    // recovery is unknown.
    if let Err(e) = coding::reconcile_on_resume(state, &walk.id) {
        let db = state.db.lock();
        let _ = db.set_recovery_status(&walk.id, Some(&format!("Recovery check failed: {e}")));
    }
    let walk = {
        let db = state.db.lock();
        db.get_walk(&walk.id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?
    };
    let db = state.db.lock();
    let repo = db
        .get_repository(&walk.repository_id)?
        .ok_or_else(|| AppError::NotFound("repository not found".into()))?;
    let objects = world::ensure_for_walk(&db, &walk, walk.position_x, walk.position_z)?;
    let pending_count = db.pending_coding_applications(&walk.id)?;
    let last_applied_title = db.last_applied_title(&walk.id)?;
    let snapshot = WalkState {
        session_id: walk.id.clone(),
        repository_id: walk.repository_id.clone(),
        path: repo.path,
        branch: repo.branch,
        seed: walk.seed.clone(),
        score: walk.score,
        distance: walk.distance,
        position: [walk.position_x, walk.position_y, walk.position_z],
        pending_count,
        objects,
        constants: constants(),
        workspace_revision: walk.workspace_revision,
        generation_status: walk.generation_status.clone(),
        recovery_status: walk.recovery_status.clone(),
        last_applied_title,
        coding_paused: walk.coding_paused,
    };
    drop(db);
    kick_proposal_queue(app, state, &walk.id);
    kick_generation(app, &walk, walk.position_x, walk.position_z);
    Ok(snapshot)
}

#[tauri::command]
pub fn create_walk(
    app: AppHandle,
    state: State<'_, AppState>,
    args: CreateWalkArgs,
) -> Result<WalkState, AppError> {
    let seed = args.seed.trim().to_string();
    if seed.is_empty() {
        return Err(AppError::msg("Seed word or sentence is required"));
    }
    if !(args.consent_upload && args.consent_apply && args.consent_commit) {
        return Err(AppError::msg(
            "Walks require consent to send source to OpenAI, apply edits when you walk into them, and commit locally",
        ));
    }
    let repo_path = {
        let db = state.db.lock();
        db.get_repository(&args.repository_id)?
            .ok_or_else(|| AppError::NotFound("repository not registered".into()))?
            .path
    };

    // Strict enrollment against the real checkout (Git IO, no database lock).
    let info = git::inspect_coding_repository(Path::new(&repo_path))?;
    if info.root != repo_path {
        return Err(AppError::InvalidRepository(
            "repository location changed; reopen it".into(),
        ));
    }
    let walk = WalkRow::new_coding(
        Uuid::new_v4().to_string(),
        args.repository_id.clone(),
        seed,
        info.branch_ref,
        info.head,
        &now_rfc3339(),
    );
    {
        let db = state.db.lock();
        if db.repo_has_unfinished_coding_work(&args.repository_id)? {
            return Err(AppError::UnsafeGitState(
                "another walk has uncommitted or unresolved changes in this checkout".into(),
            ));
        }
        db.create_walk(&walk)?;
    }

    coding::note_missing_opencode(&state, &walk.id);

    let walk_state = build_walk_state(&app, &state, &walk)?;
    {
        let db = state.db.lock();
        db.remember_session(&repo_path, &walk.id)?;
    }
    Ok(walk_state)
}

#[tauri::command]
pub fn load_walk(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<WalkState, AppError> {
    let walk = {
        let db = state.db.lock();
        db.get_walk(&session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?
    };
    let walk_state = build_walk_state(&app, &state, &walk)?;
    {
        let db = state.db.lock();
        db.remember_session(&walk_state.path, &walk_state.session_id)?;
    }
    Ok(walk_state)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupSession {
    pub repository: Option<OpenRepositoryResult>,
    pub walk: Option<WalkState>,
}

#[tauri::command]
pub fn resume_last_session(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<StartupSession, AppError> {
    let (last_path, last_session) = {
        let db = state.db.lock();
        (
            db.get_setting(Database::SETTING_LAST_REPO_PATH)?,
            db.get_setting(Database::SETTING_LAST_SESSION_ID)?,
        )
    };

    let Some(path) = last_path else {
        return Ok(StartupSession {
            repository: None,
            walk: None,
        });
    };

    // Resume re-opens the registered checkout; it never auto-inits or re-enrolls.
    let repository = match {
        let db = state.db.lock();
        repository::resume_registered_repository(&db, &path)
    } {
        Ok(repo) => Some(repo),
        Err(_) => {
            return Ok(StartupSession {
                repository: None,
                walk: None,
            });
        }
    };

    let Some(session_id) = last_session else {
        return Ok(StartupSession {
            repository,
            walk: None,
        });
    };

    let walk_row = {
        let db = state.db.lock();
        db.get_walk(&session_id)?
    };

    let Some(walk_row) = walk_row else {
        return Ok(StartupSession {
            repository,
            walk: None,
        });
    };

    match build_walk_state(&app, &state, &walk_row) {
        Ok(walk) => {
            let db = state.db.lock();
            let _ = db.remember_session(&walk.path, &walk.session_id);
            Ok(StartupSession {
                repository,
                walk: Some(walk),
            })
        }
        Err(_) => Ok(StartupSession {
            repository,
            walk: None,
        }),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveWalkArgs {
    pub session_id: String,
    pub position: [f64; 3],
    pub distance: f64,
}

#[tauri::command]
pub fn save_walk(state: State<'_, AppState>, args: SaveWalkArgs) -> Result<(), AppError> {
    let db = state.db.lock();
    db.save_walk_progress(
        &args.session_id,
        args.position[0],
        args.position[1],
        args.position[2],
        args.distance,
        &now_rfc3339(),
    )?;
    if let Some(walk) = db.get_walk(&args.session_id)? {
        if let Some(repo) = db.get_repository(&walk.repository_id)? {
            db.remember_session(&repo.path, &args.session_id)?;
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateChunkArgs {
    pub session_id: String,
    pub position: [f64; 3],
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyWorld {
    pub objects: Vec<WorldObjectDto>,
    pub score: i64,
    pub pending_count: i64,
    pub workspace_revision: i64,
    pub generation_status: Option<String>,
    pub recovery_status: Option<String>,
    pub coding_paused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_applied_title: Option<String>,
}

#[tauri::command]
pub fn generate_chunk(
    app: AppHandle,
    state: State<'_, AppState>,
    args: GenerateChunkArgs,
) -> Result<NearbyWorld, AppError> {
    let walk = {
        let db = state.db.lock();
        db.get_walk(&args.session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?
    };
    // Return nearby objects immediately and let the worker replenish proposals.
    kick_generation(&app, &walk, args.position[0], args.position[2]);
    let db = state.db.lock();
    let walk = db
        .get_walk(&args.session_id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
    let objects = world::ensure_for_walk(&db, &walk, args.position[0], args.position[2])?;
    let pending_count = db.pending_coding_applications(&walk.id)?;
    let last_applied_title = db.last_applied_title(&walk.id)?;
    Ok(NearbyWorld {
        objects,
        score: walk.score,
        pending_count,
        workspace_revision: walk.workspace_revision,
        generation_status: walk.generation_status.clone(),
        recovery_status: walk.recovery_status.clone(),
        coding_paused: walk.coding_paused,
        last_applied_title,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyProposalArgs {
    pub session_id: String,
    pub object_id: String,
}

/// Persist the collect and return the queue receipt. The worker owns planning, edits and verification.
#[tauri::command]
pub async fn apply_proposal(
    app: AppHandle,
    args: ApplyProposalArgs,
) -> Result<coding::apply::ApplyResult, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let receipt = coding::apply::enqueue_proposal(&state, &args.session_id, &args.object_id)?;
        if receipt.queued {
            kick_proposal_queue(&app, &state, &args.session_id);
        }
        Ok(receipt)
    })
    .await
    .map_err(|error| AppError::msg(format!("could not enqueue proposal: {error}")))?
}

#[tauri::command]
pub fn retry_failed_proposal(
    state: State<'_, AppState>,
    args: ApplyProposalArgs,
) -> Result<coding::recovery::RetryFailedResult, AppError> {
    coding::recovery::retry_failed_proposal(&state, &args.session_id, &args.object_id)
}

#[tauri::command]
pub async fn discard_failed_edits(
    app: AppHandle,
    args: ApplyProposalArgs,
) -> Result<coding::recovery::DiscardFailedResult, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let result =
            coding::recovery::discard_failed_edits(&state, &args.session_id, &args.object_id)?;
        if result.success {
            kick_proposal_queue(&app, &state, &args.session_id);
        }
        Ok(result)
    })
    .await
    .map_err(|error| AppError::msg(format!("could not discard failed edits: {error}")))?
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalPreview {
    pub proposal_id: String,
    pub object_id: String,
    pub title: String,
    pub summary: String,
    pub path: String,
    pub status: String,
    pub added_lines: i64,
    pub removed_lines: i64,
    pub diff: String,
}

const MAX_PREVIEW_DIFF_BYTES: usize = 32 * 1024;

/// Read-only recommendation preview (summary + optional agreed plan); never writes.
#[tauri::command]
pub fn get_proposal_preview(
    state: State<'_, AppState>,
    session_id: String,
    object_id: String,
) -> Result<ProposalPreview, AppError> {
    let (proposal, plan) = {
        let db = state.db.lock();
        let proposal = db
            .get_proposal_by_object(&object_id)?
            .ok_or_else(|| AppError::NotFound("proposal not found".into()))?;
        let plan = db.board_get_fact(&session_id, &format!("plan:{}", proposal.id))?;
        (proposal, plan)
    };
    if proposal.walk_id != session_id {
        return Err(AppError::msg("proposal does not belong to this walk"));
    }
    let path = {
        let db = state.db.lock();
        db.resolve_proposal_path(&session_id, &proposal.id)?
    };
    let (added_lines, removed_lines) = {
        let db = state.db.lock();
        db.proposal_line_delta(&proposal.id)?
    };
    let mut diff = format!("# {}\n\n{}\n", proposal.title, proposal.summary);
    if !proposal.why.is_empty() {
        diff.push_str(&format!("\n**Why:** {}\n", proposal.why));
    }
    if !proposal.effort.is_empty() {
        diff.push_str(&format!("\n**Effort:** {}\n", proposal.effort));
    }
    if !path.is_empty() {
        diff.push_str(&format!("\n**Paths:** {path}\n"));
    }
    if let Some(p) = plan {
        diff.push_str("\n## Agreed plan\n");
        diff.push_str(&p);
        diff.push('\n');
    }
    if diff.len() > MAX_PREVIEW_DIFF_BYTES {
        let mut cut = MAX_PREVIEW_DIFF_BYTES;
        while !diff.is_char_boundary(cut) {
            cut -= 1;
        }
        diff.truncate(cut);
        diff.push_str("\n… (truncated)\n");
    }
    Ok(ProposalPreview {
        proposal_id: proposal.id,
        object_id: proposal.object_id,
        title: proposal.title,
        summary: proposal.summary.clone(),
        path,
        status: proposal.status,
        added_lines,
        removed_lines,
        diff,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardFeedArgs {
    pub session_id: String,
    pub limit: Option<i64>,
}

#[tauri::command]
pub fn get_board_feed(
    state: State<'_, AppState>,
    args: BoardFeedArgs,
) -> Result<Vec<crate::persistence::BoardMessage>, AppError> {
    let db = state.db.lock();
    let walk = db
        .get_walk(&args.session_id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
    db.board_feed(&walk.id, args.limit.unwrap_or(50))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCodingPausedArgs {
    pub session_id: String,
    pub paused: bool,
}

/// Pause or resume proposal generation for a coding walk.
#[tauri::command]
pub fn set_coding_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    args: SetCodingPausedArgs,
) -> Result<(), AppError> {
    let db = state.db.lock();
    db.set_coding_paused(&args.session_id, args.paused)?;
    db.set_generation_status(
        &args.session_id,
        if args.paused { Some("paused") } else { None },
    )?;
    drop(db);
    if !args.paused {
        kick_proposal_queue(&app, &state, &args.session_id);
    }
    Ok(())
}

/// Explicitly retry failed generation jobs for the current revision, and a commit that failed.
#[tauri::command]
pub fn retry_generation(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), AppError> {
    let walk = {
        let db = state.db.lock();
        let walk = db
            .get_walk(&session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
        db.reset_failed_generation_jobs(&walk.id, walk.workspace_revision)?;
        walk
    };
    kick_proposal_queue(&app, &state, &walk.id);
    kick_generation(&app, &walk, walk.position_x, walk.position_z);
    Ok(())
}

/// Soft-continue after HEAD moved outside OnlyVibe (idle + clean tree only). Repins the walk
/// and kicks generation for the new snapshot.
#[tauri::command]
pub fn repin_coding_head(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<WalkState, AppError> {
    coding::repin_to_current_head(&state, &session_id)?;
    let walk = {
        let db = state.db.lock();
        db.get_walk(&session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?
    };
    build_walk_state(&app, &state, &walk)
}

#[tauri::command]
pub fn check_git() -> Result<String, AppError> {
    git::check_git_available()
}

#[tauri::command]
pub fn get_opencode_preflight() -> coding::OpenCodePreflight {
    coding::opencode_preflight()
}

#[tauri::command]
pub fn get_openai_key_status(
    state: State<'_, AppState>,
) -> Result<crate::persistence::OpenAiKeyStatus, AppError> {
    Ok(state.openai_key_status())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetOpenAiKeyArgs {
    pub api_key: String,
}

#[tauri::command]
pub fn set_openai_key(
    state: State<'_, AppState>,
    args: SetOpenAiKeyArgs,
) -> Result<crate::persistence::OpenAiKeyStatus, AppError> {
    let key = args.api_key.trim();
    if key.is_empty() {
        return Err(AppError::msg("OpenAI API key cannot be empty"));
    }
    if key.len() < 16 {
        return Err(AppError::msg(
            "That does not look like a valid OpenAI API key",
        ));
    }
    state.set_openai_key(key)
}

#[tauri::command]
pub fn clear_openai_key(
    state: State<'_, AppState>,
) -> Result<crate::persistence::OpenAiKeyStatus, AppError> {
    state.clear_openai_key()
}
