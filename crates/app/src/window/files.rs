//! Redundant files: duplicates, large old files and leftovers of removed apps.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use clean::Item;
use clean::finds::Copies;
use eframe::egui::{self, RichText, Ui};

use super::App;
use super::overview::fixed;
use super::theme;
use super::work::{Finds, Task};
use crate::data::Data;
use crate::format::{count, date, size};
use crate::paths;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Copies,
    Old,
    Leftovers,
}

const SHOWN: usize = 150;

/// The tasks for what is ticked. Of each group of copies, one always stays.
fn tasks(finds: &Finds, tab: Tab, picked: &HashSet<PathBuf>, gone: &HashSet<PathBuf>) -> Vec<Task> {
    let on = |i: &Item| picked.contains(&i.target.path) && !gone.contains(&i.target.path);
    let plain = |i: &Item| Task { item: i.clone(), keeps: None };
    match tab {
        Tab::Old => finds.old.iter().map(|c| &c.item).filter(|i| on(i)).map(plain).collect(),
        Tab::Leftovers => finds.leftovers.iter().filter(|i| on(i)).map(plain).collect(),
        Tab::Copies => finds
            .copies
            .iter()
            .flat_map(|group| {
                let keeps = group
                    .files
                    .iter()
                    .map(|f| &f.item)
                    .find(|i| !on(i) && !gone.contains(&i.target.path));
                group.files.iter().map(|f| &f.item).filter(|i| on(i)).filter_map(move |i| {
                    Some(Task { item: i.clone(), keeps: Some(keeps?.target.clone()) })
                })
            })
            .collect(),
    }
}

