//! Tab state: graph rows and commit rows share one index space (WIP row
//! included), labels map to the right rows, and tabs don't share state.

mod common;

use common::*;
use gitsquid::git::repo;
use gitsquid::ui::state::{RepoTab, Selection, WIP_ID};

fn loaded_tab(id: u64, dir: &std::path::Path) -> RepoTab {
    let r = runner();
    let mut tab = RepoTab::new(id, dir.to_path_buf());
    let info = repo::open(&r, dir).unwrap();
    tab.snapshot = Some(repo::snapshot(&r, &info).unwrap());
    tab.commits = repo::history(&r, &info, 0, 10_000).unwrap();
    tab.info = Some(info);
    tab.rebuild();
    tab
}

#[test]
fn rows_align_with_wip_row() {
    let dir = temp_dir("ui").join("payment-service");
    gitsquid::sample::create_sample_repo(&dir).unwrap();
    let tab = loaded_tab(1, &dir);
    assert!(tab.has_wip, "sample has uncommitted changes");
    assert_eq!(tab.rows(), tab.commits.len() + 1);
    assert_eq!(tab.layout.rows(), tab.rows(), "graph rows == list rows");
    assert!(tab.commit_at(0).is_none(), "row 0 is the WIP node");
    for (i, c) in tab.commits.iter().enumerate() {
        assert_eq!(tab.row_of_sha(&c.sha), Some(i + 1));
        assert_eq!(tab.commit_at(i + 1).unwrap().sha, c.sha);
    }
    // WIP row's only edge goes to HEAD's row.
    let head = tab.snapshot.as_ref().unwrap().head_sha.clone().unwrap();
    let wip_edges: Vec<_> = tab.layout.edges.iter().filter(|e| e.child == 0).collect();
    assert_eq!(wip_edges.len(), 1);
    assert_eq!(wip_edges[0].parent, tab.row_of_sha(&head).map(|r| r as u32));
    // Every ref label sits on the row of the commit it points to.
    let snap = tab.snapshot.as_ref().unwrap();
    for (sha, idx) in &tab.refs_at {
        for &i in idx {
            assert_eq!(&snap.refs[i].target, sha);
        }
        assert!(tab.row_of_sha(sha).is_some());
    }
    let _ = WIP_ID;
}

#[test]
fn tabs_are_independent() {
    let d1 = temp_dir("ui-a").join("one");
    let d2 = temp_dir("ui-b").join("two");
    gitsquid::sample::create_sample_repo(&d1).unwrap();
    let mut b = gitsquid::sample::Builder::new(&d2);
    b.init().unwrap();
    b.commit("x", "1", "only commit").unwrap();
    let mut t1 = loaded_tab(1, &d1);
    let t2 = loaded_tab(2, &d2);
    t1.selected = Selection::Commit(t1.commits[3].sha.clone());
    assert_eq!(t2.selected, Selection::None);
    assert_eq!(t2.rows(), 1);
    assert!(!t2.has_wip);
    assert_ne!(t1.info.as_ref().unwrap().root, t2.info.as_ref().unwrap().root);
}

/// Drive the real virtualized widget. A graph-only thumb can pass a lane-width
/// calculation while leaving the last columns unreachable.
#[test]
fn horizontal_wheel_reveals_the_sha_header_and_its_rows() {
    use eframe::egui::{self, pos2, vec2, Event, Rect, Shape};
    use gitsquid::settings::{GraphPrefs, ThemeChoice};
    use gitsquid::ui::{graph_view, theme};

    let dir = temp_dir("history-scroll").join("parallel-branches");
    gitsquid::sample::create_wide_repo(&dir, 10).unwrap();
    let mut tab = loaded_tab(1, &dir);
    let first_sha = tab.commits[0].short().to_owned();
    let ctx = egui::Context::default();
    theme::install_fonts(&ctx);
    let mut prefs = GraphPrefs::default();
    let pal = theme::Palette::for_theme(ThemeChoice::Dark);
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 220.0));
    let mut frame = |events| {
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        ctx.run_ui(input, |root| {
            egui::CentralPanel::no_frame().show(root, |ui| graph_view::show(ui, &mut tab, &mut prefs, &pal, &mut Vec::new()));
        }).shapes
    };
    let text_x = |shapes: &[eframe::epaint::ClippedShape], label: &str| {
        shapes.iter().find_map(|item| match &item.shape {
            Shape::Text(t) if t.galley.text() == label && item.clip_rect.contains_rect(t.visual_bounding_rect()) => Some(t.pos.x),
            _ => None,
        })
    };

    let start = frame(Vec::new());
    assert!(text_x(&start, "BRANCH / TAG").is_some());
    assert!(text_x(&start, "SHA").is_none());
    // Pointer over the refs column, outside the graph itself.
    frame(vec![
        Event::PointerMoved(pos2(30.0, 100.0)),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(-2000.0, 0.0),
            modifiers: Default::default(),
            phase: egui::TouchPhase::Move,
        },
    ]);
    let mut end = frame(Vec::new());
    for _ in 0..25 {
        end = frame(Vec::new());
    }
    let header_x = text_x(&end, "SHA").expect("rightmost header fully visible");
    let cell_x = text_x(&end, &first_sha).expect("rightmost cell fully visible");
    assert!((header_x - cell_x).abs() < 1.0);
    assert!(text_x(&end, "BRANCH / TAG").is_none());
    assert!(tab.graph_scroll_x > graph_view::graph_content_width(tab.layout.max_lane));
}
