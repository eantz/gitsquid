//! Repository Service: open/validate repositories and read their state.
//! All functions here are read-only.

use std::path::{Path, PathBuf};

use super::exec::{ErrorKind, GitError, GitRunner, RunOpts};
use super::model::*;
use super::parse;

/// Validate `path` and describe the repository it belongs to.
pub fn open(runner: &GitRunner, path: &Path) -> Result<RepoInfo, GitError> {
    if !path.exists() {
        return Err(GitError { kind: ErrorKind::NotARepository, code: None, message: format!("{} does not exist", path.display()), stdout: String::new() });
    }
    let name_hint = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let out = runner.run(path, &name_hint, &["rev-parse", "--absolute-git-dir", "--is-bare-repository"], &RunOpts::query())?;
    let text = out.text();
    let mut lines = text.lines();
    let git_dir = PathBuf::from(lines.next().unwrap_or_default().trim());
    let is_bare = lines.next().map(|l| l.trim() == "true").unwrap_or(false);
    let root = if is_bare {
        git_dir.clone()
    } else {
        let top = runner.run(path, &name_hint, &["rev-parse", "--show-toplevel"], &RunOpts::query())?;
        PathBuf::from(top.text().trim())
    };
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().trim_end_matches(".git").to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| root.to_string_lossy().into_owned());
    Ok(RepoInfo { root, git_dir, is_bare, name })
}

pub fn q(runner: &GitRunner, info: &RepoInfo, args: &[&str]) -> Result<String, GitError> {
    runner.run(&info.root, &info.name, args, &RunOpts::query()).map(|o| o.text())
}

