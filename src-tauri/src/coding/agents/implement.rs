//! Implement agent: OpenCode CLI or fixture multi-file writes, then ledger finalize.

use super::llm;
use crate::coding::context;
use crate::coding::council::AgreedPlan;
use crate::error::{AppError, AppResult};
use crate::git;
use crate::persistence::ApplyFinalized;
use crate::state::{now_rfc3339, AppState};
use crate::world::PROPOSAL_REWARD;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn comment_for(path: &str, note: &str) -> String {
    let ext = path.rsplit('.').next().unwrap_or("");
    match ext {
        "py" | "rb" => format!("# {note}"),
        "css" | "scss" => format!("/* {note} */"),
        "md" | "html" | "vue" | "svelte" => format!("<!-- {note} -->"),
        "txt" => note.to_string(),
        _ => format!("// {note}"),
    }
}

/// Write the plan into the repo (OpenCode or fixture). Does not finalize the ledger.
///
/// `verify_feedback` is set on the single automatic retry after a failed verify so the
/// implementer can target the error; omit on the first attempt.
pub fn write_changes(
    repo_path: &str,
    seed: &str,
    title: &str,
    plan: &AgreedPlan,
    verify_feedback: Option<&str>,
) -> AppResult<()> {
    if llm::fixture_agents() {
        fixture_write(repo_path, plan)
    } else {
        opencode_run(repo_path, seed, title, plan, verify_feedback)
    }
}

/// Snapshot dirty in-place mods that are covered by locks.
pub fn snapshot_dirty(
    repo_path: &str,
    allowed_paths: &HashSet<String>,
) -> AppResult<BTreeMap<String, String>> {
    let root = Path::new(repo_path);
    let mut path_hashes = BTreeMap::new();
    for entry in git::status_entries(root)? {
        if !entry.is_in_place_modification() {
            return Err(AppError::UnsafeGitState(format!(
                "implement left unexpected change: {} ({}{})",
                entry.path, entry.x, entry.y
            )));
        }
        if !path_allowed(&entry.path, allowed_paths) {
            return Err(AppError::UnsafeGitState(format!(
                "implement touched unlocked path {}",
                entry.path
            )));
        }
        let bytes = context::read_regular_file(root, &entry.path, context::MAX_FILE_BYTES * 2)?;
        path_hashes.insert(entry.path, git::sha256_hex(&bytes));
    }
    if path_hashes.is_empty() {
        return Err(AppError::msg("implement produced no file changes"));
    }
    Ok(path_hashes)
}

/// Finalize ledger after successful verify.
pub fn finalize(
    state: &AppState,
    walk_id: &str,
    proposal_id: &str,
    object_id: &str,
    path_hashes: &BTreeMap<String, String>,
    base_revision: i64,
) -> AppResult<ApplyFinalized> {
    let now = now_rfc3339();
    let db = state.db.lock();
    db.finalize_implement(
        walk_id,
        proposal_id,
        object_id,
        path_hashes,
        base_revision,
        PROPOSAL_REWARD,
        &now,
    )
}

fn path_allowed(path: &str, locks: &HashSet<String>) -> bool {
    locks.iter().any(|lock| {
        lock == "."
            || lock == path
            || path.starts_with(&(lock.trim_end_matches('/').to_string() + "/"))
    })
}

fn fixture_write(repo_path: &str, plan: &AgreedPlan) -> AppResult<()> {
    let root = Path::new(repo_path);
    for path in &plan.paths {
        let full = root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut text = if full.is_file() {
            fs::read_to_string(&full).unwrap_or_default()
        } else {
            String::new()
        };
        if !text.ends_with('\n') && !text.is_empty() {
            text.push('\n');
        }
        let note = format!("onlyvibe implement: {}", plan.goal);
        text.push_str(&comment_for(path, &note));
        text.push('\n');
        atomic_write(&full, text.as_bytes())?;
    }
    Ok(())
}

