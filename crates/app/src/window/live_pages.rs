//! The pages about what happens now: all at a glance, the processor, the disk's
//! traffic and the network.

use eframe::egui::{self, Ui};
use live::Snapshot;
use live::usage::{self, Counts};
use store::AppUse;

use super::chart::{self, Chart, Series, chart, fact, spark};
use super::feed::{Live, Point};
use super::memory_page::can_quit;
use super::overview::fixed;
use super::theme::{self, Status, theme};
use super::{App, Page};
use crate::format::{celsius, clock, count, date, memory, minutes, percent, size, speed, watts, work};

const APPS_SHOWN: usize = 12;

/// Joins the parts of an app that the memory page knows how to quit.
fn as_memory_app(a: &usage::App) -> memory::App {
    let process = |pid: &i32| {
        Some(memory::Process { pid: *pid, path: memory::path_of(*pid)?, footprint: None })
    };
    memory::App {
        name: a.name.clone(),
        path: a.path.clone(),
        is_app: a.is_app,
        processes: a.pids.iter().filter_map(process).collect(),
        footprint: 0,
    }
}

/// One line of the list of apps.
struct Row<'a> {
    text: String,
    share: f64,
    name: &'a str,
    detail: String,
    app: Option<&'a usage::App>,
}

fn rows(ui: &mut Ui, rows: &[Row], quit: &mut Option<(memory::App, bool)>) {
    let color = theme(ui).series[0];
    for row in rows {
        ui.horizontal(|ui| {
            ui.set_height(22.0);
            fixed(ui, 74.0, theme::strong(&row.text));
            theme::bar(ui, 90.0, row.share as f32, color);
            let name = ui.add(egui::Label::new(row.name).truncate());
            if !row.detail.is_empty() {
                ui.label(theme::small(ui, &row.detail));
            }
            let Some(app) = row.app else { return };
            name.on_hover_text(app.path.display().to_string());
            if super::memory_page::may_quit(&app.name, &app.path, app.is_app) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link("Quit").clicked() {
                        let app = as_memory_app(app);
                        *quit = can_quit(&app).then_some((app, false));
                    }
                });
            }
        });
    }
}

/// The apps that use most of something now.
fn now_list(
    ui: &mut Ui,
    live: &Live,
    quit: &mut Option<(memory::App, bool)>,
    (title, nothing): (&str, &str),
    what: fn(&Counts) -> u64,
    text: fn(f64) -> String,
) {
    ui.label(theme::strong(title));
    if live.usage.seconds == 0.0 {
        return chart::wait(ui);
    }
    let seconds = live.usage.seconds;
    let top = live.usage.top(APPS_SHOWN, what);
    let most = top.first().map_or(1, |a| what(&a.used)) as f64;
    let list: Vec<Row> = top
        .iter()
        .map(|a| Row {
            text: text(what(&a.used) as f64 / seconds),
            share: what(&a.used) as f64 / most,
            name: &a.name,
            detail: String::new(),
            app: Some(a),
        })
        .collect();
    if list.is_empty() {
        ui.label(theme::small(ui, nothing));
    }
    rows(ui, &list, quit);
}

/// The apps that used most of something over days.
pub fn sum_list(
    ui: &mut Ui,
    used: &[AppUse],
    title: &str,
    what: fn(&AppUse) -> f64,
    text: fn(f64) -> String,
    detail: fn(&AppUse) -> String,
) {
    ui.label(theme::strong(title));
    let mut top: Vec<&AppUse> = used.iter().filter(|a| what(a) > 0.0).collect();
    top.sort_by(|a, b| what(b).total_cmp(&what(a)));
    top.truncate(APPS_SHOWN);
    if top.is_empty() {
        ui.label(theme::small(ui, "Nothing yet. The menu bar item adds this up while it runs."));
        return;
    }
    let most = what(top[0]);
    let list: Vec<Row> = top
        .iter()
        .map(|a| Row {
            text: text(what(a)),
            share: what(a) / most,
            name: &a.app,
            detail: detail(a),
            app: None,
        })
        .collect();
    rows(ui, &list, &mut None);
}

/// Nanoseconds of work in a second, as a share of one core.
fn core_share(ns: f64) -> String {
    percent(ns / 1e9)
}

