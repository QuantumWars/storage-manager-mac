//! The pages about what happens now: all at a glance, the processor, the disk's
//! traffic and the network.

use std::path::Path;

use eframe::egui::{self, Align, Align2, Color32, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use live::Snapshot;
use live::usage::{self, Counts};
use store::AppUse;

use super::chart::{self, Chart, Series, chart, key, spark, sparks};
use super::feed::{Live, Point};
use super::memory_page::can_quit;
use super::overview::small_ring;
use super::paint::{capsule, dial, mix};
use super::theme::{self, Hue, Status, fact, theme};
use super::{App, Page, icons};
use crate::format::{
    celsius, clock, count, date, memory, minutes, percent, size, speed, watts, work,
};

const APPS_SHOWN: usize = 12;

/// Joins the parts of an app that the memory page knows how to quit.
fn as_memory_app(a: &usage::App) -> memory::App {
    let process = |pid: &i32| {
        Some(memory::Process {
            pid: *pid,
            path: memory::path_of(*pid)?,
            footprint: None,
        })
    };
    memory::App {
        name: a.name.clone(),
        path: a.path.clone(),
        is_app: a.is_app,
        processes: a.pids.iter().filter_map(process).collect(),
        footprint: 0,
    }
}

/// One line of a list of apps.
pub struct Row<'a> {
    pub name: &'a str,
    pub path: Option<&'a Path>,
    pub text: String,
    pub share: f32,
    pub detail: &'a str,
}

/// An app with its icon, a bar and a figure. `more` stands at the right.
pub fn app_row(ui: &mut Ui, row: &Row, color: Color32, more: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    if ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(
            rect.expand2(vec2(8.0, -1.0)),
            9,
            t.raised.gamma_multiply(0.6),
        );
    }
    let mut inside = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    icons::program(&mut inside, row.name, row.path, 26.0);
    let left = inside.cursor().left() + 2.0;
    inside.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        more(ui);
        let right = ui.cursor().right() - 2.0;
        let width = theme::text_width(ui, &row.text, theme::bold_font(13.0));
        ui.painter().text(
            pos2(right, rect.top() + 13.0),
            Align2::RIGHT_CENTER,
            &row.text,
            theme::bold_font(13.0),
            t.ink,
        );
        let mut name = Rect::from_min_max(
            pos2(left, rect.top() + 5.0),
            pos2(right - width - 12.0, rect.bottom()),
        );
        theme::cut_text(ui, name, row.name, egui::FontId::proportional(13.0), t.ink);
        if !row.detail.is_empty() {
            let after = theme::text_width(ui, row.name, egui::FontId::proportional(13.0)) + 10.0;
            name.min += vec2(after, 1.5);
            if name.width() > 20.0 {
                theme::cut_text(ui, name, row.detail, theme::small_font(), t.ink2);
            }
        }
        let bar = Rect::from_min_max(
            pos2(left, rect.bottom() - 13.0),
            pos2(right, rect.bottom() - 8.0),
        );
        capsule(
            ui.painter(),
            bar,
            row.share * theme::appear(ui),
            color,
            t.track,
        );
    });
    if let Some(path) = row.path {
        response.on_hover_text(path.display().to_string());
    }
}

/// The apps that use most of something now.
struct Now {
    title: &'static str,
    nothing: &'static str,
    hue: Hue,
    shown: usize,
    what: fn(&Counts) -> u64,
    /// A bar is full from here on, in units a second. Less is not much.
    full: f64,
    text: fn(f64) -> String,
}

fn now_list(ui: &mut Ui, live: &Live, quit: &mut Option<(memory::App, bool)>, l: &Now) {
    theme::section(ui, l.title, "");
    if live.usage.seconds == 0.0 {
        return chart::wait(ui);
    }
    let seconds = live.usage.seconds;
    let top = live.usage.top(l.shown, l.what);
    if top.is_empty() {
        ui.label(theme::small(ui, l.nothing));
    }
    let most = top
        .first()
        .map_or(0.0, |a| (l.what)(&a.used) as f64 / seconds)
        .max(l.full);
    let color = theme(ui).hue(l.hue);
    ui.spacing_mut().item_spacing.y = 0.0;
    for app in top {
        let used = (l.what)(&app.used) as f64 / seconds;
        let row = Row {
            name: &app.name,
            path: Some(&app.path),
            text: (l.text)(used),
            share: (used / most) as f32,
            detail: "",
        };
        app_row(ui, &row, color, |ui| {
            if super::memory_page::may_quit(&app.name, &app.path, app.is_app) {
                if theme::icon_button(ui, "xmark", "Quit this app…") {
                    let app = as_memory_app(app);
                    *quit = can_quit(&app).then_some((app, false));
                }
            } else {
                ui.add_space(30.0);
            }
        });
    }
}

