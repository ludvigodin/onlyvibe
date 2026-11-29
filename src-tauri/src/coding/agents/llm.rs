//! Shared OpenAI chat helpers for Agents (recommender, implement) and Council planner/critic.

use crate::error::{AppError, AppResult};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

/// Strong default for plan / council (planner + critic).
pub const DEFAULT_MODEL: &str = "gpt-4o";
/// Cheaper/faster default for the recommender.
pub const DEFAULT_RECOMMEND_MODEL: &str = "gpt-4o-mini";

/// Which OpenAI chat model tier a caller wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTier {
    /// Recommender: faster/cheaper.
    Recommend,
    /// Planner / critic (and any other strong chat use).
    Plan,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    content: Option<String>,
    refusal: Option<String>,
}

fn env_model(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| default.into())
}

/// Strong / plan model. Override with `ONLYVIBE_OPENAI_MODEL`.
pub fn openai_model() -> String {
    env_model("ONLYVIBE_OPENAI_MODEL", DEFAULT_MODEL)
}

/// Recommender model. Override with `ONLYVIBE_OPENAI_RECOMMEND_MODEL`.
pub fn openai_recommend_model() -> String {
    env_model("ONLYVIBE_OPENAI_RECOMMEND_MODEL", DEFAULT_RECOMMEND_MODEL)
}

pub fn openai_model_for(tier: ModelTier) -> String {
    match tier {
        ModelTier::Recommend => openai_recommend_model(),
        ModelTier::Plan => openai_model(),
    }
}

pub fn fixture_agents() -> bool {
    if cfg!(test) {
        // Unit/integration tests always use deterministic agents (never hit the network).
        return true;
    }
    std::env::var("ONLYVIBE_CODE_PROVIDER")
        .map(|v| v.trim().eq_ignore_ascii_case("fixture"))
        .unwrap_or(false)
        || std::env::var("ONLYVIBE_AGENT")
            .map(|v| v.trim().eq_ignore_ascii_case("fixture"))
            .unwrap_or(false)
}

pub fn chat_json(api_key: &str, tier: ModelTier, system: &str, user: &str) -> AppResult<String> {
    let model = openai_model_for(tier);
    let body = json!({
        "model": model,
        "store": false,
        "max_completion_tokens": 4000,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ],
        "response_format": { "type": "json_object" }
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|_| AppError::msg("OpenAI client setup failed"))?;
    let mut last_err = AppError::msg("OpenAI request failed");
    for attempt in 0..3u64 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(attempt));
        }
        let resp = match client
            .post("https://api.openai.com/v1/chat/completions")
            .bearer_auth(api_key)
            .json(&body)
            .send()
        {
            Ok(r) => r,
            Err(e) => {
                last_err = AppError::msg(if e.is_timeout() {
                    "OpenAI request timed out"
                } else {
                    "OpenAI is unreachable"
                });
                continue;
            }
        };
        let status = resp.status();
        if status.is_success() {
            let parsed: ChatResponse = resp
                .json()
                .map_err(|_| AppError::msg("OpenAI returned an unreadable response"))?;
            let choice = parsed
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| AppError::msg("OpenAI returned no choices"))?;
            if let Some(refusal) = choice.message.refusal.filter(|r| !r.trim().is_empty()) {
                return Err(AppError::msg(format!(
                    "OpenAI declined: {}",
                    refusal.chars().take(120).collect::<String>()
                )));
            }
            if choice.finish_reason.as_deref() == Some("length") {
                return Err(AppError::msg("OpenAI output was truncated"));
            }
            return choice
                .message
                .content
                .filter(|c| !c.trim().is_empty())
                .ok_or_else(|| AppError::msg("OpenAI returned no content"));
        }
        last_err = match status.as_u16() {
            401 | 403 => return Err(AppError::msg("OpenAI rejected the API key")),
            429 => AppError::msg("OpenAI rate limit reached"),
            code => AppError::msg(format!("OpenAI returned status {code}")),
        };
        if !(status.as_u16() == 429 || status.is_server_error()) {
            return Err(last_err);
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_tier_defaults() {
        // Do not assert env overrides here — CI may set them. Defaults are the contract.
        assert_eq!(DEFAULT_MODEL, "gpt-4o");
        assert_eq!(DEFAULT_RECOMMEND_MODEL, "gpt-4o-mini");
        assert_ne!(DEFAULT_MODEL, DEFAULT_RECOMMEND_MODEL);
    }

    #[test]
    fn openai_model_for_matches_helpers() {
        assert_eq!(
            openai_model_for(ModelTier::Recommend),
            openai_recommend_model()
        );
        assert_eq!(openai_model_for(ModelTier::Plan), openai_model());
    }
}
