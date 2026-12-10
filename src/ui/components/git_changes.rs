//! Git status snapshot and the git operations behind the project panel's
//! Changes section (stage, unstage, commit, push).
//!
//! Every function here shells out to `git` and blocks, so callers run them on
//! a background thread. Commands never read from the terminal: stdin is null,
//! credential prompts are disabled, and ssh runs in batch mode, so a missing
//! credential fails with an error instead of hanging the TUI.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_CHANGES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflict,
}

impl ChangeKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Untracked => "U",
            Self::Conflict => "!",
        }
    }

    fn from_xy(x: u8, y: u8) -> Self {
        match (x, y) {
            (b'?', _) => Self::Untracked,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Self::Conflict,
            (b'R', _) | (_, b'R') => Self::Renamed,
            (b'D', _) | (_, b'D') => Self::Deleted,
            (b'A', _) | (b'C', _) => Self::Added,
            _ => Self::Modified,
        }
    }
}

/// How much of a file's change is in the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageState {
    Unstaged,
    Partial,
    Staged,
}

impl StageState {
    pub fn checkbox(self) -> &'static str {
        match self {
            Self::Unstaged => "[ ]",
            Self::Partial => "[~]",
            Self::Staged => "[x]",
        }
    }

    fn from_xy(x: u8, y: u8) -> Self {
        let staged = !matches!(x, b'.' | b'?' | b' ');
        let unstaged = !matches!(y, b'.' | b' ') || x == b'?';
        match (staged, unstaged) {
            (true, false) => Self::Staged,
            (true, true) => Self::Partial,
            _ => Self::Unstaged,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    /// Path relative to the workspace root, with `/` separators.
    pub rel: String,
    /// Original path of a rename, relative to the workspace root.
    pub orig_rel: Option<String>,
    pub kind: ChangeKind,
    pub stage: StageState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitSnapshot {
    /// Branch name, or `None` when HEAD is detached.
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<ChangeRow>,
}

impl GitSnapshot {
    pub fn staged_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| c.stage != StageState::Unstaged)
            .count()
    }
}

/// One parsed entry of `git status --porcelain=v2 -z`, paths relative to the
/// repository top level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PorcelainEntry {
    pub path: String,
    pub orig_path: Option<String>,
    pub kind: ChangeKind,
    pub stage: StageState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Porcelain {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub entries: Vec<PorcelainEntry>,
}

