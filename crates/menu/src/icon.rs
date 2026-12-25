//! The menu bar icon: a disk that fills up.

pub const WIDTH: u32 = 44;
pub const HEIGHT: u32 = 36;

/// How much of the pixel a box with round corners covers.
fn cover(x: f32, y: f32, [left, top, right, bottom]: [f32; 4], radius: f32) -> f32 {
    let dx = (x - (left + right) / 2.0).abs() - (right - left) / 2.0 + radius;
    let dy = (y - (top + bottom) / 2.0).abs() - (bottom - top) / 2.0 + radius;
    let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - outside).clamp(0.0, 1.0)
}

/// Black with alpha, which macOS paints in the color that the menu bar needs.
pub fn pixels(used: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    let full = 8.0 + 28.0 * used.clamp(0.0, 1.0);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let edge = cover(x, y, [2.0, 7.0, 42.0, 29.0], 6.0)
                * (1.0 - cover(x, y, [5.0, 10.0, 39.0, 26.0], 3.5));
            let level = cover(x, y, [8.0, 13.0, full.max(10.0), 23.0], 1.5);
            out.extend([0, 0, 0, (edge.max(level) * 255.0) as u8]);
        }
    }
    out
}
