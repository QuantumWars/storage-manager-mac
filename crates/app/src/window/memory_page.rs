//! Memory: is there enough, who uses it, and who keeps growing.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::{self, Ui};
use egui_plot::{HoverPosition, Line, Plot, PlotPoints};
use memory::{Pressure, System};
use objc2_app_kit::NSRunningApplication;

use super::App;
use super::overview::fixed;
use super::theme::{self, Status, theme};
use crate::format::{clock, count, memory, span};

const GB: f64 = 1_073_741_824.0;
const APPS_SHOWN: usize = 25;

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
        self.growth =
            apps.into_iter().filter_map(|(app, s)| Some((app, memory::growth(&s)?))).collect();
    }

    pub fn memory_page(&mut self, ui: &mut Ui) {
        self.read_history();
        theme::title(ui, "Memory", "");
        let Some(m) = self.memory.take() else {
            theme::spinner(ui);
            return;
        };
        let s = &m.system;
        let (state, text) = advice(s);
        theme::notice(ui, state, &text, None);
        theme::columns(ui, 3, |ui, i| match i {
            0 => theme::tile(
                ui,
                "Pressure",
                s.pressure.label(),
                &format!("{}% available", s.available_percent),
            ),
            1 => theme::tile(ui, "Used", &memory(s.used()), &format!("of {}", memory(s.total))),
            _ => theme::tile(ui, "Swap", &memory(s.swap_used), "Memory moved to the disk"),
        });
        ui.add_space(4.0);
        let t = theme(ui);
        theme::card(ui, |ui| {
            let parts = [
                ("Apps", s.app, t.series[0]),
                ("System", s.wired, t.series[1]),
                ("Compressed", s.compressed, t.series[2]),
                ("Files kept at hand", s.cached, t.series[3]),
                ("Free", s.free, t.neutral),
            ];
            theme::split_bar(ui, &parts, memory);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| self.memory_chart(ui, s.total));
        ui.add_space(4.0);
        theme::card(ui, |ui| self.apps_list(ui, &m.apps));
        self.memory = Some(m);
        ui.ctx().request_repaint_after(Duration::from_secs(2));
    }

    fn memory_chart(&self, ui: &mut Ui, total: u64) {
        ui.label(theme::strong("Used memory, up to 24 hours back"));
        if self.samples.len() < 3 {
            ui.label(theme::small(
                ui,
                "The menu bar item takes a sample every minute. The chart starts after a few.",
            ));
            return;
        }
        let t = theme(ui);
        // A gap in the samples, such as a night asleep, is a gap in the line.
        let mut runs: Vec<Vec<[f64; 2]>> = vec![Vec::new()];
        let mut before = self.samples[0].at;
        for s in &self.samples {
            if s.at - before > 300 {
                runs.push(Vec::new());
            }
            before = s.at;
            if let Some(run) = runs.last_mut() {
                run.push([s.at as f64, s.used as f64 / GB]);
            }
        }
        let top = total as f64 / GB;
        Plot::new("memory")
            .height(150.0)
            .include_y(0.0)
            .include_y(top)
            .allow_drag(false)
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_axis_zoom_drag(false)
            .show_background(false)
            .show_grid([false, true])
            .x_grid_spacer(|input| super::chart::even_times(input.bounds))
            .x_axis_formatter(|mark, _| clock(mark.value as i64))
            .y_axis_formatter(|mark, _| format!("{:.0} GB", mark.value))
            .label_formatter(|at| match at {
                HoverPosition::NearDataPoint { position, .. } => {
                    Some(format!("{}\n{:.1} GB used", clock(position.x as i64), position.y))
                }
                HoverPosition::Elsewhere { .. } => None,
            })
            .show(ui, |plot| {
                for run in runs {
                    plot.line(
                        Line::new("Used", PlotPoints::from(run)).color(t.series[0]).width(2.0),
                    );
                }
            });
    }

    fn apps_list(&mut self, ui: &mut Ui, apps: &[memory::App]) {
        ui.label(theme::strong("Apps, with all of their helpers"));
        let t = theme(ui);
        let largest = apps.first().map_or(1, |a| a.footprint.max(1));
        for app in apps.iter().take(APPS_SHOWN) {
            ui.horizontal(|ui| {
                ui.set_height(24.0);
                fixed(ui, 64.0, theme::strong(memory(app.footprint)));
                theme::bar(ui, 110.0, app.footprint as f32 / largest as f32, t.series[0]);
                let processes = count(app.processes.len(), "process", "processes");
                ui.add(egui::Label::new(&app.name).truncate())
                    .on_hover_text(app.path.display().to_string());
                ui.label(theme::small(ui, processes));
                if let Some(g) = self.growth.get(&app.name) {
                    let text = format!(
                        "Grew from {} to {} in {}",
                        memory(g.from),
                        memory(g.to),
                        span(g.seconds)
                    );
                    theme::status(ui, Status::Warning, &text);
                }
                if can_quit(app) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.link("Quit").clicked() {
                            self.quit = Some((app.clone(), false));
                        }
                        if ui.link("Restart").clicked() {
                            self.quit = Some((app.clone(), true));
                        }
                    });
                }
            });
        }
    }

    pub fn quit_dialog(&mut self, ctx: &egui::Context) {
        let Some((app, again)) = self.quit.clone() else { return };
        let verb = if again { "Restart" } else { "Quit" };
        let mut close = false;
        theme::dialog(ctx, "quit", 360.0, |ui| {
            ui.label(theme::strong(format!("{verb} {}?", app.name)).size(16.0));
            ui.label("The app can still ask you to save your work, as when you quit it yourself.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if theme::main_button(ui, verb, true) {
                    if !quit(&app, again) {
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

/// The main process of an app is the one whose program is directly in it.
fn main_process(app: &memory::App) -> Option<i32> {
    let programs = app.path.join("Contents/MacOS");
    app.processes.iter().find(|p| p.path.parent() == Some(&programs)).map(|p| p.pid)
}

/// Asks the app to quit, as the Quit command in its menu does.
fn quit(app: &memory::App, again: bool) -> bool {
    let Some(pid) = main_process(app) else { return false };
    let Some(running) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
        return false;
    };
    let asked = running.terminate();
    if asked && again {
        let path = app.path.clone();
        std::thread::spawn(move || open_when_gone(pid, &path));
    }
    asked
}

/// Opens the app again once it quit. If it waits for an answer for too long, or
/// the person cancels, it just goes on running.
fn open_when_gone(pid: i32, path: &Path) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(300));
        // SAFETY: signal 0 only asks if the process exists.
        if unsafe { libc::kill(pid, 0) } != 0 {
            let _ = std::process::Command::new("/usr/bin/open").arg(path).spawn();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let own = memory::App { name: "Storage Manager".into(), ..app("/Applications/S.app") };
        assert!(!can_quit(&own));
    }
}
