//! Walk-to-code core across three layers:
//! Agents (recommend / implement / verify) → Vibe (UI collect) → Council (plan / schedule / commit).
//!
//! Lock order everywhere: repository lock first, then short SQLite transactions. The database
//! mutex is never held across Git/file IO or network calls (except collect, which runs council
//! under the repo lock for fixture/tests; OpenAI turns release briefly via board-only DB work).

pub mod agents;
pub mod context;
pub mod council;
pub mod recovery;

/// Compat: agent modules were previously top-level under `coding`.
#[allow(unused_imports)] // re-exported for stable call sites / tests
pub use agents::{diversity, implement, llm, recommender, verify};
/// Compat: collect/apply entrypoints live under the Council Layer.
pub use council::apply;
/// Compat: commit acceptance lives under the Council Layer.
pub use council::commit;

#[cfg(test)]
mod tests;

use crate::error::{AppError, AppResult};
use crate::git;
use crate::persistence::{RepositoryRow, WalkRow};
use crate::state::{now_rfc3339, AppState};
use crate::world;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Duration;

/// Ready proposals to keep within reach of the player.
pub const TARGET_READY_PROPOSALS: i64 = 10;
const GENERATION_MAX_ATTEMPTS: i64 = 3;
const GENERATION_COOLDOWN_SECS: i64 = 30;
const GENERATION_STALE_RUNNING_SECS: i64 = 180;

