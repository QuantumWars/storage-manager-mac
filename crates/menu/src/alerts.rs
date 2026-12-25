//! Decides when to disturb the person, and does so once for each problem.

use std::collections::HashMap;

use memory::{Growth, Pressure};
use shared::format;

/// Free space under this share of the disk is low.
const LOW: f64 = 0.05;
/// It must rise over this share before the next alert.
const FINE: f64 = 0.07;
/// Pressure is often critical for a moment, which is no problem.
const CRITICAL_SECONDS: i64 = 60;
const DAY: i64 = 86_400;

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
}

pub fn is_low(free: u64, size: u64) -> bool {
    (free as f64) < size as f64 * LOW
}

impl Alerts {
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
}
