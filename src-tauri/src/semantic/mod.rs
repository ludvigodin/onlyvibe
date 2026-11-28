mod fallback;
mod ollama;

use crate::error::AppResult;
use serde::{Deserialize, Serialize};

pub use fallback::FallbackProvider;
pub use ollama::OllamaProvider;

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
    ollama: OllamaProvider,
    fallback: FallbackProvider,
}

impl SemanticService {
    pub fn new() -> Self {
        Self {
            ollama: OllamaProvider::new(),
            fallback: FallbackProvider::new(),
        }
    }

    pub fn generate(
        &self,
        seed: &str,
        context: &[String],
        count: usize,
    ) -> (Vec<GeneratedText>, String) {
        let capped = count.min(16);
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