/// What stands at the bottom of a tile.
enum Foot<'a> {
    /// Values, the least top of the scale, and how to write a value.
    Line(&'a [f64], f64, fn(f64) -> String),
    /// A share of a whole.
    Bar(f64),
}

/// A tile for the page Live. Tells if it was clicked.
fn glance(
    ui: &mut Ui,
    page: Page,
    (name, value, help): (&str, String, String),
    foot: &Foot,
) -> bool {
    let color = theme(ui).series[0];
    let card = ui.scope(|ui| {
        theme::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(name).color(theme(ui).ink2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::chevron(ui, false);
                });
            });
            ui.add(egui::Label::new(theme::strong(value).size(24.0)).truncate());
            ui.add(egui::Label::new(theme::small(ui, help)).truncate());
            ui.add_space(4.0);
            match foot {
                Foot::Line(values, top, text) => spark(ui, values, *top, color, *text),
                Foot::Bar(share) => {
                    ui.add_space(20.0);
                    let width = ui.available_width();
                    theme::bar(ui, width, *share as f32, color).on_hover_text(percent(*share));
                }
            }
        });
    });
    let id = ui.scope_id().with(("glance", name));
    let click = ui.interact(card.response.rect, id, egui::Sense::click());
    let hint = format!("Open {}", page.label());
    click.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked()
}

/// Leaves out moments when a figure was not read.
fn values(live: &Live, value: fn(&Point) -> Option<f64>) -> Vec<f64> {
    live.past.iter().filter_map(value).collect()
}

