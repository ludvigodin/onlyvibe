//! Council Layer — decide and coordinate: plan, queue, path locks, verify/commit policy.
//!
//! Calls into Agents for implement/verify. Does not invent ambient recommendations (that is the
//! recommender agent feeding the Vibe Layer).

pub mod apply;
pub mod commit;

use crate::coding::agents::llm;
use crate::coding::context;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::path::Path;

pub const MAX_COUNCILS: i64 = 2;

fn default_commit() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgreedPlan {
    pub goal: String,
    pub steps: Vec<String>,
    pub paths: Vec<String>,
    /// Argv-only commands to run in the repo after implement (e.g. `["cargo","test"]`).
    #[serde(default)]
    pub verify: Vec<Vec<String>>,
    /// When true (default), create a local Git commit after verify succeeds.
    #[serde(default = "default_commit")]
    pub commit: bool,
}

#[derive(Debug, Deserialize)]
struct PlannerReply {
    #[serde(default)]
    message: String,
    goal: String,
    #[serde(default)]
    steps: Vec<String>,
    paths: Vec<String>,
    #[serde(default)]
    verify: Vec<Vec<String>>,
    #[serde(default = "default_commit")]
    commit: bool,
}

#[derive(Debug, Deserialize)]
struct CriticReply {
    message: String,
    #[serde(default)]
    accept: bool,
    #[serde(default)]
    plan: Option<AgreedPlan>,
}

impl From<PlannerReply> for AgreedPlan {
    fn from(r: PlannerReply) -> Self {
        Self {
            goal: r.goal,
            steps: r.steps,
            paths: r.paths,
            verify: r.verify,
            commit: r.commit,
        }
    }
}

fn format_task_brief(
    title: &str,
    summary: &str,
    why: &str,
    likely_paths: &[String],
    effort: &str,
) -> String {
    let mut brief = format!("Title: {title}\nSummary: {summary}\n");
    if !why.is_empty() {
        brief.push_str(&format!("Why now: {why}\n"));
    }
    if !effort.is_empty() {
        brief.push_str(&format!("Effort: {effort}\n"));
    }
    if !likely_paths.is_empty() {
        brief.push_str("Likely paths:\n");
        for p in likely_paths {
            brief.push_str(&format!("- {p}\n"));
        }
    }
    brief
}

/// What `paths[]` may contain; mirrors [`validate_plan`] so models get it right the first time.
fn path_rules() -> String {
    format!(
        "paths[] lists every file the work will touch: editable tracked files from the task, plus any new files to create. \
         A new file must be named explicitly, must not exist yet, and must {}. \
         When creating a setup file, also plan the source files its checks need. \
         Never list lockfiles; the ones project tools generate are committed automatically. \
         Dotfiles, other config files, binary assets, renames, and deletions are not possible.",
        context::new_file_rule()
    )
}

fn plan_schema_blurb() -> String {
    format!(
        "Respond JSON only with:\n\
         - message: short board note\n\
         - goal, steps[], paths[] (non-empty)\n\
         {} Prefer editing existing files; create one only when the task needs it.\n\
         - verify[][] optional argv-only commands to prove the project works \
         (e.g. [[\"cargo\",\"test\"]], [[\"npm\",\"test\"]], [[\"pytest\",\"-q\"]]). \
         Prefer real project checks over nothing. No shell metacharacters.\n\
         - commit (bool): true to create a local Git commit after verify (usual); \
         false only when edits should stay uncommitted for a follow-up task.",
        path_rules()
    )
}

