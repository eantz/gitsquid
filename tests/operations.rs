//! Real Git operations through the same code paths the UI uses
//! (`ops::execute` / `repo::*`), each against disposable repositories.

mod common;

use common::*;
use gitsquid::cmdlog::LogStatus;
use gitsquid::git::exec::ErrorKind;
use gitsquid::git::model::{RefKind, RepoOperation};
use gitsquid::git::ops::{self, Op, PullMode, ResetMode};
use gitsquid::git::repo;

fn exec(r: &gitsquid::git::exec::GitRunner, dir: &std::path::Path, op: Op) -> Result<(), gitsquid::git::exec::GitError> {
    ops::execute(r, dir, "test", &op)
}

#[test]
fn stage_commit_and_amend_with_odd_filenames() {
    let mut b = new_repo("commit");
    b.commit("README.md", "x", "init").unwrap();
    let r = runner();
    let names = ["with space.txt", "ünïcødé.txt", "-dash.txt", "quote\"d.txt"];
    for n in names {
        b.write(n, "hello");
    }
    let info = repo::open(&r, &b.dir).unwrap();
    let st = repo::snapshot(&r, &info).unwrap().status;
    assert_eq!(st.unstaged.len(), names.len());
    exec(&r, &b.dir, Op::Stage { paths: names.iter().map(|s| s.to_string()).collect() }).unwrap();
    let st = repo::snapshot(&r, &info).unwrap().status;
    assert_eq!(st.staged.len(), names.len());
    assert!(st.unstaged.is_empty());
    exec(&r, &b.dir, Op::Unstage { paths: vec!["with space.txt".into()], unborn: false }).unwrap();
    assert_eq!(repo::snapshot(&r, &info).unwrap().status.staged.len(), names.len() - 1);
    exec(&r, &b.dir, Op::StageAll).unwrap();
    exec(&r, &b.dir, Op::Commit { message: "Add files\n\nWith a body".into(), amend: false }).unwrap();
    let snap = repo::snapshot(&r, &info).unwrap();
    assert!(snap.status.is_clean());
    let h = repo::history(&r, &info, 0, 10).unwrap();
    assert_eq!(h[0].subject, "Add files");
    let d = repo::commit_details(&r, &info, &h[0].sha).unwrap();
    assert_eq!(d.files.len(), names.len());
    assert!(d.message.contains("With a body"));
    exec(&r, &b.dir, Op::Commit { message: "Add files (amended)".into(), amend: true }).unwrap();
    let h2 = repo::history(&r, &info, 0, 10).unwrap();
    assert_eq!(h2.len(), h.len());
    assert_eq!(h2[0].subject, "Add files (amended)");
}

#[test]
fn first_commit_in_empty_repo() {
    let mut b = new_repo("unborn");
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    assert!(repo::history(&r, &info, 0, 10).unwrap().is_empty());
    b.write("a.txt", "a");
    exec(&r, &b.dir, Op::StageAll).unwrap();
    exec(&r, &b.dir, Op::Unstage { paths: vec!["a.txt".into()], unborn: true }).unwrap();
    exec(&r, &b.dir, Op::StageAll).unwrap();
    exec(&r, &b.dir, Op::Commit { message: "first".into(), amend: false }).unwrap();
    assert_eq!(repo::history(&r, &info, 0, 10).unwrap().len(), 1);
}

#[test]
fn discard_requires_explicit_op() {
    let mut b = new_repo("discard");
    b.commit("a.txt", "one", "init").unwrap();
    b.write("a.txt", "changed");
    b.write("new.txt", "untracked");
    let r = runner();
    exec(&r, &b.dir, Op::DiscardTracked { paths: vec!["a.txt".into()] }).unwrap();
    assert_eq!(std::fs::read_to_string(b.dir.join("a.txt")).unwrap(), "one");
    assert!(b.dir.join("new.txt").exists(), "untracked files survive a tracked discard");
    exec(&r, &b.dir, Op::DiscardUntracked { paths: vec!["new.txt".into()] }).unwrap();
    assert!(!b.dir.join("new.txt").exists());
}