impl App {
    pub fn live_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Live", "What this Mac does right now. Click a tile for more.");
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else { return chart::wait(ui) };
        let mut go = None;
        theme::columns(ui, 3, |ui, i| {
            let mut tile = |ui: &mut Ui, page, texts, foot: Foot| {
                if glance(ui, page, texts, &foot) {
                    go = Some(page);
                }
                ui.add_space(4.0);
            };
            match i {
                0 => {
                    let c = &now.cpu;
                    let help = format!("Load average {:.1} on {} cores", c.average[0], c.cores.len());
                    let cpu = values(&live, |p| Some(p.cpu));
                    let texts = ("Processor", percent(c.load.into()), help);
                    tile(ui, Page::Processor, texts, Foot::Line(&cpu, 1.0, percent));

                    let help = format!(
                        "↓ {} read   ↑ {} written",
                        speed(now.disk.down),
                        speed(now.disk.up)
                    );
                    let both = values(&live, |p| Some(p.read + p.written));
                    let texts = ("Disk activity", speed(now.disk.down + now.disk.up), help);
                    tile(ui, Page::Activity, texts, Foot::Line(&both, 5e6, speed));

                    let (value, help) = heat_texts(now);
                    let heat = values(&live, |p| p.celsius);
                    let texts = ("Temperature", value, help);
                    tile(ui, Page::Sensors, texts, Foot::Line(&heat, 100.0, celsius));
                }
                1 => {
                    let g = now.gpu.unwrap_or_default();
                    let help = format!("{} of memory, {} cores", memory(g.memory), g.cores);
                    let gpu = values(&live, |p| Some(p.gpu));
                    let texts = ("Graphics", percent(g.load.into()), help);
                    tile(ui, Page::Processor, texts, Foot::Line(&gpu, 1.0, percent));

                    let help = format!("↓ {} in   ↑ {} out", speed(now.net.down), speed(now.net.up));
                    let both = values(&live, |p| Some(p.received + p.sent));
                    let texts = ("Network", speed(now.net.down + now.net.up), help);
                    tile(ui, Page::Network, texts, Foot::Line(&both, 2e5, speed));

                    let (value, help) = power_texts(now);
                    let power = values(&live, |p| p.watts);
                    let texts = ("Power", value, help);
                    tile(ui, Page::Sensors, texts, Foot::Line(&power, 30.0, watts));
                }
                _ => {
                    let used = live.past.back().map_or(0.0, |p| p.memory);
                    let help = self.memory.as_ref().map_or(String::new(), |m| {
                        let pressure = m.system.pressure.label().to_lowercase();
                        format!("Pressure {pressure}, {} in swap", memory(m.system.swap_used))
                    });
                    let past = values(&live, |p| Some(p.memory));
                    let texts = ("Memory", percent(used), help);
                    tile(ui, Page::Memory, texts, Foot::Line(&past, 1.0, percent));

                    let help = live.health.map_or(String::new(), |h| {
                        format!("The SSD used {}% of its life, {} °C", h.used_percent, h.celsius)
                    });
                    let free = scan::volume::free_now().unwrap_or(0);
                    let whole = self.data.as_ref().map_or(free, |d| d.ledger.size).max(1);
                    let used = 1.0 - free.min(whole) as f64 / whole as f64;
                    let texts = ("Free disk space", size(free), help);
                    tile(ui, Page::Overview, texts, Foot::Bar(used));

                    let (value, help) = battery_texts(now);
                    let left = now.battery.as_ref().map_or(0.0, |b| f64::from(b.percent) / 100.0);
                    tile(ui, Page::Battery, ("Battery", value, help), Foot::Bar(left));
                }
            }
        });
        theme::card(ui, |ui| {
            let texts = ("Busiest apps. 100% is one processor core.", "All quiet.");
            now_list(ui, &live, &mut self.quit, texts, |c| c.cpu, core_share);
        });
        if let Some(page) = go {
            self.page = page;
        }
    }

    pub fn processor_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Processor", &live::chip());
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else { return chart::wait(ui) };
        let c = &now.cpu;
        theme::columns(ui, 4, |ui, i| match i {
            0 => {
                let help = format!("apps {}, system {}", percent(c.user.into()), percent(c.system.into()));
                theme::tile(ui, "Processor", &percent(c.load.into()), &help);
            }
            1 => {
                let g = now.gpu.unwrap_or_default();
                theme::tile(ui, "Graphics", &percent(g.load.into()), &format!("{} cores", g.cores));
            }
            2 => {
                let ghz = |mhz: Option<f64>| {
                    mhz.map_or("Idle".into(), |m| format!("{:.1} GHz", m / 1e3))
                };
                let p = now.power.unwrap_or_default();
                let top = ghz(live.top_speeds[1]);
                theme::tile(ui, "Fast cores run at", &ghz(p.fast_mhz), &format!("of at most {top}"));
            }
            _ => {
                let started = live::cpu::started().unwrap_or(0);
                let ran = ((store::now() - started).max(0) / 60) as u32;
                let value = if ran < 2880 { minutes(ran) } else { format!("{} days", ran / 1440) };
                let since = format!("Since {}, {}", date(started), clock(started));
                theme::tile(ui, "Running for", &value, &since);
            }
        });
        ui.add_space(4.0);
        self.range_choice(ui);
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            let t = theme(ui);
            let series = [
                Series { name: "Processor", color: t.series[0], value: |p| Some(p.cpu) },
                Series { name: "Graphics", color: t.series[1], value: |p| Some(p.gpu) },
            ];
            let c = Chart { id: "processor", top: Some(1.0), least: 1.0, text: percent };
            chart(ui, self.range, &past, &self.charted.points, &c, &series);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| cores(ui, c));
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            let texts = ("Processor by app now. 100% is one core.", "All quiet.");
            now_list(ui, &live, &mut self.quit, texts, |c| c.cpu, core_share);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            let texts = ("Graphics by app now", "Nothing uses graphics.");
            now_list(ui, &live, &mut self.quit, texts, |c| c.gpu, core_share);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            let title = format!("Processor time by app {}", self.range.use_label());
            sum_list(ui, &self.charted.used, &title, |a| a.cpu, work, |_| String::new());
        });
    }

    pub fn activity_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Disk activity", "What goes to and from the built-in SSD, and how worn it is");
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else { return chart::wait(ui) };
        let health = live.health;
        theme::columns(ui, 4, |ui, i| match i {
            0 => theme::tile(ui, "Reading", &speed(now.disk.down), "All programs together"),
            1 => theme::tile(ui, "Writing", &speed(now.disk.up), "All programs together"),
            2 => {
                let used = health.map_or("Unknown".into(), |h| format!("{}%", h.used_percent));
                theme::tile(ui, "SSD life used", &used, "As the SSD counts it");
            }
            _ => {
                let written = health.map_or("Unknown".into(), |h| size(h.written));
                theme::tile(ui, "Written in total", &written, "Since the SSD was new");
            }
        });
        ui.add_space(4.0);
        self.range_choice(ui);
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            let t = theme(ui);
            let series = [
                Series { name: "Read", color: t.series[0], value: |p| Some(p.read) },
                Series { name: "Written", color: t.series[1], value: |p| Some(p.written) },
            ];
            let c = Chart { id: "disk", top: None, least: 1e6, text: speed };
            chart(ui, self.range, &past, &self.charted.points, &c, &series);
        });
        ui.add_space(4.0);
        if let Some(h) = health {
            theme::card(ui, |ui| {
                ui.label(theme::strong("Health of the SSD"));
                let (state, text) = match h {
                    h if h.warning || h.spare_percent < h.spare_least => {
                        (Status::Critical, "The SSD reports a problem. Make a backup now.")
                    }
                    h if h.used_percent >= 90 => {
                        (Status::Warning, "Most of its promised life is used. Keep a backup.")
                    }
                    _ => (Status::Good, "Fine. The SSD reports no problem."),
                };
                theme::status(ui, state, text);
                ui.add_space(4.0);
                theme::columns(ui, 2, |ui, i| {
                    if i == 0 {
                        fact(ui, "Spare blocks left", format!("{}%", h.spare_percent));
                        fact(ui, "Errors", h.errors.to_string());
                        fact(ui, "Temperature", format!("{} °C", h.celsius));
                    } else {
                        fact(ui, "Read in total", size(h.read));
                        fact(ui, "Time in use", count(h.hours_on as usize, "hour", "hours"));
                        let times = count(h.hard_stops as usize, "time", "times");
                        fact(ui, "Sudden power loss", times);
                    }
                });
            });
            ui.add_space(4.0);
        }
        theme::card(ui, |ui| {
            let title = format!("Written by app {}", self.range.use_label());
            let detail = |a: &AppUse| format!("read {}", size(a.read));
            sum_list(ui, &self.charted.used, &title, |a| a.written as f64, |b| size(b as u64), detail);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            let texts = ("Reads and writes by app now", "No app of yours uses the disk now.");
            now_list(ui, &live, &mut self.quit, texts, |c| c.read + c.written, speed);
        });
        ui.add_space(4.0);
        ui.label(theme::small(ui, "macOS counts reads and writes by app only for your own programs."));
    }

    pub fn network_page(&mut self, ui: &mut Ui) {
        theme::title(ui, "Network", "This app only reads counters. It sends nothing itself.");
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else { return chart::wait(ui) };
        let link = live.link.clone().flatten();
        let wifi = link.as_ref().and_then(|l| l.wifi.clone());
        let used = &self.charted.used;
        let total = |what: fn(&AppUse) -> u64| used.iter().map(what).sum::<u64>();
        let (received, sent) = (total(|a| a.received), total(|a| a.sent));
        theme::columns(ui, 4, |ui, i| match i {
            0 => theme::tile(ui, "Receiving", &speed(now.net.down), "All programs together"),
            1 => theme::tile(ui, "Sending", &speed(now.net.up), "All programs together"),
            2 => match &wifi {
                Some(w) => {
                    let help = format!("{} dBm on channel {}", w.signal, w.channel);
                    theme::tile(ui, "Wi-Fi signal", signal(w.signal), &help);
                }
                None if link.is_some() => theme::tile(ui, "Connection", "Cable", "Or a tunnel"),
                None => theme::tile(ui, "Connection", "None", "Not connected"),
            },
            _ => {
                let name = format!("Apps {}", self.range.use_label());
                let help = format!("↓ {}   ↑ {}", size(received), size(sent));
                theme::tile(ui, &name, &size(received + sent), &help);
            }
        });
        ui.add_space(4.0);
        self.range_choice(ui);
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            let t = theme(ui);
            let series = [
                Series { name: "Received", color: t.series[0], value: |p| Some(p.received) },
                Series { name: "Sent", color: t.series[1], value: |p| Some(p.sent) },
            ];
            let c = Chart { id: "network", top: None, least: 1e5, text: speed };
            chart(ui, self.range, &past, &self.charted.points, &c, &series);
        });
        ui.add_space(4.0);
        if let Some(l) = &link {
            theme::card(ui, |ui| {
                ui.label(theme::strong("Connection"));
                let or_none = |t: &Option<String>| t.clone().unwrap_or("None".into());
                fact(ui, "Address", or_none(&l.address));
                fact(ui, "IPv6 address", or_none(&l.address6));
                fact(ui, "Router", or_none(&l.router));
                fact(ui, "Name servers", l.name_servers.join(", "));
                fact(ui, "Interface", &l.interface);
                if let Some(w) = &l.wifi {
                    fact(ui, "Wi-Fi speed", format!("{:.0} Mbit/s at most now", w.rate));
                    fact(ui, "Noise", format!("{} dBm", w.noise));
                }
            });
            ui.add_space(4.0);
        }
        theme::card(ui, |ui| {
            let texts = ("Network by app now", "No app uses the network now.");
            now_list(ui, &live, &mut self.quit, texts, |c| c.received + c.sent, speed);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            let title = format!("Network by app {}", self.range.use_label());
            let detail = |a: &AppUse| format!("↓ {}   ↑ {}", size(a.received), size(a.sent));
            let what = |a: &AppUse| (a.received + a.sent) as f64;
            sum_list(ui, &self.charted.used, &title, what, |b| size(b as u64), detail);
        });
        ui.add_space(4.0);
        ui.label(theme::small(
            ui,
            "By app, connections that opened and closed between two looks are missed, so the real \
             numbers can be higher.",
        ));
    }
}

