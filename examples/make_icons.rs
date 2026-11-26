//! Generates the platform icons from `assets/gitsquid-logo.png`.
//!
//! The logo is centred on a transparent square canvas (it isn't square:
//! the artwork is never stretched or recoloured), then resized to every size
//! a macOS `.iconset` needs, plus `assets/icon-256.png` for the window icon.
//!
//! Run: `cargo run --example make_icons` then
//! `iconutil -c icns assets/GitSquid.iconset -o assets/GitSquid.icns`.

use image::{imageops, ImageBuffer, Rgba, RgbaImage};

fn main() {
    let src = image::open("assets/gitsquid-logo.png").expect("assets/gitsquid-logo.png").to_rgba8();
    let side = src.width().max(src.height());
    let mut square: RgbaImage = ImageBuffer::from_pixel(side, side, Rgba([0, 0, 0, 0]));
    let x = (side - src.width()) / 2;
    let y = (side - src.height()) / 2;
    imageops::overlay(&mut square, &src, x as i64, y as i64);

    let set = std::path::Path::new("assets/GitSquid.iconset");
    std::fs::create_dir_all(set).unwrap();
    for (size, name) in [
        (16, "icon_16x16.png"),
        (32, "icon_16x16@2x.png"),
        (32, "icon_32x32.png"),
        (64, "icon_32x32@2x.png"),
        (128, "icon_128x128.png"),
        (256, "icon_128x128@2x.png"),
        (256, "icon_256x256.png"),
        (512, "icon_256x256@2x.png"),
        (512, "icon_512x512.png"),
        (1024, "icon_512x512@2x.png"),
    ] {
        let img = imageops::resize(&square, size, size, imageops::FilterType::Lanczos3);
        img.save(set.join(name)).unwrap();
    }
    imageops::resize(&square, 256, 256, imageops::FilterType::Lanczos3).save("assets/icon-256.png").unwrap();
    println!("wrote {} and assets/icon-256.png", set.display());
}
