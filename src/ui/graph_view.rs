//! The commit graph: one virtualised list where the ref badges, the lane
//! drawing and the commit columns share the same row coordinates.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui};
use eframe::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use lucide_icons::Icon;

use super::actions::UiAction;
use super::theme::{self, lane_color, mix, with_alpha, Palette};
use crate::git::model::{GitRef, RefKind};
use crate::graph::SegKind;
use crate::settings::GraphPrefs;
use super::state::{ContextTarget, RepoTab, Selection};

/// Row height in points (GitKraken GRAPH_ROW_HEIGHT).
pub const ROW_H: f32 = 28.0;
/// Horizontal distance between lanes (COMMIT_COLUMN_WIDTH).
pub const LANE_W: f32 = 22.0;
/// Commit node radius (COMMIT_NODE_DIAMETER 22 incl. ring).
pub const NODE_R: f32 = 9.5;
pub const MERGE_R: f32 = 5.0;
/// Radius of the bends (COMMIT_ZONE_EDGE_ARC_RADIUS).
pub const ARC_R: f32 = 11.0;
pub const LINE_W: f32 = 2.0;
pub const GRAPH_PAD: f32 = 8.0;
const HEADER_H: f32 = 24.0;

struct Columns {
    refs: Rect,
    graph: Rect,
    message: Rect,
    author: Option<Rect>,
    date: Option<Rect>,
    sha: Option<Rect>,
}

fn columns(full: Rect, prefs: &GraphPrefs, lane_width: f32) -> Columns {
    let graph_width = prefs.graph_width.max(lane_width);
    let fixed: f32 = [(prefs.show_author, prefs.author_width), (prefs.show_date, prefs.date_width), (prefs.show_sha, prefs.sha_width)]
        .iter()
        .filter(|(s, _)| *s)
        .map(|(_, w)| *w)
        .sum();
    let msg_w = (full.width() - prefs.refs_width - graph_width - fixed).max(240.0);
    let mut x = full.left();
    let mut take = |w: f32| {
        let r = Rect::from_min_max(pos2(x, full.top()), pos2(x + w, full.bottom()));
        x += w;
        r
    };
    let refs = take(prefs.refs_width);
    let graph = take(graph_width);
    let message = take(msg_w);
    let author = prefs.show_author.then(|| take(prefs.author_width));
    let date = prefs.show_date.then(|| take(prefs.date_width));
    let sha = prefs.show_sha.then(|| take(prefs.sha_width));
    Columns { refs, graph, message, author, date, sha }
}

/// Width the lanes need: padding on both sides plus one column per lane.
pub fn graph_content_width(max_lane: u16) -> f32 {
    GRAPH_PAD * 2.0 + (max_lane as f32 + 1.0) * LANE_W
}

pub fn text_in(painter: &egui::Painter, rect: Rect, text: &str, font: FontId, color: Color32) -> Rect {
    if rect.width() <= 4.0 {
        return Rect::NOTHING;
    }
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let galley = painter.layout_job(job);
    let pos = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let r = Rect::from_min_size(pos, galley.size());
    painter.galley(pos, galley, color);
    r
}

