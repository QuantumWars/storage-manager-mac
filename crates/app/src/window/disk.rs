//! The disk as a picture: families of categories with a color each, and rings
//! that show the families, their categories and the largest folders.

use std::path::PathBuf;

use eframe::egui::{Color32, CursorIcon, Sense, Ui, Vec2};
use scan::Category;
use scan::ledger::{Ledger, Line};

use super::paint::{arc, mix, turn_of};
use super::theme::{self, Hue, Theme, theme};
use crate::format::size;

/// Few enough to tell their colors apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Yours,
    Code,
    Apps,
    Rebuilt,
    System,
    Hidden,
    Free,
}

impl Family {
    /// In the order around the ring, which keeps similar colors apart.
    pub const ALL: [Family; 7] = [
        Family::Yours,
        Family::Code,
        Family::Apps,
        Family::Rebuilt,
        Family::System,
        Family::Hidden,
        Family::Free,
    ];

    pub fn of(category: Category) -> Family {
        match category {
            Category::YourFiles | Category::Trash => Family::Yours,
            Category::Code | Category::DeveloperTools => Family::Code,
            Category::Apps | Category::AppData => Family::Apps,
            Category::Caches | Category::ProjectBuilds => Family::Rebuilt,
            Category::MacOs | Category::SystemFiles | Category::Swap => Family::System,
            Category::NotReadable => Family::Hidden,
            Category::Free => Family::Free,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Family::Yours => "Your files",
            Family::Code => "Code and tools",
            Family::Apps => "Apps and their data",
            Family::Rebuilt => "Caches and builds",
            Family::System => "macOS and system",
            Family::Hidden => "Not readable",
            Family::Free => "Free",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Family::Yours => "Documents, media, downloads",
            Family::Code => "Projects, toolchains, Homebrew",
            Family::Apps => "Installed apps and their Library",
            Family::Rebuilt => "Tools can make these again",
            Family::System => "macOS, logs, shared files, swap",
            Family::Hidden => "Closed folders and file records",
            Family::Free => "Not in use",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Family::Yours => "doc.fill",
            Family::Code => "chevron.left.forwardslash.chevron.right",
            Family::Apps => "square.grid.2x2.fill",
            Family::Rebuilt => "arrow.triangle.2.circlepath",
            Family::System => "gearshape.fill",
            Family::Hidden => "lock.fill",
            Family::Free => "circle.dashed",
        }
    }

    pub fn color(self, t: &Theme) -> Color32 {
        match self {
            Family::Yours => t.hue(Hue::Blue),
            Family::Code => t.hue(Hue::Orange),
            Family::Apps => t.hue(Hue::Aqua),
            Family::Rebuilt => t.hue(Hue::Yellow),
            Family::System => t.hue(Hue::Violet),
            Family::Hidden => mix(t.ink3, t.card, 0.3),
            Family::Free => t.track,
        }
    }

    fn lines(self, ledger: &Ledger) -> impl Iterator<Item = &Line> {
        ledger
            .lines
            .iter()
            .filter(move |l| Family::of(l.category) == self)
    }

    pub fn bytes(self, ledger: &Ledger) -> u64 {
        self.lines(ledger).map(|l| l.bytes).sum()
    }
}

pub fn symbol_of(category: Category) -> &'static str {
    match category {
        Category::YourFiles => "doc.fill",
        Category::Code => "chevron.left.forwardslash.chevron.right",
        Category::ProjectBuilds => "hammer.fill",
        Category::Apps => "square.grid.2x2.fill",
        Category::AppData => "archivebox.fill",
        Category::Caches => "arrow.triangle.2.circlepath",
        Category::DeveloperTools => "wrench.and.screwdriver.fill",
        Category::Trash => "trash.fill",
        Category::SystemFiles => "folder.fill.badge.gearshape",
        Category::MacOs => "apple.logo",
        Category::Swap => "arrow.left.arrow.right",
        Category::NotReadable => "lock.fill",
        Category::Free => "circle.dashed",
    }
}

/// What the pointer is on.
#[derive(Clone, Debug)]
pub struct Hit {
    pub family: Family,
    pub category: Option<Category>,
    pub path: Option<PathBuf>,
    name: String,
    bytes: u64,
}

struct Segment {
    hit: Hit,
    from: f32,
    to: f32,
    ring: usize,
    color: Color32,
}

/// From the inside: families, categories, folders. As shares of the radius.
const RINGS: [(f32, f32); 3] = [(0.56, 0.74), (0.755, 0.895), (0.91, 0.985)];

