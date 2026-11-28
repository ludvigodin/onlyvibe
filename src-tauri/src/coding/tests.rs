//! End-to-end coding loop tests against real temporary Git repositories and the fixture provider.

use super::apply::{apply_proposal, apply_proposal_with, Fault};
use super::commit::{execute_coding_commit, execute_coding_commit_with, CommitFault};
use super::provider::{CodeProvider, FixtureCodeProvider, RawProposal};
use super::*;
use crate::persistence::{Database, WalkRow};
use crate::repository;
use crate::world::{self, stable_id};
use std::fs;
use std::process::Command;
use tempfile::TempDir;

struct Fixture {
    _db_dir: TempDir,
    repo_dir: TempDir,
    state: AppState,
    walk_id: String,
    action_id: String,
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_fixture_repo() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    git(p, &["config", "user.name", "OnlyVibe Test"]);
    git(p, &["config", "user.email", "test@onlyvibe.local"]);
    fs::create_dir_all(p.join("src")).unwrap();
    fs::write(p.join("src/a.rs"), "fn a() {}\n").unwrap();
    fs::write(p.join("src/b.ts"), "export const b = 1;\n").unwrap();
    fs::write(p.join("README.md"), "# Fixture\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "init"]);
    dir
}

fn setup() -> Fixture {
    let repo_dir = init_fixture_repo();
    let db_dir = tempfile::tempdir().unwrap();
    let mut state = AppState::new(db_dir.path().join("test.db")).unwrap();
    state.keychain_enabled = false;

    let repo_path = repo_dir.path().to_string_lossy().to_string();
    let (info, status) = repository::enroll_coding_repository(&repo_path).unwrap();
    let now = now_rfc3339();
    let walk_id = "coding-walk".to_string();
    let action_id = stable_id(&walk_id, &["action:commit:home"]);
    {
        let db = state.db.lock();
        let reg = repository::register_coding_repository(&db, &info, status).unwrap();
        let walk = WalkRow::new_coding(
            walk_id.clone(),
            reg.repository_id,
            "improve navigation".into(),
            info.branch_ref.clone(),
            info.head.clone(),
            &now,
        );
        db.create_walk(&walk).unwrap();
        world::ensure_for_walk(&db, &walk, 0.0, 0.0).unwrap();
    }
    Fixture {
        _db_dir: db_dir,
        repo_dir,
        state,
        walk_id,
        action_id,
    }
}

impl Fixture {
    fn repo(&self) -> &Path {
        self.repo_dir.path()
    }

    fn walk(&self) -> WalkRow {
        self.state.db.lock().get_walk(&self.walk_id).unwrap().unwrap()
    }

    fn generate(&self) -> GenerationOutcome {
        generate_with(&self.state, &self.walk_id, 0.0, 0.0, &FixtureCodeProvider).unwrap()
    }

    /// Object id of the ready proposal editing `path`.
    fn object_for(&self, path: &str) -> String {
        let db = self.state.db.lock();
        db.proposal_meta_for_walk(&self.walk_id)
            .unwrap()
            .into_iter()
            .find(|(_, m)| m.path == path)
            .map(|(object_id, _)| object_id)
            .unwrap_or_else(|| panic!("no proposal for {path}"))
    }

    fn apply(&self, path: &str) -> apply::ApplyResult {
        let object = self.object_for(path);
        apply_proposal(&self.state, &self.walk_id, &object).unwrap()
    }

    fn commit(&self) -> commit::ExecuteActionResult {
        execute_coding_commit(&self.state, &self.walk_id, &self.action_id).unwrap()
    }

    fn reconcile(&self) -> Option<String> {
        let (_, repo) = load_walk_and_repo(&self.state, &self.walk_id).unwrap();
        self.state
            .with_repo_lock(&repo.path, || reconcile_walk(&self.state, &self.walk_id))
            .unwrap()
    }

