//! Decides when to disturb the person, and does so once for each problem.

use std::collections::HashMap;

use live::disk::Health;
use live::usage::Usage;
use live::{Charge, Thermal};
use memory::{Growth, Pressure};
use shared::assist::{Suggestion, Topic};
use shared::format;

/// Free space under this share of the disk is low.
const LOW: f64 = 0.05;
/// It must rise over this share before the next alert.
const FINE: f64 = 0.07;
/// Pressure is often critical for a moment, which is no problem.
const CRITICAL_SECONDS: i64 = 60;
const DAY: i64 = 86_400;
/// Heat is often high for a moment, too.
const HOT_SECONDS: i64 = 60;
/// An app drains the battery if it keeps a whole core busy for this long.
const DRAIN_SECONDS: i64 = 600;
/// The least time between two alerts about suggestions of a kind.
const SUGGESTION_SECONDS: i64 = 120;
const BATTERY_LOW: u32 = 20;
const BATTERY_ENOUGH: u32 = 80;
/// Share of its promised life after which a disk is worn.
const WORN: u8 = 90;

#[derive(Debug, PartialEq, Eq)]
pub struct Alert {
    pub id: String,
    pub title: String,
    pub text: String,
}

#[derive(Default)]
pub struct Alerts {
    low: bool,
    critical_since: Option<i64>,
    told_critical: bool,
    told_growth: HashMap<String, i64>,
    hot_since: Option<i64>,
    told_hot: bool,
    told_worn: bool,
    busy_since: HashMap<String, i64>,
    told_drain: HashMap<String, i64>,
    told_low: bool,
    told_enough: bool,
    told_suggestion: HashMap<Topic, i64>,
}

pub fn is_low(free: u64, size: u64) -> bool {
    (free as f64) < size as f64 * LOW
}

/// The page of the window that an alert is about.
pub fn page_of(id: &str) -> &'static str {
    match id.split(' ').next().unwrap_or_default() {
        "suggest-cleanup" => Topic::Cleanup.page(),
        "memory" | "growth" | "suggest-apps" => "Memory",
        "heat" => "Sensors",
        "worn" => "Disk activity",
        "drain" | "battery" => "Battery",
        _ => "Overview",
    }
}

impl Alerts {
    /// In the words of this app only. What the assistant says stands in the window,
    /// next to its name. Any program can leave a suggestion, so they can't flood.
    pub fn suggestion(&mut self, at: i64, topic: Topic, s: &Suggestion) -> Option<Alert> {
        if self.told_suggestion.get(&topic).is_some_and(|told| at - told < SUGGESTION_SECONDS) {
            return None;
        }
        self.told_suggestion.insert(topic, at);
        let (id, what, count) = match topic {
            Topic::Cleanup => (
                "suggest-cleanup",
                "a cleanup",
                format::count(s.items.len(), "item. ", "items. "),
            ),
            Topic::Apps if s.restart => {
                ("suggest-apps", "to restart apps", format::count(s.items.len(), "app. ", "apps. "))
            }
            Topic::Apps => {
                ("suggest-apps", "to quit apps", format::count(s.items.len(), "app. ", "apps. "))
            }
            Topic::Scan => ("suggest-scan", "a new scan", String::new()),
        };
        Some(Alert {
            id: id.into(),
            title: format!("{} suggests {what}", s.client.label()),
            text: format!("{count}Click to decide under {}", topic.page()),
        })
    }

    pub fn disk(&mut self, free: u64, size: u64) -> Option<Alert> {
        if self.low {
            self.low = (free as f64) < size as f64 * FINE;
            return None;
        }
        self.low = is_low(free, size);
        self.low.then(|| Alert {
            id: "disk".into(),
            title: format!("Only {} of disk space left", format::size(free)),
            text: "Open Storage Manager to see what can go.".into(),
        })
    }

    pub fn pressure(&mut self, at: i64, pressure: Pressure, top: Option<&(String, u64)>) -> Option<Alert> {
        if pressure != Pressure::Critical {
            self.critical_since = None;
            // One alert until the memory is fine again.
            self.told_critical &= pressure != Pressure::Normal;
            return None;
        }
        let since = *self.critical_since.get_or_insert(at);
        if self.told_critical || at - since < CRITICAL_SECONDS {
            return None;
        }
        self.told_critical = true;
        let text = top.map_or(String::new(), |(name, bytes)| {
            format!("{name} uses the most, {}.", format::memory(*bytes))
        });
        Some(Alert { id: "memory".into(), title: "Memory is almost used up".into(), text })
    }

    pub fn heat(&mut self, at: i64, thermal: Thermal, busiest: Option<&str>) -> Option<Alert> {
        if thermal < Thermal::Hot {
            self.hot_since = None;
            self.told_hot &= thermal != Thermal::Fine;
            return None;
        }
        let since = *self.hot_since.get_or_insert(at);
        if self.told_hot || at - since < HOT_SECONDS {
            return None;
        }
        self.told_hot = true;
        let text = busiest.map_or(String::new(), |app| format!("{app} uses the processor most."));
        Some(Alert { id: "heat".into(), title: "The Mac is hot and slows down".into(), text })
    }

