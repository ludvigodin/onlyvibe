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
        // Fix env var name - I used a space by mistake in new()
        let model = std::env::var("WALKVIBE_OLLAMA_MODEL").unwrap_or_else(|_| self.model.clone());
        let ctx = context
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let prompt = format!(
            "Return ONLY a JSON array with up to {count} objects. Each object must have keys text (string, max 48 chars), kind (always \"text\"), relatedTo (string array). Prefer short phrases and sentences (about 75% of items) over single words. Generate semantically related text for seed \"{seed}\" with optional context [{ctx}]. No commands, no code, no markdown."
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
            return Err(AppError::msg(format!(
                "ollama status {}",
                resp.status()
            )));
        }

        let parsed: OllamaResponse = resp
            .json()
            .map_err(|e| AppError::msg(format!("ollama parse: {e}")))?;
        let raw = parsed.response.unwrap_or_default();
        parse_generated(&raw, count)
    }
}

fn parse_generated(raw: &str, count: usize) -> AppResult<Vec<GeneratedText>> {
    let trimmed = raw.trim();
    // Accept either a raw array or an object wrapping an array
    let value: serde_json::Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => {
            let (start, end) = match (trimmed.find('['), trimmed.rfind(']')) {
                (Some(s), Some(e)) if e > s => (s, e),
                _ => return Err(AppError::msg("ollama response missing json array")),
            };
            serde_json::from_str(&trimmed[start..=end])
                .map_err(|e| AppError::msg(format!("ollama json: {e}")))?
        }
    };

    let arr = if let Some(a) = value.as_array() {
        a.clone()
    } else if let Some(a) = value.get("items").and_then(|v| v.as_array()) {
        a.clone()
    } else {
        return Err(AppError::msg("ollama response missing array"));
    };

    let mut out = Vec::new();
    for item in arr.into_iter().take(count) {
        let text = item
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .chars()
            .take(48)
            .collect::<String>();
        if text.is_empty() {
            continue;
        }
        // Never allow command-like payloads
        let lower = text.to_lowercase();
        if lower.contains("git ") || lower.starts_with("rm ") || lower.contains("sudo ") {
            continue;
        }
        let related = item
            .get("relatedTo")
            .or_else(|| item.get("related_to"))
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        out.push(GeneratedText {
            text,
            kind: "text".into(),
            related_to: related,
        });
    }
    if out.is_empty() {
        return Err(AppError::msg("ollama returned no usable texts"));
    }
    Ok(out)
}
