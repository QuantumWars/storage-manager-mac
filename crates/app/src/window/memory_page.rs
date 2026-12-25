//! Memory: is there enough, who uses it, and who keeps growing.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, Sense, Ui, Vec2, vec2};
use memory::{Pressure, System};
use objc2_app_kit::NSRunningApplication;

use super::chart::{Chart, Range, Series, chart, dot};
use super::feed::Point;
use super::live_pages::{Row, app_row, big_dial};
use super::paint::mix;
use super::theme::{self, Hue, Status, theme};
use super::treemap::layout;
use super::{App, icons};
use crate::format::{count, memory, span};

const GB: f64 = 1_073_741_824.0;
const APPS_SHOWN: usize = 25;
/// An app may wait that long for an answer about unsaved work.
pub const PATIENCE: Duration = Duration::from_secs(120);

fn advice(s: &System) -> (Status, String) {
    let swap = match s.swap_used {
        0..100_000_000 => String::new(),
        used => format!(" {} was moved to the disk.", memory(used)),
    };
    match s.pressure {
        Pressure::Normal => (
            Status::Good,
            format!(
                "Memory is fine. A high number for used memory is normal, since macOS keeps \
                 files at hand and drops them when an app needs the room.{swap}"
            ),
        ),
        Pressure::Warning => (
            Status::Warning,
            format!(
                "Memory is tight, and the Mac may slow down.{swap} Close windows or tabs of the \
                 largest app below, or quit it."
            ),
        ),
        Pressure::Critical => (
            Status::Critical,
            format!("Memory is almost used up.{swap} Quit the largest app below."),
        ),
    }
}

/// Apps that a person opened and may quit. Parts of macOS stay out.
pub fn may_quit(name: &str, path: &Path, is_app: bool) -> bool {
    let places = ["/Applications", "/System/Applications"];
    let home = crate::paths::home().join("Applications");
    is_app
        && name != "Storage Manager"
        && (places.iter().any(|p| path.starts_with(p)) || path.starts_with(home))
}

pub fn can_quit(app: &memory::App) -> bool {
    may_quit(&app.name, &app.path, app.is_app)
}

impl App {
    fn read_history(&mut self) {
        let now = store::now();
        if now - self.growth_at < 30 {
            return;
        }
        self.growth_at = now;
        let Some(store) = &self.store else { return };
        self.samples = store.memory_since(now - 86_400).unwrap_or_default();
        let apps = store.apps_since(now - 86_400).unwrap_or_default();
        self.growth = apps
            .into_iter()
            .filter_map(|(app, s)| Some((app, memory::growth(&s)?)))
            .collect();
    }

    pub fn memory_page(&mut self, ui: &mut Ui) {
        self.read_history();
        theme::title(
            ui,
            "Memory",
            "Is there enough, who uses it, and who keeps growing",
        );
        self.quit_card(ui);
        let Some(m) = self.memory.take() else {
            theme::spinner(ui);
            return;
        };
        let s = &m.system;
        let t = theme(ui);
        let color = t.hue(Hue::Aqua);
        theme::split(ui, 0.32, |ui, i| {
            const HEIGHT: f32 = 268.0;
            if i == 0 {
                return theme::card_h(ui, HEIGHT, |ui| {
                    theme::label_with_symbol(ui, "memorychip.fill", color, "Used");
                    let share = s.used() as f64 / s.total.max(1) as f64;
                    let under = format!("of {}", memory(s.total));
                    big_dial(ui, 168.0, share, color, &memory(s.used()), &under);
                    let state = advice(s).0;
                    let text = format!("Pressure {}", s.pressure.label().to_lowercase());
                    let width =
                        theme::text_width(ui, &text, egui::FontId::proportional(13.0)) + 22.0;
                    ui.horizontal(|ui| {
                        ui.add_space((ui.available_width() - width) / 2.0);
                        theme::status(ui, state, &text);
                    });
                });
            }
            theme::card_h(ui, HEIGHT, |ui| {
                theme::section(ui, "What is in it", "");
                memory_parts(ui, s);
                ui.add_space(10.0);
                ui.label(theme::small(ui, advice(s).1));
            });
        });
        theme::card(ui, |ui| {
            theme::section(
                ui,
                "The largest apps",
                "With all of their helpers. The area shows the size",
            );
            apps_map(ui, &m.apps);
        });
        theme::card(ui, |ui| self.memory_chart(ui, s.total));
        theme::card(ui, |ui| self.apps_list(ui, &m.apps));
        self.memory = Some(m);
        ui.ctx().request_repaint_after(Duration::from_secs(2));
    }

