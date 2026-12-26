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
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const OPENCODE_TIMEOUT: Duration = Duration::from_secs(600);
const OUTPUT_TAIL_BYTES: usize = 16 * 1024;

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

/// Snapshot in-place edits and new files, all of which must be covered by locks. Files that still
/// match `ledger` are accepted edits from an earlier plan that nobody has committed yet.
pub fn snapshot_dirty(
    repo_path: &str,
    allowed_paths: &HashSet<String>,
    ledger: &BTreeMap<String, String>,
) -> AppResult<BTreeMap<String, String>> {
    let root = Path::new(repo_path);
    let mut path_hashes = BTreeMap::new();
    for entry in git::status_entries(root)? {
        if !entry.is_ownable() {
            return Err(AppError::UnsafeGitState(format!(
                "implement left unexpected change: {} ({}{})",
                entry.path, entry.x, entry.y
            )));
        }
        let earlier = ledger.get(&entry.path);
        if earlier.is_none() && !path_allowed(&entry.path, allowed_paths) {
            return Err(AppError::UnsafeGitState(format!(
                "implement touched unlocked path {}",
                entry.path
            )));
        }
        let hash = git::sha256_hex(&context::read_owned_file(root, &entry.path)?);
        if earlier == Some(&hash) {
            continue;
        }
        if !path_allowed(&entry.path, allowed_paths) {
            return Err(AppError::UnsafeGitState(format!(
                "implement changed {}, an earlier uncommitted edit outside this plan",
                entry.path
            )));
        }
        path_hashes.insert(entry.path, hash);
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

pub fn atomic_write(target: &Path, bytes: &[u8]) -> AppResult<()> {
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
         Edit only these files, creating the ones that do not exist yet: {:?}. \
         Do not create, rename, or delete anything else. Keep changes small. \
         Do not run destructive git commands.",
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
    run_opencode(&bin, repo_path, &prompt)
}

/// Another app can bring OpenCode 2, which upgrades the shared database to a layout that OpenCode 1
/// cannot open. OpenCode 1 therefore gets a file of its own; logins and settings stay shared.
/// OpenCode 2 runs through a shared background service, so it keeps the default.
fn needs_own_database(bin: &Path) -> bool {
    std::env::var_os("OPENCODE_DB").is_none()
        && Command::new(bin)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|out| out.stdout.starts_with(b"1."))
}

fn run_opencode(bin: &Path, repo_path: &str, prompt: &str) -> AppResult<()> {
    let mut command = Command::new(bin);
    if needs_own_database(bin) {
        // Relative to OpenCode's own data folder.
        command.env("OPENCODE_DB", "onlyvibe.db");
    }
    let mut child = command
        .args(["run", "--auto", "--format", "json", prompt])
        .current_dir(repo_path)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AppError::msg(format!("failed to start opencode: {e}")))?;
    // Read both pipes while OpenCode runs so its event stream cannot block the child.
    let stdout = child.stdout.take().map(drain_output);
    let stderr = child.stderr.take().map(drain_output);
    let deadline = Instant::now() + OPENCODE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::msg("opencode timed out"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::msg(format!("opencode wait failed: {e}")));
            }
        }
    };
    if status.success() {
        return Ok(());
    }

    let output = |pipe: Option<Receiver<Vec<u8>>>| {
        pipe.and_then(|rx| rx.recv_timeout(Duration::from_millis(500)).ok())
            .unwrap_or_default()
    };
    let stdout = output(stdout);
    let stderr = output(stderr);
    let detail = opencode_error_detail(&stdout, &stderr);
    Err(AppError::msg(if let Some(detail) = detail {
        format!("opencode exited with {status}: {detail}")
    } else {
        format!("opencode exited with {status}")
    }))
}

fn drain_output(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut tail = Vec::new();
        let mut buffer = [0; 4096];
        while let Ok(count @ 1..) = pipe.read(&mut buffer) {
            let excess = (tail.len() + count).saturating_sub(OUTPUT_TAIL_BYTES);
            tail.drain(..excess);
            tail.extend_from_slice(&buffer[..count]);
        }
        let _ = sender.send(tail);
    });
    receiver
}

fn opencode_error_detail(stdout: &[u8], stderr: &[u8]) -> Option<String> {
    let json_error = String::from_utf8_lossy(stdout)
        .lines()
        .rev()
        .find_map(|line| {
            let event: serde_json::Value = serde_json::from_str(line).ok()?;
            if event["type"] != "error" {
                return None;
            }
            let error = &event["error"];
            error["data"]["message"]
                .as_str()
                .or_else(|| error["message"].as_str())
                .or_else(|| error["name"].as_str())
                .map(str::to_owned)
        });
    let detail = json_error.or_else(|| {
        let text = String::from_utf8_lossy(stderr);
        let text = text.trim();
        if text.starts_with("opencode run [message..]") {
            return Some("the CLI rejected the launch arguments".into());
        }
        let diagnostic = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .take(2)
            .collect::<Vec<_>>();
        (!diagnostic.is_empty()).then(|| diagnostic.join(" "))
    })?;
    if context::looks_secret(&detail) {
        return Some("OpenCode returned a credential-related diagnostic".into());
    }
    let detail = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    (!detail.is_empty()).then(|| detail.chars().take(360).collect())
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
    candidates.into_iter().find(|c| c.is_file())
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

    /// Tests that change environment variables take turns.
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(unix)]
    #[test]
    fn run_opencode_drains_events_and_reports_the_cli_error() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("opencode-mock");
        fs::write(
            &bin,
            r#"#!/bin/sh
[ "$#" -eq 5 ] && [ "$1" = 'run' ] && [ "$2" = '--auto' ] \
  && [ "$3" = '--format' ] && [ "$4" = 'json' ] && [ "$5" = 'test prompt' ] || exit 9
head -c 131072 /dev/zero
head -c 131072 /dev/zero >&2
printf '\n%s\n' '{"type":"error","error":{"data":{"message":"No model configured"}}}'
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();

        let error = run_opencode(&bin, dir.path().to_str().unwrap(), "test prompt").unwrap_err();
        assert_eq!(
            error.to_string(),
            "opencode exited with exit status: 1: No model configured"
        );
    }

    #[cfg(unix)]
    #[test]
    fn opencode_1_gets_its_own_database() {
        use std::os::unix::fs::PermissionsExt;

        for (version, database) in [("1.19.6", "onlyvibe.db"), ("opencode v2.6.1", "")] {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("opencode-mock");
            fs::write(
                &bin,
                format!(
                    "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '{version}'; exit; fi\nprintf '%s' \"$OPENCODE_DB\" > database.txt\n"
                ),
            )
            .unwrap();
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
            run_opencode(&bin, dir.path().to_str().unwrap(), "test prompt").unwrap();
            assert_eq!(
                fs::read_to_string(dir.path().join("database.txt")).unwrap(),
                database,
                "{version}"
            );
        }
    }

    #[test]
    fn which_opencode_honors_env_override() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
