//! Right panel (commit details / staging area) and the diff viewer.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use lucide_icons::Icon;

use super::actions::UiAction;
use super::dialogs::Dialog;
use super::state::{ContextTarget, DiffKey, RepoTab, Selection};
use super::theme::{self, Palette};
use crate::git::model::{ChangeKind, FileChange, GitRef, RefKind, RepoOperation};
use crate::git::ops::Op;

pub fn kind_style(k: ChangeKind, pal: &Palette) -> (Icon, Color32) {
    match k {
        ChangeKind::Modified | ChangeKind::TypeChanged => (Icon::Pencil, pal.orange),
        ChangeKind::Added | ChangeKind::Copied => (Icon::Plus, pal.green),
        ChangeKind::Untracked => (Icon::Plus, pal.green),
        ChangeKind::Deleted => (Icon::Minus, pal.red),
        ChangeKind::Renamed => (Icon::ArrowRight, pal.accent),
        ChangeKind::Conflicted => (Icon::TriangleAlert, pal.red),
    }
}

/// One file row: icon, dimmed folder + bright file name, optional hover button.
fn file_row(ui: &mut Ui, f: &FileChange, selected: bool, button: Option<(&str, Icon)>, pal: &Palette) -> (egui::Response, bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 2.0, pal.selection);
    } else if resp.hovered() {
        p.rect_filled(rect, 2.0, pal.hover);
    }
    let (ic, col) = kind_style(f.kind, pal);
    p.text(pos2(rect.left() + 12.0, rect.center().y), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(12.0), col);
    let (dir, name) = match f.path.rfind('/') {
        Some(i) => (&f.path[..=i], &f.path[i + 1..]),
        None => ("", f.path.as_str()),
    };
    let right_pad = if button.is_some() && resp.hovered() { 80.0 } else { 6.0 };
    let tr = Rect::from_min_max(pos2(rect.left() + 26.0, rect.top()), pos2(rect.right() - right_pad, rect.bottom()));
    let mut job = egui::text::LayoutJob::default();
    if let Some(o) = &f.orig_path {
        job.append(&format!("{o} → "), 0.0, egui::TextFormat::simple(FontId::proportional(12.5), pal.text_faint));
    }
    job.append(dir, 0.0, egui::TextFormat::simple(FontId::proportional(12.5), pal.text_dim));
    job.append(name, 0.0, egui::TextFormat::simple(FontId::proportional(12.5), pal.text_strong));
    job.wrap = egui::text::TextWrapping::truncate_at_width(tr.width().max(10.0));
    let galley = p.layout_job(job);
    p.galley(pos2(tr.left(), tr.center().y - galley.size().y / 2.0), galley, pal.text);
    let mut clicked_button = false;
    if let (Some((label, bic)), true) = (button, resp.hovered() || ui.rect_contains_pointer(rect)) {
        let br = Rect::from_min_size(pos2(rect.right() - 76.0, rect.top() + 2.0), vec2(72.0, 20.0));
        let bresp = ui.interact(br, resp.id.with("btn"), Sense::click());
        let fill = if bresp.hovered() { pal.accent } else { theme::with_alpha(pal.accent, 160) };
        ui.painter().rect_filled(br, 3.0, fill);
        ui.painter().text(pos2(br.left() + 12.0, br.center().y), Align2::CENTER_CENTER, theme::icon_str(bic), theme::icon_font(11.0), Color32::WHITE);
        ui.painter().text(pos2(br.left() + 22.0, br.center().y), Align2::LEFT_CENTER, label, FontId::proportional(11.5), Color32::WHITE);
        clicked_button = bresp.clicked();
    }
    (resp, clicked_button)
}

fn ref_chip(ui: &mut Ui, r: &GitRef, pal: &Palette) {
    let ic = match r.kind {
        RefKind::Local => Icon::Laptop,
        RefKind::Remote => Icon::Cloud,
        RefKind::Tag => Icon::Tag,
    };
    let font = FontId::proportional(12.0);
    let name_width = ui.painter().layout_no_wrap(r.name.clone(), font.clone(), pal.text).size().x;
    let width = (name_width + 28.0).min(ui.max_rect().width());
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 21.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, pal.panel_bg2);
    ui.painter().text(rect.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, theme::icon_str(ic), theme::icon_font(11.0), pal.text_dim);
    super::graph_view::text_in(ui.painter(), rect.with_min_x(rect.left() + 21.0).with_max_x(rect.right() - 6.0), &r.name, font, pal.text);
    resp.on_hover_text(&r.full);
}

