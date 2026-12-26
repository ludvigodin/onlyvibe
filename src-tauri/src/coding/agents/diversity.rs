//! Deterministic near-duplicate detection for recommender titles.
//!
//! No ML deps: normalize + exact match + Jaccard token overlap of significant words.

use std::collections::HashSet;

/// Lowercase, strip punctuation to spaces, collapse whitespace.
pub fn normalize_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            for lower in c.to_lowercase() {
                out.push(lower);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Common function words ignored for overlap (kept short; titles are already terse).
const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "for", "to", "of", "in", "on", "at", "by", "with", "from",
    "into", "over", "near", "as", "is", "be", "this", "that", "it", "its", "via", "up",
];

/// Significant tokens from a title (normalized, stopwords dropped).
/// Keeps len ≥ 2 words, plus pure numeric tokens (so fixture `(2)` variants stay distinct).
pub fn significant_tokens(s: &str) -> Vec<String> {
    normalize_title(s)
        .split_whitespace()
        .filter(|t| {
            if t.chars().all(|c| c.is_ascii_digit()) {
                return !t.is_empty();
            }
            t.len() >= 2 && !STOPWORDS.contains(t)
        })
        .map(str::to_string)
        .collect()
}

fn token_set(s: &str) -> HashSet<String> {
    significant_tokens(s).into_iter().collect()
}

/// True when titles are an exact normalized match or share high significant-token overlap.
pub fn titles_too_similar(a: &str, b: &str) -> bool {
    let na = normalize_title(a);
    let nb = normalize_title(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let sa = token_set(a);
    let sb = token_set(b);
    if sa.is_empty() || sb.is_empty() {
        return false;
    }
    if sa == sb {
        return true;
    }
    let inter = sa.intersection(&sb).count();
    if inter == 0 {
        return false;
    }
    let union = sa.union(&sb).count();
    // Jaccard ≥ 0.75 → near-duplicate (e.g. 3/4 shared).
    // Keep below 2/3 so "Improve foo" vs "Improve foo 2" (fixture variants) stay distinct.
    let jaccard = inter as f64 / union as f64;
    if jaccard >= 0.75 {
        return true;
    }
    // Many shared significant words relative to the shorter title.
    let shorter = sa.len().min(sb.len());
    shorter >= 3 && inter * 10 >= shorter * 8
}

/// True if `title` is too similar to any entry in `against`.
pub fn is_near_duplicate(title: &str, against: &[String]) -> bool {
    against.iter().any(|other| titles_too_similar(title, other))
}

/// Pull a bare title out of Fix 4 walk-memory lines
/// (`Title — summary`, `Title (stale)`, `Title: reason`).
pub fn title_from_memory_line(line: &str) -> String {
    let line = line.trim();
    if line.is_empty() {
        return String::new();
    }
    if let Some((title, _)) = line.split_once(" — ") {
        return title.trim().to_string();
    }
    for suffix in [" (stale)", " (failed)"] {
        if let Some(t) = line.strip_suffix(suffix) {
            return t.trim().to_string();
        }
    }
    // Fail notes: `Title: reason` (first `: ` only).
    if let Some((title, _)) = line.split_once(": ") {
        return title.trim().to_string();
    }
    line.to_string()
}

/// Titles the recommender must not near-duplicate: map and collected ideas + walk memory.
pub fn avoid_titles_from_context(
    existing_ideas: &[String],
    collected: &[String],
    recent_applied: &[String],
    skipped_or_failed: &[String],
    fail_notes: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() {
            out.push(s);
        }
    };
    for t in existing_ideas {
        push(t.trim().to_string());
    }
    for line in collected
        .iter()
        .chain(recent_applied.iter())
        .chain(skipped_or_failed.iter())
        .chain(fail_notes.iter())
    {
        push(title_from_memory_line(line));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_punct_and_case() {
        assert_eq!(normalize_title("  Add Login-Button! "), "add login button");
        assert_eq!(
            normalize_title("Near “Foo”: refine a.rs"),
            "near foo refine a rs"
        );
    }

    #[test]
    fn exact_normalized_match() {
        assert!(titles_too_similar("Add login button", "add Login Button!"));
        assert!(!titles_too_similar(
            "Add login button",
            "Rewrite auth middleware"
        ));
    }

    #[test]
    fn high_token_overlap_is_duplicate() {
        assert!(titles_too_similar(
            "Add a login form for users",
            "Add login form for the users"
        ));
        assert!(titles_too_similar(
            "Fix navigation bug in sidebar",
            "Fix navigation bug in the sidebar panel"
        ));
    }

    #[test]
    fn fixture_variants_stay_distinct() {
        assert!(!titles_too_similar("Improve a.rs", "Improve a.rs (2)"));
        assert!(!titles_too_similar(
            "Near “Foo”: refine a.rs",
            "Near “Foo”: extend a.rs (2)"
        ));
    }

    #[test]
    fn different_areas_not_duplicates() {
        assert!(!titles_too_similar(
            "Add settings toggle in HUD",
            "Cover recommender diversity with unit tests"
        ));
        assert!(!titles_too_similar(
            "Clean up dead imports in apply.rs",
            "Document coding enrollment flow"
        ));
    }

    #[test]
    fn is_near_duplicate_scans_list() {
        let existing = vec!["Add login button".into(), "Improve README".into()];
        assert!(is_near_duplicate("add Login Button!", &existing));
        assert!(!is_near_duplicate("Wire OpenAI retries", &existing));
    }

    #[test]
    fn memory_line_title_strips_suffixes() {
        assert_eq!(
            title_from_memory_line("Tighten a.rs — Add a doc comment"),
            "Tighten a.rs"
        );
        assert_eq!(title_from_memory_line("Improve nav (stale)"), "Improve nav");
        assert_eq!(
            title_from_memory_line("Broken verify (failed)"),
            "Broken verify"
        );
        assert_eq!(
            title_from_memory_line("Broken verify: cargo test exploded"),
            "Broken verify"
        );
        assert_eq!(title_from_memory_line("Plain title"), "Plain title");
    }

    #[test]
    fn avoid_titles_merges_map_and_memory() {
        let avoid = avoid_titles_from_context(
            &["Ready idea".into()],
            &["Collected idea — waits its turn".into()],
            &["Applied one — did the thing".into()],
            &["Old idea (stale)".into()],
            &["Failed idea: verify blew up".into()],
        );
        assert!(avoid.iter().any(|t| t == "Ready idea"));
        assert!(avoid.iter().any(|t| t == "Applied one"));
        assert!(is_near_duplicate("Collected the idea", &avoid));
        assert!(avoid.iter().any(|t| t == "Old idea"));
        assert!(avoid.iter().any(|t| t == "Failed idea"));
        assert!(is_near_duplicate("applied One!", &avoid));
    }
}
