//! The processor: how busy each core is.

use crate::registry::sysctl;

/// The parts of a core's time, which only ever grow (and wrap around).
type Ticks = [u32; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Core {
    /// From 0 to 1.
    pub load: f32,
    /// Efficiency cores are slower and need less power.
    pub efficient: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Cpu {
    /// All cores together, from 0 to 1.
    pub load: f32,
    pub user: f32,
    pub system: f32,
    pub cores: Vec<Core>,
    /// How many threads wanted to run, over 1, 5 and 15 minutes.
    pub average: [f64; 3],
}

pub struct Reader {
    before: Vec<Ticks>,
    efficient: usize,
}

unsafe extern "C" {
    static mach_task_self_: u32;
    fn mach_host_self() -> u32;
    fn vm_deallocate(task: u32, address: usize, size: usize) -> i32;
}

/// User, system, idle and nice, for each core.
fn ticks() -> Vec<Ticks> {
    const LOAD_INFO: i32 = 2;
    let (mut cores, mut numbers) = (0u32, 0u32);
    let mut info: *mut i32 = std::ptr::null_mut();
    // SAFETY: the call fills in the three values. It makes `info` for us.
    unsafe {
        #[allow(deprecated)]
        let done = libc::host_processor_info(
            host(),
            LOAD_INFO,
            &raw mut cores,
            &raw mut info,
            &raw mut numbers,
        );
        if done != 0 || info.is_null() {
            return Vec::new();
        }
        let all = std::slice::from_raw_parts(info.cast::<u32>(), numbers as usize);
        let ticks = all.as_chunks::<4>().0.to_vec();
        vm_deallocate(mach_task_self_, info as usize, numbers as usize * 4);
        ticks
    }
}

/// The port of this Mac. Each call would add a reference, so it is made once.
fn host() -> u32 {
    static HOST: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // SAFETY: the call has no conditions.
    *HOST.get_or_init(|| unsafe { mach_host_self() })
}

/// The share of time that went to user, system and nice since `before`.
fn shares(before: Ticks, now: Ticks) -> [f32; 3] {
    let spent: [u32; 4] = std::array::from_fn(|i| now[i].wrapping_sub(before[i]));
    let all = spent.iter().map(|t| *t as f32).sum::<f32>().max(1.0);
    [spent[0] as f32 / all, spent[1] as f32 / all, spent[3] as f32 / all]
}

/// Adds up shares. Rounding can put the sum of a full core just above 1.
fn total(shares: [f32; 3]) -> f32 {
    shares.iter().sum::<f32>().min(1.0)
}

impl Default for Reader {
    fn default() -> Reader {
        // The efficiency cores have the first numbers on Apple silicon.
        let efficient = sysctl::<i32>(c"hw.perflevel1.logicalcpu").unwrap_or(0);
        Reader { before: ticks(), efficient: efficient.max(0) as usize }
    }
}

impl Reader {
    /// The load since the last call.
    pub fn read(&mut self) -> Cpu {
        let now = ticks();
        let parts: Vec<[f32; 3]> =
            self.before.iter().zip(&now).map(|(b, n)| shares(*b, *n)).collect();
        self.before = now;
        let count = parts.len().max(1) as f32;
        let sum = |i: usize| parts.iter().map(|p| p[i]).sum::<f32>() / count;
        let (user, system) = (sum(0) + sum(2), sum(1));
        let cores = parts
            .iter()
            .enumerate()
            .map(|(i, p)| Core { load: total(*p), efficient: i < self.efficient })
            .collect();
        let mut average = [0.0; 3];
        // SAFETY: there is room for three numbers.
        unsafe { libc::getloadavg(average.as_mut_ptr(), 3) };
        Cpu { load: total([user, system, 0.0]), user, system, cores, average }
    }
}

/// When the Mac started, as seconds since 1970.
pub fn started() -> Option<i64> {
    sysctl::<[i64; 2]>(c"kern.boottime").map(|t| t[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_survive_a_counter_that_wraps() {
        let before = [u32::MAX - 9, 100, 1000, 0];
        let now = [40, 125, 1025, 0];
        assert_eq!(shares(before, now), [0.5, 0.25, 0.0]);
        assert_eq!(shares(now, now), [0.0; 3]);
    }

    #[test]
    fn a_full_core_is_never_above_one() {
        let mut above = 0;
        for user in 1..200 {
            for system in 1..50 {
                let s = shares([0; 4], [user, system, 0, 7]);
                above += usize::from(s.iter().sum::<f32>() > 1.0);
                assert!(total(s) <= 1.0, "{s:?}");
            }
        }
        // Without the limit, some of these would be.
        assert!(above > 0);
    }

    #[test]
    fn a_busy_core_shows() {
        let mut reader = Reader::default();
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 300 {
            std::hint::spin_loop();
        }
        let cpu = reader.read();
        assert!(cpu.cores.len() > 1);
        assert!(cpu.cores.iter().any(|c| c.load > 0.3), "{cpu:?}");
        assert!((0.0..=1.0).contains(&cpu.load));
    }
}
