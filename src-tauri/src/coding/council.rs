//! Collect-time role council: architect / builder / critic agree a plan on the board.

use super::llm;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const MAX_COUNCILS: i64 = 2;
pub const ROLES: [&str; 3] = ["architect", "builder", "critic"];
const MAX_TURNS: usize = 9;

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
struct TurnEnvelope {
    message: String,
    #[serde(default)]
    plan: Option<AgreedPlan>,
    #[serde(default)]
    done: bool,
}

/// Run council deliberation until `facts.plan` is set. Returns the plan JSON string.
pub fn deliberate(
    state: &AppState,
    walk_id: &str,
    seed: &str,
    proposal_id: &str,
    title: &str,
    summary: &str,
) -> AppResult<AgreedPlan> {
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

    for turn in 0..MAX_TURNS {
        let role = ROLES[turn % ROLES.len()];
        let (brief, inbox) = {
            let db = state.db.lock();
            (
                db.board_brief(walk_id, role, seed)?,
                db.board_inbox(walk_id, role, true)?,
            )
        };
        let user = format!(
            "{brief}\n\n## your inbox\n{}\n\n## task\nTitle: {title}\nSummary: {summary}\n\n\
             You are the {role}. Post one short coordination message. \
             When the team agrees, set done=true and include plan with:\n\
             - goal, steps[], paths[] (repo-relative files to edit)\n\
             - verify[][] optional argv-only commands to prove the project works \
             (e.g. [[\"cargo\",\"test\"]], [[\"npm\",\"test\"]], [[\"pytest\",\"-q\"]]). \
             Prefer real project checks over nothing. No shell metacharacters.\n\
             - commit (bool): true to create a local Git commit after verify (usual); \
             false only when edits should stay uncommitted for a follow-up task.\n\
             Respond JSON only.",
            inbox.join("\n")
        );
        let content = llm::chat_json(
            &key,
            "You are an OnlyVibe board agent. Coordinate via short messages. \
             Plans must be runnable: include verify commands that exercise the project. \
             Decide whether to commit after verify. Never invent secrets.",
            &user,
        )?;
        let turn_msg: TurnEnvelope = serde_json::from_str(&content)
            .map_err(|_| AppError::msg("council returned invalid JSON"))?;
        {
            let db = state.db.lock();
            db.board_post(walk_id, role, "build", &turn_msg.message)?;
        }
        if turn_msg.done {
            if let Some(plan) = turn_msg.plan {
                return finalize_plan(state, walk_id, proposal_id, role, plan);
            }
        }
    }
    Err(AppError::msg("council timed out without an agreed plan"))
}

fn fixture_council(
    state: &AppState,
    walk_id: &str,
    proposal_id: &str,
    title: &str,
) -> AppResult<AgreedPlan> {
    let db = state.db.lock();
    db.board_post(walk_id, "architect", "build", &format!("Scope: {title}"))?;
    db.board_post(
        walk_id,
        "builder",
        "build",
        "Will touch src/a.rs and src/b.ts with fixture notes",
    )?;
    db.board_post(walk_id, "critic", "plan", "Looks good — locking plan")?;
    let plan = AgreedPlan {
        goal: title.to_string(),
        steps: vec![
            "Annotate src/a.rs".into(),
            "Annotate src/b.ts".into(),
        ],
        paths: vec!["src/a.rs".into(), "src/b.ts".into()],
        verify: vec![vec!["true".into()]],
        commit: true,
    };
    drop(db);
    finalize_plan(state, walk_id, proposal_id, "critic", plan)
}

fn finalize_plan(
    state: &AppState,
    walk_id: &str,
    proposal_id: &str,
    agent: &str,
    plan: AgreedPlan,
) -> AppResult<AgreedPlan> {
    if plan.paths.is_empty() {
        return Err(AppError::msg("agreed plan has no paths"));
    }
    let mut paths = Vec::new();
    for p in &plan.paths {
        paths.push(crate::persistence::Database::normalize_lock_path(p)?);
    }
    let plan = AgreedPlan {
        goal: plan.goal,
        steps: plan.steps,
        paths,
        verify: plan.verify,
        commit: plan.commit,
    };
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
        &format!(
            "Agreed plan: {} (commit={})",
            plan.goal, plan.commit
        ),
    )?;
    Ok(plan)
}
