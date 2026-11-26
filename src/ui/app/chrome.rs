//! Window chrome: repository tabs, toolbar and status bar.

use std::time::Duration;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Key, Rect, Sense, Stroke, Ui};
use lucide_icons::Icon;

use super::{find_next, reveal, GitSquidApp};
use crate::cmdlog::LogStatus;
use crate::git::model::RepoOperation;
use crate::git::ops::{Op, PullMode};
use crate::ui::actions::UiAction;
use crate::ui::dialogs::Dialog;
use crate::ui::log_panel;
use crate::ui::state::*;
use crate::ui::{graph_view, theme};

pub(super) type Actions = Vec<(Option<RepoId>, UiAction)>;

const TOOL_ROW: f32 = 56.0;
const PANEL_CONTROLS: f32 = 108.0;
const BUTTON_STEP: f32 = 56.0;
// Nine actions, two split-button carets and two group gaps.
const ACTIONS_WIDTH: f32 = 9.0 * BUTTON_STEP + 2.0 * 14.0 + 2.0 * 6.0;

pub(super) fn toolbar_height(width: f32) -> f32 {
    if width < ACTIONS_WIDTH + PANEL_CONTROLS + 190.0 { 2.0 * TOOL_ROW } else { TOOL_ROW }
}

fn repo_tab(ui: &mut Ui, r: Rect, tab: &RepoTab, active: bool, pal: &theme::Palette, round_top: egui::CornerRadius) -> (egui::Response, bool) {
    let resp = ui.interact(r, ui.id().with(("tab", tab.id)), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, tab.name()));
    let p = ui.painter();
    if active {
        p.rect_filled(r, round_top, pal.toolbar_bg);
        p.line_segment([r.left_top() + vec2(4.0, 0.5), r.right_top() + vec2(-4.0, 0.5)], Stroke::new(2.0, pal.accent));
    } else if resp.hovered() {
        p.rect_filled(r, round_top, pal.hover);
    } else {
        p.line_segment([r.right_top() + vec2(0.0, 8.0), r.right_bottom() - vec2(0.0, 8.0)], Stroke::new(1.0, pal.border));
    }
    let busy = tab.is_busy() || (tab.loading_snapshot && tab.snapshot.is_none() && tab.open_error.is_none());
    let ic = if tab.open_error.is_some() { Icon::TriangleAlert } else { Icon::GitBranch };
    let ic_col = if tab.open_error.is_some() { pal.red } else if active { pal.accent } else { pal.text_faint };
    p.text(pos2(r.left() + 16.0, r.center().y), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(13.0), ic_col);
    let dirty = tab.snapshot.as_ref().map(|s| !s.status.is_clean()).unwrap_or(false);
    let name = format!("{}{}", tab.name(), if dirty { " •" } else { "" });
    let tr = Rect::from_min_max(pos2(r.left() + 28.0, r.top()), pos2(r.right() - 24.0, r.bottom()));
    let mut job = egui::text::LayoutJob::default();
    job.append(&name, 0.0, egui::TextFormat::simple(FontId::proportional(13.5), if active { pal.text_strong } else { pal.text_dim }));
    if let Some(b) = tab.branch_label() {
        job.append(&format!("  {b}"), 0.0, egui::TextFormat::simple(FontId::proportional(11.5), pal.text_faint));
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(tr.width().max(10.0));
    let g = p.layout_job(job);
    p.galley(pos2(tr.left(), tr.center().y - g.size().y / 2.0), g, pal.text);
    let xr = Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), vec2(18.0, 18.0));
    let xresp = ui.interact(xr, ui.id().with(("tab-x", tab.id)), Sense::click()).on_hover_text("Close tab (⌘W)");
    xresp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Close {}", tab.name())));
    if busy && !xresp.hovered() {
        ui.put(xr, egui::Spinner::new().size(12.0));
    } else if active || resp.hovered() || xresp.hovered() {
        if xresp.hovered() {
            ui.painter().rect_filled(xr, 3.0, pal.hover);
        }
        ui.painter().text(xr.center(), Align2::CENTER_CENTER, theme::icon_str(Icon::X), theme::icon_font(12.0), pal.text_dim);
    }
    let close = xresp.clicked() || resp.middle_clicked();
    (resp.on_hover_text(tab.info.as_ref().map(|i| i.root.to_string_lossy().into_owned()).unwrap_or_else(|| tab.path.to_string_lossy().into_owned())), close)
}

