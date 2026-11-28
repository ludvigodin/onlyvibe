use crate::error::{AppError, AppResult};
use crate::git::{self, GitStatus};
use crate::persistence::{Database, RepositoryRow};
use chrono::Utc;
use serde::Serialize;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRepositoryResult {
    pub repository_id: String,
    pub path: String,
    pub branch: String,
    pub status: GitStatus,
    pub authorized_commits: bool,
    pub initialized: bool,
    pub walks: Vec<WalkSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WalkSummary {
    pub id: String,
    pub seed: String,
    pub score: i64,
    pub distance: f64,
    pub updated_at: String,
}

pub fn open_repository(db: &Database, path: &str) -> AppResult<OpenRepositoryResult> {
    let path = Path::new(path);
    let (root_path, initialized) = git::ensure_git_repository(path)?;
    let status = git::inspect_repository(&root_path)?;
    if !status.available {
        return Err(AppError::GitUnavailable(status.message));
    }
    if !status.safe {
        return Err(AppError::InvalidRepository(status.message));
    }
    let root = status
        .root
        .clone()
        .unwrap_or_else(|| root_path.to_string_lossy().to_string());
    let branch = status
        .branch
        .clone()
        .ok_or_else(|| AppError::InvalidRepository("missing branch".into()))?;

    let now = Utc::now().to_rfc3339();
    let existing = db.get_repository_by_path(&root)?;
    let repo_id = existing
        .as_ref()
        .map(|r| r.id.clone())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    db.upsert_repository(&RepositoryRow {
        id: repo_id.clone(),
        path: root.clone(),
        branch: branch.clone(),
        authorized_commits: true,
        created_at: existing
            .as_ref()
            .map(|r| r.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    })?;
    db.set_setting(Database::SETTING_LAST_REPO_PATH, &root)?;

    let walks = db
        .list_walks_for_repo(&repo_id)?
        .into_iter()
        .map(|w| WalkSummary {
            id: w.id,
            seed: w.seed,
            score: w.score,
            distance: w.distance,
            updated_at: w.updated_at,
        })
        .collect();

    Ok(OpenRepositoryResult {
        repository_id: repo_id,
        path: root,
        branch,
        status,
        authorized_commits: true,
        initialized,
        walks,
    })
}

pub fn get_repository_status(db: &Database, repository_id: &str) -> AppResult<GitStatus> {
    let repo = db
        .get_repository(repository_id)?
        .ok_or_else(|| AppError::NotFound("repository not registered".into()))?;
    git::inspect_repository(Path::new(&repo.path))
}
