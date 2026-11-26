//! Git Graph Engine: turns an ordered list of commits into lanes and edges.
//!
//! Ordering is the caller's job (git's `--date-order`, children always before
//! parents). This module only allocates lanes, in one top-to-bottom pass:
//!
//! * A commit takes the lane a child reserved for it, else the lowest free lane.
//! * Its first parent is reserved in the commit's own lane; every other
//!   parent gets the lowest free lane (merge lines bend *out* of the merge).
//! * If the first parent is already reserved in another lane, the lower lane
//!   wins (unless the parent already has a merge child, which pins it); the
//!   other lane stays busy until the parent row is reached, so the branch line
//!   runs down its own lane and bends *into* the parent (fork point).
//! * Lanes are freed when the parent they were held for is reached, and a
//!   root commit frees its lane right after its row.
//! * Parents outside the loaded range keep their lane to the bottom edge, so
//!   loading more history continues the same lines (the pass is prefix-stable:
//!   rows already laid out never change when more rows are appended).
//!
//! Each edge travels vertically in exactly one lane: first-parent edges in the
//! child's lane, other parents' edges in the parent's lane.

use std::collections::{HashMap, HashSet};

/// Number of distinct lane colours (cycled by lane index).
pub const LANE_COLORS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegKind {
    /// Edge leaves the node in this row (bends from the node lane if needed).
    Start,
    /// Edge passes straight through this row.
    Pass,
    /// Edge arrives at the node in this row (bends into the node lane if needed).
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub lane: u16,
    pub kind: SegKind,
    pub edge: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub child: u32,
    /// Row of the parent, or None when the parent isn't loaded yet.
    pub parent: Option<u32>,
    /// Which parent of the child (0 = first parent).
    pub parent_index: u16,
    /// The lane the edge travels in.
    pub lane: u16,
}

/// One input row: a commit (or the synthetic work-in-progress node).
#[derive(Clone, Copy, Debug)]
pub struct Node<'a> {
    pub id: &'a str,
    pub parents: &'a [String],
}

#[derive(Clone, Debug, Default)]
pub struct GraphLayout {
    /// Lane of each row's node.
    pub lanes: Vec<u16>,
    pub edges: Vec<Edge>,
    seg_start: Vec<u32>,
    segs: Vec<Seg>,
    /// Highest lane index used anywhere (nodes or edges).
    pub max_lane: u16,
}

impl GraphLayout {
    pub fn rows(&self) -> usize {
        self.lanes.len()
    }

    pub fn segments(&self, row: usize) -> &[Seg] {
        if row + 1 >= self.seg_start.len() {
            return &[];
        }
        &self.segs[self.seg_start[row] as usize..self.seg_start[row + 1] as usize]
    }

    /// Widest lane index touched in this row.
    pub fn row_width(&self, row: usize) -> u16 {
        let mut w = self.lanes.get(row).copied().unwrap_or(0);
        for s in self.segments(row) {
            w = w.max(s.lane);
        }
        w
    }
}

struct Lanes {
    used: Vec<bool>,
}

impl Lanes {
    fn take_lowest(&mut self) -> u16 {
        match self.used.iter().position(|u| !u) {
            Some(i) => {
                self.used[i] = true;
                i as u16
            }
            None => {
                self.used.push(true);
                (self.used.len() - 1) as u16
            }
        }
    }
    fn mark(&mut self, lane: u16) {
        let i = lane as usize;
        if i >= self.used.len() {
            self.used.resize(i + 1, false);
        }
        self.used[i] = true;
    }
    fn free(&mut self, lane: u16) {
        if let Some(u) = self.used.get_mut(lane as usize) {
            *u = false;
        }
    }
}

