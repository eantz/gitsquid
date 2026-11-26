//! Executes [`UiAction`]s against the tab they came from.

use std::path::{Path, PathBuf};

use super::{open_in_editor, open_terminal, reveal, GitSquidApp};
use crate::git::model::RefKind;
use crate::git::ops::{self, Op};
use crate::ui::actions::UiAction;
use crate::ui::dialogs::Dialog;
use crate::ui::state::*;

fn repo_heads(r: &crate::git::exec::GitRunner, info: &crate::git::model::RepoInfo, remote: &str) -> Result<Vec<String>, String> {
    crate::git::repo::remote_heads(r, info, remote).map_err(|e| format!("{} {}", super::first_line(&e.message), e.hint()).trim().to_string())
}

impl GitSquidApp {
    pub(super) fn apply(&mut self, tab_id: Option<RepoId>, action: UiAction) {
        let idx = tab_id.and_then(|id| self.tab_index(id));
        match action {
            UiAction::OpenRepo(p) => self.open_tab(Path::new(&p)),
            UiAction::PickAndOpen => {
                if let Some(p) = rfd::FileDialog::new().set_title("Open a Git repository").pick_folder() {
                    self.open_tab(&p);
                }
            }
            UiAction::CreateSample => {
                let dir = crate::sample::temp_sample_dir();
                self.worker.spawn(move |_| Msg::Created { result: crate::sample::create_sample_repo(&dir) });
            }
            UiAction::StartClone { url, dest, branch } => {
                self.dialog = None;
                self.cloning = Some(format!("Cloning {}…", crate::redact::redact(&url)));
                self.active = None;
                if let Some(parent) = Path::new(&dest).parent() {
                    self.settings.clone_dir = Some(parent.to_string_lossy().into_owned());
                }
                self.worker.spawn(move |r| Msg::Cloned { result: ops::clone(r, &url, Path::new(&dest), Some(branch.as_str())) });
            }
            UiAction::StartInit { path, branch } => {
                self.dialog = None;
                self.worker.spawn(move |r| Msg::Created { result: ops::init(r, Path::new(&path), Some(branch.as_str())).map(|_| PathBuf::from(&path)).map_err(|e| e.message) });
            }
            UiAction::RefreshWorkspace => {
                self.summaries.clear();
                self.request_summaries();
            }
            UiAction::RevealPath(p) => reveal(Path::new(&p)),
            UiAction::TerminalAt(p) => open_terminal(Path::new(&p), &self.settings.terminal_app),
            UiAction::Dialog(d) => self.dialog = Some((tab_id, d)),
            UiAction::Copy(s) => self.worker.ctx.copy_text(s),
            other => {
                let Some(i) = idx else { return };
                self.apply_repo_action(i, other);
            }
        }
    }

