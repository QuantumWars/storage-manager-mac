//! The list of what can be cleaned, and the dialogs around a cleanup.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use clean::{Group, Item, Verdict, explain};
use eframe::egui::{
    self, Align, Color32, CursorIcon, Layout, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2,
};

use super::disk::Family;
use super::overview::before_and_after;
use super::paint::mix;
use super::theme::{self, Status, fixed, theme};
use super::work::{Task, describe};
use super::{App, icons};
use crate::format::{count, size};
use crate::paths;

/// A thing on the disk in a list, with a tick, a picture and its size.
pub struct Row<'a> {
    pub title: &'a str,
    pub under: &'a str,
    pub art: &'a dyn Fn(&mut Ui),
    pub bytes: u64,
    pub largest: u64,
    pub color: Color32,
    /// The tick, and if it can be changed.
    pub tick: Option<(&'a mut bool, bool)>,
    pub path: &'a Path,
}

impl Row<'_> {
    /// Tells if the tick was changed. A click anywhere in the row changes it.
    pub fn show(self, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let can = self.tick.as_ref().is_some_and(|(_, can)| *can);
        let sense = if can { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), sense);
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let over = ui.rect_contains_pointer(rect);
        if over {
            ui.painter().rect_filled(
                rect.expand2(vec2(8.0, -1.0)),
                10,
                t.raised.gamma_multiply(0.6),
            );
        }
        let mut changed = false;
        let row = UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center));
        let mut row = ui.new_child(row);
        row.spacing_mut().item_spacing.x = 10.0;
        if let Some((on, can)) = self.tick {
            if response.clicked() {
                *on = !*on;
                changed = true;
            }
            changed |= theme::tick(&mut row, on, can, self.title).changed();
        }
        (self.art)(&mut row);
        let left = row.cursor().left() + 2.0;
        // The bar and the size keep their place, whatever the text.
        let text = Rect::from_min_max(
            pos2(left, rect.top() + 7.0),
            pos2(rect.right() - 262.0, rect.bottom()),
        );
        theme::cut_text(
            &row,
            text,
            self.title,
            theme::bold_font(13.0),
            if can { t.ink } else { t.ink2 },
        );
        theme::cut_text(
            &row,
            text.translate(vec2(0.0, 18.0)),
            self.under,
            theme::small_font(),
            t.ink2,
        );
        row.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(ui, "magnifyingglass", "Show it in Finder") {
                paths::reveal(self.path);
            }
            fixed(ui, 66.0, theme::strong(size(self.bytes)));
            let share = self.bytes as f32 / self.largest.max(1) as f32;
            theme::bar(ui, 120.0, share, self.color);
        });
        if can {
            response
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(self.path.display().to_string());
        }
        changed
    }
}