    fn portal_status(&self) -> Option<String> {
        self.state
            .db
            .lock()
            .get_object(&self.action_id)
            .unwrap()
            .unwrap()
            .status
    }
}

#[test]
fn fixture_generation_creates_ready_proposals_without_touching_the_repo() {
    let f = setup();
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    // Walking past (never applying) changes nothing: files, index and HEAD stay pristine.
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
    assert_eq!(fs::read_to_string(f.repo().join("src/a.rs")).unwrap(), "fn a() {}\n");
    let db = f.state.db.lock();
    let walk = db.get_walk(&f.walk_id).unwrap().unwrap();
    assert_eq!(walk.score, 0);
    assert_eq!(db.ready_proposal_count(&f.walk_id, 0).unwrap(), 3);
    // DTOs expose preview metadata, not payloads, and the Commit portal is present.
    let objects = world::ensure_for_walk(&db, &walk, 0.0, 0.0).unwrap();
    assert!(objects.iter().any(|o| o.object_type == "action"));
    let proposal = objects.iter().find(|o| o.object_type == "proposal").unwrap();
    assert!(proposal.proposal_id.is_some() && proposal.path.is_some());
    assert_eq!(proposal.added_lines, Some(1));
    // Spawn area stays clear.
    for o in objects.iter().filter(|o| o.object_type == "proposal") {
        assert!(o.position[0].hypot(o.position[2]) >= world::SPAWN_CLEAR_RADIUS);
    }
}

#[test]
fn apply_writes_file_awards_once_and_leaves_head_unchanged() {
    let f = setup();
    f.generate();
    let head_before = git(f.repo(), &["rev-parse", "HEAD"]);
    let object = f.object_for("src/a.rs");

    let first = apply_proposal(&f.state, &f.walk_id, &object).unwrap();
    assert!(first.success && first.applied, "{}", first.message);
    assert_eq!(first.points_awarded, world::PROPOSAL_REWARD);
    assert_eq!(first.pending_count, Some(1));

    let content = fs::read_to_string(f.repo().join("src/a.rs")).unwrap();
    assert!(content.starts_with("fn a() {}\n// onlyvibe fixture edit r0"));
    assert_eq!(git(f.repo(), &["rev-parse", "HEAD"]), head_before);
    assert!(git(f.repo(), &["diff", "--cached", "--name-only"]).is_empty());
    assert_eq!(git(f.repo(), &["diff", "--name-only"]), "src/a.rs");

    // Repeated invoke is idempotent: no second mutation, no second award.
    let second = apply_proposal(&f.state, &f.walk_id, &object).unwrap();
    assert!(second.success && second.already_applied && second.points_awarded == 0);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
    assert_eq!(f.walk().workspace_revision, 1);

    // The object is gone and the other ready proposals are stale (never executable again).
    let db = f.state.db.lock();
    let walk = db.get_walk(&f.walk_id).unwrap().unwrap();
    let visible = world::ensure_for_walk(&db, &walk, 0.0, 0.0).unwrap();
    assert!(visible.iter().all(|o| o.object_type != "proposal"));
    assert_eq!(db.ready_proposal_count(&f.walk_id, 1).unwrap(), 0);
    assert!(db.repo_has_unfinished_coding_work(&walk.repository_id).unwrap());
    drop(db);

    // A stale sibling cannot be applied.
    let stale_object = stale_object_id(&f);
    let stale = apply_proposal(&f.state, &f.walk_id, &stale_object).unwrap();
    assert!(!stale.success);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
}

fn stale_object_id(f: &Fixture) -> String {
    // The b.ts proposal was generated at revision 0 and is stale now.
    let path = "src/b.ts";
    let db = f.state.db.lock();
    let objects = db.objects_near(&f.walk_id, 0.0, 0.0, 100.0).unwrap();
    for o in objects.into_iter().filter(|o| o.object_type == "proposal") {
        let p = db.get_proposal_by_object(&o.id).unwrap().unwrap();
        if p.path == path {
            return o.id;
        }
    }
    panic!("stale proposal not found");
}

#[test]
fn two_applies_and_commit_create_one_exact_commit_and_a_second_cycle_works() {
    let f = setup();
    let head0 = git(f.repo(), &["rev-parse", "HEAD"]);

    f.generate();
    assert!(f.apply("src/a.rs").success);
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    assert!(f.apply("src/b.ts").success);
    assert_eq!(f.walk().score, 2 * world::PROPOSAL_REWARD);
    assert_eq!(f.walk().workspace_revision, 2);

    let result = f.commit();
    assert!(result.success, "{}", result.message);
    let hash1 = result.commit_hash.clone().unwrap();
    assert_eq!(result.pending_count, Some(0));
    assert_eq!(
        result.score,
        Some(2 * world::PROPOSAL_REWARD + world::COMMIT_REWARD)
    );

    // Real commit: one parent, exactly the two owned paths, trailer, clean tree.
    assert_eq!(git(f.repo(), &["rev-parse", "HEAD"]), hash1);
    assert_eq!(git(f.repo(), &["rev-parse", "HEAD^"]), head0);
    let mut files: Vec<String> = git(f.repo(), &["show", "--name-only", "--format=", "HEAD"])
        .lines()
        .map(String::from)
        .collect();
    files.sort();
    assert_eq!(files, vec!["src/a.rs", "src/b.ts"]);
    let message = git(f.repo(), &["log", "-1", "--format=%B"]);
    assert!(message.contains("OnlyVibe-Batch: "));
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
    assert!(!f.repo().join(".walkvibe").exists());
    assert_eq!(f.walk().expected_head.as_deref(), Some(hash1.as_str()));

    // Portal is reusable, not permanently completed.
    assert_eq!(f.portal_status().as_deref(), Some("available"));
    let portal = f.state.db.lock().get_object(&f.action_id).unwrap().unwrap();
    assert!(!portal.collected);

    // Nothing to commit right now.
    let empty = f.commit();
    assert!(!empty.success);

    // Second cycle on the updated tree.
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    assert!(f.apply("README.md").success);
    let second = f.commit();
    assert!(second.success, "{}", second.message);
    let hash2 = second.commit_hash.unwrap();
    assert_ne!(hash1, hash2);
    assert_eq!(git(f.repo(), &["rev-parse", "HEAD^"]), hash1);
    assert_eq!(
        git(f.repo(), &["show", "--name-only", "--format=", "HEAD"]),
        "README.md"
    );
    assert_eq!(f.portal_status().as_deref(), Some("available"));
    assert_eq!(
        f.walk().score,
        3 * world::PROPOSAL_REWARD + 2 * world::COMMIT_REWARD
    );
    assert_eq!(f.state.db.lock().pending_coding_applications(&f.walk_id).unwrap(), 0);
}

#[test]
fn commit_blocks_when_unowned_changes_exist() {
    let f = setup();
    f.generate();
    assert!(f.apply("src/a.rs").success);
    fs::write(f.repo().join("notes.txt"), "mine\n").unwrap();
    let result = f.commit();
    assert!(!result.success);
    assert!(result.message.contains("notes.txt"), "{}", result.message);
    // The user's file is untouched and nothing was committed.
    assert_eq!(fs::read_to_string(f.repo().join("notes.txt")).unwrap(), "mine\n");
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
}

#[test]
fn staged_ledger_owned_edit_is_still_committable() {
    // IDEs often auto-stage; OnlyVibe must treat ledger-owned `M ` like ` M`.
    let f = setup();
    f.generate();
    assert!(f.apply("src/a.rs").success);
    git(f.repo(), &["add", "--", "src/a.rs"]);
    let status = git(f.repo(), &["status", "--porcelain"]);
    assert!(
        status.lines().any(|l| l.starts_with("M  src/a.rs")),
        "expected staged modification, got {status:?}"
    );
    let result = f.commit();
    assert!(result.success, "{}", result.message);
}

#[test]
fn external_edit_blocks_apply_without_writing_or_awarding() {
    let f = setup();
    f.generate();
    fs::write(f.repo().join("src/b.ts"), "export const b = 2; // mine\n").unwrap();
    let object = f.object_for("src/a.rs");
    let result = apply_proposal(&f.state, &f.walk_id, &object).unwrap();
    assert!(!result.success);
    assert_eq!(fs::read_to_string(f.repo().join("src/a.rs")).unwrap(), "fn a() {}\n");
    assert_eq!(
        fs::read_to_string(f.repo().join("src/b.ts")).unwrap(),
        "export const b = 2; // mine\n"
    );
    assert_eq!(f.walk().score, 0);
}

#[test]
fn crash_after_journal_leaves_file_untouched_and_retry_is_safe() {
    let f = setup();
    f.generate();
    let object = f.object_for("src/a.rs");
    let err = apply_proposal_with(&f.state, &f.walk_id, &object, Some(Fault::AfterJournal));
    assert!(err.is_err());
    // Journal exists, file untouched.
    assert_eq!(fs::read_to_string(f.repo().join("src/a.rs")).unwrap(), "fn a() {}\n");
    assert_eq!(f.state.db.lock().unfinished_applications(&f.walk_id).unwrap().len(), 1);

    // Restart recovery: before-hash means no write -> journal dropped, proposal ready again.
    assert_eq!(f.reconcile(), None);
    assert!(f.state.db.lock().unfinished_applications(&f.walk_id).unwrap().is_empty());
    assert_eq!(f.walk().score, 0);
    let retry = apply_proposal(&f.state, &f.walk_id, &object).unwrap();
    assert!(retry.success && retry.applied, "{}", retry.message);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
}

#[test]
fn crash_after_write_finalizes_exactly_once_on_recovery() {
    let f = setup();
    f.generate();
    let object = f.object_for("src/a.rs");
    assert!(
        apply_proposal_with(&f.state, &f.walk_id, &object, Some(Fault::AfterWrite)).is_err()
    );
    assert!(fs::read_to_string(f.repo().join("src/a.rs"))
        .unwrap()
        .contains("onlyvibe fixture edit"));
    assert_eq!(f.walk().score, 0); // not yet awarded

    assert_eq!(f.reconcile(), None);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
    assert_eq!(f.walk().workspace_revision, 1);
    // A second recovery pass must not award again.
    assert_eq!(f.reconcile(), None);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
    // And a repeat apply is idempotent.
    let again = apply_proposal(&f.state, &f.walk_id, &object).unwrap();
    assert!(again.already_applied);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
}

#[test]
fn unexpected_contents_after_crash_block_recovery_and_preserve_the_file() {
    let f = setup();
    f.generate();
    let object = f.object_for("src/a.rs");
    assert!(
        apply_proposal_with(&f.state, &f.walk_id, &object, Some(Fault::AfterJournal)).is_err()
    );
    fs::write(f.repo().join("src/a.rs"), "fn a() { /* user work */ }\n").unwrap();
    let blocked = f.reconcile().expect("recovery must block");
    assert!(blocked.contains("unexpected contents"), "{blocked}");
    assert_eq!(
        fs::read_to_string(f.repo().join("src/a.rs")).unwrap(),
        "fn a() { /* user work */ }\n"
    );
    assert!(f.walk().recovery_status.is_some());
    // While blocked, apply refuses and awards nothing.
    let other = f.object_for("src/b.ts");
    let result = apply_proposal(&f.state, &f.walk_id, &other).unwrap();
    assert!(!result.success);
    assert_eq!(f.walk().score, 0);
}

#[test]
fn lost_commit_response_is_finalized_once_by_reconciliation() {
    let f = setup();
    f.generate();
    assert!(f.apply("src/a.rs").success);
    assert!(
        execute_coding_commit_with(&f.state, &f.walk_id, &f.action_id, Some(CommitFault::AfterGit))
            .is_err()
    );
    // Git really committed, but the DB has not finalized.
    let hash = git(f.repo(), &["rev-parse", "HEAD"]);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
    assert_eq!(f.state.db.lock().open_commit_batches(&f.walk_id).unwrap().len(), 1);

    assert_eq!(f.reconcile(), None);
    assert_eq!(
        f.walk().score,
        world::PROPOSAL_REWARD + world::COMMIT_REWARD
    );
    assert_eq!(f.walk().expected_head.as_deref(), Some(hash.as_str()));
    assert_eq!(f.portal_status().as_deref(), Some("available"));
    // No duplicate commit or bonus on further recovery/commit.
    assert_eq!(f.reconcile(), None);
    assert!(!f.commit().success);
    assert_eq!(
        f.walk().score,
        world::PROPOSAL_REWARD + world::COMMIT_REWARD
    );
    assert_eq!(git(f.repo(), &["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn crash_before_git_retries_the_same_batch() {
    let f = setup();
    f.generate();
    assert!(f.apply("src/a.rs").success);
    assert!(execute_coding_commit_with(
        &f.state,
        &f.walk_id,
        &f.action_id,
        Some(CommitFault::BeforeGit)
    )
    .is_err());
    let batch_id = f.state.db.lock().open_commit_batches(&f.walk_id).unwrap()[0].id.clone();
    let result = f.commit();
    assert!(result.success, "{}", result.message);
    let committed = f.state.db.lock().get_commit_batch(&batch_id).unwrap().unwrap();
    assert_eq!(committed.state, "committed");
    assert_eq!(committed.commit_hash, result.commit_hash);
}

#[test]
fn user_revert_of_applied_change_blocks_commit() {
    let f = setup();
    f.generate();
    assert!(f.apply("src/a.rs").success);
    // The user's own revert makes the file differ from the ledger -> blocked, never guessed at.
    git(f.repo(), &["checkout", "--", "src/a.rs"]);
    let result = f.commit();
    assert!(!result.success);
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
    assert_eq!(git(f.repo(), &["rev-list", "--count", "HEAD"]), "1");
}

struct FailingProvider;
impl CodeProvider for FailingProvider {
    fn name(&self) -> String {
        "failing".into()
    }
    fn generate(&self, _: &context::CodeContext, _: usize) -> AppResult<Vec<RawProposal>> {
        Err(AppError::msg("OpenAI is unreachable"))
    }
}

struct EscapingProvider;
impl CodeProvider for EscapingProvider {
    fn name(&self) -> String {
        "escaping".into()
    }
    fn generate(&self, _: &context::CodeContext, _: usize) -> AppResult<Vec<RawProposal>> {
        Ok(vec![
            RawProposal {
                title: "Edit env".into(),
                summary: "".into(),
                path: ".env".into(),
                replacement: "A=1\n".into(),
            },
            RawProposal {
                title: "Traverse".into(),
                summary: "".into(),
                path: "../outside.rs".into(),
                replacement: "x\n".into(),
            },
        ])
    }
}

#[test]
fn provider_failure_never_fabricates_and_unsafe_paths_are_rejected() {
    let f = setup();
    let failed = generate_with(&f.state, &f.walk_id, 0.0, 0.0, &FailingProvider).unwrap();
    assert!(matches!(failed, GenerationOutcome::Failed(_)));
    assert_eq!(f.state.db.lock().ready_proposal_count(&f.walk_id, 0).unwrap(), 0);
    assert!(f.walk().generation_status.unwrap().starts_with("error:"));
    // Cooling down: an immediate retry does not hammer the provider.
    assert_eq!(
        generate_with(&f.state, &f.walk_id, 0.0, 0.0, &FixtureCodeProvider).unwrap(),
        GenerationOutcome::Skipped("job not claimable")
    );
    // Explicit retry works.
    f.state.db.lock().reset_failed_generation_jobs(&f.walk_id, 0).unwrap();
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));

    // Paths outside the approved snapshot never become proposals.
    let f2 = setup();
    let out = generate_with(&f2.state, &f2.walk_id, 0.0, 0.0, &EscapingProvider).unwrap();
    assert!(matches!(out, GenerationOutcome::Failed(_)));
    assert_eq!(f2.state.db.lock().ready_proposal_count(&f2.walk_id, 0).unwrap(), 0);
}

#[test]
fn paused_or_unconsented_walks_do_not_generate() {
    let f = setup();
    f.state.db.lock().set_coding_paused(&f.walk_id, true).unwrap();
    assert_eq!(f.generate(), GenerationOutcome::Skipped("not eligible"));
    assert_eq!(f.state.db.lock().ready_proposal_count(&f.walk_id, 0).unwrap(), 0);
}

#[test]
fn context_never_includes_secrets_or_ignored_files() {
    let f = setup();
    fs::write(f.repo().join(".env"), "KEY=sk-abcdefghijklmnopqrstuvwxyz\n").unwrap();
    fs::write(f.repo().join("package-lock.json"), "{}\n").unwrap();
    git(f.repo(), &["add", ".env", "package-lock.json"]);
    git(f.repo(), &["commit", "-m", "more"]);
    let head = git(f.repo(), &["rev-parse", "HEAD"]);
    let ctx = context::build_context(f.repo(), "x", 0, &head, "refs/heads/main", vec![], vec![]).unwrap();
    let paths: Vec<&str> = ctx.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, vec!["README.md", "src/a.rs", "src/b.ts"]);
}

#[cfg(unix)]
#[test]
fn symlinks_are_never_followed_or_snapshotted() {
    let f = setup();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.rs"), "fn s() {}\n").unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret.rs"), f.repo().join("src/link.rs")).unwrap();
    git(f.repo(), &["add", "src/link.rs"]);
    git(f.repo(), &["commit", "-m", "link"]);
    let head = git(f.repo(), &["rev-parse", "HEAD"]);
    let ctx = context::build_context(f.repo(), "x", 0, &head, "refs/heads/main", vec![], vec![]).unwrap();
    assert!(ctx.files.iter().all(|f| f.path != "src/link.rs"));
    assert!(context::resolve_regular_file(f.repo(), "src/link.rs").is_err());
}

