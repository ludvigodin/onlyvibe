use crate::error::{AppError, AppResult};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};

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

/// Git command with inherited repository-redirecting overrides removed and prompts disabled.
fn git_command(cwd: Option<&Path>) -> Command {
    let mut cmd = Command::new("git");
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
        "GIT_EXTERNAL_DIFF",
    ] {
        cmd.env_remove(var);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GIT_EDITOR", "true");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd
}

/// Run git and return the raw output without interpreting the exit code.
fn run_git_output(cwd: Option<&Path>, args: &[&str]) -> AppResult<Output> {
    git_command(cwd)
        .args(args)
        .output()
        .map_err(|e| AppError::GitUnavailable(format!("failed to spawn git: {e}")))
}

fn git_failure(args: &[&str], output: &Output) -> AppError {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    AppError::msg(if stderr.is_empty() {
        format!("git {:?} failed", args)
    } else {
        stderr
    })
}

/// Raw stdout bytes (untrimmed). Fails on any non-zero exit.
pub fn run_git_bytes(cwd: Option<&Path>, args: &[&str]) -> AppResult<Vec<u8>> {
    let output = run_git_output(cwd, args)?;
    if !output.status.success() {
        return Err(git_failure(args, &output));
    }
    Ok(output.stdout)
}

/// Strict UTF-8 stdout with a trailing newline removed; fails closed on invalid UTF-8.
pub fn run_git_utf8(cwd: Option<&Path>, args: &[&str]) -> AppResult<String> {
    let bytes = run_git_bytes(cwd, args)?;
    let mut text = String::from_utf8(bytes)
        .map_err(|_| AppError::UnsafeGitState("git produced non-UTF-8 output".into()))?;
    while text.ends_with('\n') || text.ends_with('\r') {
        text.pop();
    }
    Ok(text)
}

fn run_git(cwd: Option<&Path>, args: &[&str]) -> AppResult<String> {
    let output = run_git_output(cwd, args)?;
    if !output.status.success() {
        return Err(git_failure(args, &output));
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

// ======================================================================================
// Strict, raw-byte, fail-closed git helpers for the coding loop.
// ======================================================================================

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Validate a repo-relative path: normal components only, nothing under `.git`/`.walkvibe`/`.onlyvibe`.
pub fn validate_rel_path(rel: &str) -> AppResult<()> {
    if rel.is_empty() || rel.contains('\0') || rel.contains('\n') {
        return Err(AppError::UnsafeGitState(format!("invalid path {rel:?}")));
    }
    let mut count = 0;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(c) => {
                let name = c.to_string_lossy().to_lowercase();
                if name == ".git" || name == ".walkvibe" || name == ".onlyvibe" {
                    return Err(AppError::UnsafeGitState(format!(
                        "path {rel:?} is reserved"
                    )));
                }
                count += 1;
            }
            _ => {
                return Err(AppError::UnsafeGitState(format!(
                    "path {rel:?} must be relative without traversal"
                )))
            }
        }
    }
    if count == 0 {
        return Err(AppError::UnsafeGitState(format!("invalid path {rel:?}")));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub x: char,
    pub y: char,
    pub path: String,
    pub orig_path: Option<String>,
}

impl StatusEntry {
    pub fn is_unmerged(&self) -> bool {
        matches!(
            (self.x, self.y),
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
        )
    }

    /// In-place content change vs HEAD (`" M"`, `"M "`, or `"MM"`).
    pub fn is_in_place_modification(&self) -> bool {
        self.orig_path.is_none() && matches!((self.x, self.y), (' ', 'M') | ('M', ' ') | ('M', 'M'))
    }

    /// File that HEAD does not have: untracked (`"??"`), intent-to-add (`" A"`, left behind when a
    /// commit fails), or staged (`"A "`, `"AM"`).
    pub fn is_new_file(&self) -> bool {
        self.orig_path.is_none()
            && matches!(
                (self.x, self.y),
                ('?', '?') | (' ', 'A') | ('A', ' ') | ('A', 'M')
            )
    }

    /// The only changes OnlyVibe can own. Renames, deletes, and type changes never are.
    pub fn is_ownable(&self) -> bool {
        self.is_in_place_modification() || self.is_new_file()
    }
}

fn utf8_path(bytes: &[u8]) -> AppResult<String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| {
        AppError::UnsafeGitState(
            "repository contains a non-UTF-8 path, which is unsupported".into(),
        )
    })
}

