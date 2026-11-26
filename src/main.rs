//! GitSquid desktop entry point.
//!
//! Usage:
//!   lanes [REPO_PATH...]            open repositories (otherwise restore tabs)
//!   lanes --screenshot <file.png>   render ~120 frames, save the window, exit

use std::path::PathBuf;

use eframe::egui;
use gitsquid::ui::app::{GitSquidApp, StartOptions};

fn main() -> eframe::Result<()> {
    // git / ssh call us back for credentials (GIT_ASKPASS / SSH_ASKPASS).
    if gitsquid::askpass::is_askpass_invocation() {
        std::process::exit(gitsquid::askpass::run());
    }

    let mut screenshot: Option<PathBuf> = None;
    let mut open: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            "--open" => open.extend(args.next().map(PathBuf::from)),
            "-h" | "--help" => {
                println!("gitsquid [REPO_PATH...] [--screenshot FILE.png]");
                return Ok(());
            }
            other if !other.starts_with('-') => open.push(PathBuf::from(other)),
            _ => {}
        }
    }
    let shot_mode = screenshot.is_some();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(gitsquid::branding::APP_NAME)
        .with_app_id(gitsquid::branding::APP_ID)
        .with_icon(std::sync::Arc::new(gitsquid::branding::window_icon()))
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([900.0, 560.0]);
    if shot_mode {
        // Never steal focus from what the person is doing.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    if shot_mode {
        #[cfg(target_os = "macos")]
        {
            options.event_loop_builder = Some(Box::new(|builder| {
                use winit::platform::macos::EventLoopBuilderExtMacOS;
                builder.with_activate_ignoring_other_apps(false);
            }));
        }
        options.run_and_return = true;
        // Behind other windows (or with the display idle) Metal hands out no
        // drawable and every wgpu frame waits ~1 s, so the picture never
        // comes. OpenGL keeps drawing there, so --screenshot uses it.
        options.renderer = eframe::Renderer::Glow;
        options.glow_options.vsync = false;
        options.wgpu_options.surface.present_mode = eframe::egui_wgpu::wgpu::PresentMode::AutoNoVsync;
    }

    eframe::run_native("GitSquid", options, Box::new(move |cc| Ok(Box::new(GitSquidApp::new(cc, StartOptions { screenshot, open })))))
}
