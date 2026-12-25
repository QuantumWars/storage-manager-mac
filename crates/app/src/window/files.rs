//! Redundant files: duplicates, large old files and leftovers of removed apps.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use clean::Item;
use clean::finds::{Copies, Copy};
use eframe::egui::{
    self, Align, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, vec2,
};

use super::cleanup::Row;
use super::paint::{glow, mix};
use super::theme::{self, Hue, Status, theme};
use super::work::{Finds, Task};
use super::{App, icons};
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
    let plain = |i: &Item| Task {
        item: i.clone(),
        keeps: None,
    };
    match tab {
        Tab::Old => finds
            .old
            .iter()
            .map(|c| &c.item)
            .filter(|i| on(i))
            .map(plain)
            .collect(),
        Tab::Leftovers => finds
            .leftovers
            .iter()
            .filter(|i| on(i))
            .map(plain)
            .collect(),
        Tab::Copies => finds
            .copies
            .iter()
            .flat_map(|group| {
                let keeps = group
                    .files
                    .iter()
                    .map(|f| &f.item)
                    .find(|i| !on(i) && !gone.contains(&i.target.path));
                group
                    .files
                    .iter()
                    .map(|f| &f.item)
                    .filter(|i| on(i))
                    .filter_map(move |i| {
                        Some(Task {
                            item: i.clone(),
                            keeps: Some(keeps?.target.clone()),
                        })
                    })
            })
            .collect(),
    }
}

impl App {
    pub fn files_page(&mut self, ui: &mut Ui, data: &Arc<Data>) {
        theme::title(
            ui,
            "Redundant files",
            "Everything here goes to the Trash, and nothing is ticked for you",
        );
        if self.finds.is_none() {
            return self.files_start(ui, data);
        }
        let Some(finds) = self.finds.take() else {
            return;
        };
        let wasted: u64 = finds.copies.iter().map(Copies::wasted).sum();
        let old: u64 = finds.old.iter().map(|c| c.item.bytes).sum();
        let left: u64 = finds.leftovers.iter().map(|i| i.bytes).sum();
        let kinds = [
            (
                Tab::Copies,
                "doc.on.doc.fill",
                "Duplicates",
                wasted,
                "More than one copy of the same",
            ),
            (
                Tab::Old,
                "hourglass",
                "Large and old",
                old,
                "Over 100 MB, idle for 6 months",
            ),
            (
                Tab::Leftovers,
                "app.dashed",
                "From removed apps",
                left,
                "Settings and data left behind",
            ),
        ];
        let most = wasted.max(old).max(left).max(1);
        theme::columns(ui, 3, |ui, i| {
            let (tab, symbol, name, bytes, help) = kinds[i];
            let on = self.files_tab == tab;
            if kind_card(
                ui,
                on,
                symbol,
                name,
                bytes,
                help,
                bytes as f32 / most as f32,
            ) {
                self.files_tab = tab;
            }
        });

        let tasks = tasks(&finds, self.files_tab, &self.picked, &self.gone);
        let mut trash = false;
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(32.0);
                let bytes = tasks.iter().map(|t| t.item.bytes).sum();
                if tasks.is_empty() {
                    ui.label(theme::strong("Nothing ticked").size(14.0));
                } else {
                    theme::figure(ui, &size(bytes), 22.0);
                    ui.label(theme::small(
                        ui,
                        count(tasks.len(), "item ticked", "items ticked"),
                    ));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    trash = theme::main_button(ui, "Move to Trash…", !tasks.is_empty());
                    if self.files_tab == Tab::Copies && !finds.copies.is_empty() {
                        let all = ui.button("Tick all but the oldest");
                        if all
                            .on_hover_text("Keeps the oldest file of each group")
                            .clicked()
                        {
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
        match self.files_tab {
            Tab::Copies => self.copies_list(ui, &finds),
            Tab::Old => self.old_grid(ui, &finds),
            Tab::Leftovers => self.leftovers_list(ui, &finds),
        }
        self.finds = Some(finds);
    }

    fn files_start(&mut self, ui: &mut Ui, data: &Arc<Data>) {
        theme::card(ui, |ui| {
            let t = theme(ui);
            ui.add_space(36.0);
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(220.0, 110.0), Sense::hover());
                glow(ui.painter(), rect.center(), vec2(150.0, 90.0), t.accent(), 0.18);
                for (symbol, x, side, hue) in [
                    ("hourglass", -72.0, 52.0, Hue::Violet),
                    ("app.dashed", 72.0, 52.0, Hue::Orange),
                    ("doc.on.doc.fill", 0.0, 76.0, Hue::Blue),
                ] {
                    let place = Rect::from_center_size(rect.center() + vec2(x, 0.0), Vec2::splat(side));
                    theme::paint_chip(ui, place, symbol, t.hue(hue));
                }
                ui.add_space(12.0);
                if let Some(read) = &self.finding {
                    ui.label(theme::display("Comparing files", 20.0));
                    ui.label(RichText::new(format!("{} read so far", size(read.load(Relaxed)))).color(t.ink2));
                    ui.add_space(10.0);
                    theme::spinner(ui);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    return;
                }
                ui.label(theme::display("Look for redundant files", 20.0));
                ui.scope(|ui| {
                    ui.set_max_width(480.0);
                    let text = "Finds files over 1 MB with exactly the same contents, files over 100 MB \
                                that did not change for 6 months, and what removed apps left behind.";
                    ui.label(RichText::new(text).color(t.ink2));
                    ui.add_space(12.0);
                    if theme::main_button(ui, "Start", true) {
                        self.start_finds(data);
                    }
                    ui.add_space(12.0);
                    let text = "Your Library, hidden folders, build folders and copies that share their \
                                space on the disk are left out of the duplicates.";
                    ui.label(theme::small(ui, text));
                });
            });
            ui.add_space(36.0);
        });
    }