impl GitSquidApp {
    pub(super) fn tab_bar(&mut self, ui: &mut Ui, actions: &mut Actions) {
        let pal = self.pal;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, pal.tabbar_bg);
        let mut x = full.left() + 8.0;
        let cy = full.center().y;
        let open_r = Rect::from_center_size(pos2(x + 14.0, cy), vec2(28.0, 26.0));
        let resp = ui.interact(open_r, ui.id().with("tab-open"), Sense::click()).on_hover_text("Open a repository (⌘O)");
        if resp.hovered() {
            ui.painter().rect_filled(open_r, 4.0, pal.hover);
        }
        ui.painter().text(open_r.center(), Align2::CENTER_CENTER, theme::icon_str(Icon::FolderOpen), theme::icon_font(16.0), pal.text_dim);
        if resp.clicked() {
            actions.push((None, UiAction::PickAndOpen));
        }
        x += 36.0;
        let mut close: Option<usize> = None;
        let mut activate: Option<Option<usize>> = None;
        let round_top = egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
        // Pinned Workspace tab (like the reference's Launchpad tab).
        {
            let r = Rect::from_min_size(pos2(x, full.top()), vec2(if full.width() < 760.0 { 116.0 } else { 150.0 }, full.height()));
            let active = self.active.is_none();
            let resp = ui.interact(r, ui.id().with("tab-workspace"), Sense::click()).on_hover_text("Workspace: all your repositories (⌘T)");
            let p = ui.painter();
            if active {
                p.rect_filled(r, round_top, pal.toolbar_bg);
            } else if resp.hovered() {
                p.rect_filled(r, round_top, pal.hover);
            }
            let col = if active { pal.text_strong } else { pal.text_dim };
            p.text(pos2(r.left() + 20.0, r.center().y), Align2::CENTER_CENTER, theme::icon_str(Icon::LayoutGrid), theme::icon_font(14.0), col);
            p.text(pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, "Workspace", FontId::proportional(15.0), col);
            if !active {
                p.line_segment([r.right_top() + vec2(0.0, 8.0), r.right_bottom() - vec2(0.0, 8.0)], Stroke::new(1.0, pal.border));
            }
            if resp.clicked() {
                activate = Some(None);
            }
            x = r.right() + 2.0;
        }
        // Right side: identity, preferences, failed-command bell, tab list.
        let (id_name, id_email) = self.identity.clone().unwrap_or_else(|| ("No Git identity".into(), String::new()));
        let name_w = ui.painter().layout_no_wrap(id_name.clone(), FontId::proportional(13.5), pal.text).size().x.min(if full.width() < 760.0 { 0.0 } else { 180.0 });
        let id_r = Rect::from_min_max(pos2(full.right() - 16.0 - name_w - 52.0, cy - 13.0), pos2(full.right() - 8.0, cy + 13.0));
        let id_resp = ui.interact(id_r, ui.id().with("tab-identity"), Sense::click()).on_hover_text("The name and email your commits use (git config --global user.name / user.email)");
        if id_resp.hovered() {
            ui.painter().rect_filled(id_r, 4.0, pal.hover);
        }
        let av = pos2(id_r.left() + 14.0, cy);
        ui.painter().rect_filled(Rect::from_center_size(av, vec2(22.0, 22.0)), 3.0, theme::author_color(&id_email));
        ui.painter().text(av, Align2::CENTER_CENTER, theme::initials(&id_name), FontId::proportional(10.0), Color32::WHITE);
        graph_view::text_in(ui.painter(), Rect::from_min_max(pos2(av.x + 18.0, id_r.top()), pos2(id_r.right() - 18.0, id_r.bottom())), &id_name, FontId::proportional(13.5), pal.text_strong);
        ui.painter().text(pos2(id_r.right() - 10.0, cy), Align2::CENTER_CENTER, "▾", FontId::proportional(12.0), pal.text_strong);
        egui::Popup::menu(&id_resp).show(|ui| {
            ui.set_min_width(240.0);
            ui.label(egui::RichText::new(&id_name).strong());
            ui.label(egui::RichText::new(if id_email.is_empty() { "user.email is not set" } else { id_email.as_str() }).small());
            ui.separator();
            ui.label(egui::RichText::new("Set with: git config --global user.name / user.email").small());
        });

