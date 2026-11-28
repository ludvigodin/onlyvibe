use super::{GeneratedText, SemanticProvider};
use crate::error::AppResult;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

pub struct FallbackProvider {
    associations: HashMap<&'static str, Vec<&'static str>>,
    sentences: Vec<&'static str>,
}

impl FallbackProvider {
    pub fn new() -> Self {
        let mut associations = HashMap::new();
        let pairs: &[(&str, &[&str])] = &[
            (
                "walk",
                &[
                    "path",
                    "stride",
                    "footsteps on soft ground",
                    "a quiet stretch of trail",
                    "walking toward the next idea",
                    "pace settles into rhythm",
                ],
            ),
            (
                "tree",
                &[
                    "leaf",
                    "shade beneath tall trees",
                    "roots holding the soil",
                    "branches writing across the sky",
                    "a green canopy overhead",
                ],
            ),
            (
                "code",
                &[
                    "function",
                    "clean readable code",
                    "refactor until it breathes",
                    "syntax finding its shape",
                    "modules talking quietly",
                ],
            ),
            (
                "git",
                &[
                    "commit",
                    "local version control",
                    "history kept in small steps",
                    "a branch opening sideways",
                    "diff glowing in the margin",
                ],
            ),
            (
                "idea",
                &[
                    "spark",
                    "a quiet new idea",
                    "thoughts gathering nearby",
                    "insight arriving mid-step",
                    "sketch of something unfinished",
                ],
            ),
            (
                "light",
                &[
                    "glow",
                    "morning light on water",
                    "a lantern in the dusk",
                    "shimmer along the path",
                    "dawn warming the ground",
                ],
            ),
            (
                "water",
                &[
                    "river",
                    "clear flowing water",
                    "ripples following your steps",
                    "a stream beside the trail",
                    "shore holding soft stones",
                ],
            ),
            (
                "stone",
                &[
                    "rock",
                    "mossy stone by the path",
                    "pebbles underfoot",
                    "a cliff edged with lichen",
                    "granite catching the sun",
                ],
            ),
            (
                "music",
                &[
                    "melody",
                    "a soft walking tune",
                    "rhythm in the footsteps",
                    "harmony between two thoughts",
                    "tempo matching your pace",
                ],
            ),
            (
                "memory",
                &[
                    "echo",
                    "remembered footsteps",
                    "a keepsake in the grass",
                    "trace of an earlier walk",
                    "archive of quiet moments",
                ],
            ),
            (
                "garden",
                &[
                    "bloom",
                    "quiet garden path",
                    "seeds waiting under soil",
                    "petals leaning toward light",
                    "vines curling around a fence",
                ],
            ),
            (
                "mountain",
                &[
                    "peak",
                    "wind on the ridge",
                    "ascent through thin air",
                    "valley opening below",
                    "summit still a little farther",
                ],
            ),
            (
                "cloud",
                &[
                    "drift",
                    "clouds over the meadow",
                    "mist softening the horizon",
                    "sky rewriting itself",
                    "haze above the trail",
                ],
            ),
            (
                "fire",
                &[
                    "ember",
                    "embers in the dusk",
                    "warmth held in cupped hands",
                    "a hearth waiting nearby",
                    "spark leaping once then gone",
                ],
            ),
            (
                "map",
                &[
                    "route",
                    "chart the next mile",
                    "compass pointing homeward",
                    "markers left for later",
                    "terrain folding into lines",
                ],
            ),
            (
                "book",
                &[
                    "page",
                    "notes in the margin",
                    "a chapter still unwritten",
                    "story walking beside you",
                    "spine cracked from use",
                ],
            ),
            (
                "star",
                &[
                    "night",
                    "stars above the trail",
                    "constellation like a rumor",
                    "orbit of a private thought",
                    "twinkle between the leaves",
                ],
            ),
            (
                "wind",
                &[
                    "breeze",
                    "wind through the grass",
                    "a whisper along the fence",
                    "gust turning the pages",
                    "air tasting like rain",
                ],
            ),
            (
                "home",
                &[
                    "hearth",
                    "the road back home",
                    "porch light in the distance",
                    "shelter after a long walk",
                    "door left almost closed",
                ],
            ),
            (
                "dream",
                &[
                    "vision",
                    "a waking dream",
                    "reverie between two steps",
                    "wish carried lightly",
                    "nightscape under open sky",
                ],
            ),
        ];
        for (key, values) in pairs {
            associations.insert(*key, values.to_vec());
        }

        let sentences = vec![
            "words gathering nearby",
            "a collected thought",
            "quiet stretch of trail",
            "something worth keeping",
            "sentence waiting to be found",
            "ideas blooming underfoot",
            "a line of text in the grass",
            "meaning just out of reach",
            "phrase catching the light",
            "story starting mid-step",
            "language leaning closer",
            "a soft prompt on the wind",
            "notes scattered along the path",
            "the next sentence appears",
            "thoughts walking with you",
            "small words becoming clear",
            "a paragraph of open air",
            "clues written into the ground",
            "echo of a half-finished line",
            "presence shaped like language",
        ];

        Self {
            associations,
            sentences,
        }
    }

