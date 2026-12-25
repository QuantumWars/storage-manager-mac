//! Shapes that the pages are drawn with: arcs, dials, soft areas and glows.
//! Angles are in turns, clockwise from the top.

use std::f32::consts::TAU;

use eframe::egui::epaint::{Mesh, PathShape, PathStroke, RectShape};
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

/// `t` from `a` to `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

pub fn on_circle(center: Pos2, radius: f32, turn: f32) -> Pos2 {
    let angle = (turn - 0.25) * TAU;
    center + vec2(angle.cos(), angle.sin()) * radius
}

/// The turn and the distance of a point, seen from the center.
pub fn turn_of(center: Pos2, at: Pos2) -> (f32, f32) {
    let away = at - center;
    ((away.angle() / TAU + 0.25).rem_euclid(1.0), away.length())
}

/// A band along a circle. The color runs from the first to the second.
pub fn arc(
    p: &Painter,
    center: Pos2,
    radius: f32,
    width: f32,
    (from, to): (f32, f32),
    colors: [Color32; 2],
) {
    if to - from <= 0.0 {
        return;
    }
    let steps = ((to - from) * TAU * radius / 2.5).ceil().clamp(2.0, 400.0) as usize;
    let points: Vec<Pos2> = (0..=steps)
        .map(|i| on_circle(center, radius, from + (to - from) * i as f32 / steps as f32))
        .collect();
    let stroke = if colors[0] == colors[1] {
        PathStroke::new(width, colors[0])
    } else {
        PathStroke::new_uv(width, move |_, at| {
            let along = (turn_of(center, at).0 - from).rem_euclid(1.0) / (to - from);
            // Just before the start is almost a full turn after it.
            let past_end = (1.0 / (to - from) - 1.0) / 2.0 + 1.0;
            mix(
                colors[0],
                colors[1],
                if along > past_end { 0.0 } else { along },
            )
        })
    };
    p.add(PathShape {
        points,
        closed: false,
        fill: Color32::TRANSPARENT,
        stroke,
    });
}

/// The same with round ends.
pub fn round_arc(
    p: &Painter,
    center: Pos2,
    radius: f32,
    width: f32,
    (from, to): (f32, f32),
    colors: [Color32; 2],
) {
    if to <= from {
        return;
    }
    // The ends stay within the band's length, so that a small share looks small.
    let cap = (width / 2.0 / (TAU * radius)).min((to - from) / 2.0);
    arc(p, center, radius, width, (from + cap, to - cap), colors);
    p.circle_filled(
        on_circle(center, radius, from + cap),
        width / 2.0,
        colors[0],
    );
    p.circle_filled(on_circle(center, radius, to - cap), width / 2.0, colors[1]);
}

/// A ring that is closed at a share of 1.
pub fn ring(
    p: &Painter,
    center: Pos2,
    radius: f32,
    width: f32,
    share: f32,
    color: Color32,
    track: Color32,
) {
    p.circle_stroke(center, radius, Stroke::new(width, track));
    let share = share.clamp(0.0, 1.0);
    if share > 0.995 {
        p.circle_stroke(center, radius, Stroke::new(width, color));
    } else if share > 0.0 {
        round_arc(
            p,
            center,
            radius,
            width,
            (0.0, share.max(0.012)),
            [mix(color, Color32::BLACK, 0.18), color],
        );
    }
}

/// A dial that is open at the bottom, for a figure without a natural end.
pub fn dial(
    p: &Painter,
    center: Pos2,
    radius: f32,
    width: f32,
    share: f32,
    color: Color32,
    track: Color32,
) {
    const OPEN: f32 = 0.14;
    let (from, all) = (-0.5 + OPEN, 1.0 - 2.0 * OPEN);
    round_arc(p, center, radius, width, (from, from + all), [track, track]);
    let share = share.clamp(0.0, 1.0);
    if share > 0.0 {
        round_arc(
            p,
            center,
            radius,
            width,
            (from, from + all * share.max(0.02)),
            [mix(color, Color32::BLACK, 0.18), color],
        );
    }
}