        let mut rx = id_r.left() - 6.0;
        let icon_btn = |ui: &mut Ui, rx: &mut f32, ic: Icon, key: &str, tip: &str| -> (egui::Response, Rect) {
            let r = Rect::from_center_size(pos2(*rx - 16.0, cy), vec2(30.0, 28.0));
            *rx -= 34.0;
            let resp = ui.interact(r, ui.id().with(("tab-icon", key)), Sense::click()).on_hover_text(tip);
            if resp.hovered() {
                ui.painter().rect_filled(r, 4.0, pal.hover);
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(18.0), pal.text);
            (resp, r)
        };
        let (gresp, _) = icon_btn(ui, &mut rx, Icon::Settings, "gear", "Preferences");
        if gresp.clicked() {
            actions.push((None, UiAction::Dialog(Dialog::Settings)));
        }
        let unread = self.notes.unread();
        let bell_tip = if unread == 0 { "Notifications: no unread notifications".to_string() } else { format!("Notifications: {unread} unread") };
        let (bell, bell_r) = icon_btn(ui, &mut rx, Icon::Bell, "bell", &bell_tip);
        if unread > 0 {
            let c = bell_r.center() + vec2(8.0, -7.0);
            ui.painter().circle_filled(c, 7.0, if self.notes.has_unread_errors() { pal.red } else { pal.accent });
            ui.painter().text(c, Align2::CENTER_CENTER, unread.min(99).to_string(), FontId::proportional(9.5), Color32::WHITE);
        }
        if bell.clicked() {
            // Opening the list marks everything read (new ones stay highlighted).
            self.notes.open();
        }
        let mut show_log: Option<u64> = None;
        let mut clear_notes = false;
        egui::Popup::menu(&bell).width(380.0).show(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Notifications").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Clear").clicked() {
                        clear_notes = true;
                    }
                });
            });
            ui.separator();
            if self.notes.is_empty() {
                ui.label(egui::RichText::new("Nothing yet. Results of Git operations show up here.").color(pal.text_dim));
            }
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for n in self.notes.list() {
                    let (ic, col, kind) = match n.kind {
                        crate::ui::notify::Kind::Error => (Icon::CircleX, pal.red, "Error"),
                        crate::ui::notify::Kind::Warning => (Icon::TriangleAlert, pal.orange, "Warning"),
                        crate::ui::notify::Kind::Success => (Icon::CircleCheck, pal.green, "Success"),
                        crate::ui::notify::Kind::Info => (Icon::Info, pal.accent, "Info"),
                    };
                    let fresh = self.notes.fresh.contains(&n.id);
                    egui::Frame::new().fill(if fresh { theme::with_alpha(pal.accent, 30) } else { Color32::TRANSPARENT }).inner_margin(6).corner_radius(3.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(theme::icon(ic, 14.0).color(col));
                            ui.label(egui::RichText::new(kind).small().color(col));
                            let dt: chrono::DateTime<chrono::Local> = n.at.into();
                            ui.label(egui::RichText::new(dt.format("%H:%M:%S").to_string()).small().color(pal.text_faint));
                            if let Some(r) = &n.repo {
                                ui.label(egui::RichText::new(r).small().color(pal.text_dim));
                            }
                        });
                        ui.add(egui::Label::new(egui::RichText::new(&n.text).color(pal.text_strong)).wrap());
                        if !n.detail.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(&n.detail).small().color(pal.text_dim)).wrap());
                        }
                        if let Some(id) = n.log_id {
                            if ui.small_button("Show log entry").clicked() {
                                show_log = Some(id);
                            }
                        }
                    });
                }
            });
        });
        if clear_notes {
            self.notes.clear();
        }
        if let Some(id) = show_log {
            // Open the command log on that entry (failures only, expanded).
            self.settings.log.open = true;
            self.settings.log.status_filter = Some(false);
            self.settings.log.only_current_repo = false;
            self.log_ui.expanded.insert(id);
            self.log_ui.focus = Some(id);
        }
        let (list, _) = icon_btn(ui, &mut rx, Icon::ChevronDown, "tablist", "All open tabs");
        egui::Popup::menu(&list).width(260.0).show(|ui| {
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                if ui.selectable_label(self.active.is_none(), "Workspace").clicked() {
                    activate = Some(None);
                    ui.close();
                }
                for (i, tab) in self.tabs.iter().enumerate() {
                    if ui.add(egui::Button::selectable(self.active == Some(i), tab.name()).truncate())
                        .on_hover_text(tab.path.display().to_string()).clicked() {
                        activate = Some(Some(i));
                        ui.close();
                    }
                }
            });
        });

        // Reserve fixed controls first; only the repository strip scrolls.
        let count = self.tabs.len();
        let gap = 2.0;
        let min_tab = 110.0;
        let mut page = 0.0;
        let overflow = count as f32 * (min_tab + gap) > rx - x - 32.0 + gap;
        if overflow {
            let (right, _) = icon_btn(ui, &mut rx, Icon::ChevronRight, "tabs-right", "Scroll tabs right");
            let (left, _) = icon_btn(ui, &mut rx, Icon::ChevronLeft, "tabs-left", "Scroll tabs left");
            page = if right.clicked() { -1.0 } else if left.clicked() { 1.0 } else { 0.0 };
        }
        let strip = Rect::from_min_max(pos2(x, full.top()), pos2((rx - 32.0).max(x), full.bottom()));
        let step = ((strip.width() + gap) / count.max(1) as f32).clamp(min_tab + gap, 240.0 + gap);
        let content_w = (count as f32 * step - gap).max(0.0);
        let mut strip_ui = ui.new_child(egui::UiBuilder::new().max_rect(strip));
        strip_ui.shrink_clip_rect(strip);
        let reveal = self.active.map(|i| (self.tabs[i].id, i, step, strip.width()));
        let mut reorder = None;
        egui::ScrollArea::horizontal()
            .id_salt("repository-strip")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, false])
            .min_scrolled_width(0.0)
            .content_margin(0)
            .animated(false)
            .show(&mut strip_ui, |ui| {
                let (track, _) = ui.allocate_exact_size(vec2(content_w, strip.height()), Sense::hover());
                if page != 0.0 {
                    ui.scroll_with_delta(vec2(page * strip.width() * 0.8, 0.0));
                }
                for (i, tab) in self.tabs.iter().enumerate() {
                    let r = Rect::from_min_size(track.min + vec2(i as f32 * step, 0.0), vec2(step - gap, track.height()));
                    let active = self.active == Some(i);
                    let (resp, closed) = repo_tab(ui, r, tab, active, &pal, round_top);
                    if active && reveal != self.tab_reveal {
                        ui.scroll_to_rect(r, None);
                    }
                    if closed {
                        close = Some(i);
                    } else if resp.clicked() {
                        activate = Some(Some(i));
                    }
                    if resp.dragged() || resp.drag_stopped() {
                        if let Some(p) = resp.interact_pointer_pos().filter(|p| strip.contains(*p)) {
                            let slot = (((p.x - track.left()) / step + 0.5).floor() as usize).min(count);
                            let marker = (track.left() + slot as f32 * step).clamp(strip.left(), strip.right());
                            // Paint after all tabs so the insertion marker stays visible.
                            reorder = Some((i, slot, marker, resp.drag_stopped()));
                            if resp.dragged() && overflow {
                                let edge = 24.0;
                                let speed = ((strip.left() + edge - p.x).max(0.0) - (p.x - strip.right() + edge).max(0.0)) / edge;
                                if speed != 0.0 {
                                    let dx = speed * 700.0 * ui.input(|inp| inp.stable_dt.min(0.05));
                                    ui.scroll_with_delta(vec2(dx, 0.0));
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                }
                if let Some((_, _, marker, _)) = reorder {
                    ui.painter().vline(marker, strip.y_range(), Stroke::new(3.0, pal.accent));
                }
            });
        self.tab_reveal = reveal;
        if let Some((from, slot, _, true)) = reorder {
            self.move_tab(from, if slot > from { slot - 1 } else { slot });
        }
        x = strip.left() + content_w.min(strip.width());
        let plus = Rect::from_center_size(pos2(x + 16.0, cy + 2.0), vec2(26.0, 26.0));
        let presp = ui.interact(plus, ui.id().with("tab-plus"), Sense::click()).on_hover_text("New tab (⌘T)");
        if presp.hovered() {
            ui.painter().rect_filled(plus, 4.0, pal.hover);
        }
        ui.painter().text(plus.center(), Align2::CENTER_CENTER, theme::icon_str(Icon::Plus), theme::icon_font(16.0), pal.text_dim);
        if presp.clicked() {
            activate = Some(None);
        }
        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(a) = activate {
            self.active = a;
            self.tab_reveal = None;
            self.sync_tab_settings();
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui, i: usize, actions: &mut Actions) {
        let pal = self.pal;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, pal.toolbar_bg);
        ui.painter().line_segment([full.left_bottom(), full.right_bottom()], Stroke::new(1.0, pal.border));
        let tab = &self.tabs[i];
        let id = tab.id;
        let snap = tab.snapshot.as_ref();
        let ready = snap.is_some() && !tab.is_busy();
        let has_remote = snap.map(|s| !s.remotes.is_empty()).unwrap_or(false);
        let detached = snap.map(|s| s.head_branch.is_none()).unwrap_or(true);
        let in_op = snap.map(|s| s.operation != RepoOperation::None).unwrap_or(false);
        let dirty = snap.map(|s| !s.status.is_clean()).unwrap_or(false);
        let has_stash = snap.map(|s| !s.stashes.is_empty()).unwrap_or(false);
        let cur = tab.current_branch().cloned();

        // Reserve the action and toggle groups before measuring either label.
        let stacked = toolbar_height(full.width()) > TOOL_ROW;
        let left = full.left() + 14.0;
        let toggles_left = full.right() - PANEL_CONTROLS;
        let mut x = if stacked { left } else {
            (full.center().x - ACTIONS_WIDTH / 2.0).max(left + 180.0).min(toggles_left - ACTIONS_WIDTH - 6.0)
        };
        let action_top = full.bottom() - TOOL_ROW;
        let button_step = if stacked { ((full.width() - 68.0) / 9.0).min(BUTTON_STEP) } else { BUTTON_STEP };
        let breadcrumb_end = if stacked { toggles_left } else { x - 6.0 };
        let budget = breadcrumb_end - left;
        let p = ui.painter();
        let name = tab.name();
        let name_w = p.layout_no_wrap(name.clone(), FontId::proportional(15.5), pal.text_strong).size().x.min(200.0).min(budget * 0.38);
        let name_rect = Rect::from_min_size(pos2(left, full.top() + 22.0), vec2(name_w, 24.0));
        p.text(pos2(left, full.top() + 13.0), Align2::LEFT_CENTER, "repository", FontId::proportional(11.0), pal.text_dim);
        graph_view::text_in(p, name_rect, &name, FontId::proportional(15.5), pal.text_strong);
        let bx = name_rect.right() + 22.0;
        p.text(pos2(bx - 11.0, name_rect.center().y), Align2::CENTER_CENTER, theme::icon_str(Icon::ChevronRight), theme::icon_font(12.0), pal.text_faint);
        p.text(pos2(bx, full.top() + 13.0), Align2::LEFT_CENTER, "branch", FontId::proportional(11.0), pal.text_dim);
        let blabel = tab.branch_label().unwrap_or_else(|| "…".into());
        let color = if detached { pal.orange } else { pal.text_strong };
        let branch_w = p.layout_no_wrap(blabel.clone(), FontId::proportional(15.5), color).size().x + 36.0;
        let branch_rect = Rect::from_min_size(pos2(bx, name_rect.top()), vec2(branch_w.min(breadcrumb_end - bx), name_rect.height()));
        p.text(pos2(bx + 7.0, branch_rect.center().y), Align2::CENTER_CENTER, theme::icon_str(Icon::GitBranch), theme::icon_font(13.0), color);
        graph_view::text_in(p, branch_rect.with_min_x(bx + 18.0).with_max_x(branch_rect.right() - 18.0), &blabel, FontId::proportional(15.5), color);
        p.text(pos2(branch_rect.right() - 9.0, branch_rect.center().y), Align2::CENTER_CENTER, theme::icon_str(Icon::ChevronDown), theme::icon_font(12.0), pal.text_dim);
        let mut ahead_behind = String::new();
        if let Some(r) = &cur {
            if r.ahead > 0 {
                ahead_behind.push_str(&format!("↑{} ", r.ahead));
            }
            if r.behind > 0 {
                ahead_behind.push_str(&format!("↓{}", r.behind));
            }
        }
        if !ahead_behind.is_empty() {
            graph_view::text_in(p, branch_rect.with_min_x(branch_rect.right() + 4.0).with_max_x(breadcrumb_end), ahead_behind.trim(), FontId::proportional(12.0), pal.accent);
        }
        let repo_resp = ui
            .interact(name_rect, ui.id().with("tb-repo"), Sense::click())
            .on_hover_text(format!("{}\nClick to show in Finder, right-click for recent repositories", tab.info.as_ref().map(|i| i.root.to_string_lossy().into_owned()).unwrap_or_default()));
        let recent = self.settings.recent.clone();
        repo_resp.context_menu(|ui| {
            for r in recent.iter().take(10) {
                if ui.button(r).clicked() {
                    actions.push((None, UiAction::OpenRepo(r.clone())));
                    ui.close();
                }
            }
        });
        if repo_resp.clicked() {
            if let Some(info) = &tab.info {
                reveal(&info.root);
            }
        }
        let br_resp = ui.interact(branch_rect, ui.id().with("tb-branch"), Sense::click()).on_hover_text(format!("{blabel} {ahead_behind}\nSwitch branch"));
        let branches: Vec<(String, String, bool)> = snap.map(|s| s.locals().map(|r| (r.full.clone(), r.name.clone(), r.is_head)).collect()).unwrap_or_default();
        egui::Popup::menu(&br_resp).width(320.0).show(|ui| {
            ui.set_min_width(220.0);
            egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                for (fullname, name, head) in &branches {
                    let text = if *head { format!("✓ {name}") } else { name.clone() };
                    if ui.add_enabled(ready && !in_op && !*head, egui::Button::new(text).truncate()).on_hover_text(name).clicked() {
                        actions.push((Some(id), UiAction::CheckoutRef(fullname.clone())));
                        ui.close();
                    }
                }
            });
        });

        // Action buttons: label above icon, like the reference.
        let button = |ui: &mut Ui, x: &mut f32, ic: Icon, label: &str, enabled: bool, tip: &str| -> egui::Response {
            let r = Rect::from_min_size(pos2(*x, action_top + 4.0), vec2(button_step - 2.0, TOOL_ROW - 8.0));
            *x += button_step;
            let resp = ui.interact(r, ui.id().with(("tb", label)), if enabled { Sense::click() } else { Sense::hover() });
            let col = if !enabled { pal.text_faint } else if resp.hovered() { pal.text_strong } else { pal.text };
            if enabled && resp.hovered() {
                ui.painter().rect_filled(r, 4.0, pal.hover);
            }
            ui.painter().text(pos2(r.center().x, r.top() + 10.0), Align2::CENTER_CENTER, label, FontId::proportional(11.5), col);
            ui.painter().text(pos2(r.center().x, r.top() + 31.0), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(19.0), col);
            resp.on_hover_text(tip)
        };
        // Small "▾" part next to a toolbar button that opens its options.
        let caret = |ui: &mut Ui, x: &mut f32, key: &str, enabled: bool, tip: &str| -> egui::Response {
            let r = Rect::from_min_size(pos2(*x, action_top + 18.0), vec2(14.0, 26.0));
            *x += 14.0;
            let resp = ui.interact(r, ui.id().with(("tb-caret", key)), if enabled { Sense::click() } else { Sense::hover() });
            if enabled && resp.hovered() {
                ui.painter().rect_filled(r, 3.0, pal.hover);
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "▾", FontId::proportional(12.0), if enabled { pal.text } else { pal.text_faint });
            resp.on_hover_text(tip)
        };
        let remotes: Vec<String> = snap.map(|s| s.remotes.iter().map(|r| r.name.clone()).collect()).unwrap_or_default();
        let fetch = button(ui, &mut x, Icon::CloudDownload, "Fetch", ready && has_remote, if has_remote { "Fetch: download new commits from all remotes without changing your branches (⌘L)" } else { "Fetch: no remotes configured" });
        if fetch.clicked() {
            actions.push((Some(id), UiAction::Fetch));
        }
        let fetch_more = caret(ui, &mut x, "fetch", ready && has_remote, "Fetch options: one remote or a single branch");
        egui::Popup::menu(&fetch_more).show(|ui| {
            ui.set_min_width(260.0);
            if ui.button("Fetch all remotes").on_hover_text("git fetch --all --prune").clicked() {
                actions.push((Some(id), UiAction::Fetch));
                ui.close();
            }
            for r in &remotes {
                if ui.button(format!("Fetch {r} (all branches)")).on_hover_text(format!("git fetch {r} --prune")).clicked() {
                    actions.push((Some(id), UiAction::Run(vec![Op::Fetch { remote: Some(r.clone()) }])));
                    ui.close();
                }
            }
            ui.separator();
            if let Some(up) = cur.as_ref().and_then(|c| c.upstream.clone()) {
                if let Some((rm, br)) = up.split_once('/') {
                    if ui.button(format!("Fetch {up} (this branch's upstream)")).on_hover_text(format!("git fetch {rm} refs/heads/{br}")).clicked() {
                        actions.push((Some(id), UiAction::Run(vec![Op::FetchBranch { remote: rm.to_string(), branch: br.to_string() }])));
                        ui.close();
                    }
                }
            }
            if ui.button("Fetch a single branch…").clicked() {
                let remote = cur.as_ref().and_then(|c| c.upstream.as_ref()).and_then(|u| u.split_once('/')).map(|(r, _)| r.to_string()).or_else(|| remotes.iter().find(|r| *r == "origin").cloned()).or_else(|| remotes.first().cloned()).unwrap_or_default();
                actions.push((Some(id), UiAction::Dialog(Dialog::fetch_branch(&remote))));
                ui.close();
            }
        });
        let can_pull = ready && !in_op && cur.as_ref().map(|r| r.upstream.is_some()).unwrap_or(false);
        let pull = button(ui, &mut x, Icon::ArrowDownToLine, "Pull", can_pull, if can_pull { "Pull: fetch the upstream branch and merge it into yours" } else { "Pull needs a branch with an upstream" });
        if pull.clicked() {
            actions.push((Some(id), UiAction::Pull(PullMode::Default)));
        }
        let pull_more = caret(ui, &mut x, "pull", can_pull, "Pull options: fast-forward only or rebase");
        let pull_menu = |ui: &mut Ui, actions: &mut Actions| {
            for (m, t) in [(PullMode::Default, "Pull (merge if needed)"), (PullMode::FastForwardOnly, "Pull - fast-forward only"), (PullMode::Rebase, "Pull - rebase")] {
                if ui.add_enabled(can_pull, egui::Button::new(t)).clicked() {
                    actions.push((Some(id), UiAction::Pull(m)));
                    ui.close();
                }
            }
        };
        egui::Popup::menu(&pull_more).show(|ui| pull_menu(ui, actions));
        pull.context_menu(|ui| pull_menu(ui, actions));
        let push = button(ui, &mut x, Icon::ArrowUpFromLine, "Push", ready && !detached, if detached { "Check out a branch to push" } else { "Push: upload your branch's commits to its remote" });
        if push.clicked() {
            actions.push((Some(id), UiAction::Push));
        }
        x += 6.0;
        let head_target = snap.and_then(|s| s.head_sha.clone());
        let branch_btn = button(ui, &mut x, Icon::GitBranchPlus, "Branch", ready && head_target.is_some(), "Create a branch at HEAD (⌘B)");
        if branch_btn.clicked() {
            if let Some(h) = &head_target {
                actions.push((Some(id), UiAction::Dialog(Dialog::create_branch(h, &blabel))));
            }
        }
        let stash = button(ui, &mut x, Icon::Archive, "Stash", ready && dirty && head_target.is_some(), "Stash uncommitted changes");
        if stash.clicked() {
            actions.push((Some(id), UiAction::Dialog(Dialog::Stash { message: String::new(), include_untracked: true })));
        }
        let pop = button(ui, &mut x, Icon::ArchiveRestore, "Pop", ready && has_stash, "Apply and remove the latest stash");
        if pop.clicked() {
            actions.push((Some(id), UiAction::Run(vec![Op::StashPop { selector: "stash@{0}".into() }])));
        }
        x += 6.0;
        ui.painter().line_segment([pos2(x - 3.0, action_top + 10.0), pos2(x - 3.0, full.bottom() - 10.0)], Stroke::new(1.0, pal.border));
        let refresh = button(ui, &mut x, Icon::RefreshCw, "Refresh", tab.info.is_some(), "Refresh: re-read this repository from disk (no network) (⌘R)");
        if refresh.clicked() {
            actions.push((Some(id), UiAction::Refresh));
        }
        let term = button(ui, &mut x, Icon::SquareTerminal, "Terminal", tab.info.is_some(), "Open a terminal in this repository");
        if term.clicked() {
            actions.push((Some(id), UiAction::OpenTerminal));
        }
        let settings = button(ui, &mut x, Icon::Settings2, "Settings", snap.is_some(), "Repository settings: remotes");
        if settings.clicked() {
            actions.push((Some(id), UiAction::Dialog(Dialog::remotes())));
        }

        // Panel toggles (right).
        let mut rx = full.right() - 12.0;
        for (ic, tip, which) in [(Icon::PanelRight, "Toggle detail panel (⌘K)", 2), (Icon::PanelBottom, "Toggle command log (⌘⇧L)", 1), (Icon::PanelLeft, "Toggle sidebar (⌘J)", 0)] {
            let r = Rect::from_min_size(pos2(rx - 28.0, full.top() + TOOL_ROW / 2.0 - 13.0), vec2(28.0, 26.0));
            rx -= 32.0;
            let on = match which {
                0 => self.settings.sidebar_open,
                1 => self.settings.log.open,
                _ => self.settings.detail_open,
            };
            let resp = ui.interact(r, ui.id().with(("toggle", which)), Sense::click()).on_hover_text(tip);
            if resp.hovered() || on {
                ui.painter().rect_filled(r, 4.0, if on { theme::with_alpha(pal.accent, 50) } else { pal.hover });
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(16.0), if on { pal.text_strong } else { pal.text_dim });
            if resp.clicked() {
                match which {
                    0 => self.settings.sidebar_open = !self.settings.sidebar_open,
                    1 => self.settings.log.open = !self.settings.log.open,
                    _ => self.settings.detail_open = !self.settings.detail_open,
                }
            }
        }
        // Commit search.
        let sw = (rx - x - 16.0).min(190.0);
        let sr = Rect::from_min_size(pos2(rx - sw - 6.0, full.center().y - 12.0), vec2(sw, 24.0));
        if !stacked && sw >= 110.0 {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sr));
            let tab = &mut self.tabs[i];
            let resp = child.add(egui::TextEdit::singleline(&mut tab.search).hint_text("Find commit (⌘F)").desired_width(sw).id(egui::Id::new(("search", tab.id))));
            if tab.search_focus {
                resp.request_focus();
                tab.search_focus = false;
            }
            if resp.lost_focus() && child.input(|inp| inp.key_pressed(Key::Enter)) {
                find_next(tab);
                resp.request_focus();
            }
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, pal.statusbar_bg);
        ui.painter().line_segment([full.left_top(), full.right_top()], Stroke::new(1.0, theme::mix(pal.statusbar_bg, Color32::WHITE, 0.08)));
        let active_tab = self.active.and_then(|i| self.tabs.get(i));
        let notice = match active_tab {
            Some(t) => t.notice.clone(),
            None => self.home_notice.clone(),
        };
        let mut x = full.left() + 10.0;
        let cy = full.center().y;
        let right_reserved = 340.0;
        let mut showed_busy = false;
        if let Some(t) = active_tab {
            if let Some(b) = t.busy.first() {
                showed_busy = true;
                ui.put(Rect::from_center_size(pos2(x + 6.0, cy), vec2(12.0, 12.0)), egui::Spinner::new().size(12.0));
                x += 18.0;
                let path = t.info.as_ref().map(|i| i.root.to_string_lossy().into_owned()).unwrap_or_default();
                let prog = self.log.last_for(&path, false).filter(|e| e.status == LogStatus::Running).map(|e| e.progress).unwrap_or_default();
                graph_view::text_in(ui.painter(), Rect::from_min_max(pos2(x, full.top()), pos2(full.right() - right_reserved, full.bottom())), &format!("{b}…  {prog}"), FontId::proportional(12.0), pal.text);
            }
        }
        if !showed_busy {
            if let Some(n) = &notice {
                if n.is_error || n.at.elapsed() < Duration::from_secs(10) {
                    let (ic, col) = if n.is_error { (Icon::CircleAlert, pal.red) } else { (Icon::CircleCheck, pal.green) };
                    ui.painter().text(pos2(x + 6.0, cy), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(13.0), col);
                    x += 16.0;
                    let text = if n.hint.is_empty() { n.text.clone() } else { format!("{} — {}", n.text, n.hint) };
                    let rr = Rect::from_min_max(pos2(x, full.top()), pos2(full.right() - right_reserved, full.bottom()));
                    graph_view::text_in(ui.painter(), rr, &text, FontId::proportional(12.0), if n.is_error { theme::mix(pal.red, pal.text_strong, 0.35) } else { pal.text });
                    let resp = ui.interact(rr, ui.id().with("notice"), Sense::click()).on_hover_text(format!("{text}\n\nClick to dismiss"));
                    if resp.clicked() {
                        match self.active.and_then(|i| self.tabs.get_mut(i)) {
                            Some(t) => t.notice = None,
                            None => self.home_notice = None,
                        }
                    }
                }
            }
            // Workspace tab with nothing to report: a summary of all repositories.
            let quiet = notice.as_ref().map(|n| !n.is_error && n.at.elapsed() >= Duration::from_secs(10)).unwrap_or(true);
            if self.active.is_none() && quiet && !self.settings.recent.is_empty() {
                let ok: Vec<&crate::git::repo::RepoSummary> = self.summaries.values().filter_map(|s| s.as_ref().ok()).collect();
                let dirty = ok.iter().filter(|s| s.changes + s.conflicts > 0).count();
                let unsynced = ok.iter().filter(|s| s.ahead + s.behind > 0).count();
                let chip_text = format!("{} repositories · {} with uncommitted changes", self.settings.recent.len(), dirty);
                let tw = ui.painter().layout_no_wrap(chip_text.clone(), FontId::proportional(12.5), pal.text).size().x;
                let chip = Rect::from_min_size(pos2(x, full.top() + 2.0), vec2(tw + 16.0, full.height() - 4.0));
                ui.painter().rect_stroke(chip, 1.0, Stroke::new(1.0, Color32::from_rgb(0x74, 0xb6, 0x67)), egui::StrokeKind::Inside);
                ui.painter().text(pos2(chip.left() + 8.0, cy), Align2::LEFT_CENTER, chip_text, FontId::proportional(12.5), pal.text_strong);
                let mut tx = chip.right() + 16.0;
                ui.painter().text(pos2(tx + 6.0, cy), Align2::CENTER_CENTER, theme::icon_str(Icon::ArrowDownUp), theme::icon_font(13.0), pal.red);
                tx += 18.0;
                let sync_text = if unsynced == 0 { "Every repository is in sync with its remote".to_string() } else { format!("{unsynced} repositories differ from their remote - fetch, pull or push to sync") };
                let r = graph_view::text_in(ui.painter(), Rect::from_min_max(pos2(tx, full.top()), pos2(full.right() - right_reserved - 70.0, full.bottom())), &sync_text, FontId::proportional(12.5), pal.text);
                let zoom = format!("{}%", (self.settings.zoom * 100.0).round() as i32);
                let zx = (r.right() + 24.0).min(full.right() - right_reserved - 60.0);
                ui.painter().text(pos2(zx + 6.0, cy), Align2::CENTER_CENTER, theme::icon_str(Icon::ZoomIn), theme::icon_font(13.0), pal.text_dim);
                ui.painter().text(pos2(zx + 18.0, cy), Align2::LEFT_CENTER, zoom, FontId::proportional(12.5), pal.text);
            }
        }
        // Right side: last command, log toggle, git version.
        let entries = self.log.snapshot();
        // Unread error notifications (cleared when the bell list is opened).
        let failed = self.notes.list().filter(|n| !n.read && n.kind == crate::ui::notify::Kind::Error).count();
        let last = entries.iter().rev().find(|e| !e.is_query);
        let lr = Rect::from_min_size(pos2(full.right() - right_reserved, full.top()), vec2(205.0, full.height()));
        if let Some(e) = last {
            let (ic, col) = log_panel::status_glyph(e, &pal);
            ui.painter().text(pos2(lr.left() + 6.0, cy), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(11.0), col);
            graph_view::text_in(ui.painter(), Rect::from_min_max(pos2(lr.left() + 16.0, lr.top()), lr.max), &e.command, FontId::monospace(11.0), pal.text_dim);
        }
        let br = Rect::from_min_size(pos2(full.right() - 128.0, full.top() + 2.0), vec2(56.0, full.height() - 4.0));
        let resp = ui.interact(br, ui.id().with("log-toggle"), Sense::click()).on_hover_text("Show / hide the Git command log (⌘⇧L)");
        let fill = if self.settings.log.open { theme::with_alpha(pal.accent, 60) } else if resp.hovered() { pal.hover } else { Color32::TRANSPARENT };
        ui.painter().rect_filled(br, 3.0, fill);
        ui.painter().text(pos2(br.left() + 10.0, cy), Align2::CENTER_CENTER, theme::icon_str(Icon::SquareTerminal), theme::icon_font(12.0), pal.text);
        ui.painter().text(pos2(br.left() + 20.0, cy), Align2::LEFT_CENTER, "Log", FontId::proportional(12.0), pal.text);
        if failed > 0 {
            ui.painter().circle_filled(pos2(br.right() - 8.0, cy), 7.0, pal.red);
            ui.painter().text(pos2(br.right() - 8.0, cy), Align2::CENTER_CENTER, failed.min(99).to_string(), FontId::proportional(9.0), Color32::WHITE);
        }
        if resp.clicked() {
            self.settings.log.open = !self.settings.log.open;
        }
        let ver = self.git_version.clone().unwrap_or_else(|| "git not found".into()).replace("git version ", "git ");
        graph_view::text_in(ui.painter(), Rect::from_min_max(pos2(full.right() - 68.0, full.top()), pos2(full.right() - 4.0, full.bottom())), &ver, FontId::proportional(11.0), pal.text_faint);
    }
}