#[test]
fn branches_create_switch_rename_delete() {
    let mut b = new_repo("branches");
    let base = b.commit("a", "1", "init").unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    exec(&r, &b.dir, Op::CreateBranch { name: "feature/x".into(), start: base.clone(), checkout: true }).unwrap();
    assert_eq!(repo::snapshot(&r, &info).unwrap().head_branch.as_deref(), Some("feature/x"));
    exec(&r, &b.dir, Op::RenameBranch { old: "feature/x".into(), new: "feature/y".into() }).unwrap();
    exec(&r, &b.dir, Op::Checkout { branch: "main".into() }).unwrap();
    b.git(&["switch", "-q", "feature/y"]).unwrap();
    b.commit("b", "2", "work").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    // Unmerged branch: safe delete refuses, force delete works.
    let err = exec(&r, &b.dir, Op::DeleteBranch { name: "feature/y".into(), force: false }).unwrap_err();
    assert!(err.message.contains("not fully merged"), "{}", err.message);
    exec(&r, &b.dir, Op::DeleteBranch { name: "feature/y".into(), force: true }).unwrap();
    assert!(!repo::snapshot(&r, &info).unwrap().refs.iter().any(|x| x.name == "feature/y"));
    // Detached checkout.
    exec(&r, &b.dir, Op::CheckoutDetached { sha: base.clone() }).unwrap();
    assert!(repo::snapshot(&r, &info).unwrap().is_detached());
    assert!(ops::is_valid_ref_name(&r, "feature/ok"));
    assert!(!ops::is_valid_ref_name(&r, "bad..name"));
    assert!(!ops::is_valid_ref_name(&r, "has space"));
}

#[test]
fn checkout_refuses_to_overwrite_local_changes() {
    let mut b = new_repo("protect");
    b.commit("a.txt", "main", "init").unwrap();
    b.git(&["switch", "-q", "-c", "other"]).unwrap();
    b.commit("a.txt", "other", "other change").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    b.write("a.txt", "uncommitted precious work");
    let r = runner();
    let err = exec(&r, &b.dir, Op::Checkout { branch: "other".into() }).unwrap_err();
    assert_eq!(err.kind, ErrorKind::LocalChanges);
    assert_eq!(std::fs::read_to_string(b.dir.join("a.txt")).unwrap(), "uncommitted precious work");
}

