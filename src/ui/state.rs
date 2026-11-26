//! Application State: per-repository tab state and background messages.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;

use crate::git::exec::{GitError, GitRunner};
use crate::git::model::*;
use crate::graph::{self, GraphLayout, Node};
use crate::watcher::{Change, RepoWatcher};

pub type RepoId = u64;

pub const WIP_ID: &str = "__working_directory__";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffKey {
    Commit { sha: String, path: String },
    Work { path: String, staged: bool },
    Conflict { path: String },
    /// A file inside a stash, in one of the two comparison modes.
    Stash { sha: String, path: String, compare: crate::git::repo::StashCompare },
}

#[derive(Debug)]
pub enum Msg {
    Opened { id: RepoId, result: Result<RepoInfo, GitError> },
    Snapshot { id: RepoId, gen: u64, result: Result<Snapshot, GitError> },
    History { id: RepoId, gen: u64, append: bool, result: Result<(Vec<Commit>, bool), GitError> },
    Details { id: RepoId, sha: String, result: Result<CommitDetails, GitError> },
    Diff { id: RepoId, key: DiffKey, result: Result<crate::git::repo::DiffOutput, GitError> },
    OpDone { id: RepoId, op: crate::git::ops::Op, result: Result<(), GitError> },
    Cloned { result: Result<PathBuf, GitError> },
    Created { result: Result<PathBuf, String> },
    Fs { id: RepoId, change: Change, paths: Vec<PathBuf> },
    RemoteHeads { remote: String, result: Result<Vec<String>, String> },
    StashDetails { id: RepoId, sha: String, result: Result<crate::git::repo::StashDetails, String> },
    /// Workspace row status for a repository path.
    Summary { path: String, result: Result<crate::git::repo::RepoSummary, String> },
    /// Work-tree paths changed; `relevant` = at least one isn't gitignored.
    IgnoreChecked { id: RepoId, relevant: bool },
}

/// Runs work off the UI thread and wakes the UI when results arrive.
#[derive(Clone)]
pub struct Worker {
    pub tx: Sender<Msg>,
    pub ctx: egui::Context,
    pub runner: GitRunner,
}

