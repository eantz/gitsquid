//! Builds a disposable demo repository with a rich history (feature
//! branches, merges, an octopus merge, a fast-forward, a deleted branch,
//! an orphan branch, tags, a local "origin" remote, a stash and uncommitted
//! changes). Used by the "Create sample repository" button, by
//! `--screenshot` when nothing is open, and by the tests.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Builder {
    pub dir: PathBuf,
    git: PathBuf,
    clock: i64,
}

impl Builder {
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), git: crate::git::exec::find_git(), clock: 1_767_225_600 }
    }

    /// Run git in the repository with a deterministic identity and clock.
    pub fn git(&mut self, args: &[&str]) -> Result<String, String> {
        self.git_in(&self.dir.clone(), args)
    }

    pub fn git_in(&mut self, dir: &Path, args: &[&str]) -> Result<String, String> {
        self.clock += 3600;
        let date = format!("{} +0000", self.clock);
        let out = Command::new(&self.git)
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .env("GIT_AUTHOR_NAME", self.author())
            .env("GIT_AUTHOR_EMAIL", format!("{}@example.com", self.author().to_lowercase()))
            .env("GIT_COMMITTER_NAME", "Sample Bot")
            .env("GIT_COMMITTER_EMAIL", "bot@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .output()
            .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
        if !out.status.success() {
            return Err(format!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr)));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn author(&self) -> &'static str {
        const NAMES: [&str; 4] = ["Avery", "Jordan", "Riley", "Sam"];
        NAMES[((self.clock / 3600) % 4) as usize]
    }

    pub fn write(&self, rel: &str, content: &str) {
        let p = self.dir.join(rel);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(p, content).expect("write sample file");
    }

    /// Write a file and commit it.
    pub fn commit(&mut self, rel: &str, content: &str, msg: &str) -> Result<String, String> {
        self.write(rel, content);
        self.git(&["add", "-A"])?;
        self.git(&["commit", "-q", "-m", msg])?;
        self.git(&["rev-parse", "HEAD"])
    }

    pub fn init(&mut self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        self.git(&["init", "-q", "--initial-branch=main"])?;
        self.git(&["config", "user.name", "Sample"])?;
        self.git(&["config", "user.email", "sample@example.com"])?;
        self.git(&["config", "commit.gpgsign", "false"])?;
        self.git(&["config", "tag.gpgsign", "false"])?;
        Ok(())
    }
}

