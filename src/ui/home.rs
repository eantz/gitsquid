//! Workspace: the start tab. An overview of your local repositories laid out
//! like the reference's Launchpad (title, filter tabs with counts, search,
//! pill filters, tall rows with an outlined action button), plus open /
//! clone / create / sample actions.

use std::collections::HashMap;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use lucide_icons::Icon;

use super::actions::UiAction;
use super::dialogs::Dialog;
use super::graph_view::text_in;
use super::theme::{self, Palette};
use crate::git::model::RepoOperation;
use crate::git::repo::RepoSummary;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WsFilter {
    #[default]
    All,
    Changed,
    Ahead,
    Behind,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WsSort {
    #[default]
    Recent,
    Name,
    LastCommit,
}

#[derive(Default)]
pub struct WorkspaceUi {
    pub filter: WsFilter,
    pub search: String,
    pub sort: WsSort,
}

pub type Summaries = HashMap<String, Result<RepoSummary, String>>;

fn age(ts: i64) -> String {
    if ts <= 0 {
        return "—".into();
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(ts);
    let d = (now - ts).max(0);
    match d {
        d if d < 3600 => format!("{}m", (d / 60).max(1)),
        d if d < 86_400 => format!("{}h", d / 3600),
        d if d < 30 * 86_400 => format!("{}d", d / 86_400),
        d if d < 365 * 86_400 => format!("{}mo", d / (30 * 86_400)),
        d => format!("{}y", d / (365 * 86_400)),
    }
}

fn matches_filter(f: WsFilter, s: Option<&Result<RepoSummary, String>>) -> bool {
    match (f, s) {
        (WsFilter::All, _) => true,
        (WsFilter::Missing, Some(Err(_))) => true,
        (WsFilter::Missing, _) => false,
        (_, Some(Ok(s))) => match f {
            WsFilter::Changed => s.changes + s.conflicts > 0 || s.operation != RepoOperation::None,
            WsFilter::Ahead => s.ahead > 0,
            WsFilter::Behind => s.behind > 0,
            _ => true,
        },
        _ => false,
    }
}

fn pill(ui: &mut Ui, rect: Rect, text: &str, ic: Option<Icon>, pal: &Palette) -> egui::Response {
    let resp = ui.interact(rect, ui.id().with(("pill", text)), Sense::click());
    let p = ui.painter();
    p.rect_stroke(rect, rect.height() / 2.0, Stroke::new(1.0, if resp.hovered() { pal.text_dim } else { pal.border.gamma_multiply(2.5) }), StrokeKind::Inside);
    let mut x = rect.left() + 14.0;
    if let Some(i) = ic {
        p.text(pos2(x + 7.0, rect.center().y), Align2::CENTER_CENTER, theme::icon_str(i), theme::icon_font(13.0), pal.text_dim);
        x += 20.0;
    }
    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, text, FontId::proportional(14.0), pal.text);
    p.text(pos2(rect.right() - 18.0, rect.center().y), Align2::CENTER_CENTER, theme::icon_str(Icon::ChevronDown), theme::icon_font(14.0), pal.text);
    resp
}

#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, ws: &mut WorkspaceUi, recent: &mut Vec<String>, summaries: &Summaries, cloning: Option<&str>, default_dir: &str, pal: &Palette, actions: &mut Vec<UiAction>) {
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, pal.app_bg);
    // Positions follow the reference's proportions (fractions of the width).
    let w = full.width();
    let fx = |f: f32| full.left() + w * f;
    let left = fx(0.035);
    let right = fx(0.968);

    // ---- Title --------------------------------------------------------------
    let ty = full.top() + 52.0;
    match crate::branding::logo_texture(ui.ctx()) {
        Some(tex) => {
            // The GitSquid logo, at its own proportions.
            let sz = tex.size_vec2();
            let h = 34.0;
            let w = h * sz.x / sz.y;
            let r = Rect::from_center_size(pos2(left + 14.0, ty), vec2(w, h));
            ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            ui.painter().text(pos2(left + 13.0, ty), Align2::CENTER_CENTER, theme::icon_str(Icon::LayoutGrid), theme::icon_font(27.0), pal.text_strong);
        }
    }
    ui.painter().text(pos2(left + 42.0, ty), Align2::LEFT_CENTER, "Workspace", FontId::proportional(28.0), pal.text_strong);

    // ---- Filter tabs with counts -----------------------------------------
    let counts = |f: WsFilter| recent.iter().filter(|p| matches_filter(f, summaries.get(*p))).count();
    let tabs = [(WsFilter::All, "ALL"), (WsFilter::Changed, "CHANGED"), (WsFilter::Ahead, "AHEAD"), (WsFilter::Behind, "BEHIND"), (WsFilter::Missing, "MISSING")];
    let tab_y = full.top() + 116.0;
    let mut x = left + 8.0;
    for (f, label) in tabs {
        let n = counts(f);
        let lw = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), pal.text).size().x;
        let r = Rect::from_min_size(pos2(x - 12.0, tab_y - 18.0), vec2(lw + 52.0, 36.0));
        let resp = ui.interact(r, ui.id().with(("ws-tab", label)), Sense::click());
        let active = ws.filter == f;
        let col = if active { pal.text_strong } else if resp.hovered() { pal.text } else { pal.text_dim };
        ui.painter().text(pos2(x, tab_y), Align2::LEFT_CENTER, label, FontId::proportional(13.0), col);
        let cr = Rect::from_center_size(pos2(x + lw + 18.0, tab_y), vec2(20.0 + if n > 9 { 8.0 } else { 0.0 }, 20.0));
        ui.painter().rect_filled(cr, 10.0, if active { theme::with_alpha(pal.accent, 70) } else { pal.panel_bg2 });
        ui.painter().text(cr.center(), Align2::CENTER_CENTER, n.to_string(), FontId::proportional(12.0), if active { theme::mix(pal.accent, pal.text_strong, 0.5) } else { pal.text_dim });
        if active {
            ui.painter().line_segment([pos2(r.left(), r.bottom() + 4.0), pos2(r.right(), r.bottom() + 4.0)], Stroke::new(2.0, pal.text));
        }
        if resp.clicked() {
            ws.filter = f;
        }
        x = r.right() + 26.0;
    }
    // "+ ADD REPOSITORY" text action.
    let add_r = Rect::from_min_size(pos2(x, tab_y - 14.0), vec2(150.0, 28.0));
    let add = ui.interact(add_r, ui.id().with("ws-add"), Sense::click()).on_hover_text("Open a repository folder (⌘O)");
    let add_col = if add.hovered() { pal.text_strong } else { pal.text };
    ui.painter().text(pos2(x + 6.0, tab_y), Align2::CENTER_CENTER, theme::icon_str(Icon::Plus), theme::icon_font(14.0), add_col);
    ui.painter().text(pos2(x + 18.0, tab_y), Align2::LEFT_CENTER, "ADD REPOSITORY", FontId::proportional(13.0), add_col);
    if add.clicked() {
        actions.push(UiAction::PickAndOpen);
    }
    // Right: segmented Clone | Init, and an outlined "Sample" button.
    let bh = 34.0;
    let sample_r = Rect::from_min_size(pos2(right - 136.0, tab_y - bh / 2.0), vec2(136.0, bh));
    let seg2 = Rect::from_min_size(pos2(sample_r.left() - 8.0 - 84.0, sample_r.top()), vec2(84.0, bh));
    let seg1 = Rect::from_min_size(pos2(seg2.left() - 98.0, sample_r.top()), vec2(98.0, bh));
    for (r, ic, label, act) in [
        (seg1, Icon::Download, "Clone", UiAction::Dialog(Dialog::Clone { url: String::new(), parent: default_dir.to_string(), name: String::new(), branch: String::new(), name_touched: false })),
        (seg2, Icon::FolderPlus, "New", UiAction::Dialog(Dialog::Init { parent: default_dir.to_string(), name: String::new(), branch: "main".into() })),
        (sample_r, Icon::FlaskConical, "Sample repo", UiAction::CreateSample),
    ] {
        let resp = ui.interact(r, ui.id().with(("ws-btn", label)), Sense::click());
        let is_sample = label == "Sample repo";
        let fill = if r == seg1 { theme::with_alpha(pal.accent, 45) } else if resp.hovered() { pal.hover } else { Color32::TRANSPARENT };
        ui.painter().rect_filled(r, 2.0, fill);
        ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, if is_sample { pal.accent } else { pal.border.gamma_multiply(2.5) }), StrokeKind::Inside);
        ui.painter().text(pos2(r.left() + 20.0, r.center().y), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(15.0), pal.text_strong);
        ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(15.0), pal.text_strong);
        if resp.clicked() {
            actions.push(act);
        }
    }

    // ---- Refresh + search -------------------------------------------------
    let sy = full.top() + 175.0;
    let rr = Rect::from_center_size(pos2(left + 18.0, sy), vec2(28.0, 28.0));
    let refresh = ui.interact(rr, ui.id().with("ws-refresh"), Sense::click()).on_hover_text("Refresh repository status");
    ui.painter().text(rr.center(), Align2::CENTER_CENTER, theme::icon_str(Icon::RefreshCw), theme::icon_font(17.0), if refresh.hovered() { pal.text_strong } else { pal.text_dim });
    if refresh.clicked() {
        actions.push(UiAction::RefreshWorkspace);
    }
    let search_r = Rect::from_min_max(pos2(left + 44.0, sy - 16.5), pos2(right, sy + 16.5));
    ui.painter().rect_filled(search_r, 2.0, pal.input_bg);
    ui.painter().text(pos2(search_r.left() + 18.0, sy), Align2::CENTER_CENTER, theme::icon_str(Icon::Search), theme::icon_font(16.0), pal.text);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(search_r.left() + 38.0, sy - 11.0), pos2(search_r.right() - 8.0, sy + 11.0))));
    child.add(egui::TextEdit::singleline(&mut ws.search).hint_text(RichText::new("Search").size(15.0)).frame(egui::Frame::NONE).font(FontId::proportional(15.0)).desired_width(f32::INFINITY));

    // ---- Pills ------------------------------------------------------------------
    let py = full.top() + 212.0;
    let sort_label = match ws.sort {
        WsSort::Recent => "Sort: Recently opened",
        WsSort::Name => "Sort: Name",
        WsSort::LastCommit => "Sort: Last commit",
    };
    let p1 = pill(ui, Rect::from_min_size(pos2(left, py - 14.0), vec2(200.0, 28.0)), sort_label, Some(Icon::ArrowUpDown), pal);
    if p1.clicked() {
        ws.sort = match ws.sort {
            WsSort::Recent => WsSort::Name,
            WsSort::Name => WsSort::LastCommit,
            WsSort::LastCommit => WsSort::Recent,
        };
    }
    let total_changes: usize = summaries.values().filter_map(|s| s.as_ref().ok()).map(|s| s.changes).sum();
    let p2_text = format!("Changes: {total_changes}");
    let p2 = pill(ui, Rect::from_min_size(pos2(p1.rect.right() + 10.0, py - 14.0), vec2(168.0, 28.0)), &p2_text, Some(Icon::Pencil), pal);
    if p2.clicked() {
        ws.filter = WsFilter::Changed;
    }
    let syncing: usize = summaries.values().filter_map(|s| s.as_ref().ok()).filter(|s| s.ahead + s.behind > 0).count();
    let p3_text = format!("Out of sync: {syncing}");
    let p3 = pill(ui, Rect::from_min_size(pos2(p2.rect.right() + 10.0, py - 14.0), vec2(176.0, 28.0)), &p3_text, Some(Icon::ArrowDownUp), pal);
    if p3.clicked() {
        ws.filter = WsFilter::Ahead;
    }

    // ---- Rows -------------------------------------------------------------------
    let list = Rect::from_min_max(pos2(left, full.top() + 237.0), pos2(right, full.bottom() - 6.0));
    let q = ws.search.trim().to_lowercase();
    let mut rows: Vec<String> = recent
        .iter()
        .filter(|p| matches_filter(ws.filter, summaries.get(*p)))
        .filter(|p| {
            q.is_empty()
                || p.to_lowercase().contains(&q)
                || summaries.get(*p).and_then(|s| s.as_ref().ok()).map(|s| s.branch.clone().unwrap_or_default().to_lowercase().contains(&q) || s.last_subject.to_lowercase().contains(&q)).unwrap_or(false)
        })
        .cloned()
        .collect();
    match ws.sort {
        WsSort::Recent => {}
        WsSort::Name => rows.sort_by_key(|p| p.rsplit('/').next().unwrap_or(p).to_lowercase()),
        WsSort::LastCommit => rows.sort_by_key(|p| std::cmp::Reverse(summaries.get(p).and_then(|s| s.as_ref().ok()).map(|s| s.last_time).unwrap_or(0))),
    }

    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list));
    list_ui.set_clip_rect(list);
    if recent.is_empty() || rows.is_empty() {
        let msg = if recent.is_empty() { "No repositories yet. Add one, clone one, create one - or try the sample repository." } else { "No repository matches this filter." };
        list_ui.painter().text(pos2(list.center().x, list.top() + 60.0), Align2::CENTER_CENTER, msg, FontId::proportional(15.0), pal.text_dim);
    }
    if let Some(c) = cloning {
        list_ui.painter().text(pos2(list.center().x, list.top() + 92.0), Align2::CENTER_CENTER, format!("{c} (progress in the command log)"), FontId::proportional(14.0), pal.accent);
    }
    let row_h = 78.0;
    let mut remove: Option<String> = None;
    egui::ScrollArea::vertical().id_salt("workspace-rows").auto_shrink([false, false]).show(&mut list_ui, |ui| {
        for path in &rows {
            let (r, resp) = ui.allocate_exact_size(vec2(list.width(), row_h), Sense::click());
            let lx = |f: f32| full.left() + w * f;
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(r, 0.0, pal.hover);
            }
            p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, pal.separator));
            let summary = summaries.get(path);
            let name = std::path::Path::new(path).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
            let top = r.top() + 18.0;
            match summary {
                Some(Ok(s)) => {
                    p.text(pos2(lx(0.118) - 16.0, top), Align2::RIGHT_CENTER, age(s.last_time), FontId::proportional(15.0), theme::mix(pal.red, Color32::from_rgb(0xf0, 0x80, 0x60), 0.5));
                    let dot = if s.conflicts > 0 || s.operation != RepoOperation::None { pal.red } else if s.changes > 0 { pal.orange } else { Color32::from_rgb(0x53, 0xa5, 0x51) };
                    p.circle_filled(pos2(lx(0.118), top), 7.0, dot);
                    // Title: repo name + branch.
                    let tx = lx(0.169);
                    let g = p.layout_no_wrap(name.clone(), FontId::proportional(15.5), pal.text_strong);
                    let nw = g.size().x.min(w * 0.17);
                    text_in(p, Rect::from_min_max(pos2(tx, top - 11.0), pos2(tx + nw, top + 11.0)), &name, FontId::proportional(15.5), pal.text_strong);
                    let branch = s.branch.clone().or_else(|| s.head_short.clone().map(|h| format!("@{h}"))).unwrap_or_default();
                    text_in(p, Rect::from_min_max(pos2(tx + nw + 10.0, top - 11.0), pos2(lx(0.32), top + 11.0)), &branch, FontId::proportional(15.5), Color32::from_rgb(0x4e, 0xa8, 0xf0));
                    // Second line: host pill + counts.
                    let y2 = r.top() + 56.0;
                    let host = s.host.to_uppercase();
                    let hw = p.layout_no_wrap(host.clone(), FontId::proportional(12.0), pal.text).size().x + 18.0;
                    let hr = Rect::from_min_size(pos2(tx, y2 - 10.0), vec2(hw, 20.0));
                    p.rect_stroke(hr, 10.0, Stroke::new(1.0, pal.text_dim), StrokeKind::Inside);
                    p.text(hr.center(), Align2::CENTER_CENTER, host, FontId::proportional(12.0), pal.text);
                    let mut cx = hr.right() + 14.0;
                    for (ic, n) in [(Icon::Pencil, s.changes), (Icon::ArrowUp, s.ahead as usize), (Icon::ArrowDown, s.behind as usize)] {
                        p.text(pos2(cx + 7.0, y2), Align2::CENTER_CENTER, theme::icon_str(ic), theme::icon_font(13.0), pal.text_dim);
                        p.text(pos2(cx + 18.0, y2), Align2::LEFT_CENTER, n.to_string(), FontId::proportional(14.0), pal.text_dim);
                        cx += 42.0;
                    }
                    // Author avatars (last committer).
                    let ac = pos2(lx(0.33), r.center().y);
                    p.circle_filled(ac, 16.0, theme::mix(theme::author_color(&s.last_email), Color32::BLACK, 0.2));
                    p.text(ac, Align2::CENTER_CENTER, theme::initials(&s.last_author), FontId::proportional(12.0), Color32::WHITE);
                    let ac2 = pos2(lx(0.40), r.center().y);
                    p.circle_filled(ac2, 16.0, pal.panel_bg2);
                    p.text(ac2, Align2::CENTER_CENTER, theme::icon_str(Icon::GitBranch), theme::icon_font(14.0), pal.text_dim);
                    // Last commit + location.
                    let mx = lx(0.553);
                    let mr = lx(0.74);
                    text_in(p, Rect::from_min_max(pos2(mx, r.top() + 18.0), pos2(mr, r.top() + 40.0)), &s.last_subject, FontId::proportional(14.0), pal.text);
                    text_in(p, Rect::from_min_max(pos2(mx, r.top() + 37.0), pos2(mr, r.top() + 59.0)), &shorten_home(path), FontId::proportional(14.5), pal.text_dim);
                }
                Some(Err(e)) => {
                    p.circle_filled(pos2(lx(0.118), top), 7.0, pal.text_faint);
                    text_in(p, Rect::from_min_max(pos2(lx(0.169), top - 11.0), pos2(lx(0.5), top + 11.0)), &name, FontId::proportional(15.5), pal.text_dim);
                    text_in(p, Rect::from_min_max(pos2(lx(0.169), r.top() + 42.0), pos2(lx(0.74), r.top() + 64.0)), &format!("Unavailable: {e}"), FontId::proportional(13.0), pal.red);
                }
                None => {
                    ui.put(Rect::from_center_size(pos2(lx(0.118), top), vec2(14.0, 14.0)), egui::Spinner::new().size(14.0));
                    text_in(ui.painter(), Rect::from_min_max(pos2(lx(0.169), top - 11.0), pos2(lx(0.5), top + 11.0)), &name, FontId::proportional(15.5), pal.text);
                }
            }
            // Outlined action button with a menu part.
            let br = Rect::from_min_max(pos2(lx(0.758), r.center().y - 16.0), pos2(lx(0.913), r.center().y + 16.0));
            let split = br.right() - 34.0;
            let main_r = Rect::from_min_max(br.min, pos2(split, br.max.y));
            let menu_r = Rect::from_min_max(pos2(split, br.min.y), br.max);
            let ok = !matches!(summary, Some(Err(_)));
            let main = ui.interact(main_r, ui.id().with(("ws-open", path)), Sense::click());
            let menu = ui.interact(menu_r, ui.id().with(("ws-menu", path)), Sense::click());
            let p = ui.painter();
            // Measured from the reference: fill #2d3c31, border #74b667.
            let border = Color32::from_rgb(0x74, 0xb6, 0x67);
            p.rect_filled(br, 2.0, if main.hovered() || menu.hovered() { Color32::from_rgb(0x36, 0x4a, 0x3b) } else { Color32::from_rgb(0x2d, 0x3c, 0x31) });
            p.rect_stroke(br, 2.0, Stroke::new(1.0, border), StrokeKind::Inside);
            p.line_segment([pos2(split, br.top()), pos2(split, br.bottom())], Stroke::new(1.0, border));
            p.text(pos2(main_r.left() + 14.0, br.center().y), Align2::LEFT_CENTER, if ok { "Open repository" } else { "Remove from list" }, FontId::proportional(14.0), pal.text_strong);
            p.text(menu_r.center(), Align2::CENTER_CENTER, "▾", FontId::proportional(14.0), pal.text_strong);
            if main.clicked() || (resp.double_clicked() && ok) {
                if ok {
                    actions.push(UiAction::OpenRepo(path.clone()));
                } else {
                    remove = Some(path.clone());
                }
            }
            egui::Popup::menu(&menu).show(|ui| {
                if ui.add_enabled(ok, egui::Button::new("Open repository")).clicked() {
                    actions.push(UiAction::OpenRepo(path.clone()));
                    ui.close();
                }
                if ui.add_enabled(ok, egui::Button::new("Show in Finder")).clicked() {
                    actions.push(UiAction::RevealPath(path.clone()));
                    ui.close();
                }
                if ui.add_enabled(ok, egui::Button::new("Open terminal here")).clicked() {
                    actions.push(UiAction::TerminalAt(path.clone()));
                    ui.close();
                }
                if ui.button("Copy path").clicked() {
                    actions.push(UiAction::Copy(path.clone()));
                    ui.close();
                }
                ui.separator();
                if ui.button("Remove from list").clicked() {
                    remove = Some(path.clone());
                    ui.close();
                }
            });
            resp.on_hover_text(path.as_str());
        }
    });
    if let Some(p) = remove {
        recent.retain(|x| x != &p);
    }
}