impl Worker {
    pub fn spawn(&self, f: impl FnOnce(&GitRunner) -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let runner = self.runner.clone();
        std::thread::spawn(move || {
            let msg = f(&runner);
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    None,
    Wip,
    Commit(String),
    /// A stash, by its commit sha.
    Stash(String),
}

#[derive(Clone, Debug)]
pub struct Notice {
    pub text: String,
    pub hint: String,
    pub is_error: bool,
    pub at: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContextTarget {
    Commit(String),
    Ref(String),
    Wip,
    File { path: String, staged: bool, untracked: bool, conflicted: bool },
    CommitFile { sha: String, path: String },
    Stash(String),
    Remote(String),
}

pub struct DiffView {
    pub key: DiffKey,
    pub title: String,
    pub text: Option<String>,
    pub error: Option<String>,
    /// "New File — No Previous Version", "Deleted File", ...
    pub label: Option<String>,
}

pub struct RepoTab {
    pub id: RepoId,
    pub path: PathBuf,
    pub info: Option<RepoInfo>,
    pub open_error: Option<GitError>,
    pub snapshot: Option<Snapshot>,
    pub commits: Vec<Commit>,
    pub layout: GraphLayout,
    /// Display rows: row 0 is the work-in-progress node when `has_wip`.
    pub has_wip: bool,
    wip_parents: Vec<String>,
    pub row_of: HashMap<String, usize>,
    /// Indices into `snapshot.refs` per commit sha.
    pub refs_at: HashMap<String, Vec<usize>>,
    pub has_more: bool,
    pub loading_history: bool,
    pub loading_snapshot: bool,
    pub snap_gen: u64,
    pub hist_gen: u64,
    pub selected: Selection,
    pub details: HashMap<String, CommitDetails>,
    pub details_loading: HashSet<String>,
    pub diff: Option<DiffView>,
    pub busy: Vec<String>,
    pub write_lock: Arc<Mutex<()>>,
    pub notice: Option<Notice>,
    pub filter: String,
    pub search: String,
    pub search_focus: bool,
    pub commit_summary: String,
    pub commit_body: String,
    pub amend: bool,
    pub scroll_to_row: Option<usize>,
    pub graph_scroll_x: f32,
    pub watcher: Option<RepoWatcher>,
    pub pending_fs: Option<(Change, Instant)>,
    /// Changed work-tree paths waiting for the ignore filter.
    pub pending_paths: Vec<PathBuf>,
    pub last_status_refresh: Instant,
    pub collapsed: HashSet<String>,
    pub context: Option<ContextTarget>,
    pub focus_commit_box: bool,
    pub stash_details: HashMap<String, Result<crate::git::repo::StashDetails, String>>,
    pub stash_loading: HashSet<String>,
    pub stash_compare: crate::git::repo::StashCompare,
}

impl RepoTab {
    pub fn new(id: RepoId, path: PathBuf) -> Self {
        Self {
            id,
            path,
            info: None,
            open_error: None,
            snapshot: None,
            commits: Vec::new(),
            layout: GraphLayout::default(),
            has_wip: false,
            wip_parents: Vec::new(),
            row_of: HashMap::new(),
            refs_at: HashMap::new(),
            has_more: false,
            loading_history: false,
            loading_snapshot: false,
            snap_gen: 0,
            hist_gen: 0,
            selected: Selection::None,
            details: HashMap::new(),
            details_loading: HashSet::new(),
            diff: None,
            busy: Vec::new(),
            write_lock: Arc::new(Mutex::new(())),
            notice: None,
            filter: String::new(),
            search: String::new(),
            search_focus: false,
            commit_summary: String::new(),
            commit_body: String::new(),
            amend: false,
            scroll_to_row: None,
            graph_scroll_x: 0.0,
            watcher: None,
            pending_fs: None,
            pending_paths: Vec::new(),
            last_status_refresh: Instant::now(),
            collapsed: ["tags", "stashes", "worktrees", "submodules"].iter().map(|s| s.to_string()).collect(),
            context: None,
            focus_commit_box: false,
            stash_details: HashMap::new(),
            stash_loading: HashSet::new(),
            stash_compare: Default::default(),
        }
    }

    pub fn name(&self) -> String {
        self.info.as_ref().map(|i| i.name.clone()).unwrap_or_else(|| self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.to_string_lossy().into_owned()))
    }

    pub fn branch_label(&self) -> Option<String> {
        let s = self.snapshot.as_ref()?;
        Some(match (&s.head_branch, &s.head_sha) {
            (Some(b), _) => b.clone(),
            (None, Some(sha)) => format!("detached at {}", &sha[..7]),
            (None, None) => "no commits".into(),
        })
    }

    pub fn is_busy(&self) -> bool {
        !self.busy.is_empty()
    }

    pub fn rows(&self) -> usize {
        self.commits.len() + usize::from(self.has_wip)
    }

    /// Commit at a display row (None for the WIP row).
    pub fn commit_at(&self, row: usize) -> Option<&Commit> {
        if self.has_wip {
            if row == 0 {
                None
            } else {
                self.commits.get(row - 1)
            }
        } else {
            self.commits.get(row)
        }
    }

    pub fn row_of_sha(&self, sha: &str) -> Option<usize> {
        self.row_of.get(sha).copied()
    }

    pub fn selected_row(&self) -> Option<usize> {
        match &self.selected {
            Selection::Wip if self.has_wip => Some(0),
            Selection::Commit(s) => self.row_of_sha(s),
            _ => None,
        }
    }

    /// Rebuild lanes, row index and ref map after history/status changed.
    pub fn rebuild(&mut self) {
        let wip = self.snapshot.as_ref().map(|s| !s.status.is_clean() || s.operation != RepoOperation::None).unwrap_or(false) && !self.info.as_ref().map(|i| i.is_bare).unwrap_or(false);
        self.has_wip = wip;
        self.wip_parents = self.snapshot.as_ref().and_then(|s| s.head_sha.clone()).into_iter().collect();
        let mut nodes: Vec<Node> = Vec::with_capacity(self.rows());
        if wip {
            nodes.push(Node { id: WIP_ID, parents: &self.wip_parents });
        }
        nodes.extend(graph::nodes_from_commits(&self.commits));
        self.layout = graph::layout(&nodes);
        let off = usize::from(wip);
        self.row_of = self.commits.iter().enumerate().map(|(i, c)| (c.sha.clone(), i + off)).collect();
        self.refs_at.clear();
        if let Some(s) = &self.snapshot {
            for (i, r) in s.refs.iter().enumerate() {
                self.refs_at.entry(r.target.clone()).or_default().push(i);
            }
            for v in self.refs_at.values_mut() {
                // Current branch first, then locals, remotes, tags.
                v.sort_by_key(|&i| (!s.refs[i].is_head, s.refs[i].kind, s.refs[i].name.clone()));
            }
        }
        if self.selected == Selection::Wip && !wip {
            self.selected = self.snapshot.as_ref().and_then(|s| s.head_sha.clone()).map(Selection::Commit).unwrap_or(Selection::None);
        }
    }

    pub fn set_notice(&mut self, text: impl Into<String>, hint: impl Into<String>, is_error: bool) {
        self.notice = Some(Notice { text: text.into(), hint: hint.into(), is_error, at: Instant::now() });
    }

    pub fn current_branch(&self) -> Option<&GitRef> {
        self.snapshot.as_ref()?.current_ref()
    }

    pub fn find_ref(&self, full: &str) -> Option<&GitRef> {
        self.snapshot.as_ref()?.refs.iter().find(|r| r.full == full)
    }
}
