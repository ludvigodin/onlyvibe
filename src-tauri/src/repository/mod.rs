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
    /// Coding walks previously started in this checkout.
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

/// Strict enrollment for coding walks. Runs Git only (no database) and never initializes a
/// repository. Fails unless the checkout is clean, on a named branch with an existing HEAD.
pub fn enroll_coding_repository(path: &str) -> AppResult<(git::CodingRepoInfo, GitStatus)> {
    let info = git::inspect_coding_repository(Path::new(path))?;
    let status = git::inspect_repository(Path::new(&info.root))?;
    if !status.available {
        return Err(AppError::GitUnavailable(status.message));
    }
    Ok((info, status))
}

/// Classify a folder before open: ready to enroll, empty-folder bootstrap, or rejected.
pub fn probe_coding_path(path: &str) -> AppResult<git::CodingPathProbe> {
    git::probe_coding_path(Path::new(path))
}

/// Explicit bootstrap for an empty (or unborn) folder: write `idea.txt`, init if needed,
/// initial commit, then the same enrollment identity as `enroll_coding_repository`.
pub fn bootstrap_coding_repository(
    path: &str,
    description: &str,
) -> AppResult<(git::CodingRepoInfo, GitStatus)> {
    let info = git::bootstrap_coding_repository(Path::new(path), description)?;
    let status = git::inspect_repository(Path::new(&info.root))?;
    if !status.available {
        return Err(AppError::GitUnavailable(status.message));
    }
    Ok((info, status))
}

/// Register an enrolled checkout. Opening is not authorization: the write/commit grant lives on
/// the walk (consents).
pub fn register_coding_repository(
    db: &Database,
    info: &git::CodingRepoInfo,
    status: GitStatus,
) -> AppResult<OpenRepositoryResult> {
    let now = Utc::now().to_rfc3339();
    let existing = db.get_repository_by_path(&info.root)?;
    let repo_id = existing
        .as_ref()
        .map(|r| r.id.clone())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let repo = RepositoryRow {
        id: repo_id,
        path: info.root.clone(),
        branch: info.branch.clone(),
        created_at: existing
            .as_ref()
            .map(|r| r.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    };
    db.upsert_repository(&repo)?;
    open_result(db, &repo, status)
}

/// Re-open an already registered checkout when resuming a session. Resuming does not require a
/// clean tree (applied-but-uncommitted edits are expected); each walk revalidates the checkout
/// before it generates, applies or commits.
pub fn resume_registered_repository(db: &Database, path: &str) -> AppResult<OpenRepositoryResult> {
    let repo = db
        .get_repository_by_path(path)?
        .ok_or_else(|| AppError::NotFound("repository not registered".into()))?;
    let status = git::inspect_repository(Path::new(&repo.path))?;
    if !status.available {
        return Err(AppError::GitUnavailable(status.message));
    }
    open_result(db, &repo, status)
}

fn open_result(
    db: &Database,
    repo: &RepositoryRow,
    status: GitStatus,
) -> AppResult<OpenRepositoryResult> {
    let walks = db
        .list_walks_for_repo(&repo.id)?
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
        repository_id: repo.id.clone(),
        path: repo.path.clone(),
        branch: repo.branch.clone(),
        status,
        walks,
    })
}

pub fn get_repository_status(db: &Database, repository_id: &str) -> AppResult<GitStatus> {
    let repo = db
        .get_repository(repository_id)?
        .ok_or_else(|| AppError::NotFound("repository not registered".into()))?;
    git::inspect_repository(Path::new(&repo.path))
}
