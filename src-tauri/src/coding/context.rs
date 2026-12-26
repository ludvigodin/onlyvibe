//! Bounded, default-deny source context for code proposals.
//!
//! Only tracked, regular, non-executable, UTF-8/LF files with an allowlisted extension are ever
//! read. Symlinks are never followed and every path is contained under the repository root.
//! Manifests (package.json, Cargo.toml, …) may be summarized separately for the recommender.

use crate::error::{AppError, AppResult};
use crate::git;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_FILE_BYTES: usize = 32 * 1024;
/// Generated lockfiles are only hashed and committed, never sent, so they may be much larger.
const MAX_LOCKFILE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_REQUEST_BYTES: usize = 96 * 1024;
/// Relevant source files included in recommender / context snapshots (focused, not a dump).
pub const MAX_CONTEXT_FILES: usize = 5;
/// Per-file character budget when rendering excerpts into the recommender prompt.
pub const MAX_EXCERPT_CHARS: usize = 900;
const MAX_TREE_ENTRIES: usize = 80;
const MAX_TREE_CHARS: usize = 4_000;
const MAX_COMMIT_SUBJECTS: usize = 8;
const MAX_MANIFESTS: usize = 6;
const MAX_MANIFEST_BYTES: usize = 16 * 1024;
const MAX_MANIFEST_SUMMARY_CHARS: usize = 1_200;
const MAX_README_EXCERPT_CHARS: usize = 800;

/// Bounds for lightweight repo-signal scans (must stay cheap for in-walk replenishment).
const MAX_SIGNAL_SCAN_FILES: usize = 48;
const MAX_SIGNAL_SCAN_BYTES: usize = 16 * 1024;
const MAX_SIGNAL_HITS: usize = 24;
const MAX_RECENT_FILES: usize = 16;
const MAX_RECENT_COMMITS_FOR_NAMES: usize = 12;
const MAX_THIN_TEST_HINTS: usize = 8;
const MAX_SEED_MATCH_LIST: usize = 8;

const MARKER_NEEDLES: &[&str] = &["TODO", "FIXME", "XXX", "HACK"];
const INCOMPLETE_NEEDLES: &[&str] = &[
    "unimplemented!()",
    "todo!()",
    "NotImplementedError",
    "NotImplemented",
    "throw new Error(\"TODO",
    "throw new Error('TODO",
    "raise NotImplemented",
];

#[derive(Debug, Clone)]
pub struct SnapshotFile {
    pub path: String,
    pub bytes: Vec<u8>,
    pub text: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct ManifestSummary {
    pub path: String,
    pub summary: String,
}

/// Compact, bounded repo cues that ground recommendations (no test runs, no network).
#[derive(Debug, Clone, Default)]
pub struct RepoSignals {
    /// Paths whose name matched seed words.
    pub seed_matched: Vec<String>,
    /// Allowlisted paths touched in recent commits.
    pub recent_files: Vec<String>,
    /// `path:LINE marker` hits (TODO/FIXME/…).
    pub markers: Vec<String>,
    /// `path: incomplete cue` hits (todo!(), NotImplemented, …).
    pub incomplete: Vec<String>,
    /// Seed-matched source areas that look thinly tested.
    pub thin_tests: Vec<String>,
    /// Cheap test-script presence notes from manifests.
    pub test_scripts: Vec<String>,
}

impl RepoSignals {
    pub fn is_empty(&self) -> bool {
        self.seed_matched.is_empty()
            && self.recent_files.is_empty()
            && self.markers.is_empty()
            && self.incomplete.is_empty()
            && self.thin_tests.is_empty()
            && self.test_scripts.is_empty()
    }

    /// Prompt section for the recommender; empty string when nothing useful was found.
    pub fn prompt_section(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut s = String::from(
            "\n## Signals (where the code is unfinished or active; background, not a to-do list)\n",
        );
        let push = |s: &mut String, label: &str, items: &[String]| {
            if items.is_empty() {
                return;
            }
            s.push_str(&format!("{label}:\n"));
            for item in items {
                s.push_str(&format!("- {item}\n"));
            }
        };
        push(&mut s, "Seed-matched paths", &self.seed_matched);
        push(&mut s, "Recently touched files", &self.recent_files);
        push(&mut s, "TODO/FIXME/XXX/HACK markers", &self.markers);
        push(&mut s, "Incomplete-module cues", &self.incomplete);
        push(
            &mut s,
            "Thin/missing tests near seed code",
            &self.thin_tests,
        );
        push(&mut s, "Test script hints", &self.test_scripts);
        s
    }

    /// Deterministic fixture titles derived from signals (empty when none).
    pub fn fixture_titles(&self, want: usize) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for m in &self.markers {
            if out.len() >= want {
                break;
            }
            let path = signal_path(m);
            let name = path.rsplit('/').next().unwrap_or(path);
            out.push((
                format!("Address marker in {name}"),
                format!("Signal-backed: resolve {m}"),
                path.to_string(),
            ));
        }
        for m in &self.incomplete {
            if out.len() >= want {
                break;
            }
            let path = signal_path(m);
            let name = path.rsplit('/').next().unwrap_or(path);
            out.push((
                format!("Complete stub in {name}"),
                format!("Signal-backed: implement {m}"),
                path.to_string(),
            ));
        }
        for t in &self.thin_tests {
            if out.len() >= want {
                break;
            }
            let path = signal_path(t);
            let name = path.rsplit('/').next().unwrap_or(path);
            out.push((
                format!("Add tests for {name}"),
                format!("Signal-backed: thin coverage near {t}"),
                path.to_string(),
            ));
        }
        for p in &self.recent_files {
            if out.len() >= want {
                break;
            }
            let name = p.rsplit('/').next().unwrap_or(p);
            out.push((
                format!("Follow up on {name}"),
                format!("Signal-backed: recently touched {p}"),
                p.clone(),
            ));
        }
        out
    }

    fn boost_for(&self, path: &str) -> usize {
        let mut boost = 0usize;
        if self.recent_files.iter().any(|p| p == path) {
            boost += 5;
        }
        if self.markers.iter().any(|m| signal_path(m) == path) {
            boost += 8;
        }
        if self.incomplete.iter().any(|m| signal_path(m) == path) {
            boost += 8;
        }
        if self.thin_tests.iter().any(|m| signal_path(m) == path) {
            boost += 4;
        }
        if self.seed_matched.iter().any(|p| p == path) {
            boost += 3;
        }
        boost
    }
}