    pub(super) fn apply_repo_action(&mut self, i: usize, action: UiAction) {
        match action {
            UiAction::Select(sel) => {
                let tab = &mut self.tabs[i];
                if tab.selected != sel {
                    let keep_diff = match (&sel, tab.diff.as_ref().map(|d| &d.key)) {
                        (Selection::Wip, Some(DiffKey::Work { .. } | DiffKey::Conflict { .. })) => true,
                        (Selection::Commit(s), Some(DiffKey::Commit { sha, .. })) => s == sha,
                        (Selection::Stash(s), Some(DiffKey::Stash { sha, .. })) => s == sha,
                        _ => false,
                    };
                    if !keep_diff {
                        tab.diff = None;
                    }
                }
                tab.selected = sel.clone();
                match sel {
                    Selection::Commit(s) => self.request_details(i, &s),
                    Selection::Stash(s) => self.request_stash(i, &s),
                    _ => {}
                }
            }
            UiAction::RevealRef(full) => {
                if let Some(target) = self.tabs[i].find_ref(&full).map(|r| r.target.clone()) {
                    self.apply_repo_action(i, UiAction::RevealCommit(target));
                }
            }
            UiAction::RevealCommit(sha) => {
                let tab = &mut self.tabs[i];
                match tab.row_of_sha(&sha) {
                    Some(row) => {
                        tab.scroll_to_row = Some(row);
                        self.apply_repo_action(i, UiAction::Select(Selection::Commit(sha)));
                    }
                    None => tab.set_notice(format!("Commit {} is not loaded yet", &sha[..7.min(sha.len())]), "Scroll down to load older history.", false),
                }
            }
            UiAction::Run(op_list) => self.run_ops(i, op_list),
            UiAction::CheckoutRef(full) => {
                let tab = &self.tabs[i];
                let Some(r) = tab.find_ref(&full).cloned() else { return };
                let op = match r.kind {
                    RefKind::Local => {
                        if r.is_head {
                            return;
                        }
                        Op::Checkout { branch: r.name.clone() }
                    }
                    RefKind::Remote => {
                        let remote = r.remote.clone().unwrap_or_default();
                        let short = r.name.strip_prefix(&format!("{remote}/")).unwrap_or(&r.name).to_string();
                        let local_exists = tab.snapshot.as_ref().map(|s| s.locals().any(|l| l.name == short)).unwrap_or(false);
                        if local_exists {
                            Op::Checkout { branch: short }
                        } else {
                            Op::CheckoutRemote { remote_branch: r.name.clone(), local: short }
                        }
                    }
                    RefKind::Tag => Op::CheckoutDetached { sha: r.target.clone() },
                };
                self.run_ops(i, vec![op]);
            }
            UiAction::ShowDiff(key, title) => self.request_diff(i, key, title),
            UiAction::CloseDiff => self.tabs[i].diff = None,
            UiAction::LoadMore => self.load_more(i),
            UiAction::Refresh => self.refresh(i, true),
            UiAction::LoadRemoteHeads(remote) => {
                if let Some(info) = self.tabs[i].info.clone() {
                    self.worker.spawn(move |r| Msg::RemoteHeads { result: repo_heads(r, &info, &remote), remote });
                }
            }
            UiAction::Fetch => {
                let has_remote = self.tabs[i].snapshot.as_ref().map(|s| !s.remotes.is_empty()).unwrap_or(false);
                if has_remote {
                    self.run_ops(i, vec![Op::Fetch { remote: None }]);
                } else {
                    self.tabs[i].set_notice("This repository has no remotes", "Add one in Repository settings (gear icon).", true);
                }
            }
            UiAction::Pull(mode) => {
                let branch = self.tabs[i].current_branch().cloned();
                match branch {
                    Some(r) if r.upstream.is_some() => self.run_ops(i, vec![Op::Pull { mode }]),
                    Some(r) => self.tabs[i].set_notice(format!("{} has no upstream branch to pull from", r.name), "Set an upstream from the branch's menu, or push to publish it.", true),
                    None => self.tabs[i].set_notice("Cannot pull with a detached HEAD", "Check out a branch first.", true),
                }
            }
            UiAction::Push => {
                let tab = &self.tabs[i];
                let remotes: Vec<String> = tab.snapshot.as_ref().map(|s| s.remotes.iter().map(|r| r.name.clone()).collect()).unwrap_or_default();
                let tab_id = tab.id;
                match tab.current_branch().cloned() {
                    None => self.tabs[i].set_notice("Cannot push with a detached HEAD", "Create or check out a branch first.", true),
                    Some(r) => match &r.upstream {
                        Some(up) if !r.upstream_gone => {
                            let (remote, branch) = up.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or(("origin".into(), r.name.clone()));
                            self.run_ops(i, vec![Op::Push { remote, branch, set_upstream: false, force_with_lease: false }]);
                        }
                        _ => {
                            if remotes.is_empty() {
                                self.tabs[i].set_notice("No remote to push to", "Add a remote in Repository settings (gear icon).", true);
                            } else {
                                let remote = if remotes.iter().any(|x| x == "origin") { "origin".to_string() } else { remotes[0].clone() };
                                self.dialog = Some((Some(tab_id), Dialog::Publish { branch: r.name.clone(), remote }));
                            }
                        }
                    },
                }
            }
            UiAction::Commit => {
                let tab = &self.tabs[i];
                let mut message = tab.commit_summary.trim().to_string();
                if !tab.commit_body.trim().is_empty() {
                    message.push_str("\n\n");
                    message.push_str(tab.commit_body.trim_end());
                }
                if message.is_empty() {
                    return;
                }
                if tab.amend {
                    self.dialog = Some((Some(tab.id), Dialog::AmendConfirm { message }));
                } else {
                    self.run_ops(i, vec![Op::Commit { message, amend: false }]);
                }
            }
            UiAction::OpenTerminal => {
                if let Some(info) = &self.tabs[i].info {
                    open_terminal(&info.root, &self.settings.terminal_app);
                }
            }
            UiAction::OpenFile(rel) => {
                if let Some(info) = &self.tabs[i].info {
                    open_in_editor(&info.root.join(rel), &self.settings.editor_command);
                }
            }
            UiAction::RevealFile(rel) => {
                if let Some(info) = &self.tabs[i].info {
                    reveal(&info.root.join(rel));
                }
            }
            _ => {}
        }
    }
}
