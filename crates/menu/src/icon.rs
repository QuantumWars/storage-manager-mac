//! The pictures in the menu bar: a sign for what it is, and a small graph.
//! They are black with alpha, which macOS paints in the color that the bar needs.

use shared::settings::Kind;

/// Pixels, two for each point.
pub const HEIGHT: u32 = 36;
const SIGN: u32 = 32;
const GRAPH: u32 = 60;
/// Values in a graph. Each is a bar.
pub const BARS: usize = 14;

pub struct Picture {
    pub pixels: Vec<u8>,
    pub width: u32,
}

/// What to draw next to the sign.
#[derive(Clone, Debug, PartialEq)]
pub enum Graph {
    None,
    /// From 0 to 1, the oldest first.
    Bars(Vec<f32>),
    /// Pairs that grow up and down from the middle.
    Mirror(Vec<[f32; 2]>),
}

type Box4 = [f32; 4];

/// How much of the pixel a box with round corners covers.
fn cover(x: f32, y: f32, [left, top, right, bottom]: Box4, radius: f32) -> f32 {
    let dx = (x - (left + right) / 2.0).abs() - (right - left) / 2.0 + radius;
    let dy = (y - (top + bottom) / 2.0).abs() - (bottom - top) / 2.0 + radius;
    let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - outside).clamp(0.0, 1.0)
}

/// Only the edge of a box, `thick` pixels wide.
fn frame(x: f32, y: f32, b: Box4, radius: f32, thick: f32) -> f32 {
    let inner = [b[0] + thick, b[1] + thick, b[2] - thick, b[3] - thick];
    cover(x, y, b, radius) * (1.0 - cover(x, y, inner, (radius - thick).max(0.5)))
}

