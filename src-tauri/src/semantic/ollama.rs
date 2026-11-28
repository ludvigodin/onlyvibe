use super::parse::parse_generated;
use super::{GeneratedText, SemanticProvider};
use crate::error::{AppError, AppResult};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

pub struct OllamaProvider {
    base_url: String,
    model: String,
}

impl OllamaProvider {
    pub fn new() -> Self {
        Self {
            base_url: "http://127.0.0.1:11434".into(),
            model: std::env::var("WALKVIBE_OLLAMA_MODEL").unwrap_or_else(|_| "llama3.2".into()),
        }
    }
}

impl Default for OllamaProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Deserialize)]
struct OllamaResponse {
    response: Option<String>,
}

impl SemanticProvider for OllamaProvider {
    fn generate(
        &self,
        seed: &str,
        context: &[String],
        count: usize,
    ) -> AppResult<Vec<GeneratedText>> {
        let model = std::env::var("WALKVIBE_OLLAMA_MODEL").unwrap_or_else(|_| self.model.clone());
        let nearby = context
            .iter()
            .take(16)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let prompt = format!(
            "Return ONLY a JSON object {{\"items\":[...]}} with up to {count} objects. Each object must have keys text (string, max 48 chars), kind (always \"text\"), relatedTo (string array). Prefer short phrases and sentences. Generate text related to seed \"{seed}\" and nearby text [{nearby}]. Avoid duplicating nearby text. No commands, no code, no markdown."
        );

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
            .map_err(|e| AppError::msg(e.to_string()))?;

        let body = json!({
            "model": model,
            "prompt": prompt,
            "stream": false,
            "format": "json",
            "options": { "temperature": 0.7 }
        });

        let resp = client
            .post(format!("{}/api/generate", self.base_url))
            .json(&body)
            .send()
            .map_err(|e| AppError::msg(format!("ollama unavailable: {e}")))?;

        if !resp.status().is_success() {
            return Err(AppError::msg(format!("ollama status {}", resp.status())));
        }

        let parsed: OllamaResponse = resp
            .json()
            .map_err(|e| AppError::msg(format!("ollama parse: {e}")))?;
        let raw = parsed.response.unwrap_or_default();
        parse_generated(&raw, count)
    }
}
