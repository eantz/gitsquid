//! The Git command log: every git process the app starts gets an entry here,
//! shared between worker threads and the UI.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogStatus {
    Running,
    Success,
    Failed,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub id: u64,
    pub started: SystemTime,
    pub started_instant: Instant,
    pub repo_name: String,
    pub repo_path: String,
    /// Already redacted command line, starting with `git`.
    pub command: String,
    pub status: LogStatus,
    pub exit_code: Option<i32>,
    pub duration: Option<Duration>,
    /// Redacted output (may be truncated for very large outputs).
    pub stdout: String,
    pub stderr: String,
    /// Last progress line for long operations (clone/fetch/push).
    pub progress: String,
    /// Read-only queries (log, status...) are marked so the UI can hide them.
    pub is_query: bool,
    /// What a non-zero but expected exit code meant (e.g. "Diff generated —
    /// new file (exit code 1)"); shown instead of the plain "Completed".
    pub note: String,
}

impl LogEntry {
    pub fn elapsed(&self) -> Duration {
        self.duration.unwrap_or_else(|| self.started_instant.elapsed())
    }
}

/// Entries kept in memory; older ones are dropped first.
pub const MAX_ENTRIES: usize = 2000;
/// Largest stdout kept per entry.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Default)]
struct Inner {
    entries: Vec<LogEntry>,
    next_id: u64,
    /// Bumped on every change so the UI knows when to auto-scroll.
    revision: u64,
}

#[derive(Clone, Default)]
pub struct CommandLog {
    inner: Arc<Mutex<Inner>>,
}

impl CommandLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&self, repo_name: &str, repo_path: &str, command: String, is_query: bool) -> u64 {
        let mut g = self.inner.lock().unwrap();
        g.next_id += 1;
        let id = g.next_id;
        g.entries.push(LogEntry {
            id,
            started: SystemTime::now(),
            started_instant: Instant::now(),
            repo_name: repo_name.to_string(),
            repo_path: repo_path.to_string(),
            command,
            status: LogStatus::Running,
            exit_code: None,
            duration: None,
            stdout: String::new(),
            stderr: String::new(),
            progress: String::new(),
            is_query,
            note: String::new(),
        });
        if g.entries.len() > MAX_ENTRIES {
            let excess = g.entries.len() - MAX_ENTRIES;
            g.entries.drain(0..excess);
        }
        g.revision += 1;
        id
    }

    pub fn progress(&self, id: u64, line: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(e) = g.entries.iter_mut().rev().find(|e| e.id == id) {
            e.progress = line.to_string();
        }
        g.revision += 1;
    }

    pub fn finish(&self, id: u64, exit_code: Option<i32>, success: bool, stdout: &str, stderr: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(e) = g.entries.iter_mut().rev().find(|e| e.id == id) {
            e.status = if success { LogStatus::Success } else { LogStatus::Failed };
            e.exit_code = exit_code;
            e.duration = Some(e.started_instant.elapsed());
            e.stdout = truncate(stdout);
            e.stderr = truncate(stderr);
            e.progress.clear();
        }
        g.revision += 1;
    }

    pub fn note(&self, id: u64, note: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(e) = g.entries.iter_mut().rev().find(|e| e.id == id) {
            e.note = note.to_string();
        }
        g.revision += 1;
    }

    pub fn clear(&self) {
        let mut g = self.inner.lock().unwrap();
        g.entries.retain(|e| e.status == LogStatus::Running);
        g.revision += 1;
    }

    pub fn revision(&self) -> u64 {
        self.inner.lock().unwrap().revision
    }

    pub fn snapshot(&self) -> Vec<LogEntry> {
        self.inner.lock().unwrap().entries.clone()
    }

    /// Most recent entry for a path, used by the status bar.
    pub fn last_for(&self, repo_path: &str, include_queries: bool) -> Option<LogEntry> {
        let g = self.inner.lock().unwrap();
        g.entries
            .iter()
            .rev()
            .find(|e| e.repo_path == repo_path && (include_queries || !e.is_query))
            .cloned()
    }

    pub fn running_count(&self) -> usize {
        self.inner.lock().unwrap().entries.iter().filter(|e| e.status == LogStatus::Running).count()
    }
}

fn truncate(s: &str) -> String {
    if s.len() <= MAX_OUTPUT_BYTES {
        return s.to_string();
    }
    let mut cut = MAX_OUTPUT_BYTES;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n… ({} more bytes not shown)", &s[..cut], s.len() - cut)
}
