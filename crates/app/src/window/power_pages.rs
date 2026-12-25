//! The battery, and the sensors for heat, fans and power.

use eframe::egui::{
    self, Align, Align2, Color32, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use live::{Battery, Charge, Thermal};

use super::chart::{self, Chart, Range, Series, chart};
use super::feed::Point;
use super::live_pages::{Sum, battery_texts, big_dial, sum_list};
use super::overview::small_ring;
use super::paint::{glow, mix, ring};
use super::theme::{self, Hue, Status, Theme, fact, fixed, theme};
use super::{App, icons};
use crate::format::{celsius, count, watts, work};

/// Watt hours of the energy that apps used, from joules.
fn energy(joules: f64) -> String {
    let hours = joules / 3600.0;
    if hours < 0.1 {
        format!("{:.0} mWh", hours * 1e3)
    } else {
        format!("{hours:.1} Wh")
    }
}

fn degrees(share: f64) -> String {
    format!("{share:.0}%")
}

/// A battery that is as full as the real one.
pub fn battery_shape(ui: &mut Ui, height: f32, b: &Battery) {
    let t = theme(ui);
    let width = (height * 2.5).min(ui.available_width());
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut body = rect;
    body.max.x -= height * 0.09;
    let p = ui.painter();
    let line = (height * 0.045).max(1.5);
    let round = height * 0.26;
    p.rect_stroke(
        body,
        round,
        Stroke::new(line, mix(t.track, t.ink, 0.25)),
        StrokeKind::Inside,
    );
    let knob = Rect::from_center_size(
        pos2(body.right() + height * 0.055, body.center().y),
        vec2(height * 0.055, height * 0.34),
    );
    p.rect_filled(knob, height * 0.03, mix(t.track, t.ink, 0.25));
    let inner = body.shrink(line + height * 0.055);
    let color = match b.percent {
        0..=10 => Status::Critical.color(),
        11..=20 => Status::Warning.color(),
        _ => t.hue(Hue::Green),
    };
    let mut fill = inner;
    let share = b.percent as f32 / 100.0 * theme::appear(ui);
    fill.set_width((inner.width() * share).max(height * 0.12));
    p.rect_filled(inner, round * 0.7, t.track);
    p.rect_filled(fill, round * 0.7, color);
    if b.charge != Charge::OnBattery {
        let on_fill = !t.dark && b.percent > 55;
        let ink = if on_fill { Color32::WHITE } else { t.ink };
        icons::paint(ui, "bolt.fill", body.center(), height * 0.42, ink);
    }
}

/// From cool to hot in one hue, so that more color is more heat.
fn heat_color(t: &Theme, celsius: f64) -> Color32 {
    let share = ((celsius - 30.0) / 65.0).clamp(0.0, 1.0) as f32;
    mix(t.track, t.hue(Hue::Red), 0.05 + 0.95 * share)
}

/// The inside of a MacBook with its heat. The places are rough.
fn heat_picture(ui: &mut Ui, s: &live::Sensors) {
    use live::Place;
    let t = theme(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 286.0), Sense::hover());
    let height = 270.0f32;
    let shape = Rect::from_center_size(rect.center(), vec2((height * 1.72).min(width), height));
    let p = ui.painter();
    p.rect_filled(
        shape,
        22,
        mix(t.card, t.ink, if t.dark { 0.035 } else { 0.03 }),
    );
    p.rect_stroke(
        shape,
        22,
        Stroke::new(1.2, mix(t.line, t.ink, 0.14)),
        StrokeKind::Inside,
    );
    let at = |x: f32, y: f32| shape.min + vec2(shape.width() * x, shape.height() * y);
    let part = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));

    // Fans at both sides at the top, as far as this Mac has them.
    for (i, fan) in s.fans.iter().take(2).enumerate() {
        let center = at(if i == 0 { 0.128 } else { 0.872 }, 0.25);
        let radius = shape.height() * 0.155;
        p.circle_filled(center, radius, mix(t.card, t.ink, 0.05));
        let share = (fan.rpm / fan.most.max(1.0)) as f32;
        ring(
            p,
            center,
            radius,
            4.0,
            share * theme::appear(ui),
            t.accent(),
            t.track,
        );
        icons::paint(
            ui,
            "fan.fill",
            center - vec2(0.0, 7.0),
            21.0,
            mix(t.ink2, t.card, 0.2),
        );
        p.text(
            center + vec2(0.0, 17.0),
            Align2::CENTER_CENTER,
            format!("{:.0} rpm", fan.rpm),
            theme::small_font(),
            t.ink,
        );
    }
    let places = [
        (Place::Memory, part(0.25, 0.07, 0.382, 0.43)),
        (Place::Processor, part(0.395, 0.07, 0.565, 0.43)),
        (Place::Graphics, part(0.578, 0.07, 0.75, 0.43)),
        (Place::Disk, part(0.25, 0.465, 0.494, 0.575)),
        (Place::Wireless, part(0.506, 0.465, 0.75, 0.575)),
        (Place::Battery, part(0.045, 0.64, 0.955, 0.93)),
    ];
    let mut told = None;
    for (place, cell) in places {
        let Some(h) = s.at(place) else { continue };
        let color = heat_color(&t, h.mean);
        if h.mean > 45.0 {
            glow(p, cell.center(), cell.size() * 1.15, color, 0.32);
        }
        p.rect_filled(cell, 8, color);
        let lit = response.hover_pos().is_some_and(|at| cell.contains(at));
        if lit {
            p.rect_stroke(cell, 8, Stroke::new(1.5, t.ink), StrokeKind::Inside);
            told = Some(h);
        }
        let tall = cell.height() > 44.0;
        let (name_at, figure_at) = if tall {
            (
                cell.center() - vec2(0.0, 13.0),
                cell.center() + vec2(0.0, 6.0),
            )
        } else {
            (
                cell.center() - vec2(cell.width() * 0.2, 0.0),
                cell.center() + vec2(cell.width() * 0.2, 0.0),
            )
        };
        p.text(
            name_at,
            Align2::CENTER_CENTER,
            place.label(),
            theme::small_font(),
            t.ink,
        );
        p.text(
            figure_at,
            Align2::CENTER_CENTER,
            celsius(h.mean),
            theme::wide_font(if tall { 16.0 } else { 13.0 }),
            t.ink,
        );
    }
    if let Some(h) = told {
        let sensors = count(h.sensors, "sensor", "sensors");
        let text = format!(
            "{}: {} on average\n{sensors}, hottest {}",
            h.place.label(),
            celsius(h.mean),
            celsius(h.hottest)
        );
        response.on_hover_text_at_pointer(text);
    }
}

