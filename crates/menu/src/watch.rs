//! Watches the disk and the memory in the background, and keeps the history.

use std::collections::HashMap;
use std::time::Duration;

use memory::Pressure;
use shared::paths;
use store::Store;

use crate::alerts::{Alert, Alerts};

const STEP: Duration = Duration::from_secs(5);
/// In steps. Looking at every process takes longer than the rest.
const APPS: u64 = 12;
const OTHER_USERS: u64 = 60;
const GROWTH: u64 = 120;
const FORGET: u64 = 17_280;
/// Smaller apps don't matter for the history.
const KEPT_APPS: usize = 40;

#[derive(Debug)]
pub struct Reading {
    pub free: u64,
    pub size: u64,
    pub pressure: Pressure,
    /// The largest first.
    pub apps: Vec<(String, u64)>,
    pub alerts: Vec<Alert>,
}

/// Runs until `send` says that nobody listens.
pub fn watch(send: impl Fn(Reading) -> bool) {
    let size = scan::volume::startup_container().map_or(0, |c| c.size);
    let mut store = Store::open(&paths::database()).ok();
    let mut others = HashMap::new();
    let mut apps = Vec::new();
    let mut alerts = Alerts::default();
    for step in 0u64.. {
        let now = store::now();
        if step % OTHER_USERS == 0 {
            others = memory::footprints_of_all();
        }
        if let (Ok(system), Ok(free)) = (memory::system(), scan::volume::free_now()) {
            if step % APPS == 0 {
                apps = read_apps(&others);
                if let Some(store) = &mut store {
                    let _ = store.add_memory(now, &system, &apps);
                }
            }
            let mut told = Vec::new();
            told.extend(alerts.disk(free, size));
            told.extend(alerts.pressure(now, system.pressure, apps.first()));
            if step % GROWTH == 0 {
                told.extend(growing(store.as_ref(), &mut alerts, now));
            }
            let reading =
                Reading { free, size, pressure: system.pressure, apps: apps.clone(), alerts: told };
            if !send(reading) {
                return;
            }
        }
        if step % FORGET == 0 {
            let _ = store.as_ref().map(Store::forget_old_memory);
        }
        std::thread::sleep(STEP);
    }
}

fn read_apps(others: &HashMap<i32, u64>) -> Vec<(String, u64)> {
    let mut processes = memory::processes();
    for p in &mut processes {
        p.footprint = p.footprint.or_else(|| others.get(&p.pid).copied());
    }
    let apps = memory::apps(processes);
    apps.into_iter().take(KEPT_APPS).map(|a| (a.name, a.footprint)).collect()
}

fn growing(store: Option<&Store>, alerts: &mut Alerts, now: i64) -> Vec<Alert> {
    let Some(Ok(apps)) = store.map(|s| s.apps_since(now - 86_400)) else { return Vec::new() };
    apps.iter()
        .filter_map(|(app, samples)| alerts.growth(now, app, &memory::growth(samples)?))
        .collect()
}
