//! End-to-end Agents → Council → Agents → commit tests (fixture agents).

use super::council::apply::{drain_queue, enqueue_proposal, process_one_queued};
use super::*;
use crate::persistence::{CodeProposalRow, WalkRow};
use crate::repository;
use crate::world;
use serde_json;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Once;
use tempfile::TempDir;

static FIXTURE_ENV: Once = Once::new();

fn ensure_fixture_env() {
    FIXTURE_ENV.call_once(|| {
        std::env::set_var("ONLYVIBE_CODE_PROVIDER", "fixture");
        std::env::set_var("ONLYVIBE_AGENT", "fixture");
    });
}

struct Fixture {
    _db_dir: TempDir,
    repo_dir: TempDir,
    state: AppState,
    walk_id: String,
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
    setup_in(init_fixture_repo())
}

fn setup_in(repo_dir: TempDir) -> Fixture {
    ensure_fixture_env();
    let db_dir = tempfile::tempdir().unwrap();
    let mut state = AppState::new(db_dir.path().join("test.db")).unwrap();
    state.keychain_enabled = false;

    let repo_path = repo_dir.path().to_string_lossy().to_string();
    let (info, status) = repository::enroll_coding_repository(&repo_path).unwrap();
    let now = now_rfc3339();
    let walk_id = "coding-walk".to_string();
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
    }
}

impl Fixture {
    fn repo(&self) -> &Path {
        self.repo_dir.path()
    }

    fn walk(&self) -> WalkRow {
        self.state
            .db
            .lock()
            .get_walk(&self.walk_id)
            .unwrap()
            .unwrap()
    }

    fn generate(&self) -> GenerationOutcome {
        generate_with(&self.state, &self.walk_id, 0.0, 0.0).unwrap()
    }

    fn ready_object(&self) -> String {
        let db = self.state.db.lock();
        db.proposal_meta_for_walk(&self.walk_id)
            .unwrap()
            .into_iter()
            .next()
            .map(|(id, _)| id)
            .expect("no ready recommendation")
    }

    fn idea_status(&self, object_id: &str) -> String {
        let db = self.state.db.lock();
        db.get_proposal_by_object(object_id)
            .unwrap()
            .unwrap()
            .status
    }

    /// Leave accepted edits uncommitted, like a plan with `commit: false` does.
    fn accept_uncommitted(&self, files: &[(&str, &str)]) {
        self.generate();
        let object_id = self.ready_object();
        let proposal = {
            let db = self.state.db.lock();
            db.get_proposal_by_object(&object_id).unwrap().unwrap()
        };
        let mut hashes = BTreeMap::new();
        for (path, text) in files {
            fs::write(self.repo().join(path), text).unwrap();
            hashes.insert(path.to_string(), git::sha256_hex(text.as_bytes()));
        }
        super::agents::implement::finalize(
            &self.state,
            &self.walk_id,
            &proposal.id,
            &object_id,
            &hashes,
            proposal.base_revision,
        )
        .unwrap();
    }

    fn collect(&self, object_id: &str) -> apply::ApplyResult {
        let receipt = enqueue_proposal(&self.state, &self.walk_id, object_id).unwrap();
        if receipt.queued {
            process_one_queued(&self.state, &self.walk_id)
                .unwrap()
                .unwrap_or(receipt)
        } else {
            receipt
        }
    }
}

#[test]
fn collects_are_nonblocking_and_drain_in_swallow_order() {
    let f = setup();
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    let mut proposals = {
        let db = f.state.db.lock();
        db.proposal_meta_for_walk(&f.walk_id)
            .unwrap()
            .into_iter()
            .map(|(id, meta)| {
                let task = db
                    .board_task_for_proposal(&meta.proposal_id)
                    .unwrap()
                    .unwrap();
                (task.id, id)
            })
            .collect::<Vec<_>>()
    };
    proposals.sort_unstable();
    let first = &proposals[1].1;
    let second = &proposals[0].1;
    // The app locks the registered path, which can differ from the temp path on macOS.
    let (_, repo) = load_walk_and_repo(&f.state, &f.walk_id).unwrap();
    std::thread::scope(|scope| {
        let (sender, receiver) = std::sync::mpsc::channel();
        let state = &f.state;
        let walk_id = &f.walk_id;
        let receipts = state
            .with_repo_lock(&repo.path, || {
                scope.spawn(move || {
                    let receipts = [first, second, second]
                        .map(|id| enqueue_proposal(state, walk_id, id).unwrap());
                    sender.send(receipts).unwrap();
                });
                Ok(receiver.recv_timeout(std::time::Duration::from_secs(2)))
            })
            .unwrap()
            .expect("collect receipts should arrive while the repository is busy");
        assert!(receipts
            .iter()
            .all(|receipt| receipt.success && receipt.queued && !receipt.applied));
    });
    assert_eq!(f.walk().score, 0);
    let walk = f.walk();
    let distant = world::ensure_for_walk(&f.state.db.lock(), &walk, 100.0, 0.0).unwrap();
    assert_eq!(
        distant.len(),
        2,
        "queued proposals stay visible to the HUD offscreen"
    );

    let mut finished = Vec::new();
    drain_queue(&f.state, &f.walk_id, |result| finished.push(result)).unwrap();
    assert_eq!(
        finished.iter().map(|r| &r.object_id).collect::<Vec<_>>(),
        [first, second]
    );
    assert!(finished
        .iter()
        .all(|result| result.success && result.applied));
    assert_eq!(
        f.walk().score,
        2 * (world::PROPOSAL_REWARD + world::COMMIT_REWARD)
    );
}

