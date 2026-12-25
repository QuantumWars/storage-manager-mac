//! The graphics processor, and which programs use it.

use std::collections::HashMap;

use crate::registry::{Entry, of_class, whole};

#[derive(Clone, Copy, Debug, Default)]
pub struct Gpu {
    /// From 0 to 1.
    pub load: f32,
    pub memory: u64,
    pub cores: u32,
}

pub fn read() -> Option<Gpu> {
    let entry = of_class(c"IOAccelerator").into_iter().next()?;
    let now = entry.map("PerformanceStatistics")?;
    Some(Gpu {
        load: whole(&now, "Device Utilization %")? as f32 / 100.0,
        memory: whole(&now, "In use system memory").unwrap_or(0).max(0) as u64,
        cores: entry.get("gpu-core-count").and_then(|c| c.whole()).unwrap_or(0) as u32,
    })
}

/// The time that a client of the graphics driver used, in nanoseconds.
fn client(entry: &Entry) -> Option<(i32, u64)> {
    let creator = entry.get("IOUserClientCreator")?;
    let pid = creator.text()?.strip_prefix("pid ")?.split(',').next()?.trim().parse().ok()?;
    let queues = entry.get("AppUsage")?;
    let times = queues.list().iter().filter_map(|q| whole(q.map()?, "accumulatedGPUTime"));
    Some((pid, times.sum::<i64>().max(0) as u64))
}

/// Nanoseconds by process, since each of them started to use graphics.
pub fn by_process() -> HashMap<i32, u64> {
    let mut all = HashMap::new();
    for entry in of_class(c"IOAccelerator") {
        for (pid, time) in entry.children().iter().filter_map(client) {
            *all.entry(pid).or_default() += time;
        }
    }
    all
}