/// Fast council: one planner LLM call, optional critic tweak, then lock the plan.
pub fn deliberate(
    state: &AppState,
    walk_id: &str,
    repo_path: &str,
    seed: &str,
    proposal_id: &str,
    title: &str,
    summary: &str,
    why: &str,
    likely_paths: &[String],
    effort: &str,
) -> AppResult<AgreedPlan> {
    let mut task = format_task_brief(title, summary, why, likely_paths, effort);
    {
        let db = state.db.lock();
        db.board_post(
            walk_id,
            "system",
            "plan",
            &format!("Council started for: {title} — {summary}"),
        )?;
    }

    let root = Path::new(repo_path);
    let mut tracked = context::allowlisted_tracked_paths(root)?;
    if tracked.is_empty() {
        return Err(AppError::msg(
            "This repository has no editable tracked source or text files",
        ));
    }
    // Files an earlier plan created but left uncommitted are OnlyVibe's to edit too.
    tracked.extend(
        state
            .db
            .lock()
            .applied_ledger(walk_id)?
            .into_keys()
            .filter(|path| context::is_plan_path_allowed(path)),
    );

    if llm::fixture_agents() {
        return fixture_council(state, walk_id, root, &tracked, proposal_id, title);
    }

    let tree = context::format_path_tree(&tracked.iter().cloned().collect::<Vec<_>>());
    task.push_str(&format!("\nEditable tracked files:\n{tree}"));
    let key = state
        .get_openai_key()
        .ok_or_else(|| AppError::msg("OpenAI API key required for council"))?;

    let (planner_msg, draft) =
        plan_with_retry(state, &key, walk_id, root, seed, &task, effort, &tracked)?;
    {
        let db = state.db.lock();
        let note = if planner_msg.trim().is_empty() {
            format!("Draft plan: {} ({} paths)", draft.goal, draft.paths.len())
        } else {
            planner_msg
        };
        db.board_post(walk_id, "planner", "plan", &note)?;
    }

    let plan = critic_pass(state, &key, walk_id, root, seed, &task, &draft, &tracked)?;
    finalize_plan(state, walk_id, proposal_id, "critic", plan)
}

fn plan_with_retry(
    state: &AppState,
    key: &str,
    walk_id: &str,
    root: &Path,
    seed: &str,
    task: &str,
    effort: &str,
    tracked: &HashSet<String>,
) -> AppResult<(String, AgreedPlan)> {
    let (msg, draft) = call_planner(state, key, walk_id, seed, task, effort, None)?;
    match validate_plan(draft, root, tracked) {
        Ok(plan) => Ok((msg, plan)),
        Err(first_err) => {
            let (msg2, retry) = call_planner(
                state,
                key,
                walk_id,
                seed,
                task,
                effort,
                Some(&first_err.to_string()),
            )?;
            let plan = validate_plan(retry, root, tracked).map_err(|e| {
                AppError::msg(format!(
                    "planner returned invalid paths after retry: {e} (first: {first_err})"
                ))
            })?;
            Ok((msg2, plan))
        }
    }
}

fn call_planner(
    state: &AppState,
    key: &str,
    walk_id: &str,
    seed: &str,
    task: &str,
    effort: &str,
    path_error: Option<&str>,
) -> AppResult<(String, AgreedPlan)> {
    let brief = {
        let db = state.db.lock();
        db.board_brief(walk_id, "planner", seed)?
    };
    let effort_hint = if effort.is_empty() {
        String::new()
    } else {
        format!(" Keep scope to effort {effort}.")
    };
    let mut user = format!(
        "{brief}\n\n## task\n{task}\n\
         You are the planner. Produce one runnable AgreedPlan in a single shot. \
         Prefer the likely_paths above when agreeing paths[].{effort_hint}\n\
         {}\n{}",
        plan_schema_blurb(),
        if let Some(err) = path_error {
            format!("\n## previous plan rejected\n{err}\nFix paths and reply again.")
        } else {
            String::new()
        }
    );
    if user.len() > 12_000 {
        let mut end = 12_000;
        while !user.is_char_boundary(end) {
            end -= 1;
        }
        user.truncate(end);
    }
    let content = llm::chat_json(
        key,
        llm::ModelTier::Plan,
        "You are an OnlyVibe planner. Emit one concrete plan JSON. \
         Plans must be runnable: include verify commands that exercise the project. \
         Decide whether to commit after verify. Never invent secrets.",
        &user,
    )?;
    let reply: PlannerReply = serde_json::from_str(&content)
        .map_err(|_| AppError::msg("planner returned invalid JSON"))?;
    let message = reply.message.clone();
    Ok((message, reply.into()))
}

