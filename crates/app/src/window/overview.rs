//! Where the space went: the disk as rings, what to do about it, and a list that
//! adds up to the whole.

use eframe::egui::{self, Align, CursorIcon, Layout, Rect, RichText, Sense, Ui, UiBuilder, vec2};
use scan::Category;

use super::disk::{self, Family};
use super::paint::{capsule, mix, ring};
use super::theme::{self, Hue, Status, fixed, theme};
use super::{App, Page, icons};
use crate::data::Data;
use crate::format::{count, size};
use crate::paths;

impl App {
    pub fn overview_page(&mut self, ui: &mut Ui, data: &Data) {
        let under = format!("Where the {} of this Mac went", size(data.ledger.size));
        theme::title(ui, "Overview", &under);
        self.overview_notices(ui, data);
        let free = scan::volume::free_now().unwrap_or(data.ledger.bytes(Category::Free));

        theme::card(ui, |ui| self.rings_and_families(ui, data, free));

        // What can go without a thought, and all that can go.
        let frees: Option<(u64, u64)> = self.plan.as_ref().map(|plan| {
            let left = |i: &&clean::Item| !self.gone.contains(&i.target.path);
            let sum = |safe: bool| {
                plan.items
                    .iter()
                    .filter(left)
                    .filter(|i| i.suggested || !safe)
                    .map(|i| i.frees)
                    .sum()
            };
            (sum(true), sum(false))
        });
        let mut go = None;
        theme::columns(ui, 3, |ui, i| {
            const HEIGHT: f32 = 142.0;
            let page = [Page::Cleanup, Page::Memory, Page::Activity][i];
            let clicked = theme::card_link(ui, page.label(), HEIGHT, |ui| match i {
                0 => safe_to_clean(ui, frees, free, data.ledger.size),
                1 => self.memory_glance(ui),
                _ => self.ssd_glance(ui),
            });
            if clicked {
                go = Some(page);
            }
        });
        if let Some(page) = go {
            self.page = page;
        }

        theme::card(ui, |ui| {
            theme::section(
                ui,
                "Everything on the disk",
                "It adds up to the whole. Click a line for its largest folders",
            );
            self.ledger_list(ui, data);
        });

        let purgeable = match data.saved.purgeable {
            0..100_000_000 => String::new(),
            bytes => format!(
                " macOS could free {} more by itself when it needs to.",
                size(bytes)
            ),
        };
        let snapshots = match data.saved.snapshots.len() {
            0 => "There are no local snapshots.".to_string(),
            n => format!(
                "{n} local snapshots may still hold deleted files. macOS removes them within a \
                 day, or you can delete them in Disk Utility."
            ),
        };
        ui.label(theme::small(ui, format!("{snapshots}{purgeable}")));
    }

    fn overview_notices(&mut self, ui: &mut Ui, data: &Data) {
        self.scan_card(ui);
        if !self.full_access {
            let hidden = data.saved.scan.tree.sizes.unreadable;
            let text = format!(
                "macOS keeps {hidden} folders closed to this app. Turn on Full Disk Access to see \
                 them, then open the app again."
            );
            if theme::notice(ui, Status::Warning, &text, Some("Open Settings")) {
                paths::open_full_disk_access_settings();
            }
        }
        if !self.gone.is_empty() && self.scanning.is_none() {
            let items = count(self.gone.len(), "item was", "items were");
            let text = format!("{items} cleaned since this scan, which still counts them.");
            if theme::notice(ui, Status::Good, &text, Some("Scan again")) {
                self.start_scan();
            }
        }
    }