/// The apps that used most of something over days.
pub struct Sum<'a> {
    pub title: &'a str,
    pub hue: Hue,
    pub what: fn(&AppUse) -> f64,
    pub text: fn(f64) -> String,
    pub detail: fn(&AppUse) -> String,
}

pub fn sum_list(ui: &mut Ui, used: &[AppUse], live: &Live, l: &Sum) {
    theme::section(ui, l.title, "");
    let mut top: Vec<&AppUse> = used.iter().filter(|a| (l.what)(a) > 0.0).collect();
    top.sort_by(|a, b| (l.what)(b).total_cmp(&(l.what)(a)));
    top.truncate(APPS_SHOWN);
    if top.is_empty() {
        ui.label(theme::small(
            ui,
            "Nothing yet. The menu bar item adds this up while it runs.",
        ));
        return;
    }
    let most = (l.what)(top[0]);
    let color = theme(ui).hue(l.hue);
    ui.spacing_mut().item_spacing.y = 0.0;
    for a in top {
        let used = (l.what)(a);
        let detail = (l.detail)(a);
        let row = Row {
            name: &a.app,
            path: live
                .usage
                .apps
                .iter()
                .find(|r| r.name == a.app)
                .map(|r| r.path.as_path()),
            text: (l.text)(used),
            share: (used / most) as f32,
            detail: &detail,
        };
        app_row(ui, &row, color, |_| {});
    }
}

/// Nanoseconds of work in a second, as a share of one core.
fn core_share(ns: f64) -> String {
    percent(ns / 1e9)
}

/// Leaves out moments when a figure was not read.
fn values(live: &Live, value: fn(&Point) -> Option<f64>) -> Vec<f64> {
    live.past.iter().filter_map(value).collect()
}

/// A dial with its past below, for the page Live.
fn dial_card(
    ui: &mut Ui,
    page: Page,
    name: &str,
    hue: Hue,
    share: f64,
    help: &str,
    past: &[f64],
) -> bool {
    theme::card_link(ui, name, 262.0, |ui| {
        let color = theme(ui).hue(hue);
        theme::label_with_symbol(
            ui,
            if name == "Graphics" {
                "square.stack.3d.up.fill"
            } else {
                page.symbol()
            },
            color,
            name,
        );
        big_dial(ui, 138.0, share, color, &percent(share), "");
        ui.vertical_centered(|ui| ui.add(egui::Label::new(theme::small(ui, help)).truncate()));
        ui.add_space(2.0);
        spark(ui, 40.0, past, 1.0, color, percent);
    })
}

/// A large dial with its figure in the middle.
pub fn big_dial(ui: &mut Ui, height: f32, share: f64, color: Color32, figure: &str, under: &str) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let radius = height * 0.5 - 7.0;
    // The dial is open at the bottom, so its middle is lower than that of the room.
    let center = rect.center() + vec2(0.0, height * 0.045);
    dial(
        ui.painter(),
        center,
        radius,
        height * 0.085,
        share as f32 * theme::appear(ui),
        color,
        t.track,
    );
    let up = if under.is_empty() { 0.0 } else { height * 0.05 };
    theme::figure_at(ui, center - vec2(0.0, up), figure, height * 0.215);
    let at = center + vec2(0.0, height * 0.14);
    ui.painter().text(
        at,
        Align2::CENTER_CENTER,
        under,
        theme::small_font(),
        t.ink2,
    );
}

/// Two streams, in and out, around one line.
fn flow_card(
    ui: &mut Ui,
    page: Page,
    names: [&str; 2],
    now: live::Speed,
    past: [&[f64]; 2],
    least: f64,
) -> bool {
    theme::card_link(ui, page.label(), 176.0, |ui| {
        let t = theme(ui);
        let color = t.hue(page.hue());
        let other = second(&t, color);
        theme::label_with_symbol(ui, page.symbol(), color, page.label());
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            key(ui, names[0], color, &speed(now.down));
            key(ui, names[1], other, &speed(now.up));
        });
        sparks(
            ui,
            70.0,
            &[(past[0], color), (past[1], other)],
            least,
            speed,
        );
    })
}

