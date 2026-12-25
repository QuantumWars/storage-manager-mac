//! What each app used between two moments: processor, disk, energy, graphics
//! and network.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use crate::{gpu, net};

/// Counters of one process. They only ever grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Nanoseconds of processor time.
    pub cpu: u64,
    pub read: u64,
    pub written: u64,
    /// In nanojoules.
    pub energy: u64,
    /// Nanoseconds of graphics time.
    pub gpu: u64,
    pub received: u64,
    pub sent: u64,
}

impl Counts {
    fn zip(self, o: Counts, f: fn(u64, u64) -> u64) -> Counts {
        Counts {
            cpu: f(self.cpu, o.cpu),
            read: f(self.read, o.read),
            written: f(self.written, o.written),
            energy: f(self.energy, o.energy),
            gpu: f(self.gpu, o.gpu),
            received: f(self.received, o.received),
            sent: f(self.sent, o.sent),
        }
    }

    pub fn plus(self, other: Counts) -> Counts {
        self.zip(other, u64::saturating_add)
    }

    /// What was added since `before`. A counter that went down, as when a
    /// connection closed, counts as nothing.
    fn since(self, before: Counts) -> Counts {
        self.zip(before, u64::saturating_sub)
    }
}

#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    pub path: PathBuf,
    pub is_app: bool,
    /// What it used in `seconds`.
    pub used: Counts,
    pub pids: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct Usage {
    pub seconds: f64,
    pub apps: Vec<App>,
}

/// Which slower sources to ask as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Also {
    pub gpu: bool,
    pub network: bool,
}

/// A process, told apart from a later one with the same number.
type Id = (i32, u64);

#[derive(Default)]
pub struct Tracker {
    before: HashMap<Id, Counts>,
    at: Option<Instant>,
    /// The sources of the last reading. A new source has no value to compare with.
    also: Also,
    paths: HashMap<Id, PathBuf>,
}

/// As in the header of macOS, up to the fields that are used here.
#[repr(C)]
struct ResourceUse {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    _a: [u64; 6],
    start: u64,
    _b: [u64; 7],
    disk_read: u64,
    disk_written: u64,
    _c: [u64; 22],
    energy: u64,
    _d: [u64; 15],
}

// The sizes and places of `rusage_info_v6`.
const _: () = {
    assert!(size_of::<ResourceUse>() == 464);
    assert!(std::mem::offset_of!(ResourceUse, start) == 80);
    assert!(std::mem::offset_of!(ResourceUse, disk_read) == 144);
    assert!(std::mem::offset_of!(ResourceUse, energy) == 336);
};

/// Nanoseconds for a tick of the clock that counts processor time.
fn tick() -> f64 {
    static TICK: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *TICK.get_or_init(|| {
        let mut base = [0u32; 2];
        unsafe extern "C" {
            fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
        }
        // SAFETY: the struct of macOS is two such numbers.
        unsafe { mach_timebase_info(&raw mut base) };
        if base[1] == 0 { 1.0 } else { f64::from(base[0]) / f64::from(base[1]) }
    })
}

/// `None` for a process of another user.
fn own_counts(pid: i32) -> Option<(u64, Counts)> {
    const V6: i32 = 6;
    let mut info = std::mem::MaybeUninit::<ResourceUse>::zeroed();
    // SAFETY: `info` has the size of the struct that goes with this version.
    let done = unsafe { libc::proc_pid_rusage(pid, V6, info.as_mut_ptr().cast()) };
    if done != 0 {
        return None;
    }
    // SAFETY: the struct holds only integers.
    let i = unsafe { info.assume_init() };
    let counts = Counts {
        cpu: ((i.user_time + i.system_time) as f64 * tick()) as u64,
        read: i.disk_read,
        written: i.disk_written,
        energy: i.energy,
        ..Counts::default()
    };
    Some((i.start, counts))
}