#[cfg(unix)]
#[test]
fn atomic_replace_preserves_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("f.rs");
    fs::write(&file, "old\n").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    apply::atomic_replace(&file, b"new\n").unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "new\n");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
    // No temp files left behind.
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn pending_count_counts_applied_changes_only() {
    let f = setup();
    f.generate();
    let db = f.state.db.lock();
    assert_eq!(db.pending_coding_applications(&f.walk_id).unwrap(), 0);
    drop(db);
    assert!(f.apply("src/a.rs").success);
    assert_eq!(f.state.db.lock().pending_coding_applications(&f.walk_id).unwrap(), 1);
}

#[test]
fn enrollment_never_inits_and_registering_does_not_grant_write() {
    let db_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&db_dir.path().join("o.db")).unwrap();

    let plain = tempfile::tempdir().unwrap();
    assert!(repository::enroll_coding_repository(&plain.path().to_string_lossy()).is_err());
    assert!(!plain.path().join(".git").exists());
    let probe = repository::probe_coding_path(&plain.path().to_string_lossy()).unwrap();
    assert_eq!(probe.status, "bootstrap");

    let repo = init_fixture_repo();
    let path = repo.path().to_string_lossy().to_string();
    let (info, status) = repository::enroll_coding_repository(&path).unwrap();
    assert!(info.branch_ref.starts_with("refs/heads/"));
    let opened = repository::register_coding_repository(&db, &info, status).unwrap();
    assert!(opened.walks.is_empty());
    assert_eq!(opened.branch, info.branch);
    assert_eq!(
        repository::probe_coding_path(&path).unwrap().status,
        "ready"
    );

    fs::write(repo.path().join("src/a.rs"), "dirty\n").unwrap();
    assert!(repository::enroll_coding_repository(&path).is_err());
    // A registered checkout still resumes while dirty (edits are applied but uncommitted).
    let resumed = repository::resume_registered_repository(&db, &info.root).unwrap();
    assert_eq!(resumed.repository_id, opened.repository_id);
    assert!(repository::resume_registered_repository(&db, "/nonexistent/elsewhere").is_err());
}