/// Words for a Wi-Fi signal in dBm.
fn signal(dbm: i64) -> &'static str {
    match dbm {
        -60.. => "Strong",
        -70..-60 => "Good",
        -80..-70 => "Weak",
        _ => "Very weak",
    }
}

fn heat_texts(now: &Snapshot) -> (String, String) {
    let Some(s) = &now.sensors else { return ("Unknown".into(), String::new()) };
    let heat = s.at(live::Place::Processor).map_or("Unknown".into(), |h| celsius(h.mean));
    let fans: Vec<String> = s.fans.iter().map(|f| format!("{:.0}", f.rpm)).collect();
    let fans = if fans.is_empty() { "No fans".into() } else { format!("Fans at {} rpm", fans.join(" and ")) };
    (heat, fans)
}

fn power_texts(now: &Snapshot) -> (String, String) {
    let total = now.sensors.as_ref().and_then(|s| s.total_watts);
    let graphics = now.power.and_then(|p| p.gpu);
    let help = graphics.map_or("The whole Mac".into(), |g| format!("The whole Mac. Graphics {}", watts(g)));
    (total.map_or("Unknown".into(), watts), help)
}

pub fn battery_texts(now: &Snapshot) -> (String, String) {
    use live::Charge;
    let Some(b) = &now.battery else { return ("None".into(), "This Mac has no battery".into()) };
    let help = match (b.charge, b.minutes) {
        (Charge::OnBattery, Some(m)) => format!("{} left", minutes(m)),
        (Charge::OnBattery, None) => "On battery".into(),
        (Charge::Charging, Some(m)) => format!("Full in {}", minutes(m)),
        (Charge::Charging, None) => "Charging".into(),
        (Charge::Full, _) => "Full and plugged in".into(),
        (Charge::Held, _) => "Plugged in, not charging".into(),
    };
    (format!("{}%", b.percent), help)
}

/// A bar for every core. The kinds stand apart, since macOS uses them differently.
fn cores(ui: &mut Ui, c: &live::Cpu) {
    let t = theme(ui);
    ui.label(theme::strong("Cores"));
    let kinds = [("Efficiency cores", true), ("Performance cores", false)];
    for (name, efficient) in kinds {
        let of_kind: Vec<f32> =
            c.cores.iter().filter(|c| c.efficient == efficient).map(|c| c.load).collect();
        if of_kind.is_empty() {
            continue;
        }
        ui.horizontal(|ui| {
            let left = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(egui::vec2(120.0, 20.0), left, |ui| {
                ui.set_width(120.0);
                ui.label(theme::small(ui, name));
            });
            let width = (ui.available_width() / 8.0 - 8.0).max(20.0);
            for load in of_kind {
                theme::bar(ui, width, load, t.series[0]).on_hover_text(percent(load.into()));
            }
        });
    }
    let [one, five, fifteen] = c.average;
    ui.label(theme::small(
        ui,
        format!(
            "On average {one:.1} programs wanted a core over 1 minute, {five:.1} over 5 and \
             {fifteen:.1} over 15. Above {} they have to wait.",
            c.cores.len()
        ),
    ));
}
