//! Power by part and clock speed. The kernel counts both in IOReport, which has
//! no public header, so the functions are declared here.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::Instant;

use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString};

use crate::registry::{Value, of_name, own};

#[repr(C)]
struct Subscription {
    _opaque: [u8; 0],
}

#[link(name = "IOReport")]
unsafe extern "C" {
    fn IOReportCopyChannelsInGroup(
        group: *const CFString,
        subgroup: *const CFString,
        a: u64,
        b: u64,
        c: u64,
    ) -> *mut CFDictionary;
    fn IOReportMergeChannels(into: *mut CFDictionary, from: *const CFDictionary, a: *const c_void);
    fn IOReportCreateSubscription(
        a: *const c_void,
        channels: *mut CFDictionary,
        subscribed: *mut *mut CFDictionary,
        b: u64,
        c: *const c_void,
    ) -> *mut Subscription;
    fn IOReportCreateSamples(
        subscription: *mut Subscription,
        channels: *mut CFDictionary,
        a: *const c_void,
    ) -> *mut CFDictionary;
    fn IOReportCreateSamplesDelta(
        before: *const CFDictionary,
        after: *const CFDictionary,
        a: *const c_void,
    ) -> *mut CFDictionary;
    fn IOReportChannelGetGroup(channel: *const c_void) -> *const CFString;
    fn IOReportChannelGetChannelName(channel: *const c_void) -> *const CFString;
    fn IOReportChannelGetUnitLabel(channel: *const c_void) -> *const CFString;
    fn IOReportSimpleGetIntegerValue(channel: *const c_void, a: i32) -> i64;
    fn IOReportStateGetCount(channel: *const c_void) -> i32;
    fn IOReportStateGetNameForIndex(channel: *const c_void, index: i32) -> *const CFString;
    fn IOReportStateGetResidency(channel: *const c_void, index: i32) -> i64;
}

/// Watts by part, and the clock speed of the cores that did something, in MHz.
/// Newer versions of macOS move some counters only now and then for normal apps.
/// Those parts are `None`, and so is a part that did nothing yet.
#[derive(Clone, Copy, Debug, Default)]
pub struct Power {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    /// The Neural Engine.
    pub neural: Option<f64>,
    pub memory: Option<f64>,
    pub efficient_mhz: Option<f64>,
    pub fast_mhz: Option<f64>,
}

pub struct Reader {
    subscription: *mut Subscription,
    channels: CFRetained<CFDictionary>,
    before: Option<(CFRetained<CFDictionary>, Instant)>,
    /// The speeds that the two kinds of cores can run at, in MHz.
    speeds: [Vec<f64>; 2],
    /// The parts whose counters moved since the start.
    counted: [bool; PARTS],
    /// The parts whose counters moved at the last reading.
    moved: [bool; PARTS],
}

const PARTS: usize = 4;
/// These parts always use some power, so their counters move all the time or
/// can't be used. The others can rest.
const NEVER_REST: [bool; PARTS] = [true, false, false, true];

/// The power of a part, if its counter can be trusted. One that stood still and
/// then jumps holds the energy of a long time, and not of the last seconds.
fn trusted(watts: f64, never_rests: bool, moved_before: bool, counted: bool) -> Option<f64> {
    let ok = if never_rests { watts > 0.0 && moved_before } else { counted };
    ok.then_some(watts)
}

/// Processor, graphics, Neural Engine or memory.
fn part(name: &str) -> Option<usize> {
    match name {
        n if n.ends_with("CPU Energy") => Some(0),
        n if n.ends_with("GPU Energy") => Some(1),
        n if n.starts_with("ANE") => Some(2),
        n if n.starts_with("DRAM") => Some(3),
        _ => None,
    }
}

// SAFETY: nothing here is tied to a thread, and a reader has one user at a time.
unsafe impl Send for Reader {}