/// Parses `git status --porcelain=v2 --branch -z`.
pub fn parse_porcelain_v2(output: &[u8]) -> Porcelain {
    let mut out = Porcelain::default();
    let mut fields = output.split(|b| *b == 0);
    while let Some(raw) = fields.next() {
        let line = String::from_utf8_lossy(raw);
        if let Some(header) = line.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.head" if value != "(detached)" => out.branch = Some(value.to_string()),
                "branch.upstream" => out.upstream = Some(value.to_string()),
                "branch.ab" => {
                    for part in value.split_whitespace() {
                        if let Some(n) = part.strip_prefix('+') {
                            out.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            out.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        // Field counts before the path: "1" has 8, "2" has 9, "u" has 10.
        let (tag, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let entry = match tag {
            "?" => Some(PorcelainEntry {
                path: rest.to_string(),
                orig_path: None,
                kind: ChangeKind::Untracked,
                stage: StageState::Unstaged,
            }),
            "1" | "2" | "u" => {
                let skip = match tag {
                    "1" => 7,
                    "2" => 8,
                    _ => 9,
                };
                let mut parts = rest.splitn(skip + 1, ' ');
                let xy = parts.next().unwrap_or("..").as_bytes().to_vec();
                let path = parts.nth(skip - 1).unwrap_or("").to_string();
                let (x, y) = (
                    xy.first().copied().unwrap_or(b'.'),
                    xy.get(1).copied().unwrap_or(b'.'),
                );
                let orig_path = if tag == "2" {
                    fields
                        .next()
                        .map(|f| String::from_utf8_lossy(f).into_owned())
                } else {
                    None
                };
                let kind = if tag == "u" {
                    ChangeKind::Conflict
                } else {
                    ChangeKind::from_xy(x, y)
                };
                Some(PorcelainEntry {
                    path,
                    orig_path,
                    kind,
                    stage: if tag == "u" {
                        StageState::Unstaged
                    } else {
                        StageState::from_xy(x, y)
                    },
                })
            }
            _ => None,
        };
        if let Some(entry) = entry.filter(|e| !e.path.is_empty()) {
            out.entries.push(entry);
        }
    }
    out
}

fn git(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(root)
        .args(["-c", "core.quotepath=off"])
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GCM_INTERACTIVE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    cmd
}

/// Runs git and returns stdout, or a readable error built from stderr.
fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = git(root)
        .args(args)
        .output()
        .map_err(|err| format!("could not run git: {err}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let message = [stderr.trim(), stdout.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("git failed")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    Err(message)
}

/// Snapshot for the workspace `root`, or `None` outside a git work tree.
/// Only changes inside `root` are listed, relative to `root`.
pub fn load_snapshot(root: &Path) -> Option<GitSnapshot> {
    let toplevel = run(root, &["rev-parse", "--show-toplevel"]).ok()?;
    let toplevel = PathBuf::from(String::from_utf8_lossy(&toplevel).trim());
    let status = run(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )
    .ok()?;
    // git reports real paths; compare against the canonical root so symlinked
    // workspaces (for example /tmp on macOS) still match.
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let toplevel = toplevel.canonicalize().unwrap_or(toplevel);
    let relative = |path: &str| -> Option<String> {
        let rel = toplevel.join(path);
        let rel = rel.strip_prefix(&root).ok()?;
        Some(rel.to_string_lossy().replace('\\', "/"))
    };
    let parsed = parse_porcelain_v2(&status);
    let mut changes: Vec<ChangeRow> = parsed
        .entries
        .into_iter()
        .filter_map(|entry| {
            Some(ChangeRow {
                rel: relative(&entry.path)?,
                orig_rel: entry.orig_path.as_deref().and_then(relative),
                kind: entry.kind,
                stage: entry.stage,
            })
        })
        .collect();
    changes.sort_by(|a, b| a.rel.cmp(&b.rel));
    changes.truncate(MAX_CHANGES);
    Some(GitSnapshot {
        branch: parsed.branch,
        upstream: parsed.upstream,
        ahead: parsed.ahead,
        behind: parsed.behind,
        changes,
    })
}

/// Staged changes prepared for an AI-written commit message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedDiff {
    /// `git diff --cached --stat` for every staged file.
    pub stat: String,
    /// Unified diff of the staged files, without sensitive files, truncated.
    pub diff: String,
    /// Staged sensitive files (for example `.env`) whose content was withheld.
    pub withheld: Vec<String>,
    pub truncated: bool,
}

/// Collects the staged diff to send to a model. Content of sensitive files is
/// never included; they are listed by name only. Fails when nothing is staged.
pub fn staged_diff_for_ai(root: &Path, max_bytes: usize) -> Result<StagedDiff, String> {
    let toplevel = run(root, &["rev-parse", "--show-toplevel"])?;
    let toplevel = PathBuf::from(String::from_utf8_lossy(&toplevel).trim());
    let names = run(&toplevel, &["diff", "--cached", "--name-only", "-z"])?;
    let names: Vec<String> = names
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect();
    if names.is_empty() {
        return Err("Nothing staged".to_string());
    }
    let (withheld, shareable): (Vec<String>, Vec<String>) = names
        .into_iter()
        .partition(|name| crate::tools::permission::is_sensitive_target(&toplevel.join(name)));

    let stat = run(&toplevel, &["diff", "--cached", "--stat", "--no-color"])
        .map(|out| String::from_utf8_lossy(&out).into_owned())?;
    let mut diff = String::new();
    if !shareable.is_empty() {
        let mut args = vec!["diff", "--cached", "--no-color", "--no-ext-diff", "--"];
        // `:(literal)` keeps names with glob characters from expanding.
        let specs: Vec<String> = shareable.iter().map(|n| format!(":(literal){n}")).collect();
        args.extend(specs.iter().map(String::as_str));
        diff = String::from_utf8_lossy(&run(&toplevel, &args)?).into_owned();
    }
    let truncated = diff.len() > max_bytes;
    if truncated {
        let mut cut = max_bytes;
        while !diff.is_char_boundary(cut) {
            cut -= 1;
        }
        diff.truncate(cut);
    }
    Ok(StagedDiff {
        stat,
        diff,
        withheld,
        truncated,
    })
}

/// A git operation started from the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitOp {
    /// Stage these workspace-relative paths (`git add -A`).
    Stage(Vec<String>),
    /// Unstage these workspace-relative paths.
    Unstage(Vec<String>),
    Commit(String),
    Push,
    /// `git fetch --prune`.
    Fetch,
    /// `git pull --ff-only` (never creates a merge commit).
    Pull,
    /// Throw away every change to this file (staged and unstaged).
    Discard(ChangeRow),
}

impl GitOp {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Stage(_) => "Staging…",
            Self::Unstage(_) => "Unstaging…",
            Self::Commit(_) => "Committing…",
            Self::Push => "Pushing…",
            Self::Fetch => "Fetching…",
            Self::Pull => "Pulling…",
            Self::Discard(_) => "Discarding…",
        }
    }

    /// Short name for error toasts.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Stage(_) => "Stage",
            Self::Unstage(_) => "Unstage",
            Self::Commit(_) => "Commit",
            Self::Push => "Push",
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Discard(_) => "Discard",
        }
    }

    /// Whether the result is worth a toast (staging is visible in the list).
    pub fn reports(&self) -> bool {
        !matches!(self, Self::Stage(_) | Self::Unstage(_))
    }
}

