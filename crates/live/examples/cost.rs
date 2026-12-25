//! How long each source takes, and how much processor time it needs.

use std::hint::black_box;
use std::time::Instant;

fn cost(name: &str, mut read: impl FnMut()) {
    const TIMES: u32 = 20;
    let used = || {
        // SAFETY: the struct holds only integers, and the call fills it in.
        let mut r = unsafe { std::mem::zeroed::<libc::rusage>() };
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut r) };
        let part = |t: libc::timeval| t.tv_sec as f64 * 1e3 + f64::from(t.tv_usec) / 1e3;
        part(r.ru_utime) + part(r.ru_stime)
    };
    let (start, before) = (Instant::now(), used());
    (0..TIMES).for_each(|_| read());
    let (wall, cpu) = (start.elapsed().as_secs_f64() * 1e3, used() - before);
    println!("{name:<10} {:>7.2} ms, processor {:>6.2} ms", wall / f64::from(TIMES), cpu / f64::from(TIMES));
}

fn main() {
    let mut cpu = live::cpu::Reader::default();
    cost("cpu", || _ = black_box(cpu.read()));
    cost("gpu", || _ = black_box(live::gpu::read()));
    cost("gpu apps", || _ = black_box(live::gpu::by_process()));
    cost("net", || _ = black_box(live::net::traffic()));
    cost("link", || _ = black_box(live::net::link()));
    cost("disk", || _ = black_box(live::disk::traffic()));
    cost("health", || _ = black_box(live::disk::health()));
    cost("battery", || _ = black_box(live::battery::read()));
    cost("awake", || _ = black_box(live::battery::keeps_awake()));
    if let Some(mut power) = live::report::Reader::new() {
        cost("power", || _ = black_box(power.read()));
    }
    if let Some(sensors) = live::sensors::Reader::new() {
        cost("sensors", || _ = black_box(sensors.read()));
    }
    let mut usage = live::usage::Tracker::default();
    cost("usage", || _ = black_box(usage.read(live::usage::Also::default())));
}
