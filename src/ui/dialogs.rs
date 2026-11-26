//! Modal dialogs. Destructive operations always pass through one of these.

use eframe::egui::{self, Color32, RichText, Ui};
use lucide_icons::Icon;

use super::actions::UiAction;
use super::state::RepoTab;
use super::theme::{self, Palette};
use crate::git::exec::GitRunner;
use crate::git::model::GitRef;
use crate::git::ops::{self, Op, ResetMode};

#[derive(Clone, Debug)]
pub enum Dialog {
    CreateBranch { start: String, start_label: String, name: String, checkout: bool },
    RenameBranch { old: String, new: String },
    DeleteBranch { name: String, force: bool, remote: Option<(String, String)>, delete_remote: bool },
    CreateTag { target: String, label: String, name: String, message: String },
    Reset { target: String, label: String, branch: String, mode: ResetMode },
    Confirm { title: String, body: String, confirm_label: String, ops: Vec<Op>, danger: bool },
    Stash { message: String, include_untracked: bool },
    Publish { branch: String, remote: String },
    PushRejected { remote: String, branch: String, understood: bool },
    SetUpstream { branch: String, upstream: String },
    Remotes {
        new_name: String,
        new_url: String,
        edits: Vec<(String, String)>,
        loaded: bool,
        /// Identity as loaded for a given refresh generation of the tab.
        identity: Option<(u64, crate::git::repo::Identity)>,
        id_name: String,
        id_email: String,
    },
    Clone { url: String, parent: String, name: String, branch: String, name_touched: bool },
    Init { parent: String, name: String, branch: String },
    AmendConfirm { message: String },
    FetchBranch { remote: String, branch: String, filter: String, server_heads: Option<Result<Vec<String>, String>>, loading: bool },
    Settings,
}

impl Dialog {
    pub fn create_branch(start: &str, label: &str) -> Self {
        Dialog::CreateBranch { start: start.to_string(), start_label: label.to_string(), name: String::new(), checkout: true }
    }
    pub fn create_tag(target: &str, label: &str) -> Self {
        Dialog::CreateTag { target: target.to_string(), label: label.to_string(), name: String::new(), message: String::new() }
    }
    pub fn delete_branch(r: &GitRef) -> Self {
        let remote = r.upstream.as_ref().and_then(|u| u.split_once('/')).map(|(a, b)| (a.to_string(), b.to_string()));
        Dialog::DeleteBranch { name: r.name.clone(), force: false, remote, delete_remote: false }
    }
    pub fn confirm(title: &str, body: &str, label: &str, ops: Vec<Op>, danger: bool) -> Self {
        Dialog::Confirm { title: title.into(), body: body.into(), confirm_label: label.into(), ops, danger }
    }
    pub fn remotes() -> Self {
        Dialog::Remotes { new_name: String::new(), new_url: String::new(), edits: Vec::new(), loaded: false, identity: None, id_name: String::new(), id_email: String::new() }
    }
    pub fn fetch_branch(remote: &str) -> Self {
        Dialog::FetchBranch { remote: remote.to_string(), branch: String::new(), filter: String::new(), server_heads: None, loading: false }
    }
    pub fn needs_repo(&self) -> bool {
        !matches!(self, Dialog::Clone { .. } | Dialog::Init { .. } | Dialog::Settings)
    }
}

pub enum Outcome {
    Keep,
    Close,
    /// Run these actions and close the dialog.
    Act(Vec<UiAction>),
    /// Run these actions and keep the dialog open (e.g. a background lookup).
    ActKeep(Vec<UiAction>),
}

fn title(ui: &mut Ui, ic: Icon, text: &str, pal: &Palette) {
    ui.horizontal(|ui| {
        ui.label(theme::icon(ic, 18.0).color(pal.accent));
        ui.label(RichText::new(text).size(16.0).strong().color(pal.text_strong));
    });
    ui.add_space(6.0);
}

