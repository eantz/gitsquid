//! Plain data types describing repository state.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Author time, seconds since epoch.
    pub time: i64,
    pub committer: String,
    pub commit_time: i64,
    pub subject: String,
}

impl Commit {
    pub fn short(&self) -> &str {
        &self.sha[..self.sha.len().min(7)]
    }
    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRef {
    /// Full name, e.g. `refs/heads/main`.
    pub full: String,
    /// Short display name, e.g. `main`, `origin/main`, `v1.0`.
    pub name: String,
    pub kind: RefKind,
    /// The commit this ref points to (peeled for annotated tags).
    pub target: String,
    /// For local branches: upstream short name (`origin/main`).
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub upstream_gone: bool,
    pub is_head: bool,
    /// Remote name for remote branches.
    pub remote: Option<String>,
    pub annotated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RepoOperation {
    #[default]
    None,
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

impl RepoOperation {
    pub fn label(&self) -> &'static str {
        match self {
            RepoOperation::None => "",
            RepoOperation::Merge => "Merge",
            RepoOperation::Rebase => "Rebase",
            RepoOperation::CherryPick => "Cherry-pick",
            RepoOperation::Revert => "Revert",
            RepoOperation::Bisect => "Bisect",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
}

impl ChangeKind {
    pub fn from_code(c: char) -> Option<Self> {
        Some(match c {
            'M' => ChangeKind::Modified,
            'A' => ChangeKind::Added,
            'D' => ChangeKind::Deleted,
            'R' => ChangeKind::Renamed,
            'C' => ChangeKind::Copied,
            'T' => ChangeKind::TypeChanged,
            'U' => ChangeKind::Conflicted,
            '?' => ChangeKind::Untracked,
            _ => return None,
        })
    }
    pub fn letter(&self) -> &'static str {
        match self {
            ChangeKind::Modified => "M",
            ChangeKind::Added => "A",
            ChangeKind::Deleted => "D",
            ChangeKind::Renamed => "R",
            ChangeKind::Copied => "C",
            ChangeKind::TypeChanged => "T",
            ChangeKind::Untracked => "U",
            ChangeKind::Conflicted => "!",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub orig_path: Option<String>,
    pub kind: ChangeKind,
}

/// Working directory status split the way the UI shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkStatus {
    pub staged: Vec<FileChange>,
    pub unstaged: Vec<FileChange>,
    pub conflicted: Vec<FileChange>,
    pub branch_head: Option<String>,
    pub head_oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

impl WorkStatus {
    pub fn is_clean(&self) -> bool {
        self.staged.is_empty() && self.unstaged.is_empty() && self.conflicted.is_empty()
    }
    pub fn total(&self) -> usize {
        self.staged.len() + self.unstaged.len() + self.conflicted.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    pub sha: String,
    /// `stash@{0}`
    pub selector: String,
    pub time: i64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submodule {
    pub path: String,
    pub sha: String,
    pub status: char,
}

#[derive(Clone, Debug)]
pub struct RepoInfo {
    /// Work tree root (or the git dir for bare repositories).
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub is_bare: bool,
    pub name: String,
}

/// Everything except history, loaded on every refresh.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub refs: Vec<GitRef>,
    /// Current branch short name, None when detached.
    pub head_branch: Option<String>,
    pub head_sha: Option<String>,
    pub status: WorkStatus,
    pub stashes: Vec<Stash>,
    pub remotes: Vec<Remote>,
    pub worktrees: Vec<Worktree>,
    pub submodules: Vec<Submodule>,
    pub operation: RepoOperation,
    /// Branch being rebased / merge source description when known.
    pub operation_detail: String,
}

impl Snapshot {
    pub fn is_detached(&self) -> bool {
        self.head_branch.is_none() && self.head_sha.is_some()
    }
    pub fn current_ref(&self) -> Option<&GitRef> {
        self.refs.iter().find(|r| r.kind == RefKind::Local && r.is_head)
    }
    pub fn locals(&self) -> impl Iterator<Item = &GitRef> {
        self.refs.iter().filter(|r| r.kind == RefKind::Local)
    }
    pub fn remotes_refs(&self) -> impl Iterator<Item = &GitRef> {
        self.refs.iter().filter(|r| r.kind == RefKind::Remote)
    }
    pub fn tags(&self) -> impl Iterator<Item = &GitRef> {
        self.refs.iter().filter(|r| r.kind == RefKind::Tag)
    }
}

#[derive(Clone, Debug)]
pub struct CommitDetails {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub committer: String,
    pub committer_email: String,
    pub commit_time: i64,
    pub message: String,
    /// Changes against the first parent (or the empty tree for a root).
    pub files: Vec<FileChange>,
}
