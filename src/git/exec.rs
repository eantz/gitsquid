//! Git Execution Service.
//!
//! Every git invocation goes through [`GitRunner::run`]: an executable plus an
//! argument vector (never a shell), with a controlled environment, live
//! progress capture, secret redaction and a command-log entry.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::cmdlog::CommandLog;
use crate::redact::{redact, redact_args};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    NotInstalled,
    NotARepository,
    Authentication,
    HostKey,
    Network,
    Conflict,
    NonFastForward,
    LocalChanges,
    Permission,
    NoUpstream,
    Other,
}

#[derive(Clone, Debug)]
pub struct GitError {
    pub kind: ErrorKind,
    pub code: Option<i32>,
    /// Redacted stderr (or a spawn error).
    pub message: String,
    pub stdout: String,
}

impl GitError {
    pub fn other(msg: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Other, code: None, message: msg.into(), stdout: String::new() }
    }

    /// A short, actionable explanation for the UI.
    pub fn hint(&self) -> &'static str {
        match self.kind {
            ErrorKind::NotInstalled => "Git was not found. Install Git (for example with `xcode-select --install` or Homebrew) and restart.",
            ErrorKind::NotARepository => "This folder is not a Git repository.",
            ErrorKind::Authentication => "Authentication failed. Check your SSH key / ssh-agent, or your Git credential helper and access token for this host.",
            ErrorKind::HostKey => "The server's SSH host key could not be verified. Connect once from a terminal (ssh -T git@host) to review and accept it; the app never skips host verification.",
            ErrorKind::Network => "The remote could not be reached. Check your network connection and the remote URL.",
            ErrorKind::Conflict => "Git stopped because of conflicts. Resolve the conflicted files, stage them, then continue - or abort.",
            ErrorKind::NonFastForward => "The remote has commits you don't have. Pull (or fetch and merge/rebase) first, then push again.",
            ErrorKind::LocalChanges => "Your uncommitted changes would be overwritten. Commit or stash them first.",
            ErrorKind::Permission => "Permission denied by the file system or the server.",
            ErrorKind::NoUpstream => "This branch has no upstream. Use Push to publish it, or set an upstream from the branch menu.",
            ErrorKind::Other => "",
        }
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message.trim())
    }
}

pub fn classify(stderr: &str) -> ErrorKind {
    let s = stderr.to_ascii_lowercase();
    if s.contains("not a git repository") {
        ErrorKind::NotARepository
    } else if s.contains("host key verification failed") || s.contains("remote host identification has changed") {
        ErrorKind::HostKey
    } else if s.contains("authentication failed")
        || s.contains("permission denied (publickey")
        || s.contains("could not read username")
        || s.contains("could not read password")
        || s.contains("terminal prompts disabled")
        || s.contains("invalid username or password")
        || s.contains("http basic: access denied")
        || s.contains("repository not found")
        || s.contains("403")
    {
        ErrorKind::Authentication
    } else if s.contains("could not resolve host")
        || s.contains("connection timed out")
        || s.contains("connection refused")
        || s.contains("network is unreachable")
        || s.contains("unable to access")
        || s.contains("could not read from remote repository")
    {
        ErrorKind::Network
    } else if s.contains("non-fast-forward") || s.contains("[rejected]") || s.contains("fetch first") || s.contains("updates were rejected") {
        ErrorKind::NonFastForward
    } else if s.contains("conflict") || s.contains("unmerged") || s.contains("fix conflicts") {
        ErrorKind::Conflict
    } else if s.contains("would be overwritten") || s.contains("please commit your changes or stash them") || s.contains("your local changes") {
        ErrorKind::LocalChanges
    } else if s.contains("has no upstream branch") || s.contains("no tracking information") {
        ErrorKind::NoUpstream
    } else if s.contains("permission denied") || s.contains("operation not permitted") {
        ErrorKind::Permission
    } else {
        ErrorKind::Other
    }
}

