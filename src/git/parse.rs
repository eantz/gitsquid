//! Parsers for git's machine-readable output. Separators are ASCII control
//! characters (RS 0x1e between records, US 0x1f between fields, NUL for -z)
//! so commit messages and file names can contain anything else.

use super::model::*;

pub const RS: char = '\u{1e}';
pub const US: char = '\u{1f}';

/// `--format` for history: one record per commit.
pub const LOG_FORMAT: &str = "--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ct%x1f%s";

pub fn parse_log(text: &str) -> Vec<Commit> {
    let mut out = Vec::new();
    for rec in text.split(RS) {
        let rec = rec.trim_end_matches(['\n', '\r']);
        if rec.is_empty() {
            continue;
        }
        let f: Vec<&str> = rec.splitn(8, US).collect();
        if f.len() < 8 || f[0].len() < 40 {
            continue;
        }
        out.push(Commit {
            sha: f[0].to_string(),
            parents: f[1].split_whitespace().map(str::to_string).collect(),
            author: f[2].to_string(),
            email: f[3].to_string(),
            time: f[4].trim().parse().unwrap_or(0),
            committer: f[5].to_string(),
            commit_time: f[6].trim().parse().unwrap_or(0),
            subject: f[7].to_string(),
        });
    }
    out
}

/// `git for-each-ref` format matching [`parse_refs`].
pub const REF_FORMAT: &str = "--format=%(refname)%1f%(objectname)%1f%(*objectname)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(HEAD)%1f%(objecttype)";

pub fn parse_refs(text: &str) -> Vec<GitRef> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(US).collect();
        if f.len() < 7 {
            continue;
        }
        let full = f[0];
        let (kind, name, remote) = if let Some(n) = full.strip_prefix("refs/heads/") {
            (RefKind::Local, n.to_string(), None)
        } else if let Some(n) = full.strip_prefix("refs/remotes/") {
            if n.ends_with("/HEAD") {
                continue; // symbolic origin/HEAD duplicates the default branch
            }
            let remote = n.split('/').next().map(str::to_string);
            (RefKind::Remote, n.to_string(), remote)
        } else if let Some(n) = full.strip_prefix("refs/tags/") {
            (RefKind::Tag, n.to_string(), None)
        } else {
            continue;
        };
        let peeled = f[2].trim();
        let annotated = !peeled.is_empty();
        let target = if annotated { peeled } else { f[1].trim() }.to_string();
        let upstream = (!f[3].is_empty()).then(|| f[3].to_string());
        let (ahead, behind, gone) = parse_track(f[4]);
        out.push(GitRef {
            full: full.to_string(),
            name,
            kind,
            target,
            upstream,
            ahead,
            behind,
            upstream_gone: gone,
            is_head: f[5].trim() == "*",
            remote,
            annotated: annotated && f[6].trim() == "tag",
        });
    }
    out
}