impl App {
    pub fn cleanup_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Clean up", "Nothing is removed until you confirm it");
        let Some(plan) = self.plan.clone() else {
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::spinner(ui);
                    ui.label("Measuring what each item would really free");
                });
            });
            return;
        };
        let mut items: Vec<&Item> = plan
            .items
            .iter()
            .filter(|i| !self.gone.contains(&i.target.path))
            .collect();
        if self.suggestion_card(ui, &items) {
            // Opens the same question as the button below, about these items only.
            let wanted = self.suggested();
            let tasks = items
                .iter()
                .filter(|i| wanted.contains(&i.target.path))
                .map(|i| Task {
                    item: (*i).clone(),
                    keeps: None,
                })
                .collect();
            self.ask_to_clean(tasks);
        }
        if self.assist.only {
            // What is ticked and not shown does not go, either.
            let wanted = self.suggested();
            items.retain(|i| wanted.contains(&i.target.path));
        }
        let chosen: Vec<&Item> = items
            .iter()
            .copied()
            .filter(|i| {
                self.ticked.contains(&i.target.path) && !matches!(i.verdict, Verdict::Refuse(_))
            })
            .collect();

        let mut clean_now = false;
        let all = items.iter().map(|i| i.frees).sum();
        theme::card(ui, |ui| clean_now = self.cleanup_hero(ui, &chosen, all));
        if clean_now {
            let tasks = chosen
                .iter()
                .map(|i| Task {
                    item: (*i).clone(),
                    keeps: None,
                })
                .collect();
            self.ask_to_clean(tasks);
        }

        if items.is_empty() {
            theme::card(ui, |ui| {
                theme::status(ui, Status::Good, "Nothing worth cleaning was found.")
            });
        }
        let largest = items.iter().map(|i| i.frees).max().unwrap_or(1).max(1);
        let mut at = 0;
        while at < items.len() {
            let group = items[at].group;
            let end = at + items[at..].iter().take_while(|i| i.group == group).count();
            let all: u64 = items[at..end].iter().map(|i| i.frees).sum();
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(theme::strong(group.label()).size(14.0));
                        ui.label(theme::small(ui, group.explain()));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        theme::figure(ui, &size(all), 17.0);
                    });
                });
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                for item in &items[at..end] {
                    self.cleanup_row(ui, item, largest);
                }
            });
            at = end;
        }
    }

    /// What is ticked, and what that does to the disk. Tells if the button was clicked.
    fn cleanup_hero(&self, ui: &mut Ui, chosen: &[&Item], all: u64) -> bool {
        let t = theme(ui);
        let frees: u64 = chosen.iter().map(|i| i.frees).sum();
        let free = scan::volume::free_now().unwrap_or(0);
        let whole = self.data.as_ref().map_or(free, |d| d.ledger.size);
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                theme::label_with_symbol(ui, "sparkles", Family::Rebuilt.color(&t), "Ticked");
                theme::figure(ui, &size(frees), 38.0);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clicked = theme::main_button(ui, "Clean up…", !chosen.is_empty());
                ui.add_space(6.0);
                let ticked = match chosen.len() {
                    0 => format!("Tick what may go. The list has {}", size(all)),
                    n => format!("{} of {}", count(n, "item", "items"), size(all)),
                };
                ui.label(theme::small(ui, ticked));
            });
        });
        ui.add_space(6.0);
        before_and_after(ui, frees, free, whole);
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let used = whole.saturating_sub(free + frees);
            for (name, bytes, color) in [
                ("Stays in use", used, t.accent()),
                ("Goes", frees, Family::Rebuilt.color(&t)),
                ("Free already", free, mix(t.track, t.ink, 0.12)),
            ] {
                super::chart::dot(ui, color);
                ui.label(theme::small(ui, name));
                ui.label(theme::strong(size(bytes)).size(11.5));
                ui.add_space(12.0);
            }
        });
        clicked
    }

    fn cleanup_row(&mut self, ui: &mut Ui, item: &Item, largest: u64) {
        let t = theme(ui);
        let path = &item.target.path;
        let refused = match item.verdict {
            Verdict::Refuse(r) => Some(explain(r)),
            _ => None,
        };
        let mut under = Vec::new();
        if let Some(why) = refused {
            // The note says more if there is one, such as which app.
            let why = if item.note.is_empty() {
                why
            } else {
                item.note.as_str()
            };
            under.push(why.to_string());
        } else {
            if !item.note.is_empty() {
                under.push(item.note.clone());
            }
            under.push(item.rebuild.clone());
            if item.bytes > item.frees + item.bytes / 10 {
                under.push(format!(
                    "Takes up {}, partly shared with other files",
                    size(item.bytes)
                ));
            }
        }
        let mut on = refused.is_none() && self.ticked.contains(path);
        let row = Row {
            title: &item.title,
            under: &under.join(". "),
            art: &|ui| {
                let color = if item.group == Group::Unknown {
                    t.ink3
                } else {
                    Family::Rebuilt.color(&t)
                };
                icons::art(ui, &item.title, path, 32.0, color);
            },
            bytes: item.frees,
            largest,
            color: Family::Rebuilt.color(&t),
            tick: Some((&mut on, refused.is_none())),
            path,
        };
        if row.show(ui) {
            if on {
                self.ticked.insert(path.clone());
            } else {
                self.ticked.remove(path);
            }
        }
    }

    pub fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.confirm else { return };
        let deletes: Vec<&Task> = confirm
            .tasks
            .iter()
            .filter(|t| t.item.verdict == Verdict::Delete)
            .collect();
        let trashes = confirm.tasks.len() - deletes.len();
        let mut answer = None;
        theme::dialog(ctx, "confirm", 470.0, |ui| {
            ui.label(theme::display(
                format!("Remove {}?", count(confirm.tasks.len(), "item", "items")),
                19.0,
            ));
            ui.add_space(4.0);
            if !deletes.is_empty() {
                let frees = match confirm.frees {
                    Some(bytes) => format!("This frees {}.", size(bytes)),
                    None => "Measuring how much this frees…".into(),
                };
                ui.label(format!(
                    "{} deleted for good. {frees}",
                    count(
                        deletes.len(),
                        "cache or build folder is",
                        "caches and build folders are"
                    ),
                ));
            }
            if trashes > 0 {
                ui.label(format!(
                    "{} to the Trash. Space comes free when you empty it.",
                    count(trashes, "item goes", "items go"),
                ));
            }
            ui.add_space(6.0);
            ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for task in &confirm.tasks {
                    let deletes = task.item.verdict == Verdict::Delete;
                    let bytes = if deletes {
                        task.item.frees
                    } else {
                        task.item.bytes
                    };
                    let path = &task.item.target.path;
                    ui.horizontal(|ui| {
                        ui.set_height(28.0);
                        if deletes {
                            let color = Family::Rebuilt.color(&theme(ui));
                            icons::art(ui, &task.item.title, path, 22.0, color);
                        } else {
                            icons::file(ui, path, 22.0);
                        }
                        fixed(ui, 60.0, theme::strong(size(bytes)));
                        ui.add(egui::Label::new(&task.item.title).truncate())
                            .on_hover_text(path.display().to_string());
                    });
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = if deletes.is_empty() {
                    "Move to Trash"
                } else {
                    "Remove"
                };
                if theme::main_button(ui, label, true) {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(false);
                }
            });
        });
        match answer {
            // Never while pictures are taken, whatever pressed the button.
            Some(true) if self.shoot.is_some() => self.confirm = None,
            Some(true) => {
                if let Some(confirm) = self.confirm.take() {
                    let removed = Arc::new(AtomicU64::new(0));
                    self.cleaning = Some((confirm.tasks.len(), removed.clone()));
                    self.mail.clean(confirm.tasks, self.home.clone(), removed);
                }
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    pub fn report_dialog(&mut self, ctx: &egui::Context) {
        let Some(report) = &self.report else { return };
        let mut close = false;
        theme::dialog(ctx, "report", 470.0, |ui| {
            let worked = report.done.iter().filter(|d| d.1.worked()).count();
            let title = if report.freed > 1_000_000 {
                format!("{} freed", size(report.freed))
            } else {
                format!("{} done", count(worked, "item", "items"))
            };
            ui.label(theme::display(title, 22.0));
            ui.label(theme::small(
                ui,
                "Measured as the change in free space on the disk.",
            ));
            ui.add_space(6.0);
            ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (item, outcome) in &report.done {
                    let full = matches!(outcome, clean::Outcome::Deleted { left: 0, .. })
                        || matches!(
                            outcome,
                            clean::Outcome::ByTool(_) | clean::Outcome::Trashed(_)
                        );
                    let state = if full { Status::Good } else { Status::Warning };
                    theme::status_with_detail(ui, state, &item.title, &describe(outcome));
                }
            });
            ui.add_space(8.0);
            close = theme::main_button(ui, "Done", true)
                || ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        if close {
            self.report = None;
        }
    }
}