#[test]
fn bootstrap_then_enroll_registers_clean_checkout() {
    let db_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&db_dir.path().join("o.db")).unwrap();

    let dir = tempfile::tempdir().unwrap();
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.name", "OnlyVibe Test"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.email", "test@onlyvibe.local"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let path = dir.path().to_string_lossy().to_string();
    assert_eq!(repository::probe_coding_path(&path).unwrap().status, "bootstrap");
    let (info, status) =
        repository::bootstrap_coding_repository(&path, "A tiny notes app").unwrap();
    assert!(dir.path().join("idea.txt").exists());
    let opened = repository::register_coding_repository(&db, &info, status).unwrap();
    assert_eq!(opened.path, info.root);
    assert!(opened.walks.is_empty());
    assert_eq!(repository::probe_coding_path(&path).unwrap().status, "ready");
}

#[test]
fn repin_continues_when_idle_after_outside_commit() {
    let f = setup();
    f.generate();
    let old_head = f.walk().expected_head.clone().unwrap();
    let old_rev = f.walk().workspace_revision;

    fs::write(f.repo().join("README.md"), "# Outside\n").unwrap();
    git(f.repo(), &["add", "README.md"]);
    git(f.repo(), &["commit", "-m", "outside"]);
    let new_head = git(f.repo(), &["rev-parse", "HEAD"]);
    assert_ne!(old_head, new_head);

    let pinned = repin_to_current_head(&f.state, &f.walk_id).unwrap();
    assert_eq!(pinned, new_head);
    let walk = f.walk();
    assert_eq!(walk.expected_head.as_deref(), Some(new_head.as_str()));
    assert_eq!(walk.workspace_revision, old_rev + 1);
    assert_eq!(
        f.generate(),
        GenerationOutcome::Generated(3),
        "generation should work after repin"
    );
}

