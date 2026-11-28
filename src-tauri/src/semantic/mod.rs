mod fallback;
mod ollama;
mod openai;
mod parse;

use crate::error::AppResult;
use serde::{Deserialize, Serialize};

pub use fallback::FallbackProvider;
pub use ollama::OllamaProvider;
pub use openai::OpenAiProvider;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedText {
    pub text: String,
    pub kind: String, // "text"
    pub related_to: Vec<String>,
}

pub trait SemanticProvider {
    fn generate(
        &self,
        seed: &str,
        context: &[String],
        count: usize,
    ) -> AppResult<Vec<GeneratedText>>;
}

pub struct SemanticService {
    openai: OpenAiProvider,
    ollama: OllamaProvider,
    fallback: FallbackProvider,
}

impl SemanticService {
    pub fn new() -> Self {
        Self {
            openai: OpenAiProvider::new(),
            ollama: OllamaProvider::new(),
            fallback: FallbackProvider::new(),
        }
    }

    pub fn generate(
        &self,
        seed: &str,
        context: &[String],
        count: usize,
        openai_api_key: Option<&str>,
    ) -> (Vec<GeneratedText>, String) {
        let capped = count.min(16);

        if let Some(key) = openai_api_key.map(str::trim).filter(|k| !k.is_empty()) {
            if let Ok(items) = self.openai.generate_with_key(key, seed, context, capped) {
                if !items.is_empty() {
                    return (items, "openai".into());
                }
            }
        }

        match self.ollama.generate(seed, context, capped) {
            Ok(items) if !items.is_empty() => (items, "ollama".into()),
            _ => match self.fallback.generate(seed, context, capped) {
                Ok(items) => (items, "fallback".into()),
                Err(_) => (Vec::new(), "fallback".into()),
            },
        }
    }
}

impl Default for SemanticService {
    fn default() -> Self {
        Self::new()
    }
}