#[test]
fn fixture_recommender_creates_ready_tasks_without_touching_repo() {
    let f = setup();
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
    let walk = f.walk();
    let db = f.state.db.lock();
    assert_eq!(
        db.ready_proposal_count_near(&f.walk_id, 0, 0.0, 0.0, world::PROPOSAL_REFILL_RADIUS)
            .unwrap(),
        3
    );
    let feed = db.board_feed(&f.walk_id, 20).unwrap();
    assert!(feed.iter().any(|m| m.channel == "recommend"));
    let objects = world::ensure_for_walk(&db, &walk, 0.0, 0.0).unwrap();
    assert!(objects.iter().any(|o| o.object_type == "proposal"));
}

#[test]
fn stationary_refills_reach_the_local_target() {
    let f = setup();
    for _ in 0..TARGET_READY_PROPOSALS {
        match generate_if_needed(&f.state, &f.walk_id, 0.0, 0.0).unwrap() {
            GenerationOutcome::Generated(count) => assert!(count > 0),
            GenerationOutcome::Skipped("enough ready") => return,
            result => panic!("local refill stopped early: {result:?}"),
        }
    }
    panic!("the local refill never reached its target");
}

#[test]
fn distant_ready_proposals_do_not_block_nearby_refill() {
    let f = setup();
    let walk = f.walk();
    let distant_x = 24.0;
    let now = now_rfc3339();
    {
        let db = f.state.db.lock();
        let mut occupied = Vec::new();
        for i in 0..TARGET_READY_PROPOSALS {
            let id = format!("existing-{i}");
            let title = format!("Earlier idea {i}");
            let spot = world::find_open_spot(&walk.seed, &id, distant_x, 0.0, &occupied).unwrap();
            let object = world::proposal_object(&db, &walk, &id, &title, spot).unwrap();
            let proposal = CodeProposalRow {
                id,
                object_id: object.id.clone(),
                walk_id: walk.id.clone(),
                base_revision: walk.workspace_revision,
                base_head: walk.expected_head.clone().unwrap(),
                title,
                summary: String::new(),
                why: String::new(),
                likely_paths: Vec::new(),
                effort: "S".into(),
                model: "fixture".into(),
                context_digest: "fixture".into(),
                status: "ready".into(),
                created_at: now.clone(),
                updated_at: now.clone(),
            };
            assert!(db.insert_ready_proposal(&proposal, &object).unwrap());
            occupied.push((object.position_x, object.position_z));
        }
    }
    assert_eq!(
        generate_if_needed(&f.state, &f.walk_id, distant_x, 0.0).unwrap(),
        GenerationOutcome::Skipped("enough ready"),
    );
    let GenerationOutcome::Generated(count) =
        generate_if_needed(&f.state, &f.walk_id, 0.0, 0.0).unwrap()
    else {
        panic!("walking out of range should start a new local refill");
    };
    assert!(count > 0);
    let db = f.state.db.lock();
    assert_eq!(
        db.ready_proposal_count_near(&f.walk_id, 0, 0.0, 0.0, world::PROPOSAL_REFILL_RADIUS)
            .unwrap(),
        count as i64,
    );
    assert_eq!(
        db.ready_proposal_count_near(&f.walk_id, 0, distant_x, 0.0, world::PROPOSAL_REFILL_RADIUS)
            .unwrap(),
        TARGET_READY_PROPOSALS,
    );
}

#[test]
fn fixture_recommendations_persist_structured_card_fields() {
    let f = setup();
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    let db = f.state.db.lock();
    let metas = db.proposal_meta_for_walk(&f.walk_id).unwrap();
    assert!(!metas.is_empty());
    for (object_id, meta) in &metas {
        let proposal = db.get_proposal_by_object(object_id).unwrap().unwrap();
        assert!(
            !proposal.why.is_empty(),
            "fixture why missing for {}",
            proposal.title
        );
        assert!(
            matches!(proposal.effort.as_str(), "S" | "M"),
            "effort={}",
            proposal.effort
        );
        assert!(
            !proposal.likely_paths.is_empty(),
            "likely_paths empty for {}",
            proposal.title
        );
        for path in &proposal.likely_paths {
            assert!(
                f.repo().join(path).is_file(),
                "likely path missing on disk: {path}"
            );
        }
        assert!(!meta.path.is_empty(), "meta path label empty");
        assert_eq!(meta.why, proposal.why);
        assert_eq!(meta.effort, proposal.effort);
        assert_eq!(meta.likely_paths, proposal.likely_paths);
    }
}

