//! The commands for the terminal. They are a program of their own, without the
//! Full Disk Access of the app. Otherwise any program could start the app with a
//! command, and read the names in folders that macOS closes to it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use scan::{Ledger, Node, Progress, Scan, display_path, volume};
use shared::format::size;
use shared::paths::home;

const HELP: &str = "\
Usage: storage-manager-cli <command>

  scan [FOLDER] [--json]   explain what uses the disk, or one folder
  clean --dry-run          list what could be cleaned. Clean in the app's window
  live [--json]            what the Mac does now: load, heat, power, traffic

A scan sees what the terminal may see. For all of it, turn on Full Disk Access
for the terminal, or scan in the app's window.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // End quietly if the reader of a pipe closes it, as other tools do.
    // SAFETY: no other thread runs yet, and this is the default action.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let flags: Vec<&str> = args.iter().map(String::as_str).filter(|a| a.starts_with("--")).collect();
    let words: Vec<&str> =
        args.iter().map(String::as_str).filter(|a| !a.starts_with("--")).collect();
    let done = match words.as_slice() {
        ["scan"] => scan_disk(flags.contains(&"--json")),
        ["scan", folder] => scan_folder(Path::new(folder)),
        ["live"] => live_now(flags.contains(&"--json")),
        ["clean"] if flags.contains(&"--dry-run") => dry_run(),
        _ => {
            print!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Scans while a line on the terminal shows how far it is.
fn scan_with_progress(root: &Path) -> std::io::Result<(Scan, Duration)> {
    use std::io::{IsTerminal, Write};
    let progress = Progress::default();
    let start = Instant::now();
    let done = std::sync::atomic::AtomicBool::new(false);
    let result = std::thread::scope(|s| {
        if std::io::stderr().is_terminal() {
            s.spawn(|| {
                while !done.load(Relaxed) {
                    let files = progress.files.load(Relaxed);
                    eprint!("\r{files} files, {}   ", size(progress.bytes.load(Relaxed)));
                    let _ = std::io::stderr().flush();
                    std::thread::sleep(Duration::from_millis(200));
                }
                eprint!("\r{:50}\r", "");
            });
        }
        let result = scan::scan(root, &progress);
        done.store(true, Relaxed);
        result
    });
    Ok((result?, start.elapsed()))
}

/// Two readings with a second between them, since most figures are rates.
fn live_now(json: bool) -> std::io::Result<()> {
    use shared::format::{celsius, memory as ram, percent, speed, watts};
    use live::usage::{Also, Tracker};
    let (mut monitor, mut tracker) = (live::Monitor::default(), Tracker::default());
    monitor.read(live::Want::ALL);
    tracker.read(Also::default());
    std::thread::sleep(Duration::from_secs(1));
    let now = monitor.read(live::Want::ALL);
    let usage = tracker.read(Also::default());
    let system = memory::system()?;
    let health = live::disk::health();
    let sensors = now.sensors.clone().unwrap_or_default();
    let heat = sensors.at(live::Place::Processor).map(|h| h.mean);
    let gpu = now.gpu.unwrap_or_default();
    let top = usage.top(8, |c| c.cpu);
    let share = |a: &live::usage::App| a.used.cpu as f64 / 1e9 / usage.seconds.max(0.001);
    if json {
        let apps: Vec<_> = top
            .iter()
            .map(|a| serde_json::json!({"name": a.name, "cores": share(a)}))
            .collect();
        let out = serde_json::json!({
            "processor": now.cpu.load, "graphics": gpu.load,
            "memory_used": system.used(), "memory_total": system.total,
            "memory_pressure": system.pressure.label(), "swap_used": system.swap_used,
            "disk_read_per_second": now.disk.down, "disk_written_per_second": now.disk.up,
            "received_per_second": now.net.down, "sent_per_second": now.net.up,
            "processor_celsius": heat, "watts": sensors.total_watts,
            "fans_rpm": sensors.fans.iter().map(|f| f.rpm).collect::<Vec<_>>(),
            "battery_percent": now.battery.as_ref().map(|b| b.percent),
            "ssd_life_used_percent": health.map(|h| h.used_percent),
            "ssd_written": health.map(|h| h.written), "busiest_apps": apps,
        });
        println!("{out:#}");
        return Ok(());
    }
    let line = |name: &str, value: String| println!("{name:<14} {value}");
    line("Processor", percent(now.cpu.load.into()));
    line("Graphics", percent(gpu.load.into()));
    let pressure = system.pressure.label().to_lowercase();
    line("Memory", format!("{} of {}, pressure {pressure}", ram(system.used()), ram(system.total)));
    line("Disk", format!("reads {}, writes {}", speed(now.disk.down), speed(now.disk.up)));
    line("Network", format!("receives {}, sends {}", speed(now.net.down), speed(now.net.up)));
    if let Some(heat) = heat {
        line("Heat", celsius(heat));
    }
    if let Some(w) = sensors.total_watts {
        line("Power", watts(w));
    }
    if let Some(b) = &now.battery {
        line("Battery", format!("{}%, health {}%", b.percent, b.health_percent()));
    }
    if let Some(h) = health {
        line("SSD", format!("{}% of its life used, {} written", h.used_percent, size(h.written)));
    }
    println!("\nBusiest apps. 100% is one core.");
    for a in top {
        println!("  {:>5}  {}", percent(share(a)), a.name);
    }
    Ok(())
}

fn scan_disk(json: bool) -> std::io::Result<()> {
    let container = volume::startup_container()?;
    let (scan, took) = scan_with_progress(Path::new(scan::DATA_VOLUME))?;
    let ledger = scan::ledger(&scan, &container, &home());
    let snapshots = volume::snapshots();
    if json {
        let value = serde_json::json!({
            "container": container,
            "ledger": ledger,
            "snapshots": snapshots,
            "seconds": took.as_secs_f64(),
            "files": scan.tree.sizes.files,
            "on_disk": scan.tree.sizes.on_disk,
            "allocated": scan.tree.sizes.allocated,
            "cloud_only": scan.tree.sizes.cloud_only,
            "unreadable_folders": scan.tree.sizes.unreadable,
            "unreadable": scan.unreadable.iter().map(|p| display_path(p)).collect::<Vec<_>>(),
        });
        println!("{value:#}");
        return Ok(());
    }
    print_ledger(&ledger);
    println!();
    if let Some(free) = volume::free_with_purgeable() {
        let purgeable = free.saturating_sub(volume::free_now()?);
        println!("macOS could purge {} more on demand.", size(purgeable));
    }
    println!("Local snapshots: {}", snapshots.len());
    println!(
        "{} files in {:.1} s. {} folders could not be read.",
        scan.tree.sizes.files,
        took.as_secs_f64(),
        scan.tree.sizes.unreadable
    );
    print_artifacts(&scan);
    Ok(())
}

fn print_ledger(ledger: &Ledger) {
    println!("Disk: {}\n", size(ledger.size));
    for line in &ledger.lines {
        let share = line.bytes as f64 / ledger.size as f64 * 100.0;
        println!("{:>9}  {share:>4.1}%  {}", size(line.bytes), line.category.label());
        for (path, bytes) in line.top.iter().take(4).filter(|t| t.1 > 500_000_000) {
            if line.top.len() > 1 {
                println!("{:>26}  {}", size(*bytes), path.display());
            }
        }
    }
    let sum: u64 = ledger.lines.iter().map(|l| l.bytes).sum();
    println!("\nSum of the parts: {}", size(sum));
}

fn print_artifacts(scan: &Scan) {
    println!("\nProject build folders:");
    for kind in scan::ArtifactKind::ALL {
        let all: Vec<_> = scan.artifacts.iter().filter(|a| a.kind == kind).collect();
        if !all.is_empty() {
            let bytes = all.iter().map(|a| a.sizes.on_disk).sum();
            println!("{:>9}  {:>4}x  {}", size(bytes), all.len(), kind.label());
        }
    }
}

fn scan_folder(folder: &Path) -> std::io::Result<()> {
    let (scan, took) = scan_with_progress(folder)?;
    let t = &scan.tree.sizes;
    println!("{}: {} on disk", display_path(&scan.root).display(), size(t.on_disk));
    println!("  {} without clone and hard link savings, {} of contents", size(t.allocated), size(t.logical));
    if t.cloud_only > 0 {
        println!("  {} only in iCloud", size(t.cloud_only));
    }
    let show = |n: &Node| {
        let slash = if n.is_dir() { "/" } else { "" };
        println!("{:>9}  {}{slash}", size(n.sizes.on_disk), n.name.to_string_lossy());
    };
    scan.tree.children.iter().take(20).for_each(show);
    println!(
        "{} files in {:.1} s. {} folders could not be read.",
        t.files,
        took.as_secs_f64(),
        t.unreadable
    );
    Ok(())
}

fn dry_run() -> std::io::Result<()> {
    use clean::{Verdict, explain};
    let home = home();
    let (scan, _) = scan_with_progress(&home)?;
    let plan = clean::propose(&scan, &home, &clean::Running::now());
    let mut group = None;
    for item in &plan.items {
        if group != Some(item.group) {
            println!("\n{}\n  {}", item.group.label(), item.group.explain());
            group = Some(item.group);
        }
        let tick = if item.suggested { "[x]" } else { "[ ]" };
        println!("{:>9}  {tick} {}", size(item.frees), item.title);
        if item.bytes > item.frees + item.bytes / 10 {
            println!("               The rest of its {} is shared with other files", size(item.bytes));
        }
        if let Verdict::Refuse(r) = item.verdict {
            println!("               {}. {}", explain(r), item.note);
        } else if !item.note.is_empty() {
            println!("               {}", item.note);
        }
    }
    let ticked: Vec<_> = plan.items.iter().filter(|i| i.suggested).collect();
    let paths: Vec<PathBuf> = ticked.iter().map(|i| i.target.path.clone()).collect();
    println!(
        "\nTicked: {} items, {} on disk. Deleting them would free {}.",
        ticked.len(),
        size(ticked.iter().map(|i| i.bytes).sum()),
        size(scan::measure::freed_by(&paths))
    );
    println!("Nothing was changed.");
    Ok(())
}