/// A line with round ends.
fn line(x: f32, y: f32, [x1, y1, x2, y2]: Box4, thick: f32) -> f32 {
    let (dx, dy) = (x2 - x1, y2 - y1);
    let along = (((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let away = (x - x1 - along * dx).hypot(y - y1 - along * dy);
    (thick / 2.0 - away + 0.5).clamp(0.0, 1.0)
}

fn most(parts: impl IntoIterator<Item = f32>) -> f32 {
    parts.into_iter().fold(0.0, f32::max)
}

/// The sign of a kind in a square of 32 by 36 pixels. `level` fills some of them.
fn sign(kind: Kind, x: f32, y: f32, level: f32) -> f32 {
    let level = level.clamp(0.0, 1.0);
    match kind {
        Kind::Disk => {
            let fill = 6.0 + 20.0 * level;
            most([
                frame(x, y, [1.0, 8.0, 31.0, 28.0], 5.5, 2.6),
                cover(x, y, [6.0, 13.0, fill.max(8.0), 23.0], 1.5),
            ])
        }
        Kind::Processor => {
            let pins = [11.0, 16.0, 21.0].into_iter().flat_map(|at| {
                [
                    line(x, y, [at, 4.5, at, 7.5], 2.2),
                    line(x, y, [at, 28.5, at, 31.5], 2.2),
                    line(x, y, [2.5, at + 2.0, 5.5, at + 2.0], 2.2),
                    line(x, y, [26.5, at + 2.0, 29.5, at + 2.0], 2.2),
                ]
            });
            most(pins).max(most([
                frame(x, y, [6.0, 8.0, 26.0, 28.0], 4.5, 2.6),
                cover(x, y, [12.0, 14.0, 20.0, 22.0], 1.5),
            ]))
        }
        Kind::Graphics => most([
            frame(x, y, [1.5, 6.0, 30.5, 25.0], 4.5, 2.6),
            line(x, y, [11.0, 30.0, 21.0, 30.0], 2.6),
            line(x, y, [9.0, 19.5, 14.0, 12.5], 2.4),
            line(x, y, [16.5, 19.5, 21.5, 12.5], 2.4),
        ]),
        Kind::Memory => {
            let fill = 5.5 + 21.0 * level;
            let feet = [6.0, 11.0, 16.0, 21.0, 26.0].map(|at| line(x, y, [at, 26.5, at, 29.0], 2.2));
            most(feet).max(most([
                frame(x, y, [1.0, 8.0, 31.0, 25.0], 3.5, 2.6),
                cover(x, y, [5.5, 12.5, fill.max(7.5), 20.5], 1.0),
            ]))
        }
        Kind::Network => most([
            line(x, y, [10.5, 7.0, 10.5, 28.0], 2.8),
            line(x, y, [5.0, 22.5, 10.5, 28.5], 2.8),
            line(x, y, [16.0, 22.5, 10.5, 28.5], 2.8),
            line(x, y, [22.0, 8.0, 22.0, 29.0], 2.8),
            line(x, y, [16.5, 13.5, 22.0, 7.5], 2.8),
            line(x, y, [27.5, 13.5, 22.0, 7.5], 2.8),
        ]),
        Kind::DiskActivity => most([
            frame(x, y, [1.0, 17.0, 31.0, 30.0], 4.5, 2.6),
            line(x, y, [23.0, 23.5, 24.5, 23.5], 3.0),
            line(x, y, [11.0, 4.5, 11.0, 13.0], 2.6),
            line(x, y, [7.5, 9.8, 11.0, 13.2], 2.6),
            line(x, y, [14.5, 9.8, 11.0, 13.2], 2.6),
            line(x, y, [21.0, 5.0, 21.0, 13.0], 2.6),
            line(x, y, [17.5, 8.0, 21.0, 4.6], 2.6),
            line(x, y, [24.5, 8.0, 21.0, 4.6], 2.6),
        ]),
        Kind::Battery => {
            let fill = 5.0 + 18.0 * level;
            most([
                frame(x, y, [0.5, 10.0, 27.5, 26.0], 4.5, 2.4),
                cover(x, y, [29.0, 15.0, 31.0, 21.0], 1.0),
                cover(x, y, [4.5, 14.0, fill.max(6.5), 22.0], 1.2),
            ])
        }
        Kind::Heat => most([
            frame(x, y, [11.5, 3.0, 20.5, 26.0], 4.5, 2.4),
            cover(x, y, [9.0, 19.0, 23.0, 33.0], 7.0),
            line(x, y, [16.0, 25.0, 16.0, 20.0 - 11.0 * level], 3.0),
        ]),
    }
}

/// A bar for every value, with the newest at the right.
fn graph(graph: &Graph, x: f32, y: f32) -> f32 {
    const STEP: f32 = 4.0;
    const TOP: f32 = 5.0;
    const BOTTOM: f32 = 31.0;
    let count = match graph {
        Graph::None => return 0.0,
        Graph::Bars(v) => v.len(),
        Graph::Mirror(v) => v.len(),
    };
    let place = (x / STEP) as usize;
    let left = place as f32 * STEP;
    let Some(i) = (place + count).checked_sub(BARS).filter(|_| place < BARS) else {
        return 0.0;
    };
    // The line that the bars stand on, so that an idle graph is still seen.
    let tall = |share: f32, room: f32| (share.clamp(0.0, 1.0) * room).max(1.5);
    let bar = |top: f32, bottom: f32| cover(x, y, [left + 0.5, top, left + 3.5, bottom], 1.0);
    match graph {
        Graph::Bars(v) => bar(BOTTOM - tall(v[i], BOTTOM - TOP), BOTTOM),
        Graph::Mirror(v) => {
            let middle = (TOP + BOTTOM) / 2.0;
            let room = middle - TOP;
            bar(middle - 0.5 - tall(v[i][0], room), middle - 0.5)
                .max(bar(middle + 0.5, middle + 0.5 + tall(v[i][1], room)) * 0.55)
        }
        Graph::None => 0.0,
    }
}

pub fn picture(kind: Kind, level: f32, what: &Graph) -> Picture {
    const GAP: u32 = 6;
    let width = SIGN + if *what == Graph::None { 0 } else { GAP + GRAPH };
    let mut pixels = Vec::with_capacity((width * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let alpha = if x < SIGN {
                sign(kind, px, py, level)
            } else if x < SIGN + GAP {
                0.0
            } else {
                graph(what, px - (SIGN + GAP) as f32, py)
            };
            pixels.extend([0, 0, 0, (alpha * 255.0) as u8]);
        }
    }
    Picture { pixels, width }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(p: &Picture) -> u32 {
        p.pixels.iter().skip(3).step_by(4).map(|a| u32::from(*a)).sum()
    }

    #[test]
    fn every_kind_has_a_sign() {
        for kind in Kind::ALL {
            let p = picture(kind, 0.5, &Graph::None);
            assert_eq!(p.pixels.len(), (p.width * HEIGHT * 4) as usize);
            assert!(ink(&p) > 20_000, "{kind:?}");
        }
    }

    #[test]
    fn more_load_draws_more() {
        let of = |v: f32| ink(&picture(Kind::Processor, 0.0, &Graph::Bars(vec![v; BARS])));
        assert!(of(1.0) > of(0.5) && of(0.5) > of(0.0));
        // Few values stand at the right, and nothing breaks.
        picture(Kind::Network, 0.0, &Graph::Mirror(vec![[1.0, 0.5]; 3]));
        picture(Kind::Network, 0.0, &Graph::Mirror(Vec::new()));
    }
}