fn buttons(ui: &mut Ui, ok_label: &str, ok_enabled: bool, danger: bool, pal: &Palette) -> (bool, bool) {
    ui.add_space(10.0);
    let mut ok = false;
    let mut cancel = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let fill = if danger { pal.red } else { pal.accent };
        let btn = egui::Button::new(RichText::new(ok_label).color(Color32::WHITE)).fill(fill).min_size(egui::vec2(90.0, 26.0));
        if ui.add_enabled(ok_enabled, btn).clicked() {
            ok = true;
        }
        if ui.add(egui::Button::new("Cancel").min_size(egui::vec2(80.0, 26.0))).clicked() {
            cancel = true;
        }
    });
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
    (ok || (enter && ok_enabled && !danger), cancel)
}

fn field(ui: &mut Ui, label: &str, value: &mut String, hint: &str, focus: bool) -> egui::Response {
    ui.label(RichText::new(label).small());
    let r = ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(f32::INFINITY));
    if focus && !r.has_focus() && ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    r
}

pub fn show(ctx: &egui::Context, dialog: &mut Dialog, tab: Option<&RepoTab>, runner: &GitRunner, settings: &mut crate::settings::Settings, pal: &Palette) -> Outcome {
    let mut outcome = Outcome::Keep;
    let modal = egui::Modal::new(egui::Id::new("gitsquid-dialog")).show(ctx, |ui| {
        ui.set_width(440.0);
        let snap = tab.and_then(|t| t.snapshot.as_ref());
        match dialog {
            Dialog::CreateBranch { start, start_label, name, checkout } => {
                title(ui, Icon::GitBranch, "Create branch", pal);
                ui.label(format!("Starting at {start_label}"));
                field(ui, "Branch name", name, "feature/my-change", true);
                let valid = ops::is_valid_ref_name(runner, name);
                let exists = snap.map(|s| s.locals().any(|r| &r.name == name)).unwrap_or(false);
                if !name.is_empty() && !valid {
                    ui.colored_label(pal.red, "Not a valid branch name.");
                } else if exists {
                    ui.colored_label(pal.red, "A branch with this name already exists.");
                }
                ui.checkbox(checkout, "Check out the new branch");
                let (ok, cancel) = buttons(ui, "Create branch", valid && !exists, false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::CreateBranch { name: name.trim().to_string(), start: start.clone(), checkout: *checkout }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::RenameBranch { old, new } => {
                title(ui, Icon::Pencil, &format!("Rename {old}"), pal);
                field(ui, "New name", new, "", true);
                let valid = ops::is_valid_ref_name(runner, new) && new != old;
                let (ok, cancel) = buttons(ui, "Rename", valid, false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::RenameBranch { old: old.clone(), new: new.trim().to_string() }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::DeleteBranch { name, force, remote, delete_remote } => {
                title(ui, Icon::Trash2, &format!("Delete branch {name}"), pal);
                ui.label("The branch reference is removed; commits reachable from other branches stay.");
                ui.checkbox(force, "Force delete even if it is not fully merged (-D)");
                if let Some((r, b)) = remote {
                    ui.checkbox(delete_remote, format!("Also delete {r}/{b} on the remote"));
                }
                let (ok, cancel) = buttons(ui, "Delete", true, true, pal);
                if ok {
                    let mut v = vec![Op::DeleteBranch { name: name.clone(), force: *force }];
                    if let (true, Some((r, b))) = (*delete_remote, remote.clone()) {
                        v.push(Op::DeleteRemoteBranch { remote: r, branch: b });
                    }
                    outcome = Outcome::Act(vec![UiAction::Run(v)]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::CreateTag { target, label, name, message } => {
                title(ui, Icon::Tag, "Create tag", pal);
                ui.label(format!("At {label}"));
                field(ui, "Tag name", name, "v1.2.0", true);
                ui.label(RichText::new("Message (optional - makes an annotated tag)").small());
                ui.add(egui::TextEdit::multiline(message).desired_rows(3).desired_width(f32::INFINITY));
                let valid = ops::is_valid_ref_name(runner, name) && !snap.map(|s| s.tags().any(|t| &t.name == name)).unwrap_or(false);
                let (ok, cancel) = buttons(ui, "Create tag", valid, false, pal);
                if ok {
                    let m = (!message.trim().is_empty()).then(|| message.clone());
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::CreateTag { name: name.trim().to_string(), target: target.clone(), message: m }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::Reset { target, label, branch, mode } => {
                title(ui, Icon::RotateCcw, &format!("Reset {branch} to {label}"), pal);
                ui.radio_value(mode, ResetMode::Soft, "Soft: move the branch, keep changes staged");
                ui.radio_value(mode, ResetMode::Mixed, "Mixed: move the branch, keep changes unstaged");
                ui.radio_value(mode, ResetMode::Hard, "Hard: move the branch and DISCARD all uncommitted changes");
                let dirty = snap.map(|s| !s.status.is_clean()).unwrap_or(false);
                if *mode == ResetMode::Hard {
                    ui.add_space(4.0);
                    ui.colored_label(pal.red, if dirty { "Warning: you have uncommitted changes. A hard reset deletes them permanently." } else { "Commits after this point stay reachable only through other branches or the reflog." });
                }
                let (ok, cancel) = buttons(ui, &format!("Reset ({})", &mode.flag()[2..]), true, *mode == ResetMode::Hard, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::Reset { target: target.clone(), mode: *mode }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::Confirm { title: t, body, confirm_label, ops, danger } => {
                title(ui, if *danger { Icon::TriangleAlert } else { Icon::CircleHelp }, t, pal);
                ui.label(body.as_str());
                let (ok, cancel) = buttons(ui, confirm_label, true, *danger, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(ops.clone())]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::AmendConfirm { message } => {
                title(ui, Icon::TriangleAlert, "Amend the last commit?", pal);
                ui.label("The last commit is replaced with a new one including the staged changes and this message. If it was already pushed, you will need to force-push.");
                let msg = message.clone();
                let (ok, cancel) = buttons(ui, "Amend", true, false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::Commit { message: msg, amend: true }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::Stash { message, include_untracked } => {
                title(ui, Icon::Archive, "Stash changes", pal);
                field(ui, "Message (optional)", message, "WIP on …", true);
                ui.checkbox(include_untracked, "Include untracked files");
                let (ok, cancel) = buttons(ui, "Stash", true, false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::StashSave { message: message.clone(), include_untracked: *include_untracked }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::Publish { branch, remote } => {
                title(ui, Icon::Upload, &format!("Publish {branch}"), pal);
                ui.label("This branch has no upstream yet. Push it and track the remote branch:");
                let remotes: Vec<String> = snap.map(|s| s.remotes.iter().map(|r| r.name.clone()).collect()).unwrap_or_default();
                if remotes.is_empty() {
                    ui.colored_label(pal.orange, "No remotes configured. Add one in Repository settings.");
                }
                egui::ComboBox::from_label("Remote").selected_text(remote.clone()).show_ui(ui, |ui| {
                    for r in &remotes {
                        ui.selectable_value(remote, r.clone(), r);
                    }
                });
                ui.label(RichText::new(format!("git push --set-upstream {remote} {branch}")).monospace().small());
                let (ok, cancel) = buttons(ui, "Publish", remotes.contains(remote), false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::Push { remote: remote.clone(), branch: branch.clone(), set_upstream: true, force_with_lease: false }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::PushRejected { remote, branch, understood } => {
                title(ui, Icon::TriangleAlert, "Push rejected", pal);
                ui.label(format!("{remote}/{branch} has commits that are not in your local {branch}."));
                ui.label("Recommended: Pull first (merge or rebase), then push again.");
                ui.add_space(6.0);
                ui.checkbox(understood, "I understand a force push overwrites the remote branch");
                let mut acts = None;
                ui.horizontal(|ui| {
                    if ui.button("Pull now").clicked() {
                        acts = Some(vec![UiAction::Pull(crate::git::ops::PullMode::Default)]);
                    }
                    if ui.add_enabled(*understood, egui::Button::new(RichText::new("Force push (with lease)").color(Color32::WHITE)).fill(pal.red)).clicked() {
                        acts = Some(vec![UiAction::Run(vec![Op::Push { remote: remote.clone(), branch: branch.clone(), set_upstream: false, force_with_lease: true }])]);
                    }
                    if ui.button("Cancel").clicked() {
                        outcome = Outcome::Close;
                    }
                });
                if let Some(a) = acts {
                    outcome = Outcome::Act(a);
                }
            }
            Dialog::SetUpstream { branch, upstream } => {
                title(ui, Icon::Link, &format!("Upstream of {branch}"), pal);
                let options: Vec<String> = snap.map(|s| s.remotes_refs().map(|r| r.name.clone()).collect()).unwrap_or_default();
                egui::ComboBox::from_label("Remote branch").selected_text(if upstream.is_empty() { "choose…".to_string() } else { upstream.clone() }).height(300.0).show_ui(ui, |ui| {
                    for o in &options {
                        ui.selectable_value(upstream, o.clone(), o);
                    }
                });
                let (ok, cancel) = buttons(ui, "Set upstream", options.contains(upstream), false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::SetUpstream { branch: branch.clone(), upstream: upstream.clone() }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::Remotes { new_name, new_url, edits, loaded, identity, id_name, id_email } => {
                ui.set_width(760.0);
                title(ui, Icon::Settings, "Repository settings", pal);
                let remotes = snap.map(|s| s.remotes.clone()).unwrap_or_default();
                if !*loaded {
                    *edits = remotes.iter().map(|r| (r.name.clone(), r.fetch_url.clone())).collect();
                    *loaded = true;
                }
                let mut acts: Vec<UiAction> = Vec::new();

                // ---- Remotes: one full-width URL field per remote ----------
                ui.label(RichText::new("Remotes").strong().color(pal.text_strong));
                ui.add_space(2.0);
                for (name, url) in edits.iter_mut() {
                    let orig = remotes.iter().find(|r| &r.name == name).map(|r| r.fetch_url.clone()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.add_sized([90.0, 24.0], egui::Label::new(RichText::new(name.as_str()).strong()).truncate());
                        let field_w = (ui.available_width() - 110.0).max(200.0);
                        // Single-line fields scroll horizontally, so long HTTPS
                        // and SSH URLs stay fully editable.
                        ui.add(egui::TextEdit::singleline(url).font(egui::TextStyle::Monospace).desired_width(field_w).hint_text("https://host/owner/repo.git or git@host:owner/repo.git"))
                            .on_hover_text(crate::redact::redact(&orig));
                        if ui.add_enabled(*url != orig && !url.trim().is_empty(), egui::Button::new("Save")).clicked() {
                            acts.push(UiAction::Run(vec![Op::SetRemoteUrl { name: name.clone(), url: url.trim().to_string() }]));
                        }
                        if ui.button(theme::icon(Icon::Trash2, 13.0)).on_hover_text("Remove remote").clicked() {
                            acts.push(UiAction::Dialog(Dialog::confirm("Remove remote", &format!("Remove remote {name}? Its remote-tracking branches are deleted locally."), "Remove", vec![Op::RemoveRemote { name: name.clone() }], true)));
                        }
                    });
                }
                if edits.is_empty() {
                    ui.label(RichText::new("No remotes yet.").color(pal.text_dim));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(new_name).hint_text("name, e.g. origin").desired_width(90.0));
                    let field_w = (ui.available_width() - 60.0).max(200.0);
                    ui.add(egui::TextEdit::singleline(new_url).font(egui::TextStyle::Monospace).hint_text("URL of the new remote").desired_width(field_w));
                    let ok = !new_name.trim().is_empty() && !new_url.trim().is_empty() && !remotes.iter().any(|r| r.name == new_name.trim());
                    if ui.add_enabled(ok, egui::Button::new("Add")).clicked() {
                        acts.push(UiAction::Run(vec![Op::AddRemote { name: new_name.trim().to_string(), url: new_url.trim().to_string() }]));
                    }
                });
                ui.label(RichText::new("HTTPS remotes use your Git credential helper; SSH remotes use your ssh-agent, keys, config and known_hosts.").small().color(pal.text_dim));

                // ---- Git identity (repository-local overrides) ---------------
                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new("Git Identity").strong().color(pal.text_strong));
                let gen = tab.map(|t| t.snap_gen).unwrap_or(0);
                if identity.as_ref().map(|(g, _)| *g != gen).unwrap_or(true) {
                    if let Some(info) = tab.and_then(|t| t.info.as_ref()) {
                        let id = crate::git::repo::identity(runner, info);
                        *id_name = id.name.local.clone().unwrap_or_default();
                        *id_email = id.email.local.clone().unwrap_or_default();
                        *identity = Some((gen, id));
                    }
                }
                if let Some((_, id)) = identity.clone() {
                    for (key, label, cv, buf) in [("user.name", "User name", &id.name, &mut *id_name), ("user.email", "User email", &id.email, &mut *id_email)] {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_sized([90.0, 20.0], egui::Label::new(RichText::new(label).strong()));
                            let effective = cv.effective.clone().unwrap_or_else(|| "(not set)".into());
                            ui.label(RichText::new(&effective).monospace().color(pal.text_strong));
                            let source = match (cv.scope.as_deref(), cv.is_local()) {
                                (None, _) => "not set in any scope".to_string(),
                                (_, true) => format!("set for this repository ({})", cv.origin.clone().unwrap_or_default().trim_start_matches("file:")),
                                (Some(s), false) => format!("inherited from {s} config ({})", cv.origin.clone().unwrap_or_default().trim_start_matches("file:")),
                            };
                            ui.label(RichText::new(source).small().color(if cv.is_local() { pal.accent } else { pal.text_dim }));
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(96.0);
                            let field_w = (ui.available_width() - 230.0).max(160.0);
                            ui.add(egui::TextEdit::singleline(buf).hint_text("local value for this repository").desired_width(field_w));
                            let changed = buf.trim() != cv.local.clone().unwrap_or_default();
                            let valid = !buf.trim().is_empty() && (key != "user.email" || buf.contains('@'));
                            if ui.add_enabled(changed && valid, egui::Button::new("Save locally")).on_hover_text(format!("git config --local {key} …")).clicked() {
                                acts.push(UiAction::Run(vec![Op::SetLocalConfig { key: key.to_string(), value: buf.trim().to_string() }]));
                            }
                            if ui.add_enabled(cv.local.is_some(), egui::Button::new("Remove override")).on_hover_text(format!("git config --local --unset {key} (use the inherited value again)")).clicked() {
                                acts.push(UiAction::Run(vec![Op::UnsetLocalConfig { key: key.to_string() }]));
                            }
                        });
                        if key == "user.email" && !buf.trim().is_empty() && !buf.contains('@') {
                            ui.colored_label(pal.orange, "That doesn't look like an email address.");
                        }
                    }
                    ui.label(RichText::new("Saving writes to this repository's .git/config only (git config --local). Your global Git configuration is never changed here.").small().color(pal.text_dim));
                }
                ui.add_space(8.0);
                if ui.button("Close").clicked() {
                    outcome = Outcome::Close;
                }
                if !acts.is_empty() {
                    outcome = Outcome::Act(acts);
                }
            }
            Dialog::FetchBranch { remote, branch, filter, server_heads, loading } => {
                ui.set_width(520.0);
                title(ui, Icon::CloudDownload, "Fetch a single branch", pal);
                ui.label(RichText::new("Downloads one branch's new commits and updates its remote-tracking branch. Nothing is checked out or merged.").small().color(pal.text_dim));
                ui.add_space(4.0);
                let remotes: Vec<String> = snap.map(|s| s.remotes.iter().map(|r| r.name.clone()).collect()).unwrap_or_default();
                let before = remote.clone();
                egui::ComboBox::from_label("Remote").selected_text(remote.clone()).show_ui(ui, |ui| {
                    for r in &remotes {
                        ui.selectable_value(remote, r.clone(), r);
                    }
                });
                if *remote != before {
                    *server_heads = None;
                }
                // Branches known locally (remote-tracking refs) plus, on
                // request, the server's current list.
                let prefix = format!("{remote}/");
                let mut names: Vec<String> = snap.map(|s| s.remotes_refs().filter_map(|r| r.name.strip_prefix(&prefix).map(str::to_string)).collect()).unwrap_or_default();
                if let Some(Ok(h)) = server_heads.as_ref() {
                    for n in h {
                        if !names.contains(n) {
                            names.push(n.clone());
                        }
                    }
                }
                names.sort();
                let mut acts: Vec<UiAction> = Vec::new();
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(filter).hint_text("Filter branches").desired_width(260.0));
                    let label = if *loading { "Listing…" } else { "List branches on server" };
                    if ui.add_enabled(!*loading && !remote.is_empty(), egui::Button::new(label)).on_hover_text(format!("git ls-remote --heads {remote}")).clicked() {
                        *loading = true;
                        acts.push(UiAction::LoadRemoteHeads(remote.clone()));
                    }
                });
                if let Some(Err(e)) = server_heads.as_ref() {
                    ui.colored_label(pal.red, format!("Could not list branches: {e}"));
                }
                let f = filter.to_lowercase();
                egui::Frame::new().fill(pal.input_bg).corner_radius(3.0).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(220.0).min_scrolled_height(220.0).auto_shrink([false, false]).show(ui, |ui| {
                        if names.is_empty() {
                            ui.label(RichText::new("  No known branches for this remote yet - list them from the server, or type a name below.").color(pal.text_dim));
                        }
                        for n in names.iter().filter(|n| f.is_empty() || n.to_lowercase().contains(&f)) {
                            let known = snap.map(|s| s.remotes_refs().any(|r| r.name == format!("{prefix}{n}"))).unwrap_or(false);
                            let text = if known { format!("{prefix}{n}") } else { format!("{prefix}{n}   (new on server)") };
                            if ui.selectable_label(branch == n, text).clicked() {
                                *branch = n.clone();
                            }
                        }
                    });
                });
                field(ui, "Branch to fetch", branch, "feature/payment", false);
                let valid = !remote.is_empty() && ops::is_valid_ref_name(runner, branch);
                ui.label(RichText::new(format!("git fetch {remote} refs/heads/{}", branch.trim())).monospace().small().color(pal.text_dim));
                let (ok, cancel) = buttons(ui, "Fetch branch", valid, false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::Run(vec![Op::FetchBranch { remote: remote.clone(), branch: branch.trim().to_string() }])]);
                } else if cancel {
                    outcome = Outcome::Close;
                } else if !acts.is_empty() {
                    outcome = Outcome::ActKeep(acts);
                }
            }
            Dialog::Clone { url, parent, name, branch, name_touched } => {
                title(ui, Icon::Download, "Clone a repository", pal);
                let before = url.clone();
                field(ui, "Repository URL (HTTPS or SSH)", url, "https://github.com/owner/repo.git  or  git@github.com:owner/repo.git", true);
                if *url != before && !*name_touched {
                    *name = ops::repo_name_from_url(url);
                }
                ui.label(RichText::new("Where to clone to").small());
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(parent).desired_width(320.0));
                    if ui.button("Browse…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_directory(parent.as_str()).pick_folder() {
                            *parent = p.to_string_lossy().into_owned();
                        }
                    }
                });
                if field(ui, "Folder name", name, "", false).changed() {
                    *name_touched = true;
                }
                field(ui, "Branch (optional)", branch, "default branch", false);
                let dest = std::path::Path::new(parent.as_str()).join(name.as_str());
                let exists = dest.exists() && std::fs::read_dir(&dest).map(|mut d| d.next().is_some()).unwrap_or(true);
                ui.label(RichText::new(format!("Full path: {}", dest.display())).small().color(pal.text_dim));
                if exists {
                    ui.colored_label(pal.red, "That folder already exists and is not empty.");
                }
                ui.label(RichText::new("Private repositories use your existing SSH keys / agent or Git credential helper. If credentials are needed, a system prompt appears.").small().color(pal.text_dim));
                let ok_enabled = !url.trim().is_empty() && !name.trim().is_empty() && !parent.trim().is_empty() && !exists;
                let (ok, cancel) = buttons(ui, "Clone", ok_enabled, false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::StartClone { url: url.trim().to_string(), dest: dest.to_string_lossy().into_owned(), branch: branch.trim().to_string() }]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::Init { parent, name, branch } => {
                title(ui, Icon::FolderPlus, "Create a new repository", pal);
                ui.label(RichText::new("Location").small());
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(parent).desired_width(320.0));
                    if ui.button("Browse…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_directory(parent.as_str()).pick_folder() {
                            *parent = p.to_string_lossy().into_owned();
                        }
                    }
                });
                field(ui, "Name", name, "my-project", true);
                field(ui, "Initial branch", branch, "main", false);
                let dest = std::path::Path::new(parent.as_str()).join(name.as_str());
                let is_repo = dest.join(".git").exists();
                if is_repo {
                    ui.colored_label(pal.orange, "That folder is already a Git repository - use Open instead.");
                }
                let (ok, cancel) = buttons(ui, "Create repository", !name.trim().is_empty() && !is_repo, false, pal);
                if ok {
                    outcome = Outcome::Act(vec![UiAction::StartInit { path: dest.to_string_lossy().into_owned(), branch: branch.clone() }]);
                } else if cancel {
                    outcome = Outcome::Close;
                }
            }
            Dialog::Settings => {
                // About GitSquid.
                ui.horizontal(|ui| {
                    if let Some(tex) = crate::branding::logo_texture(ui.ctx()) {
                        let sz = tex.size_vec2();
                        ui.add(egui::Image::new((tex.id(), egui::vec2(56.0 * sz.x / sz.y, 56.0))));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(crate::branding::APP_NAME).size(20.0).strong().color(pal.text_strong));
                        ui.label(RichText::new(format!("Version {}", crate::branding::VERSION)).color(pal.text));
                        ui.label(RichText::new(format!("Identifier {}", crate::branding::APP_ID)).small().color(pal.text_dim));
                    });
                });
                ui.separator();
                title(ui, Icon::Settings, "Preferences", pal);
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    ui.selectable_value(&mut settings.theme, crate::settings::ThemeChoice::Dark, "Dark");
                    ui.selectable_value(&mut settings.theme, crate::settings::ThemeChoice::Light, "Light");
                });
                ui.horizontal(|ui| {
                    ui.label("Zoom");
                    ui.add(egui::Slider::new(&mut settings.zoom, 0.7..=1.6).step_by(0.05));
                });
                ui.horizontal(|ui| {
                    ui.label("Terminal app");
                    ui.text_edit_singleline(&mut settings.terminal_app);
                });
                ui.horizontal(|ui| {
                    ui.label("Editor command");
                    ui.add(egui::TextEdit::singleline(&mut settings.editor_command).hint_text("empty = system default (e.g. code --wait)"));
                });
                ui.horizontal(|ui| {
                    ui.label("Commits per page");
                    ui.add(egui::DragValue::new(&mut settings.graph.page_size).range(crate::settings::COMMIT_COUNT_MINIMUM..=100_000).speed(100));
                });
                ui.label(RichText::new(format!("Git: {}", runner.version().unwrap_or_else(|| "not found".into()))).small().color(pal.text_dim));
                ui.label(RichText::new(format!("Git binary: {}", runner.git_path().display())).small().color(pal.text_dim));
                ui.label(RichText::new(format!("Settings file: {}", crate::settings::Settings::path().display())).small().color(pal.text_dim));
                ui.add_space(8.0);
                if ui.button("Close").clicked() {
                    outcome = Outcome::Close;
                }
            }
        }
    });
    if matches!(outcome, Outcome::Keep) && modal.should_close() {
        outcome = Outcome::Close;
    }
    outcome
}