fn atomic_write(target: &Path, bytes: &[u8]) -> AppResult<()> {
    let dir = target
        .parent()
        .ok_or_else(|| AppError::msg("target has no parent"))?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".onlyvibe-tmp-{}", uuid::Uuid::new_v4()));
    let result = (|| -> AppResult<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn opencode_run(
    repo_path: &str,
    seed: &str,
    title: &str,
    plan: &AgreedPlan,
    verify_feedback: Option<&str>,
) -> AppResult<()> {
    let bin = which_opencode().ok_or_else(|| AppError::msg("needs_opencode"))?;
    let mut prompt = format!(
        "OnlyVibe implementer. Seed: {seed}\nTask: {title}\nAgreed plan JSON:\n{}\n\
         Edit only these paths: {:?}. Keep changes small. Do not run destructive git commands.",
        serde_json::to_string(plan).unwrap_or_default(),
        plan.paths
    );
    if let Some(fb) = verify_feedback.filter(|s| !s.trim().is_empty()) {
        prompt.push_str(
            "\n\nPrevious project verify failed. Fix the failure with a small edit, then stop.\n\
             Verify error:\n",
        );
        prompt.push_str(fb);
    }
    let mut child = Command::new(&bin)
        .args([
            "run",
            "--auto",
            "--standalone",
            "--format",
            "json",
            &prompt,
        ])
        .current_dir(repo_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| AppError::msg(format!("failed to start opencode: {e}")))?;
    // Soft timeout ~10 minutes.
    let deadline = std::time::Instant::now() + Duration::from_secs(600);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                return Err(AppError::msg(format!(
                    "opencode exited with {status}"
                )));
            }
            Ok(None) if std::time::Instant::now() > deadline => {
                let _ = child.kill();
                return Err(AppError::msg("opencode timed out"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(AppError::msg(format!("opencode wait failed: {e}"))),
        }
    }
}

/// Resolve the OpenCode CLI binary (`ONLYVIBE_OPENCODE`, then PATH, then well-known install dirs).
///
/// GUI / Tauri processes often inherit a slim PATH that omits `~/.opencode/bin`, so we also
/// check the default OpenCode installer location.
pub fn which_opencode() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ONLYVIBE_OPENCODE") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    which_opencode_on_path().or_else(which_opencode_well_known)
}

#[cfg(windows)]
fn which_opencode_on_path() -> Option<PathBuf> {
    let out = Command::new("where").arg("opencode").output().ok()?;
    if !out.status.success() {
        return None;
    }
    first_nonempty_path_line(&out.stdout)
}

#[cfg(not(windows))]
fn which_opencode_on_path() -> Option<PathBuf> {
    let out = Command::new("which").arg("opencode").output().ok()?;
    if !out.status.success() {
        return None;
    }
    first_nonempty_path_line(&out.stdout)
}

fn which_opencode_well_known() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    #[cfg(windows)]
    let candidates = [
        home.join(".opencode").join("bin").join("opencode.exe"),
        home.join(".opencode").join("bin").join("opencode"),
    ];
    #[cfg(not(windows))]
    let candidates = [home.join(".opencode").join("bin").join("opencode")];
    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    None
}

fn first_nonempty_path_line(bytes: &[u8]) -> Option<PathBuf> {
    let text = String::from_utf8_lossy(bytes);
    for line in text.lines() {
        let s = line.trim();
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn which_opencode_honors_env_override() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("opencode-mock");
        {
            let mut f = fs::File::create(&bin).unwrap();
            writeln!(f, "#!/bin/sh").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&bin).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&bin, perms).unwrap();
        }
        let prev = std::env::var("ONLYVIBE_OPENCODE").ok();
        std::env::set_var("ONLYVIBE_OPENCODE", &bin);
        assert_eq!(which_opencode().as_deref(), Some(bin.as_path()));
        match prev {
            Some(v) => std::env::set_var("ONLYVIBE_OPENCODE", v),
            None => std::env::remove_var("ONLYVIBE_OPENCODE"),
        }
    }

    #[test]
    fn which_opencode_well_known_finds_home_install() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".opencode").join("bin").join("opencode");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        {
            let mut f = fs::File::create(&bin).unwrap();
            writeln!(f, "#!/bin/sh").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&bin).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&bin, perms).unwrap();
        }
        let prev_home = std::env::var("HOME").ok();
        let prev_override = std::env::var("ONLYVIBE_OPENCODE").ok();
        std::env::remove_var("ONLYVIBE_OPENCODE");
        std::env::set_var("HOME", home.path());
        // PATH lookup may still find a real opencode; well-known must at least resolve.
        assert_eq!(which_opencode_well_known().as_deref(), Some(bin.as_path()));
        match prev_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        match prev_override {
            Some(v) => std::env::set_var("ONLYVIBE_OPENCODE", v),
            None => std::env::remove_var("ONLYVIBE_OPENCODE"),
        }
    }
}