    fn rings_and_families(&mut self, ui: &mut Ui, data: &Data, free: u64) {
        const SIDE: f32 = 312.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(4.0);
            let (hit, clicked) = disk::sunburst(ui, SIDE, &data.ledger, self.lit, free);
            ui.add_space(30.0);
            let on = hit.as_ref().map(|h| h.family);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
                self.lit = None;
                ui.add_space(3.0);
                for family in Family::ALL {
                    if family_row(ui, family, data, on == Some(family)) {
                        self.lit = Some(family);
                    }
                }
            });
            let Some(hit) = hit.filter(|_| clicked) else {
                return;
            };
            match (hit.path, hit.category) {
                (Some(path), _) => self.show_in_map(&path),
                (None, Some(category)) => self.open_category = Some(category),
                _ => self.page = Page::Map,
            }
        });
    }

    fn memory_glance(&self, ui: &mut Ui) {
        let t = theme(ui);
        let color = t.hue(Hue::Aqua);
        let live = self.feed.live();
        let used = live.past.back().map_or(0.0, |p| p.memory);
        theme::label_with_symbol(ui, "memorychip.fill", color, "Memory");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            small_ring(ui, used as f32, color, &format!("{:.0}%", used * 100.0));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(9.0);
                if let Some(s) = &live.system {
                    ui.label(theme::display(s.pressure.label(), 18.0));
                    ui.label(theme::small(
                        ui,
                        format!("{}% available", s.available_percent),
                    ));
                }
            });
        });
    }

    fn ssd_glance(&self, ui: &mut Ui) {
        let t = theme(ui);
        let color = t.hue(Hue::Yellow);
        let health = self.feed.live().health;
        theme::label_with_symbol(ui, "internaldrive.fill", color, "Health of the SSD");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let left = health.map_or(0.0, |h| 1.0 - f32::from(h.used_percent) / 100.0);
            let text = health.map_or("…".into(), |_| format!("{:.0}%", left * 100.0));
            small_ring(ui, left, color, &text);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(9.0);
                if let Some(h) = health {
                    ui.label(theme::display("Life left", 18.0));
                    ui.label(theme::small(
                        ui,
                        format!("{} written, {} °C", size(h.written), h.celsius),
                    ));
                }
            });
        });
    }

    fn ledger_list(&mut self, ui: &mut Ui, data: &Data) {
        let t = theme(ui);
        let used = data
            .ledger
            .lines
            .iter()
            .filter(|l| l.category != Category::Free);
        let largest = used.map(|l| l.bytes).max().unwrap_or(1);
        ui.spacing_mut().item_spacing.y = 0.0;
        for line in data.ledger.lines.iter().filter(|l| l.bytes > 1_000_000) {
            let open = self.open_category == Some(line.category);
            let has_more = line.top.len() > 1;
            let sense = if has_more {
                Sense::click()
            } else {
                Sense::hover()
            };
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), sense);
            if response.hovered() && has_more {
                ui.painter().rect_filled(
                    rect.expand2(vec2(8.0, -1.0)),
                    10,
                    t.raised.gamma_multiply(0.6),
                );
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() {
                self.open_category = (!open).then_some(line.category);
            }
            let color = Family::of(line.category).color(&t);
            let row = UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center));
            let mut row = ui.new_child(row);
            row.spacing_mut().item_spacing.x = 12.0;
            let ink = if line.category == Category::Free {
                t.ink3
            } else {
                color
            };
            theme::chip(&mut row, disk::symbol_of(line.category), ink, 30.0);
            let name =
                Rect::from_min_size(row.cursor().min, vec2(rect.width() * 0.42, rect.height()));
            theme::cut_text(
                ui,
                name.translate(vec2(0.0, 6.0)),
                line.category.label(),
                theme::bold_font(13.0),
                t.ink,
            );
            theme::cut_text(
                ui,
                name.translate(vec2(0.0, 23.0)),
                line.category.explain(),
                theme::small_font(),
                t.ink2,
            );
            row.add_space(name.width());
            let share = line.bytes as f64 / data.ledger.size as f64;
            row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if has_more {
                    let symbol = if open {
                        "chevron.down"
                    } else {
                        "chevron.right"
                    };
                    icons::symbol(ui, symbol, 12.0, 10.0, t.ink3);
                } else {
                    ui.add_space(12.0 + ui.spacing().item_spacing.x);
                }
                fixed(
                    ui,
                    34.0,
                    RichText::new(format!("{:.0}%", share * 100.0)).color(t.ink2),
                );
                fixed(ui, 66.0, theme::strong(size(line.bytes)));
                let part = line.bytes as f32 / largest as f32;
                let color = if line.category == Category::Free {
                    mix(t.track, t.ink, 0.18)
                } else {
                    color
                };
                theme::bar(ui, ui.available_width(), part, color);
            });
            if open {
                self.ledger_folders(ui, line);
            }
        }
    }

    fn ledger_folders(&mut self, ui: &mut Ui, line: &scan::ledger::Line) {
        ui.add_space(2.0);
        for (path, bytes) in line.top.iter().filter(|t| t.1 > 10_000_000) {
            ui.horizontal(|ui| {
                ui.set_height(28.0);
                ui.add_space(42.0);
                icons::file(ui, path, 20.0);
                fixed(ui, 60.0, theme::strong(size(*bytes)));
                let shown = path.strip_prefix(&self.home).map_or(path.as_path(), |p| p);
                let link = egui::Label::new(shown.display().to_string())
                    .truncate()
                    .sense(Sense::click());
                let link = ui.add(link).on_hover_cursor(CursorIcon::PointingHand);
                if link.on_hover_text("Show it in the map").clicked() {
                    self.show_in_map(path);
                }
            });
        }
        ui.add_space(8.0);
    }
}