pub fn show(ui: &mut Ui, tab: &mut RepoTab, pal: &Palette, actions: &mut Vec<UiAction>) {
    if let Some(snap) = &tab.snapshot {
        if snap.operation != RepoOperation::None {
            operation_banner(ui, tab, pal, actions);
        }
    }
    match tab.selected.clone() {
        Selection::Wip => staging(ui, tab, pal, actions),
        Selection::Stash(sha) => stash_panel(ui, tab, &sha, pal, actions),
        Selection::Commit(sha) => commit_details(ui, tab, &sha, pal, actions),
        Selection::None => {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(theme::icon(Icon::GitCommitHorizontal, 28.0).color(pal.text_faint));
                ui.label(RichText::new("Select a commit to see its details").color(pal.text_dim));
            });
        }
    }
}

/// Stash details: reference, message, branch, time, comparison mode, files
/// and explicit Apply / Pop / Drop buttons. Inspecting never touches the
/// working tree.
fn stash_panel(ui: &mut Ui, tab: &mut RepoTab, sha: &str, pal: &Palette, actions: &mut Vec<UiAction>) {
    use crate::git::repo::{StashCompare, StashPart};
    let Some(entry) = tab.snapshot.as_ref().and_then(|s| s.stashes.iter().find(|x| x.sha == sha)).cloned() else {
        ui.label(RichText::new("This stash no longer exists.").color(pal.text_dim));
        return;
    };
    ui.horizontal(|ui| {
        ui.label(theme::icon(Icon::Archive, 15.0).color(pal.accent));
        ui.label(RichText::new(&entry.selector).monospace().strong().color(pal.text_strong));
        if ui.small_button(theme::icon(Icon::Copy, 12.0)).on_hover_text("Copy stash commit SHA").clicked() {
            actions.push(UiAction::Copy(sha.to_string()));
        }
    });
    ui.add_space(6.0);
    egui::Frame::new().fill(pal.input_bg).corner_radius(4.0).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&entry.message).size(15.0).color(pal.text_strong)).wrap());
    });
    ui.add_space(6.0);
    let details = match tab.stash_details.get(sha) {
        None => {
            ui.spinner();
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(pal.red, format!("Could not read the stash: {e}"));
            return;
        }
        Some(Ok(d)) => d.clone(),
    };
    egui::Grid::new("stash-meta").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
        ui.label(RichText::new("Branch").color(pal.text_dim));
        ui.label(details.branch.clone().unwrap_or_else(|| "unknown".into()));
        ui.end_row();
        ui.label(RichText::new("Created").color(pal.text_dim));
        ui.label(super::graph_view::format_time(details.time, true));
        ui.end_row();
        ui.label(RichText::new("Based on").color(pal.text_dim));
        if ui.link(RichText::new(&details.base[..details.base.len().min(7)]).monospace()).on_hover_text("Show the commit this stash was made on").clicked() {
            actions.push(UiAction::RevealCommit(details.base.clone()));
        }
        ui.end_row();
    });
    ui.add_space(6.0);
    // Comparison mode: two different questions, clearly labelled.
    ui.label(RichText::new("Compare").small().color(pal.text_dim));
    let before = tab.stash_compare;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut tab.stash_compare, StashCompare::Original, "Stash Changes (Original)").on_hover_text("What the stash changed, relative to the commit it was made on");
        ui.selectable_value(&mut tab.stash_compare, StashCompare::CurrentBranch, "Compare Against Current Branch").on_hover_text("How the stashed files differ from your current HEAD");
    });
    let open_path = match &tab.diff {
        Some(dv) => match &dv.key {
            DiffKey::Stash { sha: s, path, .. } if s == sha => Some(path.clone()),
            _ => None,
        },
        None => None,
    };
    if before != tab.stash_compare {
        if let Some(p) = &open_path {
            actions.push(UiAction::ShowDiff(DiffKey::Stash { sha: sha.to_string(), path: p.clone(), compare: tab.stash_compare }, format!("{p} ({})", entry.selector)));
        }
    }
    ui.add_space(6.0);
    let idle = !tab.is_busy();
    ui.horizontal(|ui| {
        if ui.add_enabled(idle, egui::Button::new("Apply")).on_hover_text(format!("git stash apply {} (keeps the stash)", entry.selector)).clicked() {
            actions.push(UiAction::Run(vec![Op::StashApply { selector: entry.selector.clone() }]));
        }
        if ui.add_enabled(idle, egui::Button::new("Pop")).on_hover_text(format!("git stash pop {} (applies, then removes the stash)", entry.selector)).clicked() {
            actions.push(UiAction::Run(vec![Op::StashPop { selector: entry.selector.clone() }]));
        }
        if ui.add_enabled(idle, egui::Button::new(RichText::new("Drop…").color(pal.red))).clicked() {
            actions.push(UiAction::Dialog(Dialog::confirm("Drop stash", &format!("Delete {} permanently?", entry.selector), "Drop stash", vec![Op::StashDrop { selector: entry.selector.clone() }], true)));
        }
    });
    ui.add_space(6.0);
    ui.separator();
    let tracked: Vec<_> = details.files.iter().filter(|f| f.part != StashPart::Untracked).cloned().collect();
    let untracked: Vec<_> = details.files.iter().filter(|f| f.part == StashPart::Untracked).cloned().collect();
    egui::ScrollArea::vertical().id_salt(("stash-files", sha.to_string())).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (title, list) in [("Changes", &tracked), ("Untracked files", &untracked)] {
            if list.is_empty() {
                continue;
            }
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{title} ({})", list.len())).strong().color(pal.text));
            ui.add_space(2.0);
            for f in list.iter() {
                let (resp, _) = file_row(ui, &f.file, open_path.as_deref() == Some(f.file.path.as_str()), None, pal);
                let tag = match f.part {
                    StashPart::Tracked { staged: true } => "staged",
                    StashPart::Tracked { staged: false } => "unstaged",
                    StashPart::Untracked => "untracked",
                };
                ui.painter().text(pos2(resp.rect.right() - 8.0, resp.rect.center().y), Align2::RIGHT_CENTER, tag, FontId::proportional(11.0), pal.text_faint);
                if resp.clicked() {
                    actions.push(UiAction::ShowDiff(DiffKey::Stash { sha: sha.to_string(), path: f.file.path.clone(), compare: tab.stash_compare }, format!("{} ({})", f.file.path, entry.selector)));
                }
            }
        }
        if details.files.is_empty() {
            ui.label(RichText::new("This stash holds no file changes.").color(pal.text_dim));
        }
    });
}

