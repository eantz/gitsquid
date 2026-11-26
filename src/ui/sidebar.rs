//! Left panel: repository navigation (branches, remotes, tags, stashes...).

use std::collections::BTreeMap;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use lucide_icons::Icon;

use super::actions::UiAction;
use super::dialogs::Dialog;
use super::state::{ContextTarget, RepoTab, Selection};
use super::theme::{self, lane_color, Palette};
use crate::git::model::GitRef;

const ROW: f32 = 24.0;

fn section_header(ui: &mut Ui, tab: &mut RepoTab, key: &str, ic: Icon, label: &str, count: usize, pal: &Palette) -> bool {
    let collapsed = tab.collapsed.contains(key) && tab.filter.is_empty();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, pal.hover);
    }
    let p = ui.painter();
    let chevron = if collapsed { Icon::ChevronRight } else { Icon::ChevronDown };
    p.text(pos2(rect.left() + 12.0, rect.center().y), Align2::CENTER_CENTER, theme::icon_str(chevron), theme::icon_font(13.0), pal.text_dim);
    p.text(pos2(rect.left() + 30.0, rect.center().y), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(14.0), pal.text_dim);
    p.text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.5), pal.text);
    p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(12.0), pal.text_dim);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, pal.border));
    if resp.clicked() {
        if collapsed {
            tab.collapsed.remove(key);
        } else {
            tab.collapsed.insert(key.to_string());
        }
    }
    !collapsed
}

struct ItemOut {
    resp: egui::Response,
}

#[allow(clippy::too_many_arguments)]
fn item_row(ui: &mut Ui, indent: f32, ic: Icon, ic_color: Color32, text: &str, right: &str, selected: bool, strong: bool, pal: &Palette) -> ItemOut {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 0.0, pal.selection);
    } else if resp.hovered() {
        p.rect_filled(rect, 0.0, pal.hover);
    }
    p.text(pos2(rect.left() + indent, rect.center().y), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(13.0), ic_color);
    let right_w = if right.is_empty() { 0.0 } else { p.layout_no_wrap(right.to_string(), FontId::proportional(11.5), Color32::WHITE).size().x + 14.0 };
    let tr = Rect::from_min_max(pos2(rect.left() + indent + 12.0, rect.top()), pos2(rect.right() - right_w - 4.0, rect.bottom()));
    let font = if strong { FontId::proportional(13.0) } else { FontId::proportional(12.5) };
    super::graph_view::text_in(p, tr, text, font, if strong || selected { pal.text_strong } else { pal.text });
    if !right.is_empty() {
        p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, right, FontId::proportional(11.5), pal.text_dim);
    }
    ItemOut { resp }
}

fn matches(filter: &str, name: &str) -> bool {
    filter.is_empty() || name.to_lowercase().contains(&filter.to_lowercase())
}

fn ref_item(ui: &mut Ui, tab: &mut RepoTab, r: &GitRef, indent: f32, label: &str, ic: Icon, pal: &Palette, actions: &mut Vec<UiAction>) {
    let lane = tab.row_of_sha(&r.target).map(|row| tab.layout.lanes[row]).unwrap_or(0);
    let mut right = String::new();
    if r.ahead > 0 {
        right.push_str(&format!("↑{} ", r.ahead));
    }
    if r.behind > 0 {
        right.push_str(&format!("↓{}", r.behind));
    }
    if r.upstream_gone {
        right.push_str("gone");
    }
    let selected = matches!(&tab.selected, Selection::Commit(s) if s == &r.target);
    let ic = if r.is_head { Icon::Check } else { ic };
    let out = item_row(ui, indent, ic, if r.is_head { pal.green } else { lane_color(lane) }, label, right.trim(), selected, r.is_head, pal);
    let resp = out.resp.on_hover_text(format!("{}\n{}", r.full, &r.target[..r.target.len().min(10)]));
    if resp.clicked() {
        actions.push(UiAction::RevealRef(r.full.clone()));
    }
    if resp.double_clicked() {
        actions.push(UiAction::CheckoutRef(r.full.clone()));
    }
    if resp.secondary_clicked() {
        tab.context = Some(ContextTarget::Ref(r.full.clone()));
    }
    let target = ContextTarget::Ref(r.full.clone());
    resp.context_menu(|ui| super::menus::context_menu(ui, tab, &target, actions));
}