/// Create the demo repository at `dir` (must not exist). Returns its path.
pub fn create_sample_repo(dir: &Path) -> Result<PathBuf, String> {
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let mut b = Builder::new(dir);
    b.init()?;
    b.commit("README.md", "# Payment service\n", "Initial commit")?;
    b.commit("src/main.rs", "fn main() {}\n", "Add service skeleton")?;
    b.commit("Cargo.toml", "[package]\nname = \"pay\"\n", "Add build manifest")?;
    b.git(&["tag", "-a", "v0.1.0", "-m", "First preview"])?;

    // A feature branch merged with a merge commit.
    b.git(&["switch", "-q", "-c", "feature/login"])?;
    b.commit("src/login.rs", "pub fn login() {}\n", "Add login form")?;
    b.commit("src/login.rs", "pub fn login() { /* validate */ }\n", "Validate login input")?;
    b.git(&["switch", "-q", "main"])?;
    b.commit("docs/setup.md", "Setup\n", "Document local setup")?;
    b.git(&["merge", "-q", "--no-ff", "--no-edit", "feature/login", "-m", "Merge branch 'feature/login'"])?;

    // A branch merged by fast-forward, then deleted.
    b.git(&["switch", "-q", "-c", "fix/typo"])?;
    b.commit("README.md", "# Payment Service\n", "Fix typo in README")?;
    b.git(&["switch", "-q", "main"])?;
    b.git(&["merge", "-q", "--ff-only", "fix/typo"])?;
    b.git(&["branch", "-q", "-d", "fix/typo"])?;

    // Long-running feature with main moving on; merged, branch deleted.
    b.git(&["switch", "-q", "-c", "feature/payments"])?;
    b.commit("src/pay.rs", "pub fn pay() {}\n", "Add payment model")?;
    b.git(&["switch", "-q", "main"])?;
    b.commit("src/main.rs", "fn main() { println!(\"up\"); }\n", "Log startup")?;
    b.git(&["switch", "-q", "feature/payments"])?;
    b.commit("src/pay.rs", "pub fn pay() { /* charge */ }\n", "Charge the card")?;
    b.commit("src/refund.rs", "pub fn refund() {}\n", "Support refunds")?;
    b.git(&["switch", "-q", "main"])?;
    b.git(&["merge", "-q", "--no-ff", "--no-edit", "feature/payments", "-m", "Merge pull request #12 from feature/payments"])?;
    b.git(&["branch", "-q", "-d", "feature/payments"])?;
    b.git(&["tag", "v1.0.0"])?;

    // Three topics merged at once (octopus).
    let base = b.git(&["rev-parse", "HEAD"])?;
    for (name, file) in [("topic/a", "a.txt"), ("topic/b", "b.txt"), ("topic/c", "c.txt")] {
        b.git(&["switch", "-q", "-c", name, &base])?;
        b.commit(file, name, &format!("Work on {name}"))?;
    }
    b.git(&["switch", "-q", "main"])?;
    b.commit("src/config.rs", "pub const RETRIES: u8 = 3;\n", "Add retry configuration")?;
    b.git(&["merge", "-q", "--no-edit", "topic/a", "topic/b", "topic/c", "-m", "Merge topics a, b and c"])?;

    // A rebased branch (history rewritten onto the new main).
    b.git(&["switch", "-q", "-c", "feature/search", "v1.0.0"])?;
    b.commit("src/search.rs", "pub fn search() {}\n", "Add search index")?;
    b.commit("src/search.rs", "pub fn search() { /* rank */ }\n", "Rank search results")?;
    b.git(&["rebase", "-q", "main"])?;

    // Parallel work in flight.
    b.git(&["switch", "-q", "-c", "feature/webhooks", "main"])?;
    b.commit("src/hooks.rs", "pub fn hook() {}\n", "Receive webhooks")?;
    b.git(&["switch", "-q", "main"])?;
    b.commit("src/main.rs", "fn main() { println!(\"ready\"); }\n", "Report readiness")?;
    b.git(&["switch", "-q", "feature/search"])?;
    b.commit("src/search.rs", "pub fn search() { /* rank v2 */ }\n", "Tune ranking")?;
    b.git(&["switch", "-q", "feature/webhooks"])?;
    b.commit("src/hooks.rs", "pub fn hook() { /* verify */ }\n", "Verify webhook signatures")?;
    b.git(&["switch", "-q", "main"])?;
    b.git(&["merge", "-q", "--no-ff", "--no-edit", "feature/webhooks", "-m", "Merge pull request #15 from feature/webhooks"])?;

    // Unrelated history (orphan branch).
    b.git(&["switch", "-q", "--orphan", "gh-pages"])?;
    for entry in std::fs::read_dir(&b.dir).map_err(|e| e.to_string())? {
        let p = entry.map_err(|e| e.to_string())?.path();
        if p.file_name().map(|n| n != ".git").unwrap_or(false) {
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    b.commit("index.html", "<h1>Docs</h1>\n", "Publish documentation site")?;
    b.git(&["switch", "-q", "main"])?;

    // A local bare "origin" so remote branches, ahead/behind and push work offline.
    let remote = dir.with_file_name(format!("{}-origin.git", dir.file_name().unwrap().to_string_lossy()));
    if !remote.exists() {
        let parent = remote.parent().unwrap().to_path_buf();
        b.git_in(&parent, &["init", "-q", "--bare", &remote.to_string_lossy()])?;
    }
    b.git(&["remote", "add", "origin", &remote.to_string_lossy()])?;
    b.git(&["push", "-q", "origin", "main", "feature/search", "feature/webhooks", "gh-pages", "--tags"])?;
    b.git(&["branch", "-q", "--set-upstream-to=origin/main", "main"])?;
    b.git(&["branch", "-q", "--set-upstream-to=origin/feature/search", "feature/search"])?;
    b.commit("CHANGELOG.md", "## Unreleased\n", "Start changelog")?;

    // A stash and uncommitted work so the WIP row and staging area show.
    b.write("src/main.rs", "fn main() { println!(\"stash me\"); }\n");
    b.git(&["stash", "push", "-q", "-m", "experiment with logging"])?;
    b.write("src/main.rs", "fn main() { println!(\"ready!\"); }\n");
    b.write("notes/todo list.md", "- add metrics\n");
    b.git(&["add", "src/main.rs"])?;
    b.write("README.md", "# Payment Service\n\nWork in progress.\n");
    Ok(dir.to_path_buf())
}

/// A fresh sample location under the system temp folder.
pub fn temp_sample_dir() -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    std::env::temp_dir().join(format!("gitsquid-sample-{stamp}")).join("payment-service")
}

/// Small extra repositories for the Workspace overview (used by
/// `--screenshot`): a clean one, one with uncommitted work, one ahead of
/// its remote, one with a feature branch. Created next to `base`.
pub fn create_workspace_samples(base: &Path) -> Vec<PathBuf> {
    let specs: [(&str, usize, &str); 5] = [
        ("web-dashboard", 6, "dirty"),
        ("mobile-app", 4, "branch"),
        ("infra-terraform", 3, "clean"),
        ("docs-site", 5, "ahead"),
        ("data-pipeline", 4, "clean"),
    ];
    let mut out = Vec::new();
    for (i, (name, commits, kind)) in specs.iter().enumerate() {
        let dir = base.join(name);
        if dir.exists() {
            continue;
        }
        let mut b = Builder::new(&dir);
        b.clock += (i as i64) * 86_400 * 9;
        let made = (|| -> Result<(), String> {
            b.init()?;
            for c in 0..*commits {
                b.commit(&format!("src/part{c}.txt"), &format!("v{c}\n"), &format!("{} step {}", ["Set up", "Add", "Refine", "Polish", "Document", "Tune"][c % 6], c + 1))?;
            }
            match *kind {
                "dirty" => {
                    b.write("src/part0.txt", "edited\n");
                    b.write("notes.md", "todo\n");
                }
                "branch" => {
                    b.git(&["switch", "-q", "-c", "feature/onboarding"])?;
                    b.commit("src/onboarding.txt", "hi\n", "Add onboarding screen")?;
                }
                "ahead" => {
                    let remote = base.join(format!("{name}-origin.git"));
                    let parent = base.to_path_buf();
                    b.git_in(&parent, &["init", "-q", "--bare", &remote.to_string_lossy()])?;
                    b.git(&["remote", "add", "origin", &remote.to_string_lossy()])?;
                    b.git(&["push", "-q", "-u", "origin", "main"])?;
                    b.commit("src/extra.txt", "x\n", "Fix broken links")?;
                }
                _ => {}
            }
            Ok(())
        })();
        if made.is_ok() {
            out.push(dir);
        }
    }
    out
}

/// A repository whose graph is wider than the default GRAPH column:
/// `branches` feature branches developed at the same time (their commits
/// interleave, so every branch keeps its own lane), then merged one by one.
pub fn create_wide_repo(dir: &Path, branches: usize) -> Result<PathBuf, String> {
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let mut b = Builder::new(dir);
    b.init()?;
    b.commit("README.md", "wide\n", "Initial commit")?;
    let names: Vec<String> = (0..branches).map(|i| format!("feature/lane-{i:02}")).collect();
    for n in &names {
        b.git(&["branch", n])?;
    }
    for round in 0..2 {
        for (i, n) in names.iter().enumerate() {
            b.git(&["switch", "-q", n])?;
            b.commit(&format!("lane{i}.txt"), &format!("{round}\n"), &format!("Work on {n} ({})", round + 1))?;
        }
    }
    b.git(&["switch", "-q", "main"])?;
    for n in &names {
        b.git(&["merge", "-q", "--no-ff", "--no-edit", n, "-m", &format!("Merge {n}")])?;
    }
    Ok(dir.to_path_buf())
}
