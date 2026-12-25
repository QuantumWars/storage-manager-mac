//! Numbers and times for people.

/// Decimal units, as Finder uses.
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..999_500 => format!("{:.0} KB", b / 1e3),
        999_500..999_500_000 => format!("{:.0} MB", b / 1e6),
        999_500_000..99_950_000_000 => format!("{:.1} GB", b / 1e9),
        99_950_000_000..999_500_000_000 => format!("{:.0} GB", b / 1e9),
        _ => format!("{:.1} TB", b / 1e12),
    }
}

/// Binary units, as Activity Monitor uses for memory.
pub fn memory(bytes: u64) -> String {
    let b = bytes as f64;
    const MB: f64 = 1_048_576.0;
    if b < 1000.0 * MB { format!("{:.0} MB", b / MB) } else { format!("{:.1} GB", b / MB / 1024.0) }
}

/// Bytes per second. Tiny amounts are noise.
pub fn speed(bytes: f64) -> String {
    if bytes < 1000.0 { "0 KB/s".into() } else { format!("{}/s", fine_size(bytes as u64)) }
}

/// As `size`, with a decimal where it matters for something that moves.
fn fine_size(bytes: u64) -> String {
    match bytes {
        1_000_000..99_950_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => size(bytes),
    }
}

/// A share from 0 to 1.
pub fn percent(share: f64) -> String {
    format!("{:.0}%", 100.0 * share)
}

/// Puts spaces as wide as a digit in front, so that a number keeps its width.
pub fn padded(text: &str, width: usize) -> String {
    let missing = width.saturating_sub(text.chars().count());
    format!("{}{text}", "\u{2007}".repeat(missing))
}

pub fn minutes(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub fn watts(watts: f64) -> String {
    format!("{watts:.1} W")
}

pub fn celsius(degrees: f64) -> String {
    format!("{degrees:.0} °C")
}

/// Time that a processor core worked.
pub fn work(seconds: f64) -> String {
    match seconds {
        s if s < 60.0 => format!("{s:.0} s"),
        s => minutes((s / 60.0).round() as u32),
    }
}

pub fn change(bytes: i64) -> String {
    let sign = if bytes < 0 { "−" } else { "+" };
    format!("{sign}{}", size(bytes.unsigned_abs()))
}

pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn local(at: i64) -> libc::tm {
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: both pointers are valid. A zeroed `tm` is a valid value, so it
    // does not matter if the call fails.
    unsafe {
        libc::localtime_r(&raw const at, tm.as_mut_ptr());
        tm.assume_init()
    }
}

/// Seconds that the clock here is ahead of UTC.
pub fn ahead_of_utc(at: i64) -> i64 {
    local(at).tm_gmtoff
}

pub fn clock(at: i64) -> String {
    let t = local(at);
    format!("{:02}:{:02}", t.tm_hour, t.tm_min)
}

pub fn clock_with_seconds(at: i64) -> String {
    format!("{}:{:02}", clock(at), local(at).tm_sec)
}

pub fn date(at: i64) -> String {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let t = local(at);
    let month = MONTHS.get(t.tm_mon as usize).copied().unwrap_or("");
    let year = t.tm_year + 1900;
    if year == local(store::now()).tm_year + 1900 {
        format!("{} {month}", t.tm_mday)
    } else {
        format!("{} {month} {year}", t.tm_mday)
    }
}

pub fn ago(at: i64) -> String {
    let minutes = (store::now() - at).max(0) / 60;
    match minutes {
        0 => "just now".into(),
        1..60 => count(minutes as usize, "minute ago", "minutes ago"),
        60..1440 => count(minutes as usize / 60, "hour ago", "hours ago"),
        _ => count(minutes as usize / 1440, "day ago", "days ago"),
    }
}

pub fn span(seconds: i64) -> String {
    let hours = seconds / 3600;
    if hours < 48 {
        count(hours.max(1) as usize, "hour", "hours")
    } else {
        count(hours as usize / 24, "day", "days")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(999_600_000), "1.0 GB");
        assert_eq!(size(494_384_795_648), "494 GB");
        assert_eq!(size(143_469_000_000_000), "143.5 TB");
        assert_eq!(memory(455 << 20), "455 MB");
        assert_eq!(memory(1 << 30), "1.0 GB");
        assert_eq!(change(-2_000_000), "−2 MB");
        assert_eq!((speed(12.0), speed(1_250_000.0)), ("0 KB/s".into(), "1.2 MB/s".into()));
    }

    #[test]
    fn times_and_widths() {
        assert_eq!((minutes(59), minutes(120), minutes(126)), ("59 min".into(), "2 h".into(), "2 h 6 min".into()));
        assert_eq!((work(42.4), work(5400.0)), ("42 s".into(), "1 h 30 min".into()));
        assert_eq!(padded("7%", 3), "\u{2007}7%");
        assert_eq!(padded("100%", 3), "100%");
    }
}