#[test]
fn collect_runs_council_implements_verifies_commits_and_awards() {
    let f = setup();
    f.generate();
    let obj = f.ready_object();
    let first = f.collect(&obj);
    assert!(first.success, "{}", first.message);
    assert!(first.applied);
    assert_eq!(first.points_awarded, world::PROPOSAL_REWARD);
    assert!(
        first.commit_hash.is_some(),
        "fixture council commits after verify: {}",
        first.message
    );
    assert!(fs::read_to_string(f.repo().join("src/a.rs"))
        .unwrap()
        .contains("onlyvibe implement"));
    assert!(fs::read_to_string(f.repo().join("src/b.ts"))
        .unwrap()
        .contains("onlyvibe implement"));
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
    let db = f.state.db.lock();
    let ledger = db.applied_ledger(&f.walk_id).unwrap();
    assert!(ledger.is_empty(), "committed apps leave the applied ledger");
    let feed = db.board_feed(&f.walk_id, 50).unwrap();
    assert!(feed.iter().any(|m| m.agent == "planner"));
    assert!(feed.iter().any(|m| m.agent == "critic"));
    assert!(feed.iter().any(|m| m.channel == "plan"));
    assert!(feed.iter().any(|m| m.channel == "verify"));
    assert!(feed.iter().any(|m| m.channel == "commit"));
    let hint = db
        .board_get_fact(&f.walk_id, apply::ADJACENT_HINT_FACT)
        .unwrap();
    assert!(
        hint.as_ref()
            .is_some_and(|h| { first.title.as_ref().map(|t| h.contains(t)).unwrap_or(false) }),
        "success should leave adjacent_hint for recommender: {hint:?}"
    );
    drop(db);

    let again = f.collect(&obj);
    assert!(again.success && again.already_applied);
    assert_eq!(again.points_awarded, 0);
    assert_eq!(
        f.walk().score,
        world::PROPOSAL_REWARD + world::COMMIT_REWARD
    );
}

#[test]
fn council_cap_blocks_third_concurrent_claim() {
    let f = setup();
    f.generate();
    let db = f.state.db.lock();
    let metas: Vec<_> = db
        .proposal_meta_for_walk(&f.walk_id)
        .unwrap()
        .into_iter()
        .collect();
    assert!(metas.len() >= 3);
    // Manually claim two tasks as discussing — a third stays claimable only via the queue.
    let p0 = &metas[0].1.proposal_id;
    let p1 = &metas[1].1.proposal_id;
    assert!(db
        .board_claim_task(&f.walk_id, p0, "council", 2)
        .unwrap()
        .is_some());
    assert!(db
        .board_claim_task(&f.walk_id, p1, "council", 2)
        .unwrap()
        .is_some());
    let p2 = &metas[2].1.proposal_id;
    assert!(db
        .board_claim_task(&f.walk_id, p2, "council", 2)
        .unwrap()
        .is_none());
    db.board_enqueue_collect(&f.walk_id, p2).unwrap();
    assert!(db
        .board_claim_next_queued(&f.walk_id, "council", 2)
        .unwrap()
        .is_none());
    // Free a slot — queued idea should start.
    db.board_fail_task(p0, "test free slot").unwrap();
    let started = db
        .board_claim_next_queued(&f.walk_id, "council", 2)
        .unwrap()
        .expect("queued task should start when a slot frees");
    assert_eq!(started.proposal_id, *p2);
}

#[test]
fn lock_conflict_rejects_overlapping_paths() {
    let f = setup();
    f.generate();
    let db = f.state.db.lock();
    let metas: Vec<_> = db
        .proposal_meta_for_walk(&f.walk_id)
        .unwrap()
        .into_iter()
        .collect();
    let t0 = db
        .board_claim_task(&f.walk_id, &metas[0].1.proposal_id, "c", 2)
        .unwrap()
        .unwrap();
    db.board_lock_paths(&f.walk_id, t0.id, &["src/a.rs".into()])
        .unwrap();
    let t1 = db
        .board_claim_task(&f.walk_id, &metas[1].1.proposal_id, "c", 2)
        .unwrap()
        .unwrap();
    let err = db
        .board_lock_paths(&f.walk_id, t1.id, &["src/a.rs".into()])
        .unwrap_err();
    assert!(err.to_string().contains("conflict"), "{err}");
}

