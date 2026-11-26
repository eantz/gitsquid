//! The application: tabs, toolbar, panel layout, background work and
//! dispatch of every user action to the repository it belongs to.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Ui;

use super::dialogs::Dialog;
use super::log_panel::LogUi;
use super::state::*;
use super::theme::{self, Palette};
use crate::cmdlog::CommandLog;
use crate::git::exec::{ErrorKind, GitRunner};
use crate::git::ops::{self, Op};
use crate::git::repo;
use crate::settings::Settings;

mod chrome;
mod dispatch;
mod frame;
mod messages;

pub struct StartOptions {
    pub screenshot: Option<PathBuf>,
    pub open: Vec<PathBuf>,
}

struct Screenshot {
    path: PathBuf,
    requested: bool,
    select_done: bool,
    started: Instant,
    ready_at: Option<Instant>,
}

pub struct GitSquidApp {
    settings: Settings,
    saved_settings: Settings,
    persist: bool,
    tabs: Vec<RepoTab>,
    active: Option<usize>,
    /// Last active tab and strip geometry for one-shot reveal on activation or resize.
    tab_reveal: Option<(RepoId, usize, f32, f32)>,
    worker: Worker,
    rx: Receiver<Msg>,
    log: CommandLog,
    log_ui: LogUi,
    dialog: Option<(Option<RepoId>, Dialog)>,
    next_id: RepoId,
    pal: Palette,
    applied_theme: Option<(crate::settings::ThemeChoice, u32)>,
    screenshot: Option<Screenshot>,
    frames: u64,
    cloning: Option<String>,
    home_notice: Option<Notice>,
    git_version: Option<String>,
    last_save_check: Instant,
    workspace: super::home::WorkspaceUi,
    summaries: super::home::Summaries,
    summaries_loading: std::collections::HashSet<String>,
    /// Global Git identity (user.name, user.email) shown in the tab bar.
    identity: Option<(String, String)>,
    /// Notification center behind the bell icon.
    notes: super::notify::Center,
}