pub(crate) fn load_walk_and_repo(
    state: &AppState,
    walk_id: &str,
) -> AppResult<(WalkRow, RepositoryRow)> {
    let db = state.db.lock();
    let walk = db
        .get_walk(walk_id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
    let repo = db
        .get_repository(&walk.repository_id)?
        .ok_or_else(|| AppError::NotFound("repository not found".into()))?;
    Ok((walk, repo))
}

// ---------------------------------------------------------------------------- workspace checks

#[derive(Debug, Clone)]
pub struct WorkspaceCheck {
    pub head: String,
    pub branch_ref: String,
    /// Paths that differ from HEAD (all verified to be owned by the ledger).
    pub dirty_paths: HashSet<String>,
}

fn path_covered_by_locks(path: &str, locks: &HashSet<String>) -> bool {
    locks.iter().any(|lock| {
        lock == "."
            || lock == path
            || path.starts_with(&(lock.trim_end_matches('/').to_string() + "/"))
    })
}

/// Revalidate checkout identity and ownership before generation, collect, and commit.
/// In-place edits and new files must be on the ledger or covered by active board locks.
pub fn check_workspace(
    repo_path: &str,
    walk: &WalkRow,
    ledger: &BTreeMap<String, String>,
    locks: &HashSet<String>,
) -> AppResult<WorkspaceCheck> {
    let root = Path::new(repo_path);
    let toplevel = git::run_git_utf8(Some(root), &["rev-parse", "--show-toplevel"])
        .map_err(|_| AppError::UnsafeGitState("repository is no longer available".into()))?;
    let canon_top = std::path::PathBuf::from(&toplevel).canonicalize()?;
    if canon_top != root.canonicalize()? {
        return Err(AppError::UnsafeGitState("repository root changed".into()));
    }
    let pinned_ref = walk
        .pinned_ref
        .as_deref()
        .ok_or_else(|| AppError::UnsafeGitState("walk has no pinned branch".into()))?;
    let expected_head = walk
        .expected_head
        .as_deref()
        .ok_or_else(|| AppError::UnsafeGitState("walk has no pinned HEAD".into()))?;
    let branch_ref = git::head_ref(root)?;
    if branch_ref != pinned_ref {
        return Err(AppError::UnsafeGitState(format!(
            "branch changed outside OnlyVibe (expected {pinned_ref}, found {branch_ref})"
        )));
    }
    let head = git::head_commit(root)?;
    if head != expected_head {
        return Err(AppError::UnsafeGitState(
            "HEAD changed outside OnlyVibe; reconcile manually".into(),
        ));
    }
    if let Some(op) = git::operation_in_progress(root)? {
        return Err(AppError::UnsafeGitState(format!("a {op} is in progress")));
    }
    let mut dirty_paths = HashSet::new();
    for entry in git::status_entries(root)? {
        let owned = ledger.contains_key(&entry.path) || path_covered_by_locks(&entry.path, locks);
        if !entry.is_ownable() || !owned {
            return Err(AppError::UnsafeGitState(format!(
                "unexpected change outside OnlyVibe: {} ({}{})",
                entry.path, entry.x, entry.y
            )));
        }
        dirty_paths.insert(entry.path);
    }
    for (path, expected_hash) in ledger {
        let bytes = context::read_owned_file(root, path)?;
        if &git::sha256_hex(&bytes) != expected_hash {
            return Err(AppError::UnsafeGitState(format!(
                "{path} was modified outside OnlyVibe"
            )));
        }
    }
    Ok(WorkspaceCheck {
        head,
        branch_ref,
        dirty_paths,
    })
}

// ---------------------------------------------------------------------------- recovery

/// Reconcile unfinished apply journals and commit batches. Caller must hold the repo lock.
/// Returns a user-facing message when recovery is blocked (state is preserved, nothing is
/// discarded); `None` when the walk is consistent.
pub fn reconcile_walk(state: &AppState, walk_id: &str) -> AppResult<Option<String>> {
    let mut blocked = apply::reconcile_applications(state, walk_id)?;
    if blocked.is_none() {
        blocked = commit::reconcile_batches(state, walk_id)?;
    }
    let db = state.db.lock();
    db.set_recovery_status(walk_id, blocked.as_deref())?;
    Ok(blocked)
}

/// Reconcile interrupted work when a walk is (re)loaded. Recovery persists its status on the
/// walk and blocks further mutation if the state is ambiguous.
pub fn reconcile_on_resume(state: &AppState, walk_id: &str) -> AppResult<()> {
    let (_walk, repo) = load_walk_and_repo(state, walk_id)?;
    state.try_with_repo_lock(&repo.path, Duration::ZERO, || {
        reconcile_walk(state, walk_id)
    })?;
    Ok(())
}

/// Soft-continue when HEAD moved outside OnlyVibe and the working tree is clean on the pinned
/// branch. Repins `expected_head`, clears a clean-tree ledger, bumps revision, stales proposals.
/// Callers that already hold the repo lock should use [`repin_to_current_head_locked`].
pub fn repin_to_current_head(state: &AppState, walk_id: &str) -> AppResult<String> {
    let (_walk, repo) = load_walk_and_repo(state, walk_id)?;
    state.with_repo_lock(&repo.path, || repin_to_current_head_locked(state, walk_id))
}

/// Like [`repin_to_current_head`], but the caller already holds the repository lock.
/// When the tree is clean, HEAD is moved automatically — no manual reconcile step.
pub fn repin_to_current_head_locked(state: &AppState, walk_id: &str) -> AppResult<String> {
    // Finish our own commit if it landed. A batch that stays open is abandoned below, once the
    // clean tree proves that none of its edits are left to commit.
    reconcile_walk(state, walk_id)?;
    let (walk, batch_open) = {
        let db = state.db.lock();
        if !db.unfinished_applications(walk_id)?.is_empty() {
            return Err(AppError::UnsafeGitState(
                "unfinished apply journals are still open; recover or leave this walk first".into(),
            ));
        }
        let walk = db
            .get_walk(walk_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
        (walk, !db.open_commit_batches(walk_id)?.is_empty())
    };
    let pinned_ref = walk
        .pinned_ref
        .as_deref()
        .ok_or_else(|| AppError::UnsafeGitState("walk has no pinned branch".into()))?;
    let expected_head = walk
        .expected_head
        .as_deref()
        .ok_or_else(|| AppError::UnsafeGitState("walk has no pinned HEAD".into()))?;
    let root = {
        let db = state.db.lock();
        let repo = db
            .get_repository(&walk.repository_id)?
            .ok_or_else(|| AppError::NotFound("repository not found".into()))?;
        std::path::PathBuf::from(repo.path)
    };
    let branch_ref = git::head_ref(&root)?;
    if branch_ref != pinned_ref {
        return Err(AppError::UnsafeGitState(format!(
            "branch changed outside OnlyVibe (expected {pinned_ref}, found {branch_ref}); leave walk and start a new one"
        )));
    }
    let head = git::head_commit(&root)?;
    let entries = git::status_entries(&root)?;
    if head == expected_head && !(batch_open && entries.is_empty()) {
        return Ok(head);
    }
    if let Some(op) = git::operation_in_progress(&root)? {
        return Err(AppError::UnsafeGitState(format!("a {op} is in progress")));
    }
    if !entries.is_empty() {
        return Err(AppError::UnsafeGitState(format!(
            "working tree is not clean ({} changed path(s)); commit or restore them, or leave walk and start fresh",
            entries.len()
        )));
    }
    // Clean tree: move the pin, and drop any ledger or open batch that has nothing left to commit.
    let now = now_rfc3339();
    let db = state.db.lock();
    db.repin_walk_head(walk_id, &head, &now)?;
    state.note_outside_change(walk_id);
    Ok(head)
}

/// If HEAD drifted on a clean tree, repin silently and return the refreshed walk.
pub(crate) fn sync_head_if_clean(state: &AppState, walk: &WalkRow) -> AppResult<WalkRow> {
    let expected = walk.expected_head.as_deref();
    let root = {
        let db = state.db.lock();
        let repo = db
            .get_repository(&walk.repository_id)?
            .ok_or_else(|| AppError::NotFound("repository not found".into()))?;
        std::path::PathBuf::from(repo.path)
    };
    let Ok(head) = git::head_commit(&root) else {
        return Ok(walk.clone());
    };
    if expected == Some(head.as_str()) {
        return Ok(walk.clone());
    }
    // Only auto-move when the folder itself has no local changes.
    if !git::status_entries(&root)?.is_empty() {
        return Ok(walk.clone());
    }
    repin_to_current_head_locked(state, &walk.id)?;
    let db = state.db.lock();
    db.get_walk(&walk.id)?
        .ok_or_else(|| AppError::NotFound("walk not found".into()))
}

// ---------------------------------------------------------------------------- generation

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenerationOutcome {
    Skipped(&'static str),
    Generated(usize),
    Failed(String),
}

/// Generate recommendations if the walk needs them.
pub fn generate_if_needed(
    state: &AppState,
    walk_id: &str,
    x: f64,
    z: f64,
) -> AppResult<GenerationOutcome> {
    {
        let db = state.db.lock();
        let Some(walk) = db.get_walk(walk_id)? else {
            return Ok(GenerationOutcome::Skipped("no walk"));
        };
        if !walk.consent_upload {
            return Ok(GenerationOutcome::Skipped("not eligible"));
        }
        if walk.coding_paused {
            db.set_generation_status(walk_id, Some("paused"))?;
            return Ok(GenerationOutcome::Skipped("paused"));
        }
        // Drop ready ideas that drifted into deep fog so the ring can refill endlessly.
        let now = now_rfc3339();
        let _ = db.cull_far_ready_proposals(walk_id, x, z, world::GENERATION_RADIUS + 4.0, &now)?;
        let ready = db.ready_proposal_count_near(
            walk_id,
            walk.workspace_revision,
            x,
            z,
            world::PROPOSAL_REFILL_RADIUS,
        )?;
        if ready >= TARGET_READY_PROPOSALS {
            return Ok(GenerationOutcome::Skipped("enough ready"));
        }
        // No hard refill cooldown: the flow mote slows to match buffer/loading instead.
        if !agents::llm::fixture_agents() && state.get_openai_key().is_none() {
            let _ = db.set_generation_status(walk_id, Some("needs_openai_key"));
            return Ok(GenerationOutcome::Skipped("needs key"));
        }
    }
    generate_with(state, walk_id, x, z)
}

/// Core recommender job.
pub fn generate_with(
    state: &AppState,
    walk_id: &str,
    x: f64,
    z: f64,
) -> AppResult<GenerationOutcome> {
    let Some(_slot) = state.try_begin_generation(walk_id) else {
        return Ok(GenerationOutcome::Skipped("busy"));
    };
    let (walk, _repo) = load_walk_and_repo(state, walk_id)?;
    if !walk.consent_upload || walk.coding_paused {
        return Ok(GenerationOutcome::Skipped("not eligible"));
    }
    if walk.recovery_status.is_some() {
        return Ok(GenerationOutcome::Skipped("recovery needed"));
    }
    let revision = walk.workspace_revision;
    let (ready, unfinished) = {
        let db = state.db.lock();
        (
            db.ready_proposal_count_near(walk_id, revision, x, z, world::PROPOSAL_REFILL_RADIUS)?,
            db.unfinished_applications(walk_id)?.len(),
        )
    };
    if ready >= TARGET_READY_PROPOSALS {
        return Ok(GenerationOutcome::Skipped("enough ready"));
    }
    if unfinished > 0 {
        return Ok(GenerationOutcome::Skipped("recovery needed"));
    }
    let (chunk_x, chunk_z) = world::chunk_coords(x, z);
    let job_id = {
        let db = state.db.lock();
        let claimed = db.claim_generation_job(
            walk_id,
            revision,
            chunk_x,
            chunk_z,
            &now_rfc3339(),
            GENERATION_MAX_ATTEMPTS,
            GENERATION_STALE_RUNNING_SECS,
            // Reclaim whenever the fog ring is under target (endless refill).
            ready < TARGET_READY_PROPOSALS,
        )?;
        if claimed.is_some() {
            db.set_generation_status(walk_id, Some("generating"))?;
        }
        claimed
    };
    let Some(job_id) = job_id else {
        return Ok(GenerationOutcome::Skipped("job not claimable"));
    };

    let result = agents::recommender::run(
        state,
        walk_id,
        x,
        z,
        (TARGET_READY_PROPOSALS - ready).clamp(1, 3) as usize,
    );

    let now = now_rfc3339();
    let db = state.db.lock();
    match result {
        Ok(count) => {
            db.finish_generation_job(&job_id, "done", None, None, &now)?;
            db.set_generation_status(walk_id, if count > 0 { Some("ready") } else { None })?;
            Ok(GenerationOutcome::Generated(count))
        }
        Err(e) => {
            let message = e.to_string();
            let retry_after = (chrono::Utc::now()
                + chrono::Duration::seconds(GENERATION_COOLDOWN_SECS))
            .to_rfc3339();
            db.finish_generation_job(&job_id, "failed", Some(&message), Some(&retry_after), &now)?;
            db.set_generation_status(walk_id, Some(&format!("error: {message}")))?;
            Ok(GenerationOutcome::Failed(message))
        }
    }
}

/// Startup / walk preflight for the OpenCode implementer CLI.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodePreflight {
    /// When true, OpenCode is not required (`ONLYVIBE_CODE_PROVIDER=fixture`).
    pub fixture_mode: bool,
    pub available: bool,
    /// Resolved binary when available (override or PATH).
    pub path: Option<String>,
}

pub fn opencode_preflight() -> OpenCodePreflight {
    if agents::llm::fixture_agents() {
        return OpenCodePreflight {
            fixture_mode: true,
            available: true,
            path: None,
        };
    }
    match agents::implement::which_opencode() {
        Some(path) => OpenCodePreflight {
            fixture_mode: false,
            available: true,
            path: Some(path.to_string_lossy().into_owned()),
        },
        None => OpenCodePreflight {
            fixture_mode: false,
            available: false,
            path: None,
        },
    }
}

pub fn note_missing_opencode(state: &AppState, walk_id: &str) {
    if agents::llm::fixture_agents() {
        return;
    }
    if agents::implement::which_opencode().is_some() {
        return;
    }
    let db = state.db.lock();
    let _ = db.set_generation_status(walk_id, Some("needs_opencode"));
}