#[derive(Clone, Debug)]
pub struct GitOutput {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl GitOutput {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

#[derive(Clone, Debug, Default)]
pub struct RunOpts {
    /// Read-only query (log/status/show): logged but flagged as a query, and
    /// run with GIT_OPTIONAL_LOCKS=0 so it never fights a write for the index.
    pub query: bool,
    /// Don't log output text (diffs, history) - only the command and result.
    pub quiet_output: bool,
    /// Extra environment variables.
    pub env: Vec<(String, String)>,
    /// Bytes written to git's standard input (e.g. `check-ignore --stdin`).
    pub stdin: Option<Vec<u8>>,
    /// Exit codes that mean success *for this particular command*, each with
    /// the note the log shows (e.g. `git diff --no-index` exits 1 when it
    /// found differences). Exit code 0 is always a success; nothing else is
    /// treated as one unless listed here.
    pub expected_exits: Vec<(i32, &'static str)>,
}

impl RunOpts {
    pub fn query() -> Self {
        Self { query: true, quiet_output: true, env: Vec::new(), stdin: None, expected_exits: Vec::new() }
    }
    pub fn write() -> Self {
        Self::default()
    }
}

#[derive(Clone)]
pub struct GitRunner {
    pub log: CommandLog,
    git: PathBuf,
    askpass: Option<PathBuf>,
}

impl GitRunner {
    pub fn new(log: CommandLog) -> Self {
        let askpass = std::env::current_exe().ok().filter(|p| p.exists());
        Self { log, git: find_git(), askpass }
    }

    /// For tests: no askpass helper (prompts fail instead of opening dialogs).
    pub fn without_askpass(log: CommandLog) -> Self {
        Self { log, git: find_git(), askpass: None }
    }

    pub fn git_path(&self) -> &Path {
        &self.git
    }

    pub fn version(&self) -> Option<String> {
        let out = Command::new(&self.git).arg("--version").stdin(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Run `git <args>` in `cwd`. Returns Err for a non-zero exit status.
    pub fn run<S: AsRef<str>>(&self, cwd: &Path, repo_name: &str, args: &[S], opts: &RunOpts) -> Result<GitOutput, GitError> {
        let args: Vec<String> = args.iter().map(|a| a.as_ref().to_string()).collect();
        let shown = format!("git {}", shell_words(&redact_args(&args)));
        let id = self.log.start(repo_name, &cwd.to_string_lossy(), shown, opts.query);

        let mut cmd = Command::new(&self.git);
        cmd.args(&args).current_dir(cwd).stdin(if opts.stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        self.apply_env(&mut cmd, opts);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let kind = if e.kind() == std::io::ErrorKind::NotFound { ErrorKind::NotInstalled } else { ErrorKind::Other };
                let msg = format!("could not start git ({}): {e}", self.git.display());
                self.log.finish(id, None, false, "", &msg);
                return Err(GitError { kind, code: None, message: msg, stdout: String::new() });
            }
        };

        if let (Some(data), Some(mut pipe)) = (opts.stdin.clone(), child.stdin.take()) {
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = pipe.write_all(&data);
            });
        }
        let mut stdout_pipe = child.stdout.take().expect("stdout piped");
        let stdout_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout_pipe.read_to_end(&mut buf);
            buf
        });