fn signal_path(entry: &str) -> &str {
    entry.split(':').next().unwrap_or(entry).trim()
}

#[derive(Debug, Clone)]
pub struct CodeContext {
    pub seed: String,
    pub head: String,
    #[allow(dead_code)] // part of the digest; kept for diagnostics
    pub branch_ref: String,
    pub files: Vec<SnapshotFile>,
    /// Compact allowlisted path tree for the recommender briefing.
    pub tree: String,
    /// Structured summaries of project manifests / README when present.
    pub manifests: Vec<ManifestSummary>,
    /// Recent commit subjects (safe; no bodies/diffs).
    pub recent_commits: Vec<String>,
    /// Titles of recently applied / committed recommendations (walk memory).
    pub recent_applied: Vec<String>,
    /// Ideas the player collected that are waiting or being built, in build order.
    pub collected: Vec<String>,
    /// Titles of ideas already on the map, to avoid duplicates.
    pub existing_ideas: Vec<String>,
    /// Stale or failed proposal titles (skipped / expired / superseded / failed).
    pub skipped_or_failed: Vec<String>,
    /// Short failed-verify / apply notes from the board (`Title: reason`).
    pub fail_notes: Vec<String>,
    /// Lightweight repo cues for grounding recommendations.
    pub signals: RepoSignals,
    /// Digest over seed, revision, HEAD and the exact file hashes.
    pub digest: String,
}

impl CodeContext {
    pub fn file(&self, path: &str) -> Option<&SnapshotFile> {
        self.files.iter().find(|f| f.path == path)
    }

    /// Whether any walk-memory lists are non-empty (for prompt / tests).
    pub fn has_walk_memory(&self) -> bool {
        !self.recent_applied.is_empty()
            || !self.collected.is_empty()
            || !self.existing_ideas.is_empty()
            || !self.skipped_or_failed.is_empty()
            || !self.fail_notes.is_empty()
    }
}

/// Bounds for walk memory lists fed into the recommender.
pub const MAX_WALK_MEMORY_APPLIED: usize = 8;
pub const MAX_WALK_MEMORY_COLLECTED: usize = 24;
pub const MAX_WALK_MEMORY_SKIPPED: usize = 8;
pub const MAX_WALK_MEMORY_FAIL_NOTES: usize = 6;

/// Format the Walk memory prompt section (empty string when nothing to report).
pub fn format_walk_memory_section(ctx: &CodeContext) -> String {
    if !ctx.has_walk_memory() {
        return String::new();
    }
    let mut out = String::from(
        "\nWalk memory (do not repeat these ideas; prefer next-step adjacent work after applied items):\n",
    );
    if !ctx.recent_applied.is_empty() {
        out.push_str("Applied recently:\n");
        for t in &ctx.recent_applied {
            out.push_str(&format!("- {t}\n"));
        }
    }
    if !ctx.collected.is_empty() {
        out.push_str(
            "Collected by the player, built in this order before anything new (part of the product; suggest what builds on them):\n",
        );
        for t in &ctx.collected {
            out.push_str(&format!("- {t}\n"));
        }
    }
    if !ctx.existing_ideas.is_empty() {
        out.push_str("Already offered / still on the map:\n");
        for t in &ctx.existing_ideas {
            out.push_str(&format!("- {t}\n"));
        }
    }
    if !ctx.skipped_or_failed.is_empty() {
        out.push_str("Skipped, stale, or failed (avoid rehashing):\n");
        for t in &ctx.skipped_or_failed {
            out.push_str(&format!("- {t}\n"));
        }
    }
    if !ctx.fail_notes.is_empty() {
        out.push_str(
            "Failed verify / apply notes (do not retry the same broken approach blindly):\n",
        );
        for t in &ctx.fail_notes {
            out.push_str(&format!("- {t}\n"));
        }
    }
    out
}

pub const ALLOWED_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "java", "kt", "swift", "c", "cc",
    "cpp", "h", "hpp", "cs", "rb", "php", "css", "scss", "html", "vue", "svelte", "md", "txt",
];

const DENIED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "coverage",
    "__pycache__",
    "venv",
    "env",
    "secrets",
    "secret",
    "credentials",
    "private",
    "pods",
    "deriveddata",
    "bin",
    "obj",
    "generated",
    "gen",
    "third_party",
];

const DENIED_NAMES: &[&str] = &[
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "cargo.lock",
    "poetry.lock",
    "gemfile.lock",
    "go.sum",
    "composer.lock",
    "pipfile.lock",
    "bun.lockb",
    "id_rsa",
    "id_ed25519",
];

const DENIED_NAME_PARTS: &[&str] = &[
    "secret",
    "credential",
    "password",
    "passwd",
    "apikey",
    "api_key",
    "access_token",
    ".min.",
    ".pem",
    ".key",
];

/// Known project signal files summarized for the recommender (still default-deny on path shape).
const MANIFEST_NAMES: &[&str] = &[
    "readme.md",
    "readme",
    "readme.txt",
    "package.json",
    "cargo.toml",
    "pyproject.toml",
    "go.mod",
];

/// Project setup files a plan may create or edit, with the lockfiles their tools generate.
const SETUP_FILES: &[(&str, &[&str])] = &[
    (
        "package.json",
        &[
            "package-lock.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lock",
        ],
    ),
    ("Cargo.toml", &["Cargo.lock"]),
    ("pyproject.toml", &["poetry.lock", "uv.lock"]),
    ("go.mod", &["go.sum"]),
];

/// Shared directory / name safety used by both source allowlist and manifest detection.
fn path_components_safe(path: &str) -> bool {
    if git::validate_rel_path(path).is_err() {
        return false;
    }
    let comps: Vec<String> = path.split('/').map(|c| c.to_lowercase()).collect();
    for (i, comp) in comps.iter().enumerate() {
        if comp.starts_with('.') {
            return false;
        }
        let last = i + 1 == comps.len();
        if !last && DENIED_DIRS.contains(&comp.as_str()) {
            return false;
        }
        if last && DENIED_NAMES.contains(&comp.as_str()) {
            return false;
        }
        if DENIED_NAME_PARTS.iter().any(|p| comp.contains(p)) {
            return false;
        }
    }
    true
}

/// Default-deny path policy. Dotfiles/dot-directories (`.env*`, `.git*`, `.github`, `.walkvibe`,
/// `.onlyvibe`, ...), lockfiles, vendored/build output and secret-looking names are never included.
pub fn is_path_allowed(path: &str) -> bool {
    if !path_components_safe(path) {
        return false;
    }
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ALLOWED_EXTENSIONS.contains(&ext),
        _ => false,
    }
}