/// Processor time of every process. `ps` may see those of other users too.
fn times_of_all() -> HashMap<i32, u64> {
    let Ok(out) = Command::new("/bin/ps").args(["-Axo", "pid=,time="]).output() else {
        return HashMap::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .filter_map(|line| {
            let (pid, time) = line.trim().split_once(' ')?;
            Some((pid.parse().ok()?, parse_time(time.trim())?))
        })
        .collect()
}

/// Reads times such as `12:34.56` or `1-02:03:04` as nanoseconds.
fn parse_time(text: &str) -> Option<u64> {
    let (days, clock) = text.split_once('-').unwrap_or(("0", text));
    let mut seconds = 0.0;
    for part in clock.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(((days.parse::<f64>().ok()? * 86_400.0 + seconds) * 1e9) as u64)
}

impl Tracker {
    /// What was used since the last call. The first one gives nothing.
    pub fn read(&mut self, also: Also) -> Usage {
        let times = times_of_all();
        let gpu = if also.gpu { gpu::by_process() } else { HashMap::new() };
        let network = if also.network { net::by_process() } else { HashMap::new() };
        let mut now = HashMap::with_capacity(times.len());
        let mut paths = HashMap::with_capacity(times.len());
        let mut apps: HashMap<PathBuf, App> = HashMap::new();
        for pid in memory::pids() {
            let (start, mut counts) = match own_counts(pid) {
                Some(own) => own,
                None => {
                    let Some(cpu) = times.get(&pid) else { continue };
                    (0, Counts { cpu: *cpu, ..Counts::default() })
                }
            };
            counts.gpu = gpu.get(&pid).copied().unwrap_or(0);
            if let Some(t) = network.get(&pid) {
                (counts.received, counts.sent) = (t.received, t.sent);
            }
            let id = (pid, start);
            // Without a start time, an old number may have a new program.
            let known = self.paths.remove(&id).filter(|_| start != 0);
            let Some(path) = known.or_else(|| memory::path_of(pid)) else { continue };
            let used = match self.before.get(&id) {
                Some(before) => {
                    let mut used = counts.since(*before);
                    // The first value of a source is all of the past, not news.
                    if !self.also.gpu {
                        used.gpu = 0;
                    }
                    if !self.also.network {
                        (used.received, used.sent) = (0, 0);
                    }
                    used
                }
                // A process that is new since the last call.
                None if self.at.is_some() && start != 0 => counts,
                None => Counts::default(),
            };
            let group = memory::group_of(&path);
            let app = apps.entry(group.path.clone()).or_insert_with(|| App {
                name: group.name,
                path: group.path,
                is_app: group.is_app,
                used: Counts::default(),
                pids: Vec::new(),
            });
            app.used = app.used.plus(used);
            app.pids.push(pid);
            now.insert(id, counts);
            paths.insert(id, path);
        }
        let at = Instant::now();
        let first = self.at.is_none();
        let seconds = self.at.replace(at).map_or(0.0, |b| at.duration_since(b).as_secs_f64());
        self.before = now;
        self.paths = paths;
        self.also = also;
        if first {
            return Usage::default();
        }
        Usage { seconds, apps: apps.into_values().collect() }
    }
}

impl Usage {
    /// The apps that used the most of something, without those that used none.
    pub fn top(&self, count: usize, what: impl Fn(&Counts) -> u64) -> Vec<&App> {
        let mut apps: Vec<&App> = self.apps.iter().filter(|a| what(&a.used) > 0).collect();
        apps.sort_by_key(|a| std::cmp::Reverse(what(&a.used)));
        apps.truncate(count);
        apps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_of_ps() {
        assert_eq!(parse_time("0:01.50"), Some(1_500_000_000));
        assert_eq!(parse_time("123:45.00"), Some(7_425_000_000_000));
        assert_eq!(parse_time("1-01:00:00"), Some(90_000_000_000_000));
        assert_eq!(parse_time("x"), None);
    }

    #[test]
    fn a_counter_that_fell_is_nothing() {
        let before = Counts { cpu: 10, sent: 500, ..Counts::default() };
        let now = Counts { cpu: 25, sent: 100, ..Counts::default() };
        assert_eq!(now.since(before), Counts { cpu: 15, ..Counts::default() });
    }

    /// Nanoseconds of processor time that this process has had.
    fn own_time() -> u64 {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: there is room for one time.
        assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &raw mut t) }, 0);
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    }

    #[test]
    fn own_work_shows() {
        let mut tracker = Tracker::default();
        let before = own_time();
        assert!(tracker.read(Also::default()).apps.is_empty());
        let start = own_time();
        // By its own time and not by the clock, since the Mac may be busy.
        while own_time() < start + 200_000_000 {
            std::hint::spin_loop();
        }
        let end = own_time();
        let usage = tracker.read(Also::default());
        let after = own_time();
        let me = std::process::id() as i32;
        let app = usage.apps.iter().find(|a| a.pids.contains(&me)).unwrap();
        // What was measured lies between the time inside and around the readings.
        let (least, most) = ((end - start) * 98 / 100, (after - before) * 102 / 100);
        assert!((least..=most).contains(&app.used.cpu), "{least} {} {most}", app.used.cpu);
    }
}