fn operation_banner(ui: &mut Ui, tab: &RepoTab, pal: &Palette, actions: &mut Vec<UiAction>) {
    let snap = tab.snapshot.as_ref().unwrap();
    let conflicts = snap.status.conflicted.len();
    egui::Frame::new().fill(theme::with_alpha(pal.orange, 40)).stroke(Stroke::new(1.0, pal.orange)).corner_radius(4.0).inner_margin(8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::icon(Icon::TriangleAlert, 15.0).color(pal.orange));
            ui.label(RichText::new(format!("{} in progress", snap.operation.label())).strong().color(pal.text_strong));
        });
        if !snap.operation_detail.is_empty() {
            ui.label(RichText::new(&snap.operation_detail).small().color(pal.text_dim));
        }
        if conflicts > 0 {
            ui.label(RichText::new(format!("{conflicts} conflicted file(s). Resolve them, then mark resolved (stage).")).color(pal.text));
        } else {
            ui.label(RichText::new("No conflicts left. You can continue.").color(pal.text));
        }
        let idle = !tab.is_busy();
        ui.horizontal(|ui| {
            let (cont, abort, skip) = match snap.operation {
                RepoOperation::Merge => (Some(Op::ContinueMerge), Some(Op::AbortMerge), None),
                RepoOperation::Rebase => (Some(Op::ContinueRebase), Some(Op::AbortRebase), Some(Op::SkipRebase)),
                RepoOperation::CherryPick => (Some(Op::ContinueCherryPick), Some(Op::AbortCherryPick), None),
                RepoOperation::Revert => (Some(Op::ContinueRevert), Some(Op::AbortRevert), None),
                _ => (None, None, None),
            };
            if let Some(op) = cont {
                let label = if snap.operation == RepoOperation::Merge { "Commit merge" } else { "Continue" };
                if ui.add_enabled(idle && conflicts == 0, egui::Button::new(RichText::new(label).color(Color32::WHITE)).fill(pal.green)).clicked() {
                    actions.push(UiAction::Run(vec![op]));
                }
            }
            if let Some(op) = skip {
                if ui.add_enabled(idle, egui::Button::new("Skip commit")).clicked() {
                    actions.push(UiAction::Run(vec![op]));
                }
            }
            if let Some(op) = abort {
                if ui.add_enabled(idle, egui::Button::new(RichText::new("Abort").color(Color32::WHITE)).fill(pal.red)).clicked() {
                    actions.push(UiAction::Dialog(Dialog::confirm(
                        &format!("Abort {}", snap.operation.label().to_lowercase()),
                        "Stop the operation and return the branch to the state before it started? Conflict resolutions made so far are lost.",
                        "Abort",
                        vec![op],
                        true,
                    )));
                }
            }
        });
    });
    ui.add_space(6.0);
}