/// `git status --porcelain=v1 -z --untracked-files=all` parsed from raw bytes (ignored excluded).
pub fn status_entries(root: &Path) -> AppResult<Vec<StatusEntry>> {
    let out = run_git_bytes(
        Some(root),
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let mut tokens = out.split(|b| *b == 0).filter(|t| !t.is_empty());
    let mut entries = Vec::new();
    while let Some(tok) = tokens.next() {
        if tok.len() < 4 || tok[2] != b' ' {
            return Err(AppError::UnsafeGitState(
                "unparseable git status output".into(),
            ));
        }
        let x = tok[0] as char;
        let y = tok[1] as char;
        let path = utf8_path(&tok[3..])?;
        let orig_path = if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            let orig = tokens
                .next()
                .ok_or_else(|| AppError::UnsafeGitState("truncated rename status".into()))?;
            Some(utf8_path(orig)?)
        } else {
            None
        };
        entries.push(StatusEntry {
            x,
            y,
            path,
            orig_path,
        });
    }
    Ok(entries)
}

#[derive(Debug, Clone)]
pub struct IndexEntry {
    pub mode: String,
    #[allow(dead_code)]
    pub hash: String,
    pub stage: String,
    pub path: String,
}

/// `git ls-files -s -z` (optionally limited to literal paths).
pub fn ls_files_stage(root: &Path, only: Option<&[&str]>) -> AppResult<Vec<IndexEntry>> {
    let mut args: Vec<&str> = vec!["--literal-pathspecs", "ls-files", "-s", "-z"];
    if let Some(paths) = only {
        args.push("--");
        args.extend_from_slice(paths);
    }
    let out = run_git_bytes(Some(root), &args)?;
    let mut entries = Vec::new();
    for rec in out.split(|b| *b == 0).filter(|t| !t.is_empty()) {
        let tab = rec
            .iter()
            .position(|b| *b == b'\t')
            .ok_or_else(|| AppError::UnsafeGitState("unparseable ls-files output".into()))?;
        let meta = String::from_utf8_lossy(&rec[..tab]).to_string();
        let mut parts = meta.split(' ');
        let (Some(mode), Some(hash), Some(stage)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(AppError::UnsafeGitState(
                "unparseable ls-files entry".into(),
            ));
        };
        entries.push(IndexEntry {
            mode: mode.into(),
            hash: hash.into(),
            stage: stage.into(),
            path: utf8_path(&rec[tab + 1..])?,
        });
    }
    Ok(entries)
}

/// Resolve a Git-internal path (e.g. `MERGE_HEAD`) via Git rather than assuming `.git/`.
fn git_internal_path(root: &Path, name: &str) -> AppResult<PathBuf> {
    let out = run_git_utf8(Some(root), &["rev-parse", "--git-path", name])?;
    let p = PathBuf::from(out);
    Ok(if p.is_absolute() { p } else { root.join(p) })
}

/// Name of an in-progress merge/rebase/cherry-pick/revert/bisect, if any.
pub fn operation_in_progress(root: &Path) -> AppResult<Option<&'static str>> {
    for (name, label) in [
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("BISECT_LOG", "bisect"),
        ("sequencer", "cherry-pick/revert sequence"),
    ] {
        if git_internal_path(root, name)?.exists() {
            return Ok(Some(label));
        }
    }
    Ok(None)
}

/// Full ref of the checked-out branch (`refs/heads/..`); errors on detached HEAD.
pub fn head_ref(root: &Path) -> AppResult<String> {
    let output = run_git_output(Some(root), &["symbolic-ref", "-q", "HEAD"])?;
    match output.status.code() {
        Some(0) => {
            let r = String::from_utf8(output.stdout)
                .map_err(|_| AppError::UnsafeGitState("non-UTF-8 branch name".into()))?
                .trim()
                .to_string();
            if !r.starts_with("refs/heads/") {
                return Err(AppError::UnsafeGitState(format!(
                    "unsupported HEAD ref {r}"
                )));
            }
            Ok(r)
        }
        Some(1) => Err(AppError::UnsafeGitState(
            "detached HEAD is not supported".into(),
        )),
        _ => Err(git_failure(&["symbolic-ref", "-q", "HEAD"], &output)),
    }
}

/// Current HEAD commit hash; errors when unborn.
pub fn head_commit(root: &Path) -> AppResult<String> {
    run_git_utf8(Some(root), &["rev-parse", "--verify", "HEAD^{commit}"])
}

fn config_flag(root: &Path, key: &str) -> AppResult<bool> {
    let output = run_git_output(Some(root), &["config", "--bool", "--get", key])?;
    match output.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&output.stdout).trim() == "true"),
        Some(1) => Ok(false),
        _ => Err(git_failure(&["config", "--get", key], &output)),
    }
}

