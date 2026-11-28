use crate::error::{AppError, AppResult};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub available: bool,
    pub version: Option<String>,
    pub root: Option<String>,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub merge_in_progress: bool,
    pub rebase_in_progress: bool,
    pub has_conflicts: bool,
    pub has_staged_changes: bool,
    pub has_unstaged_changes: bool,
    pub identity_ok: bool,
    pub identity_error: Option<String>,
    pub safe: bool,
    pub message: String,
}

fn run_git(cwd: Option<&Path>, args: &[&str]) -> AppResult<String> {
    let mut cmd = Command::new("git");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.args(args);
    let output = cmd
        .output()
        .map_err(|e| AppError::GitUnavailable(format!("failed to spawn git: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::msg(if stderr.is_empty() {
            format!("git {:?} failed", args)
        } else {
            stderr
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn check_git_available() -> AppResult<String> {
    let version = run_git(None, &["--version"])?;
    if version.is_empty() {
        return Err(AppError::GitUnavailable(
            "git --version returned empty output".into(),
        ));
    }
    Ok(version)
}

pub fn resolve_repo_root(path: &Path) -> AppResult<PathBuf> {
    let canonical = path
        .canonicalize()
        .map_err(|e| AppError::InvalidRepository(format!("cannot resolve path: {e}")))?;
    if !canonical.is_dir() {
        return Err(AppError::InvalidRepository(
            "selected path is not a directory".into(),
        ));
    }
    let root = run_git(Some(&canonical), &["rev-parse", "--show-toplevel"])?;
    let root_path = PathBuf::from(&root)
        .canonicalize()
        .map_err(|e| AppError::InvalidRepository(format!("invalid repository root: {e}")))?;
    if !canonical.starts_with(&root_path) {
        return Err(AppError::InvalidRepository(
            "selected path is outside the repository root".into(),
        ));
    }
    Ok(root_path)
}

pub fn is_inside_work_tree(path: &Path) -> bool {
    matches!(
        run_git(Some(path), &["rev-parse", "--is-inside-work-tree"]),
        Ok(value) if value == "true"
    )
}

/// Ensure the selected folder is a Git repository. If it is not, run `git init -b main`.
/// Returns `(repository_root, initialized)` where `initialized` is true when this call created the repo.
pub fn ensure_git_repository(path: &Path) -> AppResult<(PathBuf, bool)> {
    check_git_available()?;
    let canonical = path
        .canonicalize()
        .map_err(|e| AppError::InvalidRepository(format!("cannot resolve path: {e}")))?;
    if !canonical.is_dir() {
        return Err(AppError::InvalidRepository(
            "selected path is not a directory".into(),
        ));
    }

    if is_inside_work_tree(&canonical) {
        return Ok((resolve_repo_root(&canonical)?, false));
    }

    run_git(Some(&canonical), &["init", "-b", "main"])?;
    let root = resolve_repo_root(&canonical)?;
    Ok((root, true))
}

fn path_exists(repo: &Path, rel: &str) -> bool {
    repo.join(rel).exists()
}

pub fn inspect_repository(path: &Path) -> AppResult<GitStatus> {
    let version = match check_git_available() {
        Ok(v) => v,
        Err(e) => {
            return Ok(GitStatus {
                available: false,
                version: None,
                root: None,
                branch: None,
                head: None,
                detached: false,
                merge_in_progress: false,
                rebase_in_progress: false,
                has_conflicts: false,
                has_staged_changes: false,
                has_unstaged_changes: false,
                identity_ok: false,
                identity_error: Some(e.to_string()),
                safe: false,
                message: e.to_string(),
            });
        }
    };

    let root = resolve_repo_root(path)?;
    // Prefer symbolic-ref so unborn branches (fresh `git init`) are not treated as detached.
    let branch = run_git(Some(&root), &["symbolic-ref", "--short", "HEAD"])
        .or_else(|_| run_git(Some(&root), &["rev-parse", "--abbrev-ref", "HEAD"]))
        .unwrap_or_else(|_| "main".into());
    let detached = run_git(Some(&root), &["symbolic-ref", "-q", "HEAD"]).is_err()
        && run_git(Some(&root), &["rev-parse", "--verify", "HEAD"]).is_ok();
    let head = run_git(Some(&root), &["rev-parse", "HEAD"]).ok();

    let merge_in_progress = path_exists(&root, ".git/MERGE_HEAD");
    let rebase_in_progress =
        path_exists(&root, ".git/rebase-merge") || path_exists(&root, ".git/rebase-apply");

    let conflict_output =
        run_git(Some(&root), &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
    let has_conflicts = !conflict_output.is_empty();

    let staged = run_git(Some(&root), &["diff", "--cached", "--name-only"]).unwrap_or_default();
    let unstaged = run_git(Some(&root), &["diff", "--name-only"]).unwrap_or_default();
    let untracked =
        run_git(Some(&root), &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();

    let has_staged_changes = !staged.is_empty();
    let has_unstaged_changes = !unstaged.is_empty() || !untracked.is_empty();

    let (identity_ok, identity_error) = match check_identity(&root) {
        Ok(()) => (true, None),
        Err(e) => (false, Some(e.to_string())),
    };

    let mut problems = Vec::new();
    if detached {
        problems.push("detached HEAD is not supported".to_string());
    }
    if merge_in_progress {
        problems.push("merge in progress".to_string());
    }
    if rebase_in_progress {
        problems.push("rebase in progress".to_string());
    }
    if has_conflicts {
        problems.push("conflicted files present".to_string());
    }
    if !identity_ok {
        problems.push(
            identity_error
                .clone()
                .unwrap_or_else(|| "Git identity missing".into()),
        );
    }

    let safe = problems.is_empty();
    let message = if safe {
        format!("Repository ready on branch {branch}")
    } else {
        problems.join("; ")
    };

    Ok(GitStatus {
        available: true,
        version: Some(version),
        root: Some(root.to_string_lossy().to_string()),
        branch: Some(branch),
        head,
        detached,
        merge_in_progress,
        rebase_in_progress,
        has_conflicts,
        has_staged_changes,
        has_unstaged_changes,
        identity_ok,
        identity_error,
        safe,
        message,
    })
}

pub fn check_identity(repo: &Path) -> AppResult<()> {
    let name = run_git(Some(repo), &["config", "user.name"]).unwrap_or_default();
    let email = run_git(Some(repo), &["config", "user.email"]).unwrap_or_default();
    if name.trim().is_empty() || email.trim().is_empty() {
        return Err(AppError::UnsafeGitState(
            "Git user.name and user.email must be configured".into(),
        ));
    }
    Ok(())
}

pub fn assert_commit_safe(repo: &Path) -> AppResult<GitStatus> {
    let status = inspect_repository(repo)?;
    if !status.available {
        return Err(AppError::GitUnavailable(status.message));
    }
    if !status.safe {
        return Err(AppError::UnsafeGitState(status.message));
    }
    if status.has_staged_changes {
        return Err(AppError::UnsafeGitState(
            "Repository has staged changes; Commit is blocked to avoid altering the index".into(),
        ));
    }
    Ok(status)
}

pub fn walkvibe_file_path(repo: &Path) -> PathBuf {
    repo.join(".walkvibe").join("collections.jsonl")
}

pub fn ensure_walkvibe_file_safe(repo: &Path) -> AppResult<PathBuf> {
    let dir = repo.join(".walkvibe");
    if dir.exists() {
        let meta = fs::symlink_metadata(&dir)?;
        if meta.file_type().is_symlink() {
            return Err(AppError::UnsafeGitState(
                ".walkvibe must be a regular directory, not a symlink".into(),
            ));
        }
    } else {
        fs::create_dir_all(&dir)?;
    }

    let file = walkvibe_file_path(repo);
    if file.exists() {
        let meta = fs::symlink_metadata(&file)?;
        if meta.file_type().is_symlink() {
            return Err(AppError::UnsafeGitState(
                ".walkvibe/collections.jsonl must be a regular file, not a symlink".into(),
            ));
        }
        if !meta.is_file() {
            return Err(AppError::UnsafeGitState(
                ".walkvibe/collections.jsonl is not a regular file".into(),
            ));
        }
    }
    Ok(file)
}

pub fn append_batch_record(repo: &Path, record_json: &str) -> AppResult<()> {
    let file = ensure_walkvibe_file_safe(repo)?;
    let mut content = if file.exists() {
        fs::read_to_string(&file)?
    } else {
        String::new()
    };
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(record_json);
    if !record_json.ends_with('\n') {
        content.push('\n');
    }
    fs::write(&file, content)?;
    Ok(())
}

pub fn stage_and_commit_walkvibe(repo: &Path, message: &str) -> AppResult<String> {
    ensure_walkvibe_file_safe(repo)?;
    run_git(Some(repo), &["add", "--", ".walkvibe/collections.jsonl"])?;
    run_git(
        Some(repo),
        &[
            "commit",
            "--only",
            "-m",
            message,
            "--",
            ".walkvibe/collections.jsonl",
        ],
    )?;
    let hash = run_git(Some(repo), &["rev-parse", "HEAD"])?;
    verify_commit_paths(repo, &hash)?;
    Ok(hash)
}

pub fn verify_commit_paths(repo: &Path, commit_hash: &str) -> AppResult<()> {
    let files = run_git(
        Some(repo),
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            commit_hash,
        ],
    )?;
    let paths: Vec<&str> = files
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if paths.is_empty() {
        return Err(AppError::ActionFailed(
            "commit contains no files".into(),
        ));
    }
    if paths.iter().any(|p| *p != ".walkvibe/collections.jsonl") {
        return Err(AppError::ActionFailed(format!(
            "commit contains unrelated paths: {}",
            paths.join(", ")
        )));
    }
    Ok(())
}

pub fn find_batch_in_file(repo: &Path, batch_id: &str) -> AppResult<bool> {
    let file = walkvibe_file_path(repo);
    if !file.exists() {
        return Ok(false);
    }
    let content = fs::read_to_string(file)?;
    Ok(content.lines().any(|line| line.contains(batch_id)))
}

pub fn find_commit_for_batch(repo: &Path, batch_id: &str) -> AppResult<Option<String>> {
    // Search recent commit messages / file content via git log -S
    let result = Command::new("git")
        .current_dir(repo)
        .args([
            "log",
            "-n",
            "50",
            "--pretty=format:%H",
            "-S",
            batch_id,
            "--",
            ".walkvibe/collections.jsonl",
        ])
        .output()
        .map_err(|e| AppError::msg(e.to_string()))?;
    if !result.status.success() {
        return Ok(None);
    }
    let stdout = String::from_utf8_lossy(&result.stdout);
    let hash = stdout.lines().next().map(|s| s.trim().to_string());
    Ok(hash.filter(|h| !h.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::tempdir;

    fn init_repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        Command::new("git")
            .args(["init"])
            .current_dir(&path)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Walkvibe Test"])
            .current_dir(&path)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@walkvibe.local"])
            .current_dir(&path)
            .output()
            .unwrap();
        fs::write(path.join("README.md"), "hello\n").unwrap();
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(&path)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(&path)
            .output()
            .unwrap();
        (dir, path)
    }

    #[test]
    fn inits_non_git_folder() {
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        assert!(!is_inside_work_tree(&path));
        let (root, initialized) = ensure_git_repository(&path).unwrap();
        assert!(initialized);
        assert_eq!(root, path.canonicalize().unwrap());
        assert!(is_inside_work_tree(&root));
        let status = inspect_repository(&root).unwrap();
        assert!(status.available);
        assert!(!status.detached);
        assert_eq!(status.branch.as_deref(), Some("main"));
    }

    #[test]
    fn rejects_staged_changes() {
        let (_tmp, repo) = init_repo();
        fs::write(repo.join("extra.txt"), "x\n").unwrap();
        Command::new("git")
            .args(["add", "extra.txt"])
            .current_dir(&repo)
            .output()
            .unwrap();
        let err = assert_commit_safe(&repo).unwrap_err();
        assert!(err.to_string().contains("staged changes"));
    }

    #[test]
    fn commits_only_walkvibe_file() {
        let (_tmp, repo) = init_repo();
        fs::write(repo.join("dirty.txt"), "leave me\n").unwrap();
        append_batch_record(
            &repo,
            r#"{"batchId":"b1","sessionId":"s1","seed":"tree","texts":["leaf"],"distance":1.0,"points":10}"#,
        )
        .unwrap();
        let hash = stage_and_commit_walkvibe(&repo, "walkvibe: collect ideas").unwrap();
        assert!(!hash.is_empty());
        verify_commit_paths(&repo, &hash).unwrap();
        assert!(repo.join("dirty.txt").exists());
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&repo)
            .output()
            .unwrap();
        let porcelain = String::from_utf8_lossy(&status.stdout);
        assert!(porcelain.contains("dirty.txt"));
    }
}