/// The second line of a pair keeps the hue of its page.
pub fn second(t: &theme::Theme, color: Color32) -> Color32 {
    if t.dark {
        mix(color, Color32::WHITE, 0.45)
    } else {
        mix(color, Color32::BLACK, 0.38)
    }
}

/// A figure with its past, for the lower row of the page Live.
fn line_card(
    ui: &mut Ui,
    page: Page,
    hue: Hue,
    name: &str,
    texts: (String, String),
    past: &[f64],
    top: f64,
    text: fn(f64) -> String,
) -> bool {
    theme::card_link(ui, name, 158.0, |ui| {
        let color = theme(ui).hue(hue);
        let symbol = if name == "Power" {
            "bolt.fill"
        } else {
            page.symbol()
        };
        theme::stat(ui, symbol, color, name, &texts.0, &texts.1);
        ui.add_space(6.0);
        spark(ui, 42.0, past, top, color, text);
    })
}

impl App {
    pub fn live_page(&mut self, ui: &mut Ui) {
        theme::title(
            ui,
            "Live",
            "What this Mac does right now. Click a card for more",
        );
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else {
            return chart::wait(ui);
        };
        let mut go = None;
        theme::columns(ui, 3, |ui, i| {
            let (page, clicked) = match i {
                0 => {
                    let c = &now.cpu;
                    let help = format!("{} cores, load average {:.1}", c.cores.len(), c.average[0]);
                    let past = values(&live, |p| Some(p.cpu));
                    let page = Page::Processor;
                    (
                        page,
                        dial_card(
                            ui,
                            page,
                            "Processor",
                            Hue::Blue,
                            c.load.into(),
                            &help,
                            &past,
                        ),
                    )
                }
                1 => {
                    let g = now.gpu.unwrap_or_default();
                    let help = format!("{} cores, {} of memory", g.cores, memory(g.memory));
                    let past = values(&live, |p| Some(p.gpu));
                    let page = Page::Processor;
                    (
                        page,
                        dial_card(
                            ui,
                            page,
                            "Graphics",
                            Hue::Orange,
                            g.load.into(),
                            &help,
                            &past,
                        ),
                    )
                }
                _ => {
                    let used = live.past.back().map_or(0.0, |p| p.memory);
                    let help = self.memory.as_ref().map_or(String::new(), |m| {
                        let pressure = m.system.pressure.label().to_lowercase();
                        format!(
                            "Pressure {pressure}, {} in swap",
                            memory(m.system.swap_used)
                        )
                    });
                    let past = values(&live, |p| Some(p.memory));
                    (
                        Page::Memory,
                        dial_card(ui, Page::Memory, "Memory", Hue::Aqua, used, &help, &past),
                    )
                }
            };
            if clicked {
                go = Some(page);
            }
        });
        theme::columns(ui, 2, |ui, i| {
            if i == 0 {
                let past = [
                    values(&live, |p| Some(p.read)),
                    values(&live, |p| Some(p.written)),
                ];
                let past = [&past[0][..], &past[1][..]];
                if flow_card(ui, Page::Activity, ["Read", "Written"], now.disk, past, 5e6) {
                    go = Some(Page::Activity);
                }
            } else {
                let past = [
                    values(&live, |p| Some(p.received)),
                    values(&live, |p| Some(p.sent)),
                ];
                let past = [&past[0][..], &past[1][..]];
                if flow_card(ui, Page::Network, ["Received", "Sent"], now.net, past, 2e5) {
                    go = Some(Page::Network);
                }
            }
        });
        theme::columns(ui, 3, |ui, i| {
            let clicked = match i {
                0 => {
                    let past = values(&live, |p| p.celsius);
                    line_card(
                        ui,
                        Page::Sensors,
                        Hue::Red,
                        "Temperature",
                        heat_texts(now),
                        &past,
                        100.0,
                        celsius,
                    )
                }
                1 => {
                    let past = values(&live, |p| p.watts);
                    line_card(
                        ui,
                        Page::Sensors,
                        Hue::Violet,
                        "Power",
                        power_texts(now),
                        &past,
                        30.0,
                        watts,
                    )
                }
                _ => theme::card_link(ui, "Battery", 158.0, |ui| {
                    let color = theme(ui).hue(Hue::Green);
                    let (value, help) = battery_texts(now);
                    theme::stat(ui, Page::Battery.symbol(), color, "Battery", &value, &help);
                    ui.add_space(8.0);
                    if let Some(b) = &now.battery {
                        super::power_pages::battery_shape(ui, 36.0, b);
                    }
                }),
            };
            if clicked {
                go = Some(if i == 2 { Page::Battery } else { Page::Sensors });
            }
        });
        theme::card(ui, |ui| {
            let list = Now {
                title: "Busiest apps",
                nothing: "All quiet.",
                hue: Hue::Blue,
                shown: 8,
                what: |c| c.cpu,
                full: 5e8,
                text: core_share,
            };
            now_list(ui, &live, &mut self.quit, &list);
            ui.add_space(4.0);
            ui.label(theme::small(ui, "100% is one processor core."));
        });
        if let Some(page) = go {
            self.page = page;
        }
    }

