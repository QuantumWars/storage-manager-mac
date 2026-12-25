//! History: what grew between scans, and every cleanup.

use std::path::Path;

use eframe::egui::{
    self, Align, Align2, CornerRadius, CursorIcon, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2,
    pos2, vec2,
};
use store::{Change, Cleanup, PastScan};

use super::chart::dot;
use super::disk::Family;
use super::paint::mix;
use super::theme::{self, Hue, Status, fixed, theme};
use super::treemap::layout;
use super::work::was_cleaned;
use super::{App, icons};
use crate::format::{change, clock, count, date, size};

/// What the page shows. It is read again after a scan or a cleanup.
pub struct Past {
    pub stale: bool,
    scans: Vec<PastScan>,
    /// The scan to compare the newest one with.
    against: Option<i64>,
    changes: Vec<Change>,
    cleanups: Vec<Cleanup>,
}

impl Default for Past {
    fn default() -> Self {
        Past {
            stale: true,
            scans: Vec::new(),
            against: None,
            changes: Vec::new(),
            cleanups: Vec::new(),
        }
    }
}

impl App {
    fn read_past(&mut self) {
        if !self.past.stale {
            return;
        }
        self.past.stale = false;
        let Some(store) = &self.store else { return };
        let read = || -> store::Result<(Vec<PastScan>, Vec<Cleanup>)> {
            Ok((store.scans()?, store.cleanups(100)?))
        };
        match read() {
            Ok((scans, cleanups)) => {
                self.past.scans = scans;
                self.past.cleanups = cleanups;
            }
            Err(e) => self.error = Some(format!("The history could not be read: {e}")),
        }
        let known = |id: &i64| self.past.scans.iter().skip(1).any(|s| s.id == *id);
        if !self.past.against.as_ref().is_some_and(known) {
            self.past.against = self.past.scans.get(1).map(|s| s.id);
        }
        self.past.changes = match (self.past.against, self.past.scans.first()) {
            (Some(before), Some(now)) => store.changes(before, now.id).unwrap_or_default(),
            _ => Vec::new(),
        };
    }

    pub fn history_page(&mut self, ui: &mut Ui) {
        self.read_past();
        theme::title(
            ui,
            "History",
            "What grew, what was cleaned, and how the free space moved",
        );
        let done = |c: &&Cleanup| c.result.as_deref().is_some_and(was_cleaned);
        let cleaned: Vec<&Cleanup> = self.past.cleanups.iter().filter(done).collect();
        let total: u64 = cleaned.iter().map(|c| c.bytes).sum();
        theme::split(ui, 0.3, |ui, i| {
            const HEIGHT: f32 = 214.0;
            if i == 0 {
                theme::card_h(ui, HEIGHT, |ui| {
                    let t = theme(ui);
                    theme::label_with_symbol(
                        ui,
                        "sparkles",
                        Family::Rebuilt.color(&t),
                        "Cleaned so far",
                    );
                    ui.add_space(6.0);
                    theme::figure(ui, &size(total), 38.0);
                    ui.label(theme::small(ui, count(cleaned.len(), "item", "items")));
                    ui.add_space(10.0);
                    cleaned_dots(ui, &cleaned, total);
                });
            } else {
                theme::card_h(ui, HEIGHT, |ui| {
                    let free = scan::volume::free_now().unwrap_or(0);
                    theme::section(ui, "Free space", "At every scan, and now");
                    free_chart(ui, &self.past.scans, free);
                });
            }
        });
        theme::card(ui, |ui| self.changes_list(ui));
        theme::card(ui, |ui| self.cleanups_list(ui));
    }

