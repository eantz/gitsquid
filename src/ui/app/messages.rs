//! Results coming back from background work.

use std::time::{Duration, Instant};

use super::{first_line, GitSquidApp};
use crate::git::exec::ErrorKind;
use crate::ui::notify::Kind;
use crate::git::ops::Op;
use crate::git::repo;
use crate::ui::dialogs::Dialog;
use crate::ui::state::*;
use crate::watcher::Change;

impl GitSquidApp {
    pub(super) fn handle_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Opened { id, result } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    match result {
                        Ok(info) => {
                            let root = info.root.to_string_lossy().into_owned();
                            self.tabs[i].info = Some(info);
                            self.settings.add_recent(&root);
                            self.start_watcher(i);
                            self.refresh(i, true);
                        }
                        Err(e) => {
                            let tab = &mut self.tabs[i];
                            tab.loading_history = false;
                            tab.loading_snapshot = false;
                            let text = format!("Cannot open {}: {}", tab.path.display(), first_line(&e.message));
                            let log_id = self.log.last_for(&tab.path.to_string_lossy(), true).map(|e| e.id);
                            self.notes.push(Kind::Error, text.clone(), e.hint(), Some(tab.name()), Some("Open repository".into()), log_id);
                            tab.set_notice(text, e.hint(), true);
                            tab.open_error = Some(e);
                        }
                    }
                    self.sync_tab_settings();
                }
                Msg::Snapshot { id, gen, result } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    let tab = &mut self.tabs[i];
                    if gen != tab.snap_gen {
                        continue;
                    }
                    tab.loading_snapshot = false;
                    match result {
                        Ok(s) => {
                            if let Some(info) = &tab.info {
                                self.summaries.remove(&info.root.to_string_lossy().into_owned());
                            }
                            tab.snapshot = Some(s);
                            tab.rebuild();
                            self.ensure_selection(i);
                        }
                        Err(e) => tab.set_notice(format!("Could not read repository state: {}", first_line(&e.message)), e.hint(), true),
                    }
                }
                Msg::History { id, gen, append, result } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    let tab = &mut self.tabs[i];
                    if gen != tab.hist_gen {
                        continue;
                    }
                    tab.loading_history = false;
                    match result {
                        Ok((list, more)) => {
                            tab.has_more = more;
                            if append {
                                // History changed underneath us: reload instead of mixing.
                                if list.first().map(|c| tab.row_of.contains_key(&c.sha)).unwrap_or(false) {
                                    self.refresh(i, true);
                                    continue;
                                }
                                tab.commits.extend(list);
                            } else {
                                tab.commits = list;
                            }
                            tab.rebuild();
                            self.ensure_selection(i);
                        }
                        Err(e) => tab.set_notice(format!("Could not load history: {}", first_line(&e.message)), e.hint(), true),
                    }
                }
                Msg::Details { id, sha, result } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    let tab = &mut self.tabs[i];
                    tab.details_loading.remove(&sha);
                    match result {
                        Ok(d) => {
                            tab.details.insert(sha, d);
                        }
                        Err(e) => tab.set_notice(format!("Could not load commit {}: {}", &sha[..7.min(sha.len())], first_line(&e.message)), "", true),
                    }
                }
                Msg::Diff { id, key, result } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    if let Some(dv) = self.tabs[i].diff.as_mut() {
                        if dv.key == key {
                            match result {
                                Ok(d) => {
                                    dv.label = d.label.clone();
                                    if d.is_binary() {
                                        dv.label = Some(format!("{} — binary file, no text diff", d.label.unwrap_or_else(|| "Changed".into())));
                                    }
                                    dv.text = Some(d.text);
                                }
                                Err(e) => dv.error = Some(e.message),
                            }
                        }
                    }
                }
                Msg::OpDone { id, op, result } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    let tab = &mut self.tabs[i];
                    tab.busy.clear();
                    let repo_name = tab.name();
                    let root = tab.info.as_ref().map(|x| x.root.to_string_lossy().into_owned()).unwrap_or_default();
                    // The command that produced this result (last non-query entry).
                    let log_id = self.log.last_for(&root, false).map(|e| e.id);
                    match &result {
                        Ok(()) if op.is_network() => {
                            self.notes.push(Kind::Success, format!("{} completed", op.label()), "", Some(repo_name.clone()), Some(op.label()), log_id);
                        }
                        Ok(()) => {}
                        Err(e) => {
                            let kind = if matches!(e.kind, ErrorKind::NonFastForward | ErrorKind::LocalChanges | ErrorKind::NoUpstream) { Kind::Warning } else { Kind::Error };
                            self.notes.push(kind, format!("{} failed: {}", op.label(), first_line(&e.message)), e.hint(), Some(repo_name.clone()), Some(op.label()), log_id);
                        }
                    }
                    let tab = &mut self.tabs[i];
                    match result {
                        Ok(()) => {
                            tab.set_notice(format!("{} completed", op.label()), "", false);
                            if let Op::Commit { .. } = op {
                                tab.commit_summary.clear();
                                tab.commit_body.clear();
                                tab.amend = false;
                            }
                            if matches!(op, Op::CheckoutDetached { .. } | Op::Checkout { .. } | Op::CheckoutRemote { .. } | Op::Commit { .. } | Op::Reset { .. }) {
                                tab.selected = Selection::None;
                            }
                        }
                        Err(e) => {
                            let hint = e.hint().to_string();
                            tab.set_notice(format!("{} failed: {}", op.label(), first_line(&e.message)), hint, true);
                            if let (ErrorKind::NonFastForward, Op::Push { remote, branch, force_with_lease: false, .. }) = (e.kind, &op) {
                                self.dialog = Some((Some(id), Dialog::PushRejected { remote: remote.clone(), branch: branch.clone(), understood: false }));
                            }
                        }
                    }
                    self.refresh(i, true);
                }
                Msg::Cloned { result } => {
                    self.cloning = None;
                    let log_id = self.log.snapshot().iter().rev().find(|e| e.command.starts_with("git clone")).map(|e| e.id);
                    match &result {
                        Ok(p) => self.notes.push(Kind::Success, format!("Cloned into {}", p.display()), "", p.file_name().map(|n| n.to_string_lossy().into_owned()), Some("Clone".into()), log_id),
                        Err(e) => self.notes.push(Kind::Error, format!("Clone failed: {}", first_line(&e.message)), e.hint(), None, Some("Clone".into()), log_id),
                    };
                    match result {
                        Ok(p) => self.open_tab(&p),
                        Err(e) => self.home_notice = Some(Notice { text: format!("Clone failed: {}", first_line(&e.message)), hint: e.hint().into(), is_error: true, at: Instant::now() }),
                    }
                }
                Msg::Created { result } => match result {
                    Ok(p) => {
                        self.notes.push(Kind::Info, format!("Created repository {}", p.display()), "", p.file_name().map(|n| n.to_string_lossy().into_owned()), Some("New repository".into()), None);
                        self.open_tab(&p)
                    }
                    Err(e) => self.home_notice = Some(Notice { text: format!("Could not create repository: {}", first_line(&e)), hint: String::new(), is_error: true, at: Instant::now() }),
                },
                Msg::StashDetails { id, sha, result } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    let tab = &mut self.tabs[i];
                    tab.stash_loading.remove(&sha);
                    tab.stash_details.insert(sha, result);
                }
                Msg::RemoteHeads { remote, result } => {
                    if let Some((_, Dialog::FetchBranch { remote: r, server_heads, loading, .. })) = self.dialog.as_mut() {
                        if *r == remote {
                            *server_heads = Some(result);
                            *loading = false;
                        }
                    }
                }
                Msg::Summary { path, result } => {
                    self.summaries_loading.remove(&path);
                    self.summaries.insert(path, result);
                }
                Msg::IgnoreChecked { id, relevant } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    if relevant {
                        self.refresh(i, false);
                    }
                }
                Msg::Fs { id, change, paths } => {
                    let Some(i) = self.tab_index(id) else { continue };
                    let tab = &mut self.tabs[i];
                    if change == Change::WorkTree && tab.pending_paths.len() < 2000 {
                        tab.pending_paths.extend(paths);
                    }
                    let merged = match (tab.pending_fs.map(|p| p.0), change) {
                        (Some(Change::Repository), _) | (_, Change::Repository) => Change::Repository,
                        _ => Change::WorkTree,
                    };
                    tab.pending_fs = Some((merged, Instant::now()));
                }
            }
        }
    }

    /// Keep a sensible selection after refreshes (and fetch its details).
    pub(super) fn ensure_selection(&mut self, idx: usize) {
        let tab = &mut self.tabs[idx];
        let valid = match &tab.selected {
            Selection::None => false,
            Selection::Wip => tab.has_wip,
            Selection::Stash(s) => tab.snapshot.as_ref().map(|snap| snap.stashes.iter().any(|x| &x.sha == s)).unwrap_or(false),
            Selection::Commit(s) => tab.row_of.contains_key(s),
        };
        if !valid {
            let head = tab.snapshot.as_ref().and_then(|s| s.head_sha.clone());
            tab.selected = if tab.has_wip {
                Selection::Wip
            } else if let Some(h) = head.filter(|h| tab.row_of.contains_key(h)) {
                Selection::Commit(h)
            } else if let Some(c) = tab.commits.first() {
                Selection::Commit(c.sha.clone())
            } else {
                Selection::None
            };
        }
        if let Selection::Commit(s) = tab.selected.clone() {
            self.request_details(idx, &s);
        }
    }

    /// Debounced refresh after file-system changes made outside the app.
    /// GitKraken debounces `.git` changes by 200 ms and work-tree changes by
    /// 2000 ms, and drops events for gitignored files.
    pub(super) fn process_fs_events(&mut self) {
        use crate::settings::{GITDIR_DEBOUNCE_MS, WORKTREE_DEBOUNCE_MS};
        for i in 0..self.tabs.len() {
            let tab = &self.tabs[i];
            let Some((change, at)) = tab.pending_fs else { continue };
            let wait = if change == Change::Repository { GITDIR_DEBOUNCE_MS } else { WORKTREE_DEBOUNCE_MS };
            if tab.is_busy() || at.elapsed() < Duration::from_millis(wait) {
                continue;
            }
            let tab = &mut self.tabs[i];
            tab.pending_fs = None;
            let paths = std::mem::take(&mut tab.pending_paths);
            if change == Change::Repository {
                self.refresh(i, true);
                continue;
            }
            let Some(info) = tab.info.clone() else { continue };
            let id = tab.id;
            let canon_root = info.root.canonicalize().unwrap_or_else(|_| info.root.clone());
            let rel: Vec<String> = paths
                .iter()
                .filter_map(|p| p.strip_prefix(&info.root).or_else(|_| p.strip_prefix(&canon_root)).ok())
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|p| !p.is_empty())
                .collect();
            if rel.is_empty() {
                // Couldn't map the paths: refresh to be safe.
                self.refresh(i, false);
                continue;
            }
            self.worker.spawn(move |r| Msg::IgnoreChecked { id, relevant: !repo::not_ignored(r, &info, &rel).is_empty() });
        }
    }
}