#[test]
fn failed_collect_discard_retry_and_recollect() {
    use super::agents::implement::write_changes;
    use super::council::AgreedPlan;
    use super::recovery::{discard_failed_edits, retry_failed_proposal};

    let f = setup();
    f.generate();
    let obj = f.ready_object();
    let proposal = f
        .state
        .db
        .lock()
        .get_proposal_by_object(&obj)
        .unwrap()
        .unwrap();
    let walk = f.walk();
    let plan = AgreedPlan {
        goal: proposal.title.clone(),
        steps: vec![],
        paths: vec!["src/a.rs".into(), "src/b.ts".into()],
        verify: vec![vec!["true".into()]],
        commit: false,
    };
    let raw = serde_json::to_string(&serde_json::json!({
        "goal": plan.goal,
        "steps": plan.steps,
        "paths": plan.paths,
        "verify": plan.verify,
        "commit": plan.commit,
        "proposal_id": proposal.id,
    }))
    .unwrap();
    {
        let db = f.state.db.lock();
        db.board_set_fact(&f.walk_id, &format!("plan:{}", proposal.id), &raw, "test")
            .unwrap();
    }
    write_changes(
        f.repo().to_str().unwrap(),
        &walk.seed,
        &proposal.title,
        &plan,
        None,
    )
    .unwrap();
    assert!(!git(f.repo(), &["status", "--porcelain"]).is_empty());
    {
        let db = f.state.db.lock();
        db.board_fail_task(&proposal.id, "verify failed in test")
            .unwrap();
        assert_eq!(
            db.get_proposal(&proposal.id).unwrap().unwrap().status,
            "failed"
        );
        assert!(db
            .board_get_fact(&f.walk_id, &format!("fail:{}", proposal.id))
            .unwrap()
            .is_some());
    }

    let ledger = f.state.db.lock().applied_ledger(&f.walk_id).unwrap();
    let locks = f
        .state
        .db
        .lock()
        .board_active_lock_paths(&f.walk_id)
        .unwrap();
    assert!(check_workspace(f.repo().to_str().unwrap(), &walk, &ledger, &locks).is_err());

    let discard = discard_failed_edits(&f.state, &f.walk_id, &obj).unwrap();
    assert!(discard.success, "{}", discard.message);
    assert_eq!(discard.restored_paths.len(), 2);
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());

    let retry = retry_failed_proposal(&f.state, &f.walk_id, &obj).unwrap();
    assert!(retry.success, "{}", retry.message);
    {
        let db = f.state.db.lock();
        assert_eq!(
            db.get_proposal(&proposal.id).unwrap().unwrap().status,
            "ready"
        );
        assert!(db
            .board_get_fact(&f.walk_id, &format!("fail:{}", proposal.id))
            .unwrap()
            .is_none());
        assert!(db
            .board_get_fact(&f.walk_id, &format!("verify_fail:{}", proposal.id))
            .unwrap()
            .is_none());
    }

    let again = f.collect(&obj);
    assert!(again.success, "{}", again.message);
    assert!(again.applied);
}

#[test]
fn verify_fail_records_board_fact_and_follow_up() {
    use super::agents::verify;
    use super::council::AgreedPlan;

    let f = setup();
    f.generate();
    let obj = f.ready_object();
    let proposal = f
        .state
        .db
        .lock()
        .get_proposal_by_object(&obj)
        .unwrap()
        .unwrap();

    let plan = AgreedPlan {
        goal: proposal.title.clone(),
        steps: vec![],
        paths: vec!["src/a.rs".into()],
        verify: vec![vec!["false".into()]],
        commit: false,
    };
    let verified = verify::run(&f.state, &f.walk_id, f.repo().to_str().unwrap(), &plan).unwrap();
    assert!(!verified.ok, "false argv should fail verify");

    {
        let db = f.state.db.lock();
        apply::note_verify_failure(
            &db,
            &f.walk_id,
            &proposal.id,
            &proposal.title,
            &verified.summary,
        )
        .unwrap();
        apply::note_verify_follow_up(&db, &f.walk_id, &proposal.title, &verified.summary).unwrap();
        let fail_fact = db
            .board_get_fact(&f.walk_id, &format!("verify_fail:{}", proposal.id))
            .unwrap();
        assert!(
            fail_fact
                .as_ref()
                .is_some_and(|v| v.contains("Verify failed")),
            "expected verify_fail fact, got {fail_fact:?}"
        );
        let follow = db
            .board_get_fact(&f.walk_id, apply::FOLLOW_UP_FACT)
            .unwrap();
        assert!(
            follow.as_ref().is_some_and(|v| v.contains(&proposal.title)),
            "expected follow_up fact, got {follow:?}"
        );
        let feed = db.board_feed(&f.walk_id, 40).unwrap();
        assert!(feed
            .iter()
            .any(|m| m.agent == "verifier" && m.text.contains("Verify failed")));
        assert!(feed
            .iter()
            .any(|m| m.channel == "recommend" && m.text.contains("Follow-up")));
    }
}

