//! The list of what can be cleaned, and the dialogs around a cleanup.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use clean::{Item, Verdict, explain};
use eframe::egui::{self, RichText, ScrollArea, Ui};

use super::App;
use super::overview::fixed;
use super::theme::{self, Status};
use super::work::{Task, describe};
use crate::format::{count, size};
use crate::paths;

impl App {
    pub fn cleanup_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Clean up", "Nothing is removed until you confirm it.");
        let Some(plan) = self.plan.clone() else {
            ui.horizontal(|ui| {
                theme::spinner(ui);
                ui.label("Measuring what each item would really free");
            });
            return;
        };
        let items: Vec<&Item> =
            plan.items.iter().filter(|i| !self.gone.contains(&i.target.path)).collect();
        let chosen: Vec<&Item> = items
            .iter()
            .copied()
            .filter(|i| self.ticked.contains(&i.target.path) && !matches!(i.verdict, Verdict::Refuse(_)))
            .collect();

        let mut clean_now = false;
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                let frees: u64 = chosen.iter().map(|i| i.frees).sum();
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(theme::strong(size(frees)).size(22.0));
                    ui.label(theme::small(ui, count(chosen.len(), "item ticked", "items ticked")));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    clean_now = theme::main_button(ui, "Clean up…", !chosen.is_empty());
                });
            });
        });
        if clean_now {
            let tasks =
                chosen.iter().map(|i| Task { item: (*i).clone(), keeps: None }).collect();
            self.ask_to_clean(tasks);
        }

        if items.is_empty() {
            ui.add_space(10.0);
            ui.label("Nothing worth cleaning was found.");
        }
        let mut at = 0;
        while at < items.len() {
            let group = items[at].group;
            let end = at + items[at..].iter().take_while(|i| i.group == group).count();
            ui.add_space(8.0);
            ui.label(theme::strong(group.label()).size(14.0));
            ui.label(theme::small(ui, group.explain()));
            theme::card(ui, |ui| {
                for item in &items[at..end] {
                    self.cleanup_row(ui, item);
                }
            });
            at = end;
        }
    }

    fn cleanup_row(&mut self, ui: &mut Ui, item: &Item) {
        let path = &item.target.path;
        let refused = match item.verdict {
            Verdict::Refuse(r) => Some(explain(r)),
            _ => None,
        };
        ui.horizontal(|ui| {
            let mut on = refused.is_none() && self.ticked.contains(path);
            let tick = ui.add_enabled(refused.is_none(), egui::Checkbox::without_text(&mut on));
            if tick.changed() {
                if on {
                    self.ticked.insert(path.clone());
                } else {
                    self.ticked.remove(path);
                }
            }
            fixed(ui, 60.0, RichText::new(size(item.frees)));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_width(ui.available_width() - 60.0);
                ui.add(egui::Label::new(&item.title).truncate())
                    .on_hover_text(path.display().to_string());
                let mut under = Vec::new();
                if let Some(why) = refused {
                    // The note says more if there is one, such as which app.
                    let why = if item.note.is_empty() { why } else { item.note.as_str() };
                    under.push(why.to_string());
                } else {
                    if !item.note.is_empty() {
                        under.push(item.note.clone());
                    }
                    under.push(item.rebuild.clone());
                    if item.bytes > item.frees + item.bytes / 10 {
                        under.push(format!("Takes up {}, partly shared with other files", size(item.bytes)));
                    }
                }
                ui.add(egui::Label::new(theme::small(ui, under.join(". "))).truncate());
            });
            if ui.link("Show").on_hover_text("Show it in Finder").clicked() {
                paths::reveal(path);
            }
        });
        ui.add_space(3.0);
    }

    pub fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.confirm else { return };
        let deletes: Vec<&Task> =
            confirm.tasks.iter().filter(|t| t.item.verdict == Verdict::Delete).collect();
        let trashes = confirm.tasks.len() - deletes.len();
        let mut answer = None;
        theme::dialog(ctx, "confirm", 470.0, |ui| {
            ui.label(
                theme::strong(format!("Remove {}?", count(confirm.tasks.len(), "item", "items")))
                    .size(16.0),
            );
            ui.add_space(4.0);
            if !deletes.is_empty() {
                let frees = match confirm.frees {
                    Some(bytes) => format!("This frees {}.", size(bytes)),
                    None => "Measuring how much this frees…".into(),
                };
                ui.label(format!(
                    "{} deleted for good. {frees}",
                    count(deletes.len(), "cache or build folder is", "caches and build folders are"),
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
                    let bytes = if deletes { task.item.frees } else { task.item.bytes };
                    ui.horizontal(|ui| {
                        fixed(ui, 60.0, RichText::new(size(bytes)));
                        ui.add(egui::Label::new(&task.item.title).truncate())
                            .on_hover_text(task.item.target.path.display().to_string());
                    });
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = if deletes.is_empty() { "Move to Trash" } else { "Remove" };
                if theme::main_button(ui, label, true) {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(false);
                }
            });
        });
        match answer {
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
            ui.label(theme::strong(title).size(16.0));
            ui.label(theme::small(ui, "Measured as the change in free space on the disk."));
            ui.add_space(6.0);
            ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (item, outcome) in &report.done {
                    let full = matches!(outcome, clean::Outcome::Deleted { left: 0, .. })
                        || matches!(outcome, clean::Outcome::ByTool(_) | clean::Outcome::Trashed(_));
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
