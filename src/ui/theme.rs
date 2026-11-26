//! Colours, fonts and icon helpers.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText};
use lucide_icons::Icon;

use crate::settings::ThemeChoice;

/// Lane colours (GitKraken dark theme values, see MECHANICS.md).
pub const LANE: [Color32; 10] = [
    Color32::from_rgb(0x15, 0xa0, 0xbf),
    Color32::from_rgb(0x06, 0x69, 0xf7),
    Color32::from_rgb(0x8e, 0x00, 0xc2),
    Color32::from_rgb(0xc5, 0x17, 0xb6),
    Color32::from_rgb(0xd9, 0x01, 0x71),
    Color32::from_rgb(0xcd, 0x01, 0x01),
    Color32::from_rgb(0xf2, 0x5d, 0x2e),
    Color32::from_rgb(0xf2, 0xca, 0x33),
    Color32::from_rgb(0x7b, 0xd9, 0x38),
    Color32::from_rgb(0x2e, 0xce, 0x9d),
];

pub fn lane_color(lane: u16) -> Color32 {
    LANE[lane as usize % LANE.len()]
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub app_bg: Color32,
    pub tabbar_bg: Color32,
    pub statusbar_bg: Color32,
    pub separator: Color32,
    pub toolbar_bg: Color32,
    pub panel_bg: Color32,
    pub panel_bg2: Color32,
    pub graph_bg: Color32,
    pub input_bg: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_strong: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub selection: Color32,
    pub hover: Color32,
    pub green: Color32,
    pub red: Color32,
    pub orange: Color32,
    pub yellow: Color32,
}

impl Palette {
    pub fn for_theme(t: ThemeChoice) -> Self {
        match t {
            ThemeChoice::Dark => Self {
                dark: true,
                app_bg: Color32::from_rgb(0x1c, 0x1e, 0x23),
                tabbar_bg: Color32::from_rgb(0x2b, 0x2d, 0x34),
                statusbar_bg: Color32::from_rgb(0x28, 0x2a, 0x31),
                separator: Color32::from_rgb(0x33, 0x35, 0x39),
                toolbar_bg: Color32::from_rgb(0x34, 0x37, 0x3e),
                panel_bg: Color32::from_rgb(0x24, 0x26, 0x2c),
                panel_bg2: Color32::from_rgb(0x2c, 0x2f, 0x36),
                graph_bg: Color32::from_rgb(0x1e, 0x20, 0x25),
                input_bg: Color32::from_rgb(0x17, 0x18, 0x1c),
                border: Color32::from_white_alpha(20),
                text: Color32::from_white_alpha(191),
                text_strong: Color32::WHITE,
                text_dim: Color32::from_white_alpha(153),
                text_faint: Color32::from_white_alpha(102),
                accent: Color32::from_rgb(0x4d, 0x88, 0xff),
                selection: Color32::from_rgb(0x2a, 0x4b, 0x8d),
                hover: Color32::from_white_alpha(12),
                green: Color32::from_rgb(0x5c, 0xb8, 0x5c),
                red: Color32::from_rgb(0xd9, 0x41, 0x3d),
                orange: Color32::from_rgb(0xde, 0x9b, 0x43),
                yellow: Color32::from_rgb(0xec, 0xb9, 0x1c),
            },
            ThemeChoice::Light => Self {
                dark: false,
                app_bg: Color32::from_rgb(0xf4, 0xf5, 0xf7),
                tabbar_bg: Color32::from_rgb(0xe2, 0xe4, 0xe8),
                statusbar_bg: Color32::from_rgb(0xe6, 0xe8, 0xeb),
                separator: Color32::from_black_alpha(25),
                toolbar_bg: Color32::from_rgb(0xeb, 0xed, 0xf0),
                panel_bg: Color32::from_rgb(0xee, 0xf0, 0xf3),
                panel_bg2: Color32::from_rgb(0xe3, 0xe6, 0xea),
                graph_bg: Color32::from_rgb(0xfa, 0xfa, 0xfb),
                input_bg: Color32::WHITE,
                border: Color32::from_black_alpha(30),
                text: Color32::from_black_alpha(200),
                text_strong: Color32::BLACK,
                text_dim: Color32::from_black_alpha(150),
                text_faint: Color32::from_black_alpha(100),
                accent: Color32::from_rgb(0x2f, 0x6f, 0xeb),
                selection: Color32::from_rgb(0xc6, 0xd8, 0xff),
                hover: Color32::from_black_alpha(10),
                green: Color32::from_rgb(0x2e, 0x8b, 0x3e),
                red: Color32::from_rgb(0xc8, 0x32, 0x2e),
                orange: Color32::from_rgb(0xc0, 0x7a, 0x20),
                yellow: Color32::from_rgb(0xb0, 0x88, 0x00),
            },
        }
    }
}