/// The speeds are in a table of pairs: hertz, and a voltage.
fn speeds(key: &str) -> Vec<f64> {
    let table = of_name(c"pmgr").iter().find_map(|e| e.get(key));
    let Some(Value::Bytes(bytes)) = table else { return Vec::new() };
    let hertz = bytes.as_chunks::<8>().0.iter().map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]));
    hertz.filter(|h| *h > 0).map(|h| f64::from(h) / 1e6).collect()
}

/// # Safety
/// `text` must be null or a valid string that outlives this call.
unsafe fn copy(text: *const CFString) -> String {
    // SAFETY: as above.
    unsafe { text.as_ref() }.map(ToString::to_string).unwrap_or_default()
}

fn joules(count: i64, unit: &str) -> f64 {
    let count = count.max(0) as f64;
    match unit.trim() {
        "mJ" => count / 1e3,
        "uJ" => count / 1e6,
        "nJ" => count / 1e9,
        _ => 0.0,
    }
}

/// The mean speed of a core while it was not idle.
fn speed(states: &[(String, i64)], speeds: &[f64]) -> Option<(f64, f64)> {
    let active: Vec<f64> = states
        .iter()
        .filter(|(name, _)| !matches!(name.as_str(), "IDLE" | "DOWN" | "OFF"))
        .map(|(_, time)| (*time).max(0) as f64)
        .collect();
    let time: f64 = active.iter().sum();
    if active.len() != speeds.len() || time == 0.0 {
        return None;
    }
    Some((active.iter().zip(speeds).map(|(t, s)| t * s).sum::<f64>(), time))
}

impl Reader {
    pub fn new() -> Option<Reader> {
        let energy = CFString::from_str("Energy Model");
        let stats = CFString::from_str("CPU Stats");
        let cores = CFString::from_str("CPU Core Performance States");
        // SAFETY: the names are valid, and the calls hand over what they made.
        unsafe {
            let all = own(IOReportCopyChannelsInGroup(&raw const *energy, null(), 0, 0, 0))?;
            let more = own(IOReportCopyChannelsInGroup(&raw const *stats, &raw const *cores, 0, 0, 0));
            let all_mut = (&raw const *all).cast_mut();
            if let Some(more) = more {
                IOReportMergeChannels(all_mut, &raw const *more, null());
            }
            let mut subscribed = null_mut();
            let subscription =
                IOReportCreateSubscription(null(), all_mut, &raw mut subscribed, 0, null());
            let channels = own(subscribed)?;
            if subscription.is_null() {
                return None;
            }
            let speeds = [speeds("voltage-states1-sram"), speeds("voltage-states5-sram")];
            let (counted, moved) = ([false; PARTS], [false; PARTS]);
            let mut reader =
                Reader { subscription, channels, before: None, speeds, counted, moved };
            reader.before = Some((reader.sample()?, Instant::now()));
            Some(reader)
        }
    }

    fn sample(&self) -> Option<CFRetained<CFDictionary>> {
        let channels = (&raw const *self.channels).cast_mut();
        // SAFETY: subscription and channels belong together, and live as long as `self`.
        unsafe { own(IOReportCreateSamples(self.subscription, channels, null())) }
    }

