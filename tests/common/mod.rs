#![allow(dead_code)]
//! Shared fixtures: every test works in its own temporary folder and never
//! touches a real user repository.

use std::path::PathBuf;

use gitsquid::cmdlog::CommandLog;
use gitsquid::git::exec::GitRunner;
use gitsquid::sample::Builder;

pub fn temp_dir(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let d = std::env::temp_dir().join(format!("gitsquid-test-{tag}-{stamp}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn runner() -> GitRunner {
    // Isolate from the user's global git config (no signing, hooks, aliases).
    std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
    std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
    std::env::set_var("GIT_AUTHOR_NAME", "Test");
    std::env::set_var("GIT_AUTHOR_EMAIL", "test@example.com");
    std::env::set_var("GIT_COMMITTER_NAME", "Test");
    std::env::set_var("GIT_COMMITTER_EMAIL", "test@example.com");
    GitRunner::without_askpass(CommandLog::new())
}

pub fn new_repo(tag: &str) -> Builder {
    let mut b = Builder::new(&temp_dir(tag).join("repo"));
    b.init().unwrap();
    b
}
