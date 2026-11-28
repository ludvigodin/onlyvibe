//! Shared OpenAI chat helpers for recommender and council agents.

use crate::error::{AppError, AppResult};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

pub const DEFAULT_MODEL: &str = "gpt-4o";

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

pub fn openai_model() -> String {
    std::env::var("ONLYVIBE_OPENAI_MODEL")
        .ok()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.into())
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

pub fn chat_json(api_key: &str, system: &str, user: &str) -> AppResult<String> {
    let model = openai_model();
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