    /// Means since the last call.
    pub fn read(&mut self) -> Option<Power> {
        let now = (self.sample()?, Instant::now());
        let (before, then) = self.before.replace(now)?;
        let (after, at) = self.before.as_ref()?;
        let seconds = at.duration_since(then).as_secs_f64();
        if seconds < 0.05 {
            return None;
        }
        // SAFETY: both are samples of this subscription.
        let delta =
            unsafe { own(IOReportCreateSamplesDelta(&raw const *before, &raw const **after, null())) }?;
        let mut watts = [0.0; PARTS];
        // For each kind of core: speed times time, and time.
        let mut busy = [(0.0, 0.0); 2];
        each_channel(&delta, |channel| {
            // SAFETY: `channel` is a channel of the sample, which is alive. Its
            // strings are borrowed, and copied at once.
            unsafe {
                let group = copy(IOReportChannelGetGroup(channel));
                let name = copy(IOReportChannelGetChannelName(channel));
                if group == "CPU Stats" {
                    let kind = usize::from(!name.starts_with('E'));
                    let states: Vec<(String, i64)> = (0..IOReportStateGetCount(channel))
                        .map(|i| {
                            let state = copy(IOReportStateGetNameForIndex(channel, i));
                            (state, IOReportStateGetResidency(channel, i))
                        })
                        .collect();
                    if let Some((product, time)) = speed(&states, &self.speeds[kind]) {
                        busy[kind].0 += product;
                        busy[kind].1 += time;
                    }
                    return;
                }
                let Some(part) = part(&name) else { return };
                let unit = copy(IOReportChannelGetUnitLabel(channel));
                watts[part] += joules(IOReportSimpleGetIntegerValue(channel, 0), &unit) / seconds;
            }
        });
        let mean = |(product, time): (f64, f64)| (time > 0.0).then(|| product / time);
        for (counted, watts) in self.counted.iter_mut().zip(watts) {
            *counted |= watts > 0.0;
        }
        let moved = std::mem::replace(&mut self.moved, watts.map(|w| w > 0.0));
        let part = |i: usize| trusted(watts[i], NEVER_REST[i], moved[i], self.counted[i]);
        Some(Power {
            cpu: part(0),
            gpu: part(1),
            neural: part(2),
            memory: part(3),
            efficient_mhz: mean(busy[0]),
            fast_mhz: mean(busy[1]),
        })
    }

    /// The highest speed of the efficiency and the performance cores, in MHz.
    pub fn top_speeds(&self) -> [Option<f64>; 2] {
        self.speeds.each_ref().map(|s| s.iter().copied().reduce(f64::max))
    }
}

fn each_channel(sample: &CFDictionary, mut look: impl FnMut(*const c_void)) {
    let key = CFString::from_static_str("IOReportChannels");
    // SAFETY: the key is an object, as all keys of a sample are.
    let list = unsafe { sample.value((&raw const *key).cast()) };
    // SAFETY: a sample keeps its channels in an array under this key.
    let Some(list) = (unsafe { list.cast::<CFArray>().as_ref() }) else { return };
    for i in 0..list.count() {
        // SAFETY: the index is in the array.
        look(unsafe { list.value_at_index(i) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_the_mean_while_active() {
        let states = |t: [i64; 4]| {
            ["DOWN", "IDLE", "V0P1", "V1P0"].map(String::from).into_iter().zip(t).collect::<Vec<_>>()
        };
        let (product, time) = speed(&states([50, 900, 30, 10]), &[600.0, 3000.0]).unwrap();
        assert_eq!(product / time, 1200.0);
        assert!(speed(&states([0, 100, 0, 0]), &[600.0, 3000.0]).is_none());
        // A table that does not fit the states says nothing.
        assert!(speed(&states([0, 0, 1, 1]), &[600.0]).is_none());
    }

    #[test]
    fn a_counter_that_jumps_is_not_trusted() {
        // The energy of minutes, in the two seconds of one reading.
        assert_eq!(trusted(2589.6, true, false, true), None);
        assert_eq!(trusted(0.0, true, true, true), None);
        assert_eq!(trusted(12.0, true, true, true), Some(12.0));
        // Graphics may do nothing for a while.
        assert_eq!(trusted(0.0, false, false, true), Some(0.0));
        assert_eq!(trusted(0.0, false, false, false), None);
    }

    #[test]
    fn units_of_energy() {
        assert_eq!(joules(1500, "mJ"), 1.5);
        assert_eq!(joules(2_000_000_000, "nJ"), 2.0);
        assert_eq!(joules(5, "ticks"), 0.0);
    }
}
