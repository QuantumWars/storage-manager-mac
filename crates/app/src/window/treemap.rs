//! Places rectangles whose areas are in proportion to sizes, as square as
//! possible (Bruls, Huizing and van Wijk, "Squarified Treemaps").

use eframe::egui::{Rect, pos2, vec2};

/// The worst ratio of sides in a row of `sum` with these extremes.
fn worst(side: f32, sum: f32, min: f32, max: f32) -> f32 {
    let (s2, side2) = (sum * sum, side * side);
    (side2 * max / s2).max(s2 / (side2 * min))
}

/// One rectangle for each size. `sizes` must fall and be positive.
pub fn layout(area: Rect, sizes: &[u64]) -> Vec<Rect> {
    let total: f64 = sizes.iter().map(|s| *s as f64).sum();
    let scale = f64::from(area.width() * area.height()) / total.max(1.0);
    let areas: Vec<f32> = sizes.iter().map(|s| (*s as f64 * scale) as f32).collect();
    let mut rest = area;
    let mut out = Vec::with_capacity(sizes.len());
    let mut start = 0;
    while start < areas.len() {
        let side = rest.width().min(rest.height()).max(0.001);
        let mut end = start + 1;
        let mut sum = areas[start];
        while end < areas.len() {
            let next = sum + areas[end];
            if worst(side, next, areas[end], areas[start])
                > worst(side, sum, areas[end - 1], areas[start])
            {
                break;
            }
            sum = next;
            end += 1;
        }
        let depth = sum / side;
        let mut at = 0.0;
        for area in &areas[start..end] {
            let length = area / depth.max(0.0001);
            out.push(if rest.width() >= rest.height() {
                Rect::from_min_size(pos2(rest.left(), rest.top() + at), vec2(depth, length))
            } else {
                Rect::from_min_size(pos2(rest.left() + at, rest.top()), vec2(length, depth))
            });
            at += length;
        }
        if rest.width() >= rest.height() {
            rest.min.x = (rest.min.x + depth).min(rest.max.x);
        } else {
            rest.min.y = (rest.min.y + depth).min(rest.max.y);
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_match_and_nothing_overlaps() {
        let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(600.0, 400.0));
        let sizes = [6_000, 6_000, 4_000, 3_000, 2_000, 2_000, 1_000, 5, 1];
        let rects = layout(area, &sizes);
        assert_eq!(rects.len(), sizes.len());
        let total: u64 = sizes.iter().sum();
        for (r, s) in rects.iter().zip(sizes) {
            let want = 240_000.0 * s as f32 / total as f32;
            assert!((r.area() - want).abs() < want * 0.02 + 1.0, "{r:?} {s}");
            assert!(area.expand(0.5).contains_rect(*r));
        }
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                let both = a.intersect(*b);
                assert!(both.width() < 0.1 || both.height() < 0.1, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn nothing_gives_nothing() {
        assert!(layout(Rect::from_min_size(pos2(0.0, 0.0), vec2(9.0, 9.0)), &[]).is_empty());
    }
}
