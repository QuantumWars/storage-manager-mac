//! The items in the menu bar: what each one shows, and the lines in its menu.

use std::collections::VecDeque;
use std::error::Error;

use live::usage::{Counts, Usage};
use live::{Charge, Place};
use shared::format::{celsius, count, memory, minutes, padded, percent, size, speed, watts};
use shared::settings::{Item as Choice, Kind};
use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::alerts;
use crate::icon::{self, BARS, Graph};
use crate::watch::Reading;

pub const OPEN: &str = "open:";
pub const QUIT: &str = "quit";
const APPS: usize = 5;

/// What an item looks like at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub title: String,
    /// How full the sign is, from 0 to 1.
    pub level: f32,
    /// One more value for the graph, for kinds that have one.
    pub value: Option<[f32; 2]>,
    pub lines: Vec<String>,
}

/// The apps that used most, as lines.
fn top(usage: &Usage, what: fn(&Counts) -> u64, text: impl Fn(f64) -> String) -> Vec<String> {
    let mut lines = vec!["Most in the last minute".to_owned()];
    let seconds = usage.seconds.max(1.0);
    for app in usage.top(APPS, what) {
        lines.push(format!("{}  {}", text(what(&app.used) as f64 / seconds), app.name));
    }
    lines
}

pub fn look(kind: Kind, r: &Reading) -> Look {
    let now = &r.now;
    let slow = &r.slow;
    let mut lines: Vec<String> = Vec::new();
    let (title, level, value) = match kind {
        Kind::Disk => {
            lines.push(format!("{} free of {}", size(r.free), size(r.size)));
            let written: u64 = slow.today.iter().map(|a| a.written).sum();
            lines.push(format!("Apps wrote {} today", size(written)));
            if let Some(h) = &r.health {
                lines.push(format!("SSD: {}% of its life used", h.used_percent));
            }
            let used = 1.0 - r.free.min(r.size) as f32 / r.size.max(1) as f32;
            let left = if alerts::is_low(r.free, r.size) { " left" } else { "" };
            (format!("{}{left}", size(r.free)), used, None)
        }
        Kind::Processor => {
            let c = &now.cpu;
            lines.push(format!(
                "{} busy: apps {}, system {}",
                percent(c.load.into()),
                percent(c.user.into()),
                percent(c.system.into())
            ));
            lines.push(format!("Load average {:.1}, {:.1}, {:.1}", c.average[0], c.average[1], c.average[2]));
            lines.extend(top(&slow.usage, |c| c.cpu, |ns| percent(ns / 1e9)));
            (percent(c.load.into()), 0.0, Some([c.load, 0.0]))
        }
        Kind::Graphics => {
            let g = now.gpu.unwrap_or_default();
            lines.push(format!("{} busy", percent(g.load.into())));
            lines.push(format!("{} of memory", memory(g.memory)));
            lines.extend(top(&slow.usage, |c| c.gpu, |ns| percent(ns / 1e9)));
            (percent(g.load.into()), 0.0, Some([g.load, 0.0]))
        }
        Kind::Memory => {
            let s = &r.system;
            let used = s.used() as f32 / s.total.max(1) as f32;
            let pressure = s.pressure.label().to_lowercase();
            lines.push(format!("Pressure {pressure}, {}% available", s.available_percent));
            lines.push(format!("{} used of {}", memory(s.used()), memory(s.total)));
            lines.push(format!("{} moved to the disk", memory(s.swap_used)));
            lines.push("Largest apps".to_owned());
            let apps = slow.memory.iter().take(APPS);
            lines.extend(apps.map(|(app, bytes)| format!("{}  {app}", memory(*bytes))));
            // No graph, since it would be flat and take room from other items.
            (percent(used.into()), used, None)
        }
        Kind::Network => {
            let n = &now.net;
            lines.push(format!("Receiving {}", speed(n.down)));
            lines.push(format!("Sending {}", speed(n.up)));
            let (received, sent) = (size(slow.received as u64), size(slow.sent as u64));
            lines.push(format!("Today {received} received, {sent} sent"));
            let address = slow.address.as_deref();
            lines.push(address.map_or("Not connected".into(), |a| format!("Address {a}")));
            lines.extend(top(&slow.usage, |c| c.received + c.sent, speed));
            let short = |b: f64| padded(speed(b).trim_end_matches("/s"), 7);
            (format!("↓{} ↑{}", short(n.down), short(n.up)), 0.0, Some([n.down as f32, n.up as f32]))
        }
        Kind::DiskActivity => {
            let d = &now.disk;
            lines.push(format!("Reading {}", speed(d.down)));
            lines.push(format!("Writing {}", speed(d.up)));
            lines.push("Wrote most today".into());
            let mut apps: Vec<_> = slow.today.iter().filter(|a| a.written > 0).collect();
            apps.sort_by_key(|a| std::cmp::Reverse(a.written));
            lines.extend(apps.iter().take(APPS).map(|a| format!("{}  {}", size(a.written), a.app)));
            let short = |b: f64| padded(speed(b).trim_end_matches("/s"), 7);
            (format!("↓{} ↑{}", short(d.down), short(d.up)), 0.0, Some([d.down as f32, d.up as f32]))
        }
        Kind::Battery => match &now.battery {
            None => {
                lines.push("This Mac has no battery".into());
                (String::new(), 0.0, None)
            }
            Some(b) => {
                let state = match (b.charge, b.minutes) {
                    (Charge::OnBattery, Some(m)) => format!("{} left", minutes(m)),
                    (Charge::OnBattery, None) => "On battery".into(),
                    (Charge::Charging, Some(m)) => format!("Full in {}", minutes(m)),
                    (Charge::Charging, None) => "Charging".into(),
                    (Charge::Full, _) => "Full".into(),
                    (Charge::Held, _) => "Plugged in, not charging".into(),
                };
                lines.push(format!("{}%, {state}", b.percent));
                if b.charge == Charge::OnBattery {
                    lines.push(format!("The Mac uses {}", watts(-b.watts)));
                }
                let health = r.battery_health.unwrap_or_else(|| b.health_percent());
                lines.push(format!("Health {health}%, {}", count(b.cycles as usize, "cycle", "cycles")));
                if !slow.awake.is_empty() {
                    lines.push(format!("Kept awake by {}", slow.awake.join(", ")));
                }
                (format!("{}%", b.percent), b.percent as f32 / 100.0, None)
            }
        },
        Kind::Heat => {
            let s = now.sensors.clone().unwrap_or_default();
            lines.extend(s.heat.iter().map(|h| format!("{}  {}", celsius(h.mean), h.place.label())));
            for (i, fan) in s.fans.iter().enumerate() {
                lines.push(format!("{:.0} rpm  Fan {}", fan.rpm, i + 1));
            }
            if let Some(w) = s.total_watts {
                lines.push(format!("The Mac uses {}", watts(w)));
            }
            let c = s.at(Place::Processor).map_or(0.0, |h| h.mean);
            (format!("{c:.0}°"), ((c - 30.0) / 70.0) as f32, None)
        }
    };
    Look { title: padded(&title, 3), level, value, lines }
}

