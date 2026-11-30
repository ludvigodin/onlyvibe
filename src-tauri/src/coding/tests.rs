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
    ensure_fixture_env();
    let repo_dir = init_fixture_repo();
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
    let repo = f.repo().to_str().unwrap();
    std::thread::scope(|scope| {
        let (sender, receiver) = std::sync::mpsc::channel();
        let state = &f.state;
        let walk_id = &f.walk_id;
        let receipts = state
            .with_repo_lock(repo, || {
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
            let object = world::place_proposal_object_affinity(
                &db, &walk, &id, &title, distant_x, 0.0, &occupied, None,
            )
            .unwrap()
            .unwrap();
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

fn bootstrap_idea_txt_repo_recommends() {
    ensure_fixture_env();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    git(p, &["config", "user.name", "OnlyVibe Test"]);
    git(p, &["config", "user.email", "test@onlyvibe.local"]);
    fs::write(p.join("idea.txt"), "build a todo app\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "init"]);

    let db_dir = tempfile::tempdir().unwrap();
    let mut state = AppState::new(db_dir.path().join("test.db")).unwrap();
    state.keychain_enabled = false;
    let repo_path = p.to_string_lossy().to_string();
    let (info, status) = repository::enroll_coding_repository(&repo_path).unwrap();
    let walk_id = "idea-walk".to_string();
    {
        let db = state.db.lock();
        let reg = repository::register_coding_repository(&db, &info, status).unwrap();
        let walk = WalkRow::new_coding(
            walk_id.clone(),
            reg.repository_id,
            "todo app".into(),
            info.branch_ref,
            info.head,
            &now_rfc3339(),
        );
        db.create_walk(&walk).unwrap();
    }
    let outcome = generate_with(&state, &walk_id, 0.0, 0.0).unwrap();
    assert_eq!(outcome, GenerationOutcome::Generated(3));
}
