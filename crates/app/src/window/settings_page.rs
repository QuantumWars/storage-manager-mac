//! What the menu bar shows, what the app warns about, and its access.

use eframe::egui::{self, Align, Align2, Color32, Layout, Rect, Sense, Ui, pos2, vec2};
use shared::settings::{Item, Kind, Settings};

use super::feed::Point;
use super::paint::mix;
use super::theme::{self, GAP, Hue, Status, theme};
use super::{App, icons};
use crate::format::{celsius, percent, size, speed};
use crate::paths;

impl App {
    pub fn settings_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Settings", "Changes count at once");
        let mut new = self.settings.clone();
        let now = self
            .feed
            .live()
            .past
            .iter()
            .rev()
            .take(8)
            .copied()
            .reduce(filled)
            .unwrap_or_default();
        theme::card(ui, |ui| menu_items(ui, &mut new, &now));
        theme::card(ui, |ui| alerts(ui, &mut new));
        theme::card(ui, |ui| self.assistants_card(ui, &mut new.assistants));
        theme::card(ui, |ui| self.this_app(ui));
        if new != self.settings {
            if let Err(e) = new.save(&paths::settings()) {
                self.error = Some(format!("The settings could not be saved: {e}"));
            }
            self.settings = new;
        }
    }

    fn this_app(&mut self, ui: &mut Ui) {
        let t = theme(ui);
        theme::section(ui, "This app", "");
        let login = &mut self.login;
        let error = &mut self.error;
        option_row(
            ui,
            "power",
            t.accent(),
            "Start at login",
            "Keeps the menu bar item, its alerts and the history running",
            |ui| match login {
                Some(login) => {
                    if let Err(e) = login.switch(ui) {
                        *error = Some(e);
                    }
                }
                None => drop(ui.label(theme::small(ui, "Only in the installed app"))),
            },
        );
        let access = self.full_access;
        let help = if access {
            "Scans see every folder that macOS lets an app see"
        } else {
            "Scans miss some folders without it"
        };
        option_row(
            ui,
            "lock.open.fill",
            t.accent(),
            "Full Disk Access",
            help,
            |ui| {
                if access {
                    theme::status(ui, Status::Good, "On");
                } else {
                    if ui.button("Open System Settings").clicked() {
                        paths::open_full_disk_access_settings();
                    }
                    theme::status(ui, Status::Warning, "Off");
                }
            },
        );
        let help = "Charts for 30 days, use by app for 90 days, memory by app for 7 days. The app sends nothing anywhere";
        option_row(
            ui,
            "hand.raised.fill",
            t.accent(),
            "History stays on this Mac",
            help,
            |_| {},
        );
    }
}

/// Newer points come first. Some figures are not in every point.
fn filled(new: Point, old: Point) -> Point {
    Point {
        battery: new.battery.or(old.battery),
        celsius: new.celsius.or(old.celsius),
        ..new
    }
}

/// A symbol, a name with its help, and a control at the right.
pub fn option_row(
    ui: &mut Ui,
    symbol: &str,
    color: Color32,
    name: &str,
    help: &str,
    control: impl FnOnce(&mut Ui),
) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.set_height(44.0);
        theme::chip(ui, symbol, color, 30.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            control(ui);
            let room = ui.available_rect_before_wrap();
            let text =
                Rect::from_min_max(pos2(room.left() + 4.0, room.center().y - 17.0), room.max);
            theme::cut_text(ui, text, name, theme::bold_font(13.0), t.ink);
            theme::cut_text(
                ui,
                text.translate(vec2(0.0, 18.0)),
                help,
                theme::small_font(),
                t.ink2,
            );
        });
    });
}

fn look(kind: Kind) -> (&'static str, Hue) {
    match kind {
        Kind::Disk => ("chart.pie.fill", Hue::Blue),
        Kind::Processor => ("cpu.fill", Hue::Blue),
        Kind::Graphics => ("square.stack.3d.up.fill", Hue::Orange),
        Kind::Memory => ("memorychip.fill", Hue::Aqua),
        Kind::Network => ("network", Hue::Magenta),
        Kind::DiskActivity => ("internaldrive.fill", Hue::Yellow),
        Kind::Battery => ("battery.100percent", Hue::Green),
        Kind::Heat => ("thermometer.medium", Hue::Red),
    }
}

fn figure_of(kind: Kind, p: &Point) -> String {
    match kind {
        Kind::Disk => size(scan::volume::free_now().unwrap_or(0)),
        Kind::Processor => percent(p.cpu),
        Kind::Graphics => percent(p.gpu),
        Kind::Memory => percent(p.memory),
        Kind::Network => speed(p.received + p.sent),
        Kind::DiskActivity => speed(p.read + p.written),
        Kind::Battery => p.battery.map_or("…".into(), |b| format!("{b:.0}%")),
        Kind::Heat => p.celsius.map_or("…".into(), celsius),
    }
}