/// Rounds to what the eye can tell apart in the menu bar. macOS paints the whole
/// item again for every new picture, so equal pictures should compare as equal.
fn round(share: f32) -> f32 {
    const STEPS: f32 = 13.0;
    (share.clamp(0.0, 1.0) * STEPS).round() / STEPS
}

/// The past values as shares of the room that a graph has.
pub fn graph(kind: Kind, past: &VecDeque<[f32; 2]>) -> Graph {
    // Smaller speeds than this never fill the graph.
    let least = match kind {
        Kind::Processor | Kind::Graphics => {
            return Graph::Bars(past.iter().map(|v| round(v[0])).collect());
        }
        Kind::Network => 200_000.0,
        Kind::DiskActivity => 5_000_000.0,
        _ => return Graph::None,
    };
    let most = past.iter().flatten().copied().fold(least, f32::max);
    // The root keeps small speeds visible next to large ones.
    Graph::Mirror(past.iter().map(|v| v.map(|b| round((b / most).sqrt()))).collect())
}

/// The most lines that a kind can have. A menu can't grow while it is open.
fn room(kind: Kind) -> usize {
    match kind {
        Kind::Disk => 3,
        Kind::Processor | Kind::Graphics => 3 + APPS,
        Kind::Memory => 4 + APPS,
        Kind::Network => 5 + APPS,
        Kind::DiskActivity => 3 + APPS,
        Kind::Battery => 4,
        Kind::Heat => 10,
    }
}

