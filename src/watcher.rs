//! File-system watching: notices changes made by terminals, IDEs or other
//! Git tools and tells the UI what kind of refresh is needed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use notify::{EventKind, RecursiveMode, Watcher};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Refs, HEAD, index or operation state changed: full refresh.
    Repository,
    /// Only working-tree files changed: status refresh.
    WorkTree,
}

pub struct RepoWatcher {
    _watcher: notify::RecommendedWatcher,
}

pub fn classify(path: &Path, git_dir: &Path) -> Option<Change> {
    let s = path.to_string_lossy();
    // GitKraken excludes `.git/lfs/tmp` from watching.
    if s.ends_with(".lock") || s.contains("/objects/") || s.contains("/logs/") || s.contains("/lfs/tmp") {
        return None;
    }
    if path.starts_with(git_dir) {
        let rel = path.strip_prefix(git_dir).ok()?.to_string_lossy().to_string();
        let interesting = rel.is_empty()
            || rel == "HEAD"
            || rel == "index"
            || rel == "packed-refs"
            || rel == "FETCH_HEAD"
            || rel == "ORIG_HEAD"
            || rel.starts_with("refs")
            || rel.starts_with("MERGE_")
            || rel.starts_with("CHERRY_PICK")
            || rel.starts_with("REVERT_HEAD")
            || rel.starts_with("rebase-")
            || rel.starts_with("worktrees");
        return interesting.then_some(Change::Repository);
    }
    if s.contains("/.git/") {
        return None;
    }
    Some(Change::WorkTree)
}

/// Start watching `root` (and `git_dir` when it lives elsewhere).
pub fn watch(root: &Path, git_dir: &Path, on_change: Arc<dyn Fn(Change, Vec<PathBuf>) + Send + Sync>) -> Option<RepoWatcher> {
    let gd: PathBuf = git_dir.canonicalize().unwrap_or_else(|_| git_dir.to_path_buf());
    let gd_raw = git_dir.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else { return };
        if matches!(ev.kind, EventKind::Access(_)) {
            return;
        }
        let mut best: Option<Change> = None;
        let mut work: Vec<PathBuf> = Vec::new();
        for p in &ev.paths {
            let c = classify(p, &gd).or_else(|| classify(p, &gd_raw));
            match c {
                Some(Change::Repository) => best = Some(Change::Repository),
                Some(Change::WorkTree) => {
                    work.push(p.clone());
                    best.get_or_insert(Change::WorkTree);
                }
                None => {}
            }
        }
        if let Some(c) = best {
            on_change(c, work);
        }
    })
    .ok()?;
    watcher.watch(root, RecursiveMode::Recursive).ok()?;
    if !git_dir.starts_with(root) {
        let _ = watcher.watch(git_dir, RecursiveMode::Recursive);
    }
    Some(RepoWatcher { _watcher: watcher })
}
