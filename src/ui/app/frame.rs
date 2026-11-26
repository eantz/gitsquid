//! Per-frame layout, keyboard shortcuts, persistence and `--screenshot`.

use std::time::{Duration, Instant};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, RichText, Stroke, Ui};
use lucide_icons::Icon;

use super::chrome::Actions;
use super::GitSquidApp;
use crate::git::ops::Op;
use crate::ui::actions::UiAction;
use crate::ui::dialogs::{self, Dialog, Outcome};
use crate::ui::state::*;
use crate::ui::theme::{self, Palette};
use crate::ui::{detail, graph_view, home, log_panel, sidebar};

impl GitSquidApp {
    pub(super) fn frame(&mut self, root: &mut Ui) {
        let ctx = root.ctx().clone();
        self.frames += 1;
        let key = (self.settings.theme, (self.settings.zoom * 100.0) as u32);
        if self.applied_theme != Some(key) {
            self.pal = Palette::for_theme(self.settings.theme);
            ctx.set_theme(if self.pal.dark { egui::Theme::Dark } else { egui::Theme::Light });
            theme::apply_style(&ctx, &self.pal, self.settings.zoom);
            self.applied_theme = Some(key);
        }
        self.handle_messages();
        self.process_fs_events();
        if self.log.running_count() > 0 {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        ctx.request_repaint_after(Duration::from_secs(2));

        let mut actions: Actions = Vec::new();
        self.shortcuts(&ctx, &mut actions);
        let pal = self.pal;
        let title = match self.active.and_then(|i| self.tabs.get(i)) {
            Some(t) => format!("{} — GitSquid", t.name()),
            None => "GitSquid".to_string(),
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));

        egui::Panel::top("tabs").exact_size(45.0).frame(egui::Frame::NONE).show(root, |ui| self.tab_bar(ui, &mut actions));
        let active = self.active.filter(|&i| i < self.tabs.len());
        if let Some(i) = active {
            egui::Panel::top("toolbar").exact_size(super::chrome::toolbar_height(root.available_width())).frame(egui::Frame::NONE).show(root, |ui| self.toolbar(ui, i, &mut actions));
        }
        egui::Panel::bottom("status").exact_size(25.0).frame(egui::Frame::NONE).show(root, |ui| self.status_bar(ui));
        if self.settings.log.open {
            let current = active.and_then(|i| self.tabs[i].info.as_ref()).map(|i| i.root.to_string_lossy().into_owned());
            let resp = egui::Panel::bottom("cmdlog")
                .resizable(true)
                .default_size(self.settings.log.height)
                .size_range(80.0..=600.0)
                .frame(egui::Frame::new().fill(pal.app_bg).inner_margin(egui::Margin::symmetric(8, 6)).stroke(Stroke::new(1.0, pal.border)))
                .show(root, |ui| log_panel::show(ui, &self.log, &mut self.settings.log, &mut self.log_ui, current.as_deref(), &pal));
            if resp.inner {
                self.settings.log.open = false;
            }
            self.settings.log.height = resp.response.rect.height();
        }

        match active {
            Some(i) => {
                let id = self.tabs[i].id;
                let mut tab_actions: Vec<UiAction> = Vec::new();
                // Keep some history visible even with both panel handles dragged inward.
                let history_min = (root.available_width() * 0.22).min(180.0);
                if self.settings.sidebar_open {
                    let detail_min = if self.settings.detail_open { 280.0 } else { 0.0 };
                    let sidebar_max = (root.available_width() - history_min - detail_min).clamp(80.0, 480.0);
                    let resp = egui::Panel::left("sidebar")
                        .resizable(true)
                        .default_size(self.settings.sidebar_width)
                        .size_range(170.0_f32.min(sidebar_max)..=sidebar_max)
                        .frame(egui::Frame::new().fill(pal.panel_bg))
                        .show(root, |ui| sidebar::show(ui, &mut self.tabs[i], &pal, &mut tab_actions));
                    self.settings.sidebar_width = resp.response.rect.width();
                }
                if self.settings.detail_open {
                    let detail_max = (root.available_width() - history_min).clamp(120.0, 800.0);
                    let resp = egui::Panel::right("detail")
                        .resizable(true)
                        .default_size(self.settings.detail_width)
                        .size_range(280.0_f32.min(detail_max)..=detail_max)
                        .frame(egui::Frame::new().fill(pal.panel_bg).inner_margin(12))
                        .show(root, |ui| {
                            let (_, rect) = ui.allocate_space(ui.available_size());
                            let mut content = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                            content.shrink_clip_rect(rect);
                            detail::show(&mut content, &mut self.tabs[i], &pal, &mut tab_actions);
                        });
                    self.settings.detail_width = resp.response.rect.width();
                }
                egui::CentralPanel::no_frame().show(root, |ui| {
                    let tab = &mut self.tabs[i];
                    if let Some(err) = &tab.open_error {
                        ui.add_space(60.0);
                        ui.vertical_centered(|ui| {
                            ui.label(theme::icon(Icon::TriangleAlert, 32.0).color(pal.red));
                            ui.label(RichText::new(format!("Cannot open {}", tab.path.display())).size(16.0).color(pal.text_strong));
                            ui.label(RichText::new(err.message.trim()).color(pal.text_dim));
                            ui.label(RichText::new(err.hint()).color(pal.text));
                        });
                    } else if tab.diff.is_some() {
                        detail::diff_view(ui, tab, &pal, &mut tab_actions);
                    } else {
                        graph_view::show(ui, tab, &mut self.settings.graph, &pal, &mut tab_actions);
                    }
                });
                actions.extend(tab_actions.into_iter().map(|a| (Some(id), a)));
            }
            None => {
                let mut home_actions = Vec::new();
                let default_dir = self.settings.clone_dir.clone().unwrap_or_else(|| std::env::var("HOME").map(|h| format!("{h}/Developer")).unwrap_or_default());
                let cloning = self.cloning.clone();
                self.request_summaries();
                egui::CentralPanel::no_frame().show(root, |ui| home::show(ui, &mut self.workspace, &mut self.settings.recent, &self.summaries, cloning.as_deref(), &default_dir, &pal, &mut home_actions));
                actions.extend(home_actions.into_iter().map(|a| (None, a)));
            }
        }

        // Dialogs.
        if let Some((tid, mut d)) = self.dialog.take() {
            let tab = tid.and_then(|id| self.tab_index(id)).map(|i| &self.tabs[i]);
            if !(d.needs_repo() && tab.is_none()) {
                let runner = self.worker.runner.clone();
                match dialogs::show(&ctx, &mut d, tab, &runner, &mut self.settings, &pal) {
                    Outcome::Keep => self.dialog = Some((tid, d)),
                    Outcome::Close => {}
                    Outcome::Act(acts) => {
                        for a in acts {
                            actions.push((tid, a));
                        }
                    }
                    Outcome::ActKeep(acts) => {
                        self.dialog = Some((tid, d));
                        for a in acts {
                            actions.push((tid, a));
                        }
                    }
                }
            }
        }

        for (tid, a) in actions {
            self.apply(tid, a);
        }
        self.maybe_save();
        self.screenshot_step(&ctx);
    }

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Actions) {
        if self.dialog.is_some() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        if let Some(i) = self.active {
            let move_tab = cmd | Modifiers::ALT;
            if pressed(move_tab, Key::ArrowLeft) && i > 0 {
                self.move_tab(i, i - 1);
            } else if pressed(move_tab, Key::ArrowRight) && i + 1 < self.tabs.len() {
                self.move_tab(i, i + 1);
            }
        }
        if !self.tabs.is_empty() {
            let count = self.tabs.len();
            if pressed(Modifiers::CTRL, Key::PageDown) {
                self.active = Some(self.active.map_or(0, |i| (i + 1) % count));
            } else if pressed(Modifiers::CTRL, Key::PageUp) {
                self.active = Some(self.active.map_or(count - 1, |i| (i + count - 1) % count));
            }
        }
        let tab_id = self.active.map(|i| self.tabs[i].id);
        if pressed(cmd, Key::O) {
            actions.push((None, UiAction::PickAndOpen));
        }
        if pressed(cmd, Key::T) {
            self.active = None;
        }
        if pressed(cmd, Key::W) {
            if let Some(i) = self.active {
                self.close_tab(i);
            }
        }
        for (n, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].iter().enumerate() {
            if pressed(cmd, *k) && n < self.tabs.len() {
                self.active = Some(n);
            }
        }
        if pressed(cmd_shift, Key::L) {
            self.settings.log.open = !self.settings.log.open;
        }
        // Order matters: the Shift variants are consumed first.
        let stage_all = pressed(cmd_shift, Key::S);
        let unstage_all = pressed(cmd_shift, Key::U);
        let focus_msg = pressed(cmd_shift, Key::M);
        if pressed(cmd, Key::J) {
            self.settings.sidebar_open = !self.settings.sidebar_open;
        }
        if pressed(cmd, Key::K) {
            self.settings.detail_open = !self.settings.detail_open;
        }
        let Some(i) = self.active.filter(|&i| i < self.tabs.len()) else { return };
        if pressed(cmd, Key::L) {
            actions.push((tab_id, UiAction::Fetch));
        }
        if pressed(cmd, Key::R) {
            actions.push((tab_id, UiAction::Refresh));
        }
        if pressed(cmd, Key::F) {
            self.tabs[i].search_focus = true;
        }
        if pressed(cmd, Key::B) {
            if let Some(h) = self.tabs[i].snapshot.as_ref().and_then(|s| s.head_sha.clone()) {
                let label = self.tabs[i].branch_label().unwrap_or_default();
                actions.push((tab_id, UiAction::Dialog(Dialog::create_branch(&h, &label))));
            }
        }
        if stage_all {
            actions.push((tab_id, UiAction::Run(vec![Op::StageAll])));
        }
        if unstage_all {
            let unborn = self.tabs[i].snapshot.as_ref().map(|s| s.head_sha.is_none()).unwrap_or(false);
            actions.push((tab_id, UiAction::Run(vec![Op::UnstageAll { unborn }])));
        }
        if focus_msg {
            let tab = &mut self.tabs[i];
            if tab.has_wip {
                tab.selected = Selection::Wip;
                tab.focus_commit_box = true;
            }
        }
        if pressed(cmd, Key::Enter) && self.tabs[i].selected == Selection::Wip {
            actions.push((tab_id, UiAction::Commit));
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing {
            let down = ctx.input(|inp| inp.key_pressed(Key::ArrowDown) || (inp.key_pressed(Key::J) && inp.modifiers.is_none()));
            let up = ctx.input(|inp| inp.key_pressed(Key::ArrowUp) || (inp.key_pressed(Key::K) && inp.modifiers.is_none()));
            let esc = ctx.input(|inp| inp.key_pressed(Key::Escape));
            let tab = &mut self.tabs[i];
            if esc && tab.diff.is_some() {
                tab.diff = None;
            }
            if (down || up) && tab.rows() > 0 {
                let cur = tab.selected_row().unwrap_or(0);
                let next = if down { (cur + 1).min(tab.rows() - 1) } else { cur.saturating_sub(1) };
                let sel = match tab.commit_at(next) {
                    Some(c) => Selection::Commit(c.sha.clone()),
                    None => Selection::Wip,
                };
                tab.scroll_to_row = Some(next);
                actions.push((tab_id, UiAction::Select(sel)));
            }
        }
    }

    fn maybe_save(&mut self) {
        if !self.persist || self.last_save_check.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_save_check = Instant::now();
        self.sync_tab_settings();
        if self.settings != self.saved_settings && self.settings.save().is_ok() {
            self.saved_settings = self.settings.clone();
        }
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_none() {
            return;
        }
        ctx.request_repaint();
        // Test hook: start the graph scrolled sideways by this many points.
        if let Some(x) = std::env::var("GITSQUID_SHOT_GRAPH_SCROLL_X").ok().and_then(|v| v.parse::<f32>().ok()) {
            for t in &mut self.tabs {
                t.graph_scroll_x = x;
            }
        }
        // Show a typical commit selected once the sample is loaded.
        let select_done = self.screenshot.as_ref().map(|s| s.select_done).unwrap_or(true);
        if !select_done {
            let pick = self.tabs.first().filter(|t| t.commits.len() > 6 && t.snapshot.is_some()).map(|t| {
                let row = t.commits.iter().position(|c| c.subject.starts_with("Tune ranking")).unwrap_or(3);
                t.commits[row].sha.clone()
            });
            if let Some(sha) = pick {
                if let Some(s) = self.screenshot.as_mut() {
                    s.select_done = true;
                }
                self.apply_repo_action(0, UiAction::RevealCommit(sha));
            }
        }
        let frames = self.frames;
        // Content is "ready" once history, state, the selected commit's
        // details and the Workspace rows are loaded. Behind other windows
        // macOS throttles drawing to about one frame per second, so don't
        // insist on 120 frames then.
        let loaded = (self.active.is_some() || self.settings.recent.iter().all(|p| self.summaries.contains_key(p)))
            && self.tabs.iter().all(|t| {
                t.open_error.is_some()
                    || (t.snapshot.is_some() && !t.loading_history && match &t.selected {
                        Selection::Commit(s) => t.details.contains_key(s),
                        _ => true,
                    })
            });
        let shot = self.screenshot.as_mut().unwrap();
        if loaded {
            shot.ready_at.get_or_insert_with(Instant::now);
        } else {
            shot.ready_at = None;
        }
        let settled = shot.ready_at.map(|t| t.elapsed() >= Duration::from_millis(1500) && frames >= 10).unwrap_or(false);
        let timed_out = shot.started.elapsed() >= Duration::from_secs(40);
        if (settled || timed_out) && !shot.requested {
            shot.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let events = ctx.input(|i| i.raw.events.clone());
        for e in events {
            if let egui::Event::Screenshot { image, .. } = e {
                let [w, h] = image.size;
                let mut buf = Vec::with_capacity(w * h * 4);
                for px in &image.pixels {
                    buf.extend_from_slice(&px.to_srgba_unmultiplied());
                }
                if let Some(parent) = shot.path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                    Some(img) => {
                        if let Err(err) = img.save(&shot.path) {
                            eprintln!("could not save screenshot: {err}");
                        }
                    }
                    None => eprintln!("screenshot buffer had the wrong size"),
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