pub struct Item {
    choice: Choice,
    tray: TrayIcon,
    menu: Menu,
    lines: Vec<MenuItem>,
    texts: Vec<String>,
    past: VecDeque<[f32; 2]>,
    drawn: Option<(u32, Graph)>,
    title: String,
}

impl Item {
    pub fn new(choice: Choice) -> Result<Item, Box<dyn Error>> {
        let kind = choice.kind;
        let menu = Menu::new();
        let page = kind.page();
        let head = MenuItem::with_id(format!("{OPEN}{page}"), format!("{}…", kind.label()), true, None);
        menu.append_items(&[&head, &PredefinedMenuItem::separator()])?;
        // Lines that only tell something. macOS shows disabled ones in gray.
        let lines = vec![MenuItem::new("…", false, None)];
        menu.append(&lines[0])?;
        menu.append_items(&[
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(format!("{OPEN}Settings"), "Choose items…", true, None),
            &MenuItem::with_id(QUIT, "Quit", true, None),
        ])?;
        let p = icon::picture(kind, 0.0, &graph(kind, &VecDeque::new()));
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip(kind.label())
            .with_autosave_name(format!("storage-manager-{}", page_id(kind)))
            .with_icon_templated(Icon::from_rgba(p.pixels, p.width, icon::HEIGHT)?)
            .build()?;
        Ok(Item {
            choice,
            tray,
            menu,
            lines,
            texts: vec![String::new()],
            past: VecDeque::new(),
            drawn: None,
            title: String::new(),
        })
    }

    pub fn show(&mut self, r: &Reading) {
        let kind = self.choice.kind;
        let look = look(kind, r);
        self.show_lines(look.lines);
        // The space on the disk in numbers when it matters, asked for or not.
        let must = kind == Kind::Disk && alerts::is_low(r.free, r.size);
        let title = if self.choice.number || must { look.title } else { String::new() };
        if title != self.title {
            self.tray.set_title(Some(&title));
            self.title = title;
        }
        if let Some(value) = look.value {
            self.past.push_back(value);
            if self.past.len() > BARS {
                self.past.pop_front();
            }
        }
        // The sign is 32 pixels wide.
        let level = (look.level.clamp(0.0, 1.0) * 32.0) as u32;
        let new = Some((level, graph(kind, &self.past)));
        if new != self.drawn {
            let p = icon::picture(kind, look.level, &graph(kind, &self.past));
            if let Ok(icon) = Icon::from_rgba(p.pixels, p.width, icon::HEIGHT) {
                let _ = self.tray.set_icon_templated(Some(icon));
            }
            self.drawn = new;
        }
    }

    /// Changes only what is different, and adds lines when there are more.
    fn show_lines(&mut self, mut texts: Vec<String>) {
        const BEFORE: usize = 2;
        texts.truncate(room(self.choice.kind));
        while self.lines.len() < texts.len() {
            let line = MenuItem::new("", false, None);
            if self.menu.insert(&line, BEFORE + self.lines.len()).is_err() {
                break;
            }
            self.lines.push(line);
            self.texts.push(String::new());
        }
        while self.lines.len() > texts.len().max(1) {
            if let Some(line) = self.lines.pop() {
                let _ = self.menu.remove(&line);
                self.texts.pop();
            }
        }
        for ((line, old), new) in self.lines.iter().zip(&mut self.texts).zip(texts) {
            if *old != new {
                line.set_text(&new);
                *old = new;
            }
        }
    }
}

/// Keeps the place that the person gave the item.
fn page_id(kind: Kind) -> String {
    kind.label().to_lowercase().replace(' ', "-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_that_nobody_sees_draw_nothing_new() {
        let of = |kind, v: [f32; 2]| graph(kind, &VecDeque::from([v; BARS]));
        assert_eq!(of(Kind::Processor, [0.50, 0.0]), of(Kind::Processor, [0.51, 0.0]));
        assert_ne!(of(Kind::Processor, [0.50, 0.0]), of(Kind::Processor, [0.60, 0.0]));
        assert_eq!(of(Kind::Network, [90.0, 20.0]), of(Kind::Network, [0.0, 0.0]));
        assert_ne!(of(Kind::Network, [90_000.0, 0.0]), of(Kind::Network, [0.0, 0.0]));
    }
}
