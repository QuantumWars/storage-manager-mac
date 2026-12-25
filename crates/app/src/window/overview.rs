//! Where the space went, in one list that adds up to the disk.

use eframe::egui::{self, RichText, Sense, Ui, vec2};
use scan::Category;

use super::theme::{self, Status, theme};
use super::{App, Page};
use crate::data::Data;
use crate::format::{count, size};
use crate::paths;

impl App {
    pub fn overview_page(&mut self, ui: &mut Ui, data: &Data) {
        theme::title(ui, "Overview", "");
        if !self.full_access {
            let hidden = data.saved.scan.tree.sizes.unreadable;
            let text = format!(
                "macOS keeps {hidden} folders closed to this app, such as those of Mail and \
                 WhatsApp. Turn on Full Disk Access for Storage Manager to see them, then open \
                 the app again."
            );
            if theme::notice(ui, Status::Warning, &text, Some("Open Settings")) {
                paths::open_full_disk_access_settings();
            }
        }

        if !self.gone.is_empty() && self.scanning.is_none() {
            let now = scan::volume::free_now().map_or(String::new(), |f| {
                format!(" {} are free now.", size(f))
            });
            let items = count(self.gone.len(), "item was", "items were");
            let text = format!("{items} cleaned since this scan, which still counts them.{now}");
            if theme::notice(ui, Status::Good, &text, Some("Scan again")) {
                self.start_scan();
            }
        }

        let free = data.ledger.bytes(Category::Free);
        let suggested = self.plan.as_ref().map(|plan| {
            let left = |i: &&clean::Item| i.suggested && !self.gone.contains(&i.target.path);
            plan.items.iter().filter(left).map(|i| i.frees).sum()
        });
        let mut open_cleanup = false;
        theme::columns(ui, 3, |ui, i| match i {
            0 => theme::tile(
                ui,
                "Free at the scan",
                &size(free),
                &format!("of {}", size(data.ledger.size)),
            ),
            1 => {
                let (value, help, link) = match suggested {
                    Some(bytes) => (size(bytes), "Things that tools make again", "Review"),
                    None => ("…".into(), "Measuring what would come free", ""),
                };
                open_cleanup = theme::tile_with_link(ui, "Safe to clean", &value, help, link);
            }
            _ => {
                let (value, help) = match &self.memory {
                    Some(m) => (
                        m.system.pressure.label(),
                        format!("{}% of memory is available", m.system.available_percent),
                    ),
                    None => ("…", String::new()),
                };
                theme::tile(ui, "Memory pressure", value, &help);
            }
        });
        if open_cleanup {
            self.page = Page::Cleanup;
        }
        ui.add_space(4.0);
        theme::card(ui, |ui| self.ledger_list(ui, data));

        ui.add_space(4.0);
        let purgeable = match data.saved.purgeable {
            0..100_000_000 => String::new(),
            bytes => format!(" macOS could free {} more by itself when it needs to.", size(bytes)),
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

    fn ledger_list(&mut self, ui: &mut Ui, data: &Data) {
        let largest = data
            .ledger
            .lines
            .iter()
            .filter(|l| l.category != Category::Free)
            .map(|l| l.bytes)
            .max()
            .unwrap_or(1);
        ui.spacing_mut().item_spacing.y = 2.0;
        for line in data.ledger.lines.iter().filter(|l| l.bytes > 1_000_000) {
            let t = theme(ui);
            let open = self.open_category == Some(line.category);
            let has_more = line.top.len() > 1;
            let width = ui.available_width();
            let (rect, response) = ui.allocate_exact_size(
                vec2(width, 42.0),
                if has_more { Sense::click() } else { Sense::hover() },
            );
            if response.hovered() && has_more {
                ui.painter().rect_filled(rect, 6, t.track);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if response.clicked() {
                self.open_category = (!open).then_some(line.category);
            }
            let mut row = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect.shrink2(vec2(8.0, 3.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            row.allocate_ui(vec2(width * 0.45, 36.0), |ui| {
                ui.vertical(|ui| {
                    ui.set_width(width * 0.45);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(theme::strong(line.category.label()));
                    ui.add(egui::Label::new(theme::small(ui, line.category.explain())).truncate());
                });
            });
            let share = line.bytes as f64 / data.ledger.size as f64;
            row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if has_more {
                    theme::chevron(ui, open);
                } else {
                    ui.add_space(14.0 + ui.spacing().item_spacing.x);
                }
                fixed(ui, 44.0, RichText::new(format!("{:.0}%", share * 100.0)).color(t.ink2));
                fixed(ui, 68.0, theme::strong(size(line.bytes)));
                let color =
                    if line.category == Category::Free { t.neutral } else { t.series[0] };
                let part = line.bytes as f32 / largest as f32;
                theme::bar(ui, ui.available_width(), part, color);
            });
            if open {
                self.ledger_folders(ui, line);
            }
        }
    }

    fn ledger_folders(&mut self, ui: &mut Ui, line: &scan::ledger::Line) {
        for (path, bytes) in line.top.iter().filter(|t| t.1 > 10_000_000) {
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                fixed(ui, 64.0, RichText::new(size(*bytes)));
                if ui.link(path.display().to_string()).on_hover_text("Show it in the map").clicked()
                {
                    self.show_in_map(path);
                }
            });
        }
        ui.add_space(6.0);
    }
}

/// Right-aligned text in a cell of a fixed width.
pub fn fixed(ui: &mut Ui, width: f32, text: RichText) {
    ui.allocate_ui_with_layout(
        vec2(width, 20.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_width(width);
            ui.label(text);
        },
    );
}
