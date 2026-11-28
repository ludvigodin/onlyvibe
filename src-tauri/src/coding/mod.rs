//! Walk-to-code core: bounded context -> validated proposals -> journaled apply -> ledger commit.
//!
//! Lock order everywhere: repository lock first, then short SQLite transactions. The database
//! mutex is never held across Git/file IO or network calls.

pub mod apply;
pub mod commit;
pub mod context;
pub mod provider;
#[cfg(test)]
mod tests;

use crate::error::{AppError, AppResult};
use crate::git;
use crate::persistence::{CodeProposalRow, RepositoryRow, WalkRow};
use crate::state::{now_rfc3339, AppState};
use crate::world;
use provider::{CodeProvider, FixtureCodeProvider, OpenAiCodeProvider};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// Proposals kept ready near the player (replenished after apply/commit).
pub const TARGET_READY_PROPOSALS: i64 = 3;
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

/// Revalidate checkout identity and ownership before generation, apply, and commit:
/// canonical root, pinned branch ref, expected HEAD, no Git operation, a clean index, every dirty
/// path owned by the ledger (plus `ledger`'s exact content hashes on disk).
pub fn check_workspace(
    repo_path: &str,
    walk: &WalkRow,
    ledger: &BTreeMap<String, String>,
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
        // Allow ledger-owned in-place edits even when the IDE staged them (`M ` / `MM`).
        // Content must still match the ledger hash below.
        if !entry.is_in_place_modification() || !ledger.contains_key(&entry.path) {
            return Err(AppError::UnsafeGitState(format!(
                "unexpected change outside OnlyVibe: {} ({}{})",
                entry.path, entry.x, entry.y
            )));
        }
        dirty_paths.insert(entry.path);
    }
    for (path, expected_hash) in ledger {
        let bytes = context::read_regular_file(root, path, context::MAX_FILE_BYTES * 2)?;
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
    state.with_repo_lock(&repo.path, || reconcile_walk(state, walk_id).map(|_| ()))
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
    if let Some(msg) = reconcile_walk(state, walk_id)? {
        return Err(AppError::UnsafeGitState(format!(
            "cannot continue on the new HEAD while recovery is blocked: {msg}"
        )));
    }
    let walk = {
        let db = state.db.lock();
        if !db.unfinished_applications(walk_id)?.is_empty() {
            return Err(AppError::UnsafeGitState(
                "unfinished apply journals are still open; recover or leave this walk first".into(),
            ));
        }
        db.get_walk(walk_id)?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?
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
    if head == expected_head {
        return Ok(head);
    }
    if let Some(op) = git::operation_in_progress(&root)? {
        return Err(AppError::UnsafeGitState(format!("a {op} is in progress")));
    }
    let entries = git::status_entries(&root)?;
    if !entries.is_empty() {
        return Err(AppError::UnsafeGitState(format!(
            "working tree is not clean ({} changed path(s)); commit or restore them, or leave walk and start fresh",
            entries.len()
        )));
    }
    // Clean tree + new HEAD: just move the pin (and drop any ledger that is already in HEAD).
    let now = now_rfc3339();
    let db = state.db.lock();
    db.repin_walk_head(walk_id, &head, &now)?;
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

/// Choose the configured provider: fixture (env) or OpenAI with the secure key.
fn select_provider(state: &AppState, walk_id: &str) -> Option<Box<dyn CodeProvider>> {
    if provider::fixture_selected() {
        return Some(Box::new(FixtureCodeProvider));
    }
    match state.get_openai_key() {
        Some(key) => Some(Box::new(OpenAiCodeProvider::new(key))),
        None => {
            let db = state.db.lock();
            let _ = db.set_generation_status(walk_id, Some("needs_openai_key"));
            None
        }
    }
}

/// Generate proposals if the walk needs them. Safe to call often: it is gated by cheap checks,
/// coalesced per walk, and never fabricates when the provider fails.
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
        if db.ready_proposal_count(walk_id, walk.workspace_revision)? >= TARGET_READY_PROPOSALS {
            return Ok(GenerationOutcome::Skipped("enough ready"));
        }
    }
    let Some(provider) = select_provider(state, walk_id) else {
        return Ok(GenerationOutcome::Skipped("needs key"));
    };
    generate_with(state, walk_id, x, z, provider.as_ref())
}