/// origin (bare) + two clones, so fetch/pull/push run over a real transport.
fn remote_setup(tag: &str) -> (std::path::PathBuf, gitsquid::sample::Builder, gitsquid::sample::Builder) {
    let root = temp_dir(tag);
    let origin = root.join("origin.git");
    let r = runner();
    let mut seed = gitsquid::sample::Builder::new(&root.join("seed"));
    seed.init().unwrap();
    seed.commit("a.txt", "1", "init").unwrap();
    seed.git_in(&root, &["init", "-q", "--bare", origin.to_str().unwrap()]).unwrap();
    seed.git(&["remote", "add", "origin", origin.to_str().unwrap()]).unwrap();
    seed.git(&["push", "-q", "-u", "origin", "main"]).unwrap();
    // Make main the default branch of the bare repo for clones.
    seed.git_in(&origin, &["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
    let a = root.join("a");
    let bdir = root.join("b");
    ops::clone(&r, origin.to_str().unwrap(), &a, None).unwrap();
    ops::clone(&r, origin.to_str().unwrap(), &bdir, Some("main")).unwrap();
    let mut ba = gitsquid::sample::Builder::new(&a);
    let mut bb = gitsquid::sample::Builder::new(&bdir);
    for x in [&mut ba, &mut bb] {
        x.git(&["config", "user.name", "T"]).unwrap();
        x.git(&["config", "user.email", "t@example.com"]).unwrap();
    }
    (origin, ba, bb)
}

#[test]
fn clone_fetch_pull_push_and_rejection() {
    let (_origin, mut a, mut b) = remote_setup("remote");
    let r = runner();
    let ia = repo::open(&r, &a.dir).unwrap();
    let ib = repo::open(&r, &b.dir).unwrap();
    // a pushes a commit.
    a.commit("from_a.txt", "a", "from a").unwrap();
    let sa = repo::snapshot(&r, &ia).unwrap();
    let main = sa.refs.iter().find(|x| x.name == "main" && x.kind == RefKind::Local).unwrap();
    assert_eq!(main.ahead, 1);
    exec(&r, &a.dir, Op::Push { remote: "origin".into(), branch: "main".into(), set_upstream: false, force_with_lease: false }).unwrap();
    // b fetches: behind by one, then pulls fast-forward only.
    exec(&r, &b.dir, Op::Fetch { remote: None }).unwrap();
    let sb = repo::snapshot(&r, &ib).unwrap();
    assert_eq!(sb.current_ref().unwrap().behind, 1);
    exec(&r, &b.dir, Op::Pull { mode: PullMode::FastForwardOnly }).unwrap();
    assert!(b.dir.join("from_a.txt").exists());
    // Diverge: b commits, a pushes another; b's push is rejected (non-fast-forward).
    b.commit("from_b.txt", "b", "from b").unwrap();
    a.commit("from_a2.txt", "a2", "from a 2").unwrap();
    exec(&r, &a.dir, Op::Push { remote: "origin".into(), branch: "main".into(), set_upstream: false, force_with_lease: false }).unwrap();
    let err = exec(&r, &b.dir, Op::Push { remote: "origin".into(), branch: "main".into(), set_upstream: false, force_with_lease: false }).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NonFastForward, "{}", err.message);
    // Pull with rebase then push succeeds.
    exec(&r, &b.dir, Op::Pull { mode: PullMode::Rebase }).unwrap();
    exec(&r, &b.dir, Op::Push { remote: "origin".into(), branch: "main".into(), set_upstream: false, force_with_lease: false }).unwrap();
    // Publish a new branch with upstream, then delete it on the remote.
    exec(&r, &b.dir, Op::CreateBranch { name: "topic".into(), start: "HEAD".into(), checkout: true }).unwrap();
    exec(&r, &b.dir, Op::Push { remote: "origin".into(), branch: "topic".into(), set_upstream: true, force_with_lease: false }).unwrap();
    let sb = repo::snapshot(&r, &ib).unwrap();
    assert_eq!(sb.current_ref().unwrap().upstream.as_deref(), Some("origin/topic"));
    exec(&r, &b.dir, Op::DeleteRemoteBranch { remote: "origin".into(), branch: "topic".into() }).unwrap();
    exec(&r, &b.dir, Op::Fetch { remote: Some("origin".into()) }).unwrap();
    let sb = repo::snapshot(&r, &ib).unwrap();
    assert!(sb.current_ref().unwrap().upstream_gone || !sb.refs.iter().any(|x| x.name == "origin/topic"));
    // Every command is in the log with a result.
    let entries = r.log.snapshot();
    assert!(entries.iter().any(|e| e.command.starts_with("git push") && e.status == LogStatus::Failed && e.exit_code == Some(1)));
    assert!(entries.iter().all(|e| e.status != LogStatus::Running));
}

#[test]
fn remotes_add_update_remove_and_tags() {
    let mut b = new_repo("remotes");
    let c = b.commit("a", "1", "init").unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    exec(&r, &b.dir, Op::AddRemote { name: "upstream".into(), url: "https://example.com/x.git".into() }).unwrap();
    exec(&r, &b.dir, Op::SetRemoteUrl { name: "upstream".into(), url: "git@example.com:x.git".into() }).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    assert_eq!(s.remotes[0].fetch_url, "git@example.com:x.git");
    exec(&r, &b.dir, Op::RemoveRemote { name: "upstream".into() }).unwrap();
    assert!(repo::snapshot(&r, &info).unwrap().remotes.is_empty());
    exec(&r, &b.dir, Op::CreateTag { name: "v1".into(), target: c.clone(), message: Some("Release 1".into()) }).unwrap();
    exec(&r, &b.dir, Op::CreateTag { name: "light".into(), target: c.clone(), message: None }).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    let v1 = s.refs.iter().find(|x| x.name == "v1").unwrap();
    assert!(v1.annotated);
    assert_eq!(v1.target, c, "annotated tag is peeled to its commit");
    exec(&r, &b.dir, Op::DeleteTag { name: "v1".into() }).unwrap();
    assert_eq!(repo::snapshot(&r, &info).unwrap().tags().count(), 1);
}

#[test]
fn merge_without_and_with_conflict() {
    let mut b = new_repo("merge");
    b.commit("a.txt", "base\n", "init").unwrap();
    b.git(&["switch", "-q", "-c", "clean"]).unwrap();
    b.commit("b.txt", "b\n", "clean change").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    b.commit("c.txt", "c\n", "main change").unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    exec(&r, &b.dir, Op::Merge { from: "clean".into(), no_ff: false }).unwrap();
    assert_eq!(repo::history(&r, &info, 0, 1).unwrap()[0].parents.len(), 2);

    b.git(&["switch", "-q", "-c", "conflicting"]).unwrap();
    b.commit("a.txt", "theirs\n", "theirs").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    b.commit("a.txt", "ours\n", "ours").unwrap();
    let err = exec(&r, &b.dir, Op::Merge { from: "conflicting".into(), no_ff: false }).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "{}", err.message);
    let s = repo::snapshot(&r, &info).unwrap();
    assert_eq!(s.operation, RepoOperation::Merge);
    assert_eq!(s.status.conflicted.len(), 1);
    assert!(repo::conflict_diff(&r, &info, "a.txt").unwrap().contains("<<<<<<<"));
    // Abort restores the pre-merge state.
    exec(&r, &b.dir, Op::AbortMerge).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    assert_eq!(s.operation, RepoOperation::None);
    assert!(s.status.is_clean());
    // Merge again, resolve by taking theirs, conclude.
    let _ = exec(&r, &b.dir, Op::Merge { from: "conflicting".into(), no_ff: false });
    exec(&r, &b.dir, Op::TakeSide { path: "a.txt".into(), ours: false }).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    assert!(s.status.conflicted.is_empty());
    exec(&r, &b.dir, Op::ContinueMerge).unwrap();
    assert_eq!(std::fs::read_to_string(b.dir.join("a.txt")).unwrap(), "theirs\n");
    assert_eq!(repo::snapshot(&r, &info).unwrap().operation, RepoOperation::None);
}