#[test]
fn empty_folder_walk_creates_files_then_edits_them() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    git(p, &["config", "user.name", "OnlyVibe Test"]);
    git(p, &["config", "user.email", "test@onlyvibe.local"]);
    repository::bootstrap_coding_repository(p.to_str().unwrap(), "build a todo app").unwrap();
    let f = setup_in(dir);
    let last_commit = || {
        git(
            f.repo(),
            &["show", "--no-renames", "--name-status", "--format=", "HEAD"],
        )
    };

    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    let created = f.collect(&f.ready_object());
    assert!(created.commit_hash.is_some(), "{}", created.message);
    assert_eq!(last_commit(), "A\tsrc/a.rs\nA\tsrc/b.ts");
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());

    f.generate();
    let edited = f.collect(&f.ready_object());
    assert!(edited.commit_hash.is_some(), "{}", edited.message);
    assert_eq!(last_commit(), "M\tsrc/a.rs\nM\tsrc/b.ts");
}

#[test]
fn implement_cannot_leave_files_outside_the_plan() {
    use super::agents::implement::snapshot_dirty;

    let f = setup();
    let repo = f.repo().to_str().unwrap();
    let allowed = HashSet::from(["src/new.rs".to_string()]);
    fs::write(f.repo().join("src/new.rs"), "fn new() {}\n").unwrap();
    assert_eq!(
        snapshot_dirty(repo, &allowed, &BTreeMap::new())
            .unwrap()
            .into_keys()
            .collect::<Vec<_>>(),
        ["src/new.rs"]
    );
    fs::write(f.repo().join("src/extra.rs"), "fn extra() {}\n").unwrap();
    let snapshot = |ledger_text: &str| {
        let hash = git::sha256_hex(ledger_text.as_bytes());
        snapshot_dirty(
            repo,
            &allowed,
            &BTreeMap::from([("src/extra.rs".into(), hash)]),
        )
    };
    let error = snapshot_dirty(repo, &allowed, &BTreeMap::new())
        .unwrap_err()
        .to_string();
    assert!(error.contains("src/extra.rs"), "{error}");
    // An earlier accepted edit is fine as long as this plan left it alone.
    assert!(!snapshot("fn extra() {}\n")
        .unwrap()
        .contains_key("src/extra.rs"));
    let error = snapshot("fn before() {}\n").unwrap_err().to_string();
    assert!(error.contains("src/extra.rs"), "{error}");
}