impl GitSquidApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: StartOptions) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        let (tx, rx) = channel();
        let log = CommandLog::new();
        let runner = GitRunner::new(log.clone());
        let git_version = runner.version();
        let identity = git_identity(&runner);
        let worker = Worker { tx, ctx: cc.egui_ctx.clone(), runner };
        let screenshot_mode = opts.screenshot.is_some();
        let settings = if screenshot_mode { Settings::default() } else { Settings::load() };
        let pal = Palette::for_theme(settings.theme);
        let mut app = Self {
            saved_settings: settings.clone(),
            settings,
            persist: !screenshot_mode,
            tabs: Vec::new(),
            active: None,
            tab_reveal: None,
            worker,
            rx,
            log,
            log_ui: LogUi::default(),
            dialog: None,
            next_id: 1,
            pal,
            applied_theme: None,
            screenshot: opts.screenshot.map(|path| Screenshot { path, requested: false, select_done: false, started: Instant::now(), ready_at: None }),
            frames: 0,
            cloning: None,
            home_notice: None,
            git_version,
            last_save_check: Instant::now(),
            workspace: Default::default(),
            summaries: Default::default(),
            summaries_loading: Default::default(),
            identity,
            notes: Default::default(),
        };
        if app.git_version.is_none() {
            let e = crate::git::exec::GitError { kind: ErrorKind::NotInstalled, code: None, message: String::new(), stdout: String::new() };
            app.home_notice = Some(Notice { text: "Git was not found".into(), hint: e.hint().into(), is_error: true, at: Instant::now() });
        }
        if !opts.open.is_empty() {
            for p in opts.open {
                app.open_tab(&p);
            }
        } else if screenshot_mode {
            // A deterministic picture: sample repositories in the Workspace
            // tab (the main sample also open in a repository tab).
            let dir = crate::sample::temp_sample_dir();
            if crate::sample::create_sample_repo(&dir).is_ok() {
                app.settings.add_recent(&dir.to_string_lossy());
                for extra in crate::sample::create_workspace_samples(dir.parent().unwrap_or(&dir)) {
                    app.settings.push_recent(&extra.to_string_lossy());
                }
                app.open_tab(&dir);
                app.active = None;
            }
            app.settings.log.open = false;
        } else {
            let tabs = app.settings.open_tabs.clone();
            for p in &tabs {
                app.open_tab(Path::new(p));
            }
            if !app.tabs.is_empty() {
                app.active = Some(app.settings.active_tab.min(app.tabs.len() - 1));
            }
        }
        app
    }

    // ---- tabs ------------------------------------------------------------

    fn open_tab(&mut self, path: &Path) {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if let Some(i) = self.tabs.iter().position(|t| t.path == canon || t.info.as_ref().map(|i| i.root == canon).unwrap_or(false)) {
            self.active = Some(i);
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let mut tab = RepoTab::new(id, canon.clone());
        tab.loading_snapshot = true;
        tab.loading_history = true;
        self.tabs.push(tab);
        self.active = Some(self.tabs.len() - 1);
        let p = canon.clone();
        self.worker.spawn(move |r| Msg::Opened { id, result: repo::open(r, &p) });
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        self.active = self.active.and_then(|active| {
            if self.tabs.is_empty() { None }
            else if active > i { Some(active - 1) }
            else { Some(active.min(self.tabs.len() - 1)) }
        });
        self.sync_tab_settings();
    }

    fn move_tab(&mut self, from: usize, to: usize) {
        if from == to || to >= self.tabs.len() {
            return;
        }
        let active_id = self.active.map(|i| self.tabs[i].id);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = active_id.and_then(|id| self.tab_index(id));
        self.sync_tab_settings();
    }

    fn sync_tab_settings(&mut self) {
        self.settings.open_tabs = self
            .tabs
            .iter()
            .filter(|t| t.open_error.is_none())
            .map(|t| t.info.as_ref().map(|i| i.root.clone()).unwrap_or_else(|| t.path.clone()).to_string_lossy().into_owned())
            .collect();
        self.settings.active_tab = self.active.map(|i| self.tabs[..i].iter().filter(|t| t.open_error.is_none()).count()).unwrap_or(0);
    }

    fn tab_index(&self, id: RepoId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    // ---- background requests ----------------------------------------------

    fn refresh(&mut self, idx: usize, history: bool) {
        let page = self.settings.graph.page_size.max(crate::settings::COMMIT_COUNT_MINIMUM);
        let tab = &mut self.tabs[idx];
        let Some(info) = tab.info.clone() else { return };
        tab.snap_gen += 1;
        tab.loading_snapshot = true;
        tab.last_status_refresh = Instant::now();
        let (id, gen) = (tab.id, tab.snap_gen);
        let i2 = info.clone();
        self.worker.spawn(move |r| Msg::Snapshot { id, gen, result: repo::snapshot(r, &i2) });
        if history {
            tab.hist_gen += 1;
            tab.loading_history = true;
            let n = page.max(tab.commits.len());
            let hgen = tab.hist_gen;
            self.worker.spawn(move |r| Msg::History { id, gen: hgen, append: false, result: repo::history_page(r, &info, 0, n) });
        }
    }

    fn load_more(&mut self, idx: usize) {
        // GitKraken adds `pagedLazyLoadCommitCount` (200) commits per step.
        let page = crate::settings::LAZY_LOAD_STEP;
        let tab = &mut self.tabs[idx];
        if tab.loading_history || !tab.has_more {
            return;
        }
        let Some(info) = tab.info.clone() else { return };
        tab.loading_history = true;
        let (id, gen, skip) = (tab.id, tab.hist_gen, tab.commits.len());
        self.worker.spawn(move |r| Msg::History { id, gen, append: true, result: repo::history_page(r, &info, skip, page) });
    }

    fn request_details(&mut self, idx: usize, sha: &str) {
        let tab = &mut self.tabs[idx];
        if tab.details.contains_key(sha) || tab.details_loading.contains(sha) {
            return;
        }
        let Some(info) = tab.info.clone() else { return };
        if tab.details.len() > 300 {
            tab.details.clear();
        }
        tab.details_loading.insert(sha.to_string());
        let (id, sha) = (tab.id, sha.to_string());
        self.worker.spawn(move |r| {
            let result = repo::commit_details(r, &info, &sha);
            Msg::Details { id, sha, result }
        });
    }

    fn request_diff(&mut self, idx: usize, key: DiffKey, title: String) {
        use crate::git::model::{ChangeKind, FileChange};
        let tab = &mut self.tabs[idx];
        let Some(info) = tab.info.clone() else { return };
        tab.diff = Some(DiffView { key: key.clone(), title, text: None, error: None, label: None });
        let id = tab.id;
        let file_in_commit = match &key {
            DiffKey::Commit { sha, path } => tab.details.get(sha).and_then(|d| d.files.iter().find(|f| &f.path == path).cloned().map(|f| (f, d.parents.first().cloned()))),
            _ => None,
        };
        let work_file = match &key {
            DiffKey::Work { path, staged } => tab.snapshot.as_ref().and_then(|s| {
                let list = if *staged { &s.status.staged } else { &s.status.unstaged };
                list.iter().find(|f| &f.path == path).cloned()
            }),
            _ => None,
        };
        let stash_file = match &key {
            DiffKey::Stash { sha, path, .. } => tab.stash_details.get(sha).and_then(|d| d.as_ref().ok()).and_then(|d| d.files.iter().find(|f| &f.file.path == path).map(|f| (d.clone(), f.clone()))),
            _ => None,
        };
        self.worker.spawn(move |r| {
            let result = match &key {
                DiffKey::Commit { sha, path } => {
                    let f = file_in_commit.as_ref().map(|(f, _)| f.clone()).unwrap_or(FileChange { path: path.clone(), orig_path: None, kind: ChangeKind::Modified });
                    let parent = file_in_commit.as_ref().and_then(|(_, p)| p.clone());
                    repo::commit_file_diff(r, &info, sha, parent.as_deref(), &f).map(|text| repo::DiffOutput { text, label: repo::commit_file_label(&f) })
                }
                DiffKey::Work { path, staged } => {
                    let f = work_file.clone().unwrap_or(FileChange { path: path.clone(), orig_path: None, kind: ChangeKind::Modified });
                    repo::work_file_diff_labeled(r, &info, &f, *staged)
                }
                DiffKey::Conflict { path } => repo::conflict_diff(r, &info, path).map(|text| repo::DiffOutput { text, label: Some("Conflicted File — both sides shown".into()) }),
                DiffKey::Stash { path, compare, .. } => match &stash_file {
                    Some((d, f)) => repo::stash_file_diff(r, &info, d, f, *compare),
                    None => Err(crate::git::exec::GitError::other(format!("{path} is not in this stash"))),
                },
            };
            Msg::Diff { id, key, result }
        });
    }

    fn run_ops(&mut self, idx: usize, op_list: Vec<Op>) {
        if op_list.is_empty() {
            return;
        }
        let tab = &mut self.tabs[idx];
        let Some(info) = tab.info.clone() else { return };
        if tab.is_busy() {
            tab.set_notice("Another operation is still running in this repository", "Wait for it to finish (see the command log).", true);
            return;
        }
        tab.busy.push(op_list[0].label());
        let lock = tab.write_lock.clone();
        let id = tab.id;
        self.worker.spawn(move |r| {
            // One write at a time per repository.
            let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut last = op_list[0].clone();
            for op in &op_list {
                last = op.clone();
                if let Err(e) = ops::execute(r, &info.root, &info.name, op) {
                    return Msg::OpDone { id, op: last, result: Err(e) };
                }
            }
            Msg::OpDone { id, op: last, result: Ok(()) }
        });
    }

    /// Load Workspace row status for recent repositories not loaded yet.
    fn request_summaries(&mut self) {
        let paths: Vec<String> = self.settings.recent.iter().filter(|p| !self.summaries.contains_key(*p) && !self.summaries_loading.contains(*p)).cloned().collect();
        for path in paths {
            self.summaries_loading.insert(path.clone());
            self.worker.spawn(move |r| {
                let result = repo::summary(r, std::path::Path::new(&path)).map_err(|e| first_line(&e.message));
                Msg::Summary { path, result }
            });
        }
    }

    /// Load a stash's files (read-only) for the detail panel.
    fn request_stash(&mut self, idx: usize, sha: &str) {
        let tab = &mut self.tabs[idx];
        if tab.stash_details.contains_key(sha) || tab.stash_loading.contains(sha) {
            return;
        }
        let Some(info) = tab.info.clone() else { return };
        tab.stash_loading.insert(sha.to_string());
        let (id, sha) = (tab.id, sha.to_string());
        self.worker.spawn(move |r| {
            let result = repo::stash_details(r, &info, &sha).map_err(|e| first_line(&e.message));
            Msg::StashDetails { id, sha, result }
        });
    }

    fn start_watcher(&mut self, idx: usize) {
        let tab = &mut self.tabs[idx];
        let Some(info) = &tab.info else { return };
        let tx = self.worker.tx.clone();
        let ctx = self.worker.ctx.clone();
        let id = tab.id;
        let cb = Arc::new(move |change, paths| {
            let _ = tx.send(Msg::Fs { id, change, paths });
            ctx.request_repaint_after(Duration::from_millis(450));
        });
        tab.watcher = crate::watcher::watch(&info.root, &info.git_dir, cb);
    }
}

/// `git config --global user.name` / `user.email` (read once at start).
fn git_identity(runner: &GitRunner) -> Option<(String, String)> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from)?;
    let get = |key: &str| {
        runner
            .run(&home, "global config", &["config", "--global", "--get", key], &crate::git::exec::RunOpts::query())
            .ok()
            .map(|o| o.text().trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let name = get("user.name")?;
    Some((name, get("user.email").unwrap_or_default()))
}

pub(super) fn first_line(s: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("hint:")).unwrap_or("").to_string()
}

