//! What the Mac does right now. Everything here only reads, and needs no admin
//! rights. The places to look were learned from Stats
//! (<https://github.com/exelban/stats>).

pub mod battery;
pub mod cpu;
pub mod disk;
pub mod gpu;
pub mod net;
mod registry;
pub mod report;
pub mod sensors;
pub mod usage;

use std::time::Instant;

pub use battery::{Battery, Charge, Thermal};
pub use cpu::Cpu;
pub use gpu::Gpu;
pub use report::Power;
pub use sensors::{Place, Sensors};

/// Bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Speed {
    pub down: f64,
    pub up: f64,
}

/// What to read. The menu bar item asks only for what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    pub gpu: bool,
    pub power: bool,
    pub sensors: bool,
    pub battery: bool,
}

impl Want {
    pub const ALL: Want = Want { gpu: true, power: true, sensors: true, battery: true };
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Seconds since the last one.
    pub seconds: f64,
    pub cpu: Cpu,
    pub gpu: Option<Gpu>,
    pub power: Option<Power>,
    pub sensors: Option<Sensors>,
    pub battery: Option<Battery>,
    pub thermal: Thermal,
    /// Received is down and sent is up.
    pub net: Speed,
    /// Read is down and written is up.
    pub disk: Speed,
}

/// Reads the figures that need two moments to compare.
pub struct Monitor {
    cpu: cpu::Reader,
    power: Option<report::Reader>,
    /// Made when first wanted, since this takes a moment.
    sensors: Option<Option<sensors::Reader>>,
    net: net::Traffic,
    disk: disk::Traffic,
    at: Instant,
}

impl Default for Monitor {
    fn default() -> Monitor {
        Monitor {
            cpu: cpu::Reader::default(),
            power: None,
            sensors: None,
            net: net::traffic(),
            disk: disk::traffic(),
            at: Instant::now(),
        }
    }
}

/// A counter that fell, as when a network card went away, counts as nothing.
fn speed(now: (u64, u64), before: (u64, u64), seconds: f64) -> Speed {
    let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 / seconds.max(0.001);
    Speed { down: rate(now.0, before.0), up: rate(now.1, before.1) }
}

impl Monitor {
    pub fn read(&mut self, want: Want) -> Snapshot {
        let at = Instant::now();
        let seconds = at.duration_since(self.at).as_secs_f64();
        self.at = at;
        let (net, disk) = (net::traffic(), disk::traffic());
        let net_before = std::mem::replace(&mut self.net, net);
        let disk_before = std::mem::replace(&mut self.disk, disk);
        if want.power && self.power.is_none() {
            self.power = report::Reader::new();
        }
        let power = self.power.as_mut().filter(|_| want.power).and_then(report::Reader::read);
        let sensors = if want.sensors {
            let reader = self.sensors.get_or_insert_with(sensors::Reader::new);
            reader.as_ref().map(sensors::Reader::read)
        } else {
            None
        };
        Snapshot {
            seconds,
            cpu: self.cpu.read(),
            gpu: want.gpu.then(gpu::read).flatten(),
            power,
            sensors,
            battery: want.battery.then(battery::read).flatten(),
            thermal: battery::thermal(),
            net: speed((net.received, net.sent), (net_before.received, net_before.sent), seconds),
            disk: speed((disk.read, disk.written), (disk_before.read, disk_before.written), seconds),
        }
    }

    /// The highest speed of the efficiency and the performance cores, in MHz.
    pub fn top_speeds(&self) -> [Option<f64>; 2] {
        self.power.as_ref().map_or([None; 2], report::Reader::top_speeds)
    }
}

/// The name of the processor, such as "Apple M1 Max".
pub fn chip() -> String {
    registry::sysctl_text(c"machdep.cpu.brand_string").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_that_went_away_has_no_speed() {
        assert_eq!(speed((300, 50), (100, 60), 2.0), Speed { down: 100.0, up: 0.0 });
    }
}