fn critic_pass(
    state: &AppState,
    key: &str,
    walk_id: &str,
    root: &Path,
    seed: &str,
    task: &str,
    draft: &AgreedPlan,
    tracked: &HashSet<String>,
) -> AppResult<AgreedPlan> {
    let (brief, inbox) = {
        let db = state.db.lock();
        (
            db.board_brief(walk_id, "critic", seed)?,
            db.board_inbox(walk_id, "critic", true)?,
        )
    };
    let plan_json = serde_json::to_string(draft).map_err(|e| AppError::msg(e.to_string()))?;
    let user = format!(
        "{brief}\n\n## your inbox\n{}\n\n## task\n{task}\n\
         ## draft plan\n{plan_json}\n\n\
         You are the critic. Accept the plan or return a revised plan JSON. Respond JSON only:\n\
         - message: short board note\n\
         - accept: true to keep the draft as-is\n\
         - plan: optional revised AgreedPlan (goal, steps, paths, verify, commit) when accept=false\n\
         {}",
        inbox.join("\n"),
        path_rules()
    );
    let content = llm::chat_json(
        key,
        llm::ModelTier::Plan,
        "You are an OnlyVibe critic. Approve a sound plan or tighten paths/verify/commit. \
         Keep paths non-empty and drop new files the task does not need. \
         Never invent secrets.",
        &user,
    )?;
    let reply: CriticReply = serde_json::from_str(&content)
        .map_err(|_| AppError::msg("critic returned invalid JSON"))?;
    {
        let db = state.db.lock();
        let note = if reply.message.trim().is_empty() {
            if reply.accept || reply.plan.is_none() {
                "Accepted plan".into()
            } else {
                "Tweaked plan".into()
            }
        } else {
            reply.message.clone()
        };
        db.board_post(walk_id, "critic", "plan", &note)?;
    }

    if reply.accept || reply.plan.is_none() {
        return Ok(draft.clone());
    }
    let revised = reply.plan.unwrap();
    match validate_plan(revised, root, tracked) {
        Ok(plan) => Ok(plan),
        Err(e) => {
            let db = state.db.lock();
            let _ = db.board_post(
                walk_id,
                "critic",
                "plan",
                &format!("Tweak rejected ({e}); keeping draft"),
            );
            Ok(draft.clone())
        }
    }
}

/// Every path must be an editable tracked file or a file the plan may create.
fn validate_plan(
    plan: AgreedPlan,
    root: &Path,
    tracked: &HashSet<String>,
) -> AppResult<AgreedPlan> {
    let plan = normalize_plan(plan)?;
    for path in plan.paths.iter().filter(|path| !tracked.contains(*path)) {
        context::check_new_file(root, path)?;
    }
    Ok(plan)
}

fn fixture_council(
    state: &AppState,
    walk_id: &str,
    root: &Path,
    tracked: &HashSet<String>,
    proposal_id: &str,
    title: &str,
) -> AppResult<AgreedPlan> {
    let db = state.db.lock();
    db.board_post(walk_id, "planner", "plan", &format!("Draft plan: {title}"))?;
    db.board_post(walk_id, "critic", "plan", "Accepted plan")?;
    let plan = AgreedPlan {
        goal: title.to_string(),
        steps: vec!["Annotate src/a.rs".into(), "Annotate src/b.ts".into()],
        paths: vec!["src/a.rs".into(), "src/b.ts".into()],
        verify: vec![vec!["true".into()]],
        commit: true,
    };
    drop(db);
    let plan = validate_plan(plan, root, tracked)?;
    finalize_plan(state, walk_id, proposal_id, "critic", plan)
}