/// Tracked paths that have a `filter`, `ident`, or `working-tree-encoding` attribute, i.e. where
/// working-tree bytes may differ from blob bytes. A globally configured filter driver that no
/// attribute selects (common with a system-wide LFS install) does not count.
pub fn paths_with_conversion_attrs(root: &Path, paths: &[String]) -> AppResult<Vec<String>> {
    use std::io::Write;
    use std::process::Stdio;
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut child = git_command(Some(root))
        .args([
            "check-attr",
            "-z",
            "--stdin",
            "filter",
            "ident",
            "working-tree-encoding",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AppError::GitUnavailable(format!("failed to spawn git: {e}")))?;
    let mut data = Vec::new();
    for p in paths {
        data.extend_from_slice(p.as_bytes());
        data.push(0);
    }
    let mut stdin = child.stdin.take().expect("piped stdin");
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&data);
    });
    let output = child
        .wait_with_output()
        .map_err(|e| AppError::msg(format!("git check-attr failed: {e}")))?;
    let _ = writer.join();
    if !output.status.success() {
        return Err(git_failure(&["check-attr"], &output));
    }
    let mut hits = BTreeSet::new();
    let mut toks = output.stdout.split(|b| *b == 0);
    while let (Some(path), Some(_attr), Some(value)) = (toks.next(), toks.next(), toks.next()) {
        if value != b"unspecified" && !path.is_empty() {
            hits.insert(utf8_path(path)?);
        }
    }
    Ok(hits.into_iter().collect())
}

/// Whether ignore rules would hide an untracked file at `rel` from `git status`.
pub fn is_ignored(root: &Path, rel: &str) -> AppResult<bool> {
    let args = ["check-ignore", "-q", "--", rel];
    let output = run_git_output(Some(root), &args)?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(git_failure(&args, &output)),
    }
}

/// Verified identity of a coding checkout.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingRepoInfo {
    pub root: String,
    pub branch: String,
    pub branch_ref: String,
    pub head: String,
    pub git_version: String,
}

/// Returns the identity plus any soft problems (all must be empty to enroll).
fn coding_inspection(path: &Path) -> AppResult<(CodingRepoInfo, Vec<String>)> {
    let git_version = check_git_available()?;
    let meta = fs::symlink_metadata(path)
        .map_err(|e| AppError::InvalidRepository(format!("cannot read path: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(AppError::InvalidRepository(
            "symlinked repository roots are not supported".into(),
        ));
    }
    let canonical = path
        .canonicalize()
        .map_err(|e| AppError::InvalidRepository(format!("cannot resolve path: {e}")))?;
    if !canonical.is_dir() {
        return Err(AppError::InvalidRepository(
            "selected path is not a directory".into(),
        ));
    }
    // Never auto-init: an unrelated parent repo or non-repo is a hard error.
    let toplevel = run_git_utf8(Some(&canonical), &["rev-parse", "--show-toplevel"])
        .map_err(|_| AppError::InvalidRepository("not an existing Git repository".into()))?;
    let root = PathBuf::from(&toplevel)
        .canonicalize()
        .map_err(|e| AppError::InvalidRepository(format!("invalid repository root: {e}")))?;
    if root != canonical {
        return Err(AppError::InvalidRepository(
            "select the repository root folder itself for coding walks".into(),
        ));
    }
    if run_git_utf8(Some(&root), &["rev-parse", "--is-bare-repository"])? == "true" {
        return Err(AppError::InvalidRepository(
            "bare repositories are not supported".into(),
        ));
    }
    let head = head_commit(&root).map_err(|_| {
        AppError::UnsafeGitState(
            "repository has no commits yet; make an initial commit first".into(),
        )
    })?;
    let branch_ref = head_ref(&root)?;
    let branch = branch_ref.trim_start_matches("refs/heads/").to_string();

    let mut problems = Vec::new();
    if let Some(op) = operation_in_progress(&root)? {
        problems.push(format!("a {op} is in progress"));
    }
    let entries = status_entries(&root)?;
    if entries.iter().any(StatusEntry::is_unmerged) {
        problems.push("conflicted files present".into());
    }
    if !entries.is_empty() {
        problems.push(format!(
            "working tree is not clean ({} changed or untracked path(s)); commit or stash first",
            entries.len()
        ));
    }
    if config_flag(&root, "core.sparseCheckout")? {
        problems.push("sparse checkouts are not supported".into());
    }
    let index = ls_files_stage(&root, None)?;
    if index.iter().any(|e| e.mode == "160000") || root.join(".gitmodules").exists() {
        problems.push("submodules are not supported".into());
    }
    let tracked: Vec<String> = index.iter().map(|e| e.path.clone()).collect();
    if !paths_with_conversion_attrs(&root, &tracked)?.is_empty() {
        problems.push(
            "Git filters or content conversion attributes (e.g. LFS, ident) apply to tracked files and are not supported"
                .into(),
        );
    }
    if config_flag(&root, "commit.gpgsign")? {
        problems.push("commit signing (commit.gpgsign) is not supported".into());
    }
    if let Err(e) = check_identity(&root) {
        problems.push(e.to_string());
    }

    Ok((
        CodingRepoInfo {
            root: root.to_string_lossy().to_string(),
            branch,
            branch_ref,
            head,
            git_version,
        },
        problems,
    ))
}

