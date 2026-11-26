//! Repository-local Git identity: set in repo A only, B and the global
//! config stay untouched, the value survives reopening, removing the
//! override falls back to the inherited value. Uses a throwaway "global"
//! config file (GIT_CONFIG_GLOBAL), never the user's own.

use gitsquid::cmdlog::{CommandLog, LogStatus};
use gitsquid::git::exec::GitRunner;
use gitsquid::git::ops::{self, Op};
use gitsquid::git::repo;
use gitsquid::sample::Builder;

#[test]
fn local_identity_is_per_repository_and_never_global() {
    let base = std::env::temp_dir().join(format!("gitsquid-identity-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&base).unwrap();
    let global = base.join("global.gitconfig");
    // Global identity, plus an include to prove includes are resolved.
    let included = base.join("included.gitconfig");
    std::fs::write(&included, "[user]\n\tname = Included Name\n").unwrap();
    std::fs::write(&global, format!("[user]\n\temail = global@example.com\n[include]\n\tpath = {}\n", included.display())).unwrap();
    let global_before = std::fs::read_to_string(&global).unwrap();
    std::env::set_var("GIT_CONFIG_GLOBAL", &global);
    std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");

    let r = GitRunner::without_askpass(CommandLog::new());
    let mut a = Builder::new(&base.join("repo-a"));
    a.init().unwrap();
    let mut b = Builder::new(&base.join("repo-b"));
    b.init().unwrap();
    // Builder::init sets user.name/email locally; clear them to start clean.
    for x in [&mut a, &mut b] {
        x.git(&["config", "--local", "--unset", "user.email"]).unwrap();
        x.git(&["config", "--local", "--unset", "user.name"]).unwrap();
    }
    let ia = repo::open(&r, &a.dir).unwrap();
    let ib = repo::open(&r, &b.dir).unwrap();

    // Inherited from global (and from an included file for the name).
    let before = repo::identity(&r, &ia);
    assert_eq!(before.email.effective.as_deref(), Some("global@example.com"));
    assert_eq!(before.email.scope.as_deref(), Some("global"));
    assert_eq!(before.email.local, None);
    assert_eq!(before.name.effective.as_deref(), Some("Included Name"));
    assert!(before.name.origin.unwrap().contains("included.gitconfig"));

    // 1. Set a local email in A.
    ops::execute(&r, &ia.root, &ia.name, &Op::SetLocalConfig { key: "user.email".into(), value: "dev@example.com".into() }).unwrap();
    let ida = repo::identity(&r, &ia);
    assert_eq!(ida.email.effective.as_deref(), Some("dev@example.com"));
    assert!(ida.email.is_local());
    // 2-4. B unaffected, global unchanged.
    let idb = repo::identity(&r, &ib);
    assert_eq!(idb.email.effective.as_deref(), Some("global@example.com"));
    assert!(!idb.email.is_local());
    assert_eq!(std::fs::read_to_string(&global).unwrap(), global_before);
    // Commits in A use the local email.
    a.write("f.txt", "x");
    ops::execute(&r, &ia.root, &ia.name, &Op::StageAll).unwrap();
    ops::execute(&r, &ia.root, &ia.name, &Op::Commit { message: "with local identity".into(), amend: false }).unwrap();
    let email = r.run(&ia.root, "a", &["log", "-1", "--format=%ae"], &gitsquid::git::exec::RunOpts::query()).unwrap().text();
    assert_eq!(email.trim(), "dev@example.com");
    // 5. Reopening A preserves it.
    let ia2 = repo::open(&r, &a.dir).unwrap();
    assert_eq!(repo::identity(&r, &ia2).email.local.as_deref(), Some("dev@example.com"));
    // Remove the override: back to the inherited value.
    ops::execute(&r, &ia.root, &ia.name, &Op::UnsetLocalConfig { key: "user.email".into() }).unwrap();
    let after = repo::identity(&r, &ia);
    assert_eq!(after.email.effective.as_deref(), Some("global@example.com"));
    assert_eq!(after.email.local, None);
    assert_eq!(std::fs::read_to_string(&global).unwrap(), global_before, "global config untouched");

    // The changes are visible in the command log, and "not set" lookups
    // (git config --get exit 1) aren't logged as failures.
    let log = r.log.snapshot();
    assert!(log.iter().any(|e| e.command == "git config --local user.email dev@example.com" && e.status == LogStatus::Success));
    assert!(log.iter().any(|e| e.command == "git config --local --unset user.email" && e.status == LogStatus::Success));
    assert!(!log.iter().any(|e| e.command.contains("--get") && e.status == LogStatus::Failed));
}