/// Light that seems to come from behind.
pub fn glow(p: &Painter, center: Pos2, size: Vec2, color: Color32, strength: f32) {
    let rect = Rect::from_center_size(center, size);
    let blur = size.min_elem() * 0.9;
    p.add(
        RectShape::filled(rect, size.min_elem() / 2.0, color.gamma_multiply(strength))
            .with_blur_width(blur),
    );
}

/// A line through all points that bends softly and never goes past them.
pub fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let slope = |i: usize| {
        let d = points[i + 1] - points[i];
        d.y / d.x.max(1e-3)
    };
    // Tangents that keep the line between its points (Fritsch and Carlson).
    let tangents: Vec<f32> = (0..n)
        .map(|i| match i {
            0 => slope(0),
            i if i == n - 1 => slope(n - 2),
            i => {
                let (a, b) = (slope(i - 1), slope(i));
                if a * b <= 0.0 {
                    0.0
                } else {
                    2.0 * a * b / (a + b)
                }
            }
        })
        .collect();
    let mut out = Vec::with_capacity(n * 4);
    for i in 0..n - 1 {
        let (a, b) = (points[i], points[i + 1]);
        let width = b.x - a.x;
        let steps = (width / 3.0).ceil().clamp(1.0, 16.0) as usize;
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * a.y
                + (t3 - 2.0 * t2 + t) * width * tangents[i]
                + (3.0 * t2 - 2.0 * t3) * b.y
                + (t3 - t2) * width * tangents[i + 1];
            out.push(pos2(a.x + width * t, y));
        }
    }
    out.push(points[n - 1]);
    out
}

/// The room between a line and its base, which fades out toward the base.
pub fn area(p: &Painter, line: &[Pos2], base: f32, far: f32, color: Color32, strength: f32) {
    if line.len() < 2 {
        return;
    }
    let mut mesh = Mesh::default();
    let room = (base - far).abs().max(1.0);
    for at in line {
        let height = (base - at.y).abs() / room;
        mesh.colored_vertex(*at, color.gamma_multiply(strength * (0.25 + 0.75 * height)));
        mesh.colored_vertex(pos2(at.x, base), color.gamma_multiply(strength * 0.04));
    }
    for i in 0..line.len() as u32 - 1 {
        let v = i * 2;
        mesh.add_triangle(v, v + 1, v + 2);
        mesh.add_triangle(v + 1, v + 3, v + 2);
    }
    p.add(Shape::mesh(mesh));
}

/// A line with a soft area below it, or above it if the base is above.
pub fn soft_line(p: &Painter, points: &[Pos2], base: f32, far: f32, color: Color32, width: f32) {
    let line = smooth(points);
    area(p, &line, base, far, color, 0.34);
    if line.len() > 1 {
        p.line(line, Stroke::new(width, color));
    }
}

/// A bar with round ends on a track.
pub fn capsule(p: &Painter, rect: Rect, share: f32, color: Color32, track: Color32) {
    let radius = rect.height() / 2.0;
    p.rect_filled(rect, radius, track);
    if share > 0.0 {
        let mut fill = rect;
        fill.set_width((rect.width() * share.min(1.0)).max(rect.height()));
        p.rect_filled(fill, radius, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_go_clockwise_from_the_top() {
        let c = pos2(50.0, 50.0);
        assert!((on_circle(c, 10.0, 0.0) - pos2(50.0, 40.0)).length() < 0.01);
        assert!((on_circle(c, 10.0, 0.25) - pos2(60.0, 50.0)).length() < 0.01);
        for turn in [0.0, 0.1, 0.3, 0.6, 0.95] {
            let (t, r) = turn_of(c, on_circle(c, 10.0, turn));
            assert!((t - turn).abs() < 1e-3 && (r - 10.0).abs() < 1e-3);
        }
    }

    #[test]
    fn a_soft_line_stays_between_its_points() {
        let ys = [10.0, 10.0, 90.0, 20.0, 20.0, 85.0];
        let points: Vec<Pos2> = ys
            .iter()
            .enumerate()
            .map(|(i, y)| pos2(i as f32 * 20.0, *y))
            .collect();
        let line = smooth(&points);
        assert!(line.iter().all(|p| (9.99..=90.01).contains(&p.y)));
        assert!(line.windows(2).all(|w| w[0].x < w[1].x));
        assert_eq!(line.last(), points.last());
    }
}