pub fn show(ui: &mut Ui, tab: &mut RepoTab, pal: &Palette, actions: &mut Vec<UiAction>) {
    let Some(snap) = tab.snapshot.clone() else {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            if tab.open_error.is_some() {
                ui.label("Repository unavailable");
            } else {
                ui.spinner();
            }
        });
        return;
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    // Viewing count + filter.
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(RichText::new("Viewing").color(pal.text_dim));
        ui.label(RichText::new(format!("{}", tab.commits.len())).color(pal.accent));
        if tab.has_more {
            ui.label(RichText::new("+").color(pal.text_dim)).on_hover_text("More history loads as you scroll");
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let r = ui.add(egui::TextEdit::singleline(&mut tab.filter).hint_text("Filter (⌘⌥F)").desired_width(ui.available_width() - 10.0));
        if tab.search_focus {
            // handled by graph search; nothing here
        }
        if ui.input(|i| i.modifiers.command && i.modifiers.alt && i.key_pressed(egui::Key::F)) {
            r.request_focus();
        }
    });
    ui.add_space(8.0);
    let filter = tab.filter.clone();

    egui::ScrollArea::vertical().id_salt(("sidebar", tab.id)).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Working directory.
        let st = &snap.status;
        let wip_sel = tab.selected == Selection::Wip;
        let wip_label = if st.is_clean() { "Working directory clean".to_string() } else { format!("{} file change(s)", st.total()) };
        let out = item_row(ui, 14.0, Icon::FilePen, if st.is_clean() { pal.text_faint } else { pal.orange }, &wip_label, "", wip_sel, false, pal);
        if out.resp.clicked() && tab.has_wip {
            actions.push(UiAction::Select(Selection::Wip));
            tab.scroll_to_row = Some(0);
        }
        ui.add_space(4.0);

        // LOCAL
        let locals: Vec<GitRef> = snap.locals().filter(|r| matches(&filter, &r.name)).cloned().collect();
        if section_header(ui, tab, "local", Icon::Laptop, "LOCAL", locals.len(), pal) {
            for r in &locals {
                ref_item(ui, tab, r, 24.0, &r.name, Icon::GitBranch, pal, actions);
            }
            if locals.is_empty() {
                item_row(ui, 24.0, Icon::Info, pal.text_faint, "No branches", "", false, false, pal);
            }
        }

        // REMOTE grouped by remote name.
        let mut by_remote: BTreeMap<String, Vec<GitRef>> = BTreeMap::new();
        for rem in &snap.remotes {
            by_remote.entry(rem.name.clone()).or_default();
        }
        for r in snap.remotes_refs().filter(|r| matches(&filter, &r.name)) {
            by_remote.entry(r.remote.clone().unwrap_or_default()).or_default().push(r.clone());
        }
        let remote_count: usize = by_remote.values().map(|v| v.len()).sum();
        if section_header(ui, tab, "remote", Icon::Cloud, "REMOTE", remote_count, pal) {
            for (remote, refs) in &by_remote {
                let key = format!("remote:{remote}");
                let collapsed = tab.collapsed.contains(&key) && filter.is_empty();
                let out = item_row(ui, 24.0, if collapsed { Icon::ChevronRight } else { Icon::ChevronDown }, pal.text_dim, remote, &refs.len().to_string(), false, true, pal);
                let url = snap.remotes.iter().find(|r| &r.name == remote).map(|r| crate::redact::redact(&r.fetch_url)).unwrap_or_default();
                let resp = out.resp.on_hover_text(url);
                if resp.clicked() {
                    if collapsed {
                        tab.collapsed.remove(&key);
                    } else {
                        tab.collapsed.insert(key.clone());
                    }
                }
                let target = ContextTarget::Remote(remote.clone());
                resp.context_menu(|ui| super::menus::context_menu(ui, tab, &target, actions));
                if !collapsed {
                    for r in refs {
                        let short = r.name.strip_prefix(&format!("{remote}/")).unwrap_or(&r.name).to_string();
                        ref_item(ui, tab, r, 40.0, &short, Icon::GitBranch, pal, actions);
                    }
                }
            }
            if by_remote.is_empty() {
                let out = item_row(ui, 24.0, Icon::Plus, pal.text_faint, "Add a remote…", "", false, false, pal);
                if out.resp.clicked() {
                    actions.push(UiAction::Dialog(Dialog::remotes()));
                }
            }
        }

        // TAGS
        let tags: Vec<GitRef> = snap.tags().filter(|r| matches(&filter, &r.name)).cloned().collect();
        if section_header(ui, tab, "tags", Icon::Tag, "TAGS", tags.len(), pal) {
            for r in tags.iter().rev() {
                ref_item(ui, tab, r, 24.0, &r.name, Icon::Tag, pal, actions);
            }
        }

        // STASHES
        let stashes: Vec<_> = snap.stashes.iter().filter(|s| matches(&filter, &s.message)).cloned().collect();
        if section_header(ui, tab, "stashes", Icon::Archive, "STASHES", stashes.len(), pal) {
            for s in &stashes {
                let selected = matches!(&tab.selected, Selection::Stash(x) if x == &s.sha);
                let out = item_row(ui, 24.0, Icon::Archive, pal.text_dim, &s.message, &s.selector.replace("stash@", ""), selected, false, pal);
                let resp = out.resp.on_hover_text(format!("{}\n{}\nClick to inspect its files; apply or pop from the panel or this menu.", s.selector, super::graph_view::format_time(s.time, true)));
                if resp.clicked() {
                    actions.push(UiAction::Select(Selection::Stash(s.sha.clone())));
                }
                let target = ContextTarget::Stash(s.selector.clone());
                resp.context_menu(|ui| super::menus::context_menu(ui, tab, &target, actions));
            }
        }

        if snap.worktrees.len() > 1 {
            if section_header(ui, tab, "worktrees", Icon::FolderTree, "WORKTREES", snap.worktrees.len(), pal) {
                for w in &snap.worktrees {
                    let label = format!("{} ({})", w.path, w.branch.clone().unwrap_or_else(|| "detached".into()));
                    let out = item_row(ui, 24.0, Icon::Folder, pal.text_dim, &label, "", false, false, pal);
                    if out.resp.double_clicked() {
                        actions.push(UiAction::OpenRepo(w.path.clone()));
                    }
                    out.resp.on_hover_text("Double-click to open in a new tab");
                }
            }
        }
        if !snap.submodules.is_empty() {
            if section_header(ui, tab, "submodules", Icon::Package, "SUBMODULES", snap.submodules.len(), pal) {
                for s in &snap.submodules {
                    let state = match s.status { '-' => "not initialised", '+' => "changed", 'U' => "conflict", _ => "" };
                    let out = item_row(ui, 24.0, Icon::Package, pal.text_dim, &s.path, state, false, false, pal);
                    if out.resp.double_clicked() {
                        if let Some(info) = &tab.info {
                            actions.push(UiAction::OpenRepo(info.root.join(&s.path).to_string_lossy().into_owned()));
                        }
                    }
                    out.resp.on_hover_text("Double-click to open in a new tab");
                }
            }
        }
        ui.add_space(20.0);
    });
}