fn segments(t: &Theme, ledger: &Ledger) -> Vec<Segment> {
    let whole = ledger.size.max(1) as f32;
    let mut out = Vec::new();
    let mut at = 0.0;
    for family in Family::ALL {
        let color = family.color(t);
        let start = at;
        for (i, line) in family.lines(ledger).enumerate() {
            let (from, to) = (at, at + line.bytes as f32 / whole);
            at = to;
            if family == Family::Free {
                continue;
            }
            let hit = |path: Option<PathBuf>, name: String, bytes| Hit {
                family,
                category: Some(line.category),
                path,
                name,
                bytes,
            };
            let shade = mix(color, t.card, [0.22, 0.42, 0.56][i.min(2)]);
            let name = line.category.label().to_owned();
            out.push(Segment {
                hit: hit(None, name, line.bytes),
                from,
                to,
                ring: 1,
                color: shade,
            });
            if family == Family::Hidden || line.top.len() < 2 {
                continue;
            }
            let mut inner = from;
            for (k, (path, bytes)) in line.top.iter().enumerate() {
                let end = inner + *bytes as f32 / whole;
                let name = path
                    .file_name()
                    .map_or("Loose files".into(), |n| n.to_string_lossy().into_owned());
                let shade = mix(color, t.card, if k % 2 == 0 { 0.5 } else { 0.66 });
                let hit = hit(Some(path.clone()), name, *bytes);
                out.push(Segment {
                    hit,
                    from: inner,
                    to: end.min(to),
                    ring: 2,
                    color: shade,
                });
                inner = end;
            }
        }
        let hit = Hit {
            family,
            category: None,
            path: None,
            name: family.label().to_owned(),
            bytes: family.bytes(ledger),
        };
        out.push(Segment {
            hit,
            from: start,
            to: at,
            ring: 0,
            color,
        });
    }
    out
}

/// Draws the rings. Gives what the pointer is on, and if it was clicked.
pub fn sunburst(
    ui: &mut Ui,
    side: f32,
    ledger: &Ledger,
    lit: Option<Family>,
    free: u64,
) -> (Option<Hit>, bool) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let (center, radius) = (rect.center(), side / 2.0);
    let appear = theme::appear(ui);
    let segments = segments(&t, ledger);
    let on = response.hover_pos().and_then(|at| {
        let (turn, away) = turn_of(center, at);
        segments.iter().find(|s| {
            let (inner, outer) = RINGS[s.ring];
            (inner * radius..=outer * radius).contains(&away) && (s.from..s.to).contains(&turn)
        })
    });
    let p = ui.painter();
    for s in &segments {
        let (inner, outer) = RINGS[s.ring];
        let middle = (inner + outer) / 2.0 * radius;
        let gap = 1.4 / (std::f32::consts::TAU * middle);
        let (from, to) = (s.from * appear + gap / 2.0, s.to * appear - gap / 2.0);
        if to - from < gap * 0.35 {
            continue;
        }
        let quiet = match (on, lit) {
            (Some(on), _) => on.hit.family != s.hit.family,
            (None, Some(family)) => family != s.hit.family,
            _ => false,
        };
        let pointed = on.is_some_and(|on| std::ptr::eq(on, s));
        let color = match (pointed, quiet) {
            (true, _) => mix(
                s.color,
                if t.dark {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
                0.16,
            ),
            (_, true) => mix(s.color, t.card, 0.62),
            _ => s.color,
        };
        arc(
            p,
            center,
            middle,
            (outer - inner) * radius,
            (from, to),
            [color, color],
        );
    }
    let (name, bytes, under) = match (on, lit) {
        (Some(s), _) => (s.hit.name.clone(), s.hit.bytes, None),
        (None, Some(f)) => (f.label().to_owned(), f.bytes(ledger), None),
        // The rings show the scan. The disk may have changed since.
        _ => {
            let then = Family::Free.bytes(ledger);
            if free.abs_diff(then) > 1_000_000_000 {
                (
                    "Free at the scan".to_owned(),
                    then,
                    Some(format!("{} now", size(free))),
                )
            } else {
                (
                    "Free".to_owned(),
                    then,
                    Some(format!("of {}", size(ledger.size))),
                )
            }
        }
    };
    let share = format!(
        "{:.0}% of the disk",
        bytes as f64 / ledger.size.max(1) as f64 * 100.0
    );
    middle_text(
        ui,
        center,
        radius * 0.96,
        &name,
        &size(bytes),
        &under.unwrap_or(share),
    );
    let hit = on.map(|s| s.hit.clone());
    if hit
        .as_ref()
        .is_some_and(|h| h.path.is_some() || h.category.is_some())
    {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let clicked = response.clicked();
    (hit, clicked)
}

/// Three lines in the middle of a ring.
pub fn middle_text(
    ui: &Ui,
    center: eframe::egui::Pos2,
    width: f32,
    above: &str,
    figure: &str,
    under: &str,
) {
    let t = theme(ui);
    let line = |y: f32, text: &str| {
        let font = theme::small_font();
        let w = theme::text_width(ui, text, font.clone()).min(width);
        let cell = eframe::egui::Rect::from_center_size(
            center + eframe::egui::vec2(0.0, y),
            eframe::egui::vec2(w + 0.5, 15.0),
        );
        theme::cut_text(ui, cell, text, font, t.ink2);
    };
    let big = (width * 0.185).clamp(18.0, 32.0);
    line(-big * 0.95 - 2.0, above);
    theme::figure_at(ui, center, figure, big);
    line(big * 0.95 + 1.0, under);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_hold_every_category() {
        for c in Category::ALL {
            assert!(Family::ALL.contains(&Family::of(c)));
        }
        let line = |category, bytes| Line {
            category,
            bytes,
            top: Vec::new(),
        };
        let ledger = Ledger {
            size: 100,
            lines: vec![
                line(Category::Caches, 20),
                line(Category::ProjectBuilds, 10),
                line(Category::Free, 30),
                line(Category::Apps, 40),
            ],
        };
        assert_eq!(Family::Rebuilt.bytes(&ledger), 30);
        let all: u64 = Family::ALL.iter().map(|f| f.bytes(&ledger)).sum();
        assert_eq!(all, 100);
    }
}