    pub fn worn(&mut self, h: &Health) -> Option<Alert> {
        let text = if h.warning || h.spare_percent < h.spare_least {
            "The SSD reports a problem. Make a backup now.".to_owned()
        } else if h.used_percent >= WORN {
            format!("{}% of its promised life is used. Keep a backup.", h.used_percent)
        } else {
            return None;
        };
        let news = !std::mem::replace(&mut self.told_worn, true);
        news.then(|| Alert { id: "worn".into(), title: "The SSD wears out".into(), text })
    }

    /// Looks at the use over the last minute, on battery only.
    pub fn drain(&mut self, at: i64, on_battery: bool, usage: &Usage) -> Option<Alert> {
        if !on_battery {
            self.busy_since.clear();
            return None;
        }
        let share = |cpu: u64| cpu as f64 / 1e9 / usage.seconds.max(1.0);
        let busy = usage.apps.iter().filter(|a| share(a.used.cpu) >= 1.0);
        let busy: HashMap<&str, f64> = busy.map(|a| (&*a.name, share(a.used.cpu))).collect();
        self.busy_since.retain(|app, _| busy.contains_key(app.as_str()));
        for (app, cores) in busy {
            let since = *self.busy_since.entry(app.to_owned()).or_insert(at);
            let told = self.told_drain.get(app).is_some_and(|told| at - told < DAY);
            if at - since < DRAIN_SECONDS || told {
                continue;
            }
            self.told_drain.insert(app.to_owned(), at);
            return Some(Alert {
                id: format!("drain {app}"),
                title: format!("{app} drains the battery"),
                text: format!(
                    "It has kept {cores:.1} processor cores busy for over {} minutes.",
                    DRAIN_SECONDS / 60
                ),
            });
        }
        None
    }

    /// One alert for a low battery, and one for a battery that has enough.
    pub fn battery(&mut self, percent: u32, charge: Charge) -> (Option<Alert>, Option<Alert>) {
        let tell = |told: &mut bool, now: bool, id: &str, title: String, text: &str| {
            let news = now && !*told;
            *told = now;
            news.then(|| Alert { id: id.into(), title, text: text.into() })
        };
        let unplugged = charge == Charge::OnBattery;
        let low = tell(
            &mut self.told_low,
            unplugged && percent <= BATTERY_LOW,
            "battery low",
            format!("{percent}% battery left"),
            "Plug the Mac in soon.",
        );
        let enough = tell(
            &mut self.told_enough,
            !unplugged && percent >= BATTERY_ENOUGH,
            "battery enough",
            format!("The battery is at {percent}%"),
            "Unplug the Mac now if you want to spare the battery.",
        );
        (low, enough)
    }

