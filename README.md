# GitSquid — a desktop Git client


[![Watch the demo](https://i3.ytimg.com/vi/uBpxVNC-zfM/maxresdefault.jpg)](https://youtu.be/uBpxVNC-zfM)


A GitKraken-inspired Git client for macOS (Apple Silicon and Intel; Linux and
Windows build too) written in Rust with eframe/egui. It drives your installed
`git` binary for everything, shows a correct multi-lane commit graph, keeps one
tab per repository and logs every Git command it runs.

Original code, icons from the
open-source Lucide set, and the GitSquid logo in `assets/gitsquid-logo.png`
(the supplied artwork, unmodified); no GitKraken code, branding or artwork is
used.

## Build and run

Requirements: Rust 1.80+ (`rustup`), Git 2.31+ (Xcode command line tools or
Homebrew).

```sh
cargo build --release
./target/release/gitsquid                 # restores your open tabs
./target/release/gitsquid ~/code/my-repo  # open repositories directly
./target/release/gitsquid --screenshot shot.png   # render, save a PNG, exit
```

Debug builds: `cargo run`. Environment overrides: `GITSQUID_GIT` (git binary),
`GITSQUID_CONFIG_DIR` (settings folder); the old `LANES_*` names still work. With no repository open, the start screen offers
Open, Clone, New repository and a throw-away **sample repository** (branches,
merges, an octopus merge, tags, a local "origin", a stash and uncommitted work).

## Branding, identifier and settings migration

* Name and identifier live in `src/branding.rs` (`APP_NAME = "GitSquid"`,
  `APP_ID = "local.gitsquid.GitSquid"`). No domain was provided, so the
  identifier uses the `local.` prefix rather than claiming one; change it in
  `src/branding.rs` and `scripts/package-macos.sh` once you have a domain.
* Icons: `cargo run --example make_icons` centres the logo on a transparent
  square (it is 1645×1678; nothing is stretched or recoloured) and writes
  `assets/GitSquid.iconset` and `assets/icon-256.png`; `iconutil -c icns
  assets/GitSquid.iconset -o assets/GitSquid.icns` makes the bundle icon. The
  window/Dock icon and the in-app logo (Workspace header, Preferences → About)
  come from the same files.
* Settings moved from `~/Library/Application Support/Lanes` to
  `~/Library/Application Support/GitSquid` (Linux `~/.config/gitsquid`,
  Windows `%APPDATA%\GitSquid`). On first start GitSquid copies the old
  `settings.json` over (open tabs, recent repositories, panel sizes, theme,
  graph and log preferences) if it has no settings yet; the old file is left
  untouched and newer GitSquid settings are never overwritten.

## Package as a macOS app

```sh
scripts/package-macos.sh              # dist/GitSquid.app for this Mac
UNIVERSAL=1 scripts/package-macos.sh  # Apple Silicon + Intel in one binary
```

The script builds a release binary, writes `Info.plist` and ad-hoc signs the
bundle. To distribute to other Macs, sign with a Developer ID
(`codesign --deep --options runtime --sign "Developer ID Application: …"`)
and notarise (`xcrun notarytool submit … --wait`, then `xcrun stapler staple`).

## Tests

```sh
cargo test
```

All tests use temporary repositories under the system temp folder; they never
touch your own repositories and ignore your global Git config.

* `src/**` unit tests — parsers (log, refs, porcelain v2 status, name-status),
  redaction, op command lines, lane allocation cases.
* `tests/graph_real.rs` — real repositories: linear, two diverging branches,
  many feature branches + merges, fast-forward + deleted branch, octopus,
  detached HEAD + orphan branch, rebased history (sample repo), pagination
  continuity (pages of 7), refresh stability, and a 20 000-commit random DAG.
  Each compares the drawn edges with `git rev-list --parents --all`, checks
  every label against `git rev-parse`, and runs `graph::validate`
  (continuous, unambiguous lines).
* `tests/operations.rs` — stage/unstage/commit/amend with odd file names,
  first commit, discard, branch create/rename/delete (safe vs force), checkout
  protecting local changes, clone + fetch + pull (ff-only, rebase) + push to a
  local bare remote, non-fast-forward rejection, publish with upstream, delete
  remote branch, remotes add/update/remove, tags, merge with and without
  conflicts (abort, take theirs, conclude), rebase with conflicts (abort,
  resolve, continue), cherry-pick, revert, stash save/apply/pop/drop, soft /
  mixed / hard reset, error classification + logging, secrets never in the
  log, multiple repositories, worktree and bare repositories, history pages
  that know when more exists, gitignore filtering of watcher events.
  Also: single-branch fetch (only that tracking ref moves, nothing checked
  out or merged, custom refspec, missing branch fails), read-only stash
  inspection (staged / unstaged / untracked parts, original vs current-branch
  comparison).
* `tests/diffs.rs` — modified, untracked, empty new, binary, newly staged,
  deleted, renamed and spaced file names: each gives a meaningful diff and
  none is logged as failed; genuine errors still fail.
* `tests/identity.rs` — repository-local `user.email`: set in A only, B and a
  throwaway global config untouched, includes resolved, survives reopening,
  removing the override falls back to the inherited value.
* `tests/ui_state.rs` — graph rows and list rows share one index (WIP row
  included), labels land on their commits' rows, tabs keep separate state,
  and sideways wheel input reveals the aligned SHA header and cells.
* Unit tests also cover settings migration, icon decoding, notification
  read/unread counting.

Last run: 57 tests, all passing.

Manual checks: `cargo run --example make_wide_repo -- /tmp/wide 16` builds a
repository with 16 parallel branches; `GITSQUID_SHOT_GRAPH_SCROLL_X=10000
gitsquid --open /tmp/wide --screenshot shot.png` renders it scrolled fully
right (SHA column visible, rows aligned).

## Architecture

```
src/
  main.rs            entry point, --screenshot, askpass dispatch
  git/exec.rs        Git Execution Service: argv-only runner (no shell),
                     controlled env, live progress, redaction, error classes
  cmdlog.rs          shared command log (timestamp, repo, command, status,
                     exit code, duration, stdout, stderr, progress)
  redact.rs          removes credentials from URLs, tokens, key=value pairs
  git/repo.rs        Repository Service: open/validate, snapshot (refs,
                     status, stashes, remotes, worktrees, submodules, merge/
                     rebase state), paged history, commit details, diffs
  git/ops.rs         every mutating operation as an `Op` -> argument vectors
  git/parse.rs       parsers for git's machine-readable output
  graph.rs           Git Graph Engine: lane allocation, edges, validation
  askpass.rs         Authentication Service: system credential/host-key prompts
  watcher.rs         file-system watching (refs, index, work tree)
  settings.rs        persisted non-sensitive state (tabs, widths, prefs)
  sample.rs          sample/fixture repository builder
  ui/                egui interface
    app.rs (+ app/)  tabs, toolbar, status bar, dispatch, background messages
    state.rs         per-tab state, messages, worker
    graph_view.rs    virtualised graph + columns (shared row coordinates)
    sidebar.rs       branches / remotes / tags / stashes / worktrees
    detail.rs        commit details, staging area, diff viewer
    log_panel.rs     command log panel
    dialogs.rs       confirmations and forms
    menus.rs         context menus
```

Data flow: panels never run Git. They emit `UiAction`s; the app turns them
into `Op`s and runs them on a background thread for the tab that emitted
them, holding that repository's write lock (one write at a time per
repository, reads run concurrently). When an operation finishes, the app
reloads refs, status and history from Git before updating the UI.

## Authentication

* SSH: plain `ssh` with your agent, keys, `~/.ssh/config` and `known_hosts`.
  The app never imports keys and never disables host-key checking. If ssh asks
  for a passphrase or to trust a new host, a macOS dialog shows ssh's exact
  question (including the fingerprint).
* HTTPS: your Git credential helper (e.g. `osxkeychain`, Git Credential
  Manager, `gh auth git-credential`). If the helper has nothing, git asks
  through a system dialog and hands the answer back to your helper; GitSquid
  stores nothing.
* Prompts are wired with `GIT_ASKPASS`/`SSH_ASKPASS` pointing at the GitSquid
  executable itself; `GIT_TERMINAL_PROMPT=0` makes sure nothing hangs.
* Credentials are removed from every logged command and output.

## Feature checklist

- [x] Workspace tab (pinned, like GitKraken's Launchpad tab): every recent
      repository with branch, changes, ahead/behind, last commit and age;
      filter tabs (All / Changed / Ahead / Behind / Missing), search, sort,
      Open / Show in Finder / Terminal / Remove menu, Clone / New / Sample
- [x] Multiple repository tabs, restored on restart (with active tab, panel
      sizes, column widths, theme, log preferences)
- [x] Open (native folder picker), clone (HTTPS/SSH, branch, progress), init,
      recent list, sample repository; worktrees, bare repos, submodules listed
- [x] Toolbar: Fetch, Pull (+ff-only/rebase), Push (publish when no upstream),
      Branch, Stash, Pop, Refresh, Terminal, Repository settings, tooltips,
      disabled states; panel toggles; commit search
- [x] Sidebar: working directory, LOCAL (ahead/behind), REMOTE per remote,
      TAGS, STASHES, WORKTREES, SUBMODULES, filter, context menus
- [x] Commit graph: multi-lane DAG with curves, merges, octopus merges,
      orphan branches, detached HEAD, WIP node, branch/remote/tag badges
      (local+remote merged with laptop/cloud icons), HEAD marker, hover,
      selection, virtualised rows, paged history with continuous lines,
      horizontal history scrolling, resizable/hideable columns
- [x] Commit context menu: create branch, checkout (detached), cherry-pick,
      revert, merge, rebase onto, reset soft/mixed/hard (with warnings),
      create tag, copy SHA/message
- [x] Branch label menus: checkout, merge, rebase, pull, push/publish, set /
      unset upstream, rename, delete (safe/force, optionally remote), create
      tag; remote branch: checkout tracking branch, delete on remote; tags:
      checkout, push, delete local/remote
- [x] Detail panel: SHA, message, author/committer + dates, parents (click to
      jump), refs, changed files, per-file diff
- [x] Staging: unstaged / staged / conflicted lists, stage/unstage file or
      all, discard with confirmation, diffs (incl. untracked), commit, amend
      with confirmation
- [x] Merge/rebase/cherry-pick/revert in-progress banner: continue / skip /
      abort, conflict list, mark resolved, take ours/theirs, open in editor
- [x] Remotes: list, add, remove, change URL; push rejected → pull or force
      push with lease (explicit opt-in)
- [x] Command log: every git command with time, repo, command, status, exit
      code, duration, stdout/stderr, live progress, expand, copy command /
      output, clear, filter by repo / status / text, auto-scroll; status bar
      keeps the last command and a failure badge visible when collapsed
- [x] File-system watching + refresh on change; keyboard shortcuts (see
      MECHANICS.md); dark and light themes; zoom
- [x] Fetch: main button fetches all remotes; its ▾ menu fetches one remote,
      the current branch's upstream, or a single chosen branch (known branches
      or the server's list via `git ls-remote --heads`); remote branches have
      "Fetch this branch", local branches "Fetch upstream". Runs
      `git fetch <remote> refs/heads/<branch>` — never checks out or merges.
- [x] Icons: Fetch `cloud-download`, Pull `arrow-down-to-line`, Push
      `arrow-up-from-line`, Refresh `refresh-cw`, each with a tooltip
- [x] Scroll the entire history with the bottom scrollbar, a sideways trackpad
      swipe or Shift + wheel. The header and all columns move together. Each
      repository keeps its scroll position.
- [x] Workspace stays pinned. Scroll repository tabs with the trackpad or
      arrows, cycle through them with Ctrl + Page Up/Down, or choose a
      repository from the tab list. Drag tabs to reorder,
      or use Command/Ctrl + Alt + Left/Right to move the active tab. GitSquid
      restores the order on restart.
- [x] Diffs: status checked first; untracked files shown whole via
      `git diff --no-index -- /dev/null <file>` whose exit code 1 is logged
      as "✓ Diff generated — new file (exit code 1)"; labels for new, empty,
      binary, deleted and renamed files; other exit codes are still failures
- [x] Repository settings: wide, horizontally scrolling remote URL fields;
      Git Identity section with effective `user.name` / `user.email`, where
      each comes from (local / global / included file), local override
      save and remove (`git config --local …`, never global)
- [x] Stash inspection: click a stash for its message, branch, time, base
      commit and files (staged, unstaged, untracked), each with a diff in two
      modes: "Stash Changes (Original)" and "Compare Against Current Branch";
      Apply / Pop / Drop stay explicit buttons
- [x] Notifications: bell list of operation results (type, text, time,
      repository, operation) with "Show log entry" for Git errors; the badge
      counts unread entries and clears when the list is opened
- [x] `--screenshot` option for automated checks (uses the OpenGL renderer so
      it still draws when the window is covered; shows the Workspace tab with
      generated sample repositories, command log collapsed)

## Known limitations

* Stashes appear in the sidebar and detail panel, not as nodes in the graph.
* No built-in three-way merge editor yet: conflicts are resolved in your
  editor (Preferences → editor command) or with take-ours/theirs.
* No interactive rebase, partial (hunk/line) staging, blame, file history,
  undo/redo, avatars from the internet, or pull-request / issue features.
* Credential prompts use macOS dialogs (`osascript`); on Linux `zenity` is
  needed, otherwise authentication must come from an agent / helper.
* Merge commit details list changes against the first parent only.
* The GRAPH column keeps its width when you switch repositories (to avoid
  layout jumps); double-click its edge to fit the current repository's lanes.
* Notifications are kept for the session only (not saved between launches).
* GitKraken itself was studied from its files only (not run); some panel
  shades are estimates.