fn text_width(painter: &egui::Painter, text: &str, font: FontId) -> f32 {
    painter.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

pub fn format_time(ts: i64, with_time: bool) -> String {
    use chrono::{Local, TimeZone};
    match Local.timestamp_opt(ts, 0).single() {
        Some(t) => {
            if with_time {
                t.format("%-m/%-d/%Y @ %-I:%M %p").to_string()
            } else {
                t.format("%-m/%-d/%Y %-I:%M %p").to_string()
            }
        }
        None => String::new(),
    }
}

/// A badge = one or more refs shown together (local + its upstream merge into one).
struct Badge {
    label: String,
    icons: Vec<Icon>,
    is_head: bool,
    kind: RefKind,
    full: String,
    tooltip: String,
}

fn badges_for(tab: &RepoTab, sha: &str) -> Vec<Badge> {
    let Some(snap) = &tab.snapshot else { return Vec::new() };
    let Some(idx) = tab.refs_at.get(sha) else { return Vec::new() };
    let refs: Vec<&GitRef> = idx.iter().map(|&i| &snap.refs[i]).collect();
    let mut used = vec![false; refs.len()];
    let mut out = Vec::new();
    for (i, r) in refs.iter().enumerate() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut icons = Vec::new();
        let mut tooltip = r.full.clone();
        match r.kind {
            RefKind::Local => {
                icons.push(Icon::Laptop);
                let mut has_cloud = false;
                // Merge remote refs with the same branch name pointing here.
                for (j, o) in refs.iter().enumerate() {
                    if !used[j] && o.kind == RefKind::Remote {
                        let short = o.name.splitn(2, '/').nth(1).unwrap_or("");
                        if short == r.name || r.upstream.as_deref() == Some(o.name.as_str()) {
                            used[j] = true;
                            if !has_cloud {
                                has_cloud = true;
                                icons.push(Icon::Cloud);
                            }
                            tooltip.push('\n');
                            tooltip.push_str(&o.full);
                        }
                    }
                }
            }
            RefKind::Remote => icons.push(Icon::Cloud),
            RefKind::Tag => icons.push(Icon::Tag),
        }
        if r.kind == RefKind::Local {
            if r.ahead > 0 || r.behind > 0 {
                tooltip.push_str(&format!("\n{} ahead, {} behind {}", r.ahead, r.behind, r.upstream.clone().unwrap_or_default()));
            }
        }
        out.push(Badge { label: r.name.clone(), icons, is_head: r.is_head, kind: r.kind, full: r.full.clone(), tooltip });
    }
    out
}

fn arc_points(center: Pos2, r: f32, a0: f32, a1: f32, out: &mut Vec<Pos2>) {
    let steps = 8;
    for i in 0..=steps {
        let t = a0 + (a1 - a0) * (i as f32 / steps as f32);
        out.push(pos2(center.x + r * t.cos(), center.y + r * t.sin()));
    }
}

/// Draw the lines of one row. `x_of` maps a lane to its x position.
fn paint_segments(painter: &egui::Painter, tab: &RepoTab, row: usize, top: f32, x_of: &dyn Fn(u16) -> f32, dim: bool) {
    let yc = top + ROW_H / 2.0;
    let ybot = top + ROW_H;
    let node_lane = tab.layout.lanes[row];
    let xn = x_of(node_lane);
    let r = ARC_R.min(LANE_W / 2.0).min(ROW_H / 2.0 - 1.0);
    for seg in tab.layout.segments(row) {
        let edge = tab.layout.edges[seg.edge as usize];
        let wip_edge = tab.has_wip && edge.child == 0;
        let mut color = lane_color(seg.lane);
        if dim {
            color = with_alpha(color, 90);
        }
        let stroke = Stroke::new(LINE_W, color);
        let xc = x_of(seg.lane);
        let mut pts: Vec<Pos2> = Vec::with_capacity(16);
        match seg.kind {
            SegKind::Pass => {
                pts.push(pos2(xc, top));
                pts.push(pos2(xc, ybot));
            }
            SegKind::Start => {
                if seg.lane == node_lane {
                    pts.push(pos2(xc, yc));
                    pts.push(pos2(xc, ybot));
                } else if xc > xn {
                    pts.push(pos2(xn, yc));
                    arc_points(pos2(xc - r, yc + r), r, -std::f32::consts::FRAC_PI_2, 0.0, &mut pts);
                    pts.push(pos2(xc, ybot));
                } else {
                    pts.push(pos2(xn, yc));
                    arc_points(pos2(xc + r, yc + r), r, -std::f32::consts::FRAC_PI_2, -std::f32::consts::PI, &mut pts);
                    pts.push(pos2(xc, ybot));
                }
            }
            SegKind::End => {
                if seg.lane == node_lane {
                    pts.push(pos2(xc, top));
                    pts.push(pos2(xc, yc));
                } else if xc > xn {
                    pts.push(pos2(xc, top));
                    arc_points(pos2(xc - r, yc - r), r, 0.0, std::f32::consts::FRAC_PI_2, &mut pts);
                    pts.push(pos2(xn, yc));
                } else {
                    pts.push(pos2(xc, top));
                    arc_points(pos2(xc + r, yc - r), r, std::f32::consts::PI, std::f32::consts::FRAC_PI_2, &mut pts);
                    pts.push(pos2(xn, yc));
                }
            }
        }
        if wip_edge {
            for w in pts.windows(2) {
                painter.extend(Shape::dashed_line(&[w[0], w[1]], Stroke::new(1.5, with_alpha(color, 200)), 3.0, 3.0));
            }
        } else {
            painter.add(Shape::line(pts, stroke));
        }
    }
}

