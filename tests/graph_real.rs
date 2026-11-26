//! Graph correctness against real repositories: every drawn edge must be a
//! real commit -> parent relationship (checked against `git rev-list
//! --parents`), every relationship must be drawn, lines must be continuous
//! and unambiguous, labels must sit on the right commits, and paging or
//! refreshing must not change the layout.

mod common;

use std::collections::{HashMap, HashSet};

use common::*;
use gitsquid::git::model::{Commit, RefKind};
use gitsquid::git::{exec::RunOpts, repo};
use gitsquid::graph::{self, layout, nodes_from_commits, validate};
use gitsquid::sample::Builder;

fn check_repo(b: &mut Builder) -> (Vec<Commit>, graph::GraphLayout) {
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    let commits = repo::history(&r, &info, 0, 100_000).unwrap();
    let nodes = nodes_from_commits(&commits);
    let g = layout(&nodes);
    validate(&nodes, &g).unwrap_or_else(|e| panic!("invalid layout: {e}"));

    // Edges == git's own parent relationships (stash excluded like the app).
    let truth = r
        .run(&info.root, "t", &["rev-list", "--parents", "--exclude=refs/stash", "--all"], &RunOpts::query())
        .unwrap()
        .text();
    let mut want: HashSet<(String, String)> = HashSet::new();
    for line in truth.lines() {
        let mut it = line.split_whitespace();
        let c = it.next().unwrap().to_string();
        for p in it {
            want.insert((c.clone(), p.to_string()));
        }
    }
    let got: HashSet<(String, String)> = g
        .edges
        .iter()
        .map(|e| {
            let c = &commits[e.child as usize];
            (c.sha.clone(), c.parents[e.parent_index as usize].clone())
        })
        .collect();
    assert_eq!(got, want, "drawn edges differ from git's topology");
    assert_eq!(commits.len(), truth.lines().count(), "every commit is a row, no extra rows");

    // Labels: each ref's target row is the commit git resolves it to.
    let snap = repo::snapshot(&r, &info).unwrap();
    let row_of: HashMap<&str, usize> = commits.iter().enumerate().map(|(i, c)| (c.sha.as_str(), i)).collect();
    for rf in &snap.refs {
        let resolved = r.run(&info.root, "t", &["rev-parse", &format!("{}^{{commit}}", rf.full)], &RunOpts::query()).unwrap().text();
        assert_eq!(rf.target, resolved.trim(), "ref {} target", rf.name);
        assert!(row_of.contains_key(rf.target.as_str()), "ref {} has a row", rf.name);
    }

    // Stable across refreshes.
    let again = repo::history(&r, &info, 0, 100_000).unwrap();
    let g2 = layout(&nodes_from_commits(&again));
    assert_eq!(g.lanes, g2.lanes);
    (commits, g)
}

#[test]
fn linear_history() {
    let mut b = new_repo("linear");
    for i in 0..5 {
        b.commit("f.txt", &i.to_string(), &format!("c{i}")).unwrap();
    }
    let (c, g) = check_repo(&mut b);
    assert_eq!(c.len(), 5);
    assert_eq!(g.max_lane, 0);
}

#[test]
fn two_diverging_branches() {
    let mut b = new_repo("diverge");
    b.commit("f", "1", "base").unwrap();
    b.git(&["switch", "-q", "-c", "other"]).unwrap();
    b.commit("o", "1", "other 1").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    b.commit("m", "1", "main 1").unwrap();
    let (_, g) = check_repo(&mut b);
    assert_eq!(g.max_lane, 1);
}

#[test]
fn many_feature_branches_and_merges() {
    let mut b = new_repo("features");
    b.commit("f", "0", "base").unwrap();
    for i in 0..4 {
        b.git(&["switch", "-q", "-c", &format!("feat/{i}"), "main"]).unwrap();
        b.commit(&format!("f{i}"), "x", &format!("feat {i} a")).unwrap();
        b.commit(&format!("f{i}"), "y", &format!("feat {i} b")).unwrap();
        b.git(&["switch", "-q", "main"]).unwrap();
        b.commit("m", &i.to_string(), &format!("main {i}")).unwrap();
    }
    for i in 0..3 {
        b.git(&["merge", "-q", "--no-ff", "--no-edit", &format!("feat/{i}")]).unwrap();
    }
    check_repo(&mut b);
}

#[test]
fn fast_forward_and_deleted_branch() {
    let mut b = new_repo("ff");
    b.commit("f", "0", "base").unwrap();
    b.git(&["switch", "-q", "-c", "topic"]).unwrap();
    b.commit("t", "1", "topic").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    b.git(&["merge", "-q", "--ff-only", "topic"]).unwrap();
    b.git(&["branch", "-q", "-d", "topic"]).unwrap();
    let (_, g) = check_repo(&mut b);
    assert_eq!(g.max_lane, 0, "a fast-forward leaves a straight line");
}