impl App {
    pub fn battery_page(&mut self, ui: &mut Ui) {
        let mode = if live::battery::low_power_mode() {
            "Low Power Mode is on"
        } else {
            "Charge, health and what drains it"
        };
        theme::header(ui, "Battery", mode, |ui| self.range_choice(ui));
        let feed = self.feed.clone();
        let live = feed.live();
        let Some(now) = &live.now else {
            return chart::wait(ui);
        };
        let t = theme(ui);
        let (green, violet) = (t.hue(Hue::Green), t.hue(Hue::Violet));
        if let Some(b) = &now.battery {
            let health = live.official_health.unwrap_or_else(|| b.health_percent());
            let (percent, help) = battery_texts(now);
            theme::split(ui, 0.5, |ui, i| {
                const HEIGHT: f32 = 166.0;
                if i == 0 {
                    return theme::card_h(ui, HEIGHT, |ui| {
                        ui.add_space(20.0);
                        ui.horizontal(|ui| {
                            battery_shape(ui, 86.0, b);
                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                theme::figure(ui, &percent, 34.0);
                                ui.label(RichText::new(&help).color(t.ink2));
                                let flow = match b.charge {
                                    Charge::OnBattery => format!("Uses {}", watts(-b.watts)),
                                    Charge::Charging => format!("Charges with {}", watts(b.watts)),
                                    _ => "Runs on the charger".into(),
                                };
                                ui.add_space(4.0);
                                theme::label_with_symbol(ui, "bolt.fill", violet, &flow);
                            });
                        });
                    });
                }
                theme::card_h(ui, HEIGHT, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let half = ui.available_width() / 2.0 - 8.0;
                        let cycles = b.cycles as f32 / b.cycles_expected.max(1) as f32;
                        let low = if health < 80 {
                            "Apple suggests service"
                        } else {
                            "Of what it held when new"
                        };
                        for (share, text, name, help) in [
                            (
                                health as f32 / 100.0,
                                format!("{health}%"),
                                "Health",
                                low.to_string(),
                            ),
                            (
                                cycles,
                                b.cycles.to_string(),
                                "Charge cycles",
                                format!("of {} expected", b.cycles_expected),
                            ),
                        ] {
                            ui.vertical(|ui| {
                                ui.set_width(half);
                                ui.vertical_centered(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    small_ring(ui, share, green, &text);
                                    ui.add_space(3.0);
                                    ui.label(theme::strong(name));
                                    ui.label(theme::small(ui, help));
                                });
                            });
                        }
                    });
                });
            });
        } else {
            theme::notice(ui, Status::Good, "This Mac has no battery.", None);
        }
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::card(ui, |ui| {
            // Within minutes the charge hardly moves, so the power tells more.
            if self.range == Range::Now {
                theme::section(ui, "Power that the Mac uses", "");
                let series = [Series {
                    name: "Power",
                    color: violet,
                    value: |p| p.watts,
                }];
                let c = Chart {
                    height: 190.0,
                    top: None,
                    least: 10.0,
                    text: watts,
                    mirror: false,
                };
                chart(ui, self.range, &past, &self.charted.points, &c, &series);
            } else {
                theme::section(ui, "Charge", "");
                let series = [Series {
                    name: "Charge",
                    color: green,
                    value: |p| p.battery,
                }];
                let c = Chart {
                    height: 190.0,
                    top: Some(100.0),
                    least: 100.0,
                    text: degrees,
                    mirror: false,
                };
                chart(ui, self.range, &past, &self.charted.points, &c, &series);
            }
        });
        theme::columns(ui, 2, |ui, i| {
            if i == 0 {
                theme::card_h(ui, 230.0, |ui| {
                    let title = format!("Processor energy by app {}", self.range.use_label());
                    let list = Sum {
                        title: &title,
                        hue: Hue::Violet,
                        what: |a| a.energy,
                        text: energy,
                        detail: |a| format!("{} of processor time", work(a.cpu)),
                    };
                    sum_list(ui, &self.charted.used, &live, &list);
                    ui.add_space(4.0);
                    ui.label(theme::small(
                        ui,
                        "macOS tells this only for your own programs.",
                    ));
                });
                return;
            }
            theme::card(ui, |ui| {
                theme::section(ui, "Keeps the Mac awake now", "");
                if live.awake.is_empty() {
                    ui.label(theme::small(ui, "Nothing. It may sleep when you leave it."));
                }
                for (name, a) in &live.awake {
                    ui.horizontal(|ui| {
                        ui.set_height(30.0);
                        icons::program(ui, name, None, 24.0);
                        let symbol = if a.display { "display" } else { "powersleep" };
                        let hint = if a.display {
                            "Keeps the display on too"
                        } else {
                            "Keeps the Mac awake"
                        };
                        icons::symbol(ui, symbol, 18.0, 12.0, t.ink2).on_hover_text(hint);
                        ui.label(theme::strong(name));
                        ui.add(egui::Label::new(theme::small(ui, &a.reason)).truncate());
                    });
                }
            });
            theme::card(ui, |ui| {
                theme::section(ui, "Bluetooth devices", "");
                match &live.devices {
                    None => chart::wait(ui),
                    Some(d) if d.is_empty() => {
                        ui.label(theme::small(ui, "None is connected."));
                    }
                    Some(devices) => {
                        for d in devices {
                            device(ui, d);
                        }
                    }
                }
            });
            let Some(b) = &now.battery else { return };
            theme::card(ui, |ui| {
                theme::section(ui, "Details", "");
                fact(ui, "Charge now", format!("{} mAh", b.now_mah));
                fact(ui, "Charge when full", format!("{} mAh", b.full_mah));
                fact(ui, "When new", format!("{} mAh", b.design_mah));
                fact(ui, "Voltage", format!("{:.2} V", b.volts));
                let heat = now
                    .sensors
                    .as_ref()
                    .and_then(|s| s.at(live::Place::Battery));
                if let Some(c) = b.celsius.or(heat.map(|h| h.mean)) {
                    fact(ui, "Temperature", celsius(c));
                }
            });
        });
    }

    pub fn sensors_page(&mut self, ui: &mut Ui) {
        let under = "Temperatures, fans and power. The app reads them and controls nothing";
        theme::header(ui, "Sensors", under, |ui| self.range_choice(ui));
        let feed = self.feed.clone();
        let live = feed.live();
        let Some((now, s)) = live
            .now
            .as_ref()
            .and_then(|n| Some((n, n.sensors.as_ref()?)))
        else {
            return chart::wait(ui);
        };
        let (state, text) = match now.thermal {
            Thermal::Fine => (Status::Good, "The heat is fine. macOS runs at full speed."),
            Thermal::Warm => (
                Status::Good,
                "The Mac is warm. macOS puts off some work in the background.",
            ),
            Thermal::Hot => (
                Status::Warning,
                "The Mac is hot. macOS slows it down to cool off.",
            ),
            Thermal::Critical => (
                Status::Critical,
                "The Mac is too hot. Quit what keeps it busy.",
            ),
        };
        let t = theme(ui);
        theme::split(ui, 0.6, |ui, i| {
            const HEIGHT: f32 = 372.0;
            if i == 0 {
                return theme::card_h(ui, HEIGHT, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::strong("Heat").size(14.0));
                        ui.label(theme::small(ui, "Places are rough"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(air) = s.at(live::Place::Air) {
                                ui.label(theme::strong(celsius(air.mean)));
                                ui.label(theme::small(ui, "Air inside"));
                            }
                        });
                    });
                    heat_picture(ui, s);
                    theme::status(ui, state, text);
                });
            }
            theme::card_h(ui, HEIGHT, |ui| {
                let violet = t.hue(Hue::Violet);
                theme::section(ui, "Power", "");
                let total = s.total_watts.unwrap_or(0.0);
                let figure = s.total_watts.map_or("Unknown".into(), watts);
                // The dial is full at 100 W.
                big_dial(ui, 150.0, total / 100.0, violet, &figure, "whole Mac");
                ui.add_space(4.0);
                let p = now.power.unwrap_or_default();
                let parts = [
                    ("From the charger", s.charger_watts),
                    ("Processor", p.cpu),
                    ("Graphics", p.gpu),
                    ("Memory", p.memory),
                    ("Neural Engine", p.neural),
                ];
                for (name, w) in parts.iter().filter_map(|(n, w)| Some((n, (*w)?))).take(4) {
                    fact(ui, name, watts(w));
                }
                if p.cpu.is_none() {
                    ui.add_space(4.0);
                    ui.label(theme::small(
                        ui,
                        "macOS doesn't tell the share of the processor.",
                    ));
                }
            });
        });
        let past: Vec<Point> = live.past.iter().copied().collect();
        theme::columns(ui, 2, |ui, i| {
            theme::card(ui, |ui| {
                let (title, c, series) = if i == 0 {
                    let series = Series {
                        name: "Processor",
                        color: t.hue(Hue::Red),
                        value: |p| p.celsius,
                    };
                    let c = Chart {
                        height: 180.0,
                        top: Some(110.0),
                        least: 110.0,
                        text: celsius,
                        mirror: false,
                    };
                    ("Heat of the processor", c, series)
                } else {
                    let series = Series {
                        name: "Power",
                        color: t.hue(Hue::Violet),
                        value: |p| p.watts,
                    };
                    let c = Chart {
                        height: 180.0,
                        top: None,
                        least: 20.0,
                        text: watts,
                        mirror: false,
                    };
                    ("Power of the whole Mac", c, series)
                };
                theme::section(ui, title, "");
                chart(ui, self.range, &past, &self.charted.points, &c, &[series]);
            });
        });
        theme::card(ui, |ui| {
            theme::section(ui, "Hottest sensor at each place", "");
            for h in &s.heat {
                ui.horizontal(|ui| {
                    ui.set_height(24.0);
                    let left = Layout::left_to_right(Align::Center);
                    ui.allocate_ui_with_layout(vec2(96.0, 20.0), left, |ui| {
                        ui.set_width(96.0);
                        ui.label(h.place.label());
                    });
                    fixed(ui, 60.0, theme::strong(celsius(h.hottest)));
                    let width = ui.available_width() - 90.0;
                    theme::bar(ui, width, (h.hottest / 110.0) as f32, t.hue(Hue::Red));
                    ui.label(theme::small(ui, count(h.sensors, "sensor", "sensors")));
                });
            }
        });
    }
}

/// A Bluetooth device with a small battery for each of its parts.
fn device(ui: &mut Ui, d: &live::battery::Device) {
    let t = theme(ui);
    let kind = d.kind.to_lowercase();
    let symbol = match () {
        () if kind.contains("mouse") => "magicmouse.fill",
        () if kind.contains("keyboard") => "keyboard.fill",
        () if kind.contains("trackpad") => "rectangle.and.hand.point.up.left.fill",
        () if kind.contains("head") || kind.contains("speaker") => "headphones",
        () if kind.contains("phone") => "iphone",
        () => "dot.radiowaves.left.and.right",
    };
    ui.horizontal(|ui| {
        ui.set_height(36.0);
        theme::chip(ui, symbol, t.accent(), 28.0);
        ui.label(theme::strong(&d.name));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if d.charge.is_empty() {
                ui.label(theme::small(ui, "Does not tell its charge"));
            }
            for (part, percent) in d.charge.iter().rev() {
                ui.label(theme::strong(format!("{percent}%")));
                theme::bar(ui, 34.0, *percent as f32 / 100.0, t.hue(Hue::Green));
                ui.label(theme::small(ui, *part));
            }
        });
    });
}