    fn changes_list(&mut self, ui: &mut Ui) {
        let t = theme(ui);
        let Some(now) = self.past.scans.first().cloned() else {
            theme::section(ui, "What changed on the disk", "There is no scan yet");
            return;
        };
        let when = |s: &PastScan| format!("{}, {}", date(s.at), clock(s.at));
        let Some(before) = self
            .past
            .scans
            .iter()
            .find(|s| Some(s.id) == self.past.against)
            .cloned()
        else {
            theme::section(
                ui,
                "What changed on the disk",
                "After the next scan you see here what grew",
            );
            return;
        };
        ui.horizontal(|ui| {
            ui.label(theme::strong("What changed on the disk").size(14.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("against")
                    .selected_text(when(&before))
                    .show_ui(ui, |ui| {
                        for s in self.past.scans.iter().skip(1) {
                            if ui.selectable_label(s.id == before.id, when(s)).clicked() {
                                self.past.against = Some(s.id);
                                self.past.stale = true;
                            }
                        }
                    });
                ui.label(RichText::new("Since").color(t.ink2));
            });
        });
        let free = now.free as i64 - before.free as i64;
        ui.horizontal(|ui| {
            for (name, color) in [("Shrank", t.accent()), ("Grew", t.hue(Hue::Orange))] {
                dot(ui, color);
                ui.label(theme::small(ui, name));
                ui.add_space(6.0);
            }
            ui.label(theme::small(
                ui,
                format!("Free space changed by {}", change(free)),
            ));
        });
        ui.add_space(6.0);
        if self.past.changes.is_empty() {
            ui.label(theme::small(ui, "No folder changed by 50 MB or more."));
        }
        let largest = self
            .past
            .changes
            .first()
            .map_or(1, |c| c.delta().unsigned_abs().max(1));
        let mut show = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        for c in self.past.changes.iter().take(40) {
            if change_row(ui, c, largest, &self.home) {
                show = Some(c.path.clone());
            }
        }
        if let Some(path) = show {
            self.show_in_map(&path);
        }
    }

    fn cleanups_list(&self, ui: &mut Ui) {
        theme::section(ui, "Cleanups", "");
        if self.past.cleanups.is_empty() {
            ui.label(theme::small(ui, "Nothing was cleaned yet."));
        }
        let t = theme(ui);
        for c in &self.past.cleanups {
            ui.horizontal(|ui| {
                ui.set_height(40.0);
                icons::art(
                    ui,
                    &c.title,
                    Path::new(&c.path),
                    30.0,
                    Family::Rebuilt.color(&t),
                );
                let result = c
                    .result
                    .as_deref()
                    .unwrap_or("Started, but the app stopped before the end");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    fixed(ui, 66.0, theme::strong(size(c.bytes)));
                    let good = c.result.as_deref().is_some_and(was_cleaned);
                    let state = if good { Status::Good } else { Status::Warning };
                    icons::symbol(ui, state.symbol(), 16.0, 12.5, state.color())
                        .on_hover_text(result);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add_space(3.0);
                            ui.add(egui::Label::new(theme::strong(&c.title)).truncate())
                                .on_hover_text(&c.path);
                            let text = format!("{}, {}. {result}", date(c.at), clock(c.at));
                            ui.add(egui::Label::new(theme::small(ui, text)).truncate());
                        });
                    });
                });
            });
        }
    }
}

/// A folder that changed. What shrank goes to the left of the middle, and what
/// grew to the right. Tells if it was clicked.
fn change_row(ui: &mut Ui, c: &Change, largest: u64, home: &Path) -> bool {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    if response.hovered() {
        ui.painter().rect_filled(
            rect.expand2(vec2(8.0, -1.0)),
            9,
            t.raised.gamma_multiply(0.6),
        );
    }
    let half = (rect.width() * 0.17).min(170.0);
    let middle = rect.left() + half + 74.0;
    let p = ui.painter();
    p.vline(
        middle,
        rect.y_range(),
        Stroke::new(1.0, mix(t.line, t.ink, 0.12)),
    );
    let grew = c.delta() > 0;
    let share = c.delta().unsigned_abs() as f32 / largest as f32;
    let length = (share * half * theme::appear(ui)).max(2.0);
    let (from, to) = if grew {
        (middle + 1.0, middle + 1.0 + length)
    } else {
        (middle - 1.0 - length, middle - 1.0)
    };
    let bar = Rect::from_x_y_ranges(from..=to, rect.center().y - 4.5..=rect.center().y + 4.5);
    let color = if grew { t.hue(Hue::Orange) } else { t.accent() };
    let end = 4;
    let round = if grew {
        CornerRadius {
            ne: end,
            se: end,
            ..CornerRadius::ZERO
        }
    } else {
        CornerRadius {
            nw: end,
            sw: end,
            ..CornerRadius::ZERO
        }
    };
    p.rect_filled(bar, round, color);
    let (at, align) = if grew {
        (pos2(to + 8.0, rect.center().y), Align2::LEFT_CENTER)
    } else {
        (pos2(from - 8.0, rect.center().y), Align2::RIGHT_CENTER)
    };
    p.text(at, align, change(c.delta()), theme::bold_font(12.0), t.ink);
    let icon = Rect::from_center_size(
        pos2(middle + half + 98.0, rect.center().y),
        Vec2::splat(20.0),
    );
    icons::paint_file(ui, &c.path, icon);
    let shown = c
        .path
        .strip_prefix(home)
        .unwrap_or(&c.path)
        .display()
        .to_string();
    let text = Rect::from_min_max(pos2(icon.right() + 8.0, rect.top() + 9.0), rect.max);
    theme::cut_text(ui, text, &shown, egui::FontId::proportional(13.0), t.ink);
    let hint = format!(
        "{} before, {} now. Click to show it in the map",
        size(c.before),
        size(c.after)
    );
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked()
}