/// Core generation job with an injectable provider.
pub fn generate_with(
    state: &AppState,
    walk_id: &str,
    x: f64,
    z: f64,
    provider: &dyn CodeProvider,
) -> AppResult<GenerationOutcome> {
    let Some(_slot) = state.try_begin_generation(walk_id) else {
        return Ok(GenerationOutcome::Skipped("busy"));
    };
    let (walk, repo) = load_walk_and_repo(state, walk_id)?;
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
            db.ready_proposal_count(walk_id, revision)?,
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
            ready == 0,
        )?;
        if claimed.is_some() {
            db.set_generation_status(walk_id, Some("generating"))?;
        }
        claimed
    };
    let Some(job_id) = job_id else {
        return Ok(GenerationOutcome::Skipped("job not claimable"));
    };

    let want = (TARGET_READY_PROPOSALS - ready).clamp(1, provider::MAX_PROPOSALS as i64) as usize;
    let result = run_generation(state, &walk, &repo, x, z, want, provider);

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

fn run_generation(
    state: &AppState,
    walk: &WalkRow,
    repo: &RepositoryRow,
    x: f64,
    z: f64,
    want: usize,
    provider: &dyn CodeProvider,
) -> AppResult<usize> {
    // 1. Snapshot under the repo lock (Git/file IO); released before any network call.
    let ctx = state.with_repo_lock(&repo.path, || {
        let walk = sync_head_if_clean(state, walk)?;
        let (ledger, recent, ideas) = {
            let db = state.db.lock();
            let ledger = db.applied_ledger(&walk.id)?;
            let recent = db
                .applied_uncommitted_applications(&walk.id)?
                .into_iter()
                .filter_map(|a| db.get_proposal(&a.proposal_id).ok().flatten())
                .map(|p| p.title)
                .collect::<Vec<_>>();
            (ledger, recent, db.ready_proposal_titles(&walk.id)?)
        };
        let check = check_workspace(&repo.path, &walk, &ledger)?;
        let ctx = context::build_context(
            Path::new(&repo.path),
            &walk.seed,
            walk.workspace_revision,
            &check.head,
            &check.branch_ref,
            recent,
            ideas,
        )?;
        if ctx.files.is_empty() {
            return Err(AppError::msg(
                "no approved source files to propose edits for (need a tracked .txt/.md/source file)",
            ));
        }
        Ok(ctx)
    })?;

    // 2. Provider call with no locks held.
    let raws = provider.generate(&ctx, want)?;
    let validated = provider::validate_candidates(&ctx, raws, want);
    if validated.is_empty() {
        return Err(AppError::msg("the provider returned no valid proposals"));
    }

    // 3. Persist atomically; discard if the workspace moved on while we were waiting.
    let model = provider.name();
    let now = now_rfc3339();
    let db = state.db.lock();
    let Some(fresh) = db.get_walk(&walk.id)? else {
        return Ok(0);
    };
    if fresh.workspace_revision != ctx.revision
        || fresh.coding_paused
        || !fresh.consent_upload
    {
        return Ok(0);
    }
    let mut occupied: Vec<(f64, f64)> = db
        .objects_near(&walk.id, x, z, world::GENERATION_RADIUS)?
        .iter()
        .filter(|o| o.object_type == "action" || !o.collected)
        .map(|o| (o.position_x, o.position_z))
        .collect();
    let mut inserted = 0;
    for v in validated {
        let proposal_id = world::stable_id(
            &walk.id,
            &[
                "proposal",
                &ctx.revision.to_string(),
                &v.path,
                &v.after_hash,
            ],
        );
        let Some(object) =
            world::place_proposal_object(&db, &fresh, &proposal_id, &v.title, x, z, &occupied)?
        else {
            continue;
        };
        let row = CodeProposalRow {
            id: proposal_id,
            object_id: object.id.clone(),
            walk_id: walk.id.clone(),
            base_revision: ctx.revision,
            base_head: ctx.head.clone(),
            title: v.title,
            summary: v.summary,
            path: v.path,
            before_hash: v.before_hash,
            after_hash: v.after_hash,
            before_bytes: v.before_bytes,
            replacement_bytes: v.replacement_bytes,
            added_lines: v.added_lines,
            removed_lines: v.removed_lines,
            model: model.clone(),
            context_digest: ctx.digest.clone(),
            status: "ready".into(),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        if db.insert_ready_proposal(&row, &object)? {
            occupied.push((object.position_x, object.position_z));
            inserted += 1;
        }
    }
    Ok(inserted)
}