/// Strict coding enrollment: existing non-bare repo, HEAD, named branch, no operation in
/// progress, clean tree, no sparse/submodule/filter/signing, identity configured. Never inits.
pub fn inspect_coding_repository(path: &Path) -> AppResult<CodingRepoInfo> {
    let (info, problems) = coding_inspection(path)?;
    if problems.is_empty() {
        Ok(info)
    } else {
        Err(AppError::UnsafeGitState(problems.join("; ")))
    }
}

/// Starter file written by explicit empty-folder bootstrap (allowlisted for coding context).
pub const BOOTSTRAP_IDEA_FILE: &str = "idea.txt";
/// Keeps installs and build output out of `git status`, where unplanned files block a commit.
pub const BOOTSTRAP_GITIGNORE: &str = "\
# Dependencies and build output
node_modules/
target/
dist/
build/
coverage/
.venv/
venv/
__pycache__/
*.egg-info/
.pytest_cache/

# Local files
.env
.env.*
.DS_Store
*.log
";

/// Result of classifying a path before enrollment or bootstrap.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodingPathProbe {
    /// `"ready"` | `"bootstrap"` | `"rejected"`
    pub status: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn canonicalize_dir(path: &Path) -> AppResult<PathBuf> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| AppError::InvalidRepository(format!("cannot read path: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(AppError::InvalidRepository(
            "symlinked repository roots are not supported".into(),
        ));
    }
    let canonical = path
        .canonicalize()
        .map_err(|e| AppError::InvalidRepository(format!("cannot resolve path: {e}")))?;
    if !canonical.is_dir() {
        return Err(AppError::InvalidRepository(
            "selected path is not a directory".into(),
        ));
    }
    Ok(canonical)
}

/// True when `dir` contains no entries other than an optional `.git` directory.
fn bootstrap_dir_empty(dir: &Path) -> AppResult<bool> {
    for entry in fs::read_dir(dir)
        .map_err(|e| AppError::InvalidRepository(format!("cannot read directory: {e}")))?
    {
        let entry = entry
            .map_err(|e| AppError::InvalidRepository(format!("cannot read directory: {e}")))?;
        let name = entry.file_name();
        if name == *".git" {
            continue;
        }
        return Ok(false);
    }
    Ok(true)
}

/// Whether this exact directory can be bootstrapped (not a repo, or unborn HEAD) and is empty.
fn bootstrap_eligible(canonical: &Path) -> AppResult<Option<String>> {
    let toplevel = match run_git_utf8(Some(canonical), &["rev-parse", "--show-toplevel"]) {
        Ok(t) => t,
        Err(_) => {
            // Not a Git repository: folder must be empty (no `.git` either).
            if !bootstrap_dir_empty(canonical)? {
                return Ok(Some(
                    "folder must be empty to start from a description".into(),
                ));
            }
            return Ok(None);
        }
    };
    let root = PathBuf::from(&toplevel)
        .canonicalize()
        .map_err(|e| AppError::InvalidRepository(format!("invalid repository root: {e}")))?;
    if root != *canonical {
        return Ok(Some(
            "select the repository root folder itself for coding walks".into(),
        ));
    }
    if run_git_utf8(Some(&root), &["rev-parse", "--is-bare-repository"])? == "true" {
        return Ok(Some("bare repositories are not supported".into()));
    }
    if head_commit(&root).is_ok() {
        return Ok(Some(
            "repository already has commits; open it as an existing project".into(),
        ));
    }
    if !bootstrap_dir_empty(&root)? {
        return Ok(Some(
            "folder must be empty to start from a description".into(),
        ));
    }
    if let Some(op) = operation_in_progress(&root)? {
        return Ok(Some(format!("a {op} is in progress")));
    }
    let entries = status_entries(&root)?;
    if !entries.is_empty() {
        return Ok(Some(
            "folder must be empty to start from a description".into(),
        ));
    }
    Ok(None)
}

