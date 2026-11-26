//! Bottom Git command log (developer console style).

use std::collections::HashSet;

use eframe::egui::{self, Color32, RichText, Ui};
use lucide_icons::Icon;

use super::theme::{self, Palette};
use crate::cmdlog::{CommandLog, LogEntry, LogStatus};
use crate::settings::LogPrefs;

#[derive(Default)]
pub struct LogUi {
    pub expanded: HashSet<u64>,
    pub last_revision: u64,
    pub text_filter: String,
    pub auto_opened: HashSet<u64>,
    /// Entry to scroll to once (from a notification's "Show log entry").
    pub focus: Option<u64>,
}

pub fn status_glyph(e: &LogEntry, pal: &Palette) -> (Icon, Color32) {
    match e.status {
        LogStatus::Running => (Icon::Play, pal.accent),
        LogStatus::Success => (Icon::Check, pal.green),
        LogStatus::Failed => (Icon::X, pal.red),
    }
}

fn time_of(e: &LogEntry) -> String {
    let dt: chrono::DateTime<chrono::Local> = e.started.into();
    dt.format("%H:%M:%S").to_string()
}

fn entry_text(e: &LogEntry) -> String {
    let mut s = format!("[{}] ▶ {}  ({})\n", time_of(e), e.command, e.repo_path);
    match e.status {
        LogStatus::Running => s.push_str("… running\n"),
        LogStatus::Success if !e.note.is_empty() => s.push_str(&format!("✓ {} ({:.1}s)\n", e.note, e.elapsed().as_secs_f32())),
        LogStatus::Success => s.push_str(&format!("✓ Completed ({:.1}s, exit {})\n", e.elapsed().as_secs_f32(), e.exit_code.unwrap_or(0))),
        LogStatus::Failed => s.push_str(&format!("✕ Failed ({:.1}s, exit {})\n", e.elapsed().as_secs_f32(), e.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "-".into()))),
    }
    if !e.stdout.trim().is_empty() {
        s.push_str(e.stdout.trim_end());
        s.push('\n');
    }
    if !e.stderr.trim().is_empty() {
        s.push_str(e.stderr.trim_end());
        s.push('\n');
    }
    s
}