fn show_header(ui: &mut Ui, header: Rect, cols: &Columns, lane_width: f32, prefs: &mut GraphPrefs, pal: &Palette) {
    ui.painter().rect_filled(header, 0.0, pal.panel_bg);
    ui.painter().line_segment([header.left_bottom(), header.right_bottom()], Stroke::new(1.0, pal.border));
    let hfont = FontId::proportional(11.0);
    let label = |r: Rect, t: &str| {
        let cell = Rect::from_min_max(pos2(r.left(), header.top()), pos2(r.right(), header.bottom()));
        text_in(ui.painter(), cell.shrink2(vec2(8.0, 0.0)), t, hfont.clone(), pal.text_faint);
    };
    label(cols.refs, "BRANCH / TAG");
    label(cols.graph, "GRAPH");
    label(cols.message, "COMMIT MESSAGE");
    if let Some(r) = cols.author {
        label(r, "AUTHOR");
    }
    if let Some(r) = cols.date {
        label(r, "DATE / TIME");
    }
    if let Some(r) = cols.sha {
        label(r, "SHA");
    }
    // Column visibility menu on header right-click.
    let header_resp = ui.interact(header, ui.id().with("graph-header"), Sense::click());
    header_resp.context_menu(|ui| {
        ui.checkbox(&mut prefs.show_author, "Show author");
        ui.checkbox(&mut prefs.show_date, "Show date");
        ui.checkbox(&mut prefs.show_sha, "Show SHA");
        if ui.button("Reset column widths").clicked() {
            let d = GraphPrefs::default();
            prefs.refs_width = d.refs_width;
            prefs.graph_width = d.graph_width;
            prefs.author_width = d.author_width;
            prefs.date_width = d.date_width;
            prefs.sha_width = d.sha_width;
            ui.close();
        }
    });

    // Draggable separators.
    let mut seps: Vec<(f32, u8)> = vec![(cols.refs.right(), 0), (cols.graph.right(), 1)];
    if let Some(r) = cols.author {
        seps.push((r.left(), 2));
    }
    if let Some(r) = cols.date {
        seps.push((r.left(), 3));
    }
    if let Some(r) = cols.sha {
        seps.push((r.left(), 4));
    }
    for (x, which) in seps {
        let hit = Rect::from_center_size(pos2(x, header.center().y), vec2(8.0, HEADER_H));
        let resp = ui.interact(hit, ui.id().with(("graph-col-sep", which)), Sense::click_and_drag());
        let resp = if which == 1 { resp.on_hover_text("Drag to resize - double-click to fit the graph's lanes") } else { resp };
        if which == 1 && resp.double_clicked() {
            // Fit the GRAPH column to this repository's lanes.
            prefs.graph_width = lane_width.max(40.0);
        }
        let hovered = resp.hovered() || resp.dragged();
        ui.painter().line_segment([pos2(x, header.top() + 5.0), pos2(x, header.bottom() - 5.0)], Stroke::new(1.0, if hovered { pal.accent } else { pal.border }));
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if resp.dragged() {
            let dx = resp.drag_delta().x;
            match which {
                0 => prefs.refs_width = (prefs.refs_width + dx).clamp(40.0, 400.0),
                1 => prefs.graph_width = (cols.graph.width() + dx).clamp(lane_width, lane_width.max(1200.0)),
                2 => prefs.author_width = (prefs.author_width - dx).clamp(40.0, 300.0),
                3 => prefs.date_width = (prefs.date_width - dx).clamp(60.0, 300.0),
                _ => prefs.sha_width = (prefs.sha_width - dx).clamp(50.0, 200.0),
            }
        }
    }
}

