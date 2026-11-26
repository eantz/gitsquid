//! GitSquid: a desktop Git client.
//!
//! Layers:
//! * [`git::exec`]   - Git Execution Service (argv-only runner, log, redaction)
//! * [`git::repo`]   - Repository Service (open, validate, read state/history)
//! * [`git::ops`]    - mutating operations expressed as argument vectors
//! * [`graph`]       - Git Graph Engine (lane allocation, edges)
//! * [`askpass`]     - Authentication Service (system credential prompts)
//! * [`settings`]    - persisted, non-sensitive application state
//! * [`watcher`]     - file-system change detection
//! * [`ui`]          - the egui desktop interface

pub mod askpass;
pub mod branding;
pub mod cmdlog;
pub mod git;
pub mod graph;
pub mod redact;
pub mod sample;
pub mod settings;
pub mod ui;
pub mod watcher;