impl App {
    pub fn files_page(&mut self, ui: &mut Ui, data: &Arc<Data>) {
        theme::title(ui, "Redundant files", "Everything here goes to the Trash, and nothing is ticked for you.");
        if self.finds.is_none() {
            return self.files_start(ui, data);
        }
        let Some(finds) = self.finds.take() else { return };
        ui.horizontal(|ui| {
            let wasted = finds.copies.iter().map(Copies::wasted).sum();
            let old = finds.old.iter().map(|c| c.item.bytes).sum();
            let left = finds.leftovers.iter().map(|i| i.bytes).sum();
            for (tab, name, bytes) in [
                (Tab::Copies, "Duplicates", wasted),
                (Tab::Old, "Large and old", old),
                (Tab::Leftovers, "From removed apps", left),
            ] {
                let text = format!("{name}  {}", size(bytes));
                if ui.add(theme::choice(ui, text, self.files_tab == tab)).clicked() {
                    self.files_tab = tab;
                }
            }
        });
        let tasks = tasks(&finds, self.files_tab, &self.picked, &self.gone);
        let mut trash = false;
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                let bytes = tasks.iter().map(|t| t.item.bytes).sum();
                ui.label(theme::strong(size(bytes)).size(18.0));
                ui.label(theme::small(ui, count(tasks.len(), "item ticked", "items ticked")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    trash = theme::main_button(ui, "Move to Trash…", !tasks.is_empty());
                    if self.files_tab == Tab::Copies && !finds.copies.is_empty() {
                        let all = ui.button("Tick all but the oldest");
                        if all.on_hover_text("Keeps the oldest file of each group").clicked() {
                            for group in &finds.copies {
                                let paths = group.files.iter().map(|f| f.item.target.path.clone());
                                for (i, path) in paths.enumerate() {
                                    if i == 0 {
                                        self.picked.remove(&path);
                                    } else {
                                        self.picked.insert(path);
                                    }
                                }
                            }
                        }
                    }
                });
            });
        });
        if trash {
            self.ask_to_clean(tasks);
        }
        ui.add_space(4.0);
        match self.files_tab {
            Tab::Copies => self.copies_list(ui, &finds),
            Tab::Old => {
                let rows: Vec<_> = finds
                    .old
                    .iter()
                    .map(|c| (&c.item, format!("Last changed {}", date(c.changed))))
                    .collect();
                self.plain_list(ui, &rows, "No file over 100 MB is older than 6 months.");
            }
            Tab::Leftovers => {
                let rows: Vec<_> =
                    finds.leftovers.iter().map(|i| (i, i.note.clone())).collect();
                self.plain_list(ui, &rows, "No leftovers of removed apps were found.");
            }
        }
        self.finds = Some(finds);
    }

    fn files_start(&mut self, ui: &mut Ui, data: &Arc<Data>) {
        theme::card(ui, |ui| {
            if let Some(read) = &self.finding {
                ui.horizontal(|ui| {
                    theme::spinner(ui);
                    ui.label(format!("Comparing files. {} read so far", size(read.load(Relaxed))));
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                return;
            }
            ui.label(theme::strong("Look for redundant files").size(15.0));
            ui.label(
                "Finds files over 1 MB with exactly the same contents, files over 100 MB that did \
                 not change for 6 months, and what removed apps left behind.",
            );
            ui.label(theme::small(
                ui,
                "Your Library, hidden folders, build folders and copies that share their space on \
                 the disk are left out of the duplicates.",
            ));
            ui.add_space(6.0);
            if theme::main_button(ui, "Start", true) {
                self.start_finds(data);
            }
        });
    }

    pub fn start_finds(&mut self, data: &Arc<Data>) {
        let read = Arc::new(AtomicU64::new(0));
        self.mail.find(data.clone(), self.home.clone(), read.clone());
        self.finding = Some(read);
    }

    fn copies_list(&mut self, ui: &mut Ui, finds: &Finds) {
        if finds.copies.is_empty() {
            ui.label("No duplicates were found.");
        }
        for group in finds.copies.iter().take(SHOWN) {
            let files: Vec<&Item> = group
                .files
                .iter()
                .map(|f| &f.item)
                .filter(|i| !self.gone.contains(&i.target.path))
                .collect();
            if files.len() < 2 {
                continue;
            }
            theme::card(ui, |ui| {
                ui.label(theme::strong(format!("{} copies of {}", files.len(), size(group.bytes))));
                let ticked =
                    files.iter().filter(|i| self.picked.contains(&i.target.path)).count();
                for item in &files {
                    // The last copy without a tick can't get one.
                    let last = ticked + 1 >= files.len();
                    let on = self.picked.contains(&item.target.path);
                    let changed = group
                        .files
                        .iter()
                        .find(|f| f.item.target == item.target)
                        .map_or(0, |f| f.changed);
                    let refused = matches!(item.verdict, clean::Verdict::Refuse(_));
                    let note = if refused {
                        "Protected".to_string()
                    } else if last && !on {
                        format!("Stays. Changed {}", date(changed))
                    } else {
                        format!("Changed {}", date(changed))
                    };
                    self.file_row(ui, item, &note, !refused && (on || !last));
                }
            });
        }
        if finds.copies.len() > SHOWN {
            ui.label(theme::small(ui, format!("The {SHOWN} largest groups are shown.")));
        }
    }

    fn plain_list(&mut self, ui: &mut Ui, rows: &[(&Item, String)], none: &str) {
        let rows: Vec<_> =
            rows.iter().filter(|(i, _)| !self.gone.contains(&i.target.path)).collect();
        if rows.is_empty() {
            ui.label(none);
            return;
        }
        theme::card(ui, |ui| {
            for (item, note) in rows.iter().take(SHOWN) {
                fixed_row(ui, |ui| fixed(ui, 60.0, RichText::new(size(item.bytes))), |ui| {
                    self.file_row(ui, item, note, true);
                });
            }
            if rows.len() > SHOWN {
                ui.label(theme::small(ui, format!("The {SHOWN} largest are shown.")));
            }
        });
    }

    fn file_row(&mut self, ui: &mut Ui, item: &Item, note: &str, enabled: bool) {
        let path = &item.target.path;
        ui.horizontal(|ui| {
            let mut on = self.picked.contains(path);
            if ui.add_enabled(enabled, egui::Checkbox::without_text(&mut on)).changed() {
                if on {
                    self.picked.insert(path.clone());
                } else {
                    self.picked.remove(path);
                }
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_width(ui.available_width() - 60.0);
                let shown = path.strip_prefix(&self.home).unwrap_or(path).display().to_string();
                ui.add(egui::Label::new(shown).truncate());
                ui.label(theme::small(ui, note));
            });
            if ui.link("Show").on_hover_text("Show it in Finder").clicked() {
                paths::reveal(path);
            }
        });
    }
}

fn fixed_row(ui: &mut Ui, first: impl FnOnce(&mut Ui), rest: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        first(ui);
        rest(ui);
    });
    ui.add_space(3.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use clean::finds::Copy;

    fn copies(dir: &std::path::Path, names: &[&str]) -> Finds {
        let files = names
            .iter()
            .map(|n| {
                let path = dir.join(n);
                std::fs::write(&path, "same").unwrap();
                let item = clean::item_for_choice(&path, dir, 4, n.to_string()).unwrap();
                Copy { item, changed: 0 }
            })
            .collect();
        Finds { copies: vec![Copies { bytes: 4, files }], ..Finds::default() }
    }

    #[test]
    fn one_copy_always_stays() {
        let dir = std::env::temp_dir().join(format!("sm-copies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let finds = copies(&dir, &["a", "b", "c"]);
        let none = HashSet::new();
        let pick = |names: &[&str]| names.iter().map(|n| dir.join(n)).collect::<HashSet<_>>();

        let some = tasks(&finds, Tab::Copies, &pick(&["b", "c"]), &none);
        assert_eq!(some.len(), 2);
        assert!(some.iter().all(|t| t.keeps.as_ref().unwrap().path == dir.join("a")));
        assert!(tasks(&finds, Tab::Copies, &pick(&["a", "b", "c"]), &none).is_empty());
        // The only copy without a tick is gone already.
        assert!(tasks(&finds, Tab::Copies, &pick(&["b", "c"]), &pick(&["a"])).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
