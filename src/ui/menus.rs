//! Context menus shared by the graph and the sidebar.

use eframe::egui::Ui;

use super::actions::UiAction;
use super::dialogs::Dialog;
use super::state::{ContextTarget, DiffKey, RepoTab};
use crate::git::model::{RefKind, RepoOperation};
use crate::git::ops::{Op, PullMode, ResetMode};

fn item(ui: &mut Ui, enabled: bool, text: &str, actions: &mut Vec<UiAction>, action: UiAction) {
    if ui.add_enabled(enabled, eframe::egui::Button::new(text)).clicked() {
        actions.push(action);
        ui.close();
    }
}

pub fn context_menu(ui: &mut Ui, tab: &RepoTab, target: &ContextTarget, actions: &mut Vec<UiAction>) {
    ui.set_min_width(230.0);
    let idle = !tab.is_busy();
    let snap = tab.snapshot.as_ref();
    let in_op = snap.map(|s| s.operation != RepoOperation::None).unwrap_or(false);
    let cur = tab.current_branch().map(|r| r.name.clone());
    let cur_label = cur.clone().unwrap_or_else(|| "HEAD".into());
    match target {
        ContextTarget::Commit(sha) => {
            let short = &sha[..sha.len().min(7)];
            let commit = tab.row_of_sha(sha).and_then(|r| tab.commit_at(r)).cloned();
            let is_merge = commit.as_ref().map(|c| c.is_merge()).unwrap_or(false);
            let is_head = snap.and_then(|s| s.head_sha.as_deref()) == Some(sha.as_str());
            item(ui, idle, "Create branch here…", actions, UiAction::Dialog(Dialog::create_branch(sha, short)));
            item(ui, idle && !in_op, &format!("Checkout commit {short} (detached)"), actions, UiAction::Run(vec![Op::CheckoutDetached { sha: sha.clone() }]));
            ui.separator();
            item(ui, idle && !in_op && !is_head, &format!("Cherry-pick {short} onto {cur_label}"), actions, UiAction::Run(vec![Op::CherryPick { sha: sha.clone(), is_merge }]));
            item(ui, idle && !in_op, &format!("Revert {short}…"), actions, UiAction::Dialog(Dialog::confirm(
                "Revert commit",
                &format!("Create a new commit on {cur_label} that undoes the changes of {short}{}?", if is_merge { " (relative to its first parent)" } else { "" }),
                "Revert",
                vec![Op::Revert { sha: sha.clone(), is_merge }],
                false,
            )));
            item(ui, idle && !in_op && !is_head, &format!("Merge {short} into {cur_label}"), actions, UiAction::Run(vec![Op::Merge { from: sha.clone(), no_ff: false }]));
            item(ui, idle && !in_op && cur.is_some() && !is_head, &format!("Rebase {cur_label} onto {short}…"), actions, UiAction::Dialog(Dialog::confirm(
                "Rebase",
                &format!("Replay the commits of {cur_label} on top of {short}? This rewrites {cur_label}'s history."),
                "Rebase",
                vec![Op::Rebase { onto: sha.clone() }],
                false,
            )));
            ui.menu_button(format!("Reset {cur_label} to this commit"), |ui| {
                for (mode, text) in [(ResetMode::Soft, "Soft - keep all changes staged"), (ResetMode::Mixed, "Mixed - keep changes, unstage them"), (ResetMode::Hard, "Hard - discard all changes")] {
                    item(ui, idle && !in_op, text, actions, UiAction::Dialog(Dialog::Reset { target: sha.clone(), label: short.to_string(), branch: cur_label.clone(), mode }));
                }
            });
            ui.separator();
            item(ui, idle, "Create tag here…", actions, UiAction::Dialog(Dialog::create_tag(sha, short)));
            ui.separator();
            item(ui, true, "Copy commit SHA", actions, UiAction::Copy(sha.clone()));
            item(ui, true, "Copy short SHA", actions, UiAction::Copy(short.to_string()));
            if let Some(c) = &commit {
                item(ui, true, "Copy commit message", actions, UiAction::Copy(c.subject.clone()));
            }
        }
        ContextTarget::Ref(full) => {
            let Some(r) = tab.find_ref(full).cloned() else {
                ui.label("Reference no longer exists");
                return;
            };
            match r.kind {
                RefKind::Local => {
                    let is_cur = r.is_head;
                    item(ui, idle && !is_cur && !in_op, &format!("Checkout {}", r.name), actions, UiAction::CheckoutRef(r.full.clone()));
                    if !is_cur {
                        item(ui, idle && !in_op && cur.is_some(), &format!("Merge {} into {}", r.name, cur_label), actions, UiAction::Run(vec![Op::Merge { from: r.name.clone(), no_ff: false }]));
                        item(ui, idle && !in_op && cur.is_some(), &format!("Rebase {} onto {}…", cur_label, r.name), actions, UiAction::Dialog(Dialog::confirm(
                            "Rebase",
                            &format!("Replay the commits of {cur_label} on top of {}? This rewrites {cur_label}'s history.", r.name),
                            "Rebase",
                            vec![Op::Rebase { onto: r.name.clone() }],
                            false,
                        )));
                    } else {
                        item(ui, idle && !in_op && r.upstream.is_some(), "Pull (fast-forward if possible)", actions, UiAction::Pull(PullMode::Default));
                    }
                    item(ui, idle, &format!("Push {}", r.name), actions, if is_cur { UiAction::Push } else {
                        match &r.upstream {
                            Some(up) => {
                                let (remote, branch) = up.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or(("origin".into(), r.name.clone()));
                                UiAction::Run(vec![Op::Push { remote, branch, set_upstream: false, force_with_lease: false }])
                            }
                            None => UiAction::Dialog(Dialog::Publish { branch: r.name.clone(), remote: tab.snapshot.as_ref().and_then(|s| s.remotes.first()).map(|x| x.name.clone()).unwrap_or_else(|| "origin".into()) }),
                        }
                    });
                    item(ui, idle, "Set upstream…", actions, UiAction::Dialog(Dialog::SetUpstream { branch: r.name.clone(), upstream: r.upstream.clone().unwrap_or_default() }));
                    if let Some((rm, br)) = r.upstream.as_deref().and_then(|u| u.split_once('/')) {
                        item(ui, idle, &format!("Fetch upstream ({})", r.upstream.clone().unwrap_or_default()), actions, UiAction::Run(vec![Op::FetchBranch { remote: rm.to_string(), branch: br.to_string() }]));
                        item(ui, idle, "Unset upstream", actions, UiAction::Run(vec![Op::UnsetUpstream { branch: r.name.clone() }]));
                    }
                    ui.separator();
                    item(ui, idle, &format!("Create branch from {}…", r.name), actions, UiAction::Dialog(Dialog::create_branch(&r.target, &r.name)));
                    item(ui, idle, &format!("Rename {}…", r.name), actions, UiAction::Dialog(Dialog::RenameBranch { old: r.name.clone(), new: r.name.clone() }));
                    item(ui, idle && !is_cur, &format!("Delete {}…", r.name), actions, UiAction::Dialog(Dialog::delete_branch(&r)));
                    item(ui, idle, "Create tag here…", actions, UiAction::Dialog(Dialog::create_tag(&r.target, &r.name)));
                }
                RefKind::Remote => {
                    let remote = r.remote.clone().unwrap_or_default();
                    let branch = r.name.strip_prefix(&format!("{remote}/")).unwrap_or(&r.name).to_string();
                    item(ui, idle, "Fetch this branch", actions, UiAction::Run(vec![Op::FetchBranch { remote: remote.clone(), branch: branch.clone() }]));
                    item(ui, idle && !in_op, &format!("Checkout {branch}"), actions, UiAction::CheckoutRef(r.full.clone()));
                    item(ui, idle && !in_op && cur.is_some(), &format!("Merge {} into {}", r.name, cur_label), actions, UiAction::Run(vec![Op::Merge { from: r.name.clone(), no_ff: false }]));
                    item(ui, idle && !in_op && cur.is_some(), &format!("Rebase {} onto {}…", cur_label, r.name), actions, UiAction::Dialog(Dialog::confirm(
                        "Rebase",
                        &format!("Replay the commits of {cur_label} on top of {}? This rewrites {cur_label}'s history.", r.name),
                        "Rebase",
                        vec![Op::Rebase { onto: r.name.clone() }],
                        false,
                    )));
                    ui.separator();
                    item(ui, idle, &format!("Create branch from {}…", r.name), actions, UiAction::Dialog(Dialog::create_branch(&r.target, &r.name)));
                    item(ui, idle, &format!("Delete {} on the remote…", r.name), actions, UiAction::Dialog(Dialog::confirm(
                        "Delete remote branch",
                        &format!("Delete branch {branch} on remote {remote}? Anyone using it will lose access to it on the server."),
                        "Delete remote branch",
                        vec![Op::DeleteRemoteBranch { remote: remote.clone(), branch: branch.clone() }],
                        true,
                    )));
                }
                RefKind::Tag => {
                    item(ui, idle && !in_op, &format!("Checkout tag {} (detached)", r.name), actions, UiAction::Run(vec![Op::CheckoutDetached { sha: r.target.clone() }]));
                    item(ui, idle, &format!("Create branch from {}…", r.name), actions, UiAction::Dialog(Dialog::create_branch(&r.target, &r.name)));
                    if let Some(s) = snap {
                        for rem in &s.remotes {
                            item(ui, idle, &format!("Push tag to {}", rem.name), actions, UiAction::Run(vec![Op::PushTag { remote: rem.name.clone(), tag: r.name.clone() }]));
                        }
                    }
                    ui.separator();
                    item(ui, idle, &format!("Delete tag {}…", r.name), actions, UiAction::Dialog(Dialog::confirm("Delete tag", &format!("Delete local tag {}?", r.name), "Delete tag", vec![Op::DeleteTag { name: r.name.clone() }], true)));
                    if let Some(s) = snap {
                        for rem in &s.remotes {
                            item(ui, idle, &format!("Delete tag from {}…", rem.name), actions, UiAction::Dialog(Dialog::confirm(
                                "Delete remote tag",
                                &format!("Delete tag {} on remote {}?", r.name, rem.name),
                                "Delete remote tag",
                                vec![Op::DeleteRemoteTag { remote: rem.name.clone(), name: r.name.clone() }],
                                true,
                            )));
                        }
                    }
                }
            }
            ui.separator();
            item(ui, true, "Copy name", actions, UiAction::Copy(r.name.clone()));
            item(ui, true, "Copy commit SHA", actions, UiAction::Copy(r.target.clone()));
        }
        ContextTarget::Wip => {
            let st = snap.map(|s| &s.status);
            let has_unstaged = st.map(|s| !s.unstaged.is_empty()).unwrap_or(false);
            let has_staged = st.map(|s| !s.staged.is_empty()).unwrap_or(false);
            item(ui, idle && has_unstaged, "Stage all changes", actions, UiAction::Run(vec![Op::StageAll]));
            item(ui, idle && has_staged, "Unstage all changes", actions, UiAction::Run(vec![Op::UnstageAll { unborn: snap.and_then(|s| s.head_sha.as_ref()).is_none() }]));
            item(ui, idle, "Stash all changes…", actions, UiAction::Dialog(Dialog::Stash { message: String::new(), include_untracked: true }));
            ui.separator();
            item(ui, idle && has_unstaged, "Discard all unstaged changes…", actions, UiAction::Dialog(discard_all(tab)));
        }
        ContextTarget::File { path, staged, untracked, conflicted } => {
            let title = if *staged { "staged" } else { "unstaged" };
            item(ui, true, "Show diff", actions, UiAction::ShowDiff(if *conflicted { DiffKey::Conflict { path: path.clone() } } else { DiffKey::Work { path: path.clone(), staged: *staged } }, format!("{path} ({title})")));
            if *conflicted {
                item(ui, idle, "Mark resolved (stage)", actions, UiAction::Run(vec![Op::MarkResolved { paths: vec![path.clone()] }]));
                item(ui, idle, "Resolve using ours", actions, UiAction::Run(vec![Op::TakeSide { path: path.clone(), ours: true }]));
                item(ui, idle, "Resolve using theirs", actions, UiAction::Run(vec![Op::TakeSide { path: path.clone(), ours: false }]));
            } else if *staged {
                item(ui, idle, "Unstage file", actions, UiAction::Run(vec![Op::Unstage { paths: vec![path.clone()], unborn: snap.and_then(|s| s.head_sha.as_ref()).is_none() }]));
            } else {
                item(ui, idle, "Stage file", actions, UiAction::Run(vec![Op::Stage { paths: vec![path.clone()] }]));
                let op = if *untracked { Op::DiscardUntracked { paths: vec![path.clone()] } } else { Op::DiscardTracked { paths: vec![path.clone()] } };
                item(ui, idle, "Discard changes…", actions, UiAction::Dialog(Dialog::confirm(
                    "Discard changes",
                    &format!("{} {path}? This cannot be undone.", if *untracked { "Delete the untracked file" } else { "Discard all unstaged changes to" }),
                    "Discard",
                    vec![op],
                    true,
                )));
            }
            ui.separator();
            item(ui, true, "Open in editor", actions, UiAction::OpenFile(path.clone()));
            item(ui, true, "Show in Finder", actions, UiAction::RevealFile(path.clone()));
            item(ui, true, "Copy path", actions, UiAction::Copy(path.clone()));
        }
        ContextTarget::CommitFile { sha, path } => {
            item(ui, true, "Show diff", actions, UiAction::ShowDiff(DiffKey::Commit { sha: sha.clone(), path: path.clone() }, path.clone()));
            item(ui, true, "Open current version in editor", actions, UiAction::OpenFile(path.clone()));
            item(ui, true, "Copy path", actions, UiAction::Copy(path.clone()));
        }
        ContextTarget::Stash(sel) => {
            item(ui, idle, &format!("Apply {sel}"), actions, UiAction::Run(vec![Op::StashApply { selector: sel.clone() }]));
            item(ui, idle, &format!("Pop {sel}"), actions, UiAction::Run(vec![Op::StashPop { selector: sel.clone() }]));
            ui.separator();
            item(ui, idle, &format!("Drop {sel}…"), actions, UiAction::Dialog(Dialog::confirm("Drop stash", &format!("Delete {sel} permanently?"), "Drop stash", vec![Op::StashDrop { selector: sel.clone() }], true)));
        }
        ContextTarget::Remote(name) => {
            item(ui, idle, &format!("Fetch {name}"), actions, UiAction::Run(vec![Op::Fetch { remote: Some(name.clone()) }]));
            item(ui, idle, "Edit remotes…", actions, UiAction::Dialog(Dialog::remotes()));
            if let Some(r) = snap.and_then(|s| s.remotes.iter().find(|r| &r.name == name)) {
                item(ui, true, "Copy URL", actions, UiAction::Copy(r.fetch_url.clone()));
            }
        }
    }
}

pub fn discard_all(tab: &RepoTab) -> Dialog {
    let st = tab.snapshot.as_ref().map(|s| s.status.clone()).unwrap_or_default();
    let tracked: Vec<String> = st.unstaged.iter().filter(|f| f.kind != crate::git::model::ChangeKind::Untracked).map(|f| f.path.clone()).collect();
    let untracked: Vec<String> = st.unstaged.iter().filter(|f| f.kind == crate::git::model::ChangeKind::Untracked).map(|f| f.path.clone()).collect();
    let mut ops = Vec::new();
    if !tracked.is_empty() {
        ops.push(Op::DiscardTracked { paths: tracked.clone() });
    }
    if !untracked.is_empty() {
        ops.push(Op::DiscardUntracked { paths: untracked.clone() });
    }
    Dialog::confirm(
        "Discard all unstaged changes",
        &format!("Discard changes in {} tracked file(s) and delete {} untracked file(s)? Staged changes are kept. This cannot be undone.", tracked.len(), untracked.len()),
        "Discard all",
        ops,
        true,
    )
}
