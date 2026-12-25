//! Measures ten seconds with this crate and with the tools of macOS at once.

use std::process::{Command, Stdio};
use std::time::Duration;

use live::usage::{Also, Tracker};
use live::{Monitor, Want, disk, net};

fn run(program: &str, args: &[&str]) -> std::process::Child {
    Command::new(program).args(args).stdout(Stdio::piped()).spawn().expect("the tool starts")
}

fn text(child: std::process::Child) -> String {
    String::from_utf8_lossy(&child.wait_with_output().expect("the tool ends").stdout).into_owned()
}

/// Received and sent bytes of all `en` interfaces.
fn netstat() -> (u64, u64) {
    let out = text(run("/usr/sbin/netstat", &["-ibn"]));
    let rows = out.lines().filter(|l| l.starts_with("en") && l.contains("<Link#"));
    rows.fold((0, 0), |sum, row| {
        let numbers: Vec<u64> = row.split_whitespace().filter_map(|w| w.parse().ok()).collect();
        // The last seven are packets, errors, bytes in, packets, errors, bytes out, collisions.
        let n = numbers.len();
        (sum.0 + numbers[n - 5], sum.1 + numbers[n - 2])
    })
}

fn main() {
    let (mut monitor, mut tracker) = (Monitor::default(), Tracker::default());
    let top = run("/usr/bin/top", &["-l", "2", "-s", "10", "-n", "6", "-o", "cpu", "-stats", "pid,cpu,command"]);
    let iostat = run("/usr/sbin/iostat", &["-d", "-K", "-w", "10", "-c", "2", "disk0"]);
    // Both tools first take a moment to start.
    std::thread::sleep(Duration::from_millis(700));
    monitor.read(Want::ALL);
    tracker.read(Also::default());
    let (net_before, tool_before) = (net::traffic(), netstat());
    let disk_before = disk::traffic();
    std::thread::sleep(Duration::from_secs(10));
    let now = monitor.read(Want::ALL);
    let usage = tracker.read(Also::default());
    let (net_after, tool_after) = (net::traffic(), netstat());
    let disk_after = disk::traffic();

    let top = text(top);
    let last = top.rsplit("CPU usage:").next().unwrap_or_default();
    println!("processor  here {:.1}% user {:.1}% system", now.cpu.user * 100.0, now.cpu.system * 100.0);
    println!("           top {}", last.lines().next().unwrap_or_default());
    let mib = (disk_after.read + disk_after.written - disk_before.read - disk_before.written) as f64 / 1048576.0;
    println!("disk       here {:.2} MiB/s\n           iostat {}", mib / now.seconds, text(iostat).lines().last().unwrap_or_default());
    println!("network    here {} in, {} out", net_after.received - net_before.received, net_after.sent - net_before.sent);
    println!("           netstat {} in, {} out", tool_after.0 - tool_before.0, tool_after.1 - tool_before.1);
    println!("by process, top:");
    last.lines().skip_while(|l| !l.starts_with("PID")).skip(1).for_each(|l| println!("    {l}"));
    println!("by app, here:");
    for a in usage.top(6, |c| c.cpu) {
        println!("    {:.1} {} ({} processes)", a.used.cpu as f64 / 1e7 / usage.seconds, a.name, a.pids.len());
    }
    let b = now.battery.expect("a battery");
    println!("battery    here {}%, {:?} minutes, {} cycles", b.percent, b.minutes, b.cycles);
    println!("           pmset {}", text(run("/usr/bin/pmset", &["-g", "batt"])).lines().last().unwrap_or_default());
}
