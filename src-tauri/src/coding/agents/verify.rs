//! Verify agent: run the enrolled project after implement so the Council can confirm it works.
//!
//! Commands are argv-only (no shell), cwd = repo root, timed out, with output posted
//! to the walk board. Dangerous env vars are stripped.

use crate::coding::council::AgreedPlan;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const VERIFY_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT_CHARS: usize = 4_000;

#[derive(Debug, Clone)]
pub struct VerifyResult {
    pub ok: bool,
    pub summary: String,
    pub detail: String,
}

/// Prefer plan.verify commands; otherwise auto-detect a safe smoke check for the repo.
pub fn commands_for(repo_path: &str, plan: &AgreedPlan) -> Vec<Vec<String>> {
    if !plan.verify.is_empty() {
        return plan
            .verify
            .iter()
            .filter(|c| !c.is_empty())
            .cloned()
            .collect();
    }
    detect_default_commands(Path::new(repo_path))
}

fn detect_default_commands(root: &Path) -> Vec<Vec<String>> {
    if root.join("Cargo.toml").is_file() {
        return vec![vec![
            "cargo".into(),
            "test".into(),
            "--".into(),
            "--nocapture".into(),
        ]];
    }
    if root.join("package.json").is_file() {
        // Prefer npm test when a test script exists; otherwise build if present.
        if let Ok(text) = fs::read_to_string(root.join("package.json")) {
            if text.contains("\"test\"") {
                let mut test = vec!["npm".to_string(), "test".into()];
                // Other runners, such as `node --test`, reject this Jest/Vitest flag.
                if ["jest", "vitest", "react-scripts"]
                    .iter()
                    .any(|runner| text.contains(runner))
                {
                    test.extend(["--".into(), "--passWithNoTests".into()]);
                }
                return vec![test];
            }
            if text.contains("\"build\"") {
                return vec![vec!["npm".into(), "run".into(), "build".into()]];
            }
        }
        // Without either script `npm test` can only fail, so there is nothing to run.
        return Vec::new();
    }
    if root.join("pyproject.toml").is_file() || root.join("pytest.ini").is_file() {
        return vec![vec!["pytest".into(), "-q".into()]];
    }
    if root.join("go.mod").is_file() {
        return vec![vec!["go".into(), "test".into(), "./...".into()]];
    }
    if root.join("mix.exs").is_file() {
        return vec![vec!["mix".into(), "test".into()]];
    }
    // Sparse bootstrap (idea.txt): nothing meaningful to run yet.
    Vec::new()
}

/// Execute verify commands; post each result to the board as `verifier`.
pub fn run(
    state: &AppState,
    walk_id: &str,
    repo_path: &str,
    plan: &AgreedPlan,
) -> AppResult<VerifyResult> {
    let cmds = commands_for(repo_path, plan);
    if cmds.is_empty() {
        let summary = "No verify command configured or detected; skipped".to_string();
        let db = state.db.lock();
        db.board_post(walk_id, "verifier", "verify", &summary)?;
        return Ok(VerifyResult {
            ok: true,
            summary,
            detail: String::new(),
        });
    }

    let mut details = Vec::new();
    for argv in &cmds {
        let label = argv.join(" ");
        {
            let db = state.db.lock();
            db.board_post(walk_id, "verifier", "verify", &format!("Running: {label}"))?;
        }
        let outcome = run_one(repo_path, argv)?;
        details.push(format!("$ {label}\n{}", outcome.detail));
        let db = state.db.lock();
        db.board_post(
            walk_id,
            "verifier",
            "verify",
            &format!(
                "{}: {}",
                if outcome.ok { "ok" } else { "failed" },
                truncate(&outcome.summary, 240)
            ),
        )?;
        if !outcome.ok {
            return Ok(VerifyResult {
                ok: false,
                summary: format!("Verify failed: {label}"),
                detail: details.join("\n---\n"),
            });
        }
    }
    Ok(VerifyResult {
        ok: true,
        summary: format!("Verify passed ({} command(s))", cmds.len()),
        detail: details.join("\n---\n"),
    })
}