pub fn detect_operation(git_dir: &Path) -> (RepoOperation, String) {
    let read = |f: &str| std::fs::read_to_string(git_dir.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
    if git_dir.join("rebase-merge").is_dir() || git_dir.join("rebase-apply").is_dir() {
        let dir = if git_dir.join("rebase-merge").is_dir() { "rebase-merge" } else { "rebase-apply" };
        let head = read(&format!("{dir}/head-name"));
        let onto = read(&format!("{dir}/onto"));
        let msgnum = read(&format!("{dir}/msgnum"));
        let end = read(&format!("{dir}/end"));
        let mut detail = head.trim_start_matches("refs/heads/").to_string();
        if !onto.is_empty() {
            detail.push_str(&format!(" onto {}", &onto[..onto.len().min(7)]));
        }
        if !msgnum.is_empty() && !end.is_empty() {
            detail.push_str(&format!(" (step {msgnum}/{end})"));
        }
        return (RepoOperation::Rebase, detail);
    }
    if git_dir.join("MERGE_HEAD").exists() {
        let msg = read("MERGE_MSG");
        return (RepoOperation::Merge, msg.lines().next().unwrap_or_default().to_string());
    }
    if git_dir.join("CHERRY_PICK_HEAD").exists() {
        let h = read("CHERRY_PICK_HEAD");
        return (RepoOperation::CherryPick, h[..h.len().min(7)].to_string());
    }
    if git_dir.join("REVERT_HEAD").exists() {
        let h = read("REVERT_HEAD");
        return (RepoOperation::Revert, h[..h.len().min(7)].to_string());
    }
    if git_dir.join("BISECT_LOG").exists() {
        return (RepoOperation::Bisect, String::new());
    }
    (RepoOperation::None, String::new())
}

pub fn snapshot(runner: &GitRunner, info: &RepoInfo) -> Result<Snapshot, GitError> {
    let refs = parse::parse_refs(&q(runner, info, &["for-each-ref", parse::REF_FORMAT, "refs/heads", "refs/remotes", "refs/tags"])?);
    let head_branch = q(runner, info, &["symbolic-ref", "-q", "--short", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let head_sha = q(runner, info, &["rev-parse", "-q", "--verify", "HEAD^{commit}"]).ok().map(|s| s.trim().to_string()).filter(|s| s.len() >= 40);
    let status = if info.is_bare {
        WorkStatus::default()
    } else {
        let out = runner.run(&info.root, &info.name, &["status", "--porcelain=v2", "-z", "--branch", "--untracked-files=all"], &RunOpts::query())?;
        parse::parse_status_v2(&out.stdout)
    };
    let stashes = if info.is_bare { Vec::new() } else { q(runner, info, &["stash", "list", parse::STASH_FORMAT]).map(|t| parse::parse_stashes(&t)).unwrap_or_default() };
    let remotes = parse::parse_remotes(&q(runner, info, &["remote", "-v"]).unwrap_or_default());
    let worktrees = q(runner, info, &["worktree", "list", "--porcelain"]).map(|t| parse::parse_worktrees(&t)).unwrap_or_default();
    let submodules = if !info.is_bare && info.root.join(".gitmodules").exists() {
        q(runner, info, &["submodule", "status"]).map(|t| parse::parse_submodules(&t)).unwrap_or_default()
    } else {
        Vec::new()
    };
    let (operation, operation_detail) = detect_operation(&info.git_dir);
    Ok(Snapshot { refs, head_branch, head_sha, status, stashes, remotes, worktrees, submodules, operation, operation_detail })
}

/// Load up to `max` commits of the full history (all branches, remotes,
/// tags and HEAD; stashes excluded), children always before parents.
pub fn history(runner: &GitRunner, info: &RepoInfo, skip: usize, max: usize) -> Result<Vec<Commit>, GitError> {
    history_page(runner, info, skip, max).map(|(c, _)| c)
}

/// One page of history plus whether more exists. Like GitKraken's commit
/// loader (`maxCount = N + 1`), one extra commit is requested to find out.
pub fn history_page(runner: &GitRunner, info: &RepoInfo, skip: usize, max: usize) -> Result<(Vec<Commit>, bool), GitError> {
    let mut list = history_raw(runner, info, skip, max.saturating_add(1))?;
    let more = list.len() > max;
    list.truncate(max);
    Ok((list, more))
}

fn history_raw(runner: &GitRunner, info: &RepoInfo, skip: usize, max: usize) -> Result<Vec<Commit>, GitError> {
    let n = format!("--max-count={max}");
    let s = format!("--skip={skip}");
    let mut args = vec!["log", "--date-order", parse::LOG_FORMAT, "--no-color", "--no-show-signature", n.as_str()];
    if skip > 0 {
        args.push(s.as_str());
    }
    args.extend(["--exclude=refs/stash", "--all"]);
    match runner.run(&info.root, &info.name, &args, &RunOpts::query()) {
        Ok(out) => Ok(parse::parse_log(&out.text())),
        // A brand-new repository has no commits yet.
        Err(e) if e.message.contains("does not have any commits") || e.message.contains("bad default revision") => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn commit_details(runner: &GitRunner, info: &RepoInfo, sha: &str) -> Result<CommitDetails, GitError> {
    let text = q(runner, info, &["show", "-s", "--no-color", "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ce%x1f%ct%x1f%B", sha])?;
    let f: Vec<&str> = text.splitn(9, '\u{1f}').collect();
    if f.len() < 9 {
        return Err(GitError::other(format!("unexpected output for commit {sha}")));
    }
    let parents: Vec<String> = f[1].split_whitespace().map(str::to_string).collect();
    let files_out = if let Some(p) = parents.first() {
        runner.run(&info.root, &info.name, &["diff-tree", "-r", "-z", "--name-status", "-M", "--no-color", p.as_str(), sha], &RunOpts::query())?
    } else {
        runner.run(&info.root, &info.name, &["diff-tree", "-r", "-z", "--name-status", "--root", "--no-commit-id", "--no-color", sha], &RunOpts::query())?
    };
    Ok(CommitDetails {
        sha: f[0].trim().to_string(),
        parents,
        author: f[2].to_string(),
        email: f[3].to_string(),
        time: f[4].trim().parse().unwrap_or(0),
        committer: f[5].to_string(),
        committer_email: f[6].to_string(),
        commit_time: f[7].trim().parse().unwrap_or(0),
        message: f[8].trim_end().to_string(),
        files: parse::parse_name_status_z(&files_out.stdout),
    })
}

/// Diff of one file in a commit against its first parent.
pub fn commit_file_diff(runner: &GitRunner, info: &RepoInfo, sha: &str, parent: Option<&str>, file: &FileChange) -> Result<String, GitError> {
    let mut args: Vec<String> = vec!["diff".into(), "--no-color".into(), "-M".into()];
    match parent {
        Some(p) => {
            args.push(p.to_string());
            args.push(sha.to_string());
        }
        None => {
            // Root commit: compare with the empty tree.
            args.push("4b825dc642cb6eb9a060e54bf8d69288fbee4904".into());
            args.push(sha.to_string());
        }
    }
    args.push("--".into());
    if let Some(o) = &file.orig_path {
        args.push(o.clone());
    }
    args.push(file.path.clone());
    runner.run(&info.root, &info.name, &args, &RunOpts::query()).map(|o| o.text())
}

/// Diff of a working-directory file: staged (index vs HEAD), unstaged
/// (worktree vs index) or untracked (whole file as added).
pub fn work_file_diff(runner: &GitRunner, info: &RepoInfo, file: &FileChange, staged: bool) -> Result<String, GitError> {
    work_file_diff_labeled(runner, info, file, staged).map(|d| d.text)
}

/// A diff plus a short description of the file's situation for the viewer
/// header ("New File — No Previous Version", "Deleted File", ...).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffOutput {
    pub text: String,
    pub label: Option<String>,
}

impl DiffOutput {
    pub fn is_binary(&self) -> bool {
        self.text.lines().any(|l| l.starts_with("Binary files ") && l.ends_with(" differ"))
    }
}

/// Current porcelain status letters (X, Y) of one path, read fresh so a diff
/// never relies on a stale snapshot. `??` = untracked, None = unchanged.
pub fn path_status(runner: &GitRunner, info: &RepoInfo, path: &str, orig: Option<&str>) -> Result<Option<(char, char)>, GitError> {
    // A rename is only detected when both names are in the pathspec.
    let mut args = vec!["status", "--porcelain=v1", "-z", "--untracked-files=all", "--", path];
    if let Some(o) = orig {
        args.push(o);
    }
    let out = runner.run(&info.root, &info.name, &args, &RunOpts::query())?;
    let text = out.text();
    let rec = text.split('\0').next().unwrap_or("");
    let mut chars = rec.chars();
    Ok(match (chars.next(), chars.next()) {
        (Some(x), Some(y)) if rec.len() > 3 => Some((x, y)),
        _ => None,
    })
}

/// Diff of a working-directory file, chosen from its current status:
/// untracked files are shown whole as new (`git diff --no-index`, whose exit
/// code 1 means "differences found"), tracked files use `git diff`
/// (`--cached` for the staged side).
pub fn work_file_diff_labeled(runner: &GitRunner, info: &RepoInfo, file: &FileChange, staged: bool) -> Result<DiffOutput, GitError> {
    let status = path_status(runner, info, &file.path, file.orig_path.as_deref())?;
    let untracked = matches!(status, Some(('?', '?'))) || (status.is_none() && file.kind == ChangeKind::Untracked && info.root.join(&file.path).exists());
    if untracked && !staged {
        let opts = RunOpts {
            expected_exits: vec![(1, "Diff generated — new file (exit code 1)")],
            ..RunOpts::query()
        };
        let args = ["diff", "--no-color", "--no-index", "--", "/dev/null", file.path.as_str()];
        let out = runner.run(&info.root, &info.name, &args, &opts)?;
        let text = out.text();
        let binary = text.lines().any(|l| l.starts_with("Binary files "));
        let has_content = text.lines().any(|l| l.starts_with("@@"));
        let label = if !binary && !has_content { "New File — No Previous Version (empty file)" } else { "New File — No Previous Version" };
        return Ok(DiffOutput { text, label: Some(label.to_string()) });
    }
    let mut args: Vec<&str> = vec!["diff", "--no-color", "-M"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    if let (true, Some(o)) = (staged, file.orig_path.as_deref()) {
        args.push(o);
    }
    args.push(file.path.as_str());
    let text = runner.run(&info.root, &info.name, &args, &RunOpts::query())?.text();
    let (x, y) = status.unwrap_or((' ', ' '));
    let letter = if staged { x } else { y };
    let label = match letter {
        'A' => Some("New File — No Previous Version (staged)".to_string()),
        'D' => Some("Deleted File".to_string()),
        'R' => Some(format!("Renamed from {}", file.orig_path.clone().unwrap_or_default())),
        _ if text.trim().is_empty() => Some("No changes on this side".to_string()),
        _ => None,
    };
    Ok(DiffOutput { text, label })
}

/// Viewer label for a file inside a commit.
pub fn commit_file_label(file: &FileChange) -> Option<String> {
    match file.kind {
        ChangeKind::Added => Some("New File — No Previous Version".into()),
        ChangeKind::Deleted => Some("Deleted File".into()),
        ChangeKind::Renamed => Some(format!("Renamed from {}", file.orig_path.clone().unwrap_or_default())),
        _ => None,
    }
}

/// Conflict diff (combined) for a conflicted path.
pub fn conflict_diff(runner: &GitRunner, info: &RepoInfo, path: &str) -> Result<String, GitError> {
    runner.run(&info.root, &info.name, &["diff", "--no-color", "--", path], &RunOpts::query()).map(|o| o.text())
}

pub fn config_get(runner: &GitRunner, info: &RepoInfo, key: &str) -> Option<String> {
    q(runner, info, &["config", "--get", key]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Which of `paths` (relative to the work tree) git does NOT ignore.
/// GitKraken filters watcher events through the repository's ignore rules.
pub fn not_ignored(runner: &GitRunner, info: &RepoInfo, paths: &[String]) -> Vec<String> {
    if paths.is_empty() || info.is_bare {
        return Vec::new();
    }
    let mut input = Vec::new();
    for p in paths {
        input.extend_from_slice(p.as_bytes());
        input.push(0);
    }
    let opts = RunOpts { stdin: Some(input), ..RunOpts::query() };
    // Exit status 1 just means "nothing is ignored".
    let ignored: std::collections::HashSet<String> = match runner.run(&info.root, &info.name, &["check-ignore", "--stdin", "-z", "--no-index"], &opts) {
        Ok(o) => o.text().split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect(),
        Err(_) => std::collections::HashSet::new(),
    };
    paths.iter().filter(|p| !ignored.contains(*p)).cloned().collect()
}

/// A one-line overview of a repository for the Workspace list.
#[derive(Clone, Debug, Default)]
pub struct RepoSummary {
    pub name: String,
    pub root: PathBuf,
    pub branch: Option<String>,
    pub head_short: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub has_upstream: bool,
    pub changes: usize,
    pub conflicts: usize,
    pub operation: RepoOperation,
    pub last_time: i64,
    pub last_author: String,
    pub last_email: String,
    pub last_subject: String,
    /// "GitHub", "GitLab", "Bitbucket", "Remote" or "Local".
    pub host: String,
}

pub fn summary(runner: &GitRunner, path: &Path) -> Result<RepoSummary, GitError> {
    let info = open(runner, path)?;
    let mut s = RepoSummary { name: info.name.clone(), root: info.root.clone(), ..Default::default() };
    if !info.is_bare {
        let out = runner.run(&info.root, &info.name, &["status", "--porcelain=v2", "-z", "--branch"], &RunOpts::query())?;
        let st = parse::parse_status_v2(&out.stdout);
        s.branch = st.branch_head.clone();
        s.head_short = st.head_oid.as_ref().map(|h| h[..h.len().min(7)].to_string());
        s.ahead = st.ahead;
        s.behind = st.behind;
        s.has_upstream = st.upstream.is_some();
        s.changes = st.staged.len() + st.unstaged.len();
        s.conflicts = st.conflicted.len();
    }
    s.operation = detect_operation(&info.git_dir).0;
    if let Ok(t) = q(runner, &info, &["log", "-1", "--no-color", "--format=%ct%x1f%an%x1f%ae%x1f%s"]) {
        let f: Vec<&str> = t.trim_end().splitn(4, '\u{1f}').collect();
        if f.len() == 4 {
            s.last_time = f[0].parse().unwrap_or(0);
            s.last_author = f[1].to_string();
            s.last_email = f[2].to_string();
            s.last_subject = f[3].to_string();
        }
    }
    let remotes = parse::parse_remotes(&q(runner, &info, &["remote", "-v"]).unwrap_or_default());
    s.host = match remotes.first().map(|r| r.fetch_url.to_lowercase()) {
        None => "Local".into(),
        Some(u) if u.contains("github") => "GitHub".into(),
        Some(u) if u.contains("gitlab") => "GitLab".into(),
        Some(u) if u.contains("bitbucket") => "Bitbucket".into(),
        Some(_) => "Remote".into(),
    };
    Ok(s)
}

/// One Git setting as Git resolves it (all scopes, includes and
/// conditional includes) and the repository-local value, if any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigValue {
    /// The value Git will use.
    pub effective: Option<String>,
    /// Scope it comes from: local, worktree, global, system or command.
    pub scope: Option<String>,
    /// File it was read from (e.g. `file:.git/config`, `file:/Users/x/.gitconfig`).
    pub origin: Option<String>,
    /// Value set in this repository's own config (`git config --local`).
    pub local: Option<String>,
}

impl ConfigValue {
    pub fn is_local(&self) -> bool {
        self.scope.as_deref() == Some("local") || self.scope.as_deref() == Some("worktree")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: ConfigValue,
    pub email: ConfigValue,
}

/// `git config --show-scope --show-origin --get <key>` (effective value) and
/// `git config --local --get <key>`. Exit code 1 from `--get` means "not
/// set", which is expected here and not logged as a failure.
pub fn config_value(runner: &GitRunner, info: &RepoInfo, key: &str) -> ConfigValue {
    let opts = RunOpts { expected_exits: vec![(1, "Not set")], ..RunOpts::query() };
    let mut v = ConfigValue::default();
    if let Ok(out) = runner.run(&info.root, &info.name, &["config", "--show-scope", "--show-origin", "--get", key], &opts) {
        let text = out.text();
        let line = text.lines().last().unwrap_or("");
        let mut f = line.splitn(3, '\t');
        if let (Some(scope), Some(origin), Some(value)) = (f.next(), f.next(), f.next()) {
            v.scope = Some(scope.to_string());
            v.origin = Some(origin.to_string());
            v.effective = Some(value.to_string());
        }
    }
    if let Ok(out) = runner.run(&info.root, &info.name, &["config", "--local", "--get", key], &opts) {
        let t = out.text().trim_end_matches('\n').to_string();
        if out.code == Some(0) {
            v.local = Some(t);
        }
    }
    v
}

pub fn identity(runner: &GitRunner, info: &RepoInfo) -> Identity {
    Identity { name: config_value(runner, info, "user.name"), email: config_value(runner, info, "user.email") }
}

/// Branches the remote currently has (`git ls-remote --heads <remote>`).
/// Talks to the server, so run it in the background.
pub fn remote_heads(runner: &GitRunner, info: &RepoInfo, remote: &str) -> Result<Vec<String>, GitError> {
    let out = runner.run(&info.root, &info.name, &["ls-remote", "--heads", remote], &RunOpts { query: true, quiet_output: true, ..RunOpts::default() })?;
    let mut heads: Vec<String> = out
        .text()
        .lines()
        .filter_map(|l| l.split('\t').nth(1))
        .filter_map(|r| r.strip_prefix("refs/heads/"))
        .map(str::to_string)
        .collect();
    heads.sort();
    Ok(heads)
}

/// Where a stashed file's content lives inside the stash commits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StashPart {
    /// Tracked change (stash commit vs its base); `staged` if the index part has it too.
    Tracked { staged: bool },
    /// Untracked file stored in the stash's third parent.
    Untracked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashFile {
    pub file: FileChange,
    pub part: StashPart,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashDetails {
    pub sha: String,
    /// The commit the stash was made on (first parent).
    pub base: String,
    /// Index state (second parent).
    pub index: Option<String>,
    /// Untracked files commit (third parent), when stashed with -u.
    pub untracked: Option<String>,
    pub message: String,
    /// Branch named in the stash message ("WIP on main: …" / "On main: …").
    pub branch: Option<String>,
    pub time: i64,
    pub files: Vec<StashFile>,
}

/// Branch from a stash subject: "WIP on main: abc msg" / "On main: msg".
pub fn stash_branch(subject: &str) -> Option<String> {
    let rest = subject.strip_prefix("WIP on ").or_else(|| subject.strip_prefix("On "))?;
    let b = rest.split(':').next()?.trim();
    (!b.is_empty()).then(|| b.to_string())
}

/// Read a stash without touching the working tree: its parents, message and
/// every file it holds (tracked changes against its base, marked staged when
/// the index part contains them, plus untracked files from the third parent,
/// which `git stash show -p` doesn't list).
pub fn stash_details(runner: &GitRunner, info: &RepoInfo, sha: &str) -> Result<StashDetails, GitError> {
    let text = q(runner, info, &["show", "-s", "--no-color", "--format=%P%x1f%at%x1f%s", sha])?;
    let f: Vec<&str> = text.trim_end().splitn(3, '\u{1f}').collect();
    if f.len() < 3 {
        return Err(GitError::other(format!("{sha} is not a stash commit")));
    }
    let parents: Vec<String> = f[0].split_whitespace().map(str::to_string).collect();
    let base = parents.first().cloned().ok_or_else(|| GitError::other("stash without a base commit"))?;
    let index = parents.get(1).cloned();
    let untracked = parents.get(2).cloned();
    let diff = runner.run(&info.root, &info.name, &["diff-tree", "-r", "-z", "--name-status", "-M", "--no-color", base.as_str(), sha], &RunOpts::query())?;
    let staged: std::collections::HashSet<String> = match &index {
        Some(i) => {
            let o = runner.run(&info.root, &info.name, &["diff-tree", "-r", "-z", "--name-status", "-M", "--no-color", base.as_str(), i.as_str()], &RunOpts::query())?;
            parse::parse_name_status_z(&o.stdout).into_iter().map(|c| c.path).collect()
        }
        None => Default::default(),
    };
    let mut files: Vec<StashFile> = parse::parse_name_status_z(&diff.stdout)
        .into_iter()
        .map(|file| {
            let is_staged = staged.contains(&file.path);
            StashFile { file, part: StashPart::Tracked { staged: is_staged } }
        })
        .collect();
    if let Some(u) = &untracked {
        let o = runner.run(&info.root, &info.name, &["ls-tree", "-r", "-z", "--name-only", u.as_str()], &RunOpts::query())?;
        for p in o.text().split('\0').filter(|s| !s.is_empty()) {
            files.push(StashFile { file: FileChange { path: p.to_string(), orig_path: None, kind: ChangeKind::Untracked }, part: StashPart::Untracked });
        }
    }
    Ok(StashDetails { sha: sha.to_string(), base, index, untracked, message: f[2].to_string(), branch: stash_branch(f[2]), time: f[1].trim().parse().unwrap_or(0), files })
}

/// Which comparison to show for a stashed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum StashCompare {
    /// What the stash changed relative to the commit it was made on.
    #[default]
    Original,
    /// How the stashed content differs from the current branch (HEAD).
    CurrentBranch,
}

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Diff of one stashed file. Read-only (`git diff <a> <b> -- path`).
pub fn stash_file_diff(runner: &GitRunner, info: &RepoInfo, stash: &StashDetails, file: &StashFile, mode: StashCompare) -> Result<DiffOutput, GitError> {
    let content_commit = match file.part {
        StashPart::Tracked { .. } => stash.sha.clone(),
        StashPart::Untracked => stash.untracked.clone().ok_or_else(|| GitError::other("stash has no untracked part"))?,
    };
    let from = match (mode, file.part) {
        (StashCompare::Original, StashPart::Tracked { .. }) => stash.base.clone(),
        (StashCompare::Original, StashPart::Untracked) => EMPTY_TREE.to_string(),
        (StashCompare::CurrentBranch, _) => "HEAD".to_string(),
    };
    let mut args: Vec<String> = vec!["diff".into(), "--no-color".into(), "-M".into(), from, content_commit, "--".into()];
    if let Some(o) = &file.file.orig_path {
        args.push(o.clone());
    }
    args.push(file.file.path.clone());
    let text = runner.run(&info.root, &info.name, &args, &RunOpts::query())?.text();
    let label = match mode {
        StashCompare::Original if file.part == StashPart::Untracked => "Stash changes (original) — untracked file, no previous version".to_string(),
        StashCompare::Original => "Stash changes (original) — relative to the commit it was made on".to_string(),
        StashCompare::CurrentBranch if text.trim().is_empty() => "Compared with current branch — identical to HEAD".to_string(),
        StashCompare::CurrentBranch => "Compared with current branch (HEAD)".to_string(),
    };
    Ok(DiffOutput { text, label: Some(label) })
}