fn setup_file(path: &str) -> Option<&'static (&'static str, &'static [&'static str])> {
    let name = path.rsplit('/').next().unwrap_or(path);
    SETUP_FILES.iter().find(|(setup, _)| *setup == name)
}

/// What a plan may create or edit: the source allowlist plus project setup files. Setup files
/// stay out of [`is_path_allowed`], so their full contents are still never sent to OpenAI.
pub fn is_plan_path_allowed(path: &str) -> bool {
    is_path_allowed(path) || (path_components_safe(path) && setup_file(path).is_some())
}

/// The file types from [`is_plan_path_allowed`], worded for prompts.
pub fn new_file_rule() -> String {
    format!(
        "end in one of: {}; or be a setup file named {}",
        ALLOWED_EXTENSIONS.join(", "),
        SETUP_FILES
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// `paths` plus the lockfiles that running the project may rewrite. In a workspace the lockfile
/// can sit in any folder above the setup file.
pub fn with_lockfiles(paths: &[String]) -> Vec<String> {
    let mut out = paths.to_vec();
    for path in paths {
        let Some((_, lockfiles)) = setup_file(path) else {
            continue;
        };
        for dir in Path::new(path).ancestors().skip(1) {
            for lockfile in *lockfiles {
                let lockfile = dir.join(lockfile).to_string_lossy().replace('\\', "/");
                if !out.contains(&lockfile) {
                    out.push(lockfile);
                }
            }
        }
    }
    out
}

/// Read a file OnlyVibe owns in order to hash it.
pub fn read_owned_file(root: &Path, rel: &str) -> AppResult<Vec<u8>> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let is_lockfile = SETUP_FILES.iter().any(|(_, locks)| locks.contains(&name));
    let limit = if is_lockfile {
        MAX_LOCKFILE_BYTES
    } else {
        MAX_FILE_BYTES * 2
    };
    read_regular_file(root, rel, limit)
}

/// Tracked files a plan may edit.
pub fn allowlisted_tracked_paths(root: &Path) -> AppResult<HashSet<String>> {
    Ok(git::ls_files_stage(root, None)?
        .into_iter()
        .filter(|e| e.mode == "100644" && e.stage == "0" && is_plan_path_allowed(&e.path))
        .map(|e| e.path)
        .collect())
}

/// Whether a plan may create `rel`: an allowlisted path where nothing exists yet, below real
/// directories only, that Git will report and store byte-for-byte.
pub fn check_new_file(root: &Path, rel: &str) -> AppResult<()> {
    let reject = |why: &str| Err(AppError::msg(format!("{rel} {why}")));
    if !is_plan_path_allowed(rel) {
        return reject("is not an allowed source, text, or setup path");
    }
    let mut target = root
        .canonicalize()
        .map_err(|e| AppError::UnsafeGitState(format!("cannot resolve repository root: {e}")))?;
    target.extend(rel.split('/'));
    if fs::symlink_metadata(&target).is_ok() {
        return reject("already exists but is not an editable tracked file");
    }
    // The deepest existing ancestor must be a real directory spelled exactly like the plan: this
    // rules out symlinks, files used as directories, and case variants on macOS and Windows.
    let parent = target
        .ancestors()
        .skip(1)
        .find_map(|dir| fs::symlink_metadata(dir).ok().map(|meta| (dir, meta)));
    if !parent.is_some_and(|(dir, meta)| {
        meta.is_dir() && dir.canonicalize().is_ok_and(|real| real == dir)
    }) {
        return reject("is not inside a regular repository folder");
    }
    if git::is_ignored(root, rel)? {
        return reject("is ignored by Git, so it could not be committed");
    }
    if !git::paths_with_conversion_attrs(root, &[rel.to_string()])?.is_empty() {
        return reject("uses Git filters or content conversion, which are not supported");
    }
    Ok(())
}

/// Manifest / README path that may be summarized (extension may be json/toml/mod).
pub fn is_manifest_path(path: &str) -> bool {
    if !path_components_safe(path) {
        return false;
    }
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    MANIFEST_NAMES.contains(&name.as_str())
}

/// Supplementary secret scan (the allowlist and consent remain the primary controls).
pub fn looks_secret(text: &str) -> bool {
    for marker in [
        "BEGIN PRIVATE KEY",
        "BEGIN RSA PRIVATE KEY",
        "BEGIN OPENSSH PRIVATE KEY",
        "BEGIN EC PRIVATE KEY",
        "BEGIN PGP PRIVATE KEY",
    ] {
        if text.contains(marker) {
            return true;
        }
    }
    let bytes = text.as_bytes();
    let run = |start: usize, min: usize, pred: &dyn Fn(u8) -> bool| {
        let mut n = 0;
        while start + n < bytes.len() && pred(bytes[start + n]) {
            n += 1;
        }
        n >= min
    };
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i..].starts_with(b"sk-")
            && run(i + 3, 20, &|b| {
                b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
            })
        {
            return true;
        }
        if bytes[i..].starts_with(b"AKIA")
            && run(i + 4, 16, &|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return true;
        }
        if bytes[i..].starts_with(b"ghp_") && run(i + 4, 30, &|b| b.is_ascii_alphanumeric()) {
            return true;
        }
        i += 1;
    }
    false
}

/// Resolve `rel` under `root` without following symlinks. The target must be an existing regular
/// file with a single hard link, and its canonical path must stay inside the root.
pub fn resolve_regular_file(root: &Path, rel: &str) -> AppResult<PathBuf> {
    git::validate_rel_path(rel)?;
    let root_canon = root
        .canonicalize()
        .map_err(|e| AppError::UnsafeGitState(format!("cannot resolve repository root: {e}")))?;
    let comps: Vec<&str> = rel.split('/').collect();
    let mut cur = root_canon.clone();
    for (i, comp) in comps.iter().enumerate() {
        cur.push(comp);
        let meta = fs::symlink_metadata(&cur)
            .map_err(|e| AppError::UnsafeGitState(format!("cannot access {rel}: {e}")))?;
        if meta.file_type().is_symlink() {
            return Err(AppError::UnsafeGitState(format!(
                "{rel} passes through a symlink"
            )));
        }
        let last = i + 1 == comps.len();
        if last {
            if !meta.is_file() {
                return Err(AppError::UnsafeGitState(format!(
                    "{rel} is not a regular file"
                )));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.nlink() != 1 {
                    return Err(AppError::UnsafeGitState(format!(
                        "{rel} has multiple hard links"
                    )));
                }
            }
        } else if !meta.is_dir() {
            return Err(AppError::UnsafeGitState(format!(
                "{rel} has a non-directory component"
            )));
        }
    }
    let canon = cur
        .canonicalize()
        .map_err(|e| AppError::UnsafeGitState(format!("cannot resolve {rel}: {e}")))?;
    if !canon.starts_with(&root_canon) {
        return Err(AppError::UnsafeGitState(format!(
            "{rel} escapes the repository"
        )));
    }
    Ok(cur)
}