/// Runs `op` in `root`. `Ok` carries a short success message.
pub fn run_op(root: &Path, op: &GitOp) -> Result<String, String> {
    match op {
        GitOp::Stage(paths) => {
            let mut args = vec!["add", "-A", "--"];
            args.extend(paths.iter().map(String::as_str));
            run(root, &args).map(|_| String::new())
        }
        GitOp::Unstage(paths) => {
            let mut args = vec!["restore", "--staged", "--"];
            args.extend(paths.iter().map(String::as_str));
            run(root, &args).map(|_| String::new()).or_else(|_| {
                // Before the first commit there is no HEAD to restore from.
                let mut args = vec!["rm", "--cached", "-r", "-q", "--"];
                args.extend(paths.iter().map(String::as_str));
                run(root, &args).map(|_| String::new())
            })
        }
        GitOp::Commit(message) => {
            run(root, &["commit", "-q", "-m", message])?;
            let head = run(root, &["log", "-1", "--format=%h %s"])
                .map(|out| String::from_utf8_lossy(&out).trim().to_string())
                .unwrap_or_default();
            Ok(format!("Committed {head}"))
        }
        GitOp::Push => push(root),
        GitOp::Fetch => {
            run(root, &["fetch", "--prune", "--quiet"])?;
            Ok("Fetched".to_string())
        }
        GitOp::Pull => {
            run(root, &["pull", "--ff-only", "--quiet"])?;
            Ok("Pulled (fast-forward)".to_string())
        }
        GitOp::Discard(change) => {
            discard(root, change)?;
            Ok(format!("Discarded {}", change.rel))
        }
    }
}

/// `:(literal)` keeps names with glob characters from expanding.
fn literal(path: &str) -> String {
    format!(":(literal){path}")
}

