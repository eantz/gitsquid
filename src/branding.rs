//! Product name, identifier and logo in one place.

/// User-facing application name.
pub const APP_NAME: &str = "GitSquid";

/// Reverse-domain application identifier. No domain has been provided, so
/// this uses the `local.` prefix instead of claiming one; replace it with
/// your own reverse domain (e.g. `com.yourcompany.gitsquid`) before
/// distributing signed builds.
pub const APP_ID: &str = "local.gitsquid.GitSquid";

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The logo as supplied (`assets/gitsquid-logo.png`), used in the app.
pub const LOGO_PNG: &[u8] = include_bytes!("../assets/gitsquid-logo.png");

/// 256 px square icon generated from the logo (`examples/make_icons.rs`).
pub const ICON_256_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

/// Window / Dock icon (macOS uses it for the Dock when not run as a bundle).
pub fn window_icon() -> eframe::egui::IconData {
    match image::load_from_memory(ICON_256_PNG) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            eframe::egui::IconData { rgba: rgba.into_raw(), width, height }
        }
        Err(_) => eframe::egui::IconData::default(),
    }
}

/// Decoded logo for drawing inside the app (About dialog, Workspace header).
pub fn logo_image(max_side: u32) -> Option<eframe::egui::ColorImage> {
    let img = image::load_from_memory(LOGO_PNG).ok()?;
    let img = img.resize(max_side, max_side, image::imageops::FilterType::Lanczos3).to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(eframe::egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_decode_with_transparency() {
        let icon = window_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        // Corners are transparent (the logo has rounded corners).
        assert_eq!(icon.rgba[3], 0);
        let logo = logo_image(128).unwrap();
        assert!(logo.size[0] <= 128 && logo.size[1] <= 128);
    }
}

/// The logo as a GPU texture, created once and cached in egui's memory.
pub fn logo_texture(ctx: &eframe::egui::Context) -> Option<eframe::egui::TextureHandle> {
    let id = eframe::egui::Id::new("gitsquid-logo-texture");
    if let Some(t) = ctx.data(|d| d.get_temp::<eframe::egui::TextureHandle>(id)) {
        return Some(t);
    }
    let img = logo_image(256)?;
    let tex = ctx.load_texture("gitsquid-logo", img, eframe::egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}
