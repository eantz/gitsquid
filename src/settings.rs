//! Persisted, non-sensitive application state (no credentials ever).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// GitKraken `maxCommitCountDefault` (render.bundle.js module 84506): first page of history.
pub const COMMIT_COUNT_DEFAULT: usize = 2000;
/// GitKraken `maxCommitCountMinimum`.
pub const COMMIT_COUNT_MINIMUM: usize = 500;
/// GitKraken `pagedLazyLoadCommitCount`: commits added per lazy-load step.
pub const LAZY_LOAD_STEP: usize = 200;
/// GitKraken `commitMessageSoftLimit`.
pub const COMMIT_SUMMARY_SOFT_LIMIT: usize = 72;
/// GitKraken `watchWorkDirWithNsfw`: work-tree watcher `debounceMS`.
pub const WORKTREE_DEBOUNCE_MS: u64 = 2000;
/// GitKraken `watchWorkDirWithNsfw`: `.git` / worktree-metadata watcher `debounceMS`.
pub const GITDIR_DEBOUNCE_MS: u64 = 200;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GraphPrefs {
    pub refs_width: f32,
    pub graph_width: f32,
    pub author_width: f32,
    pub date_width: f32,
    pub sha_width: f32,
    pub show_author: bool,
    pub show_date: bool,
    pub show_sha: bool,
    /// Commits loaded in the first page of history.
    pub page_size: usize,
}

