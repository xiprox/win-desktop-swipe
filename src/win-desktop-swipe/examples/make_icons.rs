//! Renders icons/app.svg into the icons the app ships: app.ico (16 to 256px, PNG entries, the
//! program's icon and the window's) and tray.png (32px, the notification-area icon), plus
//! preview.png, every size side by side on dark and light backgrounds.
//! `cargo run -p win-desktop-swipe --example make_icons`

use std::path::Path;

use resvg::{tiny_skia, usvg};

const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

fn render(tree: &usvg::Tree, size: u32) -> tiny_skia::Pixmap {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("the size should be nonzero");
    let scale = size as f32 / tree.size().width();
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons");
    let svg = std::fs::read(dir.join("app.svg")).expect("icons/app.svg should exist");
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).expect("the SVG should parse");

    let pngs: Vec<Vec<u8>> = SIZES
        .iter()
        .map(|&s| render(&tree, s).encode_png().expect("PNG encoding should work"))
        .collect();

    // An ICO file: a 6-byte header, a 16-byte entry per image, then the PNGs.
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len() as u32;
    for (size, png) in SIZES.iter().zip(&pngs) {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        ico.extend_from_slice(&[dim, dim, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for png in &pngs {
        ico.extend_from_slice(png);
    }
    std::fs::write(dir.join("app.ico"), ico).expect("app.ico should be writable");
    let tray = SIZES.iter().position(|&s| s == 32).unwrap();
    std::fs::write(dir.join("tray.png"), &pngs[tray]).expect("tray.png should be writable");

    // The preview: each size at 1:1 on a dark strip and a light strip.
    let width: u32 = SIZES.iter().map(|s| s + 16).sum::<u32>() + 16;
    let height = 2 * (256 + 32);
    let mut preview = tiny_skia::Pixmap::new(width, height).unwrap();
    for (row, bg) in [(0u32, (32, 33, 36)), (1, (238, 238, 238))] {
        let rect = tiny_skia::Rect::from_xywh(0., (row * (256 + 32)) as f32, width as f32, 288.).unwrap();
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(bg.0, bg.1, bg.2, 255);
        preview.fill_rect(rect, &paint, tiny_skia::Transform::identity(), None);
        let mut x = 16;
        for &s in &SIZES {
            let icon = render(&tree, s);
            let y = row * (256 + 32) + 16 + (256 - s);
            preview.draw_pixmap(
                x as i32,
                y as i32,
                icon.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                tiny_skia::Transform::identity(),
                None,
            );
            x += s + 16;
        }
    }
    preview
        .save_png(dir.join("preview.png"))
        .expect("preview.png should be writable");
    println!("Wrote app.ico, tray.png, and preview.png to {}", dir.display());
}
