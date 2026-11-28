//! Bounded, default-deny source context for code proposals.
//!
//! Only tracked, regular, non-executable, UTF-8/LF files with an allowlisted extension are ever
//! read. Symlinks are never followed and every path is contained under the repository root.

use crate::error::{AppError, AppResult};
use crate::git;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_FILE_BYTES: usize = 32 * 1024;
pub const MAX_REQUEST_BYTES: usize = 96 * 1024;
pub const MAX_CONTEXT_FILES: usize = 12;

#[derive(Debug, Clone)]
pub struct SnapshotFile {
    pub path: String,
    pub bytes: Vec<u8>,
    pub text: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct CodeContext {
    pub seed: String,
    pub revision: i64,
    pub head: String,
    #[allow(dead_code)] // part of the digest; kept for diagnostics
    pub branch_ref: String,
    pub files: Vec<SnapshotFile>,
    /// Titles of recently applied (uncommitted) changes, for the model.
    pub recent_applied: Vec<String>,
    /// Titles of ideas already on the map, to avoid duplicates.
    pub existing_ideas: Vec<String>,
    /// Digest over seed, revision, HEAD and the exact file hashes.
    pub digest: String,
}

impl CodeContext {
    pub fn file(&self, path: &str) -> Option<&SnapshotFile> {
        self.files.iter().find(|f| f.path == path)
    }
}

const ALLOWED_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "java", "kt", "swift", "c", "cc",
    "cpp", "h", "hpp", "cs", "rb", "php", "css", "scss", "html", "vue", "svelte", "md", "txt",
];

const DENIED_DIRS: &[&str] = &[
    "node_modules", "target", "dist", "build", "out", "vendor", "coverage", "__pycache__", "venv",
    "env", "secrets", "secret", "credentials", "private", "pods", "deriveddata", "bin", "obj",
    "generated", "gen", "third_party",
];

const DENIED_NAMES: &[&str] = &[
    "package-lock.json", "yarn.lock", "pnpm-lock.yaml", "cargo.lock", "poetry.lock", "gemfile.lock",
    "go.sum", "composer.lock", "pipfile.lock", "bun.lockb", "id_rsa", "id_ed25519",
];

const DENIED_NAME_PARTS: &[&str] = &[
    "secret", "credential", "password", "passwd", "apikey", "api_key", "access_token", ".min.",
    ".pem", ".key",
];

/// Default-deny path policy. Dotfiles/dot-directories (`.env*`, `.git*`, `.github`, `.walkvibe`,
/// `.onlyvibe`, ...), lockfiles, vendored/build output and secret-looking names are never included.
pub fn is_path_allowed(path: &str) -> bool {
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
    let name = comps.last().cloned().unwrap_or_default();
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ALLOWED_EXTENSIONS.contains(&ext),
        _ => false,
    }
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
            && run(i + 3, 20, &|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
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
                return Err(AppError::UnsafeGitState(format!("{rel} is not a regular file")));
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
        return Err(AppError::UnsafeGitState(format!("{rel} escapes the repository")));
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
        return Err(AppError::UnsafeGitState(format!("{rel} exceeds the size limit")));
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

/// Snapshot approved files from the working tree (so applied-but-uncommitted edits are included).
pub fn build_context(
    root: &Path,
    seed: &str,
    revision: i64,
    head: &str,
    branch_ref: &str,
    recent_applied: Vec<String>,
    existing_ideas: Vec<String>,
) -> AppResult<CodeContext> {
    let words = seed_words(seed);
    let mut candidates: Vec<(usize, String)> = git::ls_files_stage(root, None)?
        .into_iter()
        // Regular, non-executable files only (rejects symlinks 120000, gitlinks 160000, 100755).
        .filter(|e| e.mode == "100644" && e.stage == "0")
        .filter(|e| is_path_allowed(&e.path))
        .map(|e| {
            let lower = e.path.to_lowercase();
            let score = words.iter().filter(|w| lower.contains(w.as_str())).count();
            (score, e.path)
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
    for f in &files {
        hasher.update(f.path.as_bytes());
        hasher.update(f.sha256.as_bytes());
    }
    Ok(CodeContext {
        seed: seed.to_string(),
        revision,
        head: head.to_string(),
        branch_ref: branch_ref.to_string(),
        files,
        recent_applied,
        existing_ideas,
        digest: hex::encode(hasher.finalize()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn secret_scan_flags_keys() {
        assert!(looks_secret("-----BEGIN RSA PRIVATE KEY-----"));
        assert!(looks_secret("let k = \"sk-abcdefghijklmnopqrstuvwxyz\";"));
        assert!(!looks_secret("let sk = 1;"));
    }
}
