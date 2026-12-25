//! Watches the Mac in the background, and keeps the history.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use live::disk::Health;
use live::usage::{Also, Tracker, Usage};
use live::{Charge, Monitor, Snapshot, Want};
use shared::assist::{Suggestion, Topic};
use shared::paths;
use shared::settings::{Kind, Settings, changed_at};
use store::{AppUse, LiveSample, Store};

use crate::alerts::{Alert, Alerts};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
/// Smaller apps don't matter for the history.
const KEPT_APPS: usize = 40;

/// What takes longer to find out, and is read once a minute.
#[derive(Clone, Debug, Default)]
pub struct Slow {
    /// By memory, the largest first.
    pub memory: Vec<(String, u64)>,
    /// Over the last minute.
    pub usage: Usage,
    /// By app, since midnight.
    pub today: Vec<AppUse>,
    /// Bytes of the whole Mac since midnight, while this program ran.
    pub received: f64,
    pub sent: f64,
    pub address: Option<String>,
    /// Apps that keep the Mac awake.
    pub awake: Vec<String>,
}

#[derive(Debug)]
pub struct Reading {
    /// Only when they changed.
    pub settings: Option<Settings>,
    pub free: u64,
    pub size: u64,
    pub system: memory::System,
    pub now: Snapshot,
    pub slow: Arc<Slow>,
    pub health: Option<Health>,
    /// In percent, as macOS says it in its settings.
    pub battery_health: Option<u32>,
    pub alerts: Vec<Alert>,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    safe fn CGMainDisplayID() -> u32;
    safe fn CGDisplayIsAsleep(display: u32) -> u32;
}

/// Tells if the display is off, so that nobody sees the items.
fn display_sleeps() -> bool {
    CGDisplayIsAsleep(CGMainDisplayID()) != 0
}

/// Something to do at the start, and then again after a while.
struct Every(Duration, Option<Instant>);

impl Every {
    fn due(&mut self) -> bool {
        let due = self.1.is_none_or(|last| last.elapsed() >= self.0);
        if due {
            self.1 = Some(Instant::now());
        }
        due
    }
}

/// Adds readings up to one sample a minute.
#[derive(Default)]
struct Sum(LiveSample);

impl Sum {
    fn add(&mut self, s: &Snapshot) {
        let sum = &mut self.0;
        sum.seconds += s.seconds;
        sum.cpu += f64::from(s.cpu.load) * s.seconds;
        sum.gpu += s.gpu.map_or(0.0, |g| f64::from(g.load)) * s.seconds;
        sum.received += s.net.down * s.seconds;
        sum.sent += s.net.up * s.seconds;
        sum.read += s.disk.down * s.seconds;
        sum.written += s.disk.up * s.seconds;
    }

    /// Gives the sample and starts anew. `last` has what is not added up.
    fn take(&mut self, at: i64, last: &Snapshot) -> LiveSample {
        let sum = std::mem::take(&mut self.0);
        let seconds = sum.seconds.max(0.001);
        let heat = last.sensors.as_ref().and_then(|s| s.at(live::Place::Processor));
        LiveSample {
            at,
            cpu: sum.cpu / seconds,
            gpu: sum.gpu / seconds,
            celsius: heat.map(|h| h.mean),
            watts: last.sensors.as_ref().and_then(|s| s.total_watts),
            battery: last.battery.as_ref().map(|b| f64::from(b.percent)),
            ..sum
        }
    }
}

/// Reads everything at once and keeps no history, for `--show`.
pub struct Sampler {
    monitor: Monitor,
    tracker: Tracker,
    size: u64,
    slow: Slow,
}

impl Sampler {
    pub fn new() -> Sampler {
        let size = scan::volume::startup_container().map_or(0, |c| c.size);
        let mut tracker = Tracker::default();
        tracker.read(Also { gpu: true, network: true });
        let store = Store::open(&paths::database()).ok();
        let today = store.and_then(|s| s.use_since(store::today()).ok()).unwrap_or_default();
        let memory = memory::apps(memory::processes());
        let slow = Slow {
            memory: memory.into_iter().take(KEPT_APPS).map(|a| (a.name, a.footprint)).collect(),
            address: live::net::link().and_then(|l| l.address),
            awake: awake(),
            today,
            ..Slow::default()
        };
        Sampler { monitor: Monitor::default(), tracker, size, slow }
    }