fn commit_details(ui: &mut Ui, tab: &mut RepoTab, sha: &str, pal: &Palette, actions: &mut Vec<UiAction>) {
    let Some(d) = tab.details.get(sha).cloned() else {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.spinner());
        return;
    };
    let short = &sha[..sha.len().min(7)];
    ui.horizontal(|ui| {
        ui.label(RichText::new("commit:").color(pal.text_dim));
        ui.label(RichText::new(short).monospace().color(pal.text_strong));
        if ui.small_button(theme::icon(Icon::Copy, 12.0)).on_hover_text("Copy full SHA").clicked() {
            actions.push(UiAction::Copy(sha.to_string()));
        }
    });
    ui.add_space(6.0);
    let (summary, body) = d.message.split_once('\n').map(|(a, b)| (a.to_string(), b.trim().to_string())).unwrap_or((d.message.clone(), String::new()));
    egui::Frame::new().fill(pal.input_bg).corner_radius(4.0).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&summary).size(16.0).color(pal.text_strong)).wrap());
        if !body.is_empty() {
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("commit-body").max_height(140.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&body).color(pal.text)).wrap().selectable(true));
            });
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        ui.painter().rect_filled(rect, 4.0, theme::author_color(&d.email));
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, theme::initials(&d.author), FontId::proportional(14.0), Color32::WHITE);
        ui.vertical(|ui| {
            ui.label(RichText::new(&d.author).color(pal.text_strong)).on_hover_text(&d.email);
            ui.label(RichText::new(format!("authored {}", super::graph_view::format_time(d.time, true))).small().color(pal.text_dim));
            if d.committer != d.author || d.commit_time != d.time {
                ui.label(RichText::new(format!("committed by {} {}", d.committer, super::graph_view::format_time(d.commit_time, true))).small().color(pal.text_faint));
            }
        });
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(if d.parents.len() > 1 { "parents:" } else { "parent:" }).color(pal.text_dim));
        if d.parents.is_empty() {
            ui.label(RichText::new("none (root commit)").color(pal.text_faint));
        }
        for p in &d.parents {
            if ui.link(RichText::new(&p[..7]).monospace()).on_hover_text("Select parent").clicked() {
                actions.push(UiAction::RevealCommit(p.clone()));
            }
        }
    });
    // References at this commit.
    if let (Some(snap), Some(idx)) = (&tab.snapshot, tab.refs_at.get(sha)) {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for &i in idx {
                ref_chip(ui, &snap.refs[i], pal);
            }
        });
    }
    ui.add_space(8.0);
    ui.separator();
    let counts = |k: ChangeKind| d.files.iter().filter(|f| f.kind == k).count();
    ui.horizontal(|ui| {
        for (k, word) in [(ChangeKind::Modified, "modified"), (ChangeKind::Added, "added"), (ChangeKind::Deleted, "deleted"), (ChangeKind::Renamed, "renamed")] {
            let n = counts(k);
            if n > 0 {
                let (ic, col) = kind_style(k, pal);
                ui.label(theme::icon(ic, 12.0).color(col));
                ui.label(RichText::new(format!("{n} {word}")).color(pal.text));
            }
        }
        if d.files.is_empty() {
            ui.label(RichText::new(if d.parents.len() > 1 { "No changes against the first parent" } else { "No file changes" }).color(pal.text_dim));
        }
    });
    if d.parents.len() > 1 {
        ui.label(RichText::new("Merge commit: changes shown against the first parent.").small().color(pal.text_faint));
    }
    ui.add_space(4.0);
    let open_path = match &tab.diff {
        Some(dv) => match &dv.key {
            DiffKey::Commit { sha: s, path } if s == sha => Some(path.clone()),
            _ => None,
        },
        None => None,
    };
    egui::ScrollArea::vertical().id_salt(("commit-files", sha.to_string())).auto_shrink([false, false]).show(ui, |ui| {
        for f in &d.files {
            let (resp, _) = file_row(ui, f, open_path.as_deref() == Some(f.path.as_str()), None, pal);
            if resp.clicked() {
                actions.push(UiAction::ShowDiff(DiffKey::Commit { sha: sha.to_string(), path: f.path.clone() }, f.path.clone()));
            }
            let target = ContextTarget::CommitFile { sha: sha.to_string(), path: f.path.clone() };
            resp.context_menu(|ui| super::menus::context_menu(ui, tab, &target, actions));
        }
    });
}

