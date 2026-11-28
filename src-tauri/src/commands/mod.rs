use crate::actions;
use crate::error::AppError;
use crate::git;
use crate::persistence::{Database, WalkRow};
use crate::repository::{self, OpenRepositoryResult};
use crate::state::{now_rfc3339, AppState};
use crate::world::{self, WorldObjectDto};
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRepositoryArgs {
    pub path: String,
}

#[tauri::command]
pub fn open_repository(
    state: State<'_, AppState>,
    args: OpenRepositoryArgs,
) -> Result<OpenRepositoryResult, AppError> {
    let db = state.db.lock();
    repository::open_repository(&db, &args.path)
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
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConstants {
    pub speed: f64,
    pub visibility_radius: f64,
    pub generation_radius: f64,
    pub collection_radius: f64,
    pub chunk_size: f64,
    pub text_reward: i64,
    pub commit_reward: i64,
}

fn constants() -> GameConstants {
    GameConstants {
        speed: world::PLAYER_SPEED,
        visibility_radius: world::VISIBILITY_RADIUS,
        generation_radius: world::GENERATION_RADIUS,
        collection_radius: world::COLLECTION_RADIUS,
        chunk_size: world::CHUNK_SIZE,
        text_reward: world::TEXT_REWARD,
        commit_reward: world::COMMIT_REWARD,
    }
}

fn build_walk_state(
    state: &AppState,
    walk: &WalkRow,
) -> Result<WalkState, AppError> {
    let db = state.db.lock();
    let repo = db
        .get_repository(&walk.repository_id)?
        .ok_or_else(|| AppError::NotFound("repository not found".into()))?;
    let _ = actions::reconcile_pending(&db, &walk.id, &repo.path);
    let objects = world::ensure_chunks_around(
        &db,
        &state.semantic,
        &walk.id,
        &walk.seed,
        walk.position_x,
        walk.position_z,
        true,
    )?;
    let pending_count = db.pending_collections(&walk.id)?.len() as i64;
    Ok(WalkState {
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
    })
}

#[tauri::command]
pub fn create_walk(
    state: State<'_, AppState>,
    args: CreateWalkArgs,
) -> Result<WalkState, AppError> {
    let seed = args.seed.trim().to_string();
    if seed.is_empty() {
        return Err(AppError::msg("Seed word or sentence is required"));
    }
    let now = now_rfc3339();
    let walk = WalkRow {
        id: Uuid::new_v4().to_string(),
        repository_id: args.repository_id,
        seed,
        score: 0,
        distance: 0.0,
        position_x: 0.0,
        position_y: 0.0,
        position_z: 0.0,
        created_at: now.clone(),
        updated_at: now,
    };
    let repo_path = {
        let db = state.db.lock();
        let repo = db
            .get_repository(&walk.repository_id)?
            .ok_or_else(|| AppError::NotFound("repository not registered".into()))?;
        db.create_walk(&walk)?;
        repo.path
    };
    let walk_state = build_walk_state(&state, &walk)?;
    {
        let db = state.db.lock();
        db.remember_session(&repo_path, &walk.id)?;
    }
    Ok(walk_state)
}

#[tauri::command]
pub fn load_walk(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<WalkState, AppError> {
    let walk = {
        let db = state.db.lock();
        db.get_walk(&session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?
    };
    let walk_state = build_walk_state(&state, &walk)?;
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
pub fn resume_last_session(state: State<'_, AppState>) -> Result<StartupSession, AppError> {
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

    let repository = match {
        let db = state.db.lock();
        repository::open_repository(&db, &path)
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

    match build_walk_state(&state, &walk_row) {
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

#[tauri::command]
pub fn generate_chunk(
    state: State<'_, AppState>,
    args: GenerateChunkArgs,
) -> Result<Vec<WorldObjectDto>, AppError> {
    let db = state.db.lock();
    let walk = db
        .get_walk(&args.session_id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
    world::ensure_chunks_around(
        &db,
        &state.semantic,
        &walk.id,
        &walk.seed,
        args.position[0],
        args.position[2],
        true,
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectObjectArgs {
    pub session_id: String,
    pub object_id: String,
}

#[tauri::command]
pub fn collect_object(
    state: State<'_, AppState>,
    args: CollectObjectArgs,
) -> Result<crate::persistence::CollectResult, AppError> {
    let db = state.db.lock();
    db.collect_object(&args.session_id, &args.object_id, &now_rfc3339())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteActionArgs {
    pub session_id: String,
    pub action_id: String,
}

#[tauri::command]
pub fn execute_action(
    state: State<'_, AppState>,
    args: ExecuteActionArgs,
) -> Result<actions::ExecuteActionResult, AppError> {
    let repo_path = {
        let db = state.db.lock();
        let walk = db
            .get_walk(&args.session_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
        let repo = db
            .get_repository(&walk.repository_id)?
            .ok_or_else(|| AppError::NotFound("repository not found".into()))?;
        repo.path
    };
    state.with_repo_lock(&repo_path, || {
        let db = state.db.lock();
        actions::execute_action(&db, &args.session_id, &args.action_id)
    })
}

#[tauri::command]
pub fn check_git() -> Result<String, AppError> {
    git::check_git_available()
}

#[tauri::command]
pub fn get_openai_key_status(
    state: State<'_, AppState>,
) -> Result<crate::persistence::OpenAiKeyStatus, AppError> {
    let db = state.db.lock();
    db.openai_key_status()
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
        return Err(AppError::msg("That does not look like a valid OpenAI API key"));
    }
    let db = state.db.lock();
    db.set_setting(Database::SETTING_OPENAI_API_KEY, key)?;
    db.openai_key_status()
}

#[tauri::command]
pub fn clear_openai_key(
    state: State<'_, AppState>,
) -> Result<crate::persistence::OpenAiKeyStatus, AppError> {
    let db = state.db.lock();
    db.delete_setting(Database::SETTING_OPENAI_API_KEY)?;
    db.openai_key_status()
}