/// `ahead 2, behind 3` / `gone` / ``.
pub fn parse_track(s: &str) -> (u32, u32, bool) {
    let s = s.trim();
    if s == "gone" {
        return (0, 0, true);
    }
    let mut ahead = 0;
    let mut behind = 0;
    for part in s.split(',') {
        let part = part.trim();
        if let Some(n) = part.strip_prefix("ahead ") {
            ahead = n.trim().parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            behind = n.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind, false)
}

/// `git status --porcelain=v2 -z --branch`.
pub fn parse_status_v2(bytes: &[u8]) -> WorkStatus {
    let text = String::from_utf8_lossy(bytes);
    let mut st = WorkStatus::default();
    let mut fields = text.split('\0').peekable();
    while let Some(entry) = fields.next() {
        if entry.is_empty() {
            continue;
        }
        if let Some(h) = entry.strip_prefix("# ") {
            if let Some(v) = h.strip_prefix("branch.oid ") {
                st.head_oid = (v != "(initial)").then(|| v.to_string());
            } else if let Some(v) = h.strip_prefix("branch.head ") {
                st.branch_head = (v != "(detached)").then(|| v.to_string());
            } else if let Some(v) = h.strip_prefix("branch.upstream ") {
                st.upstream = Some(v.to_string());
            } else if let Some(v) = h.strip_prefix("branch.ab ") {
                for p in v.split_whitespace() {
                    if let Some(n) = p.strip_prefix('+') {
                        st.ahead = n.parse().unwrap_or(0);
                    } else if let Some(n) = p.strip_prefix('-') {
                        st.behind = n.parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }
        let kind = entry.as_bytes()[0];
        match kind {
            b'1' => {
                let f: Vec<&str> = entry.splitn(9, ' ').collect();
                if f.len() == 9 {
                    push_xy(&mut st, f[1], f[8], None);
                }
            }
            b'2' => {
                let f: Vec<&str> = entry.splitn(10, ' ').collect();
                let orig = fields.next().map(str::to_string);
                if f.len() == 10 {
                    push_xy(&mut st, f[1], f[9], orig);
                }
            }
            b'u' => {
                let f: Vec<&str> = entry.splitn(11, ' ').collect();
                if f.len() == 11 {
                    st.conflicted.push(FileChange { path: f[10].to_string(), orig_path: None, kind: ChangeKind::Conflicted });
                }
            }
            b'?' => {
                st.unstaged.push(FileChange { path: entry[2..].to_string(), orig_path: None, kind: ChangeKind::Untracked });
            }
            _ => {}
        }
    }
    st
}

fn push_xy(st: &mut WorkStatus, xy: &str, path: &str, orig: Option<String>) {
    let mut chars = xy.chars();
    let x = chars.next().unwrap_or('.');
    let y = chars.next().unwrap_or('.');
    if let Some(k) = ChangeKind::from_code(x) {
        st.staged.push(FileChange { path: path.to_string(), orig_path: orig.clone(), kind: k });
    }
    if let Some(k) = ChangeKind::from_code(y) {
        // A rename is only staged; the worktree side refers to the new path.
        st.unstaged.push(FileChange { path: path.to_string(), orig_path: None, kind: k });
    }
}

/// `git diff-tree -r -z --name-status -M`.
pub fn parse_name_status_z(bytes: &[u8]) -> Vec<FileChange> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    let mut it = text.split('\0').filter(|s| !s.is_empty());
    while let Some(code) = it.next() {
        let c = code.chars().next().unwrap_or('M');
        let kind = ChangeKind::from_code(c).unwrap_or(ChangeKind::Modified);
        if matches!(c, 'R' | 'C') {
            let from = it.next().unwrap_or_default().to_string();
            let to = it.next().unwrap_or_default().to_string();
            out.push(FileChange { path: to, orig_path: Some(from), kind });
        } else if let Some(p) = it.next() {
            out.push(FileChange { path: p.to_string(), orig_path: None, kind });
        }
    }
    out
}

pub const STASH_FORMAT: &str = "--format=%H%x1f%gd%x1f%at%x1f%gs";

pub fn parse_stashes(text: &str) -> Vec<Stash> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, US).collect();
            (f.len() == 4).then(|| Stash { sha: f[0].to_string(), selector: f[1].to_string(), time: f[2].parse().unwrap_or(0), message: f[3].to_string() })
        })
        .collect()
}

/// `git remote -v`
pub fn parse_remotes(text: &str) -> Vec<Remote> {
    let mut out: Vec<Remote> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(name), Some(url), Some(kind)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let r = match out.iter_mut().find(|r| r.name == name) {
            Some(r) => r,
            None => {
                out.push(Remote { name: name.to_string(), fetch_url: String::new(), push_url: String::new() });
                out.last_mut().unwrap()
            }
        };
        if kind.contains("fetch") {
            r.fetch_url = url.to_string();
        } else {
            r.push_url = url.to_string();
        }
    }
    out
}