#[test]
fn repin_rejects_when_folder_is_dirty() {
    let f = setup();
    f.generate();
    assert!(f.apply("src/a.rs").success);
    // Applied edit left the tree dirty; outside HEAD move is not auto-absorbed.
    fs::write(f.repo().join("outside.md"), "x\n").unwrap();
    git(f.repo(), &["add", "outside.md"]);
    git(f.repo(), &["commit", "-m", "outside", "--", "outside.md"]);

    let err = repin_to_current_head(&f.state, &f.walk_id).unwrap_err();
    assert!(err.to_string().contains("not clean"), "{err}");
}

#[test]
fn sync_head_auto_repins_when_folder_clean() {
    let f = setup();
    f.generate();
    let old_head = f.walk().expected_head.clone().unwrap();

    fs::write(f.repo().join("README.md"), "# Outside\n").unwrap();
    git(f.repo(), &["add", "README.md"]);
    git(f.repo(), &["commit", "-m", "outside"]);
    let new_head = git(f.repo(), &["rev-parse", "HEAD"]);
    assert_ne!(old_head, new_head);

    let walk = f.walk();
    let path = f.repo().to_string_lossy().to_string();
    let synced = f
        .state
        .with_repo_lock(&path, || sync_head_if_clean(&f.state, &walk))
        .unwrap();
    assert_eq!(synced.expected_head.as_deref(), Some(new_head.as_str()));
    assert_eq!(
        f.generate(),
        GenerationOutcome::Generated(3),
        "fresh proposals after auto-repin"
    );
}