pub fn show(ui: &mut Ui, tab: &mut RepoTab, prefs: &mut GraphPrefs, pal: &Palette, actions: &mut Vec<UiAction>) {
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, pal.graph_bg);

    let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER_H));
    let body = Rect::from_min_max(header.left_bottom(), full.max);
    let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
    body_ui.shrink_clip_rect(body);
    body_ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    let lane_width = graph_content_width(tab.layout.max_lane);
    let rows = tab.rows();
    let selected_row = tab.selected_row();
    let scroll_to = tab.scroll_to_row.take();
    let search = tab.search.trim().to_lowercase();

    // Allocate the actual table width even though only visible rows are painted.
    // The header uses these very same column rectangles after the body is drawn.
    // Wheel events above the sticky header should pan the same table.
    let header_dx = if ui.rect_contains_pointer(header) {
        ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.x))
    } else { 0.0 };
    let scroll = egui::ScrollArea::both()
        .id_salt(("graph-scroll", tab.id))
        .min_scrolled_width(0.0)
        .auto_shrink([false, false])
        .show_viewport(&mut body_ui, |ui, viewport| {
            let origin = ui.next_widget_position();
            let cols = columns(Rect::from_min_size(origin, viewport.size()), prefs, lane_width);
            let last_col = cols.sha.or(cols.date).or(cols.author).unwrap_or(cols.message);
            let total = vec2(last_col.right() - origin.x, rows as f32 * ROW_H);
            let max_x = (total.x - viewport.width()).max(0.0);
            let target_x = (tab.graph_scroll_x - header_dx).clamp(0.0, max_x);
            if (target_x - viewport.min.x).abs() > 0.01 {
                ui.scroll_with_delta_animation(vec2(viewport.min.x - target_x, 0.0), egui::style::ScrollAnimation::none());
            }
            let (rect, response) = ui.allocate_exact_size(total, Sense::click());
            let painter = ui.painter_at(ui.clip_rect());
            let first = ((viewport.min.y / ROW_H).floor().max(0.0)) as usize;
            let last = (((viewport.max.y / ROW_H).ceil()) as usize + 1).min(rows);
            let graph_clip = Rect::from_min_max(pos2(cols.graph.left(), ui.clip_rect().top()), pos2(cols.graph.right(), ui.clip_rect().bottom()));
            let origin = cols.graph.left() + GRAPH_PAD;
            let x_of = move |lane: u16| origin + lane as f32 * LANE_W + LANE_W / 2.0;

            if let Some(r) = scroll_to {
                let rr = Rect::from_min_size(pos2(ui.clip_rect().center().x, rect.top() + r as f32 * ROW_H), vec2(0.0, ROW_H));
                ui.scroll_to_rect(rr.expand2(vec2(0.0, ROW_H * 2.0)), None);
            }

            let hover_row = response.hover_pos().map(|p| ((p.y - rect.top()) / ROW_H) as usize).filter(|r| *r < rows);
            let mut badge_hits: Vec<(Rect, String, String)> = Vec::new();
            let font = FontId::proportional(13.0);
            let small = FontId::proportional(12.0);

            for row in first..last {
                let top = rect.top() + row as f32 * ROW_H;
                let row_rect = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), ROW_H));
                let node_lane = tab.layout.lanes[row];
                let lc = lane_color(node_lane);
                let commit = tab.commit_at(row).cloned();
                let is_selected = selected_row == Some(row);
                let matches = !search.is_empty()
                    && commit.as_ref().map(|c| c.subject.to_lowercase().contains(&search) || c.sha.starts_with(&search) || c.author.to_lowercase().contains(&search)).unwrap_or(false);

                // Row background: lane tint behind the graph, selection / hover across.
                let xn = x_of(node_lane);
                let tint = Rect::from_min_max(pos2(xn.max(cols.graph.left()), top + 2.0), pos2(cols.graph.right(), top + ROW_H - 2.0));
                painter.rect_filled(tint, 0.0, with_alpha(lc, if pal.dark { 30 } else { 26 }));
                if is_selected {
                    painter.rect_filled(Rect::from_min_max(pos2(xn.max(cols.graph.left()), top + 1.0), pos2(rect.right(), top + ROW_H - 1.0)), 0.0, pal.selection);
                    painter.rect_filled(Rect::from_min_max(pos2(cols.refs.left(), top + 1.0), pos2(cols.refs.right(), top + ROW_H - 1.0)), 0.0, with_alpha(pal.selection, 120));
                } else if hover_row == Some(row) {
                    painter.rect_filled(row_rect, 0.0, pal.hover);
                }
                if matches {
                    painter.rect_filled(Rect::from_min_size(pos2(cols.message.left(), top + 2.0), vec2(3.0, ROW_H - 4.0)), 1.0, pal.yellow);
                }

                // Ref badges.
                if let Some(c) = &commit {
                    let badges = badges_for(tab, &c.sha);
                    if !badges.is_empty() {
                        let area = cols.refs.shrink2(vec2(6.0, 0.0));
                        let mut x = area.left();
                        let bh = 20.0;
                        let extra = badges.len().saturating_sub(1);
                        for (bi, b) in badges.iter().enumerate() {
                            let icons_w = b.icons.len() as f32 * 16.0;
                            let reserve_more = if bi == 0 && extra > 0 { 30.0 } else { 0.0 };
                            let avail = area.right() - x - reserve_more;
                            if avail < 34.0 || bi > 0 {
                                break;
                            }
                            let head_w = if b.is_head { 16.0 } else { 0.0 };
                            let lw = text_width(&painter, &b.label, small.clone()).min(avail - icons_w - head_w - 14.0).max(10.0);
                            let w = (lw + icons_w + head_w + 14.0).min(avail);
                            let br = Rect::from_min_size(pos2(x, top + (ROW_H - bh) / 2.0), vec2(w, bh));
                            let fill = if b.kind == RefKind::Tag { mix(lc, pal.graph_bg, 0.72) } else { mix(lc, pal.graph_bg, 0.55) };
                            painter.rect_filled(br, 3.0, fill);
                            if b.is_head {
                                painter.rect_stroke(br, 3.0, Stroke::new(1.0, with_alpha(Color32::WHITE, 160)), StrokeKind::Inside);
                            }
                            let mut tx = br.left() + 6.0;
                            if b.is_head {
                                painter.text(pos2(tx, br.center().y), Align2::LEFT_CENTER, theme::icon_str(Icon::Check), theme::icon_font(12.0), Color32::WHITE);
                                tx += 16.0;
                            }
                            let label_font = if b.is_head { FontId::proportional(12.5) } else { small.clone() };
                            text_in(&painter, Rect::from_min_max(pos2(tx, br.top()), pos2(br.right() - icons_w - 6.0, br.bottom())), &b.label, label_font, Color32::WHITE);
                            let mut ix = br.right() - icons_w - 2.0;
                            for ic in &b.icons {
                                painter.text(pos2(ix + 8.0, br.center().y), Align2::CENTER_CENTER, theme::icon_str(*ic), theme::icon_font(12.0), with_alpha(Color32::WHITE, 220));
                                ix += 16.0;
                            }
                            let all_tip: Vec<String> = badges.iter().map(|b| b.tooltip.clone()).collect();
                            badge_hits.push((br, b.full.clone(), all_tip.join("\n")));
                            x = br.right() + 4.0;
                            // Connector from the badge to the node.
                            let cx0 = cols.refs.right();
                            painter.line_segment([pos2(br.right(), br.center().y), pos2(cx0, br.center().y)], Stroke::new(1.0, with_alpha(lc, 120)));
                            if xn > cols.graph.left() {
                                painter.with_clip_rect(graph_clip).line_segment([pos2(cx0, br.center().y), pos2(xn - NODE_R, br.center().y)], Stroke::new(1.0, with_alpha(lc, 120)));
                            }
                        }
                        if extra > 0 {
                            let mr = Rect::from_min_size(pos2(x, top + 5.0), vec2(26.0, 18.0));
                            painter.rect_filled(mr, 9.0, mix(lc, pal.graph_bg, 0.7));
                            painter.text(mr.center(), Align2::CENTER_CENTER, format!("+{extra}"), FontId::proportional(11.0), Color32::WHITE);
                            let all_tip: Vec<String> = badges.iter().map(|b| b.tooltip.clone()).collect();
                            badge_hits.push((mr, badges[1].full.clone(), all_tip.join("\n")));
                        }
                    }
                }

                // Lines and node.
                let gp = painter.with_clip_rect(graph_clip.intersect(painter.clip_rect()));
                let dim = !search.is_empty() && !matches && commit.is_some();
                paint_segments(&gp, tab, row, top, &x_of, dim);
                let center = pos2(xn, top + ROW_H / 2.0);
                match &commit {
                    None => {
                        // Work in progress node.
                        let pts: Vec<Pos2> = (0..=24).map(|i| {
                            let t = i as f32 / 24.0 * std::f32::consts::TAU;
                            pos2(center.x + NODE_R * t.cos(), center.y + NODE_R * t.sin())
                        }).collect();
                        gp.circle_filled(center, NODE_R, pal.graph_bg);
                        gp.extend(Shape::dashed_line(&pts, Stroke::new(1.5, lc), 3.0, 2.5));
                    }
                    Some(c) if c.is_merge() => {
                        gp.circle_filled(center, MERGE_R + 1.0, pal.graph_bg);
                        gp.circle_filled(center, MERGE_R, lc);
                        if is_selected {
                            gp.circle_stroke(center, MERGE_R + 2.5, Stroke::new(1.5, Color32::WHITE));
                        }
                    }
                    Some(c) => {
                        let fill = mix(theme::author_color(&c.email), Color32::BLACK, 0.35);
                        gp.circle_filled(center, NODE_R, fill);
                        gp.circle_stroke(center, NODE_R, Stroke::new(2.0, lc));
                        gp.text(center, Align2::CENTER_CENTER, theme::initials(&c.author), FontId::proportional(8.5), Color32::WHITE);
                        if is_selected {
                            gp.circle_stroke(center, NODE_R + 2.5, Stroke::new(1.5, Color32::WHITE));
                        }
                        if tab.snapshot.as_ref().and_then(|s| s.head_sha.as_deref()) == Some(c.sha.as_str()) && !tab.has_wip {
                            gp.circle_stroke(center, NODE_R + 2.5, Stroke::new(1.0, with_alpha(Color32::WHITE, 140)));
                        }
                    }
                }

                // Text columns.
                let msg_rect = cols.message.shrink2(vec2(10.0, 0.0));
                let msg_rect = Rect::from_min_max(pos2(msg_rect.left(), top), pos2(msg_rect.right(), top + ROW_H));
                let text_color = if is_selected { pal.text_strong } else if dim { pal.text_faint } else { pal.text };
                match &commit {
                    None => {
                        let st = tab.snapshot.as_ref().map(|s| &s.status);
                        let (m, a, d) = st.map(|s| {
                            let all = s.staged.iter().chain(s.unstaged.iter());
                            let mut m = 0;
                            let mut a = 0;
                            let mut d = 0;
                            for f in all {
                                match f.kind {
                                    crate::git::model::ChangeKind::Added | crate::git::model::ChangeKind::Untracked => a += 1,
                                    crate::git::model::ChangeKind::Deleted => d += 1,
                                    _ => m += 1,
                                }
                            }
                            (m, a, d + s.conflicted.len())
                        }).unwrap_or((0, 0, 0));
                        let op = tab.snapshot.as_ref().map(|s| s.operation).unwrap_or(crate::git::model::RepoOperation::None);
                        let title = if op != crate::git::model::RepoOperation::None { format!("// WIP — {} in progress", op.label().to_lowercase()) } else { "// WIP".to_string() };
                        let r = text_in(&painter, msg_rect, &title, FontId::proportional(13.0), pal.text_dim);
                        let mut x = r.right() + 12.0;
                        for (n, ic, col) in [(m, Icon::Pencil, pal.orange), (a, Icon::Plus, pal.green), (d, Icon::Minus, pal.red)] {
                            if n > 0 && x < msg_rect.right() - 30.0 {
                                painter.text(pos2(x, top + ROW_H / 2.0), Align2::LEFT_CENTER, theme::icon_str(ic), theme::icon_font(12.0), col);
                                painter.text(pos2(x + 15.0, top + ROW_H / 2.0), Align2::LEFT_CENTER, n.to_string(), FontId::proportional(12.0), col);
                                x += 40.0;
                            }
                        }
                    }
                    Some(c) => {
                        text_in(&painter, msg_rect, &c.subject, font.clone(), text_color);
                        let dimc = if is_selected { pal.text } else { pal.text_faint };
                        if let Some(r) = cols.author {
                            text_in(&painter, Rect::from_min_max(pos2(r.left() + 8.0, top), pos2(r.right() - 6.0, top + ROW_H)), &c.author, small.clone(), dimc);
                        }
                        if let Some(r) = cols.date {
                            text_in(&painter, Rect::from_min_max(pos2(r.left() + 8.0, top), pos2(r.right() - 6.0, top + ROW_H)), &format_time(c.time, false), small.clone(), dimc);
                        }
                        if let Some(r) = cols.sha {
                            text_in(&painter, Rect::from_min_max(pos2(r.left() + 8.0, top), pos2(r.right() - 6.0, top + ROW_H)), c.short(), FontId::monospace(11.5), dimc);
                        }
                    }
                }
            }
            // Column separators through the body.
            painter.line_segment([pos2(cols.message.left(), viewport.min.y + rect.top()), pos2(cols.message.left(), viewport.max.y + rect.top())], Stroke::new(1.0, pal.border));

            // "Loading more" footer.
            if tab.has_more && last + 200 >= rows && !tab.loading_history {
                actions.push(UiAction::LoadMore);
            }

            // ---- Interaction -------------------------------------------------
            let pointer = response.interact_pointer_pos().or(response.hover_pos());
            let badge_at = |p: Pos2| badge_hits.iter().find(|(r, _, _)| r.contains(p)).cloned();
            if let Some(p) = response.hover_pos() {
                if let Some((_, _, tip)) = badge_at(p) {
                    response.clone().on_hover_text_at_pointer(tip);
                } else if cols.message.x_range().contains(p.x) {
                    if let Some(c) = tab.commit_at(((p.y - rect.top()) / ROW_H) as usize) {
                        response.clone().on_hover_text_at_pointer(&c.subject);
                    }
                }
            }
            let row_at = |p: Pos2| {
                let r = ((p.y - rect.top()) / ROW_H) as usize;
                (r < rows).then_some(r)
            };
            if response.clicked() || response.secondary_clicked() || response.double_clicked() {
                if let Some(p) = pointer {
                    if let Some(row) = row_at(p) {
                        let sel = match tab.commit_at(row) {
                            Some(c) => Selection::Commit(c.sha.clone()),
                            None => Selection::Wip,
                        };
                        actions.push(UiAction::Select(sel.clone()));
                        if response.secondary_clicked() {
                            tab.context = Some(match (badge_at(p), &sel) {
                                (Some((_, full, _)), _) => ContextTarget::Ref(full),
                                (None, Selection::Commit(s)) => ContextTarget::Commit(s.clone()),
                                _ => ContextTarget::Wip,
                            });
                        }
                        if response.double_clicked() {
                            if let Some((_, full, _)) = badge_at(p) {
                                actions.push(UiAction::CheckoutRef(full));
                            }
                        }
                    }
                }
            }
            let ctx_target = tab.context.clone();
            response.context_menu(|ui| {
                if let Some(t) = &ctx_target {
                    super::menus::context_menu(ui, tab, t, actions);
                }
            });
            cols
    });
    tab.graph_scroll_x = scroll.state.offset.x;
    if rows == 0 {
        let msg = if tab.loading_history || tab.loading_snapshot { "Loading history…" } else { "No commits yet. Stage files and make the first commit." };
        body_ui.painter().text(body.center(), Align2::CENTER_CENTER, msg, FontId::proportional(14.0), pal.text_dim);
    }

    let mut header_ui = ui.new_child(egui::UiBuilder::new().max_rect(header));
    header_ui.shrink_clip_rect(header.with_max_x(scroll.inner_rect.right()));
    show_header(&mut header_ui, header, &scroll.inner, lane_width, prefs, pal);
    ui.advance_cursor_after_rect(full);
}