fn staging(ui: &mut Ui, tab: &mut RepoTab, pal: &Palette, actions: &mut Vec<UiAction>) {
    let Some(snap) = tab.snapshot.clone() else { return };
    let st = &snap.status;
    let idle = !tab.is_busy();
    let unborn = snap.head_sha.is_none();
    let branch = tab.branch_label().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(theme::icon(Icon::FilePen, 15.0).color(pal.orange));
        ui.label(RichText::new(format!("{} file change(s) on ", st.total())).color(pal.text));
        ui.add(egui::Label::new(RichText::new(&branch).strong().color(pal.text_strong)).truncate()).on_hover_text(&branch);
    });
    ui.add_space(6.0);
    let open = match &tab.diff {
        Some(dv) => match &dv.key {
            DiffKey::Work { path, staged } => Some((path.clone(), *staged)),
            DiffKey::Conflict { path } => Some((path.clone(), false)),
            _ => None,
        },
        None => None,
    };
    let avail = ui.available_height();
    let list_h = ((avail - 230.0) / 2.0).max(90.0);

    // Conflicts.
    if !st.conflicted.is_empty() {
        ui.horizontal(|ui| {
            ui.label(theme::icon(Icon::TriangleAlert, 13.0).color(pal.red));
            ui.label(RichText::new(format!("Conflicted files ({})", st.conflicted.len())).strong().color(pal.red));
        });
        for f in &st.conflicted {
            let (resp, clicked) = file_row(ui, f, open.as_ref().map(|(p, _)| p == &f.path).unwrap_or(false), Some(("Resolved", Icon::Check)), pal);
            if clicked {
                actions.push(UiAction::Run(vec![Op::MarkResolved { paths: vec![f.path.clone()] }]));
            } else if resp.clicked() {
                actions.push(UiAction::ShowDiff(DiffKey::Conflict { path: f.path.clone() }, format!("{} (conflict)", f.path)));
            }
            let resp = resp.on_hover_text("Click to inspect, double-click to open in your editor");
            if resp.double_clicked() {
                actions.push(UiAction::OpenFile(f.path.clone()));
            }
            let target = ContextTarget::File { path: f.path.clone(), staged: false, untracked: false, conflicted: true };
            resp.context_menu(|ui| super::menus::context_menu(ui, tab, &target, actions));
        }
        ui.add_space(6.0);
    }

    // Unstaged.
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Unstaged Files ({})", st.unstaged.len())).strong().color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(idle && !st.unstaged.is_empty(), egui::Button::new(RichText::new("Stage all changes").color(Color32::WHITE)).fill(pal.green)).on_hover_text("⌘⇧S").clicked() {
                actions.push(UiAction::Run(vec![Op::StageAll]));
            }
        });
    });
    egui::Frame::new().fill(pal.input_bg).corner_radius(3.0).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("unstaged").max_height(list_h).min_scrolled_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if st.unstaged.is_empty() {
                ui.label(RichText::new("  No unstaged changes").color(pal.text_faint));
            }
            for f in &st.unstaged {
                let sel = open.as_ref().map(|(p, s)| p == &f.path && !s).unwrap_or(false);
                let (resp, clicked) = file_row(ui, f, sel, Some(("Stage", Icon::Plus)), pal);
                if clicked && idle {
                    actions.push(UiAction::Run(vec![Op::Stage { paths: vec![f.path.clone()] }]));
                } else if resp.clicked() {
                    actions.push(UiAction::ShowDiff(DiffKey::Work { path: f.path.clone(), staged: false }, format!("{} (unstaged)", f.path)));
                }
                let target = ContextTarget::File { path: f.path.clone(), staged: false, untracked: f.kind == ChangeKind::Untracked, conflicted: false };
                resp.context_menu(|ui| super::menus::context_menu(ui, tab, &target, actions));
            }
        });
    });
    ui.add_space(8.0);

    // Staged.
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Staged Files ({})", st.staged.len())).strong().color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(idle && !st.staged.is_empty(), egui::Button::new("Unstage all")).on_hover_text("⌘⇧U").clicked() {
                actions.push(UiAction::Run(vec![Op::UnstageAll { unborn }]));
            }
        });
    });
    egui::Frame::new().fill(pal.input_bg).corner_radius(3.0).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("staged").max_height(list_h).min_scrolled_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if st.staged.is_empty() {
                ui.label(RichText::new("  Nothing staged yet").color(pal.text_faint));
            }
            for f in &st.staged {
                let sel = open.as_ref().map(|(p, s)| p == &f.path && *s).unwrap_or(false);
                let (resp, clicked) = file_row(ui, f, sel, Some(("Unstage", Icon::Minus)), pal);
                if clicked && idle {
                    actions.push(UiAction::Run(vec![Op::Unstage { paths: vec![f.path.clone()], unborn }]));
                } else if resp.clicked() {
                    actions.push(UiAction::ShowDiff(DiffKey::Work { path: f.path.clone(), staged: true }, format!("{} (staged)", f.path)));
                }
                let target = ContextTarget::File { path: f.path.clone(), staged: true, untracked: false, conflicted: false };
                resp.context_menu(|ui| super::menus::context_menu(ui, tab, &target, actions));
            }
        });
    });
    ui.add_space(10.0);

    // Commit message.
    ui.label(RichText::new("Commit").strong().color(pal.text));
    let summary = ui.add(egui::TextEdit::singleline(&mut tab.commit_summary).hint_text("Summary").desired_width(f32::INFINITY).id(egui::Id::new(("commit-summary", tab.id))));
    if tab.focus_commit_box {
        summary.request_focus();
        tab.focus_commit_box = false;
    }
    let n = tab.commit_summary.chars().count();
    let limit = crate::settings::COMMIT_SUMMARY_SOFT_LIMIT;
    ui.label(RichText::new(format!("{n}/{limit}")).small().color(if n > limit { pal.orange } else { pal.text_faint }));
    ui.add(egui::TextEdit::multiline(&mut tab.commit_body).hint_text("Description").desired_rows(3).desired_width(f32::INFINITY));
    ui.checkbox(&mut tab.amend, "Amend previous commit").on_hover_text("Replace the last commit with the staged changes and this message");
    let in_merge = snap.operation == RepoOperation::Merge;
    let can_commit = idle && !tab.commit_summary.trim().is_empty() && (!st.staged.is_empty() || tab.amend || (in_merge && st.conflicted.is_empty()));
    let label = if tab.amend { "Amend previous commit".to_string() } else if st.staged.is_empty() { "Stage files to commit".to_string() } else { format!("Commit changes to {} file(s)", st.staged.len()) };
    let btn = egui::Button::new(RichText::new(label).color(Color32::WHITE)).fill(if can_commit { pal.green } else { pal.panel_bg2 }).min_size(vec2(ui.available_width(), 30.0));
    if ui.add_enabled(can_commit, btn).on_hover_text("⌘↩").clicked() {
        actions.push(UiAction::Commit);
    }
}