        // Stream stderr: git writes progress with '\r'.
        let mut stderr_pipe = child.stderr.take().expect("stderr piped");
        let mut stderr_all = Vec::new();
        let mut line = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stderr_pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &b in &chunk[..n] {
                        if b == b'\r' || b == b'\n' {
                            if !line.is_empty() {
                                let text = redact(&String::from_utf8_lossy(&line));
                                self.log.progress(id, text.trim());
                                if b == b'\n' {
                                    stderr_all.extend_from_slice(&line);
                                    stderr_all.push(b'\n');
                                }
                                line.clear();
                            }
                        } else {
                            line.push(b);
                        }
                    }
                }
            }
        }
        if !line.is_empty() {
            stderr_all.extend_from_slice(&line);
        }
        let status = child.wait();
        let stdout = stdout_thread.join().unwrap_or_default();
        let stderr = redact(&String::from_utf8_lossy(&stderr_all));
        let (code, mut ok) = match &status {
            Ok(s) => (s.code(), s.success()),
            Err(_) => (None, false),
        };
        // Command-specific meaning of exit codes (never global).
        let note = code.and_then(|c| opts.expected_exits.iter().find(|(e, _)| *e == c)).map(|(_, n)| *n);
        if note.is_some() {
            ok = true;
        }
        let shown_stdout = if opts.quiet_output && ok {
            format!("({} bytes of output)", stdout.len())
        } else {
            redact(&String::from_utf8_lossy(&stdout))
        };
        self.log.finish(id, code, ok, &shown_stdout, &stderr);
        if let Some(n) = note {
            self.log.note(id, n);
        }

        if ok {
            Ok(GitOutput { code, stdout, stderr })
        } else {
            let stdout_text = redact(&String::from_utf8_lossy(&stdout));
            let combined = format!("{stderr}\n{stdout_text}");
            Err(GitError { kind: classify(&combined), code, message: if stderr.trim().is_empty() { stdout_text.clone() } else { stderr }, stdout: stdout_text })
        }
    }

    fn apply_env(&self, cmd: &mut Command, opts: &RunOpts) {
        // Never block on a terminal prompt; credentials go through askpass.
        cmd.env("GIT_TERMINAL_PROMPT", "0");
        // Operations that would open an editor accept the default message.
        cmd.env("GIT_EDITOR", "true");
        cmd.env("GIT_SEQUENCE_EDITOR", "true");
        cmd.env("GIT_MERGE_AUTOEDIT", "no");
        cmd.env("LC_ALL", "C");
        cmd.env("LANG", "C");
        // GitKraken runs git with TERM=dumb so nothing tries to drive a terminal.
        cmd.env("TERM", "dumb");
        // Config overrides that keep output machine-readable.
        let overrides = [("core.quotepath", "false"), ("color.ui", "false"), ("advice.detachedHead", "false"), ("core.pager", "cat")];
        cmd.env("GIT_CONFIG_COUNT", overrides.len().to_string());
        for (i, (k, v)) in overrides.iter().enumerate() {
            cmd.env(format!("GIT_CONFIG_KEY_{i}"), k);
            cmd.env(format!("GIT_CONFIG_VALUE_{i}"), v);
        }
        if opts.query {
            cmd.env("GIT_OPTIONAL_LOCKS", "0");
        }
        if let Some(helper) = &self.askpass {
            cmd.env("GIT_ASKPASS", helper);
            cmd.env("SSH_ASKPASS", helper);
            cmd.env("SSH_ASKPASS_REQUIRE", "force");
            cmd.env(crate::askpass::ASKPASS_ENV, "1");
            if std::env::var_os("DISPLAY").is_none() {
                cmd.env("DISPLAY", ":0");
            }
        } else {
            // Tests / headless: never prompt, fail instead.
            cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        cmd.env("PATH", augmented_path());
        for (k, v) in &opts.env {
            cmd.env(k, v);
        }
    }
}

/// Wait helper used by tests that need file timestamps to move.
pub fn short_pause() {
    std::thread::sleep(Duration::from_millis(5));
}

fn augmented_path() -> OsString {
    let mut parts: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        let p = PathBuf::from(extra);
        if !parts.contains(&p) {
            parts.push(p);
        }
    }
    std::env::join_paths(parts).unwrap_or_default()
}

/// Prefer a user-installed git (Homebrew) over the system one.
pub fn find_git() -> PathBuf {
    for var in ["GITSQUID_GIT", "LANES_GIT"] {
        if let Ok(p) = std::env::var(var) {
            return PathBuf::from(p);
        }
    }
    for cand in ["/opt/homebrew/bin/git", "/usr/local/bin/git"] {
        if Path::new(cand).exists() {
            return PathBuf::from(cand);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(if cfg!(windows) { "git.exe" } else { "git" });
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from("git")
}

/// Quote arguments for display only (never executed through a shell).
pub fn shell_words(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,^~{}".contains(c)) {
                a.clone()
            } else {
                format!("'{}'", a.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