pub(super) fn find_next(tab: &mut RepoTab) {
    let q = tab.search.trim().to_lowercase();
    if q.is_empty() {
        return;
    }
    let start = tab.selected_row().map(|r| r + 1).unwrap_or(0);
    let n = tab.rows();
    for k in 0..n {
        let row = (start + k) % n;
        if let Some(c) = tab.commit_at(row) {
            if c.subject.to_lowercase().contains(&q) || c.sha.starts_with(&q) || c.author.to_lowercase().contains(&q) {
                let sha = c.sha.clone();
                tab.selected = Selection::Commit(sha);
                tab.scroll_to_row = Some(row);
                tab.diff = None;
                return;
            }
        }
    }
    tab.set_notice(format!("No loaded commit matches \"{}\"", tab.search.trim()), "", false);
}

pub(super) fn open_terminal(dir: &Path, app: &str) {
    #[cfg(target_os = "macos")]
    {
        let app = if app.trim().is_empty() { "Terminal" } else { app.trim() };
        let _ = std::process::Command::new("/usr/bin/open").arg("-a").arg(app).arg(dir).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        let _ = std::process::Command::new("x-terminal-emulator").current_dir(dir).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        let _ = std::process::Command::new("cmd").args(["/c", "start", "cmd"]).current_dir(dir).spawn();
    }
}

pub(super) fn open_in_editor(path: &Path, editor: &str) {
    let editor = editor.trim();
    if !editor.is_empty() {
        let mut parts = editor.split_whitespace();
        if let Some(prog) = parts.next() {
            let _ = std::process::Command::new(prog).args(parts).arg(path).spawn();
            return;
        }
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

pub(super) fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg("/select,").arg(path).spawn();
}

impl eframe::App for GitSquidApp {
    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(root);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.persist {
            self.sync_tab_settings();
            let _ = self.settings.save();
        }
    }
}