#[test]
fn rebase_with_conflict_continue_and_abort() {
    let mut b = new_repo("rebase");
    b.commit("a.txt", "base\n", "init").unwrap();
    b.git(&["switch", "-q", "-c", "topic"]).unwrap();
    b.commit("a.txt", "topic\n", "topic edits a").unwrap();
    b.commit("t.txt", "t\n", "topic adds t").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    b.commit("a.txt", "main\n", "main edits a").unwrap();
    b.git(&["switch", "-q", "topic"]).unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    let err = exec(&r, &b.dir, Op::Rebase { onto: "main".into() }).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "{}", err.message);
    let s = repo::snapshot(&r, &info).unwrap();
    assert_eq!(s.operation, RepoOperation::Rebase);
    exec(&r, &b.dir, Op::AbortRebase).unwrap();
    assert_eq!(repo::snapshot(&r, &info).unwrap().head_branch.as_deref(), Some("topic"));
    // Again, resolve and continue to the end.
    let _ = exec(&r, &b.dir, Op::Rebase { onto: "main".into() });
    std::fs::write(b.dir.join("a.txt"), "resolved\n").unwrap();
    exec(&r, &b.dir, Op::MarkResolved { paths: vec!["a.txt".into()] }).unwrap();
    exec(&r, &b.dir, Op::ContinueRebase).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    assert_eq!(s.operation, RepoOperation::None);
    let h = repo::history(&r, &info, 0, 10).unwrap();
    assert_eq!(h[0].subject, "topic adds t");
    assert_eq!(h[2].subject, "main edits a", "topic now sits on top of main");
}