/// Restores a file to `HEAD`: untracked files are deleted, new files are
/// removed, renames are undone, everything else is checked out again.
fn discard(root: &Path, change: &ChangeRow) -> Result<(), String> {
    let rel = literal(&change.rel);
    match change.kind {
        ChangeKind::Untracked => run(root, &["clean", "-f", "-q", "--", &rel]).map(drop),
        ChangeKind::Added => run(root, &["rm", "-f", "-q", "--", &rel]).map(drop),
        ChangeKind::Renamed => {
            run(root, &["rm", "-f", "-q", "--", &rel])?;
            if let Some(orig) = &change.orig_rel {
                run(root, &["checkout", "HEAD", "--", &literal(orig)])?;
            }
            Ok(())
        }
        ChangeKind::Modified | ChangeKind::Deleted | ChangeKind::Conflict => {
            run(root, &["checkout", "HEAD", "--", &rel]).map(drop)
        }
    }
}

/// Unified diff of one changed file against `HEAD` (staged and unstaged
/// together); untracked files show as fully added. Truncated to `max_bytes`.
pub fn file_diff(root: &Path, change: &ChangeRow, max_bytes: usize) -> Result<String, String> {
    let base = ["--no-color", "--no-ext-diff"];
    let rel = literal(&change.rel);
    let out = if change.kind == ChangeKind::Untracked {
        // `--no-index` exits 1 when the files differ, which they always do.
        let output = git(root)
            .arg("diff")
            .args(base)
            .args(["--no-index", "--", "/dev/null", &change.rel])
            .output()
            .map_err(|err| format!("could not run git: {err}"))?;
        if output.status.code() == Some(1) || output.status.success() {
            output.stdout
        } else {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
    } else {
        let mut paths = vec![rel];
        paths.extend(change.orig_rel.as_deref().map(literal));
        let mut args: Vec<&str> = vec!["diff"];
        args.extend(base);
        args.extend(["-M", "HEAD", "--"]);
        args.extend(paths.iter().map(String::as_str));
        match run(root, &args) {
            Ok(out) => out,
            Err(_) => {
                // Before the first commit there is no HEAD: index + worktree.
                let mut staged: Vec<&str> = vec!["diff", "--cached"];
                staged.extend(base);
                staged.push("--");
                staged.extend(paths.iter().map(String::as_str));
                let mut out = run(root, &staged)?;
                let mut unstaged: Vec<&str> = vec!["diff"];
                unstaged.extend(base);
                unstaged.push("--");
                unstaged.extend(paths.iter().map(String::as_str));
                out.extend(run(root, &unstaged)?);
                out
            }
        }
    };
    let mut text = String::from_utf8_lossy(&out).into_owned();
    if text.len() > max_bytes {
        let mut cut = max_bytes;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… (diff truncated)");
    }
    Ok(text)
}

fn push(root: &Path) -> Result<String, String> {
    let upstream = run(
        root,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )
    .ok()
    .map(|out| String::from_utf8_lossy(&out).trim().to_string())
    .filter(|s| !s.is_empty());
    if let Some(upstream) = upstream {
        run(root, &["push", "--quiet"])?;
        return Ok(format!("Pushed to {upstream}"));
    }
    // No upstream yet: publish the branch to `origin` (or the only remote).
    let remotes = run(root, &["remote"])
        .map(|out| String::from_utf8_lossy(&out).into_owned())
        .unwrap_or_default();
    let remotes: Vec<&str> = remotes.lines().map(str::trim).collect();
    let remote = if remotes.contains(&"origin") {
        "origin"
    } else if remotes.len() == 1 {
        remotes[0]
    } else if remotes.is_empty() {
        return Err("No git remote configured".to_string());
    } else {
        return Err("Branch has no upstream and there is no `origin` remote".to_string());
    };
    run(root, &["push", "--quiet", "-u", remote, "HEAD"])?;
    Ok(format!("Published branch to {remote}"))
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::Path;

    pub fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.email=t@example.com",
                "-c",
                "user.name=t",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Repo with a modified, an untracked, a deleted, and a staged rename.
    pub fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "a").unwrap();
        std::fs::write(root.join("gone.txt"), "a").unwrap();
        std::fs::write(root.join("old.txt"), "a").unwrap();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.email", "t@example.com"]);
        git(root, &["config", "user.name", "t"]);
        git(root, &["config", "commit.gpgsign", "false"]);
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "init"]);
        std::fs::write(root.join("src/main.rs"), "b").unwrap();
        std::fs::write(root.join("src/new file.rs"), "n").unwrap();
        std::fs::remove_file(root.join("gone.txt")).unwrap();
        git(root, &["mv", "old.txt", "renamed.txt"]);
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{git, repo};
    use super::*;

    fn summary(snapshot: &GitSnapshot) -> Vec<(String, ChangeKind, StageState)> {
        snapshot
            .changes
            .iter()
            .map(|c| (c.rel.clone(), c.kind, c.stage))
            .collect()
    }

    #[test]
    fn parses_porcelain_v2_headers_entries_and_renames() {
        let out = b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 aaa bbb src/a b.rs\0\
2 R. N... 100644 100644 100644 aaa bbb R100 new.txt\0old.txt\0\
u UU N... 100644 100644 100644 100644 aaa bbb ccc both.rs\0\
? untracked.rs\0\
1 M. N... 100644 100644 100644 aaa bbb staged.rs\0\
1 MM N... 100644 100644 100644 aaa bbb partial.rs\0";
        let parsed = parse_porcelain_v2(out);
        assert_eq!(parsed.branch.as_deref(), Some("main"));
        assert_eq!(parsed.upstream.as_deref(), Some("origin/main"));
        assert_eq!((parsed.ahead, parsed.behind), (2, 1));
        let got: Vec<(&str, Option<&str>, ChangeKind, StageState)> = parsed
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.orig_path.as_deref(), e.kind, e.stage))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "src/a b.rs",
                    None,
                    ChangeKind::Modified,
                    StageState::Unstaged
                ),
                (
                    "new.txt",
                    Some("old.txt"),
                    ChangeKind::Renamed,
                    StageState::Staged
                ),
                ("both.rs", None, ChangeKind::Conflict, StageState::Unstaged),
                (
                    "untracked.rs",
                    None,
                    ChangeKind::Untracked,
                    StageState::Unstaged
                ),
                ("staged.rs", None, ChangeKind::Modified, StageState::Staged),
                (
                    "partial.rs",
                    None,
                    ChangeKind::Modified,
                    StageState::Partial
                ),
            ]
        );
    }

    #[test]
    fn staged_diff_withholds_sensitive_files_and_truncates() {
        let dir = repo();
        let root = dir.path();
        assert_eq!(
            staged_diff_for_ai(&root.join("src"), 10_000).map(|d| d.withheld),
            Ok(vec![]),
            "the staged rename counts as staged"
        );
        std::fs::write(root.join(".env"), "API_KEY=super-secret-value").unwrap();
        run_op(
            root,
            &GitOp::Stage(vec!["src/main.rs".into(), ".env".into()]),
        )
        .unwrap();

        let staged = staged_diff_for_ai(root, 10_000).unwrap();
        assert_eq!(staged.withheld, [".env"]);
        assert!(!staged.diff.contains("super-secret-value"));
        assert!(staged.diff.contains("src/main.rs"));
        assert!(
            staged.stat.contains(".env"),
            "names stay visible in the stat"
        );
        assert!(!staged.truncated);

        let short = staged_diff_for_ai(root, 20).unwrap();
        assert!(short.truncated);
        assert!(short.diff.len() <= 20);
    }

    #[test]
    fn staged_diff_requires_staged_changes() {
        let dir = repo();
        run_op(dir.path(), &GitOp::Unstage(vec![".".into()])).unwrap();
        assert_eq!(
            staged_diff_for_ai(dir.path(), 1000).unwrap_err(),
            "Nothing staged"
        );
    }

    #[test]
    fn detached_head_has_no_branch() {
        let parsed = parse_porcelain_v2(b"# branch.oid abc\0# branch.head (detached)\0");
        assert_eq!(parsed.branch, None);
    }

    #[test]
    fn snapshot_lists_changes_relative_to_workspace() {
        let dir = repo();
        let snapshot = load_snapshot(dir.path()).unwrap();
        assert_eq!(snapshot.branch.as_deref(), Some("main"));
        assert_eq!(snapshot.upstream, None);
        assert_eq!(
            summary(&snapshot),
            [
                ("gone.txt".into(), ChangeKind::Deleted, StageState::Unstaged),
                (
                    "renamed.txt".into(),
                    ChangeKind::Renamed,
                    StageState::Staged
                ),
                (
                    "src/main.rs".into(),
                    ChangeKind::Modified,
                    StageState::Unstaged
                ),
                (
                    "src/new file.rs".into(),
                    ChangeKind::Untracked,
                    StageState::Unstaged
                ),
            ]
        );
        let sub = load_snapshot(&dir.path().join("src")).unwrap();
        let rels: Vec<&str> = sub.changes.iter().map(|c| c.rel.as_str()).collect();
        assert_eq!(rels, ["main.rs", "new file.rs"]);
    }

    #[test]
    fn non_git_dir_has_no_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_snapshot(dir.path()), None);
    }

    #[test]
    fn stage_unstage_and_commit_round_trip() {
        let dir = repo();
        let root = dir.path();
        run_op(root, &GitOp::Stage(vec!["src/new file.rs".into()])).unwrap();
        let staged = load_snapshot(root).unwrap();
        let new_file = staged
            .changes
            .iter()
            .find(|c| c.rel == "src/new file.rs")
            .unwrap();
        assert_eq!(
            (new_file.kind, new_file.stage),
            (ChangeKind::Added, StageState::Staged)
        );

        run_op(root, &GitOp::Unstage(vec!["src/new file.rs".into()])).unwrap();
        let unstaged = load_snapshot(root).unwrap();
        assert!(unstaged
            .changes
            .iter()
            .any(|c| c.rel == "src/new file.rs" && c.stage == StageState::Unstaged));

        // Commit only what is staged (the rename).
        let message = run_op(root, &GitOp::Commit("rename old".into())).unwrap();
        assert!(message.contains("rename old"), "{message}");
        let after = load_snapshot(root).unwrap();
        assert!(after.changes.iter().all(|c| c.rel != "renamed.txt"));
        assert!(after.changes.iter().any(|c| c.rel == "src/main.rs"));
    }

    #[test]
    fn commit_without_staged_changes_reports_git_error() {
        let dir = repo();
        let root = dir.path();
        run_op(root, &GitOp::Unstage(vec![".".into()])).unwrap();
        let err = run_op(root, &GitOp::Commit("nothing".into())).unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn unstage_works_before_the_first_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        std::fs::write(root.join("a.txt"), "a").unwrap();
        run_op(root, &GitOp::Stage(vec!["a.txt".into()])).unwrap();
        assert_eq!(load_snapshot(root).unwrap().staged_count(), 1);
        run_op(root, &GitOp::Unstage(vec!["a.txt".into()])).unwrap();
        assert_eq!(load_snapshot(root).unwrap().staged_count(), 0);
    }

    #[test]
    fn push_publishes_branch_then_pushes_to_upstream() {
        let remote = tempfile::tempdir().unwrap();
        git(remote.path(), &["init", "-q", "--bare"]);
        let dir = repo();
        let root = dir.path();
        assert_eq!(
            run_op(root, &GitOp::Push).unwrap_err(),
            "No git remote configured"
        );
        git(
            root,
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        assert_eq!(
            run_op(root, &GitOp::Push).unwrap(),
            "Published branch to origin"
        );
        let snapshot = load_snapshot(root).unwrap();
        assert_eq!(snapshot.upstream.as_deref(), Some("origin/main"));
        assert_eq!(snapshot.ahead, 0);

        run_op(root, &GitOp::Commit("second".into())).unwrap();
        assert_eq!(load_snapshot(root).unwrap().ahead, 1);
        assert_eq!(run_op(root, &GitOp::Push).unwrap(), "Pushed to origin/main");
        assert_eq!(load_snapshot(root).unwrap().ahead, 0);
    }
}