    pub fn processor_page(&mut self, ui: &mut Ui) {
        theme::header(ui, "Processor", &live::chip(), |ui| self.range_choice(ui));
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else {
            return chart::wait(ui);
        };
        let c = &now.cpu;
        let t = theme(ui);
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            let g = now.gpu.unwrap_or_default();
            ui.horizontal(|ui| {
                key(ui, "Processor", t.hue(Hue::Blue), &percent(c.load.into()));
                key(ui, "Graphics", t.hue(Hue::Orange), &percent(g.load.into()));
            });
            ui.add_space(6.0);
            let series = [
                Series {
                    name: "Processor",
                    color: t.hue(Hue::Blue),
                    value: |p| Some(p.cpu),
                },
                Series {
                    name: "Graphics",
                    color: t.hue(Hue::Orange),
                    value: |p| Some(p.gpu),
                },
            ];
            let c = Chart {
                height: 220.0,
                top: Some(1.0),
                least: 1.0,
                text: percent,
                mirror: false,
            };
            chart(ui, self.range, &past, &self.charted.points, &c, &series);
        });
        theme::split(ui, 0.62, |ui, i| {
            const HEIGHT: f32 = 246.0;
            if i == 0 {
                return theme::card_h(ui, HEIGHT, |ui| cores(ui, c));
            }
            theme::card_h(ui, HEIGHT, |ui| {
                theme::section(ui, "Right now", "");
                let ghz =
                    |mhz: Option<f64>| mhz.map_or("Idle".into(), |m| format!("{:.1} GHz", m / 1e3));
                let p = now.power.unwrap_or_default();
                let started = live::cpu::started().unwrap_or(0);
                let ran = ((store::now() - started).max(0) / 60) as u32;
                let ran = if ran < 2880 {
                    minutes(ran)
                } else {
                    format!("{} days", ran / 1440)
                };
                fact(
                    ui,
                    "Fast cores",
                    format!("{} of {}", ghz(p.fast_mhz), ghz(live.top_speeds[1])),
                );
                fact(ui, "Apps", percent(c.user.into()));
                fact(ui, "System", percent(c.system.into()));
                fact(
                    ui,
                    "Graphics cores",
                    now.gpu.map_or("Unknown".into(), |g| g.cores.to_string()),
                );
                fact(ui, "Running for", ran);
                fact(
                    ui,
                    "Started",
                    format!("{}, {}", date(started), clock(started)),
                );
            });
        });
        theme::columns(ui, 2, |ui, i| {
            theme::card_h(ui, 300.0, |ui| {
                let list = if i == 0 {
                    let title = "Processor by app now";
                    Now {
                        title,
                        nothing: "All quiet.",
                        hue: Hue::Blue,
                        shown: 8,
                        what: |c| c.cpu,
                        full: 5e8,
                        text: core_share,
                    }
                } else {
                    let title = "Graphics by app now";
                    let nothing = "Nothing uses graphics.";
                    Now {
                        title,
                        nothing,
                        hue: Hue::Orange,
                        shown: 8,
                        what: |c| c.gpu,
                        full: 2e8,
                        text: core_share,
                    }
                };
                now_list(ui, &live, &mut self.quit, &list);
            });
        });
        theme::card(ui, |ui| {
            let title = format!("Processor time by app {}", self.range.use_label());
            let list = Sum {
                title: &title,
                hue: Hue::Blue,
                what: |a| a.cpu,
                text: work,
                detail: |_| String::new(),
            };
            sum_list(ui, &self.charted.used, &live, &list);
        });
        ui.label(theme::small(ui, "For apps, 100% is one core."));
    }

    pub fn activity_page(&mut self, ui: &mut Ui) {
        let under = "What goes to and from the built-in SSD, and how worn it is";
        theme::header(ui, "Disk activity", under, |ui| self.range_choice(ui));
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else {
            return chart::wait(ui);
        };
        let t = theme(ui);
        let color = t.hue(Hue::Yellow);
        let other = second(&t, color);
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                key(ui, "Read", color, &speed(now.disk.down));
                key(ui, "Written", other, &speed(now.disk.up));
            });
            ui.add_space(6.0);
            let series = [
                Series {
                    name: "Read",
                    color,
                    value: |p| Some(p.read),
                },
                Series {
                    name: "Written",
                    color: other,
                    value: |p| Some(p.written),
                },
            ];
            let c = Chart {
                height: 240.0,
                top: None,
                least: 1e6,
                text: speed,
                mirror: true,
            };
            chart(ui, self.range, &past, &self.charted.points, &c, &series);
        });
        if let Some(h) = live.health {
            theme::card(ui, |ui| ssd_health(ui, &h));
        }
        theme::columns(ui, 2, |ui, i| {
            theme::card_h(ui, 200.0, |ui| {
                if i == 0 {
                    let title = format!("Written by app {}", self.range.use_label());
                    let list = Sum {
                        title: &title,
                        hue: Hue::Yellow,
                        what: |a| a.written as f64,
                        text: |b| size(b as u64),
                        detail: |a| format!("read {}", size(a.read)),
                    };
                    sum_list(ui, &self.charted.used, &live, &list);
                } else {
                    let list = Now {
                        title: "Reads and writes by app now",
                        nothing: "No app of yours uses the disk now.",
                        hue: Hue::Yellow,
                        shown: APPS_SHOWN,
                        what: |c| c.read + c.written,
                        full: 1e6,
                        text: speed,
                    };
                    now_list(ui, &live, &mut self.quit, &list);
                }
            });
        });
        ui.label(theme::small(
            ui,
            "macOS counts reads and writes by app only for your own programs.",
        ));
    }

    pub fn network_page(&mut self, ui: &mut Ui) {
        let under = "This app only reads counters. It sends nothing itself";
        theme::header(ui, "Network", under, |ui| self.range_choice(ui));
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else {
            return chart::wait(ui);
        };
        let link = live.link.clone().flatten();
        let used = &self.charted.used;
        let total = |what: fn(&AppUse) -> u64| used.iter().map(what).sum::<u64>();
        let (received, sent) = (total(|a| a.received), total(|a| a.sent));
        let t = theme(ui);
        let color = t.hue(Hue::Magenta);
        let other = second(&t, color);
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                key(ui, "Received", color, &speed(now.net.down));
                key(ui, "Sent", other, &speed(now.net.up));
            });
            ui.add_space(6.0);
            let series = [
                Series {
                    name: "Received",
                    color,
                    value: |p| Some(p.received),
                },
                Series {
                    name: "Sent",
                    color: other,
                    value: |p| Some(p.sent),
                },
            ];
            let c = Chart {
                height: 240.0,
                top: None,
                least: 1e5,
                text: speed,
                mirror: true,
            };
            chart(ui, self.range, &past, &self.charted.points, &c, &series);
        });
        theme::split(ui, 0.36, |ui, i| {
            const HEIGHT: f32 = 232.0;
            if i == 0 {
                return theme::card_h(ui, HEIGHT, |ui| {
                    signal_card(ui, link.as_ref(), received, sent, self.range.use_label())
                });
            }
            theme::card_h(ui, HEIGHT, |ui| {
                theme::section(ui, "Connection", "");
                let Some(l) = &link else {
                    ui.label(theme::small(ui, "Not connected."));
                    return;
                };
                let or_none = |t: &Option<String>| t.clone().unwrap_or("None".into());
                fact(ui, "Address", or_none(&l.address));
                fact(ui, "IPv6 address", or_none(&l.address6));
                fact(ui, "Router", or_none(&l.router));
                fact(ui, "Name servers", l.name_servers.join(", "));
                match &l.wifi {
                    Some(w) => fact(
                        ui,
                        "Wi-Fi speed",
                        format!("{:.0} Mbit/s at most now", w.rate),
                    ),
                    None => fact(ui, "Interface", &l.interface),
                }
            });
        });
        theme::columns(ui, 2, |ui, i| {
            theme::card_h(ui, 200.0, |ui| {
                if i == 0 {
                    let list = Now {
                        title: "Network by app now",
                        nothing: "No app uses the network now.",
                        hue: Hue::Magenta,
                        shown: APPS_SHOWN,
                        what: |c| c.received + c.sent,
                        full: 1e5,
                        text: speed,
                    };
                    now_list(ui, &live, &mut self.quit, &list);
                } else {
                    let title = format!("Network by app {}", self.range.use_label());
                    let list = Sum {
                        title: &title,
                        hue: Hue::Magenta,
                        what: |a| (a.received + a.sent) as f64,
                        text: |b| size(b as u64),
                        detail: |a| format!("↓ {}  ↑ {}", size(a.received), size(a.sent)),
                    };
                    sum_list(ui, &self.charted.used, &live, &list);
                }
            });
        });
        ui.label(theme::small(
            ui,
            "By app, connections that opened and closed between two looks are missed, so the real \
             numbers can be higher.",
        ));
    }
}

