//! What the menu bar shows, what the app warns about, and its access.

use eframe::egui::Ui;
use shared::settings::{Item, Kind, Settings};

use super::App;
use super::theme::{self, Status};
use crate::format::count;
use crate::paths;

impl App {
    pub fn settings_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Settings", "Changes count at once.");
        let mut new = self.settings.clone();
        theme::card(ui, |ui| menu_items(ui, &mut new));
        ui.add_space(4.0);
        theme::card(ui, |ui| alerts(ui, &mut new));
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            ui.label(theme::strong("This app"));
            match &mut self.login {
                Some(login) => {
                    if let Err(e) = login.checkbox(ui) {
                        self.error = Some(e);
                    }
                }
                None => {
                    ui.label(theme::small(ui, "Start at login works only in the installed app."));
                }
            }
            if self.full_access {
                theme::status(ui, Status::Good, "Full Disk Access is on");
            } else {
                ui.horizontal(|ui| {
                    theme::status(ui, Status::Warning, "Full Disk Access is off, so scans miss some folders");
                    if ui.button("Open System Settings").clicked() {
                        paths::open_full_disk_access_settings();
                    }
                });
            }
            ui.label(theme::small(
                ui,
                "History stays on this Mac: charts for 30 days, use by app for 90 days, and memory \
                 by app for 7 days. Nothing is sent anywhere.",
            ));
        });
        if new != self.settings {
            if let Err(e) = new.save(&paths::settings()) {
                self.error = Some(format!("The settings could not be saved: {e}"));
            }
            self.settings = new;
        }
    }
}

fn menu_items(ui: &mut Ui, s: &mut Settings) {
    ui.label(theme::strong("Items in the menu bar"));
    ui.label(theme::small(
        ui,
        "Click an item in the menu bar for details. On a Mac with a notch, too many items hide each \
         other. Without any, the history and the alerts still go on.",
    ));
    ui.add_space(2.0);
    for kind in Kind::ALL {
        let at = s.menu.iter().position(|i| i.kind == kind);
        ui.horizontal(|ui| {
            ui.set_height(22.0);
            let mut on = at.is_some();
            let left = eframe::egui::Layout::left_to_right(eframe::egui::Align::Center);
            ui.allocate_ui_with_layout(eframe::egui::vec2(170.0, 22.0), left, |ui| {
                ui.set_width(170.0);
                if ui.checkbox(&mut on, kind.label()).changed() {
                    match at {
                        Some(at) => drop(s.menu.remove(at)),
                        None => s.menu.push(Item { kind, number: true }),
                    }
                    // Always in the order of the list.
                    s.menu.sort_by_key(|i| Kind::ALL.iter().position(|k| *k == i.kind));
                }
            });
            if let Some(item) = s.menu.iter_mut().find(|i| i.kind == kind) {
                ui.checkbox(&mut item.number, "with its number");
            }
        });
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("New figures every");
        for seconds in Settings::SECONDS {
            let text = count(seconds as usize, "second", "seconds");
            if ui.add(theme::choice(ui, text, s.seconds == seconds)).clicked() {
                s.seconds = seconds;
            }
        }
    });
}

fn alerts(ui: &mut Ui, s: &mut Settings) {
    ui.label(theme::strong("Tell me when"));
    let a = &mut s.alerts;
    let list = [
        (&mut a.low_disk, "The disk is almost full", "Less than 5% is free"),
        (&mut a.memory, "Memory is almost used up", "Critical pressure for a minute"),
        (&mut a.growth, "An app keeps using more memory", "It grew for hours, once a day per app"),
        (&mut a.heat, "The Mac is hot and slows down", "macOS reports it for a minute"),
        (&mut a.worn_disk, "The SSD wears out", "It reports a problem, or 90% of its life is used"),
        (&mut a.drain, "An app drains the battery", "A whole core busy for 10 minutes on battery"),
        (&mut a.battery_low, "The battery is at 20%", "macOS itself warns at 10%"),
        (&mut a.battery_80, "The battery has charged to 80%", "To unplug it and spare the battery"),
    ];
    for (on, name, detail) in list {
        ui.horizontal(|ui| {
            ui.checkbox(on, name);
            ui.label(theme::small(ui, detail));
        });
    }
}