    pub fn start_finds(&mut self, data: &Arc<Data>) {
        let read = Arc::new(AtomicU64::new(0));
        self.mail
            .find(data.clone(), self.home.clone(), read.clone());
        self.finding = Some(read);
    }

    fn pick(&mut self, path: &Path, on: bool) {
        if on {
            self.picked.insert(path.to_owned());
        } else {
            self.picked.remove(path);
        }
    }

    fn copies_list(&mut self, ui: &mut Ui, finds: &Finds) {
        if finds.copies.is_empty() {
            nothing(ui, "No duplicates were found.");
        }
        for group in finds.copies.iter().take(SHOWN) {
            let files: Vec<&Copy> = group
                .files
                .iter()
                .filter(|f| !self.gone.contains(&f.item.target.path))
                .collect();
            if files.len() < 2 {
                continue;
            }
            theme::card(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    icons::preview(ui, &files[0].item.target.path, vec2(104.0, 78.0));
                    ui.vertical(|ui| self.copies_group(ui, group, &files));
                });
            });
        }
        if finds.copies.len() > SHOWN {
            ui.label(theme::small(
                ui,
                format!("The {SHOWN} largest groups are shown."),
            ));
        }
    }

    fn copies_group(&mut self, ui: &mut Ui, group: &Copies, files: &[&Copy]) {
        let t = theme(ui);
        ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
        ui.horizontal(|ui| {
            let name = files[0]
                .item
                .target
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let extra = group.bytes * (files.len() as u64 - 1);
                ui.label(theme::small(ui, "extra"));
                theme::figure(ui, &size(extra), 17.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(theme::strong(name).size(14.0)).truncate());
                });
            });
        });
        let each = format!(
            "{} of {} each",
            count(files.len(), "copy", "copies"),
            size(group.bytes)
        );
        ui.label(theme::small(ui, each));
        ui.add_space(4.0);
        let ticked = files
            .iter()
            .filter(|f| self.picked.contains(&f.item.target.path))
            .count();
        for file in files {
            let path = &file.item.target.path;
            // The last copy without a tick can't get one.
            let last = ticked + 1 >= files.len();
            let mut on = self.picked.contains(path);
            let refused = matches!(file.item.verdict, clean::Verdict::Refuse(_));
            let stays = last && !on;
            ui.horizontal(|ui| {
                ui.set_height(28.0);
                if theme::tick(ui, &mut on, !refused && !stays, &path.display().to_string())
                    .changed()
                {
                    self.pick(path, on);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, "magnifyingglass", "Show it in Finder") {
                        paths::reveal(path);
                    }
                    ui.label(theme::small(ui, format!("Changed {}", date(file.changed))));
                    if refused || stays {
                        let (symbol, text) = if refused {
                            ("lock.fill", "Protected")
                        } else {
                            ("pin.fill", "Stays")
                        };
                        ui.label(theme::small(ui, text));
                        icons::symbol(ui, symbol, 12.0, 10.0, t.ink2);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let folder = path.parent().unwrap_or(path);
                        let shown = folder
                            .strip_prefix(&self.home)
                            .unwrap_or(folder)
                            .display()
                            .to_string();
                        let shown = if shown.is_empty() {
                            "Home folder".into()
                        } else {
                            shown
                        };
                        ui.add(egui::Label::new(shown).truncate())
                            .on_hover_text(path.display().to_string());
                    });
                });
            });
        }
    }

    /// Large files as pictures, since a name seldom tells what is in a video.
    fn old_grid(&mut self, ui: &mut Ui, finds: &Finds) {
        const LEAST: f32 = 190.0;
        let files: Vec<&Copy> = finds
            .old
            .iter()
            .filter(|c| !self.gone.contains(&c.item.target.path))
            .collect();
        if files.is_empty() {
            return nothing(ui, "No file over 100 MB is older than 6 months.");
        }
        let across = ((ui.available_width() + theme::GAP) / (LEAST + theme::GAP))
            .floor()
            .max(1.0);
        let width = (ui.available_width() - theme::GAP * (across - 1.0)) / across;
        for line in files.chunks(across as usize).take(SHOWN / across as usize) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::GAP;
                for file in line {
                    self.old_tile(ui, file, width);
                }
            });
            ui.add_space(theme::GAP - ui.spacing().item_spacing.y);
        }
        if files.len() > SHOWN {
            ui.label(theme::small(ui, format!("The {SHOWN} largest are shown.")));
        }
    }

    fn old_tile(&mut self, ui: &mut Ui, file: &Copy, width: f32) {
        let t = theme(ui);
        let path = &file.item.target.path;
        let (rect, response) = ui.allocate_exact_size(vec2(width, 176.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let mut on = self.picked.contains(path);
        let edge = if on { t.accent() } else { t.line };
        let fill = if response.hovered() {
            mix(t.card, t.ink, 0.03)
        } else {
            t.card
        };
        ui.painter().rect_filled(rect, 14, fill);
        let picture = Rect::from_min_size(rect.min + vec2(7.0, 7.0), vec2(width - 14.0, 112.0));
        let mut inside = ui.new_child(UiBuilder::new().max_rect(picture));
        icons::preview(&mut inside, path, picture.size());
        ui.painter().rect_stroke(
            rect,
            14,
            Stroke::new(if on { 2.0 } else { 1.0 }, edge),
            StrokeKind::Inside,
        );

        // On a disc, since the picture below may have any color.
        let corner = Rect::from_min_size(picture.min + vec2(6.0, 6.0), Vec2::splat(24.0));
        ui.painter().rect_filled(corner, 8, t.card);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(corner));
        let mut changed =
            theme::tick(&mut inside, &mut on, true, &path.display().to_string()).changed();
        if response.clicked() && !changed {
            on = !on;
            changed = true;
        }
        if changed {
            self.pick(path, on);
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let text = Rect::from_min_size(
            egui::pos2(rect.left() + 12.0, picture.bottom() + 9.0),
            vec2(width - 24.0, 18.0),
        );
        theme::cut_text(ui, text, &name, theme::bold_font(12.5), t.ink);
        let under = text.translate(vec2(0.0, 20.0));
        theme::cut_text(
            ui,
            under,
            &size(file.item.bytes),
            theme::small_font(),
            t.ink,
        );
        let when = date(file.changed);
        ui.painter().text(
            under.right_top(),
            egui::Align2::RIGHT_TOP,
            when,
            theme::small_font(),
            t.ink2,
        );
        response.context_menu(|ui| {
            if ui.button("Show in Finder").clicked() {
                paths::reveal(path);
                ui.close();
            }
        });
        let shown = path
            .strip_prefix(&self.home)
            .unwrap_or(path)
            .display()
            .to_string();
        response.on_hover_text(shown);
    }

    fn leftovers_list(&mut self, ui: &mut Ui, finds: &Finds) {
        let items: Vec<&Item> = finds
            .leftovers
            .iter()
            .filter(|i| !self.gone.contains(&i.target.path))
            .collect();
        if items.is_empty() {
            return nothing(ui, "No leftovers of removed apps were found.");
        }
        let largest = items.iter().map(|i| i.bytes).max().unwrap_or(1);
        theme::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for item in items.iter().take(SHOWN) {
                let path = &item.target.path;
                let shown = path
                    .strip_prefix(&self.home)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                let mut on = self.picked.contains(path);
                let color = theme(ui).hue(Hue::Orange);
                let row = Row {
                    title: &shown,
                    under: &item.note,
                    art: &|ui| {
                        theme::chip(ui, "app.dashed", color, 32.0);
                    },
                    bytes: item.bytes,
                    largest,
                    color,
                    tick: Some((&mut on, true)),
                    path,
                };
                if row.show(ui) {
                    self.pick(path, on);
                }
            }
            if items.len() > SHOWN {
                ui.label(theme::small(ui, format!("The {SHOWN} largest are shown.")));
            }
        });
    }
}