/// The state of the SSD: what is left of it, and what it went through.
fn ssd_health(ui: &mut Ui, h: &live::disk::Health) {
    let t = theme(ui);
    let color = t.hue(Hue::Yellow);
    let (state, text) = match h {
        h if h.warning || h.spare_percent < h.spare_least => (
            Status::Critical,
            "The SSD reports a problem. Make a backup now.",
        ),
        h if h.used_percent >= 90 => (
            Status::Warning,
            "Most of its promised life is used. Keep a backup.",
        ),
        _ => (Status::Good, "Fine. The SSD reports no problem."),
    };
    ui.horizontal(|ui| {
        ui.label(theme::strong("Health of the SSD").size(14.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme::status(ui, state, text)
        });
    });
    ui.add_space(8.0);
    theme::inner_columns(ui, 3, |ui, i| match i {
        0 => {
            ui.horizontal(|ui| {
                for (name, percent) in [
                    ("Life left", 100u32.saturating_sub(h.used_percent.into())),
                    ("Spare blocks", h.spare_percent.into()),
                ] {
                    ui.vertical(|ui| {
                        ui.set_width(92.0);
                        ui.vertical_centered(|ui| {
                            small_ring(ui, percent as f32 / 100.0, color, &format!("{percent}%"));
                            ui.label(theme::small(ui, name));
                        });
                    });
                }
            });
        }
        1 => {
            fact(ui, "Written in total", size(h.written));
            fact(ui, "Read in total", size(h.read));
            fact(ui, "Temperature", format!("{} °C", h.celsius));
        }
        _ => {
            fact(
                ui,
                "Time in use",
                count(h.hours_on as usize, "hour", "hours"),
            );
            fact(
                ui,
                "Sudden power loss",
                count(h.hard_stops as usize, "time", "times"),
            );
            fact(ui, "Errors", h.errors.to_string());
        }
    });
    ui.add_space(4.0);
}