/// `git worktree list --porcelain`
pub fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    let mut cur: Option<Worktree> = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            if let Some(w) = cur.take() {
                out.push(w);
            }
            cur = Some(Worktree { path: p.to_string(), branch: None, head: String::new() });
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            if let Some(w) = cur.as_mut() {
                w.head = h.to_string();
            }
        } else if let Some(b) = line.strip_prefix("branch ") {
            if let Some(w) = cur.as_mut() {
                w.branch = Some(b.trim_start_matches("refs/heads/").to_string());
            }
        }
    }
    if let Some(w) = cur {
        out.push(w);
    }
    out
}

/// `git submodule status`
pub fn parse_submodules(text: &str) -> Vec<Submodule> {
    text.lines()
        .filter_map(|l| {
            let status = l.chars().next()?;
            let rest = l[1..].trim();
            let mut p = rest.split_whitespace();
            let sha = p.next()?.to_string();
            let path = p.next()?.to_string();
            Some(Submodule { path, sha, status })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_with_odd_subjects() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let text = format!("\u{1e}{a}\u{1f}{b}\u{1f}Jo Doe\u{1f}jo@x\u{1f}100\u{1f}Jo\u{1f}101\u{1f}fix: weird | chars \"quoted\"\n\u{1e}{b}\u{1f}\u{1f}Jo\u{1f}jo@x\u{1f}50\u{1f}Jo\u{1f}50\u{1f}root\n");
        let c = parse_log(&text);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].parents, vec![b.clone()]);
        assert_eq!(c[0].subject, "fix: weird | chars \"quoted\"");
        assert!(c[1].parents.is_empty());
    }

    #[test]
    fn parses_status_v2() {
        let raw = b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 M. N... 100644 100644 100644 h1 h2 staged file.txt\0\
1 .M N... 100644 100644 100644 h1 h2 dir/with space.txt\0\
2 R. N... 100644 100644 100644 h1 h2 R100 new name.txt\0old name.txt\0\
u UU N... 100644 100644 100644 100644 h1 h2 h3 conflict.txt\0\
? untracked thing.txt\0";
        let st = parse_status_v2(raw);
        assert_eq!(st.branch_head.as_deref(), Some("main"));
        assert_eq!((st.ahead, st.behind), (2, 1));
        assert_eq!(st.staged.len(), 2);
        assert_eq!(st.staged[1].orig_path.as_deref(), Some("old name.txt"));
        assert_eq!(st.unstaged.len(), 2);
        assert_eq!(st.unstaged[0].path, "dir/with space.txt");
        assert_eq!(st.conflicted[0].path, "conflict.txt");
    }

    #[test]
    fn parses_refs() {
        let t = "refs/heads/main\u{1f}aaa\u{1f}\u{1f}origin/main\u{1f}ahead 1, behind 2\u{1f}*\u{1f}commit\n\
refs/remotes/origin/HEAD\u{1f}aaa\u{1f}\u{1f}\u{1f}\u{1f} \u{1f}commit\n\
refs/tags/v1\u{1f}ttt\u{1f}ccc\u{1f}\u{1f}\u{1f} \u{1f}tag\n";
        let r = parse_refs(t);
        assert_eq!(r.len(), 2);
        assert!(r[0].is_head);
        assert_eq!((r[0].ahead, r[0].behind), (1, 2));
        assert_eq!(r[1].target, "ccc");
        assert!(r[1].annotated);
    }

    #[test]
    fn parses_name_status() {
        let raw = b"M\0a.txt\0R087\0old.txt\0new.txt\0D\0gone file\0";
        let f = parse_name_status_z(raw);
        assert_eq!(f.len(), 3);
        assert_eq!(f[1].orig_path.as_deref(), Some("old.txt"));
        assert_eq!(f[2].path, "gone file");
    }
}