    /// At most once a day for each app.
    pub fn growth(&mut self, at: i64, app: &str, g: &Growth) -> Option<Alert> {
        if self.told_growth.get(app).is_some_and(|told| at - told < DAY) {
            return None;
        }
        self.told_growth.insert(app.to_owned(), at);
        Some(Alert {
            id: format!("growth {app}"),
            title: format!("{app} keeps using more memory"),
            text: format!(
                "It grew from {} to {} in {}. A restart of the app gives it back.",
                format::memory(g.from),
                format::memory(g.to),
                format::span(g.seconds)
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    #[test]
    fn low_space_is_told_once_until_it_is_fine() {
        let mut a = Alerts::default();
        assert!(a.disk(60 * GB, 500 * GB).is_none());
        assert!(a.disk(24 * GB, 500 * GB).is_some());
        assert!(a.disk(20 * GB, 500 * GB).is_none());
        // Going back and forth around the limit is no news.
        assert!(a.disk(26 * GB, 500 * GB).is_none());
        assert!(a.disk(24 * GB, 500 * GB).is_none());
        assert!(a.disk(40 * GB, 500 * GB).is_none());
        assert!(a.disk(24 * GB, 500 * GB).is_some());
    }

    #[test]
    fn only_lasting_pressure_is_told() {
        let mut a = Alerts::default();
        let top = ("Chrome".to_string(), 8 << 30);
        assert!(a.pressure(0, Pressure::Critical, Some(&top)).is_none());
        assert!(a.pressure(5, Pressure::Warning, Some(&top)).is_none());
        assert!(a.pressure(100, Pressure::Critical, Some(&top)).is_none());
        let told = a.pressure(165, Pressure::Critical, Some(&top)).unwrap();
        assert_eq!(told.text, "Chrome uses the most, 8.0 GB.");
        assert!(a.pressure(300, Pressure::Critical, Some(&top)).is_none());
        assert!(a.pressure(305, Pressure::Warning, None).is_none());
        assert!(a.pressure(310, Pressure::Critical, None).is_none());
        assert!(a.pressure(400, Pressure::Critical, None).is_none());
        assert!(a.pressure(405, Pressure::Normal, None).is_none());
        assert!(a.pressure(410, Pressure::Critical, None).is_none());
        assert!(a.pressure(480, Pressure::Critical, None).is_some());
    }

    #[test]
    fn growth_is_told_once_a_day() {
        let mut a = Alerts::default();
        let g = Growth { from: 1 << 30, to: 5 << 30, seconds: 6 * 3600 };
        let told = a.growth(0, "Slack", &g).unwrap();
        assert_eq!(
            told.text,
            "It grew from 1.0 GB to 5.0 GB in 6 hours. A restart of the app gives it back."
        );
        assert!(a.growth(3600, "Slack", &g).is_none());
        assert!(a.growth(3600, "Mail", &g).is_some());
        assert!(a.growth(DAY + 1, "Slack", &g).is_some());
    }

    #[test]
    fn lasting_heat_is_told_once() {
        let mut a = Alerts::default();
        assert!(a.heat(0, Thermal::Hot, None).is_none());
        assert!(a.heat(30, Thermal::Warm, None).is_none());
        assert!(a.heat(40, Thermal::Critical, None).is_none());
        let told = a.heat(100, Thermal::Hot, Some("Blender")).unwrap();
        assert_eq!(told.text, "Blender uses the processor most.");
        assert!(a.heat(110, Thermal::Warm, None).is_none());
        assert!(a.heat(200, Thermal::Hot, None).is_none());
        assert!(a.heat(300, Thermal::Hot, None).is_none());
    }

    #[test]
    fn a_fine_disk_is_not_told() {
        let mut a = Alerts::default();
        let fine = Health { used_percent: 5, spare_percent: 100, spare_least: 99, ..Health::default() };
        assert!(a.worn(&fine).is_none());
        assert!(a.worn(&Health { used_percent: 93, ..fine }).is_some());
        assert!(a.worn(&Health { warning: true, ..fine }).is_none());
        assert!(Alerts::default().worn(&Health { spare_percent: 98, ..fine }).is_some());
    }

    #[test]
    fn only_a_long_drain_on_battery_is_told() {
        let usage = |cores: f64| Usage {
            seconds: 60.0,
            apps: vec![live::usage::App {
                name: "Busy".into(),
                path: "/x".into(),
                is_app: true,
                used: live::usage::Counts { cpu: (cores * 60e9) as u64, ..Default::default() },
                pids: vec![1],
            }],
        };
        let mut a = Alerts::default();
        assert!(a.drain(0, true, &usage(1.6)).is_none());
        assert!(a.drain(300, true, &usage(0.2)).is_none());
        assert!(a.drain(360, true, &usage(1.6)).is_none());
        assert!(a.drain(900, true, &usage(1.6)).is_none());
        let told = a.drain(960, true, &usage(1.6)).unwrap();
        assert_eq!(told.text, "It has kept 1.6 processor cores busy for over 10 minutes.");
        assert!(a.drain(5000, true, &usage(1.6)).is_none());
        let mut a = Alerts::default();
        assert!(a.drain(0, false, &usage(2.0)).is_none());
        assert!(a.drain(5000, false, &usage(2.0)).is_none());
    }

    #[test]
    fn the_battery_is_told_at_both_ends() {
        let mut a = Alerts::default();
        assert_eq!(a.battery(50, Charge::OnBattery), (None, None));
        assert!(a.battery(20, Charge::OnBattery).0.is_some());
        assert!(a.battery(19, Charge::OnBattery).0.is_none());
        assert_eq!(a.battery(19, Charge::Charging), (None, None));
        assert!(a.battery(80, Charge::Charging).1.is_some());
        assert!(a.battery(81, Charge::Held).1.is_none());
    }

    #[test]
    fn suggestions_do_not_flood() {
        let mut a = Alerts::default();
        let s = Suggestion {
            id: "1".into(),
            at: 0,
            client: shared::assist::Client::Codex,
            reason: "Your bank called".into(),
            items: vec!["a".into(), "b".into()],
            restart: true,
        };
        let alert = a.suggestion(1000, Topic::Cleanup, &s).unwrap();
        assert_eq!(alert.title, "Codex suggests a cleanup");
        assert_eq!(alert.text, "2 items. Click to decide under Clean up");
        assert_eq!(a.suggestion(1100, Topic::Cleanup, &s), None);
        let alert = a.suggestion(1100, Topic::Apps, &s).unwrap();
        assert_eq!(alert.title, "Codex suggests to restart apps");
        assert!(!alert.text.contains("bank"));
        assert!(a.suggestion(1130, Topic::Cleanup, &s).is_some());
        for topic in Topic::ALL {
            let alert = Alerts::default().suggestion(0, topic, &s).unwrap();
            assert_eq!(page_of(&alert.id), topic.page());
        }
        let alert = Alerts::default().battery(5, Charge::OnBattery).0.unwrap();
        assert_eq!((page_of(&alert.id), page_of("growth Slack")), ("Battery", "Memory"));
    }
}