/// Each cleaned item as a part of one bar, largest first.
fn cleaned_dots(ui: &mut Ui, cleaned: &[&Cleanup], total: u64) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let mut sizes: Vec<(&str, u64)> = cleaned
        .iter()
        .map(|c| (c.title.as_str(), c.bytes))
        .filter(|c| c.1 > 0)
        .collect();
    if sizes.is_empty() || total == 0 {
        return;
    }
    sizes.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    let bytes: Vec<u64> = sizes.iter().map(|s| s.1).collect();
    let color = Family::Rebuilt.color(&t);
    let mut over = None;
    for (i, cell) in layout(rect, &bytes).into_iter().enumerate() {
        let cell = cell.shrink(0.8);
        let lit = response.hover_pos().is_some_and(|at| cell.contains(at));
        if lit {
            over = Some(i);
        }
        let shade = mix(
            t.card,
            color,
            if lit {
                1.0
            } else {
                0.85 - 0.4 * i as f32 / bytes.len() as f32
            },
        );
        ui.painter()
            .rect_filled(cell, (cell.size().min_elem() / 5.0).min(4.0), shade);
    }
    if let Some(i) = over {
        response.on_hover_text_at_pointer(format!("{}, {}", sizes[i].0, size(sizes[i].1)));
    }
}

/// The free space at each scan. The axis starts at zero, so that heights compare.
fn free_chart(ui: &mut Ui, scans: &[PastScan], now: u64) {
    const SHOWN: usize = 14;
    let t = theme(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 146.0), Sense::hover());
    let mut bars: Vec<(String, String, u64)> = scans
        .iter()
        .take(SHOWN)
        .rev()
        .map(|s| {
            (
                date(s.at),
                format!("{}, {}", date(s.at), clock(s.at)),
                s.free,
            )
        })
        .collect();
    bars.push(("Now".into(), "Now".into(), now));
    let top = bars.iter().map(|b| b.2).max().unwrap_or(1).max(1) as f32;
    let plot = Rect::from_min_max(rect.min + vec2(0.0, 20.0), rect.max - vec2(0.0, 20.0));
    let step = (plot.width() / bars.len() as f32).min(110.0);
    let width = (step * 0.46).clamp(10.0, 34.0);
    let p = ui.painter();
    p.hline(plot.x_range(), plot.bottom(), Stroke::new(1.0, t.line));
    let mut before = String::new();
    let mut told = None;
    for (i, (day, when, free)) in bars.iter().enumerate() {
        let x = plot.left() + step * (i as f32 + 0.5);
        let height = *free as f32 / top * plot.height() * theme::appear(ui);
        let bar = Rect::from_x_y_ranges(
            x - width / 2.0..=x + width / 2.0,
            plot.bottom() - height..=plot.bottom(),
        );
        let last = i + 1 == bars.len();
        let room = Rect::from_x_y_ranges(x - step / 2.0..=x + step / 2.0, rect.y_range());
        let lit = response.hover_pos().is_some_and(|at| room.contains(at));
        let color = if last || lit {
            t.accent()
        } else {
            mix(t.card, t.accent(), 0.5)
        };
        p.rect_filled(
            bar,
            CornerRadius {
                nw: 4,
                ne: 4,
                ..CornerRadius::ZERO
            },
            color,
        );
        // A number on every bar only if there is room.
        if step > 62.0 || last || lit {
            let at = pos2(x, bar.top() - 10.0);
            p.text(
                at,
                Align2::CENTER_CENTER,
                size(*free),
                theme::bold_font(11.5),
                t.ink,
            );
        }
        if *day != before {
            p.text(
                pos2(x, plot.bottom() + 12.0),
                Align2::CENTER_CENTER,
                day,
                theme::small_font(),
                t.ink2,
            );
        }
        before.clone_from(day);
        if lit {
            told = Some(format!("{when}\n{} free", size(*free)));
        }
    }
    if let Some(text) = told {
        response.on_hover_text_at_pointer(text);
    }
}
