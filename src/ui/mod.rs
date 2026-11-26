//! Desktop UI (egui). Rendering and interaction only: every Git action goes
//! through [`actions::UiAction`] and the app's dispatcher.

pub mod actions;
pub mod app;
pub mod detail;
pub mod dialogs;
pub mod graph_view;
pub mod home;
pub mod log_panel;
pub mod menus;
pub mod notify;
pub mod sidebar;
pub mod state;
pub mod theme;