    fn memory_chart(&self, ui: &mut Ui, total: u64) {
        theme::section(ui, "Used memory", "Up to 24 hours back");
        let points: Vec<Point> = self
            .samples
            .iter()
            .map(|s| Point {
                at: s.at as f64,
                memory: s.used as f64 / GB,
                ..Point::default()
            })
            .collect();
        let color = theme(ui).hue(Hue::Aqua);
        let series = [Series {
            name: "Used",
            color,
            value: |p| Some(p.memory),
        }];
        let text = |gb: f64| {
            if gb.fract() == 0.0 {
                format!("{gb:.0} GB")
            } else {
                format!("{gb:.1} GB")
            }
        };
        let top = Some(total as f64 / GB);
        let c = Chart {
            height: 190.0,
            top,
            least: 1.0,
            text,
            mirror: false,
        };
        chart(ui, Range::Day, &[], &points, &c, &series);
    }

    fn apps_list(&mut self, ui: &mut Ui, apps: &[memory::App]) {
        theme::section(ui, "All apps", "");
        let color = theme(ui).hue(Hue::Aqua);
        let largest = apps.first().map_or(1, |a| a.footprint.max(1));
        ui.spacing_mut().item_spacing.y = 0.0;
        for app in apps.iter().take(APPS_SHOWN) {
            let mut detail = count(app.processes.len(), "process", "processes");
            let growth = self.growth.get(&app.name);
            if let Some(g) = growth {
                let grew = format!(
                    "Grew from {} to {} in {}",
                    memory(g.from),
                    memory(g.to),
                    span(g.seconds)
                );
                detail = format!("{detail}. {grew}");
            }
            let row = Row {
                name: &app.name,
                path: Some(&app.path),
                text: memory(app.footprint),
                share: app.footprint as f32 / largest as f32,
                detail: &detail,
            };
            app_row(ui, &row, color, |ui| {
                if can_quit(app) {
                    if theme::icon_button(ui, "xmark", "Quit this app…") {
                        self.quit = Some((app.clone(), false));
                    }
                    if theme::icon_button(ui, "arrow.clockwise", "Restart this app…") {
                        self.quit = Some((app.clone(), true));
                    }
                } else {
                    ui.add_space(60.0);
                }
                if growth.is_some() {
                    let state = Status::Warning;
                    let sign = icons::symbol(ui, state.symbol(), 20.0, 13.0, state.color());
                    sign.on_hover_text("It keeps growing. A restart gives the memory back");
                } else {
                    ui.add_space(24.0);
                }
            });
        }
    }

    pub fn quit_dialog(&mut self, ctx: &egui::Context) {
        let Some((app, again)) = self.quit.clone() else {
            return;
        };
        let verb = if again { "Restart" } else { "Quit" };
        let mut close = false;
        theme::dialog(ctx, "quit", 360.0, |ui| {
            ui.horizontal(|ui| {
                icons::file(ui, &app.path, 44.0);
                ui.label(theme::display(format!("{verb} {}?", app.name), 19.0));
            });
            ui.add_space(4.0);
            ui.label("The app can still ask you to save your work, as when you quit it yourself.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if theme::main_button(ui, verb, true) && self.shoot.is_none() {
                    if quit(&app, again).is_none() {
                        self.error = Some(format!("{} could not be asked to quit", app.name));
                    }
                    close = true;
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
            });
        });
        if close {
            self.quit = None;
        }
    }
}