fn normalize_plan(plan: AgreedPlan) -> AppResult<AgreedPlan> {
    if plan.paths.is_empty() {
        return Err(AppError::msg("agreed plan has no paths"));
    }
    let mut paths = Vec::new();
    for p in &plan.paths {
        if p.trim().is_empty() {
            return Err(AppError::msg("agreed plan has an empty path"));
        }
        paths.push(crate::persistence::Database::normalize_lock_path(p)?);
    }
    Ok(AgreedPlan {
        goal: plan.goal,
        steps: plan.steps,
        paths,
        verify: plan.verify,
        commit: plan.commit,
    })
}

fn finalize_plan(
    state: &AppState,
    walk_id: &str,
    proposal_id: &str,
    agent: &str,
    plan: AgreedPlan,
) -> AppResult<AgreedPlan> {
    let plan = normalize_plan(plan)?;
    let value = serde_json::to_string(&json!({
        "goal": plan.goal,
        "steps": plan.steps,
        "paths": plan.paths,
        "verify": plan.verify,
        "commit": plan.commit,
        "proposal_id": proposal_id,
    }))
    .map_err(|e| AppError::msg(e.to_string()))?;
    let db = state.db.lock();
    db.board_set_fact(walk_id, &format!("plan:{proposal_id}"), &value, agent)?;
    db.board_post(
        walk_id,
        agent,
        "plan",
        &format!("Agreed plan: {} (commit={})", plan.goal, plan.commit),
    )?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_edit_tracked_paths_or_create_allowed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        crate::git::run_git_bytes(Some(root), &["init"]).unwrap();
        std::fs::write(root.join("idea.txt"), "a notes app\n").unwrap();
        std::fs::write(root.join("untracked.txt"), "someone else's\n").unwrap();
        let tracked = HashSet::from(["idea.txt".to_string()]);
        let plan = AgreedPlan {
            goal: "Draft the navigation wireframe".into(),
            steps: vec![],
            paths: vec!["./idea.txt".into()],
            verify: vec![],
            commit: false,
        };
        let with = |path: &str| {
            let mut plan = plan.clone();
            plan.paths.push(path.into());
            validate_plan(plan, root, &tracked)
        };
        assert_eq!(
            with("./docs/new-notes.txt").unwrap().paths,
            ["idea.txt", "docs/new-notes.txt"]
        );
        assert!(with("package.json").is_ok());
        for path in [
            "designs/wireframes.sketch",
            "untracked.txt",
            ".env",
            "package-lock.json",
        ] {
            let error = with(path).unwrap_err();
            assert!(error.to_string().contains(path), "{error}");
        }
    }

    #[test]
    fn normalize_plan_rejects_empty_paths() {
        let err = normalize_plan(AgreedPlan {
            goal: "g".into(),
            steps: vec![],
            paths: vec![],
            verify: vec![],
            commit: true,
        })
        .unwrap_err();
        assert!(err.to_string().contains("no paths"), "{err}");
    }

    #[test]
    fn normalize_plan_rejects_blank_path_entry() {
        let err = normalize_plan(AgreedPlan {
            goal: "g".into(),
            steps: vec![],
            paths: vec!["  ".into()],
            verify: vec![],
            commit: true,
        })
        .unwrap_err();
        assert!(err.to_string().contains("empty path"), "{err}");
    }

    #[test]
    fn normalize_plan_normalizes_slashes() {
        let plan = normalize_plan(AgreedPlan {
            goal: "g".into(),
            steps: vec![],
            paths: vec!["src\\\\a.rs".into(), "./src/b.ts".into()],
            verify: vec![],
            commit: false,
        })
        .unwrap();
        assert_eq!(plan.paths, vec!["src/a.rs", "src/b.ts"]);
        assert!(!plan.commit);
    }
}
