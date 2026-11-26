//! Mutating Git operations. Each [`Op`] expands to one or more argument
//! vectors which the runner executes in order (stopping at the first failure).
//! The UI never builds command lines itself.

use std::path::{Path, PathBuf};

use super::exec::{GitError, GitRunner, RunOpts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullMode {
    /// Use the repository's configured behaviour (merge by default).
    Default,
    FastForwardOnly,
    Rebase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

impl ResetMode {
    pub fn flag(&self) -> &'static str {
        match self {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Fetch { remote: Option<String> },
    /// Fetch one branch: `git fetch <remote> refs/heads/<branch>`. Git updates
    /// `refs/remotes/<remote>/<branch>` through the remote's configured
    /// fetch refspecs (and always FETCH_HEAD); nothing is checked out or merged.
    FetchBranch { remote: String, branch: String },
    Pull { mode: PullMode },
    Push { remote: String, branch: String, set_upstream: bool, force_with_lease: bool },
    PushTag { remote: String, tag: String },
    /// Switch to a local branch.
    Checkout { branch: String },
    /// Create a local tracking branch for a remote branch and switch to it.
    CheckoutRemote { remote_branch: String, local: String },
    CheckoutDetached { sha: String },
    CreateBranch { name: String, start: String, checkout: bool },
    RenameBranch { old: String, new: String },
    DeleteBranch { name: String, force: bool },
    DeleteRemoteBranch { remote: String, branch: String },
    SetUpstream { branch: String, upstream: String },
    UnsetUpstream { branch: String },
    Merge { from: String, no_ff: bool },
    Rebase { onto: String },
    AbortMerge,
    ContinueMerge,
    AbortRebase,
    ContinueRebase,
    SkipRebase,
    AbortCherryPick,
    ContinueCherryPick,
    AbortRevert,
    ContinueRevert,
    CherryPick { sha: String, is_merge: bool },
    Revert { sha: String, is_merge: bool },
    Reset { target: String, mode: ResetMode },
    Stage { paths: Vec<String> },
    StageAll,
    Unstage { paths: Vec<String>, unborn: bool },
    UnstageAll { unborn: bool },
    DiscardTracked { paths: Vec<String> },
    DiscardUntracked { paths: Vec<String> },
    Commit { message: String, amend: bool },
    StashSave { message: String, include_untracked: bool },
    StashApply { selector: String },
    StashPop { selector: String },
    StashDrop { selector: String },
    CreateTag { name: String, target: String, message: Option<String> },
    DeleteTag { name: String },
    DeleteRemoteTag { remote: String, name: String },
    AddRemote { name: String, url: String },
    RemoveRemote { name: String },
    SetRemoteUrl { name: String, url: String },
    MarkResolved { paths: Vec<String> },
    /// `git config --local <key> <value>` (this repository only).
    SetLocalConfig { key: String, value: String },
    /// `git config --local --unset <key>`: fall back to the inherited value.
    UnsetLocalConfig { key: String },
    TakeSide { path: String, ours: bool },
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn with_paths(mut base: Vec<String>, paths: &[String]) -> Vec<String> {
    base.push("--".into());
    base.extend(paths.iter().cloned());
    base
}

impl Op {
    /// Short label for status messages.
    pub fn label(&self) -> String {
        match self {
            Op::Fetch { remote: None } => "Fetch".into(),
            Op::Fetch { remote: Some(r) } => format!("Fetch {r}"),
            Op::FetchBranch { remote, branch } => format!("Fetch {remote}/{branch}"),
            Op::Pull { .. } => "Pull".into(),
            Op::Push { branch, .. } => format!("Push {branch}"),
            Op::PushTag { tag, .. } => format!("Push tag {tag}"),
            Op::Checkout { branch } => format!("Checkout {branch}"),
            Op::CheckoutRemote { local, .. } => format!("Checkout {local}"),
            Op::CheckoutDetached { sha } => format!("Checkout {}", &sha[..sha.len().min(7)]),
            Op::CreateBranch { name, .. } => format!("Create branch {name}"),
            Op::RenameBranch { new, .. } => format!("Rename branch to {new}"),
            Op::DeleteBranch { name, .. } => format!("Delete branch {name}"),
            Op::DeleteRemoteBranch { remote, branch } => format!("Delete {remote}/{branch}"),
            Op::SetUpstream { upstream, .. } => format!("Set upstream {upstream}"),
            Op::UnsetUpstream { .. } => "Unset upstream".into(),
            Op::Merge { from, .. } => format!("Merge {from}"),
            Op::Rebase { onto } => format!("Rebase onto {onto}"),
            Op::AbortMerge => "Abort merge".into(),
            Op::ContinueMerge => "Conclude merge".into(),
            Op::AbortRebase => "Abort rebase".into(),
            Op::ContinueRebase => "Continue rebase".into(),
            Op::SkipRebase => "Skip commit".into(),
            Op::AbortCherryPick => "Abort cherry-pick".into(),
            Op::ContinueCherryPick => "Continue cherry-pick".into(),
            Op::AbortRevert => "Abort revert".into(),
            Op::ContinueRevert => "Continue revert".into(),
            Op::CherryPick { sha, .. } => format!("Cherry-pick {}", &sha[..sha.len().min(7)]),
            Op::Revert { sha, .. } => format!("Revert {}", &sha[..sha.len().min(7)]),
            Op::Reset { target, mode } => format!("Reset ({}) to {}", &mode.flag()[2..], &target[..target.len().min(7)]),
            Op::Stage { paths } => format!("Stage {} file(s)", paths.len()),
            Op::StageAll => "Stage all".into(),
            Op::Unstage { paths, .. } => format!("Unstage {} file(s)", paths.len()),
            Op::UnstageAll { .. } => "Unstage all".into(),
            Op::DiscardTracked { paths } | Op::DiscardUntracked { paths } => format!("Discard {} file(s)", paths.len()),
            Op::Commit { amend, .. } => if *amend { "Amend commit".into() } else { "Commit".into() },
            Op::StashSave { .. } => "Stash".into(),
            Op::StashApply { selector } => format!("Apply {selector}"),
            Op::StashPop { selector } => format!("Pop {selector}"),
            Op::StashDrop { selector } => format!("Drop {selector}"),
            Op::CreateTag { name, .. } => format!("Create tag {name}"),
            Op::DeleteTag { name } => format!("Delete tag {name}"),
            Op::DeleteRemoteTag { name, .. } => format!("Delete remote tag {name}"),
            Op::AddRemote { name, .. } => format!("Add remote {name}"),
            Op::RemoveRemote { name } => format!("Remove remote {name}"),
            Op::SetRemoteUrl { name, .. } => format!("Update remote {name}"),
            Op::MarkResolved { paths } => format!("Mark {} file(s) resolved", paths.len()),
            Op::SetLocalConfig { key, .. } => format!("Set {key} for this repository"),
            Op::UnsetLocalConfig { key } => format!("Remove local {key}"),
            Op::TakeSide { ours, .. } => if *ours { "Take ours".into() } else { "Take theirs".into() },
        }
    }

    /// Talks to a remote (may need credentials).
    pub fn is_network(&self) -> bool {
        matches!(self, Op::Fetch { .. } | Op::FetchBranch { .. } | Op::Pull { .. } | Op::Push { .. } | Op::PushTag { .. } | Op::DeleteRemoteBranch { .. } | Op::DeleteRemoteTag { .. })
    }

    pub fn commands(&self) -> Vec<Vec<String>> {
        match self {
            Op::Fetch { remote: None } => vec![s(&["fetch", "--all", "--prune", "--progress"])],
            Op::Fetch { remote: Some(r) } => vec![vec!["fetch".into(), r.clone(), "--prune".into(), "--progress".into()]],
            Op::FetchBranch { remote, branch } => vec![vec!["fetch".into(), "--progress".into(), remote.clone(), format!("refs/heads/{branch}")]],
            Op::Pull { mode } => {
                let mut a = s(&["pull", "--progress"]);
                match mode {
                    PullMode::Default => {}
                    PullMode::FastForwardOnly => a.push("--ff-only".into()),
                    PullMode::Rebase => a.push("--rebase".into()),
                }
                vec![a]
            }
            Op::Push { remote, branch, set_upstream, force_with_lease } => {
                let mut a = s(&["push", "--progress"]);
                if *set_upstream {
                    a.push("--set-upstream".into());
                }
                if *force_with_lease {
                    a.push("--force-with-lease".into());
                }
                a.push(remote.clone());
                a.push(format!("refs/heads/{branch}:refs/heads/{branch}"));
                vec![a]
            }
            Op::PushTag { remote, tag } => vec![vec!["push".into(), "--progress".into(), remote.clone(), format!("refs/tags/{tag}")]],
            Op::Checkout { branch } => vec![vec!["switch".into(), branch.clone()]],
            Op::CheckoutRemote { remote_branch, local } => vec![vec!["switch".into(), "-c".into(), local.clone(), "--track".into(), remote_branch.clone()]],
            Op::CheckoutDetached { sha } => vec![vec!["switch".into(), "--detach".into(), sha.clone()]],
            Op::CreateBranch { name, start, checkout } => {
                if *checkout {
                    vec![vec!["switch".into(), "-c".into(), name.clone(), start.clone()]]
                } else {
                    vec![vec!["branch".into(), name.clone(), start.clone()]]
                }
            }
            Op::RenameBranch { old, new } => vec![vec!["branch".into(), "-m".into(), old.clone(), new.clone()]],
            Op::DeleteBranch { name, force } => vec![vec!["branch".into(), if *force { "-D" } else { "-d" }.into(), name.clone()]],
            Op::DeleteRemoteBranch { remote, branch } => vec![vec!["push".into(), "--progress".into(), remote.clone(), "--delete".into(), format!("refs/heads/{branch}")]],
            Op::SetUpstream { branch, upstream } => vec![vec!["branch".into(), format!("--set-upstream-to={upstream}"), branch.clone()]],
            Op::UnsetUpstream { branch } => vec![vec!["branch".into(), "--unset-upstream".into(), branch.clone()]],
            Op::Merge { from, no_ff } => {
                let mut a = s(&["merge", "--no-edit"]);
                if *no_ff {
                    a.push("--no-ff".into());
                }
                a.push(from.clone());
                vec![a]
            }
            Op::Rebase { onto } => vec![vec!["rebase".into(), onto.clone()]],
            Op::AbortMerge => vec![s(&["merge", "--abort"])],
            Op::ContinueMerge => vec![s(&["commit", "--no-edit"])],
            Op::AbortRebase => vec![s(&["rebase", "--abort"])],
            Op::ContinueRebase => vec![s(&["rebase", "--continue"])],
            Op::SkipRebase => vec![s(&["rebase", "--skip"])],
            Op::AbortCherryPick => vec![s(&["cherry-pick", "--abort"])],
            Op::ContinueCherryPick => vec![s(&["cherry-pick", "--continue"])],
            Op::AbortRevert => vec![s(&["revert", "--abort"])],
            Op::ContinueRevert => vec![s(&["revert", "--continue"])],
            Op::CherryPick { sha, is_merge } => {
                let mut a = s(&["cherry-pick"]);
                if *is_merge {
                    a.extend(s(&["-m", "1"]));
                }
                a.push(sha.clone());
                vec![a]
            }
            Op::Revert { sha, is_merge } => {
                let mut a = s(&["revert", "--no-edit"]);
                if *is_merge {
                    a.extend(s(&["-m", "1"]));
                }
                a.push(sha.clone());
                vec![a]
            }
            Op::Reset { target, mode } => vec![vec!["reset".into(), mode.flag().into(), target.clone()]],
            Op::Stage { paths } => vec![with_paths(s(&["add", "-A"]), paths)],
            Op::StageAll => vec![s(&["add", "-A"])],
            Op::Unstage { paths, unborn } => {
                if *unborn {
                    vec![with_paths(s(&["rm", "--cached", "-r", "-q"]), paths)]
                } else {
                    vec![with_paths(s(&["restore", "--staged"]), paths)]
                }
            }
            Op::UnstageAll { unborn } => {
                if *unborn {
                    vec![s(&["rm", "--cached", "-r", "-q", "."])]
                } else {
                    vec![s(&["reset", "-q"])]
                }
            }
            Op::DiscardTracked { paths } => vec![with_paths(s(&["restore", "--worktree"]), paths)],
            Op::DiscardUntracked { paths } => vec![with_paths(s(&["clean", "-f", "-q"]), paths)],
            Op::Commit { message, amend } => {
                let mut a = s(&["commit"]);
                if *amend {
                    a.push("--amend".into());
                }
                a.push("-m".into());
                a.push(message.clone());
                vec![a]
            }
            Op::StashSave { message, include_untracked } => {
                let mut a = s(&["stash", "push"]);
                if *include_untracked {
                    a.push("--include-untracked".into());
                }
                if !message.trim().is_empty() {
                    a.push("-m".into());
                    a.push(message.clone());
                }
                vec![a]
            }
            Op::StashApply { selector } => vec![vec!["stash".into(), "apply".into(), selector.clone()]],
            Op::StashPop { selector } => vec![vec!["stash".into(), "pop".into(), selector.clone()]],
            Op::StashDrop { selector } => vec![vec!["stash".into(), "drop".into(), selector.clone()]],
            Op::CreateTag { name, target, message } => match message {
                Some(m) if !m.trim().is_empty() => vec![vec!["tag".into(), "-a".into(), name.clone(), "-m".into(), m.clone(), target.clone()]],
                _ => vec![vec!["tag".into(), name.clone(), target.clone()]],
            },
            Op::DeleteTag { name } => vec![vec!["tag".into(), "-d".into(), name.clone()]],
            Op::DeleteRemoteTag { remote, name } => vec![vec!["push".into(), remote.clone(), "--delete".into(), format!("refs/tags/{name}")]],
            Op::AddRemote { name, url } => vec![vec!["remote".into(), "add".into(), name.clone(), url.clone()]],
            Op::RemoveRemote { name } => vec![vec!["remote".into(), "remove".into(), name.clone()]],
            Op::SetRemoteUrl { name, url } => vec![vec!["remote".into(), "set-url".into(), name.clone(), url.clone()]],
            Op::MarkResolved { paths } => vec![with_paths(s(&["add"]), paths)],
            Op::SetLocalConfig { key, value } => vec![vec!["config".into(), "--local".into(), key.clone(), value.clone()]],
            Op::UnsetLocalConfig { key } => vec![vec!["config".into(), "--local".into(), "--unset".into(), key.clone()]],
            Op::TakeSide { path, ours } => vec![
                vec!["checkout".into(), if *ours { "--ours" } else { "--theirs" }.into(), "--".into(), path.clone()],
                vec!["add".into(), "--".into(), path.clone()],
            ],
        }
    }
}

/// Run every command of `op` in `cwd`; stop at the first failure.
pub fn execute(runner: &GitRunner, cwd: &Path, repo_name: &str, op: &Op) -> Result<(), GitError> {
    for args in op.commands() {
        runner.run(cwd, repo_name, &args, &RunOpts::write())?;
    }
    Ok(())
}

/// `git clone` into `dest` (which must not exist or be empty).
pub fn clone(runner: &GitRunner, url: &str, dest: &Path, branch: Option<&str>) -> Result<PathBuf, GitError> {
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| GitError::other(format!("cannot create {}: {e}", parent.display())))?;
    let mut args: Vec<String> = vec!["clone".into(), "--progress".into()];
    if let Some(b) = branch.filter(|b| !b.trim().is_empty()) {
        args.push("--branch".into());
        args.push(b.trim().to_string());
    }
    args.push("--".into());
    args.push(url.trim().to_string());
    args.push(dest.to_string_lossy().into_owned());
    let name = dest.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "clone".into());
    runner.run(parent, &name, &args, &RunOpts::write())?;
    Ok(dest.to_path_buf())
}

/// `git init` in `path` (created if needed).
pub fn init(runner: &GitRunner, path: &Path, initial_branch: Option<&str>) -> Result<(), GitError> {
    std::fs::create_dir_all(path).map_err(|e| GitError::other(format!("cannot create {}: {e}", path.display())))?;
    let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut args: Vec<String> = vec!["init".into()];
    if let Some(b) = initial_branch.filter(|b| !b.trim().is_empty()) {
        args.push(format!("--initial-branch={}", b.trim()));
    }
    runner.run(path, &name, &args, &RunOpts::write())?;
    Ok(())
}

/// Guess a folder name from a clone URL (`https://h/o/repo.git` -> `repo`).
pub fn repo_name_from_url(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    let last = u.rsplit(['/', ':']).next().unwrap_or(u);
    let n = last.trim_end_matches(".git");
    if n.is_empty() { "repository".into() } else { n.to_string() }
}

/// Valid branch / tag name according to `git check-ref-format`.
pub fn is_valid_ref_name(runner: &GitRunner, name: &str) -> bool {
    if name.trim().is_empty() || name.contains(char::is_whitespace) {
        return false;
    }
    std::process::Command::new(runner.git_path())
        .args(["check-ref-format", "--branch", name])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_names() {
        assert_eq!(repo_name_from_url("https://github.com/o/my-repo.git"), "my-repo");
        assert_eq!(repo_name_from_url("git@github.com:o/thing.git"), "thing");
        assert_eq!(repo_name_from_url("ssh://git@host:22/x/y/"), "y");
    }

    #[test]
    fn paths_follow_double_dash() {
        let op = Op::Stage { paths: vec!["-rf".into(), "a b".into()] };
        assert_eq!(op.commands()[0], vec!["add", "-A", "--", "-rf", "a b"]);
    }
}