#[test]
fn cherry_pick_revert_reset_and_stash() {
    let mut b = new_repo("advanced");
    let base = b.commit("a.txt", "1\n", "init").unwrap();
    b.git(&["switch", "-q", "-c", "side"]).unwrap();
    let pick = b.commit("side.txt", "s\n", "side work").unwrap();
    b.git(&["switch", "-q", "main"]).unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    exec(&r, &b.dir, Op::CherryPick { sha: pick.clone(), is_merge: false }).unwrap();
    assert!(b.dir.join("side.txt").exists());
    let head = repo::history(&r, &info, 0, 1).unwrap()[0].sha.clone();
    exec(&r, &b.dir, Op::Revert { sha: head.clone(), is_merge: false }).unwrap();
    assert!(!b.dir.join("side.txt").exists());

    // Stash keeps work safe; pop brings it back.
    b.write("a.txt", "dirty\n");
    b.write("u.txt", "untracked\n");
    exec(&r, &b.dir, Op::StashSave { message: "wip".into(), include_untracked: true }).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    assert!(s.status.is_clean());
    assert_eq!(s.stashes.len(), 1);
    exec(&r, &b.dir, Op::StashApply { selector: "stash@{0}".into() }).unwrap();
    assert_eq!(std::fs::read_to_string(b.dir.join("a.txt")).unwrap(), "dirty\n");
    exec(&r, &b.dir, Op::DiscardTracked { paths: vec!["a.txt".into()] }).unwrap();
    exec(&r, &b.dir, Op::DiscardUntracked { paths: vec!["u.txt".into()] }).unwrap();
    exec(&r, &b.dir, Op::StashPop { selector: "stash@{0}".into() }).unwrap();
    assert!(b.dir.join("u.txt").exists());
    exec(&r, &b.dir, Op::StashSave { message: String::new(), include_untracked: true }).unwrap();
    exec(&r, &b.dir, Op::StashDrop { selector: "stash@{0}".into() }).unwrap();
    assert!(repo::snapshot(&r, &info).unwrap().stashes.is_empty());

    // Soft reset keeps the changes staged, mixed unstaged, hard drops them.
    exec(&r, &b.dir, Op::Reset { target: base.clone(), mode: ResetMode::Soft }).unwrap();
    assert!(!repo::snapshot(&r, &info).unwrap().status.staged.is_empty() || repo::snapshot(&r, &info).unwrap().status.is_clean());
    exec(&r, &b.dir, Op::Reset { target: base.clone(), mode: ResetMode::Mixed }).unwrap();
    exec(&r, &b.dir, Op::Reset { target: base.clone(), mode: ResetMode::Hard }).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    assert_eq!(s.head_sha.as_deref(), Some(base.as_str()));
    assert!(s.status.is_clean());
}

#[test]
fn failures_are_classified_and_logged() {
    let r = runner();
    let dir = temp_dir("notrepo");
    let err = repo::open(&r, &dir).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotARepository);
    let mut b = new_repo("fail");
    b.commit("a", "1", "init").unwrap();
    let err = exec(&r, &b.dir, Op::Checkout { branch: "does-not-exist".into() }).unwrap_err();
    assert!(err.code.is_some());
    let entries = r.log.snapshot();
    let failed = entries.iter().rev().find(|e| e.command.contains("does-not-exist")).unwrap();
    assert_eq!(failed.status, LogStatus::Failed);
    assert!(!failed.stderr.is_empty());
    assert!(failed.duration.is_some());
}

#[test]
fn credentials_never_reach_the_log() {
    let r = runner();
    let mut b = new_repo("secret");
    b.commit("a", "1", "init").unwrap();
    let _ = exec(&r, &b.dir, Op::AddRemote { name: "o".into(), url: "https://user:hunter2secret@127.0.0.1:9/x.git".into() });
    let _ = exec(&r, &b.dir, Op::Fetch { remote: Some("o".into()) });
    for e in r.log.snapshot() {
        assert!(!e.command.contains("hunter2secret"), "{}", e.command);
        assert!(!e.stderr.contains("hunter2secret"), "{}", e.stderr);
        assert!(!e.stdout.contains("hunter2secret"));
    }
}

#[test]
fn multiple_repositories_stay_independent() {
    let mut a = new_repo("multi-a");
    let mut b = new_repo("multi-b");
    a.commit("a", "1", "in a").unwrap();
    b.commit("b", "1", "in b").unwrap();
    let r = runner();
    exec(&r, &a.dir, Op::CreateBranch { name: "only-in-a".into(), start: "HEAD".into(), checkout: false }).unwrap();
    let ia = repo::open(&r, &a.dir).unwrap();
    let ib = repo::open(&r, &b.dir).unwrap();
    assert!(repo::snapshot(&r, &ia).unwrap().refs.iter().any(|x| x.name == "only-in-a"));
    assert!(!repo::snapshot(&r, &ib).unwrap().refs.iter().any(|x| x.name == "only-in-a"));
    let entry = r.log.snapshot().into_iter().rev().find(|e| e.command.contains("only-in-a")).unwrap();
    assert_eq!(std::path::Path::new(&entry.repo_path), a.dir.as_path());
}

