//! Everything a panel can ask the app to do. Panels never run git
//! themselves: they push a [`UiAction`] and the app executes it against the
//! tab the action came from.

use super::dialogs::Dialog;
use super::state::{DiffKey, Selection};
use crate::git::ops::{Op, PullMode};

#[derive(Clone, Debug)]
pub enum UiAction {
    Select(Selection),
    /// Select the commit a ref points to and scroll to it.
    RevealRef(String),
    RevealCommit(String),
    /// Run operations in order (stop at the first failure).
    Run(Vec<Op>),
    Dialog(Dialog),
    /// Switch to a ref by full name (creates a tracking branch for remotes).
    CheckoutRef(String),
    ShowDiff(DiffKey, String),
    CloseDiff,
    Copy(String),
    LoadMore,
    Fetch,
    Pull(PullMode),
    Push,
    Refresh,
    OpenTerminal,
    /// Open a work-tree file (relative path) in the external editor.
    OpenFile(String),
    RevealFile(String),
    Commit,
    StartClone { url: String, dest: String, branch: String },
    StartInit { path: String, branch: String },
    CreateSample,
    OpenRepo(String),
    /// Reload the Workspace list's repository status.
    RefreshWorkspace,
    /// `git ls-remote --heads <remote>` for the Fetch-branch dialog.
    LoadRemoteHeads(String),
    RevealPath(String),
    TerminalAt(String),
    PickAndOpen,
}
