//! The battery, and the sensors for heat, fans and power.

use eframe::egui::{self, Ui};
use live::{Charge, Thermal};
use store::AppUse;

use super::App;
use super::chart::{self, Chart, Range, Series, chart, fact};
use super::feed::Point;
use super::live_pages::{battery_texts, sum_list};
use super::overview::fixed;
use super::theme::{self, Status, theme};
use crate::format::{celsius, count, minutes, watts, work};

/// Watt hours of the energy that apps used, from joules.
fn energy(joules: f64) -> String {
    let hours = joules / 3600.0;
    if hours < 0.1 { format!("{:.0} mWh", hours * 1e3) } else { format!("{hours:.1} Wh") }
}

fn degrees(share: f64) -> String {
    format!("{share:.0}%")
}

impl App {
    pub fn battery_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Battery", "");
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else { return chart::wait(ui) };
        if let Some(b) = &now.battery {
            let health = live.official_health.unwrap_or_else(|| b.health_percent());
            let (percent, help) = battery_texts(now);
            theme::columns(ui, 4, |ui, i| match i {
                0 => theme::tile(ui, "Charge", &percent, &help),
                1 => match b.charge {
                    Charge::OnBattery => {
                        theme::tile(ui, "The Mac uses", &watts(-b.watts), "From the battery");
                    }
                    Charge::Charging => theme::tile(ui, "Charging with", &watts(b.watts), "Into the battery"),
                    _ => theme::tile(ui, "Battery power", &watts(b.watts.abs()), "Runs on the charger"),
                },
                2 => {
                    let help = if health < 80 { "Below 80%, Apple suggests service" } else { "Of the capacity when new" };
                    theme::tile(ui, "Health", &format!("{health}%"), help);
                }
                _ => {
                    let help = format!("of {} expected", b.cycles_expected);
                    theme::tile(ui, "Charge cycles", &b.cycles.to_string(), &help);
                }
            });
            ui.add_space(4.0);
        } else {
            theme::notice(ui, Status::Good, "This Mac has no battery.", None);
        }
        self.range_choice(ui);
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            // Within minutes the charge hardly moves, so the power tells more.
            if self.range == Range::Now {
                ui.label(theme::strong("Power that the Mac uses"));
                let series = [Series { name: "Power", color: theme(ui).series[0], value: |p| p.watts }];
                let c = Chart { id: "battery-power", top: None, least: 10.0, text: watts };
                chart(ui, self.range, &past, &self.charted.points, &c, &series);
            } else {
                ui.label(theme::strong("Charge"));
                let series = [Series { name: "Charge", color: theme(ui).series[0], value: |p| p.battery }];
                let c = Chart { id: "battery", top: Some(100.0), least: 100.0, text: degrees };
                chart(ui, self.range, &past, &self.charted.points, &c, &series);
            }
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            ui.label(theme::strong("Keeps the Mac awake now"));
            if live.awake.is_empty() {
                ui.label(theme::small(ui, "Nothing. It may sleep when you leave it."));
            }
            for (name, a) in &live.awake {
                let what = if a.display { "display and Mac" } else { "Mac" };
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.add(egui::Label::new(theme::small(ui, format!("{what}: {}", a.reason))).truncate());
                });
            }
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            let title = format!("Processor energy by app {}", self.range.use_label());
            let detail = |a: &AppUse| format!("{} of processor time", work(a.cpu));
            sum_list(ui, &self.charted.used, &title, |a| a.energy, energy, detail);
            ui.label(theme::small(ui, "macOS tells this only for your own programs."));
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            ui.label(theme::strong("Bluetooth devices"));
            match &live.devices {
                None => chart::wait(ui),
                Some(d) if d.is_empty() => {
                    ui.label(theme::small(ui, "None is connected."));
                }
                Some(devices) => {
                    for d in devices {
                        let parts: Vec<String> = d
                            .charge
                            .iter()
                            .map(|(part, percent)| format!("{part} {percent}%").trim().to_owned())
                            .collect();
                        let text = if parts.is_empty() { "does not tell its charge".into() } else { parts.join(", ") };
                        fact(ui, &d.name, format!("{}: {text}", d.kind));
                    }
                }
            }
        });
        if let Some(b) = &now.battery {
            ui.add_space(4.0);
            theme::card(ui, |ui| {
                ui.label(theme::strong("Details"));
                fact(ui, "Charge now", format!("{} mAh", b.now_mah));
                fact(ui, "Charge when full", format!("{} mAh", b.full_mah));
                fact(ui, "When new", format!("{} mAh", b.design_mah));
                fact(ui, "Voltage", format!("{:.2} V", b.volts));
                let heat = now.sensors.as_ref().and_then(|s| s.at(live::Place::Battery));
                if let Some(c) = b.celsius.or(heat.map(|h| h.mean)) {
                    fact(ui, "Temperature", celsius(c));
                }
                if let Some(m) = b.minutes {
                    fact(ui, "Time", minutes(m));
                }
                let mode = if live::battery::low_power_mode() { "On" } else { "Off" };
                fact(ui, "Low Power Mode", mode);
            });
        }
    }

    pub fn sensors_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Sensors", "Temperatures, fans and power. The app reads them and controls nothing.");
        let feed = self.feed.clone();
        let live = feed.live();
        let Some((now, s)) = live.now.as_ref().and_then(|n| Some((n, n.sensors.as_ref()?))) else {
            return chart::wait(ui);
        };
        let (state, text) = match now.thermal {
            Thermal::Fine => (Status::Good, "The heat is fine. macOS runs at full speed."),
            Thermal::Warm => (Status::Good, "The Mac is warm. macOS puts off some work in the background."),
            Thermal::Hot => (Status::Warning, "The Mac is hot. macOS slows it down to cool off."),
            Thermal::Critical => (Status::Critical, "The Mac is too hot. Quit what keeps it busy."),
        };
        theme::notice(ui, state, text, None);
        self.range_choice(ui);
        let past: Vec<Point> = live.past.iter().copied().collect();
        let color = theme(ui).series[0];
        theme::columns(ui, 2, |ui, i| {
            theme::card(ui, |ui| {
                let (title, c, series) = if i == 0 {
                    let series = Series { name: "Processor", color, value: |p| p.celsius };
                    ("Heat of the processor", Chart { id: "heat", top: Some(110.0), least: 110.0, text: celsius }, series)
                } else {
                    let series = Series { name: "Power", color, value: |p| p.watts };
                    ("Power of the whole Mac", Chart { id: "power", top: None, least: 20.0, text: watts }, series)
                };
                ui.label(theme::strong(title));
                chart(ui, self.range, &past, &self.charted.points, &c, &[series]);
            });
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            ui.label(theme::strong("Temperatures"));
            for h in &s.heat {
                ui.horizontal(|ui| {
                    fixed(ui, 60.0, theme::strong(celsius(h.mean)));
                    theme::bar(ui, 160.0, (h.mean / 110.0) as f32, color);
                    ui.label(h.place.label());
                    let sensors = count(h.sensors, "sensor", "sensors");
                    ui.label(theme::small(ui, format!("{sensors}, hottest {}", celsius(h.hottest))));
                });
            }
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            ui.label(theme::strong("Fans"));
            if s.fans.is_empty() {
                ui.label(theme::small(ui, "This Mac has none, or keeps them to itself."));
            }
            for (i, f) in s.fans.iter().enumerate() {
                ui.horizontal(|ui| {
                    fixed(ui, 60.0, theme::strong(format!("{:.0} rpm", f.rpm)));
                    theme::bar(ui, 160.0, (f.rpm / f.most.max(1.0)) as f32, color);
                    ui.label(format!("Fan {}", i + 1));
                    let range = format!("from {:.0} to {:.0} rpm", f.least, f.most);
                    ui.label(theme::small(ui, range));
                });
            }
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            ui.label(theme::strong("Power by part"));
            let p = now.power.unwrap_or_default();
            let hidden = "Not told by this version of macOS";
            let part = |w: Option<f64>| w.map_or(hidden.into(), watts);
            fact(ui, "Whole Mac", s.total_watts.map_or("Unknown".into(), watts));
            fact(ui, "Processor", part(p.cpu));
            fact(ui, "Graphics", part(p.gpu));
            fact(ui, "Memory", part(p.memory));
            if let Some(w) = p.neural {
                fact(ui, "Neural Engine", watts(w));
            }
            if let Some(w) = s.charger_watts {
                fact(ui, "From the charger", watts(w));
            }
        });
    }
}
