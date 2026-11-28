use super::parse::parse_generated;
use super::{GeneratedText, SemanticProvider};
use crate::error::{AppError, AppResult};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

pub struct OpenAiProvider {
    model: String,
}

impl OpenAiProvider {
    pub fn new() -> Self {
        Self {
            model: std::env::var("WALKVIBE_OPENAI_MODEL")
                .unwrap_or_else(|_| "gpt-4o-mini".into()),
        }
    }

    pub fn generate_with_key(
        &self,
        api_key: &str,
        seed: &str,
        context: &[String],
        count: usize,
    ) -> AppResult<Vec<GeneratedText>> {
        let key = api_key.trim();
        if key.is_empty() {
            return Err(AppError::msg("OpenAI API key is empty"));
        }

        let nearby = context
            .iter()
            .take(16)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n- ");
        let nearby_block = if nearby.is_empty() {
            "(none yet)".to_string()
        } else {
            format!("- {nearby}")
        };

        let system = "You generate short collectible text fragments for a walking exploration game. Return ONLY valid JSON with shape {\"items\":[{\"text\":\"...\",\"kind\":\"text\",\"relatedTo\":[\"...\"]}]}. Prefer short phrases and sentences. Never return commands, code, URLs, or shell instructions.";
        let user = format!(
            "Seed: \"{seed}\"\nNearby text currently around the player:\n{nearby_block}\n\nGenerate up to {count} new text fragments that feel semantically related to the seed and especially to the nearby text. Avoid duplicates of the nearby text. Each text max 48 characters."
        );

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| AppError::msg(e.to_string()))?;

        let body = json!({
            "model": self.model,
            "temperature": 0.8,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user }
            ]
        });

        let resp = client
            .post("https://api.openai.com/v1/chat/completions")
            .bearer_auth(key)
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .map_err(|e| AppError::msg(format!("OpenAI unavailable: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            let brief = body.chars().take(180).collect::<String>();
            return Err(AppError::msg(format!("OpenAI status {status}: {brief}")));
        }

        let parsed: ChatResponse = resp
            .json()
            .map_err(|e| AppError::msg(format!("OpenAI parse: {e}")))?;
        let content = parsed
            .choices
            .first()
            .and_then(|c| c.message.content.as_deref())
            .unwrap_or("");
        parse_generated(content, count)
    }
}

impl Default for OpenAiProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    content: Option<String>,
}

impl SemanticProvider for OpenAiProvider {
    fn generate(
        &self,
        _seed: &str,
        _context: &[String],
        _count: usize,
    ) -> AppResult<Vec<GeneratedText>> {
        Err(AppError::msg("OpenAI requires an API key"))
    }
}