fn run_one(repo_path: &str, argv: &[String]) -> AppResult<VerifyResult> {
    if argv.is_empty() {
        return Err(AppError::msg("empty verify command"));
    }
    for part in argv {
        if part.is_empty() || part.contains('\0') {
            return Err(AppError::msg("invalid verify argv"));
        }
        if part
            .chars()
            .any(|c| matches!(c, ';' | '|' | '&' | '`' | '\n' | '\r'))
        {
            return Err(AppError::msg(format!(
                "verify command rejected unsafe token: {part}"
            )));
        }
    }

    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(repo_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear()
        .envs(sanitized_env());

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::msg(format!("failed to start {}: {e}", argv[0])))?;

    let deadline = Instant::now() + VERIFY_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut pipe) = child.stdout.take() {
                    let _ = pipe.read_to_end(&mut stdout);
                }
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_end(&mut stderr);
                }
                let mut text = String::from_utf8_lossy(&stdout).to_string();
                if !stderr.is_empty() {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&String::from_utf8_lossy(&stderr));
                }
                let detail = truncate(&text, MAX_OUTPUT_CHARS);
                if status.success() {
                    return Ok(VerifyResult {
                        ok: true,
                        summary: "exit 0".into(),
                        detail,
                    });
                }
                return Ok(VerifyResult {
                    ok: false,
                    summary: format!("exit {status}"),
                    detail,
                });
            }
            Ok(None) if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(VerifyResult {
                    ok: false,
                    summary: format!("timed out after {}s", VERIFY_TIMEOUT.as_secs()),
                    detail: String::new(),
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(AppError::msg(format!("verify wait failed: {e}"))),
        }
    }
}

fn sanitized_env() -> Vec<(String, String)> {
    let keep = [
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "TMPDIR",
        "TEMP",
        "TMP",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TERM",
        "SSH_AUTH_SOCK",
        "RUSTUP_HOME",
        "CARGO_HOME",
        "NPM_CONFIG_CACHE",
        "NODE_PATH",
        "GOPATH",
        "GOROOT",
        "JAVA_HOME",
        "VIRTUAL_ENV",
    ];
    let mut out = Vec::new();
    for key in keep {
        if let Ok(v) = std::env::var(key) {
            out.push((key.to_string(), v));
        }
    }
    // Force non-interactive.
    out.push(("CI".into(), "1".into()));
    out.push(("NO_COLOR".into(), "1".into()));
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let t: String = s.chars().take(max).collect();
    format!("{t}\n… (truncated)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coding::council::AgreedPlan;

    #[test]
    fn npm_fallback_matches_the_project_scripts() {
        let dir = tempfile::tempdir().unwrap();
        for (package, expected) in [
            (
                r#"{"scripts":{"test":"node --test"}}"#,
                vec![vec!["npm", "test"]],
            ),
            (
                r#"{"scripts":{"test":"vitest run"}}"#,
                vec![vec!["npm", "test", "--", "--passWithNoTests"]],
            ),
            (
                r#"{"scripts":{"build":"tsc"}}"#,
                vec![vec!["npm", "run", "build"]],
            ),
            (r#"{"name":"app"}"#, vec![]),
        ] {
            fs::write(dir.path().join("package.json"), package).unwrap();
            assert_eq!(detect_default_commands(dir.path()), expected, "{package}");
        }
    }

    #[test]
    fn detects_cargo_and_respects_plan_verify() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname=\"t\"\nversion=\"0.1.0\"\n",
        )
        .unwrap();
        let plan = AgreedPlan {
            goal: "g".into(),
            steps: vec![],
            paths: vec![],
            verify: vec![],
            commit: true,
        };
        let cmds = commands_for(dir.path().to_str().unwrap(), &plan);
        assert_eq!(cmds[0][0], "cargo");

        let plan2 = AgreedPlan {
            goal: "g".into(),
            steps: vec![],
            paths: vec![],
            verify: vec![vec!["true".to_string()]],
            commit: true,
        };
        assert_eq!(
            commands_for(dir.path().to_str().unwrap(), &plan2),
            vec![vec!["true".to_string()]]
        );
    }
}