/// Returns true when the user asked to collapse the panel.
pub fn show(ui: &mut Ui, log: &CommandLog, prefs: &mut LogPrefs, state: &mut LogUi, current_repo: Option<&str>, pal: &Palette) -> bool {
    let mut collapse = false;
    let entries = log.snapshot();
    ui.horizontal(|ui| {
        ui.label(theme::icon(Icon::SquareTerminal, 14.0).color(pal.text_dim));
        ui.label(RichText::new("Git command log").strong().color(pal.text));
        let running = entries.iter().filter(|e| e.status == LogStatus::Running).count();
        if running > 0 {
            ui.spinner();
            ui.label(RichText::new(format!("{running} running")).small().color(pal.accent));
        }
        ui.separator();
        ui.selectable_value(&mut prefs.status_filter, None, "All");
        ui.selectable_value(&mut prefs.status_filter, Some(true), "Succeeded");
        ui.selectable_value(&mut prefs.status_filter, Some(false), "Failed");
        ui.separator();
        ui.checkbox(&mut prefs.only_current_repo, "This repository only");
        ui.checkbox(&mut prefs.show_queries, "Show read-only queries");
        ui.checkbox(&mut prefs.auto_scroll, "Auto-scroll");
        ui.add(egui::TextEdit::singleline(&mut state.text_filter).hint_text("Filter text").desired_width(120.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(theme::icon(Icon::ChevronDown, 14.0)).on_hover_text("Collapse log (⌘⇧L)").clicked() {
                collapse = true;
            }
            if ui.button("Clear").on_hover_text("Clear displayed entries").clicked() {
                log.clear();
                state.expanded.clear();
            }
        });
    });
    ui.separator();
    let tf = state.text_filter.to_lowercase();
    let visible: Vec<&LogEntry> = entries
        .iter()
        .filter(|e| prefs.show_queries || !e.is_query || e.status == LogStatus::Failed)
        .filter(|e| match prefs.status_filter {
            None => true,
            Some(true) => e.status == LogStatus::Success,
            Some(false) => e.status == LogStatus::Failed,
        })
        .filter(|e| !prefs.only_current_repo || Some(e.repo_path.as_str()) == current_repo || current_repo.map(|c| e.repo_path.starts_with(c)).unwrap_or(false))
        .filter(|e| tf.is_empty() || e.command.to_lowercase().contains(&tf) || e.stderr.to_lowercase().contains(&tf) || e.repo_name.to_lowercase().contains(&tf))
        .collect();
    let rev = log.revision();
    let stick = prefs.auto_scroll && state.focus.is_none();
    egui::ScrollArea::vertical().id_salt("cmdlog").auto_shrink([false, false]).stick_to_bottom(stick).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        if visible.is_empty() {
            let hidden = entries.iter().filter(|e| e.is_query).count();
            let text = if hidden > 0 && !prefs.show_queries {
                format!("No actions yet. {hidden} read-only queries (log, status, show…) are hidden - tick \"Show read-only queries\" to see them.")
            } else {
                "No commands yet. Every Git command the app runs appears here with its result.".to_string()
            };
            ui.label(RichText::new(text).color(pal.text_faint));
        }
        for e in &visible {
            let (ic, col) = status_glyph(e, pal);
            let open = state.expanded.contains(&e.id);
            let resp = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(format!("[{}]", time_of(e))).monospace().color(pal.text_faint));
                    ui.label(theme::icon(ic, 12.0).color(col));
                    ui.label(RichText::new(&e.repo_name).small().color(pal.text_dim));
                    ui.add(egui::Label::new(RichText::new(&e.command).monospace().color(if e.is_query { pal.text_dim } else { pal.text_strong })).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let status = match e.status {
                            LogStatus::Running => if e.progress.is_empty() { "running…".to_string() } else { e.progress.clone() },
                            LogStatus::Success if !e.note.is_empty() => format!("✓ {} ({:.1}s)", e.note, e.elapsed().as_secs_f32()),
                            LogStatus::Success => format!("✓ Completed ({:.1}s)", e.elapsed().as_secs_f32()),
                            LogStatus::Failed => format!("✕ Failed ({:.1}s) exit {}", e.elapsed().as_secs_f32(), e.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "-".into())),
                        };
                        ui.add(egui::Label::new(RichText::new(status).small().color(col)).truncate());
                    });
                })
                .response
                .interact(egui::Sense::click());
            if state.focus == Some(e.id) {
                resp.scroll_to_me(Some(egui::Align::Center));
                state.focus = None;
            }
            if resp.clicked() {
                if open {
                    state.expanded.remove(&e.id);
                } else {
                    state.expanded.insert(e.id);
                }
            }
            resp.context_menu(|ui| {
                if ui.button("Copy command").clicked() {
                    ui.ctx().copy_text(e.command.clone());
                    ui.close();
                }
                if ui.button("Copy output").clicked() {
                    ui.ctx().copy_text(format!("{}{}", e.stdout, e.stderr));
                    ui.close();
                }
                if ui.button("Copy entry").clicked() {
                    ui.ctx().copy_text(entry_text(e));
                    ui.close();
                }
            });
            let auto = e.status == LogStatus::Failed && !e.is_query && !e.stderr.is_empty() && state.auto_opened.insert(e.id);
            if auto {
                state.expanded.insert(e.id);
            }
            if open || auto {
                egui::Frame::new().fill(pal.input_bg).inner_margin(6).corner_radius(3.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{}  ·  exit {}  ·  {:.2}s", e.repo_path, e.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "-".into()), e.elapsed().as_secs_f32())).small().color(pal.text_dim));
                        if ui.small_button("Copy command").clicked() {
                            ui.ctx().copy_text(e.command.clone());
                        }
                        if ui.small_button("Copy output").clicked() {
                            ui.ctx().copy_text(format!("{}{}", e.stdout, e.stderr));
                        }
                    });
                    if !e.stdout.trim().is_empty() {
                        ui.label(RichText::new("stdout").small().color(pal.text_faint));
                        ui.add(egui::Label::new(RichText::new(e.stdout.trim_end()).monospace().color(pal.text)).selectable(true).wrap());
                    }
                    if !e.stderr.trim().is_empty() {
                        ui.label(RichText::new("stderr").small().color(pal.text_faint));
                        ui.add(egui::Label::new(RichText::new(e.stderr.trim_end()).monospace().color(if e.status == LogStatus::Failed { theme::mix(pal.red, pal.text_strong, 0.3) } else { pal.text_dim })).selectable(true).wrap());
                    }
                    if e.stdout.trim().is_empty() && e.stderr.trim().is_empty() {
                        ui.label(RichText::new("(no output)").small().color(pal.text_faint));
                    }
                });
            }
        }
    });
    state.last_revision = rev;
    collapse
}