/// Classify a path: ready to enroll, eligible for empty-folder bootstrap, or rejected.
pub fn probe_coding_path(path: &Path) -> AppResult<CodingPathProbe> {
    check_git_available()?;
    let canonical = canonicalize_dir(path)?;
    let path_str = canonical.to_string_lossy().to_string();

    match inspect_coding_repository(&canonical) {
        Ok(_) => Ok(CodingPathProbe {
            status: "ready".into(),
            path: path_str,
            message: None,
        }),
        Err(enroll_err) => match bootstrap_eligible(&canonical)? {
            None => Ok(CodingPathProbe {
                status: "bootstrap".into(),
                path: path_str,
                message: None,
            }),
            Some(reason) => {
                let enroll = enroll_err.to_string();
                // Empty / unborn cases: surface the bootstrap reason. Existing checkouts keep
                // the enrollment error (dirty tree, detached HEAD, etc.).
                let message = if enroll.contains("not an existing Git repository")
                    || enroll.contains("no commits yet")
                {
                    reason
                } else {
                    enroll
                };
                Ok(CodingPathProbe {
                    status: "rejected".into(),
                    path: path_str,
                    message: Some(message),
                })
            }
        },
    }
}

fn bootstrap_preflight(root: &Path) -> AppResult<()> {
    if run_git_utf8(Some(root), &["rev-parse", "--is-bare-repository"])? == "true" {
        return Err(AppError::InvalidRepository(
            "bare repositories are not supported".into(),
        ));
    }
    if config_flag(root, "commit.gpgsign")? {
        return Err(AppError::UnsafeGitState(
            "commit signing (commit.gpgsign) is not supported".into(),
        ));
    }
    if config_flag(root, "core.sparseCheckout")? {
        return Err(AppError::UnsafeGitState(
            "sparse checkouts are not supported".into(),
        ));
    }
    if let Some(op) = operation_in_progress(root)? {
        return Err(AppError::UnsafeGitState(format!("a {op} is in progress")));
    }
    check_identity(root)?;
    Ok(())
}

/// Explicit empty-folder bootstrap: write `idea.txt` and `.gitignore`, `git init` only when
/// needed, initial commit.
/// Never called from enrollment. Returns the same identity as a successful inspect.
pub fn bootstrap_coding_repository(path: &Path, description: &str) -> AppResult<CodingRepoInfo> {
    let description = description.trim();
    if description.is_empty() {
        return Err(AppError::msg("describe what you want to build"));
    }
    if description.len() > 8_192 {
        return Err(AppError::msg("description is too long"));
    }
    check_git_available()?;
    let canonical = canonicalize_dir(path)?;
    if let Some(reason) = bootstrap_eligible(&canonical)? {
        return Err(AppError::UnsafeGitState(reason));
    }

    let idea_path = canonical.join(BOOTSTRAP_IDEA_FILE);
    if idea_path.exists() {
        return Err(AppError::UnsafeGitState(format!(
            "{BOOTSTRAP_IDEA_FILE} already exists"
        )));
    }

    let needs_init = run_git_utf8(Some(&canonical), &["rev-parse", "--show-toplevel"]).is_err();
    if needs_init {
        run_git_bytes(Some(&canonical), &["init"])?;
    }

    bootstrap_preflight(&canonical)?;

    // Normalize to LF so the file is eligible for coding context (CR is rejected).
    let mut body = description.replace('\r', "");
    if !body.ends_with('\n') {
        body.push('\n');
    }
    fs::write(&idea_path, body.as_bytes())
        .map_err(|e| AppError::msg(format!("cannot write {BOOTSTRAP_IDEA_FILE}: {e}")))?;
    fs::write(canonical.join(".gitignore"), BOOTSTRAP_GITIGNORE)
        .map_err(|e| AppError::msg(format!("cannot write .gitignore: {e}")))?;

    run_git_bytes(
        Some(&canonical),
        &["add", "--", BOOTSTRAP_IDEA_FILE, ".gitignore"],
    )?;
    run_git_bytes(Some(&canonical), &["commit", "-m", "Initial commit"])?;
    // Clear racy-git false dirties right after the first commit.
    let _ = run_git_output(Some(&canonical), &["update-index", "--refresh"]);

    inspect_coding_repository(&canonical)
}