/// Coloured unified diff in the central area.
pub fn diff_view(ui: &mut Ui, tab: &mut RepoTab, pal: &Palette, actions: &mut Vec<UiAction>) {
    let Some(dv) = &tab.diff else { return };
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, pal.graph_bg);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(theme::icon(Icon::FileDiff, 15.0).color(pal.accent));
        ui.label(RichText::new(&dv.title).strong().color(pal.text_strong));
        if let Some(label) = &dv.label {
            let col = if label.starts_with("New File") { pal.green } else if label.starts_with("Deleted") { pal.red } else { pal.accent };
            egui::Frame::new().fill(theme::with_alpha(col, 40)).corner_radius(3.0).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
                ui.label(RichText::new(label).small().color(theme::mix(col, pal.text_strong, 0.4)));
            });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(theme::icon(Icon::X, 14.0)).on_hover_text("Close diff (Esc)").clicked() {
                actions.push(UiAction::CloseDiff);
            }
            let path = match &dv.key {
                DiffKey::Commit { path, .. } | DiffKey::Work { path, .. } | DiffKey::Conflict { path } | DiffKey::Stash { path, .. } => path.clone(),
            };
            if ui.button("Open in editor").clicked() {
                actions.push(UiAction::OpenFile(path));
            }
        });
    });
    ui.separator();
    match (&dv.text, &dv.error) {
        (_, Some(e)) => {
            ui.colored_label(pal.red, e);
        }
        (None, None) => {
            ui.spinner();
        }
        (Some(text), None) => {
            let lines: Vec<&str> = text.lines().collect();
            let header_only = !lines.iter().any(|l| l.starts_with("@@") || l.starts_with("Binary files ") || l.starts_with("@@@"));
            if lines.is_empty() || (header_only && dv.label.as_deref().map(|l| l.contains("empty file")).unwrap_or(false)) {
                let why = match dv.label.as_deref() {
                    Some(l) if l.contains("empty file") => "This new file is empty - there is no content to show.",
                    Some(l) if l.contains("binary") => "Binary file - no line-by-line diff.",
                    Some(l) if l.starts_with("No changes") => "No changes on this side (the change may be on the other side: staged vs unstaged).",
                    _ => "No textual changes (binary file, mode change or empty diff).",
                };
                ui.label(RichText::new(why).color(pal.text_dim));
                return;
            }
            let row_h = 17.0;
            egui::ScrollArea::both().id_salt("diff-scroll").auto_shrink([false, false]).show_rows(ui, row_h, lines.len(), |ui, range| {
                for i in range {
                    let l = lines[i];
                    let (bg, fg) = if l.starts_with("+++") || l.starts_with("---") || l.starts_with("diff ") || l.starts_with("index ") {
                        (Color32::TRANSPARENT, pal.text_faint)
                    } else if l.starts_with('+') {
                        (theme::with_alpha(pal.green, 40), theme::mix(pal.green, pal.text_strong, 0.4))
                    } else if l.starts_with('-') {
                        (theme::with_alpha(pal.red, 40), theme::mix(pal.red, pal.text_strong, 0.4))
                    } else if l.starts_with("@@") {
                        (theme::with_alpha(pal.accent, 30), pal.accent)
                    } else if l.starts_with("<<<<<<<") || l.starts_with(">>>>>>>") || l.starts_with("=======") || l.starts_with("++<<<<<<<") || l.starts_with("++>>>>>>>") || l.starts_with("++=======") {
                        (theme::with_alpha(pal.orange, 60), pal.orange)
                    } else {
                        (Color32::TRANSPARENT, pal.text)
                    };
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(1200.0), row_h), Sense::hover());
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect, 0.0, bg);
                    }
                    ui.painter().text(pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, l.replace('\t', "    "), FontId::monospace(12.0), fg);
                }
            });
        }
    }
}