#[cfg(unix)]
#[test]
fn new_files_survive_a_failed_commit_and_can_be_retried() {
    use std::os::unix::fs::PermissionsExt;

    let f = setup();
    git(f.repo(), &["rm", "-q", "src/a.rs"]);
    git(f.repo(), &["commit", "-m", "drop a.rs"]);
    let hook = f.repo().join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    f.generate();
    let deferred = f.collect(&f.ready_object());
    assert!(deferred.success && deferred.commit_hash.is_none());
    assert!(
        deferred.message.contains("Commit deferred"),
        "{}",
        deferred.message
    );

    fs::remove_file(&hook).unwrap();
    let repo = f.repo().to_str().unwrap();
    let repo_id = f.walk().repository_id;
    let retried = f
        .state
        .with_repo_lock(repo, || {
            commit::commit_pending_under_lock(&f.state, &f.walk_id, repo, &repo_id)
        })
        .unwrap();
    assert!(retried.success, "{}", retried.message);
    assert_eq!(
        git(
            f.repo(),
            &["show", "--no-renames", "--name-status", "--format=", "HEAD"]
        ),
        "A\tsrc/a.rs\nM\tsrc/b.ts"
    );
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn discard_removes_new_plan_files_only() {
    use super::recovery::restore_scoped_paths;

    let f = setup();
    for path in [
        "src/new.rs",
        "src/staged.rs",
        "src/intent.rs",
        "src/mine.rs",
    ] {
        fs::write(f.repo().join(path), "fn new() {}\n").unwrap();
    }
    fs::write(f.repo().join("src/a.rs"), "fn changed() {}\n").unwrap();
    git(f.repo(), &["add", "src/staged.rs"]);
    git(f.repo(), &["add", "--intent-to-add", "src/intent.rs"]);
    let scopes = ["src/a.rs", "src/new.rs", "src/staged.rs", "src/intent.rs"]
        .map(String::from)
        .into();
    let restored =
        restore_scoped_paths(f.repo().to_str().unwrap(), &scopes, &BTreeMap::new()).unwrap();
    assert_eq!(restored.len(), 4);
    assert_eq!(git(f.repo(), &["status", "--porcelain"]), "?? src/mine.rs");
    assert_eq!(
        fs::read_to_string(f.repo().join("src/a.rs")).unwrap(),
        "fn a() {}\n"
    );
}

/// A real `cargo test` writes `Cargo.lock` and `target/`; only the lockfile belongs in the commit.
#[test]
fn new_cargo_project_commits_its_generated_lockfile() {
    use super::agents::{implement, verify};
    use super::council::AgreedPlan;
    use super::recovery::restore_scoped_paths;

    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    git(p, &["config", "user.name", "OnlyVibe Test"]);
    git(p, &["config", "user.email", "test@onlyvibe.local"]);
    repository::bootstrap_coding_repository(p.to_str().unwrap(), "a small library").unwrap();
    let f = setup_in(dir);
    f.generate();
    let object_id = f.ready_object();
    let proposal = f
        .state
        .db
        .lock()
        .get_proposal_by_object(&object_id)
        .unwrap()
        .unwrap();
    let repo = f.repo().to_str().unwrap();
    let plan = AgreedPlan {
        goal: "Start the library".into(),
        steps: vec![],
        paths: vec!["Cargo.toml".into(), "src/lib.rs".into()],
        verify: vec![],
        commit: true,
    };
    let owned: HashSet<String> = context::with_lockfiles(&plan.paths).into_iter().collect();
    let write = || {
        fs::create_dir_all(f.repo().join("src")).unwrap();
        fs::write(
            f.repo().join("Cargo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            f.repo().join("src/lib.rs"),
            "#[test]\nfn works() {\n    assert_eq!(1 + 1, 2);\n}\n",
        )
        .unwrap();
        let verified = verify::run(&f.state, &f.walk_id, repo, &plan).unwrap();
        assert!(verified.ok, "{}", verified.detail);
        assert!(f.repo().join("target").is_dir());
    };

    write();
    assert_eq!(
        restore_scoped_paths(repo, &owned, &BTreeMap::new())
            .unwrap()
            .len(),
        3
    );
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());

    write();
    let hashes = implement::snapshot_dirty(repo, &owned, &BTreeMap::new()).unwrap();
    implement::finalize(
        &f.state,
        &f.walk_id,
        &proposal.id,
        &object_id,
        &hashes,
        proposal.base_revision,
    )
    .unwrap();
    let repo_id = f.walk().repository_id;
    let committed = f
        .state
        .with_repo_lock(repo, || {
            commit::commit_pending_under_lock(&f.state, &f.walk_id, repo, &repo_id)
        })
        .unwrap();
    assert!(committed.success, "{}", committed.message);
    assert_eq!(
        git(f.repo(), &["show", "--name-status", "--format=", "HEAD"]),
        "A\tCargo.lock\nA\tCargo.toml\nA\tsrc/lib.rs"
    );
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
    let editable = context::allowlisted_tracked_paths(f.repo()).unwrap();
    assert!(editable.contains("Cargo.toml") && !editable.contains("Cargo.lock"));
}

/// Two queued ideas where the first is built but a pre-commit hook rejects its commit. The hook
/// is gone again when this returns, so whatever happens next is up to the queue.
#[cfg(unix)]
fn queue_with_a_rejected_commit() -> (Fixture, Vec<String>) {
    use std::os::unix::fs::PermissionsExt;

    let f = setup();
    let hook = f.repo().join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho lint failed >&2\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    f.generate();
    let ideas: Vec<String> = f
        .state
        .db
        .lock()
        .proposal_meta_for_walk(&f.walk_id)
        .unwrap()
        .into_keys()
        .take(2)
        .collect();
    for id in &ideas {
        assert!(enqueue_proposal(&f.state, &f.walk_id, id).unwrap().queued);
    }
    drain_queue(&f.state, &f.walk_id, |_| {}).unwrap();
    assert_eq!(f.idea_status(&ideas[0]), "done");
    assert_eq!(f.idea_status(&ideas[1]), "queued");
    assert_eq!(f.walk().score, world::PROPOSAL_REWARD);
    let waiting = |f: &Fixture| f.walk().recovery_status.unwrap_or_default();
    assert!(waiting(&f).contains("lint failed"), "{}", waiting(&f));

    // Retrying while the hook still fails keeps the edits, the queue and the reason.
    let mut outcomes = Vec::new();
    drain_queue(&f.state, &f.walk_id, |r| outcomes.push(r.success)).unwrap();
    assert_eq!(outcomes, [false]);
    assert!(waiting(&f).contains("lint failed"), "{}", waiting(&f));
    assert_eq!(f.idea_status(&ideas[1]), "queued");
    fs::remove_file(&hook).unwrap();
    (f, ideas)
}

#[cfg(unix)]
#[test]
fn queue_retries_a_rejected_commit_then_continues() {
    let (f, ideas) = queue_with_a_rejected_commit();
    drain_queue(&f.state, &f.walk_id, |_| {}).unwrap();
    assert_eq!(f.idea_status(&ideas[1]), "done");
    assert_eq!(f.walk().recovery_status, None);
    assert_eq!(git(f.repo(), &["rev-list", "--count", "HEAD"]), "3");
    assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
    assert_eq!(
        f.walk().score,
        2 * (world::PROPOSAL_REWARD + world::COMMIT_REWARD)
    );
}

#[cfg(unix)]
#[test]
fn queue_continues_after_the_user_settles_a_rejected_commit() {
    for settle in [
        &["commit", "-am", "committed by hand"][..],
        &["reset", "--hard", "-q"][..],
    ] {
        let (f, ideas) = queue_with_a_rejected_commit();
        git(f.repo(), settle);
        drain_queue(&f.state, &f.walk_id, |_| {}).unwrap();
        assert_eq!(f.idea_status(&ideas[1]), "done", "after git {settle:?}");
        assert!(git(f.repo(), &["status", "--porcelain"]).is_empty());
        assert_eq!(
            f.walk().score,
            2 * world::PROPOSAL_REWARD + world::COMMIT_REWARD,
            "only OnlyVibe's own commit earns the bonus"
        );
    }
}

#[test]
fn next_idea_accepts_and_commits_earlier_uncommitted_edits() {
    let f = setup();
    f.accept_uncommitted(&[("README.md", "# Fixture\n\nMore.\n")]);
    f.generate();
    let next = f.collect(&f.ready_object());
    assert!(next.commit_hash.is_some(), "{}", next.message);
    assert_eq!(
        git(f.repo(), &["show", "--name-only", "--format=", "HEAD"]),
        "README.md\nsrc/a.rs\nsrc/b.ts"
    );
}

#[test]
fn discard_returns_to_earlier_accepted_edits() {
    use super::recovery::{discard_failed_edits, retry_failed_proposal};

    // `src/b.ts` only exists as an accepted new file; HEAD has never seen it.
    let repo = init_fixture_repo();
    git(repo.path(), &["rm", "-q", "src/b.ts"]);
    git(repo.path(), &["commit", "-qm", "drop b"]);
    let f = setup_in(repo);
    // As large as an owned file may be, so any edit by the next idea is rejected after the write.
    let full = "x".repeat(2 * context::MAX_FILE_BYTES - 1) + "\n";
    let accepted = [("src/a.rs", full.as_str()), ("src/b.ts", "accepted\n")];
    f.accept_uncommitted(&accepted);
    f.generate();
    let idea = f.ready_object();
    let read = |path: &str| fs::read_to_string(f.repo().join(path)).unwrap();

    for agent_deletes_b in [false, true] {
        let failed = f.collect(&idea);
        assert!(failed.message.contains("size limit"), "{}", failed.message);
        assert_eq!(f.idea_status(&idea), "failed");
        for (path, text) in accepted {
            assert_ne!(read(path), text, "the agent edited {path}");
        }
        if agent_deletes_b {
            fs::remove_file(f.repo().join("src/b.ts")).unwrap();
        }

        let discard = discard_failed_edits(&f.state, &f.walk_id, &idea).unwrap();
        assert!(discard.success, "{}", discard.message);
        assert_eq!(discard.restored_paths, ["src/a.rs", "src/b.ts"]);
        for (path, text) in accepted {
            assert!(read(path) == text, "{path} lost its accepted edit");
        }
        assert!(
            retry_failed_proposal(&f.state, &f.walk_id, &idea)
                .unwrap()
                .success
        );
    }
}

#[test]
fn discard_without_a_saved_copy_changes_nothing() {
    use super::recovery::discard_failed_edits;

    let f = setup();
    f.accept_uncommitted(&[("src/a.rs", "fn a() { accepted() }\n")]);
    f.generate();
    let idea = f.ready_object();
    let plan =
        r#"{"goal":"g","steps":[],"paths":["src/a.rs","src/b.ts"],"verify":[],"commit":true}"#;
    let discard = || discard_failed_edits(&f.state, &f.walk_id, &idea);
    let status = || git(f.repo(), &["status", "--porcelain"]);
    {
        let db = f.state.db.lock();
        let proposal = db.get_proposal_by_object(&idea).unwrap().unwrap();
        db.board_set_fact(&f.walk_id, &format!("plan:{}", proposal.id), plan, "test")
            .unwrap();
        db.board_fail_task(&proposal.id, "failed before the agent ran")
            .unwrap();
    }

    // The agent never touched the accepted edit, so there is nothing to put back.
    let untouched = discard().unwrap();
    assert!(untouched.success, "{}", untouched.message);
    assert_eq!(status(), "M src/a.rs");

    // An agent deleted and staged it, but an older version of OnlyVibe saved no copy.
    git(f.repo(), &["rm", "-qf", "src/a.rs"]);
    fs::write(f.repo().join("src/b.ts"), "agent\n").unwrap();
    let before = status();
    let error = discard().unwrap_err().to_string();
    assert!(error.contains("src/a.rs"), "{error}");
    assert_eq!(status(), before);

    // With a copy, both the file and the index recover.
    let saved = BTreeMap::from([("src/a.rs".into(), b"fn a() { accepted() }\n".to_vec())]);
    f.state
        .db
        .lock()
        .save_accepted_files(&f.walk_id, &saved)
        .unwrap();
    let restored = discard().unwrap();
    assert!(restored.success, "{}", restored.message);
    assert_eq!(status(), "M src/a.rs");
}

#[test]
fn new_recommendations_move_on_from_collected_ideas() {
    let f = setup();
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    let collected: Vec<String> = {
        let db = f.state.db.lock();
        let titles = db.ready_proposal_titles(&f.walk_id).unwrap();
        for id in db.proposal_meta_for_walk(&f.walk_id).unwrap().into_keys() {
            let proposal = db.get_proposal_by_object(&id).unwrap().unwrap();
            db.board_enqueue_collect(&f.walk_id, &proposal.id).unwrap();
        }
        titles
    };
    assert_eq!(collected.len(), 3);

    // Nothing is built yet, so the collected ideas are all still waiting.
    assert_eq!(f.generate(), GenerationOutcome::Generated(3));
    let offered = f.state.db.lock().ready_proposal_titles(&f.walk_id).unwrap();
    for title in &offered {
        assert!(!collected.contains(title), "{title} was offered again");
    }
}

#[test]
fn recommendations_that_wait_for_a_build_use_its_result() {
    let f = setup();
    f.generate();
    let (_, repo) = load_walk_and_repo(&f.state, &f.walk_id).unwrap();
    std::thread::scope(|scope| {
        let waiting = f
            .state
            .with_repo_lock(&repo.path, || {
                let waiting = scope.spawn(|| f.generate());
                for _ in 0..400 {
                    if f.walk().generation_status.as_deref() == Some("generating") {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                // Let the request reach the lock that this build is holding.
                std::thread::sleep(std::time::Duration::from_millis(100));
                f.accept_uncommitted(&[("src/a.rs", "fn built() {}\n")]);
                Ok(waiting)
            })
            .unwrap();
        assert_eq!(waiting.join().unwrap(), GenerationOutcome::Generated(3));
    });
}

/// A real build is held open inside its commit while the player asks for new ideas.
#[cfg(unix)]
#[test]
fn new_ideas_appear_during_a_build_and_outlive_it() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    let f = setup();
    f.generate();
    let signals = tempfile::tempdir().unwrap();
    let (started, finish) = (
        signals.path().join("started"),
        signals.path().join("finish"),
    );
    let hook = f.repo().join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    // The hook gives up after about four seconds, so a regression fails instead of hanging.
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\ntouch '{}'\ni=0\nwhile [ ! -f '{}' ] && [ $i -lt 80 ]; do sleep 0.05; i=$((i+1)); done\n",
            started.display(),
            finish.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    let collected = f.ready_object();
    assert!(
        enqueue_proposal(&f.state, &f.walk_id, &collected)
            .unwrap()
            .queued
    );
    let ready = || f.state.db.lock().ready_proposal_titles(&f.walk_id).unwrap();
    let before = ready();
    assert_eq!(before.len(), 2);

    std::thread::scope(|scope| {
        let build = scope.spawn(|| process_one_queued(&f.state, &f.walk_id).unwrap().unwrap());
        for _ in 0..1000 {
            if started.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(started.exists(), "the build never reached its commit");
        assert_eq!(f.generate(), GenerationOutcome::Generated(3));
        assert!(!build.is_finished(), "new ideas waited for the build");
        fs::write(&finish, "").unwrap();
        let built = build.join().unwrap();
        assert!(built.commit_hash.is_some(), "{}", built.message);
    });

    let after = ready();
    assert_eq!(after.len(), 5);
    assert!(before.iter().all(|title| after.contains(title)));
    fs::remove_file(&hook).unwrap();
    let next = f.collect(&f.ready_object());
    assert!(next.applied, "{}", next.message);
}

#[test]
fn ideas_leave_the_map_when_the_project_changes_outside_onlyvibe() {
    let f = setup();
    f.generate();
    fs::write(f.repo().join("src/a.rs"), "fn outside() {}\n").unwrap();
    git(f.repo(), &["commit", "-qam", "outside"]);
    repin_to_current_head(&f.state, &f.walk_id).unwrap();
    assert!(f
        .state
        .db
        .lock()
        .ready_proposal_titles(&f.walk_id)
        .unwrap()
        .is_empty());
}

#[test]
fn the_map_tells_built_collected_and_open_ideas_apart() {
    let f = setup();
    f.generate();
    assert!(f.collect(&f.ready_object()).applied);
    enqueue_proposal(&f.state, &f.walk_id, &f.ready_object()).unwrap();
    let mut states: Vec<_> = f
        .state
        .db
        .lock()
        .ideas_on_map(&f.walk_id)
        .unwrap()
        .into_iter()
        .map(|idea| idea.state)
        .collect();
    states.sort_unstable();
    assert_eq!(states, ["built", "collected", "on the map"]);
}