#[test]
fn worktree_and_bare_repositories_open() {
    let mut b = new_repo("worktree");
    b.commit("a", "1", "init").unwrap();
    let wt = b.dir.parent().unwrap().join("wt");
    let wts = wt.to_string_lossy().into_owned();
    b.git(&["worktree", "add", "-q", "-b", "wt-branch", &wts]).unwrap();
    let r = runner();
    let info = repo::open(&r, &wt).unwrap();
    let s = repo::snapshot(&r, &info).unwrap();
    assert_eq!(s.head_branch.as_deref(), Some("wt-branch"));
    assert!(s.worktrees.len() >= 2);
    let bare = b.dir.parent().unwrap().join("bare.git");
    let src = b.dir.to_string_lossy().into_owned();
    b.git(&["clone", "-q", "--bare", &src, bare.to_str().unwrap()]).unwrap();
    let info = repo::open(&r, &bare).unwrap();
    assert!(info.is_bare);
    assert!(!repo::history(&r, &info, 0, 10).unwrap().is_empty());
}

#[test]
fn history_pages_know_when_more_exists() {
    // GitKraken requests maxCount = N + 1 to learn whether more history exists.
    let mut b = new_repo("pages");
    for i in 0..5 {
        b.commit("f", &i.to_string(), &format!("c{i}")).unwrap();
    }
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    let (p1, more1) = repo::history_page(&r, &info, 0, 3).unwrap();
    assert_eq!((p1.len(), more1), (3, true));
    let (p2, more2) = repo::history_page(&r, &info, 3, 3).unwrap();
    assert_eq!((p2.len(), more2), (2, false));
    let (p3, more3) = repo::history_page(&r, &info, 0, 5).unwrap();
    assert_eq!((p3.len(), more3), (5, false), "exactly N commits: no phantom 'more'");
}

#[test]
fn watcher_ignore_filter_uses_gitignore() {
    let mut b = new_repo("ignore");
    b.write(".gitignore", "target/\n*.log\n");
    b.commit("src.txt", "x", "init").unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    let paths: Vec<String> = ["target/debug/app", "build.log", "src.txt", "dir with space/new.txt"].iter().map(|s| s.to_string()).collect();
    let kept = repo::not_ignored(&r, &info, &paths);
    assert_eq!(kept, vec!["src.txt".to_string(), "dir with space/new.txt".to_string()]);
    assert!(repo::not_ignored(&r, &info, &["target/x".to_string()]).is_empty());
}

#[test]
fn fetch_a_single_branch_updates_only_that_tracking_ref() {
    let (origin, mut a, mut b) = remote_setup("fetch-one");
    let r = runner();
    // a publishes two branches.
    for br in ["feature/payment", "feature/search"] {
        a.git(&["switch", "-q", "-c", br, "main"]).unwrap();
        a.commit(&format!("{}.txt", br.replace('/', "-")), "1", &format!("start {br}")).unwrap();
        a.git(&["push", "-q", "origin", br]).unwrap();
    }
    let ib = repo::open(&r, &b.dir).unwrap();
    // Branch list straight from the server.
    let heads = repo::remote_heads(&r, &ib, "origin").unwrap();
    assert_eq!(heads, vec!["feature/payment", "feature/search", "main"]);

    let head_before = b.git(&["rev-parse", "HEAD"]).unwrap();
    exec(&r, &b.dir, Op::FetchBranch { remote: "origin".into(), branch: "feature/payment".into() }).unwrap();
    let refs = b.git(&["for-each-ref", "--format=%(refname)", "refs/remotes/origin"]).unwrap();
    assert!(refs.contains("refs/remotes/origin/feature/payment"), "{refs}");
    assert!(!refs.contains("feature/search"), "other branches are not fetched: {refs}");
    // Nothing checked out or merged.
    assert_eq!(b.git(&["rev-parse", "HEAD"]).unwrap(), head_before);
    assert_eq!(b.git(&["symbolic-ref", "--short", "HEAD"]).unwrap(), "main");
    assert!(!b.dir.join("feature-payment.txt").exists());
    // The tracking ref matches the server.
    let server = a.git(&["rev-parse", "feature/payment"]).unwrap();
    assert_eq!(b.git(&["rev-parse", "refs/remotes/origin/feature/payment"]).unwrap(), server);
    // Logged as the real command.
    assert!(r.log.snapshot().iter().any(|e| e.command == "git fetch --progress origin refs/heads/feature/payment" && e.status == LogStatus::Success));

    // Custom refspec that only maps main: the fetch still works (FETCH_HEAD
    // gets the branch) and no unexpected tracking ref is invented.
    b.git(&["config", "remote.origin.fetch", "+refs/heads/main:refs/remotes/origin/main"]).unwrap();
    exec(&r, &b.dir, Op::FetchBranch { remote: "origin".into(), branch: "feature/search".into() }).unwrap();
    let fetch_head = std::fs::read_to_string(b.dir.join(".git/FETCH_HEAD")).unwrap();
    assert!(fetch_head.contains("branch 'feature/search'"), "{fetch_head}");
    assert!(b.git(&["rev-parse", "--verify", "-q", "refs/remotes/origin/feature/search"]).is_err());

    // A branch that doesn't exist on the remote is a real failure.
    let err = exec(&r, &b.dir, Op::FetchBranch { remote: "origin".into(), branch: "nope".into() }).unwrap_err();
    assert!(err.message.contains("couldn't find remote ref") || err.message.contains("nope"), "{}", err.message);
    let _ = origin;
}