fn shorten_home(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let tmp = std::env::temp_dir().to_string_lossy().trim_end_matches('/').to_string();
    short_location(path, &home, &tmp)
}

/// Where a repository lives, short enough to read at a glance: its parent
/// folder with `~` for home (`~/Developer`), `…/` when deeper, and
/// "temporary folder" for the system temp area. The full path is the
/// row's tooltip.
fn short_location(path: &str, home: &str, tmp: &str) -> String {
    let parent = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let in_tmp = !tmp.is_empty() && (parent.starts_with(tmp) || parent.starts_with(&format!("/private{tmp}")));
    if in_tmp {
        let last = std::path::Path::new(&parent).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return format!("temporary folder · {last}");
    }
    let (prefix, rest) = match parent.strip_prefix(home) {
        Some(r) if !home.is_empty() => ("~", r.to_string()),
        _ => ("", parent.clone()),
    };
    let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    match parts.len() {
        0 => if prefix.is_empty() { "/".into() } else { "~".into() },
        1 | 2 => format!("{prefix}/{}", parts.join("/")),
        _ => format!("{prefix}/…/{}", parts[parts.len() - 2..].join("/")),
    }
}

#[cfg(test)]
mod tests {
    use super::short_location;

    #[test]
    fn locations_are_short() {
        assert_eq!(short_location("/Users/me/Developer/app", "/Users/me", "/tmp"), "~/Developer");
        assert_eq!(short_location("/Users/me/a/b/c/d/app", "/Users/me", "/tmp"), "~/…/c/d");
        assert_eq!(short_location("/opt/src/app", "/Users/me", "/tmp"), "/opt/src");
        assert_eq!(short_location("/var/folders/zv/T/gitsquid-sample-1/app", "/Users/me", "/var/folders/zv/T"), "temporary folder · gitsquid-sample-1");
        assert_eq!(short_location("/private/var/folders/zv/T/s/app", "/Users/me", "/var/folders/zv/T"), "temporary folder · s");
    }
}