    fn tokenize(text: &str) -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| s.len() > 2)
            .map(|s| s.to_string())
            .collect()
    }

    fn stable_index(seed: &str, salt: &str, modulo: usize) -> usize {
        if modulo == 0 {
            return 0;
        }
        let mut hasher = Sha256::new();
        hasher.update(seed.as_bytes());
        hasher.update(salt.as_bytes());
        let digest = hasher.finalize();
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&digest[..8]);
        (u64::from_le_bytes(bytes) as usize) % modulo
    }

    fn prefer_sentence(seed: &str, salt: &str) -> bool {
        // Roughly 75% sentences around the player.
        Self::stable_index(seed, salt, 100) < 75
    }
}

impl Default for FallbackProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl SemanticProvider for FallbackProvider {
    fn generate(
        &self,
        seed: &str,
        context: &[String],
        count: usize,
    ) -> AppResult<Vec<GeneratedText>> {
        let mut tokens = Self::tokenize(seed);
        for c in context {
            tokens.extend(Self::tokenize(c));
        }
        if tokens.is_empty() {
            tokens.push("walk".into());
        }

        let mut seen: HashSet<String> = HashSet::new();
        for t in &tokens {
            seen.insert(t.clone());
        }
        for c in context {
            seen.insert(c.to_lowercase());
        }

        let mut out = Vec::new();
        let mut i = 0usize;
        while out.len() < count && i < count * 10 {
            let token = &tokens[i % tokens.len()];
            let want_sentence = Self::prefer_sentence(seed, &format!("prefer-{token}-{i}"));

            if want_sentence {
                let sentence = self.sentences
                    [Self::stable_index(seed, &format!("sent-{token}-{i}"), self.sentences.len())];
                let text = if i % 3 == 0 {
                    format!("{sentence} ({token})")
                } else {
                    sentence.to_string()
                };
                let lower = text.to_lowercase();
                if seen.insert(lower) {
                    out.push(GeneratedText {
                        text,
                        kind: "text".into(),
                        related_to: vec![token.clone()],
                    });
                    i += 1;
                    continue;
                }
            }

            let assoc = self
                .associations
                .get(token.as_str())
                .cloned()
                .unwrap_or_else(|| {
                    vec![
                        "a nearby related thought",
                        "path opening ahead",
                        "echo of the seed",
                        "signal in the grass",
                        "horizon holding still",
                    ]
                });

            // Prefer multi-word associations when aiming for denser phrases.
            let candidates: Vec<&str> = if want_sentence {
                let phrases: Vec<&str> = assoc.iter().copied().filter(|s| s.contains(' ')).collect();
                if phrases.is_empty() {
                    assoc
                } else {
                    phrases
                }
            } else {
                assoc
            };

            let pick = candidates[Self::stable_index(seed, &format!("{token}-{i}"), candidates.len())];
            let lower = pick.to_lowercase();
            if seen.insert(lower) {
                out.push(GeneratedText {
                    text: pick.to_string(),
                    kind: "text".into(),
                    related_to: vec![token.clone()],
                });
            }
            i += 1;
        }

        let mut g = 0usize;
        while out.len() < count && g < self.sentences.len() * 4 {
            let sentence = self.sentences
                [Self::stable_index(seed, &format!("fill-{g}"), self.sentences.len())];
            let text = format!(
                "{sentence} · {}",
                seed.chars().take(16).collect::<String>()
            );
            let key = text.to_lowercase();
            if seen.insert(key) {
                out.push(GeneratedText {
                    text,
                    kind: "text".into(),
                    related_to: vec![seed.to_string()],
                });
            }
            g += 1;
        }

        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_without_duplicates() {
        let provider = FallbackProvider::new();
        let items = provider
            .generate("tree garden", &["leaf".into()], 8)
            .unwrap();
        assert!(!items.is_empty());
        let mut set = HashSet::new();
        for item in &items {
            assert!(set.insert(item.text.to_lowercase()));
        }
    }

    #[test]
    fn all_items_are_text() {
        let provider = FallbackProvider::new();
        let items = provider.generate("walk idea light", &[], 12).unwrap();
        assert!(!items.is_empty());
        assert!(items.iter().all(|i| i.kind == "text"));
    }
}
