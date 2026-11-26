//! Notification center: one entry per finished operation worth telling the
//! person about, with read/unread state. The bell's badge is the number of
//! unread entries; opening the list marks them read.

use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct Notification {
    pub id: u64,
    pub kind: Kind,
    pub text: String,
    /// Extra advice (e.g. the error hint).
    pub detail: String,
    pub at: SystemTime,
    pub repo: Option<String>,
    /// Operation that produced it ("Push main", "Clone").
    pub op: Option<String>,
    /// Command-log entry to inspect, for Git command errors.
    pub log_id: Option<u64>,
    pub read: bool,
}

/// Entries kept; older ones are dropped first.
pub const MAX_NOTIFICATIONS: usize = 200;

#[derive(Default)]
pub struct Center {
    items: Vec<Notification>,
    next_id: u64,
    /// Ids that were unread when the list was last opened (shown highlighted).
    pub fresh: Vec<u64>,
}

impl Center {
    /// Record one occurrence. Every call is a new event (an operation that
    /// failed twice gives two entries); nothing is generated on a timer.
    pub fn push(&mut self, kind: Kind, text: impl Into<String>, detail: impl Into<String>, repo: Option<String>, op: Option<String>, log_id: Option<u64>) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.items.push(Notification { id, kind, text: text.into(), detail: detail.into(), at: SystemTime::now(), repo, op, log_id, read: false });
        if self.items.len() > MAX_NOTIFICATIONS {
            let excess = self.items.len() - MAX_NOTIFICATIONS;
            self.items.drain(0..excess);
        }
        id
    }

    pub fn unread(&self) -> usize {
        self.items.iter().filter(|n| !n.read).count()
    }

    pub fn has_unread_errors(&self) -> bool {
        self.items.iter().any(|n| !n.read && n.kind == Kind::Error)
    }

    /// Newest first.
    pub fn list(&self) -> impl Iterator<Item = &Notification> {
        self.items.iter().rev()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Opening the list: remember which were new (to highlight), mark all read.
    pub fn open(&mut self) {
        self.fresh = self.items.iter().filter(|n| !n.read).map(|n| n.id).collect();
        self.mark_all_read();
    }

    pub fn mark_all_read(&mut self) {
        for n in &mut self.items {
            n.read = true;
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.fresh.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_counts_unread_and_clears_on_open() {
        let mut c = Center::default();
        assert_eq!(c.unread(), 0);
        let a = c.push(Kind::Error, "Push main failed", "pull first", Some("repo".into()), Some("Push main".into()), Some(7));
        c.push(Kind::Success, "Fetch completed", "", Some("repo".into()), Some("Fetch".into()), None);
        assert_eq!(c.unread(), 2);
        assert!(c.has_unread_errors());
        c.open();
        assert_eq!(c.unread(), 0, "opening marks everything read");
        assert_eq!(c.fresh.len(), 2);
        assert!(!c.has_unread_errors());
        // Read entries never come back into the count; a new event does.
        c.push(Kind::Error, "Push main failed", "pull first", Some("repo".into()), Some("Push main".into()), Some(9));
        assert_eq!(c.unread(), 1);
        assert_eq!(c.list().next().unwrap().log_id, Some(9));
        assert_eq!(c.list().last().unwrap().id, a);
        c.mark_all_read();
        assert_eq!(c.unread(), 0);
        c.clear();
        assert!(c.is_empty());
    }
}