    pub fn read(&mut self) -> Option<Reading> {
        self.slow.usage = self.tracker.read(Also { gpu: true, network: true });
        Some(Reading {
            settings: None,
            free: scan::volume::free_now().ok()?,
            size: self.size,
            system: memory::system().ok()?,
            now: self.monitor.read(Want::ALL),
            slow: Arc::new(self.slow.clone()),
            health: live::disk::health(),
            battery_health: live::battery::official_health(),
            alerts: Vec::new(),
        })
    }
}

struct Watch {
    store: Option<Store>,
    monitor: Monitor,
    tracker: Tracker,
    others: HashMap<i32, u64>,
    alerts: Alerts,
    slow: Arc<Slow>,
    sum: Sum,
    /// When each kind of suggestion last changed.
    suggested: [Option<SystemTime>; Topic::ALL.len()],
}

/// Runs until `send` says that nobody listens.
pub fn watch(send: impl Fn(Box<Reading>) -> bool) {
    let path = paths::settings();
    let mut changed: Option<SystemTime> = None;
    let mut settings = Settings::load(&path);
    let mut news = Some(settings.clone());
    let size = scan::volume::startup_container().map_or(0, |c| c.size);
    let (mut health, mut battery_health) = (None, None);
    let mut w = Watch {
        store: Store::open(&paths::database()).ok(),
        monitor: Monitor::default(),
        tracker: Tracker::default(),
        others: HashMap::new(),
        alerts: Alerts::default(),
        slow: Arc::default(),
        sum: Sum::default(),
        // One from before is no news.
        suggested: Topic::ALL.map(|t| changed_at(&t.file(&paths::from_assistants()))),
    };
    let mut minute = Every(MINUTE, None);
    let mut others = Every(5 * MINUTE, None);
    let mut growth = Every(10 * MINUTE, None);
    let mut hour = Every(HOUR, None);
    let mut day = Every(24 * HOUR, None);
    loop {
        std::thread::sleep(Duration::from_secs(settings.seconds));
        let changed_now = changed_at(&path);
        if changed_now != changed {
            changed = changed_now;
            settings = Settings::load(&path);
            news = Some(settings.clone());
        }
        if others.due() {
            w.others = memory::footprints_of_all();
        }
        if hour.due() {
            health = live::disk::health();
            battery_health = live::battery::official_health();
        }
        if day.due() {
            let _ = w.store.as_ref().map(Store::forget_old_memory);
        }
        let shows = |kind| settings.menu.iter().any(|i| i.kind == kind);
        let new_minute = minute.due();
        let want = Want {
            gpu: true,
            battery: true,
            power: false,
            sensors: new_minute || shows(Kind::Heat),
        };
        let now = w.monitor.read(want);
        w.sum.add(&now);
        let (Ok(system), Ok(free)) = (memory::system(), scan::volume::free_now()) else { continue };
        if new_minute {
            w.read_slow(&system, &now, shows(Kind::Graphics));
        }
        let mut alerts = w.look(&settings, &now, &system, (free, size), health.as_ref());
        if growth.due() && settings.alerts.growth {
            alerts.extend(w.growing());
        }
        alerts.extend(w.suggestions(&settings));
        if alerts.is_empty() && display_sleeps() {
            continue;
        }
        let reading = Reading {
            settings: news.take(),
            free,
            size,
            system,
            now,
            slow: w.slow.clone(),
            health,
            battery_health,
            alerts,
        };
        if !send(Box::new(reading)) {
            return;
        }
    }
}

impl Watch {
    fn read_slow(&mut self, system: &memory::System, now: &Snapshot, gpu: bool) {
        let at = store::now();
        let mut processes = memory::processes();
        for p in &mut processes {
            p.footprint = p.footprint.or_else(|| self.others.get(&p.pid).copied());
        }
        let apps = memory::apps(processes);
        let memory: Vec<(String, u64)> =
            apps.into_iter().take(KEPT_APPS).map(|a| (a.name, a.footprint)).collect();
        let usage = self.tracker.read(Also { gpu, network: true });
        let sample = self.sum.take(at, now);
        let mut slow = Slow {
            address: live::net::link().and_then(|l| l.address.or(l.address6)),
            awake: awake(),
            ..Slow::default()
        };
        if let Some(store) = &mut self.store {
            let today = store::today();
            // The history has gaps if this fails, which is better than no item.
            let _ = store.add_memory(at, system, &memory);
            let _ = store.add_live(&sample);
            let _ = store.add_use(today, &used(&usage));
            slow.today = store.use_since(today).unwrap_or_default();
            let since = store::midnight();
            for s in store.live_since(since, 86_400).unwrap_or_default() {
                slow.received += s.received;
                slow.sent += s.sent;
            }
        }
        (slow.memory, slow.usage) = (memory, usage);
        self.slow = Arc::new(slow);
    }