#[test]
fn stash_inspection_is_read_only_and_covers_untracked_files() {
    use gitsquid::git::repo::{StashCompare, StashPart};
    let mut b = new_repo("stash-inspect");
    b.commit("a.txt", "a1\n", "init a").unwrap();
    b.commit("b.txt", "b1\n", "init b").unwrap();
    b.write("a.txt", "a2 staged\n");
    b.git(&["add", "a.txt"]).unwrap();
    b.write("b.txt", "b2 unstaged\n");
    b.write("new file.txt", "brand new\n");
    b.git(&["stash", "push", "-u", "-m", "try things"]).unwrap();
    // The branch moves on after stashing.
    b.commit("a.txt", "a3 on branch\n", "later work").unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    let snap = repo::snapshot(&r, &info).unwrap();
    let st = &snap.stashes[0];
    let d = repo::stash_details(&r, &info, &st.sha).unwrap();
    assert_eq!(d.branch.as_deref(), Some("main"));
    assert!(d.message.contains("try things"));
    assert!(d.untracked.is_some());
    let find = |p: &str| d.files.iter().find(|f| f.file.path == p).unwrap().clone();
    assert_eq!(find("a.txt").part, StashPart::Tracked { staged: true });
    assert_eq!(find("b.txt").part, StashPart::Tracked { staged: false });
    assert_eq!(find("new file.txt").part, StashPart::Untracked, "untracked files are listed");

    // Original stash diff: relative to the stash's base commit.
    let o = repo::stash_file_diff(&r, &info, &d, &find("a.txt"), StashCompare::Original).unwrap();
    assert!(o.text.contains("-a1") && o.text.contains("+a2 staged"), "{}", o.text);
    let u = repo::stash_file_diff(&r, &info, &d, &find("new file.txt"), StashCompare::Original).unwrap();
    assert!(u.text.contains("+brand new"));
    // Against the current branch: HEAD now has a3.
    let c = repo::stash_file_diff(&r, &info, &d, &find("a.txt"), StashCompare::CurrentBranch).unwrap();
    assert!(c.text.contains("-a3 on branch") && c.text.contains("+a2 staged"), "{}", c.text);
    let cu = repo::stash_file_diff(&r, &info, &d, &find("new file.txt"), StashCompare::CurrentBranch).unwrap();
    assert!(cu.text.contains("+brand new"));

    // Nothing was applied: working tree clean, stash still there.
    let after = repo::snapshot(&r, &info).unwrap();
    assert!(after.status.is_clean());
    assert_eq!(after.stashes.len(), 1);
    assert!(!b.dir.join("new file.txt").exists());
    assert!(r.log.snapshot().iter().all(|e| e.status == LogStatus::Success));
}
