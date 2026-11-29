//! Council Layer — decide and coordinate: plan, queue, path locks, verify/commit policy.
//!
//! Calls into Agents for implement/verify. Does not invent ambient recommendations (that is the
//! recommender agent feeding the Vibe Layer).

pub mod apply;
pub mod commit;

use crate::coding::agents::llm;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::json;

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

fn plan_schema_blurb() -> &'static str {
    "Respond JSON only with:\n\
     - message: short board note\n\
     - goal, steps[], paths[] (non-empty repo-relative files to edit)\n\
     - verify[][] optional argv-only commands to prove the project works \
     (e.g. [[\"cargo\",\"test\"]], [[\"npm\",\"test\"]], [[\"pytest\",\"-q\"]]). \
     Prefer real project checks over nothing. No shell metacharacters.\n\
     - commit (bool): true to create a local Git commit after verify (usual); \
     false only when edits should stay uncommitted for a follow-up task."
}

/// Fast council: one planner LLM call, optional critic tweak, then lock the plan.
pub fn deliberate(
    state: &AppState,
    walk_id: &str,
    seed: &str,
    proposal_id: &str,
    title: &str,
    summary: &str,
    why: &str,
    likely_paths: &[String],
    effort: &str,
) -> AppResult<AgreedPlan> {
    let task = format_task_brief(title, summary, why, likely_paths, effort);
    {
        let db = state.db.lock();
        db.board_post(
            walk_id,
            "system",
            "plan",
            &format!("Council started for: {title} — {summary}"),
        )?;
    }

    if llm::fixture_agents() {
        return fixture_council(state, walk_id, proposal_id, title);
    }

    let key = state
        .get_openai_key()
        .ok_or_else(|| AppError::msg("OpenAI API key required for council"))?;

    let (planner_msg, draft) = plan_with_retry(state, &key, walk_id, seed, &task, effort)?;
    {
        let db = state.db.lock();
        let note = if planner_msg.trim().is_empty() {
            format!("Draft plan: {} ({} paths)", draft.goal, draft.paths.len())
        } else {
            planner_msg
        };
        db.board_post(walk_id, "planner", "plan", &note)?;
    }

    let plan = critic_pass(state, &key, walk_id, seed, &task, &draft)?;
    finalize_plan(state, walk_id, proposal_id, "critic", plan)
}

fn plan_with_retry(
    state: &AppState,
    key: &str,
    walk_id: &str,
    seed: &str,
    task: &str,
    effort: &str,
) -> AppResult<(String, AgreedPlan)> {
    let (msg, draft) = call_planner(state, key, walk_id, seed, task, effort, None)?;
    match normalize_plan(draft) {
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
            let plan = normalize_plan(retry).map_err(|e| {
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
        user.truncate(12_000);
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
    seed: &str,
    task: &str,
    draft: &AgreedPlan,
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
         - plan: optional revised AgreedPlan (goal, steps, paths, verify, commit) when accept=false",
        inbox.join("\n")
    );
    let content = llm::chat_json(
        key,
        llm::ModelTier::Plan,
        "You are an OnlyVibe critic. Approve a sound plan or tighten paths/verify/commit. \
         Keep paths non-empty and repo-relative. Never invent secrets.",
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
    match normalize_plan(revised) {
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

fn fixture_council(
    state: &AppState,
    walk_id: &str,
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