    fn look(
        &mut self,
        settings: &Settings,
        now: &Snapshot,
        system: &memory::System,
        (free, size): (u64, u64),
        health: Option<&Health>,
    ) -> Vec<Alert> {
        let at = store::now();
        let on = &settings.alerts;
        let busiest = self.slow.usage.top(1, |c| c.cpu).first().map(|a| a.name.clone());
        let on_battery = now.battery.as_ref().is_some_and(|b| b.charge == Charge::OnBattery);
        let alerts = &mut self.alerts;
        // Each is asked even if it is off, so that it knows the state when it is
        // turned on.
        let found = [
            (on.low_disk, alerts.disk(free, size)),
            (on.memory, alerts.pressure(at, system.pressure, self.slow.memory.first())),
            (on.heat, alerts.heat(at, now.thermal, busiest.as_deref())),
            (on.worn_disk, health.and_then(|h| alerts.worn(h))),
            (on.drain, alerts.drain(at, on_battery, &self.slow.usage)),
        ];
        let mut told: Vec<Alert> =
            found.into_iter().filter(|(on, _)| *on).filter_map(|(_, a)| a).collect();
        if let Some(b) = &now.battery {
            let (low, enough) = alerts.battery(b.percent, b.charge);
            told.extend(low.filter(|_| on.battery_low));
            told.extend(enough.filter(|_| on.battery_80));
        }
        told
    }

    /// Tells about new suggestions of assistants.
    fn suggestions(&mut self, settings: &Settings) -> Vec<Alert> {
        let folder = paths::from_assistants();
        let mut alerts = Vec::new();
        for (topic, last) in Topic::ALL.into_iter().zip(&mut self.suggested) {
            let changed = changed_at(&topic.file(&folder));
            if changed == *last {
                continue;
            }
            *last = changed;
            if settings.assistants.may(topic)
                && let Some(s) = Suggestion::load(&folder, topic)
            {
                alerts.extend(self.alerts.suggestion(store::now(), topic, &s));
            }
        }
        alerts
    }

    fn growing(&mut self) -> Vec<Alert> {
        let now = store::now();
        let Some(Ok(apps)) = self.store.as_ref().map(|s| s.apps_since(now - 86_400)) else {
            return Vec::new();
        };
        apps.iter()
            .filter_map(|(app, samples)| self.alerts.growth(now, app, &memory::growth(samples)?))
            .collect()
    }
}

/// The names of apps that keep the Mac awake. Parts of macOS do so all the time.
fn awake() -> Vec<String> {
    let mut names: Vec<String> = live::battery::keeps_awake()
        .into_iter()
        .filter_map(|a| memory::path_of(a.pid))
        .map(|path| memory::group_of(&path))
        .filter(|g| g.is_app && !g.path.starts_with("/System"))
        .map(|g| g.name)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The use worth a row in the history.
fn used(usage: &Usage) -> Vec<AppUse> {
    const LITTLE: u64 = 4096;
    let mut by_name: HashMap<&str, AppUse> = HashMap::new();
    for a in &usage.apps {
        let u = &a.used;
        if u.cpu < 50_000_000 && u.read.max(u.written).max(u.received).max(u.sent) < LITTLE {
            continue;
        }
        // Two programs may have the same name, such as two versions of one.
        let sum = by_name.entry(&a.name).or_default();
        sum.app.clone_from(&a.name);
        sum.cpu += u.cpu as f64 / 1e9;
        sum.energy += u.energy as f64 / 1e9;
        sum.read += u.read;
        sum.written += u.written;
        sum.received += u.received;
        sum.sent += u.sent;
    }
    by_name.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_of_readings_is_one_sample() {
        let reading = |seconds, load, down| Snapshot {
            seconds,
            cpu: live::Cpu { load, ..live::Cpu::default() },
            net: live::Speed { down, up: 0.0 },
            ..Snapshot::default()
        };
        let mut sum = Sum::default();
        sum.add(&reading(2.0, 1.0, 100.0));
        sum.add(&reading(6.0, 0.0, 50.0));
        let s = sum.take(7, &Snapshot::default());
        assert_eq!((s.at, s.seconds, s.cpu, s.received), (7, 8.0, 0.25, 500.0));
        assert_eq!(sum.take(8, &Snapshot::default()).received, 0.0);
    }
}