/// The right end of a menu bar with the chosen items, about as they will look.
fn menu_bar(ui: &mut Ui, s: &Settings, now: &Point) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(
        rect,
        12,
        mix(t.card, t.accent(), if t.dark { 0.13 } else { 0.1 }),
    );
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 30.0));
    let round = egui::CornerRadius {
        nw: 12,
        ne: 12,
        ..egui::CornerRadius::ZERO
    };
    p.rect_filled(
        bar,
        round,
        mix(t.card, t.ink, if t.dark { 0.12 } else { 0.06 }),
    );
    let font = egui::FontId::proportional(12.5);
    let mut x = bar.right() - 14.0;
    let y = bar.center().y;
    let clock = crate::format::clock(store::now());
    x = p
        .text(pos2(x, y), Align2::RIGHT_CENTER, clock, font.clone(), t.ink)
        .left()
        - 16.0;
    for symbol in ["magnifyingglass", "wifi"] {
        icons::paint(ui, symbol, pos2(x - 7.0, y), 12.5, t.ink);
        x -= 30.0;
    }
    for item in s.menu.iter().rev() {
        if item.number {
            let text = figure_of(item.kind, now);
            x = p
                .text(pos2(x, y), Align2::RIGHT_CENTER, text, font.clone(), t.ink)
                .left()
                - 5.0;
        }
        icons::paint(ui, look(item.kind).0, pos2(x - 8.0, y), 12.5, t.ink);
        x -= 32.0;
        if x < bar.left() + 20.0 {
            break;
        }
    }
    let text = if s.menu.is_empty() {
        "No items. The history and the alerts still go on"
    } else {
        "About how it looks"
    };
    let at = pos2(rect.center().x, bar.bottom() + 22.0);
    p.text(at, Align2::CENTER_CENTER, text, theme::small_font(), t.ink2);
}

fn menu_items(ui: &mut Ui, s: &mut Settings, now: &Point) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.label(theme::strong("Menu bar").size(14.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let choices = Settings::SECONDS.map(|n| (format!("{n} s"), n == s.seconds));
            if let Some(i) = theme::segments(ui, &choices) {
                s.seconds = Settings::SECONDS[i];
            }
            ui.label(theme::small(ui, "New figures every"));
        });
    });
    ui.add_space(6.0);
    menu_bar(ui, s, now);
    ui.add_space(8.0);
    theme::inner_columns(ui, 2, |ui, half| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for kind in Kind::ALL.into_iter().skip(half * 4).take(4) {
            let at = s.menu.iter().position(|i| i.kind == kind);
            let (symbol, hue) = look(kind);
            option_row(
                ui,
                symbol,
                t.hue(hue),
                kind.label(),
                &figure_of(kind, now),
                |ui| {
                    let mut on = at.is_some();
                    if theme::switch(ui, &mut on, kind.label()).changed() {
                        match at {
                            Some(at) => drop(s.menu.remove(at)),
                            None => s.menu.push(Item { kind, number: true }),
                        }
                        // Always in the order of the list.
                        s.menu
                            .sort_by_key(|i| Kind::ALL.iter().position(|k| *k == i.kind));
                    }
                    if let Some(item) = s.menu.iter_mut().find(|i| i.kind == kind) {
                        ui.add_space(4.0);
                        ui.label(theme::small(ui, "Number"));
                        theme::tick(ui, &mut item.number, true, "With its number");
                    }
                },
            );
        }
    });
    ui.add_space(GAP);
    ui.label(theme::small(
        ui,
        "Click an item in the menu bar for details. On a Mac with a notch, too many items hide each other.",
    ));
}

fn alerts(ui: &mut Ui, s: &mut Settings) {
    let t = theme(ui);
    theme::section(ui, "Tell me when", "As a notification of macOS");
    let a = &mut s.alerts;
    let list = [
        (
            &mut a.low_disk,
            "internaldrive.fill",
            Hue::Blue,
            "The disk is almost full",
            "Less than 5% is free",
        ),
        (
            &mut a.worn_disk,
            "exclamationmark.shield.fill",
            Hue::Yellow,
            "The SSD wears out",
            "A problem, or 90% of its life used",
        ),
        (
            &mut a.memory,
            "memorychip.fill",
            Hue::Aqua,
            "Memory is almost used up",
            "Critical pressure for a minute",
        ),
        (
            &mut a.growth,
            "chart.line.uptrend.xyaxis",
            Hue::Aqua,
            "An app takes more and more memory",
            "It grew for hours, once a day per app",
        ),
        (
            &mut a.heat,
            "thermometer.high",
            Hue::Red,
            "The Mac is hot and slows down",
            "macOS reports it for a minute",
        ),
        (
            &mut a.drain,
            "bolt.fill",
            Hue::Violet,
            "An app drains the battery",
            "A core busy for 10 minutes on battery",
        ),
        (
            &mut a.battery_low,
            "battery.25percent",
            Hue::Green,
            "The battery is at 20%",
            "macOS itself warns at 10%",
        ),
        (
            &mut a.battery_80,
            "battery.75percent",
            Hue::Green,
            "The battery has charged to 80%",
            "To unplug it and spare the battery",
        ),
    ];
    let mut halves = [Vec::new(), Vec::new()];
    for (i, row) in list.into_iter().enumerate() {
        halves[i % 2].push(row);
    }
    theme::inner_columns(ui, 2, |ui, half| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (on, symbol, hue, name, detail) in &mut halves[half] {
            option_row(ui, symbol, t.hue(*hue), name, detail, |ui| {
                theme::switch(ui, on, name);
            });
        }
    });
    ui.add_space(6.0);
}