#[test]
fn octopus_merge() {
    let mut b = new_repo("octopus");
    b.commit("f", "0", "base").unwrap();
    for n in ["a", "b", "c", "d"] {
        b.git(&["switch", "-q", "-c", n, "main"]).unwrap();
        b.commit(n, n, n).unwrap();
    }
    b.git(&["switch", "-q", "main"]).unwrap();
    b.commit("m", "1", "main moves on").unwrap();
    b.git(&["merge", "-q", "--no-edit", "a", "b", "c", "d"]).unwrap();
    let (c, _) = check_repo(&mut b);
    assert_eq!(c[0].parents.len(), 5);
}

#[test]
fn detached_head_and_orphan() {
    let mut b = new_repo("detached");
    b.commit("f", "0", "base").unwrap();
    let first = b.commit("f", "1", "second").unwrap();
    b.git(&["switch", "-q", "--orphan", "pages"]).unwrap();
    b.commit("index.html", "x", "orphan root").unwrap();
    b.git(&["switch", "-q", "--detach", &first]).unwrap();
    b.commit("g", "2", "detached work").unwrap();
    let (c, _) = check_repo(&mut b);
    assert_eq!(c.iter().filter(|c| c.parents.is_empty()).count(), 2);
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    let snap = repo::snapshot(&r, &info).unwrap();
    assert!(snap.is_detached());
}

#[test]
fn rebased_history_and_sample() {
    let tmp = temp_dir("sample").join("payment-service");
    gitsquid::sample::create_sample_repo(&tmp).unwrap();
    let mut b = Builder::new(&tmp);
    let (c, g) = check_repo(&mut b);
    assert!(c.iter().any(|c| c.parents.len() == 4), "octopus present");
    assert!(g.max_lane >= 2);
    let r = runner();
    let info = repo::open(&r, &tmp).unwrap();
    let snap = repo::snapshot(&r, &info).unwrap();
    assert!(snap.refs.iter().any(|r| r.kind == RefKind::Remote));
    assert_eq!(snap.stashes.len(), 1);
    assert!(!snap.status.is_clean());
}

#[test]
fn pagination_keeps_continuity() {
    let tmp = temp_dir("pages").join("payment-service");
    gitsquid::sample::create_sample_repo(&tmp).unwrap();
    let r = runner();
    let info = repo::open(&r, &tmp).unwrap();
    let all = repo::history(&r, &info, 0, 100_000).unwrap();
    let full = layout(&nodes_from_commits(&all));
    // Load in pages of 7 like scrolling does, re-laying out the prefix.
    let mut loaded: Vec<Commit> = Vec::new();
    while loaded.len() < all.len() {
        let page = repo::history(&r, &info, loaded.len(), 7).unwrap();
        assert!(!page.is_empty());
        loaded.extend(page);
        let nodes = nodes_from_commits(&loaded);
        let g = layout(&nodes);
        validate(&nodes, &g).unwrap();
        assert_eq!(&full.lanes[..loaded.len()], &g.lanes[..], "lanes stay put as pages arrive");
        // Lines to parents beyond the page reach the bottom row.
        for e in g.edges.iter().filter(|e| e.parent.is_none()) {
            assert!(g.segments(loaded.len() - 1).iter().any(|s| s.edge as usize == g.edges.iter().position(|x| x == e).unwrap()));
        }
    }
    assert_eq!(loaded, all);
}

#[test]
fn generated_large_history_is_valid() {
    // Pseudo-random DAG with many merges, checked purely in memory.
    let mut commits: Vec<(String, Vec<String>)> = Vec::new();
    let mut seed: u64 = 42;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let n = 20_000usize;
    // Build parents-first then reverse (children before parents).
    let mut ids: Vec<String> = Vec::new();
    for i in 0..n {
        let id = format!("{i:040}");
        let mut parents = Vec::new();
        if i > 0 {
            let back = 1 + (rnd() as usize % 12).min(i - 1);
            parents.push(ids[i - back].clone());
            if rnd() % 5 == 0 && i > 3 {
                let back2 = 1 + rnd() as usize % (i.min(40));
                let p2 = ids[i - back2].clone();
                if !parents.contains(&p2) {
                    parents.push(p2);
                }
            }
        }
        ids.push(id.clone());
        commits.push((id, parents));
    }
    commits.reverse();
    let nodes: Vec<gitsquid::graph::Node> = commits.iter().map(|(id, ps)| gitsquid::graph::Node { id, parents: ps }).collect();
    let t = std::time::Instant::now();
    let g = layout(&nodes);
    let elapsed = t.elapsed();
    validate(&nodes, &g).unwrap();
    assert!(elapsed.as_secs_f32() < 2.0, "layout of 20k commits took {elapsed:?}");
}