/// The memory as a wall of chips, each in the color of what is in it.
fn memory_parts(ui: &mut Ui, s: &System) {
    const ROWS: usize = 6;
    let t = theme(ui);
    let color = t.hue(Hue::Aqua);
    let parts = [
        ("Apps", s.app, color, "What open apps hold"),
        (
            "System",
            s.wired,
            t.hue(Hue::Violet),
            "macOS itself. It can't be moved away",
        ),
        (
            "Compressed",
            s.compressed,
            t.hue(Hue::Orange),
            "Packed to make room",
        ),
        (
            "Files at hand",
            s.cached,
            mix(t.track, t.ink, 0.22),
            "Given up at once when an app needs room",
        ),
        ("Free", s.free, t.track, "Not in use at all"),
    ];
    let all: u64 = parts.iter().map(|p| p.1).sum::<u64>().max(1);
    let width = ui.available_width();
    let columns = (width / 15.0).floor() as usize;
    let step = width / columns as f32;
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROWS as f32 * step), Sense::hover());
    let cells = ROWS * columns;
    let mut ends = Vec::new();
    let mut sum = 0;
    for p in &parts {
        sum += p.1;
        ends.push((sum as f64 / all as f64 * cells as f64).round() as usize);
    }
    let part_of = |cell: usize| {
        ends.iter()
            .position(|end| cell < *end)
            .unwrap_or(parts.len() - 1)
    };
    // Chips fill column by column, so that a part is one block.
    let at = |pos: egui::Pos2| {
        let (x, y) = (
            ((pos.x - rect.left()) / step) as usize,
            ((pos.y - rect.top()) / step) as usize,
        );
        part_of((x * ROWS + y).min(cells - 1))
    };
    let on = response.hover_pos().map(at);
    let shown = (theme::appear(ui) * cells as f32) as usize;
    for cell in 0..cells {
        let corner = rect.min + vec2((cell / ROWS) as f32, (cell % ROWS) as f32) * step;
        let chip = Rect::from_min_size(corner, Vec2::splat(step)).shrink(1.4);
        let part = part_of(cell);
        let color = if cell < shown { parts[part].2 } else { t.track };
        let quiet = on.is_some_and(|on| on != part);
        ui.painter().rect_filled(
            chip,
            3,
            if quiet {
                mix(color, t.card, 0.6)
            } else {
                color
            },
        );
    }
    if let Some(on) = on {
        let (name, bytes, _, help) = parts[on];
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(theme::strong(format!("{name}, {}", memory(bytes))));
            ui.label(theme::small(ui, help));
        });
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        for (name, bytes, color, _) in parts {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    dot(ui, color);
                    ui.label(theme::small(ui, name));
                });
                theme::figure(ui, &memory(bytes), 15.0);
            });
            ui.add_space(10.0);
        }
    });
}

/// The apps as areas, with their icons.
fn apps_map(ui: &mut Ui, apps: &[memory::App]) {
    const SHOWN: usize = 18;
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 250.0), Sense::hover());
    let shown: Vec<&memory::App> = apps
        .iter()
        .filter(|a| a.footprint > 0)
        .take(SHOWN)
        .collect();
    let sizes: Vec<u64> = shown.iter().map(|a| a.footprint).collect();
    let color = t.hue(Hue::Aqua);
    let largest = sizes.first().copied().unwrap_or(1) as f32;
    for (app, cell) in shown.iter().zip(layout(rect.expand(1.5), &sizes)) {
        let cell = cell.shrink(1.5);
        let id = ui.scope_id().with(("app", &app.name));
        let response = ui.interact(cell, id, Sense::hover());
        let strength = 0.22 + 0.5 * (app.footprint as f32 / largest).sqrt();
        let lit = if response.hovered() { 0.1 } else { 0.0 };
        ui.painter()
            .rect_filled(cell, 8, mix(t.card, color, strength + lit));
        let side = (cell.size().min_elem() * 0.42).clamp(16.0, 56.0);
        let inner = cell.shrink(8.0);
        let bytes = memory(app.footprint);
        // A smaller icon leaves room for the name.
        let side = side.min(inner.height() - 33.0);
        if inner.width() > 50.0 && side >= 14.0 {
            let place = Rect::from_min_size(inner.min, Vec2::splat(side));
            icons::paint_program(ui, &app.name, Some(&app.path), place);
            let line = |y: f32| {
                Rect::from_min_size(egui::pos2(inner.left(), y), vec2(inner.width(), 16.0))
            };
            theme::cut_text(
                ui,
                line(inner.bottom() - 31.0),
                &app.name,
                theme::bold_font(if side > 24.0 { 12.5 } else { 11.0 }),
                t.ink,
            );
            theme::cut_text(
                ui,
                line(inner.bottom() - 15.0),
                &bytes,
                theme::small_font(),
                t.ink,
            );
        } else {
            let side = (cell.size().min_elem() * 0.6).clamp(12.0, 32.0);
            let place = Rect::from_center_size(cell.center(), Vec2::splat(side));
            icons::paint_program(ui, &app.name, Some(&app.path), place);
        }
        response.on_hover_text(format!("{}, {bytes}", app.name));
    }
}