impl Default for GraphPrefs {
    fn default() -> Self {
        Self {
            refs_width: 190.0,
            graph_width: 170.0,
            author_width: 120.0,
            date_width: 130.0,
            sha_width: 70.0,
            show_author: true,
            show_date: true,
            show_sha: true,
            page_size: COMMIT_COUNT_DEFAULT,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LogPrefs {
    pub open: bool,
    pub height: f32,
    pub auto_scroll: bool,
    pub show_queries: bool,
    /// None = all, Some(true) = only successes, Some(false) = only failures.
    pub status_filter: Option<bool>,
    pub only_current_repo: bool,
}

impl Default for LogPrefs {
    fn default() -> Self {
        Self { open: true, height: 170.0, auto_scroll: true, show_queries: false, status_filter: None, only_current_repo: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub open_tabs: Vec<String>,
    pub active_tab: usize,
    pub recent: Vec<String>,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    pub detail_open: bool,
    pub detail_width: f32,
    pub theme: ThemeChoice,
    pub graph: GraphPrefs,
    pub log: LogPrefs,
    pub clone_dir: Option<String>,
    /// Terminal application to open (macOS app name).
    pub terminal_app: String,
    /// External editor command for conflicts (empty = system default app).
    pub editor_command: String,
    pub zoom: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            open_tabs: Vec::new(),
            active_tab: 0,
            recent: Vec::new(),
            sidebar_open: true,
            sidebar_width: 250.0,
            detail_open: true,
            detail_width: 400.0,
            theme: ThemeChoice::Dark,
            graph: GraphPrefs::default(),
            log: LogPrefs::default(),
            clone_dir: None,
            terminal_app: "Terminal".into(),
            editor_command: String::new(),
            zoom: 1.0,
        }
    }
}

pub const MAX_RECENT: usize = 15;

impl Settings {
    /// Settings folder: `GITSQUID_CONFIG_DIR` (or the old `LANES_CONFIG_DIR`)
    /// when set, otherwise the platform's per-user app-data folder.
    pub fn config_dir() -> PathBuf {
        for var in ["GITSQUID_CONFIG_DIR", "LANES_CONFIG_DIR"] {
            if let Ok(dir) = std::env::var(var) {
                return PathBuf::from(dir);
            }
        }
        Self::platform_dir("GitSquid", "gitsquid")
    }

    /// Where the app kept its settings before it was renamed to GitSquid.
    pub fn legacy_config_dir() -> PathBuf {
        Self::platform_dir("Lanes", "lanes")
    }

    fn platform_dir(name: &str, unix_name: &str) -> PathBuf {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        if cfg!(target_os = "macos") {
            home.join("Library/Application Support").join(name)
        } else if cfg!(windows) {
            std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home).join(name)
        } else {
            std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config")).join(unix_name)
        }
    }

    pub fn path() -> PathBuf {
        Self::config_dir().join("settings.json")
    }

    /// Load settings, first copying them over from the pre-rename location
    /// when GitSquid has none yet (the old file is left in place).
    pub fn load() -> Self {
        let overridden = std::env::var_os("GITSQUID_CONFIG_DIR").is_some() || std::env::var_os("LANES_CONFIG_DIR").is_some();
        if !overridden {
            let _ = migrate_settings(&Self::legacy_config_dir(), &Self::config_dir());
        }
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join("settings.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default())?;
        std::fs::rename(tmp, Self::path())
    }

    /// Remember a repository (canonical path, so `/var/x` and
    /// `/private/var/x` on macOS count as one).
    pub fn add_recent(&mut self, path: &str) {
        let canon = canonical(path);
        self.recent.retain(|p| canonical(p) != canon);
        self.recent.insert(0, canon);
        self.recent.truncate(MAX_RECENT);
    }

    /// Append a repository at the end of the recent list unless present.
    pub fn push_recent(&mut self, path: &str) {
        let canon = canonical(path);
        if !self.recent.iter().any(|p| canonical(p) == canon) && self.recent.len() < MAX_RECENT {
            self.recent.push(canon);
        }
    }
}

/// Copy `settings.json` from `old_dir` to `new_dir` if the new one doesn't
/// exist yet. Returns true when something was migrated. The copy is written
/// to a temporary file and renamed, so a crash can't leave half a file.
pub fn migrate_settings(old_dir: &std::path::Path, new_dir: &std::path::Path) -> std::io::Result<bool> {
    let new_file = new_dir.join("settings.json");
    let old_file = old_dir.join("settings.json");
    if new_file.exists() || !old_file.exists() {
        return Ok(false);
    }
    let data = std::fs::read(&old_file)?;
    // Only migrate something that is really a settings file.
    if serde_json::from_slice::<Settings>(&data).is_err() {
        return Ok(false);
    }
    std::fs::create_dir_all(new_dir)?;
    let tmp = new_dir.join("settings.json.migrating");
    std::fs::write(&tmp, &data)?;
    std::fs::rename(&tmp, &new_file)?;
    Ok(true)
}

fn canonical(path: &str) -> String {
    std::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_old_settings_once_and_keeps_them() {
        let base = std::env::temp_dir().join(format!("gitsquid-migrate-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let old = base.join("Lanes");
        let new = base.join("GitSquid");
        std::fs::create_dir_all(&old).unwrap();
        let mut s = Settings::default();
        s.open_tabs = vec!["/tmp/repo-a".into(), "/tmp/repo-b".into()];
        s.recent = vec!["/tmp/repo-a".into()];
        s.sidebar_width = 333.0;
        std::fs::write(old.join("settings.json"), serde_json::to_string(&s).unwrap()).unwrap();
        assert!(migrate_settings(&old, &new).unwrap());
        let loaded = Settings::load_from(&new.join("settings.json"));
        assert_eq!(loaded.open_tabs, s.open_tabs);
        assert_eq!(loaded.sidebar_width, 333.0);
        assert!(old.join("settings.json").exists(), "old file is left in place");
        // A second run never overwrites newer GitSquid settings.
        let mut changed = loaded.clone();
        changed.sidebar_width = 200.0;
        std::fs::write(new.join("settings.json"), serde_json::to_string(&changed).unwrap()).unwrap();
        assert!(!migrate_settings(&old, &new).unwrap());
        assert_eq!(Settings::load_from(&new.join("settings.json")).sidebar_width, 200.0);
        // Garbage is not migrated.
        let other = base.join("Other");
        std::fs::write(old.join("settings.json"), "not json").unwrap();
        assert!(!migrate_settings(&old, &other).unwrap());
    }

    #[test]
    fn recent_list_dedupes_aliases() {
        let dir = std::env::temp_dir().join(format!("gitsquid-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let canon = std::fs::canonicalize(&dir).unwrap().to_string_lossy().into_owned();
        let mut s = Settings::default();
        s.add_recent(&dir.to_string_lossy());
        s.add_recent(&canon);
        s.push_recent(&dir.to_string_lossy());
        assert_eq!(s.recent, vec![canon]);
    }
}
