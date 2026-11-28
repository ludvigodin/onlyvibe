use super::GeneratedText;
use crate::error::{AppError, AppResult};

pub fn parse_generated(raw: &str, count: usize) -> AppResult<Vec<GeneratedText>> {
    let trimmed = raw.trim();
    let value: serde_json::Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => {
            let (start, end) = match (trimmed.find('['), trimmed.rfind(']')) {
                (Some(s), Some(e)) if e > s => (s, e),
                _ => return Err(AppError::msg("model response missing json array")),
            };
            serde_json::from_str(&trimmed[start..=end])
                .map_err(|e| AppError::msg(format!("model json: {e}")))?
        }
    };

    let arr = if let Some(a) = value.as_array() {
        a.clone()
    } else if let Some(a) = value
        .get("items")
        .or_else(|| value.get("texts"))
        .and_then(|v| v.as_array())
    {
        a.clone()
    } else {
        return Err(AppError::msg("model response missing array"));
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
        return Err(AppError::msg("model returned no usable texts"));
    }
    Ok(out)
}