fn nothing(ui: &mut Ui, text: &str) {
    theme::card(ui, |ui| theme::status(ui, Status::Good, text));
}

/// One of the three kinds of finds, as a card to choose.
fn kind_card(
    ui: &mut Ui,
    on: bool,
    symbol: &str,
    name: &str,
    bytes: u64,
    help: &str,
    share: f32,
) -> bool {
    let t = theme(ui);
    let top = ui.cursor().min;
    let clicked = theme::card_link(ui, name, 118.0, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        theme::label_with_symbol(ui, symbol, if on { t.accent() } else { t.ink2 }, name);
        theme::figure(ui, &size(bytes), 25.0);
        ui.label(theme::small(ui, help));
        let width = ui.available_width();
        theme::bar(
            ui,
            width,
            share,
            if on {
                t.accent()
            } else {
                mix(t.track, t.ink, 0.22)
            },
        );
    });
    if on {
        let bottom = ui.cursor().min.y - theme::GAP;
        let rect = Rect::from_min_max(top, egui::pos2(ui.max_rect().right(), bottom));
        ui.painter()
            .rect_stroke(rect, 14, Stroke::new(2.0, t.accent()), StrokeKind::Inside);
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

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
        Finds {
            copies: vec![Copies { bytes: 4, files }],
            ..Finds::default()
        }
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
        assert!(
            some.iter()
                .all(|t| t.keeps.as_ref().unwrap().path == dir.join("a"))
        );
        assert!(tasks(&finds, Tab::Copies, &pick(&["a", "b", "c"]), &none).is_empty());
        // The only copy without a tick is gone already.
        assert!(tasks(&finds, Tab::Copies, &pick(&["b", "c"]), &pick(&["a"])).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
