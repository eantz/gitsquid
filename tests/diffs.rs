//! Diffs for every working-tree file situation, and how each is logged:
//! only genuine execution errors may show up as failures.

mod common;

use common::*;
use gitsquid::cmdlog::LogStatus;
use gitsquid::git::model::{ChangeKind, FileChange};
use gitsquid::git::repo;

fn fc(path: &str, kind: ChangeKind) -> FileChange {
    FileChange { path: path.into(), orig_path: None, kind }
}

#[test]
fn every_file_state_gives_a_meaningful_diff_and_no_false_failures() {
    let mut b = new_repo("diffs");
    b.commit("tracked.txt", "one\ntwo\n", "init").unwrap();
    b.commit("to delete.txt", "bye\n", "add file to delete").unwrap();
    b.commit("old name.txt", "rename me\n", "add file to rename").unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();

    // Modified tracked file (unstaged).
    b.write("tracked.txt", "one\nTWO\n");
    let d = repo::work_file_diff_labeled(&r, &info, &fc("tracked.txt", ChangeKind::Modified), false).unwrap();
    assert!(d.text.contains("+TWO") && d.text.contains("-two"));
    assert_eq!(d.label, None);

    // Untracked new file, with a space in its name.
    b.write("new file.go", "package main\n");
    let d = repo::work_file_diff_labeled(&r, &info, &fc("new file.go", ChangeKind::Untracked), false).unwrap();
    assert!(d.text.contains("+package main"), "{}", d.text);
    assert_eq!(d.label.as_deref(), Some("New File — No Previous Version"));
    let e = r.log.snapshot().into_iter().rev().find(|e| e.command.contains("--no-index")).unwrap();
    assert_eq!(e.status, LogStatus::Success, "exit 1 from --no-index is a success");
    assert_eq!(e.exit_code, Some(1));
    assert_eq!(e.note, "Diff generated — new file (exit code 1)");

    // Empty new file: --no-index exits 0 with no output.
    b.write("empty.txt", "");
    let d = repo::work_file_diff_labeled(&r, &info, &fc("empty.txt", ChangeKind::Untracked), false).unwrap();
    assert!(d.label.unwrap().contains("empty file"));

    // Binary new file.
    std::fs::write(b.dir.join("blob.bin"), [0u8, 159, 146, 150, 0, 1, 2, 255]).unwrap();
    let d = repo::work_file_diff_labeled(&r, &info, &fc("blob.bin", ChangeKind::Untracked), false).unwrap();
    assert!(d.is_binary(), "{}", d.text);

    // Newly staged file.
    b.write("staged.txt", "hello\n");
    b.git(&["add", "staged.txt"]).unwrap();
    let d = repo::work_file_diff_labeled(&r, &info, &fc("staged.txt", ChangeKind::Added), true).unwrap();
    assert!(d.text.contains("+hello"));
    assert_eq!(d.label.as_deref(), Some("New File — No Previous Version (staged)"));

    // Deleted tracked file (unstaged deletion).
    std::fs::remove_file(b.dir.join("to delete.txt")).unwrap();
    let d = repo::work_file_diff_labeled(&r, &info, &fc("to delete.txt", ChangeKind::Deleted), false).unwrap();
    assert!(d.text.contains("-bye"));
    assert_eq!(d.label.as_deref(), Some("Deleted File"));

    // Renamed file (staged rename).
    b.git(&["mv", "old name.txt", "new name.txt"]).unwrap();
    let ren = FileChange { path: "new name.txt".into(), orig_path: Some("old name.txt".into()), kind: ChangeKind::Renamed };
    let d = repo::work_file_diff_labeled(&r, &info, &ren, true).unwrap();
    assert!(d.text.contains("rename from old name.txt"), "{}", d.text);
    assert_eq!(d.label.as_deref(), Some("Renamed from old name.txt"));

    // No diff command above was logged as failed.
    let failed: Vec<_> = r.log.snapshot().into_iter().filter(|e| e.status == LogStatus::Failed).collect();
    assert!(failed.is_empty(), "unexpected failures: {:?}", failed.iter().map(|e| &e.command).collect::<Vec<_>>());
}

#[test]
fn genuine_errors_still_fail() {
    let mut b = new_repo("diff-err");
    b.commit("a.txt", "a\n", "init").unwrap();
    let r = runner();
    let info = repo::open(&r, &b.dir).unwrap();
    // The path vanished between the snapshot and the click: --no-index on a
    // missing file is a real error (exit 2), not "differences found".
    let res = repo::work_file_diff_labeled(&r, &info, &fc("gone.txt", ChangeKind::Untracked), false);
    if let Err(e) = res {
        assert_ne!(e.code, Some(1));
    }
    // A plain git error is still reported as a failure.
    let e = r.run(&b.dir, "t", &["diff", "no-such-rev", "--"], &gitsquid::git::exec::RunOpts::query()).unwrap_err();
    assert!(e.code.is_some());
    assert!(r.log.snapshot().iter().any(|e| e.status == LogStatus::Failed && e.command.contains("no-such-rev")));
}