/// The main process of an app is the one whose program is directly in it.
fn main_process(app: &memory::App) -> Option<&memory::Process> {
    let programs = app.path.join("Contents/MacOS");
    app.processes
        .iter()
        .find(|p| p.path.parent() == Some(&programs))
}

/// Asks the app to quit, as the Quit command in its menu does. Gives the number of
/// its process, if it could be asked.
pub fn quit(app: &memory::App, again: bool) -> Option<i32> {
    let main = main_process(app)?;
    let pid = main.pid;
    // The list may be some seconds old, and macOS uses numbers again.
    if memory::path_of(pid).as_ref() != Some(&main.path) {
        return None;
    }
    let running = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    if !running.terminate() {
        return None;
    }
    if again {
        let path = app.path.clone();
        std::thread::spawn(move || open_when_gone(pid, &path));
    }
    Some(pid)
}

pub fn is_open(pid: i32) -> bool {
    // SAFETY: signal 0 only asks if the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Opens the app again once it quit. If it waits for an answer for too long, or
/// the person cancels, it just goes on running.
fn open_when_gone(pid: i32, path: &Path) {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(300));
        if !is_open(pid) {
            let _ = std::process::Command::new("/usr/bin/open")
                .arg(path)
                .spawn();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p storage-manager really_quits -- --ignored`
    #[test]
    #[ignore = "opens and quits an app that comes with macOS"]
    fn it_really_quits_and_restarts_an_app() {
        let open_now = |path: &Path| {
            let apps = memory::apps(memory::processes());
            apps.into_iter()
                .find(|a| a.path == path && main_process(a).is_some())
        };
        // Never one that the person uses.
        let path = ["Dictionary", "Chess", "Calculator"]
            .map(|name| Path::new("/System/Applications").join(format!("{name}.app")))
            .into_iter()
            .find(|path| path.exists() && open_now(path).is_none())
            .expect("all of them are open");
        let find = || open_now(&path);
        let wait = |what: &dyn Fn() -> bool| {
            (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(200));
                what()
            })
        };
        let open = std::process::Command::new("/usr/bin/open")
            .args(["-g", "-j"])
            .arg(&path)
            .status();
        assert!(open.unwrap().success() && wait(&|| find().is_some()));
        std::thread::sleep(Duration::from_secs(2));

        // A list that names another program for this number is out of date.
        let mut old = find().unwrap();
        old.processes
            .iter_mut()
            .for_each(|p| p.path = path.join("Contents/MacOS/Other"));
        assert_eq!(quit(&old, false), None);

        let first = quit(&find().unwrap(), true).unwrap();
        assert!(wait(&|| !is_open(first)), "it did not quit");
        assert!(wait(&|| find().is_some()), "it did not open again");
        std::thread::sleep(Duration::from_secs(2));
        let second = quit(&find().unwrap(), false).unwrap();
        assert!(second != first && wait(&|| !is_open(second)));
    }

    #[test]
    fn parts_of_macos_can_not_be_quit() {
        let app = |path: &str| memory::App {
            name: "X".into(),
            path: path.into(),
            is_app: true,
            processes: Vec::new(),
            footprint: 0,
        };
        assert!(can_quit(&app("/Applications/Slack.app")));
        assert!(!can_quit(&app("/System/Library/CoreServices/Finder.app")));
        assert!(!can_quit(&app("/System/Library/CoreServices/Dock.app")));
        let own = memory::App {
            name: "Storage Manager".into(),
            ..app("/Applications/S.app")
        };
        assert!(!can_quit(&own));
    }
}
