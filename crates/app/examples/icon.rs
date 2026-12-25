//! Draws the app's icon: `cargo run --example icon -- icon.png`.

const SIDE: usize = 1024;

/// How much of the pixel at `x`, `y` a box with round corners covers.
fn cover(x: f32, y: f32, [left, top, right, bottom]: [f32; 4], radius: f32) -> f32 {
    let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
    let dx = (x - cx).abs() - (right - left) / 2.0 + radius;
    let dy = (y - cy).abs() - (bottom - top) / 2.0 + radius;
    let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - outside).clamp(0.0, 1.0)
}

fn main() {
    let path = std::env::args().nth(1).expect("the path of the picture");
    // A storage map on the usual tile of a Mac icon.
    let cells = [
        ([232.0, 232.0, 548.0, 640.0], 1.0),
        ([232.0, 664.0, 548.0, 792.0], 0.72),
        ([572.0, 232.0, 792.0, 432.0], 0.85),
        ([572.0, 456.0, 670.0, 640.0], 0.55),
        ([694.0, 456.0, 792.0, 640.0], 0.4),
        ([572.0, 664.0, 792.0, 792.0], 0.3),
    ];
    let mut pixels = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let down = py / SIDE as f32;
            let mut color = [60.0 - 34.0 * down, 156.0 - 62.0 * down, 246.0 - 50.0 * down];
            for (cell, strength) in cells {
                let a = cover(px, py, cell, 26.0) * strength;
                for c in &mut color {
                    *c += (255.0 - *c) * a;
                }
            }
            let alpha = cover(px, py, [100.0, 100.0, 924.0, 924.0], 186.0);
            pixels.extend(color.map(|c| c as u8));
            pixels.push((alpha * 255.0) as u8);
        }
    }
    let file = std::fs::File::create(path).expect("a file to write to");
    let mut encoder = png::Encoder::new(file, SIDE as u32, SIDE as u32);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().expect("a header");
    writer.write_image_data(&pixels).expect("the pixels");
}