/// Commit exactly `paths` (literal pathspecs, `--only`) with a batch trailer. Returns new HEAD.
/// New files are registered with intent-to-add first, because `--only` rejects untracked paths.
pub fn commit_owned_paths(
    repo: &Path,
    message: &str,
    batch_trailer: &str,
    paths: &[String],
) -> AppResult<String> {
    if paths.is_empty() {
        return Err(AppError::ActionFailed("no paths to commit".into()));
    }
    for p in paths {
        validate_rel_path(p)?;
    }
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let tracked: BTreeSet<String> = ls_files_stage(repo, Some(&refs))?
        .into_iter()
        .map(|e| e.path)
        .collect();
    let untracked: Vec<&str> = refs
        .iter()
        .copied()
        .filter(|p| !tracked.contains(*p))
        .collect();
    if !untracked.is_empty() {
        let mut add = vec!["--literal-pathspecs", "add", "--intent-to-add", "--"];
        add.extend(untracked);
        run_git_bytes(Some(repo), &add)?;
    }
    let mut args: Vec<&str> = vec![
        "--literal-pathspecs",
        "commit",
        "--only",
        "-m",
        message,
        "-m",
        batch_trailer,
        "--",
    ];
    args.extend(refs);
    run_git_bytes(Some(repo), &args)?;
    head_commit(repo)
}

/// Full commit message of `hash`.
pub fn commit_message(repo: &Path, hash: &str) -> AppResult<String> {
    run_git_utf8(Some(repo), &["log", "-1", "--format=%B", hash])
}

/// SHA-256 of the blob content at `rev:path`.
pub fn blob_sha256(repo: &Path, rev: &str, path: &str) -> AppResult<String> {
    validate_rel_path(path)?;
    let spec = format!("{rev}:{path}");
    let bytes = run_git_bytes(Some(repo), &["cat-file", "blob", &spec])?;
    Ok(sha256_hex(&bytes))
}