/// The strength of the Wi-Fi as waves, and what the apps moved.
fn signal_card(ui: &mut Ui, link: Option<&live::net::Link>, received: u64, sent: u64, when: &str) {
    let t = theme(ui);
    let color = t.hue(Hue::Magenta);
    let wifi = link.and_then(|l| l.wifi.as_ref());
    let (word, under, lit) = match (wifi, link) {
        (Some(w), _) => {
            let lit = match w.signal {
                -60.. => 4,
                -70..-60 => 3,
                -80..-70 => 2,
                _ => 1,
            };
            (
                signal(w.signal),
                format!(
                    "{} dBm on channel {}, noise {} dBm",
                    w.signal, w.channel, w.noise
                ),
                lit,
            )
        }
        (None, Some(_)) => ("Cable", "Or a tunnel".into(), 4),
        _ => ("None", "Not connected".into(), 0),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let foot = rect.center_bottom() - vec2(0.0, 14.0);
    let p = ui.painter();
    for ring in 1..=3 {
        let on = if ring < lit { color } else { t.track };
        let radius = 24.0 * ring as f32;
        super::paint::round_arc(p, foot, radius, 9.0, (-0.125, 0.125), [on, on]);
    }
    p.circle_filled(foot, 6.5, if lit > 0 { color } else { t.track });
    ui.vertical_centered(|ui| {
        ui.label(theme::display(word, 20.0));
        ui.add(egui::Label::new(theme::small(ui, under)).truncate());
    });
    ui.add_space(8.0);
    fact(
        ui,
        &format!("Apps {when}"),
        format!("↓ {}   ↑ {}", size(received), size(sent)),
    );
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
    let Some(s) = &now.sensors else {
        return ("Unknown".into(), String::new());
    };
    let heat = s
        .at(live::Place::Processor)
        .map_or("Unknown".into(), |h| celsius(h.mean));
    let fans: Vec<String> = s.fans.iter().map(|f| format!("{:.0}", f.rpm)).collect();
    let fans = if fans.is_empty() {
        "No fans".into()
    } else {
        format!("Fans at {} rpm", fans.join(" and "))
    };
    (heat, fans)
}

fn power_texts(now: &Snapshot) -> (String, String) {
    let total = now.sensors.as_ref().and_then(|s| s.total_watts);
    let graphics = now.power.and_then(|p| p.gpu);
    let help = graphics.map_or("The whole Mac".into(), |g| {
        format!("The whole Mac. Graphics {}", watts(g))
    });
    (total.map_or("Unknown".into(), watts), help)
}

pub fn battery_texts(now: &Snapshot) -> (String, String) {
    use live::Charge;
    let Some(b) = &now.battery else {
        return ("None".into(), "This Mac has no battery".into());
    };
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

/// A meter for every core. The kinds stand apart, since macOS uses them differently.
fn cores(ui: &mut Ui, c: &live::Cpu) {
    const HEIGHT: f32 = 108.0;
    let t = theme(ui);
    theme::section(ui, "Cores", "");
    let of_kind = |efficient: bool| -> Vec<f32> {
        c.cores
            .iter()
            .filter(|c| c.efficient == efficient)
            .map(|c| c.load)
            .collect()
    };
    let kinds = [
        ("Efficiency", of_kind(true)),
        ("Performance", of_kind(false)),
    ];
    let count = c.cores.len().max(1) as f32;
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT + 20.0), Sense::hover());
    let step = ((rect.width() - 22.0) / count).min(64.0);
    let mut x = rect.left();
    for (name, loads) in kinds.iter().filter(|(_, loads)| !loads.is_empty()) {
        let start = x;
        for load in loads {
            let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(step - 7.0, HEIGHT));
            meter(ui, cell, *load, t.hue(Hue::Blue));
            let id = ui.scope_id().with(("core", x as i32));
            ui.interact(cell, id, Sense::hover())
                .on_hover_text(percent((*load).into()));
            x += step;
        }
        let at = pos2(start + 1.0, rect.bottom() - 1.0);
        ui.painter()
            .text(at, Align2::LEFT_BOTTOM, name, theme::small_font(), t.ink2);
        x += 18.0;
    }
    ui.add_space(6.0);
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

/// A column of small lamps that light up from the bottom.
fn meter(ui: &Ui, rect: Rect, share: f32, color: Color32) {
    const LAMPS: usize = 14;
    let t = theme(ui);
    let step = rect.height() / LAMPS as f32;
    let lit = share * theme::appear(ui) * LAMPS as f32;
    for i in 0..LAMPS {
        let bottom = rect.bottom() - i as f32 * step;
        let lamp = Rect::from_min_max(
            pos2(rect.left(), bottom - step + 2.5),
            pos2(rect.right(), bottom),
        );
        // The lamp at the edge is lit in part.
        let on = (lit - i as f32).clamp(0.0, 1.0);
        let bright = mix(
            mix(color, Color32::BLACK, 0.12),
            color,
            i as f32 / LAMPS as f32,
        );
        ui.painter()
            .rect_filled(lamp, 2.5, mix(t.track, bright, on));
    }
}