/// Lay out `nodes` (already in display order, children before parents).
pub fn layout(nodes: &[Node]) -> GraphLayout {
    let n = nodes.len();
    // Ids: loaded rows are 0..n; parents not loaded get ids from n upwards.
    let mut id_of: HashMap<&str, u32> = HashMap::with_capacity(n * 2);
    for (i, node) in nodes.iter().enumerate() {
        id_of.entry(node.id).or_insert(i as u32);
    }
    let mut next_virtual = n as u32;
    let mut parent_ids: Vec<Vec<u32>> = Vec::with_capacity(n);
    for node in nodes {
        let mut ids: Vec<u32> = Vec::with_capacity(node.parents.len());
        for p in node.parents {
            let id = *id_of.entry(p.as_str()).or_insert_with(|| {
                let v = next_virtual;
                next_virtual += 1;
                v
            });
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        parent_ids.push(ids);
    }

    let mut lanes = Lanes { used: Vec::new() };
    let mut reserved: HashMap<u32, u16> = HashMap::new();
    let mut free_when_found: HashMap<u32, Vec<u16>> = HashMap::new();
    let mut has_merge_child: HashSet<u32> = HashSet::new();
    let mut node_lane: Vec<u16> = Vec::with_capacity(n);

    for i in 0..n {
        let id = i as u32;
        // Lanes whose lines end here are released only after this row's
        // parents got their lanes, so a merge never re-uses a lane in the
        // same row a branch line bends out of (keeps the drawing unambiguous).
        let release = free_when_found.remove(&id);
        let lane = match reserved.remove(&id) {
            Some(l) => {
                lanes.mark(l);
                l
            }
            None => lanes.take_lowest(),
        };
        node_lane.push(lane);

        let parents = &parent_ids[i];
        let is_merge = parents.len() > 1;
        for (k, &pid) in parents.iter().enumerate() {
            if is_merge {
                has_merge_child.insert(pid);
            }
            match reserved.get(&pid).copied() {
                Some(rl) if k == 0 => {
                    if rl != lane {
                        let pending = free_when_found.entry(pid).or_default();
                        if rl > lane && !has_merge_child.contains(&pid) {
                            reserved.insert(pid, lane);
                            pending.push(rl);
                        } else {
                            pending.push(lane);
                        }
                    }
                }
                Some(_) => {}
                None => {
                    let l = if k == 0 { lane } else { lanes.take_lowest() };
                    reserved.insert(pid, l);
                }
            }
        }
        if parents.is_empty() {
            lanes.free(lane);
        }
        for l in release.into_iter().flatten() {
            lanes.free(l);
        }
    }

    // Edges: first parent travels in the child's lane, others in the parent's.
    let mut edges: Vec<Edge> = Vec::new();
    for i in 0..n {
        for (k, &pid) in parent_ids[i].iter().enumerate() {
            let parent = (pid < n as u32).then_some(pid);
            let lane = if k == 0 {
                node_lane[i]
            } else {
                match parent {
                    Some(p) => node_lane[p as usize],
                    None => reserved.get(&pid).copied().unwrap_or(node_lane[i]),
                }
            };
            edges.push(Edge { child: i as u32, parent, parent_index: k as u16, lane });
        }
    }

    // Segments per row (counting sort into a flat array).
    let mut counts = vec![0u32; n + 1];
    for e in &edges {
        let end = e.parent.map(|p| p as usize).unwrap_or(n - 1);
        for r in e.child as usize..=end {
            counts[r] += 1;
        }
    }
    let mut seg_start = vec![0u32; n + 1];
    for r in 0..n {
        seg_start[r + 1] = seg_start[r] + counts[r];
    }
    let mut fill = seg_start.clone();
    let mut segs = vec![Seg { lane: 0, kind: SegKind::Pass, edge: 0 }; seg_start[n] as usize];
    let mut max_lane = node_lane.iter().copied().max().unwrap_or(0);
    for (ei, e) in edges.iter().enumerate() {
        max_lane = max_lane.max(e.lane);
        let a = e.child as usize;
        let end = e.parent.map(|p| p as usize).unwrap_or(n - 1);
        for r in a..=end {
            let kind = if r == a {
                SegKind::Start
            } else if Some(r as u32) == e.parent {
                SegKind::End
            } else {
                SegKind::Pass
            };
            segs[fill[r] as usize] = Seg { lane: e.lane, kind, edge: ei as u32 };
            fill[r] += 1;
        }
    }

    GraphLayout { lanes: node_lane, edges, seg_start, segs, max_lane }
}

/// Check the invariants that make the drawing unambiguous and truthful.
/// Returns a description of the first violation.
pub fn validate(nodes: &[Node], g: &GraphLayout) -> Result<(), String> {
    let n = nodes.len();
    if g.lanes.len() != n {
        return Err("row count mismatch".into());
    }
    let row_of: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, nd)| (nd.id, i)).collect();
    // 1. Every edge is a real child -> parent relationship, and every real
    //    relationship is drawn exactly once.
    let mut seen: HashSet<(usize, String)> = HashSet::new();
    for e in &g.edges {
        let child = &nodes[e.child as usize];
        let parent_sha = child.parents.get(e.parent_index as usize).ok_or("edge to a non-existent parent")?;
        match (e.parent, row_of.get(parent_sha.as_str())) {
            (Some(p), Some(&r)) if p as usize == r => {}
            (None, None) => {}
            _ => return Err(format!("edge {} -> {} points at the wrong row", child.id, parent_sha)),
        }
        if let Some(p) = e.parent {
            if p <= e.child {
                return Err("parent drawn above its child".into());
            }
        }
        if !seen.insert((e.child as usize, parent_sha.clone())) {
            return Err(format!("duplicate edge {} -> {}", child.id, parent_sha));
        }
    }
    for (i, nd) in nodes.iter().enumerate() {
        let mut uniq: Vec<&String> = Vec::new();
        for p in nd.parents {
            if !uniq.contains(&p) {
                uniq.push(p);
            }
        }
        for p in uniq {
            if !seen.contains(&(i, p.clone())) {
                return Err(format!("missing edge {} -> {}", nd.id, p));
            }
        }
    }
    // 2. Each edge is continuous: Start at the child, Pass in between, End at
    //    the parent (or runs to the bottom when the parent isn't loaded).
    for (ei, e) in g.edges.iter().enumerate() {
        let end = e.parent.map(|p| p as usize).unwrap_or(n - 1);
        for r in e.child as usize..=end {
            let want = if r == e.child as usize {
                SegKind::Start
            } else if Some(r as u32) == e.parent {
                SegKind::End
            } else {
                SegKind::Pass
            };
            if !g.segments(r).iter().any(|s| s.edge == ei as u32 && s.kind == want && s.lane == e.lane) {
                return Err(format!("edge {ei} broken at row {r}"));
            }
        }
        // First-parent edges start in the child's lane; others end in the parent's lane.
        if e.parent_index == 0 && e.lane != g.lanes[e.child as usize] {
            return Err(format!("first-parent edge {ei} not in child lane"));
        }
        if e.parent_index > 0 {
            if let Some(p) = e.parent {
                if e.lane != g.lanes[p as usize] {
                    return Err(format!("merge edge {ei} not in parent lane"));
                }
            }
        }
    }
    // 3. In each half of a row, a lane only carries lines heading to one
    //    parent, and no line passes straight through a node.
    for r in 0..n {
        let mut top: HashMap<u16, &str> = HashMap::new();
        let mut bottom: HashMap<u16, &str> = HashMap::new();
        for s in g.segments(r) {
            let e = &g.edges[s.edge as usize];
            // A line is identified by the parent it heads to.
            let key: &str = nodes[e.child as usize].parents[e.parent_index as usize].as_str();
            let (in_top, in_bottom) = match s.kind {
                SegKind::Pass => (true, true),
                SegKind::End => (true, false),
                SegKind::Start => (false, true),
            };
            if s.kind == SegKind::Pass && s.lane == g.lanes[r] {
                return Err(format!("edge passes through the node at row {r}"));
            }
            for (on, map) in [(in_top, &mut top), (in_bottom, &mut bottom)] {
                if !on {
                    continue;
                }
                if let Some(prev) = map.insert(s.lane, key) {
                    if prev != key {
                        return Err(format!("lane {} shared by lines to different parents at row {r}", s.lane));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Convenience for callers holding commits.
pub fn nodes_from_commits(commits: &[crate::git::model::Commit]) -> Vec<Node<'_>> {
    commits.iter().map(|c| Node { id: c.sha.as_str(), parents: c.parents.as_slice() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(spec: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        spec.iter().map(|(id, ps)| (id.to_string(), ps.iter().map(|p| p.to_string()).collect())).collect()
    }
    fn nodes(v: &[(String, Vec<String>)]) -> Vec<Node<'_>> {
        v.iter().map(|(id, ps)| Node { id, parents: ps }).collect()
    }

    #[test]
    fn linear() {
        let v = mk(&[("c", &["b"]), ("b", &["a"]), ("a", &[])]);
        let g = layout(&nodes(&v));
        assert_eq!(g.lanes, vec![0, 0, 0]);
        assert_eq!(g.max_lane, 0);
        validate(&nodes(&v), &g).unwrap();
    }

    #[test]
    fn diverge_and_merge() {
        // m merges f into main; f and b both come from a.
        let v = mk(&[("m", &["b", "f"]), ("f", &["a"]), ("b", &["a"]), ("a", &[])]);
        let g = layout(&nodes(&v));
        assert_eq!(g.lanes, vec![0, 1, 0, 0]);
        validate(&nodes(&v), &g).unwrap();
    }

    #[test]
    fn two_tips_fork_point() {
        let v = mk(&[("x", &["a"]), ("y", &["a"]), ("a", &[])]);
        let g = layout(&nodes(&v));
        assert_eq!(g.lanes, vec![0, 1, 0]);
        validate(&nodes(&v), &g).unwrap();
        // y's edge runs in lane 1 and bends into a in lane 0.
        let e = g.edges.iter().find(|e| e.child == 1).unwrap();
        assert_eq!(e.lane, 1);
        assert_eq!(e.parent, Some(2));
    }

    #[test]
    fn octopus() {
        let v = mk(&[("o", &["a", "b", "c"]), ("c", &["r"]), ("b", &["r"]), ("a", &["r"]), ("r", &[])]);
        let g = layout(&nodes(&v));
        validate(&nodes(&v), &g).unwrap();
        assert_eq!(g.edges.iter().filter(|e| e.child == 0).count(), 3);
        assert_eq!(g.max_lane, 2);
    }

    #[test]
    fn orphan_branches_reuse_lanes() {
        let v = mk(&[("a2", &["a1"]), ("b2", &["b1"]), ("a1", &[]), ("b1", &[]), ("c1", &[])]);
        let g = layout(&nodes(&v));
        validate(&nodes(&v), &g).unwrap();
        // c1 is an unrelated root after both chains ended: lane 0 is free again.
        assert_eq!(g.lanes[4], 0);
    }

    #[test]
    fn unloaded_parent_runs_to_bottom() {
        let v = mk(&[("b", &["a"]), ("x", &["zz"])]);
        let g = layout(&nodes(&v));
        validate(&nodes(&v), &g).unwrap();
        assert!(g.edges.iter().all(|e| e.parent.is_none()));
    }

    #[test]
    fn prefix_stable() {
        let full = mk(&[("m", &["b", "f"]), ("f", &["e"]), ("b", &["a"]), ("e", &["a"]), ("a", &["r"]), ("r", &[])]);
        let gfull = layout(&nodes(&full));
        for cut in 1..full.len() {
            let part = &full[..cut];
            let gp = layout(&nodes(part));
            assert_eq!(&gfull.lanes[..cut], &gp.lanes[..], "lanes changed at cut {cut}");
            validate(&nodes(part), &gp).unwrap();
            for (e1, e2) in gfull.edges.iter().zip(gp.edges.iter()) {
                assert_eq!(e1.lane, e2.lane);
            }
        }
    }

    #[test]
    fn criss_cross() {
        let v = mk(&[
            ("m2", &["m1", "f2"]),
            ("f2", &["f1", "m1"]),
            ("m1", &["a", "f1"]),
            ("f1", &["a"]),
            ("a", &[]),
        ]);
        let g = layout(&nodes(&v));
        validate(&nodes(&v), &g).unwrap();
    }
}