/// Read a file's raw bytes at most `limit` bytes (error if larger), via `resolve_regular_file`.
pub fn read_regular_file(root: &Path, rel: &str, limit: usize) -> AppResult<Vec<u8>> {
    let path = resolve_regular_file(root, rel)?;
    let file = fs::File::open(&path)?;
    let mut buf = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > limit {
        return Err(AppError::UnsafeGitState(format!(
            "{rel} exceeds the size limit"
        )));
    }
    Ok(buf)
}

fn seed_words(seed: &str) -> Vec<String> {
    seed.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_string)
        .collect()
}

fn clean_line(s: &str, max: usize) -> String {
    s.chars()
        .map(|c| match c {
            '\n' | '\r' => ' ',
            c if c.is_control() && c != '\t' => ' ',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Compact indented tree of allowlisted tracked paths (bounded).
pub fn format_path_tree(paths: &[String]) -> String {
    let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.dedup();

    let mut out = String::new();
    let mut shown = 0usize;
    let mut truncated = false;
    let mut prev_parts: Vec<&str> = Vec::new();

    for path in sorted {
        if shown >= MAX_TREE_ENTRIES || out.len() >= MAX_TREE_CHARS {
            truncated = true;
            break;
        }
        let parts: Vec<&str> = path.split('/').collect();
        let mut common = 0usize;
        while common < prev_parts.len()
            && common + 1 < parts.len()
            && prev_parts[common] == parts[common]
        {
            common += 1;
        }
        for (i, part) in parts.iter().enumerate() {
            if i < common {
                continue;
            }
            if shown >= MAX_TREE_ENTRIES || out.len() >= MAX_TREE_CHARS {
                truncated = true;
                break;
            }
            for _ in 0..i {
                out.push_str("  ");
            }
            if i + 1 < parts.len() {
                out.push_str(part);
                out.push('/');
            } else {
                out.push_str(part);
            }
            out.push('\n');
            shown += 1;
        }
        if truncated {
            break;
        }
        prev_parts = parts;
    }
    if truncated {
        out.push_str("… (truncated)\n");
    }
    out
}

fn json_string_keys(value: &serde_json::Value) -> Vec<String> {
    match value.as_object() {
        Some(map) => map.keys().cloned().collect(),
        None => Vec::new(),
    }
}

fn summarize_package_json(text: &str) -> String {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return "package.json (unparseable)".into();
    };
    let mut parts = Vec::new();
    if let Some(name) = v.get("name").and_then(|x| x.as_str()) {
        parts.push(format!("name={name}"));
    }
    if let Some(desc) = v.get("description").and_then(|x| x.as_str()) {
        parts.push(format!("description={}", clean_line(desc, 120)));
    }
    let scripts = json_string_keys(v.get("scripts").unwrap_or(&serde_json::Value::Null));
    if !scripts.is_empty() {
        parts.push(format!("scripts=[{}]", scripts.join(", ")));
    }
    let deps = json_string_keys(v.get("dependencies").unwrap_or(&serde_json::Value::Null));
    if !deps.is_empty() {
        let preview: Vec<_> = deps.into_iter().take(20).collect();
        parts.push(format!("dependencies=[{}]", preview.join(", ")));
    }
    if parts.is_empty() {
        "package.json (no name/scripts)".into()
    } else {
        parts.join("; ")
    }
}

/// Lightweight TOML section key collector (no toml crate).
fn toml_section_keys(text: &str, section: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_section = false;
    let header = format!("[{section}]");
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_section = t == header || t.starts_with(&format!("[{section}."));
            continue;
        }
        if !in_section || t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some((k, _)) = t.split_once('=') {
            let key = k.trim().trim_matches('"').to_string();
            if !key.is_empty() {
                keys.push(key);
            }
        }
    }
    keys
}