pub fn icon_family() -> FontFamily {
    FontFamily::Name("icons".into())
}

pub fn icon(i: Icon, size: f32) -> RichText {
    RichText::new(i.unicode().to_string()).family(icon_family()).size(size)
}

pub fn icon_str(i: Icon) -> String {
    i.unicode().to_string()
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, icon_family())
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("lucide".into(), std::sync::Arc::new(FontData::from_static(lucide_icons::LUCIDE_FONT_BYTES)));
    fonts.families.insert(icon_family(), vec!["lucide".into()]);
    // A clean system UI font when available; egui's bundled fonts otherwise.
    let candidates = [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
    ];
    for c in candidates {
        if let Ok(bytes) = std::fs::read(c) {
            fonts.font_data.insert("system-ui".into(), std::sync::Arc::new(FontData::from_owned(bytes)));
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.insert(0, "system-ui".into());
            }
            break;
        }
    }
    let monos = ["/System/Library/Fonts/SFNSMono.ttf", "/System/Library/Fonts/Menlo.ttc"];
    for c in monos {
        if let Ok(bytes) = std::fs::read(c) {
            fonts.font_data.insert("system-mono".into(), std::sync::Arc::new(FontData::from_owned(bytes)));
            if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
                list.insert(0, "system-mono".into());
            }
            break;
        }
    }
    // Icons as a last-resort fallback so stray glyphs never render as boxes.
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&fam) {
            list.push("lucide".into());
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply_style(ctx: &egui::Context, p: &Palette, zoom: f32) {
    let mut visuals = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.panel_fill = p.panel_bg;
    visuals.window_fill = p.panel_bg2;
    visuals.extreme_bg_color = p.input_bg;
    visuals.faint_bg_color = p.panel_bg2;
    visuals.selection.bg_fill = p.selection;
    visuals.selection.stroke = egui::Stroke::new(1.0, p.text_strong);
    visuals.hyperlink_color = p.accent;
    visuals.window_stroke = egui::Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, p.text);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, p.text);
    visuals.widgets.inactive.weak_bg_fill = p.panel_bg2;
    visuals.widgets.inactive.bg_fill = p.panel_bg2;
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, p.text_strong);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, p.text_strong);
    visuals.window_corner_radius = egui::CornerRadius::same(6);
    visuals.menu_corner_radius = egui::CornerRadius::same(5);
    ctx.set_visuals(visuals);
    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 3.0);
        style.spacing.interact_size.y = 22.0;
        style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(13.0));
        style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(13.0));
        style.text_styles.insert(egui::TextStyle::Small, FontId::proportional(11.0));
        style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(12.0));
        style.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(17.0));
    });
    ctx.set_zoom_factor(zoom.clamp(0.6, 2.0));
}

/// Stable colour for an author (initials avatar).
pub fn author_color(email: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in email.to_ascii_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    LANE[(h % LANE.len() as u32) as usize]
}

pub fn initials(name: &str) -> String {
    let mut out = String::new();
    for w in name.split_whitespace().take(2) {
        if let Some(c) = w.chars().next() {
            out.extend(c.to_uppercase());
        }
    }
    if out.is_empty() {
        out.push('?');
    }
    out
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Mix `c` toward `bg` (t = 0 -> c, 1 -> bg).
pub fn mix(c: Color32, bg: Color32, t: f32) -> Color32 {
    let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(l(c.r(), bg.r()), l(c.g(), bg.g()), l(c.b(), bg.b()))
}