/// Verify a freshly created source commit: exactly one parent == `expected_parent`; changed paths
/// (NUL-delimited `diff-tree`, modifications and additions only) == `expected_paths`; committed
/// blob content hashes == `expected_path_to_hash`.
pub fn verify_source_commit(
    repo: &Path,
    hash: &str,
    expected_parent: &str,
    expected_paths: &[String],
    expected_path_to_hash: &BTreeMap<String, String>,
) -> AppResult<()> {
    let fail = |m: String| Err(AppError::ActionFailed(m));
    let rev = run_git_utf8(Some(repo), &["rev-list", "--parents", "-n", "1", hash])?;
    let parts: Vec<&str> = rev.split_whitespace().collect();
    if parts.len() != 2 || parts[0] != hash {
        return fail(format!("commit {hash} must have exactly one parent"));
    }
    if parts[1] != expected_parent {
        return fail("commit parent does not match the expected parent".into());
    }

    let out = run_git_bytes(
        Some(repo),
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            hash,
        ],
    )?;
    let mut changed = BTreeSet::new();
    let mut toks = out.split(|b| *b == 0).filter(|t| !t.is_empty());
    while let Some(status) = toks.next() {
        let path = toks
            .next()
            .ok_or_else(|| AppError::ActionFailed("truncated diff-tree output".into()))?;
        if status != b"M" && status != b"A" {
            return fail(format!(
                "commit contains an unsupported change ({})",
                String::from_utf8_lossy(status)
            ));
        }
        changed.insert(utf8_path(path)?);
    }
    let expected: BTreeSet<String> = expected_paths.iter().cloned().collect();
    if changed != expected {
        return fail(format!(
            "commit paths {:?} differ from expected {:?}",
            changed, expected
        ));
    }
    for path in expected_paths {
        let want = expected_path_to_hash
            .get(path)
            .ok_or_else(|| AppError::ActionFailed(format!("no expected hash for {path}")))?;
        let got = blob_sha256(repo, hash, path)?;
        if &got != want {
            return fail(format!(
                "committed content of {path} differs from the ledger"
            ));
        }
    }
    Ok(())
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
            .args(["config", "user.name", "OnlyVibe Test"])
            .current_dir(&path)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@onlyvibe.local"])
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

    fn git_ok(repo: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn coding_enrollment_accepts_clean_and_rejects_dirty() {
        let (_tmp, repo) = init_repo();
        let info = inspect_coding_repository(&repo).unwrap();
        assert!(info.branch_ref.starts_with("refs/heads/"));
        assert_eq!(info.head.len(), 40);

        fs::write(repo.join("README.md"), "changed\n").unwrap();
        let err = inspect_coding_repository(&repo).unwrap_err();
        assert!(err.to_string().contains("not clean"), "{err}");

        git_ok(&repo, &["checkout", "--", "README.md"]);
        fs::write(repo.join("untracked.txt"), "x\n").unwrap();
        let err = inspect_coding_repository(&repo).unwrap_err();
        assert!(err.to_string().contains("not clean"), "{err}");
    }

    #[test]
    fn coding_enrollment_never_inits_and_rejects_detached_head() {
        let dir = tempdir().unwrap();
        assert!(inspect_coding_repository(dir.path()).is_err());
        assert!(!dir.path().join(".git").exists());

        let (_tmp, repo) = init_repo();
        let head = git_ok(&repo, &["rev-parse", "HEAD"]);
        git_ok(&repo, &["checkout", "--detach", &head]);
        let err = inspect_coding_repository(&repo).unwrap_err();
        assert!(err.to_string().contains("detached"), "{err}");
    }

    #[test]
    fn coding_enrollment_rejects_unborn_repo_and_active_operations() {
        let dir = tempdir().unwrap();
        git_ok(dir.path(), &["init"]);
        assert!(inspect_coding_repository(dir.path()).is_err());

        let (_tmp, repo) = init_repo();
        let merge_head = git_internal_path(&repo, "MERGE_HEAD").unwrap();
        let head = git_ok(&repo, &["rev-parse", "HEAD"]);
        fs::write(merge_head, format!("{head}\n")).unwrap();
        let err = inspect_coding_repository(&repo).unwrap_err();
        assert!(err.to_string().contains("merge"), "{err}");
    }

    #[test]
    fn source_commit_is_path_limited_and_verified() {
        let (_tmp, repo) = init_repo();
        fs::write(repo.join("a.rs"), "fn a() {}\n").unwrap();
        fs::write(repo.join("b.rs"), "fn b() {}\n").unwrap();
        git_ok(&repo, &["add", "."]);
        git_ok(&repo, &["commit", "-m", "add sources"]);
        let parent = head_commit(&repo).unwrap();

        // Two edits; only `a.rs` is owned. `b.rs` and a new file belong to someone else.
        fs::write(repo.join("a.rs"), "fn a() { 1 }\n").unwrap();
        fs::write(repo.join("b.rs"), "fn b() { user() }\n").unwrap();
        fs::write(repo.join("scratch.txt"), "mine\n").unwrap();

        let trailer = "OnlyVibe-Batch: 1111-2222";
        let hash =
            commit_owned_paths(&repo, "onlyvibe: test", trailer, &["a.rs".to_string()]).unwrap();
        let mut hashes = BTreeMap::new();
        hashes.insert("a.rs".to_string(), sha256_hex(b"fn a() { 1 }\n"));
        verify_source_commit(&repo, &hash, &parent, &["a.rs".to_string()], &hashes).unwrap();
        assert!(commit_message(&repo, &hash).unwrap().ends_with(trailer));

        // Other work is untouched and still uncommitted.
        assert_eq!(
            fs::read_to_string(repo.join("b.rs")).unwrap(),
            "fn b() { user() }\n"
        );
        let status = git_ok(&repo, &["status", "--porcelain"]);
        assert!(status.contains("b.rs") && status.contains("scratch.txt"));
        assert!(!status.contains("a.rs"));

        // Wrong expectations fail closed.
        assert!(
            verify_source_commit(&repo, &hash, &parent, &["b.rs".to_string()], &hashes).is_err()
        );
        assert!(verify_source_commit(
            &repo,
            &hash,
            "0".repeat(40).as_str(),
            &["a.rs".to_string()],
            &hashes
        )
        .is_err());
        let mut wrong = BTreeMap::new();
        wrong.insert("a.rs".to_string(), sha256_hex(b"other"));
        assert!(
            verify_source_commit(&repo, &hash, &parent, &["a.rs".to_string()], &wrong).is_err()
        );
    }

    #[test]
    fn source_commit_adds_new_files_but_never_deletes() {
        let (_tmp, repo) = init_repo();
        let parent = head_commit(&repo).unwrap();
        // Brackets must stay literal: as a glob, `[id].tsx` would also match `i.tsx`.
        let owned = ["README.md".to_string(), "[id].tsx".to_string()];
        for path in owned.iter().map(String::as_str).chain(["i.tsx"]) {
            fs::write(repo.join(path), "new\n").unwrap();
        }
        let hash =
            commit_owned_paths(&repo, "onlyvibe: test", "OnlyVibe-Batch: 1", &owned).unwrap();
        let hashes: BTreeMap<_, _> = owned
            .iter()
            .map(|p| (p.clone(), sha256_hex(b"new\n")))
            .collect();
        verify_source_commit(&repo, &hash, &parent, &owned, &hashes).unwrap();
        assert_eq!(git_ok(&repo, &["status", "--porcelain"]), "?? i.tsx");

        git_ok(&repo, &["rm", "-q", "README.md"]);
        git_ok(&repo, &["commit", "-m", "delete"]);
        let deletion = head_commit(&repo).unwrap();
        let err = verify_source_commit(&repo, &deletion, &hash, &owned[..1], &hashes).unwrap_err();
        assert!(err.to_string().contains("unsupported change"), "{err}");
    }

    #[test]
    fn status_parser_handles_untracked_and_renames() {
        let (_tmp, repo) = init_repo();
        fs::write(repo.join("new file.txt"), "x\n").unwrap();
        git_ok(&repo, &["mv", "README.md", "READ.md"]);
        let entries = status_entries(&repo).unwrap();
        assert!(entries
            .iter()
            .any(|e| e.path == "new file.txt" && e.x == '?'));
        assert!(entries
            .iter()
            .any(|e| e.path == "READ.md" && e.orig_path.as_deref() == Some("README.md")));
    }

    fn configure_identity(repo: &Path) {
        git_ok(repo, &["config", "user.name", "OnlyVibe Test"]);
        git_ok(repo, &["config", "user.email", "test@onlyvibe.local"]);
    }

    #[test]
    fn probe_ready_bootstrap_and_reject() {
        let (_tmp, repo) = init_repo();
        let ready = probe_coding_path(&repo).unwrap();
        assert_eq!(ready.status, "ready");

        let empty = tempdir().unwrap();
        let boot = probe_coding_path(empty.path()).unwrap();
        assert_eq!(boot.status, "bootstrap");

        let dirty_empty = tempdir().unwrap();
        fs::write(dirty_empty.path().join("notes.txt"), "x\n").unwrap();
        let rejected = probe_coding_path(dirty_empty.path()).unwrap();
        assert_eq!(rejected.status, "rejected");
        assert!(
            rejected.message.as_deref().unwrap_or("").contains("empty"),
            "{:?}",
            rejected.message
        );

        let unborn = tempdir().unwrap();
        git_ok(unborn.path(), &["init"]);
        let boot_unborn = probe_coding_path(unborn.path()).unwrap();
        assert_eq!(boot_unborn.status, "bootstrap");
    }

    #[test]
    fn bootstrap_unborn_writes_idea_and_commits() {
        let dir = tempdir().unwrap();
        git_ok(dir.path(), &["init"]);
        configure_identity(dir.path());
        let info = bootstrap_coding_repository(dir.path(), "Build a todo app").unwrap();
        assert!(info.branch_ref.starts_with("refs/heads/"));
        assert_eq!(
            fs::read_to_string(dir.path().join(BOOTSTRAP_IDEA_FILE)).unwrap(),
            "Build a todo app\n"
        );
        assert!(inspect_coding_repository(dir.path()).is_ok());
        assert_eq!(probe_coding_path(dir.path()).unwrap().status, "ready");
    }

    #[test]
    fn bootstrap_inits_when_needed_and_rejects_non_empty() {
        let dir = tempdir().unwrap();
        let git_config = dir.path().join("gitconfig");
        fs::write(
            &git_config,
            "[user]\n\tname = OnlyVibe Test\n\temail = test@onlyvibe.local\n",
        )
        .unwrap();
        let empty = dir.path().join("project");
        fs::create_dir(&empty).unwrap();
        let prev = std::env::var_os("GIT_CONFIG_GLOBAL");
        std::env::set_var("GIT_CONFIG_GLOBAL", &git_config);
        let result = bootstrap_coding_repository(&empty, "A notes app");
        match prev {
            Some(v) => std::env::set_var("GIT_CONFIG_GLOBAL", v),
            None => std::env::remove_var("GIT_CONFIG_GLOBAL"),
        }
        let info = result.unwrap();
        assert!(empty.join(".git").exists());
        assert!(info.head.len() >= 40);
        assert_eq!(
            fs::read_to_string(empty.join(BOOTSTRAP_IDEA_FILE)).unwrap(),
            "A notes app\n"
        );

        let cluttered = tempdir().unwrap();
        fs::write(cluttered.path().join("x.txt"), "nope\n").unwrap();
        let err = bootstrap_coding_repository(cluttered.path(), "Nope").unwrap_err();
        assert!(err.to_string().contains("empty"), "{err}");
    }

    #[test]
    fn enrollment_still_never_inits() {
        let dir = tempdir().unwrap();
        assert!(inspect_coding_repository(dir.path()).is_err());
        assert!(!dir.path().join(".git").exists());
    }
}