fn toml_package_name(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_package = t == "[package]" || t == "[project]";
            continue;
        }
        if !in_package || t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim() == "name" {
                let name = v.trim().trim_matches('"').trim_matches('\'').to_string();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn summarize_cargo_toml(text: &str) -> String {
    let mut parts = Vec::new();
    if let Some(name) = toml_package_name(text) {
        parts.push(format!("package.name={name}"));
    }
    let deps = toml_section_keys(text, "dependencies");
    if !deps.is_empty() {
        let preview: Vec<_> = deps.into_iter().take(24).collect();
        parts.push(format!("dependencies=[{}]", preview.join(", ")));
    }
    let dev = toml_section_keys(text, "dev-dependencies");
    if !dev.is_empty() {
        let preview: Vec<_> = dev.into_iter().take(12).collect();
        parts.push(format!("dev-dependencies=[{}]", preview.join(", ")));
    }
    if text.contains("[[test]]") {
        parts.push("[[test]] present".into());
    }
    if parts.is_empty() {
        "Cargo.toml (no package/deps keys found)".into()
    } else {
        parts.join("; ")
    }
}

fn summarize_pyproject(text: &str) -> String {
    let mut parts = Vec::new();
    if let Some(name) = toml_package_name(text) {
        parts.push(format!("project.name={name}"));
    }
    let scripts = toml_section_keys(text, "project.scripts");
    if !scripts.is_empty() {
        parts.push(format!("scripts=[{}]", scripts.join(", ")));
    }
    if parts.is_empty() {
        let excerpt: String = text.chars().take(400).collect();
        format!("pyproject.toml excerpt:\n{}", clean_line(&excerpt, 400))
    } else {
        parts.join("; ")
    }
}

fn summarize_go_mod(text: &str) -> String {
    let mut module = None;
    let mut requires = Vec::new();
    let mut in_require = false;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("module ") {
            module = Some(rest.trim().to_string());
            continue;
        }
        if t.starts_with("require (") {
            in_require = true;
            continue;
        }
        if in_require {
            if t == ")" {
                in_require = false;
                continue;
            }
            if let Some(pkg) = t.split_whitespace().next() {
                requires.push(pkg.to_string());
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("require ") {
            if let Some(pkg) = rest.split_whitespace().next() {
                requires.push(pkg.to_string());
            }
        }
    }
    let mut parts = Vec::new();
    if let Some(m) = module {
        parts.push(format!("module={m}"));
    }
    if !requires.is_empty() {
        let preview: Vec<_> = requires.into_iter().take(20).collect();
        parts.push(format!("require=[{}]", preview.join(", ")));
    }
    if parts.is_empty() {
        "go.mod (empty)".into()
    } else {
        parts.join("; ")
    }
}

fn summarize_readme(text: &str) -> String {
    let excerpt: String = text.chars().take(MAX_README_EXCERPT_CHARS).collect();
    clean_line(&excerpt, MAX_README_EXCERPT_CHARS)
}

/// Build a short structured summary for a known manifest / README.
pub fn summarize_manifest(path: &str, text: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let raw = match name.as_str() {
        "package.json" => summarize_package_json(text),
        "cargo.toml" => summarize_cargo_toml(text),
        "pyproject.toml" => summarize_pyproject(text),
        "go.mod" => summarize_go_mod(text),
        "readme.md" | "readme" | "readme.txt" => summarize_readme(text),
        _ => {
            let excerpt: String = text.chars().take(400).collect();
            clean_line(&excerpt, 400)
        }
    };
    clean_line(&raw, MAX_MANIFEST_SUMMARY_CHARS)
}

/// Recent commit subjects only (`%s`); empty on failure / unborn repo.
pub fn recent_commit_subjects(root: &Path, limit: usize) -> Vec<String> {
    let n = limit.clamp(1, 32);
    let Ok(out) = git::run_git_utf8(Some(root), &["log", &format!("-{n}"), "--format=%s"]) else {
        return Vec::new();
    };
    out.lines()
        .map(|l| clean_line(l, 120))
        .filter(|l| !l.is_empty())
        .collect()
}

fn try_read_text(root: &Path, path: &str, limit: usize) -> Option<String> {
    let bytes = read_regular_file(root, path, limit).ok()?;
    if bytes.is_empty() || bytes.contains(&0) || bytes.contains(&b'\r') {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    if looks_secret(&text) {
        return None;
    }
    Some(text)
}

/// True for common test-path conventions (`**/test*`, `*_test.*`, `*.test.*`, `__tests__`).
pub fn is_test_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    let comps: Vec<&str> = lower.split('/').collect();
    for (i, c) in comps.iter().enumerate() {
        if *c == "__tests__" || *c == "tests" || *c == "test" || c.starts_with("test") {
            return true;
        }
        if i + 1 == comps.len()
            && (c.contains(".test.")
                || c.contains(".spec.")
                || c.ends_with("_test.rs")
                || c.ends_with("_test.py")
                || c.ends_with("_test.go")
                || c.ends_with("_test.ts")
                || c.ends_with("_test.js")
                || c.starts_with("test_"))
        {
            return true;
        }
    }
    false
}

/// Paths touched in recent commits (`git log --name-only`), allowlisted only, bounded.
pub fn recent_touched_files(root: &Path, allowlisted: &[String]) -> Vec<String> {
    let n = MAX_RECENT_COMMITS_FOR_NAMES;
    let Ok(out) = git::run_git_utf8(
        Some(root),
        &["log", &format!("-{n}"), "--name-only", "--pretty=format:"],
    ) else {
        return Vec::new();
    };
    let allow: std::collections::HashSet<&str> = allowlisted.iter().map(String::as_str).collect();
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for line in out.lines() {
        let path = line.trim();
        if path.is_empty() || !allow.contains(path) {
            continue;
        }
        if seen.insert(path.to_string()) {
            files.push(path.to_string());
        }
        if files.len() >= MAX_RECENT_FILES {
            break;
        }
    }
    files
}

fn word_boundary_marker(line: &str, needle: &str) -> bool {
    let Some(idx) = line.find(needle) else {
        return false;
    };
    let before_ok = idx == 0 || !line.as_bytes()[idx - 1].is_ascii_alphanumeric();
    let after = idx + needle.len();
    let after_ok = after >= line.len() || !line.as_bytes()[after].is_ascii_alphanumeric();
    before_ok && after_ok
}

/// Scan text for TODO/FIXME/XXX/HACK; returns `path:LINE MARKER` strings (bounded).
pub fn scan_marker_hits(path: &str, text: &str, limit: usize) -> Vec<String> {
    let mut hits = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if hits.len() >= limit {
            break;
        }
        for needle in MARKER_NEEDLES {
            if word_boundary_marker(line, needle) {
                hits.push(format!("{}:{} {}", path, i + 1, needle));
                break;
            }
        }
    }
    hits
}

/// Scan text for incomplete-module cues; returns `path: cue` strings (bounded).
pub fn scan_incomplete_hits(path: &str, text: &str, limit: usize) -> Vec<String> {
    let mut hits = Vec::new();
    for needle in INCOMPLETE_NEEDLES {
        if hits.len() >= limit {
            break;
        }
        if text.contains(needle) {
            hits.push(format!("{path}: {needle}"));
        }
    }
    hits
}

fn probe_test_scripts(manifests: &[ManifestSummary]) -> Vec<String> {
    let mut hints = Vec::new();
    for m in manifests {
        let name = m.path.rsplit('/').next().unwrap_or(&m.path).to_lowercase();
        let s = m.summary.to_lowercase();
        match name.as_str() {
            "package.json" if s.contains("test") => {
                hints.push(format!("{} declares a test-related script", m.path));
            }
            "cargo.toml" if s.contains("dev-dependencies") || m.summary.contains("[[test]]") => {
                hints.push(format!(
                    "{} has test/dev-dependencies configuration",
                    m.path
                ));
            }
            _ => {}
        }
    }
    hints
}

fn thin_test_hints(seed_matched: &[String], allowlisted: &[String]) -> Vec<String> {
    let test_paths: Vec<&str> = allowlisted
        .iter()
        .filter(|p| is_test_path(p))
        .map(String::as_str)
        .collect();
    let mut hints = Vec::new();
    for path in seed_matched {
        if hints.len() >= MAX_THIN_TEST_HINTS {
            break;
        }
        if is_test_path(path) {
            continue;
        }
        // Skip docs-only seeds for thin-test cues.
        let lower = path.to_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".txt") {
            continue;
        }
        let stem = path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(path);
        let parent = path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
        let has_nearby = test_paths.iter().any(|t| {
            let t_stem = t
                .rsplit('/')
                .next()
                .unwrap_or(t)
                .replace(".test", "")
                .replace(".spec", "")
                .replace("_test", "");
            let t_stem = t_stem.rsplit_once('.').map(|(s, _)| s).unwrap_or(&t_stem);
            t_stem.contains(stem)
                || stem.contains(t_stem)
                || (!parent.is_empty() && t.starts_with(parent))
                || t.contains(&format!("/{stem}"))
        });
        if !has_nearby {
            hints.push(format!("{path}: no nearby test file found"));
        }
    }
    hints
}