#[test]
fn bootstrap_idea_txt_repo_generates_proposals() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["config", "user.name", "OnlyVibe Test"]);
    git(dir.path(), &["config", "user.email", "test@onlyvibe.local"]);
    let path = dir.path().to_string_lossy().to_string();
    let (info, status) =
        repository::bootstrap_coding_repository(&path, "Build a notes app with tags").unwrap();

    let db_dir = tempfile::tempdir().unwrap();
    let mut state = AppState::new(db_dir.path().join("test.db")).unwrap();
    state.keychain_enabled = false;
    let walk_id = "boot-walk".to_string();
    {
        let db = state.db.lock();
        let reg = repository::register_coding_repository(&db, &info, status).unwrap();
        let walk = WalkRow::new_coding(
            walk_id.clone(),
            reg.repository_id,
            "Build a notes app with tags".into(),
            info.branch_ref.clone(),
            info.head.clone(),
            &now_rfc3339(),
        );
        db.create_walk(&walk).unwrap();
        world::ensure_for_walk(&db, &walk, 0.0, 0.0).unwrap();
    }

    let outcome = generate_with(&state, &walk_id, 0.0, 0.0, &FixtureCodeProvider).unwrap();
    assert_eq!(outcome, GenerationOutcome::Generated(3), "{outcome:?}");
    let objects = {
        let db = state.db.lock();
        let walk = db.get_walk(&walk_id).unwrap().unwrap();
        world::ensure_for_walk(&db, &walk, 0.0, 0.0).unwrap()
    };
    let proposals: Vec<_> = objects
        .iter()
        .filter(|o| o.object_type == "proposal")
        .collect();
    assert_eq!(proposals.len(), 3);
    assert!(proposals.iter().all(|o| !o.text.is_empty()));
}