/// One family next to the rings. Tells if the pointer is on it.
fn family_row(ui: &mut Ui, family: Family, data: &Data, lit: bool) -> bool {
    let t = theme(ui);
    let bytes = family.bytes(&data.ledger);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 41.0), Sense::hover());
    if lit || response.hovered() {
        ui.painter()
            .rect_filled(rect, 10, t.raised.gamma_multiply(0.7));
    }
    let color = family.color(&t);
    let chip = Rect::from_center_size(rect.left_center() + vec2(23.0, 0.0), vec2(30.0, 30.0));
    theme::paint_chip(
        ui,
        chip,
        family.symbol(),
        if family == Family::Free {
            t.ink3
        } else {
            color
        },
    );
    let text = Rect::from_min_max(
        egui::pos2(chip.right() + 12.0, rect.top()),
        egui::pos2(rect.right() - 126.0, rect.bottom()),
    );
    theme::cut_text(
        ui,
        text.translate(vec2(0.0, 4.0)),
        family.label(),
        theme::bold_font(13.0),
        t.ink,
    );
    theme::cut_text(
        ui,
        text.translate(vec2(0.0, 21.0)),
        family.detail(),
        theme::small_font(),
        t.ink2,
    );
    let p = ui.painter();
    let share = bytes as f64 / data.ledger.size.max(1) as f64 * 100.0;
    let right = rect.right_center() - vec2(10.0, 0.0);
    p.text(
        right,
        egui::Align2::RIGHT_CENTER,
        format!("{share:.0}%"),
        egui::FontId::proportional(12.0),
        t.ink2,
    );
    let galley = p.layout_job(theme::figure_job(ui, &size(bytes), 15.0));
    let corner = egui::pos2(
        right.x - 40.0 - galley.size().x,
        right.y - galley.size().y / 2.0,
    );
    p.galley(corner, galley, t.ink);
    response.hovered()
}

/// A ring with its figure in the middle.
pub fn small_ring(ui: &mut Ui, share: f32, color: egui::Color32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(72.0), Sense::hover());
    ring(
        ui.painter(),
        rect.center(),
        31.0,
        8.0,
        share * theme::appear(ui),
        color,
        theme(ui).track,
    );
    theme::figure_at(ui, rect.center(), text, 15.0);
}

/// What a cleanup would do to the disk: used, to clean, and free.
pub fn before_and_after(ui: &mut Ui, frees: u64, free: u64, whole: u64) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
    let p = ui.painter();
    let share = |b: u64| b as f32 / whole.max(1) as f32;
    let used = 1.0 - share(free);
    let clean = share(frees).min(used) * theme::appear(ui);
    capsule(p, rect, used, t.accent(), t.track);
    // Cut from the end of what is used, with a gap that sets it apart.
    let x = |s: f32| rect.left() + rect.width() * s;
    let mut part = Rect::from_x_y_ranges(x(used - clean)..=x(used), rect.y_range());
    if frees > 0 {
        // Always wide enough to be seen.
        part.min.x = part.min.x.min(part.max.x - 5.0);
        p.rect_filled(part.expand2(vec2(2.0, 0.0)), 2, t.card);
        p.rect_filled(part, 2, Family::Rebuilt.color(&t));
    }
}

fn safe_to_clean(ui: &mut Ui, frees: Option<(u64, u64)>, free: u64, whole: u64) {
    let t = theme(ui);
    let color = Family::Rebuilt.color(&t);
    ui.spacing_mut().item_spacing.y = 3.0;
    let review = matches!(frees, Some((0, 1..)));
    let title = if review {
        "For you to review"
    } else {
        "Safe to clean"
    };
    theme::label_with_symbol(ui, "sparkles", color, title);
    ui.add_space(4.0);
    match frees {
        Some((0, 0)) => {
            ui.add_space(8.0);
            theme::status(ui, theme::Status::Good, "Nothing to clean");
        }
        Some((safe, all)) => {
            let bytes = if review { all } else { safe };
            theme::figure(ui, &size(bytes), 28.0);
            ui.add_space(4.0);
            before_and_after(ui, bytes, free, whole);
            ui.add_space(2.0);
            let after = size(free + bytes);
            let text = if review {
                format!("Up to {after} free if all of it goes")
            } else {
                format!("{} free, {after} after", size(free))
            };
            ui.label(theme::small(ui, text));
        }
        None => {
            ui.horizontal(|ui| {
                theme::spinner(ui);
                ui.label(theme::small(ui, "Measuring what would come free"));
            });
        }
    }
}