/// Collect bounded repo signals used to ground recommendations and rank excerpts.
pub fn collect_repo_signals(
    root: &Path,
    allowlisted: &[String],
    seed_words: &[String],
    manifests: &[ManifestSummary],
) -> RepoSignals {
    let mut seed_matched: Vec<String> = allowlisted
        .iter()
        .filter(|p| {
            let lower = p.to_lowercase();
            seed_words.iter().any(|w| lower.contains(w.as_str()))
        })
        .cloned()
        .collect();
    seed_matched.sort();
    seed_matched.truncate(MAX_SEED_MATCH_LIST);

    let recent_files = recent_touched_files(root, allowlisted);

    // Prefer scanning seed-matched + recently touched, then fill with remaining allowlisted.
    let mut scan_order: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in seed_matched.iter().chain(recent_files.iter()) {
        if seen.insert(p.clone()) {
            scan_order.push(p.clone());
        }
    }
    for p in allowlisted {
        if scan_order.len() >= MAX_SIGNAL_SCAN_FILES {
            break;
        }
        if seen.insert(p.clone()) {
            scan_order.push(p.clone());
        }
    }
    scan_order.truncate(MAX_SIGNAL_SCAN_FILES);

    let mut markers = Vec::new();
    let mut incomplete = Vec::new();
    for path in &scan_order {
        if markers.len() >= MAX_SIGNAL_HITS && incomplete.len() >= MAX_SIGNAL_HITS {
            break;
        }
        let Some(text) = try_read_text(root, path, MAX_SIGNAL_SCAN_BYTES) else {
            continue;
        };
        if markers.len() < MAX_SIGNAL_HITS {
            let room = MAX_SIGNAL_HITS - markers.len();
            markers.extend(scan_marker_hits(path, &text, room));
        }
        if incomplete.len() < MAX_SIGNAL_HITS {
            let room = MAX_SIGNAL_HITS - incomplete.len();
            incomplete.extend(scan_incomplete_hits(path, &text, room));
        }
    }

    let thin_tests = thin_test_hints(&seed_matched, allowlisted);
    let test_scripts = probe_test_scripts(manifests);

    RepoSignals {
        seed_matched,
        recent_files,
        markers,
        incomplete,
        thin_tests,
        test_scripts,
    }
}

fn collect_manifests(root: &Path, tracked: &[String]) -> Vec<ManifestSummary> {
    let mut candidates: Vec<(usize, String)> = tracked
        .iter()
        .filter(|p| is_manifest_path(p))
        .map(|p| {
            // Prefer root-level manifests, then shallower paths, then alpha.
            let depth = p.matches('/').count();
            (depth, p.clone())
        })
        .collect();
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut out = Vec::new();
    let mut seen_names = std::collections::HashSet::new();
    for (_, path) in candidates {
        if out.len() >= MAX_MANIFESTS {
            break;
        }
        let name = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
        // One of each basename (prefer root via sort).
        if !seen_names.insert(name) {
            continue;
        }
        let Some(text) = try_read_text(root, &path, MAX_MANIFEST_BYTES) else {
            continue;
        };
        let summary = summarize_manifest(&path, &text);
        if summary.is_empty() {
            continue;
        }
        out.push(ManifestSummary { path, summary });
    }
    out
}

/// Snapshot approved files from the working tree (so applied-but-uncommitted edits are included),
/// plus a compact recommender briefing (tree, manifests, recent commits).
pub fn build_context(
    root: &Path,
    seed: &str,
    revision: i64,
    head: &str,
    branch_ref: &str,
) -> AppResult<CodeContext> {
    let words = seed_words(seed);
    let index = git::ls_files_stage(root, None)?;
    let tracked: Vec<String> = index
        .iter()
        .filter(|e| e.mode == "100644" && e.stage == "0")
        .map(|e| e.path.clone())
        .collect();

    let allowlisted: Vec<String> = tracked
        .iter()
        .filter(|p| is_path_allowed(p))
        .cloned()
        .collect();

    let tree = format_path_tree(&allowlisted);
    let manifests = collect_manifests(root, &tracked);
    let recent_commits = recent_commit_subjects(root, MAX_COMMIT_SUBJECTS);
    let signals = collect_repo_signals(root, &allowlisted, &words, &manifests);

    let mut candidates: Vec<(usize, String)> = allowlisted
        .into_iter()
        .map(|path| {
            let lower = path.to_lowercase();
            let seed_score = words.iter().filter(|w| lower.contains(w.as_str())).count();
            // The written starting idea always comes first. Then the seed, then signals.
            let score = if path == git::BOOTSTRAP_IDEA_FILE {
                usize::MAX
            } else {
                seed_score * 10 + signals.boost_for(&path)
            };
            (score, path)
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut files = Vec::new();
    let mut total = 0usize;
    for (_, path) in candidates {
        if files.len() >= MAX_CONTEXT_FILES || total >= MAX_REQUEST_BYTES {
            break;
        }
        // Per-file failures (symlink, size, encoding) simply exclude the file.
        let Ok(bytes) = read_regular_file(root, &path, MAX_FILE_BYTES) else {
            continue;
        };
        if bytes.is_empty() || total + bytes.len() > MAX_REQUEST_BYTES {
            continue;
        }
        if bytes.contains(&0) || bytes.contains(&b'\r') {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes.clone()) else {
            continue;
        };
        if looks_secret(&text) {
            continue;
        }
        total += bytes.len();
        files.push(SnapshotFile {
            path,
            sha256: git::sha256_hex(&bytes),
            bytes,
            text,
        });
    }

    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    hasher.update(revision.to_le_bytes());
    hasher.update(head.as_bytes());
    hasher.update(branch_ref.as_bytes());
    hasher.update(tree.as_bytes());
    for m in &manifests {
        hasher.update(m.path.as_bytes());
        hasher.update(m.summary.as_bytes());
    }
    for c in &recent_commits {
        hasher.update(c.as_bytes());
    }
    for list in [
        signals.seed_matched.as_slice(),
        signals.recent_files.as_slice(),
        signals.markers.as_slice(),
        signals.incomplete.as_slice(),
        signals.thin_tests.as_slice(),
        signals.test_scripts.as_slice(),
    ] {
        for line in list {
            hasher.update(line.as_bytes());
        }
    }
    for f in &files {
        hasher.update(f.path.as_bytes());
        hasher.update(f.sha256.as_bytes());
    }
    Ok(CodeContext {
        seed: seed.to_string(),
        head: head.to_string(),
        branch_ref: branch_ref.to_string(),
        files,
        tree,
        manifests,
        recent_commits,
        recent_applied: Vec::new(),
        collected: Vec::new(),
        existing_ideas: Vec::new(),
        skipped_or_failed: Vec::new(),
        fail_notes: Vec::new(),
        signals,
        digest: hex::encode(hasher.finalize()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::TempDir;

    fn git(repo: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn init_repo() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        git(p, &["config", "user.name", "OnlyVibe Test"]);
        git(p, &["config", "user.email", "test@onlyvibe.local"]);
        dir
    }

    #[test]
    fn denies_secrets_and_lockfiles() {
        assert!(is_path_allowed("src/main.rs"));
        assert!(is_path_allowed("README.md"));
        assert!(!is_path_allowed(".env"));
        assert!(!is_path_allowed("src/.env.local"));
        assert!(!is_path_allowed(".git/config"));
        assert!(!is_path_allowed(".walkvibe/notes.txt"));
        assert!(!is_path_allowed(".onlyvibe/notes.txt"));
        assert!(!is_path_allowed("package-lock.json"));
        assert!(!is_path_allowed("node_modules/x/index.js"));
        assert!(!is_path_allowed("config/secrets.rs"));
        assert!(!is_path_allowed("../escape.rs"));
        assert!(!is_path_allowed("/abs/file.rs"));
        assert!(!is_path_allowed("image.png"));
        assert!(!is_path_allowed("package.json")); // source allowlist stays extension-based
        assert!(is_manifest_path("package.json"));
        assert!(is_manifest_path("Cargo.toml"));
        assert!(is_manifest_path("go.mod"));
        assert!(!is_manifest_path("node_modules/pkg/package.json"));
        assert!(!is_manifest_path(".env"));
    }

    #[test]
    fn secret_scan_flags_keys() {
        assert!(looks_secret("-----BEGIN RSA PRIVATE KEY-----"));
        assert!(looks_secret("let k = \"sk-abcdefghijklmnopqrstuvwxyz\";"));
        assert!(!looks_secret("let sk = 1;"));
    }

    #[test]
    fn path_tree_is_compact_and_bounded() {
        let paths: Vec<String> = (0..120).map(|i| format!("src/mod{i}/file.rs")).collect();
        let tree = format_path_tree(&paths);
        assert!(tree.contains("file.rs"));
        assert!(tree.contains("… (truncated)"));
        assert!(tree.len() <= MAX_TREE_CHARS + 32);
    }

    #[test]
    fn manifest_summaries_extract_signals() {
        let pkg = r#"{
          "name": "demo",
          "scripts": {"dev": "vite", "build": "tsc"},
          "dependencies": {"react": "18"}
        }"#;
        let s = summarize_manifest("package.json", pkg);
        assert!(s.contains("name=demo"));
        assert!(s.contains("dev"));
        assert!(s.contains("react"));

        let cargo = r#"
[package]
name = "onlyvibe"
version = "0.1.0"

[dependencies]
serde = "1"
tokio = { version = "1" }
"#;
        let c = summarize_manifest("Cargo.toml", cargo);
        assert!(c.contains("onlyvibe"));
        assert!(c.contains("serde"));
        assert!(c.contains("tokio"));

        let gomod = "module example.com/app\n\nrequire (\n\tgithub.com/foo/bar v1.2.3\n)\n";
        let g = summarize_manifest("go.mod", gomod);
        assert!(g.contains("example.com/app"));
        assert!(g.contains("github.com/foo/bar"));
    }

    #[test]
    fn build_context_includes_briefing() {
        let dir = init_repo();
        let p = dir.path();
        fs::create_dir_all(p.join("src")).unwrap();
        fs::write(
            p.join("src/nav.rs"),
            "// TODO: wire routes\nfn nav() { unimplemented!() }\n",
        )
        .unwrap();
        fs::write(p.join("src/other.rs"), "fn other() {}\n").unwrap();
        fs::write(p.join("README.md"), "# Demo\nNav helpers\n").unwrap();
        fs::write(
            p.join("package.json"),
            r#"{"name":"demo","scripts":{"test":"vitest"}}"#,
        )
        .unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "init navigation helpers"]);
        git(
            p,
            &["commit", "--allow-empty", "-m", "chore: empty follow-up"],
        );

        let head = git::head_commit(p).unwrap();
        let ctx = build_context(p, "improve nav helpers", 0, &head, "refs/heads/main").unwrap();

        assert!(!ctx.files.is_empty());
        assert!(ctx.files.len() <= MAX_CONTEXT_FILES);
        // Seed "nav" should prefer nav.rs.
        assert!(
            ctx.files.iter().any(|f| f.path.contains("nav")),
            "expected seed-ranked nav file, got {:?}",
            ctx.files.iter().map(|f| &f.path).collect::<Vec<_>>()
        );
        assert!(ctx.tree.contains("nav.rs") || ctx.tree.contains("other.rs"));
        assert!(ctx.manifests.iter().any(|m| m.path == "README.md"));
        assert!(ctx.manifests.iter().any(|m| m.path == "package.json"));
        assert!(ctx.manifests.iter().any(|m| {
            m.path == "package.json"
                && m.summary.contains("name=demo")
                && m.summary.contains("test")
        }));
        assert!(!ctx.recent_commits.is_empty());
        assert!(ctx
            .recent_commits
            .iter()
            .any(|c| c.contains("navigation") || c.contains("follow-up")));
        assert!(ctx.recent_applied.is_empty());
        assert!(ctx.existing_ideas.is_empty());
        assert!(ctx.skipped_or_failed.is_empty());
        assert!(ctx.fail_notes.is_empty());
        assert!(!ctx.has_walk_memory());
        assert!(format_walk_memory_section(&ctx).is_empty());

        // Repo signals: markers, incomplete cues, seed match, thin tests, test scripts.
        assert!(
            ctx.signals.seed_matched.iter().any(|p| p.contains("nav")),
            "expected seed-matched nav: {:?}",
            ctx.signals.seed_matched
        );
        assert!(
            ctx.signals.markers.iter().any(|m| m.contains("TODO")),
            "expected TODO marker: {:?}",
            ctx.signals.markers
        );
        assert!(
            ctx.signals
                .incomplete
                .iter()
                .any(|m| m.contains("unimplemented!()")),
            "expected incomplete cue: {:?}",
            ctx.signals.incomplete
        );
        assert!(
            ctx.signals
                .test_scripts
                .iter()
                .any(|h| h.contains("package.json")),
            "expected test script hint: {:?}",
            ctx.signals.test_scripts
        );
        assert!(
            ctx.signals.thin_tests.iter().any(|t| t.contains("nav.rs")),
            "expected thin-test hint for nav.rs: {:?}",
            ctx.signals.thin_tests
        );
        assert!(ctx.signals.prompt_section().contains("## Signals"));
        assert!(!ctx.signals.fixture_titles(2).is_empty());
    }

    #[test]
    fn marker_and_incomplete_scans_are_bounded() {
        let text = "fn a() {}\n// TODO fix me\nfn b() { unimplemented!() }\nFIXME later\n";
        let markers = scan_marker_hits("src/a.rs", text, 10);
        assert!(markers.iter().any(|m| m.contains("TODO")));
        assert!(markers.iter().any(|m| m.contains("FIXME")));
        let incomplete = scan_incomplete_hits("src/a.rs", text, 10);
        assert!(incomplete.iter().any(|m| m.contains("unimplemented!()")));
        assert!(scan_marker_hits("x.rs", "let METHOD = 1;\n", 5).is_empty());
    }

    #[test]
    fn test_path_heuristics() {
        assert!(is_test_path("src/foo.test.ts"));
        assert!(is_test_path("src/foo_test.rs"));
        assert!(is_test_path("__tests__/foo.js"));
        assert!(is_test_path("tests/nav.rs"));
        assert!(!is_test_path("src/nav.rs"));
    }

    #[test]
    fn starting_idea_stays_in_context_as_the_project_grows() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init"]);
        fs::write(root.join("idea.txt"), "A calm notes app\n").unwrap();
        for i in 0..MAX_CONTEXT_FILES + 3 {
            fs::write(root.join(format!("notes{i}.rs")), "fn notes() {}\n").unwrap();
        }
        git(root, &["add", "."]);
        let ctx = build_context(root, "notes", 0, "h", "b").unwrap();
        assert_eq!(ctx.files.len(), MAX_CONTEXT_FILES);
        assert!(ctx.file("idea.txt").is_some());
    }

    #[test]
    fn walk_memory_section_lists_applied_offered_and_failures() {
        let ctx = CodeContext {
            seed: "x".into(),
            head: "0".repeat(40),
            branch_ref: "refs/heads/main".into(),
            files: vec![],
            tree: String::new(),
            manifests: vec![],
            recent_commits: vec![],
            recent_applied: vec!["Ship nav helper — tighten routing".into()],
            collected: vec!["Tag filter — narrow the list by tag".into()],
            existing_ideas: vec!["Improve a.rs".into()],
            skipped_or_failed: vec!["Old fog idea (stale)".into()],
            fail_notes: vec!["Broken verify: cargo test failed".into()],
            signals: RepoSignals::default(),
            digest: "d".into(),
        };
        assert!(ctx.has_walk_memory());
        let section = format_walk_memory_section(&ctx);
        assert!(section.contains("Walk memory"));
        assert!(section.contains("Applied recently"));
        assert!(section.contains("Ship nav helper"));
        assert!(section.contains("Collected by the player"));
        assert!(section.contains("Tag filter"));
        assert!(section.contains("Already offered"));
        assert!(section.contains("Improve a.rs"));
        assert!(section.contains("Skipped, stale, or failed"));
        assert!(section.contains("Old fog idea"));
        assert!(section.contains("Failed verify"));
        assert!(section.contains("cargo test failed"));
        assert!(section.contains("next-step adjacent"));
    }

    #[test]
    fn new_files_need_a_free_allowed_path_in_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init"]);
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/taken.rs"), "x\n").unwrap();
        fs::write(root.join(".gitignore"), "*.txt\n").unwrap();
        fs::write(root.join(".gitattributes"), "*.css filter=lfs\n").unwrap();
        for path in ["main.py", "src/new.rs", "app/[id]/page.tsx", "api/go.mod"] {
            check_new_file(root, path).unwrap();
        }
        let mut cases = vec![
            ("src/taken.rs", "already exists"),
            ("src/taken.rs/new.rs", "regular repository folder"),
            ("notes.txt", "ignored by Git"),
            ("site.css", "Git filters"),
            (".env", "not an allowed"),
            ("../new.rs", "not an allowed"),
            ("tsconfig.json", "not an allowed"),
            ("Cargo.lock", "not an allowed"),
            ("node_modules/x.js", "not an allowed"),
            ("node_modules/x/package.json", "not an allowed"),
        ];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("src"), root.join("link")).unwrap();
            cases.push(("link/new.rs", "regular repository folder"));
        }
        // On a case-insensitive disk this names the existing `src` folder.
        if root.join("SRC").exists() {
            cases.push(("SRC/new.rs", "regular repository folder"));
        }
        for (path, reason) in cases {
            let err = check_new_file(root, path).unwrap_err().to_string();
            assert!(err.contains(reason), "{path}: {err}");
        }
    }

    #[test]
    fn setup_files_own_lockfiles_up_to_the_root() {
        let owned = with_lockfiles(&["crates/app/Cargo.toml".into(), "src/a.rs".into()]);
        assert_eq!(
            owned,
            [
                "crates/app/Cargo.toml",
                "src/a.rs",
                "crates/app/Cargo.lock",
                "crates/Cargo.lock",
                "Cargo.lock"
            ]
        );
        assert_eq!(with_lockfiles(&["src/a.rs".into()]), ["src/a.rs"]);
    }

    #[test]
    fn only_lockfiles_may_exceed_the_source_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let big = vec![b'x'; MAX_FILE_BYTES * 3];
        fs::write(dir.path().join("package-lock.json"), &big).unwrap();
        fs::write(dir.path().join("big.js"), &big).unwrap();
        assert_eq!(
            read_owned_file(dir.path(), "package-lock.json").unwrap(),
            big
        );
        assert!(read_owned_file(dir.path(), "big.js").is_err());
    }
}
