//! History: what the disk looked like, what was cleaned, how memory did.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

pub use rusqlite::Error;
pub type Result<T> = rusqlite::Result<T>;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS scans (
    id INTEGER PRIMARY KEY, at INTEGER NOT NULL,
    size INTEGER NOT NULL, free INTEGER NOT NULL, seconds REAL NOT NULL);
CREATE TABLE IF NOT EXISTS parts (
    scan INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    category TEXT NOT NULL, bytes INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS folders (
    scan INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    path TEXT NOT NULL, bytes INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS folders_by_scan ON folders(scan);
CREATE TABLE IF NOT EXISTS cleanups (
    id INTEGER PRIMARY KEY, at INTEGER NOT NULL, title TEXT NOT NULL, path TEXT NOT NULL,
    action TEXT NOT NULL, bytes INTEGER NOT NULL, result TEXT);
CREATE TABLE IF NOT EXISTS memory (
    at INTEGER PRIMARY KEY, used INTEGER NOT NULL, compressed INTEGER NOT NULL,
    cached INTEGER NOT NULL, swap INTEGER NOT NULL, pressure INTEGER NOT NULL,
    available INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS app_memory (
    at INTEGER NOT NULL, app TEXT NOT NULL, bytes INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS app_memory_by_app ON app_memory(app, at);
CREATE INDEX IF NOT EXISTS app_memory_by_time ON app_memory(at);
CREATE TABLE IF NOT EXISTS live (
    at INTEGER PRIMARY KEY, seconds REAL NOT NULL, cpu REAL NOT NULL, gpu REAL NOT NULL,
    received REAL NOT NULL, sent REAL NOT NULL, read REAL NOT NULL, written REAL NOT NULL,
    celsius REAL, watts REAL, battery INTEGER);
CREATE TABLE IF NOT EXISTS app_use (
    day INTEGER NOT NULL, app TEXT NOT NULL, cpu REAL NOT NULL, read INTEGER NOT NULL,
    written INTEGER NOT NULL, energy REAL NOT NULL, received INTEGER NOT NULL,
    sent INTEGER NOT NULL, PRIMARY KEY (day, app)) WITHOUT ROWID;
";

/// Folders smaller than this are not kept in the history.
const FOLDER_KEPT: u64 = 50_000_000;
const FOLDER_DEPTH: usize = 8;
const SCANS_KEPT: i64 = 60;
const MEMORY_DAYS: i64 = 30;
const APP_DAYS: i64 = 7;
const USE_DAYS: i64 = 90;

pub struct Store(Connection);

/// What the Mac did over some seconds that end at `at`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveSample {
    pub at: i64,
    pub seconds: f64,
    /// Load of all cores, and of graphics, from 0 to 1.
    pub cpu: f64,
    pub gpu: f64,
    /// Bytes in these seconds.
    pub received: f64,
    pub sent: f64,
    pub read: f64,
    pub written: f64,
    pub celsius: Option<f64>,
    pub watts: Option<f64>,
    pub battery: Option<f64>,
}

/// What an app used over some time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppUse {
    pub app: String,
    /// Seconds of processor time.
    pub cpu: f64,
    pub read: u64,
    pub written: u64,
    /// In joules.
    pub energy: f64,
    pub received: u64,
    pub sent: u64,
}

/// How far local time is ahead of UTC, in seconds.
fn offset(at: i64) -> i64 {
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: both pointers are valid, and a zeroed `tm` is a valid value.
    unsafe {
        libc::localtime_r(&raw const at, tm.as_mut_ptr());
        tm.assume_init().tm_gmtoff
    }
}

/// The number of the day in local time.
pub fn today() -> i64 {
    let at = now();
    (at + offset(at)).div_euclid(86_400)
}

/// When this day began, as seconds since 1970.
pub fn midnight() -> i64 {
    let at = now();
    at - (at + offset(at)).rem_euclid(86_400)
}

#[derive(Clone, Debug)]
pub struct PastScan {
    pub id: i64,
    pub at: i64,
    pub size: u64,
    pub free: u64,
}

#[derive(Clone, Debug)]
pub struct Cleanup {
    pub at: i64,
    pub title: String,
    pub path: String,
    pub action: String,
    pub bytes: u64,
    /// `None` if the app stopped in the middle of it.
    pub result: Option<String>,
}

impl Cleanup {
    /// Tells if something was cleaned. The window writes the text of the result.
    pub fn worked(&self) -> bool {
        let good = ["Deleted", "Cleaned with ", "Moved to the Trash"];
        self.result.as_deref().is_some_and(|r| good.iter().any(|g| r.starts_with(g)))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MemorySample {
    pub at: i64,
    pub used: u64,
    pub compressed: u64,
    pub cached: u64,
    pub swap: u64,
    pub pressure: u8,
    pub available: u32,
}

/// A folder that changed between two scans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub before: u64,
    pub after: u64,
}

impl Change {
    pub fn delta(&self) -> i64 {
        self.after as i64 - self.before as i64
    }
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(folder) = path.parent() {
            // If this fails, opening the database says why.
            let _ = std::fs::create_dir_all(folder);
        }
        Self::prepare(Connection::open(path)?)
    }

    /// Opens a history that is there already, and never changes it.
    pub fn open_to_read(path: &Path) -> Result<Store> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        // When no program has the history open, SQLite would make a file next to it.
        // A reader that may not write tells it instead that nobody else is there.
        let alone = !path.with_extension("db-wal").exists();
        let db = if alone {
            let mut uri = String::from("file:");
            for b in path.as_os_str().as_encoded_bytes() {
                match b {
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => {
                        uri.push(*b as char);
                    }
                    _ => uri.push_str(&format!("%{b:02X}")),
                }
            }
            uri.push_str("?immutable=1");
            Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI)?
        } else {
            Connection::open_with_flags(path, flags)?
        };
        db.busy_timeout(Duration::from_secs(5))?;
        Ok(Store(db))
    }

    pub fn in_memory() -> Result<Store> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(db: Connection) -> Result<Store> {
        // The menu bar and the window use it at the same time.
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.execute_batch(SCHEMA)?;
        Ok(Store(db))
    }

    pub fn add_scan(&mut self, scan: &scan::Scan, ledger: &scan::Ledger, seconds: f64) -> Result<i64> {
        let mut folders = Vec::new();
        collect(&scan.tree, &scan::display_path(&scan.root), 0, &mut folders);
        let t = self.0.transaction()?;
        t.execute(
            "INSERT INTO scans (at, size, free, seconds) VALUES (?, ?, ?, ?)",
            params![now(), ledger.size as i64, ledger.bytes(scan::Category::Free) as i64, seconds],
        )?;
        let id = t.last_insert_rowid();
        {
            let mut add = t.prepare("INSERT INTO parts VALUES (?, ?, ?)")?;
            for line in &ledger.lines {
                add.execute(params![id, line.category.label(), line.bytes as i64])?;
            }
            let mut add = t.prepare("INSERT INTO folders VALUES (?, ?, ?)")?;
            for (path, bytes) in &folders {
                add.execute(params![id, path.to_string_lossy(), *bytes as i64])?;
            }
        }
        t.execute(
            "DELETE FROM scans WHERE id NOT IN (SELECT id FROM scans ORDER BY id DESC LIMIT ?)",
            [SCANS_KEPT],
        )?;
        t.commit()?;
        Ok(id)
    }

    /// Newest first.
    pub fn scans(&self) -> Result<Vec<PastScan>> {
        let mut q = self.0.prepare("SELECT id, at, size, free FROM scans ORDER BY id DESC")?;
        let rows = q.query_map([], |r| {
            Ok(PastScan {
                id: r.get(0)?,
                at: r.get(1)?,
                size: r.get::<_, i64>(2)? as u64,
                free: r.get::<_, i64>(3)? as u64,
            })
        })?;
        rows.collect()
    }

    fn folders(&self, scan: i64) -> Result<HashMap<PathBuf, u64>> {
        let mut q = self.0.prepare("SELECT path, bytes FROM folders WHERE scan = ?")?;
        let rows = q.query_map([scan], |r| {
            Ok((PathBuf::from(r.get::<_, String>(0)?), r.get::<_, i64>(1)? as u64))
        })?;
        rows.collect()
    }

    /// The parts of the disk in a scan, by the names of their categories.
    pub fn parts(&self, scan: i64) -> Result<Vec<(String, u64)>> {
        let mut q = self.0.prepare("SELECT category, bytes FROM parts WHERE scan = ?")?;
        let rows = q.query_map([scan], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        rows.collect()
    }

    /// The folders behind the change between two scans, the largest change first.
    pub fn changes(&self, before: i64, after: i64) -> Result<Vec<Change>> {
        self.changes_in(before, after, |_| true)
    }

    /// As `changes`, as if only the folders were there that `keep` wants.
    pub fn changes_in(
        &self,
        before: i64,
        after: i64,
        keep: impl Fn(&Path) -> bool,
    ) -> Result<Vec<Change>> {
        let (mut before, mut after) = (self.folders(before)?, self.folders(after)?);
        before.retain(|path, _| keep(path));
        after.retain(|path, _| keep(path));
        Ok(changes(&before, &after))
    }

    /// Notes a cleanup before it starts. Give the result to `finish_cleanup`.
    pub fn start_cleanup(&self, title: &str, path: &Path, action: &str, bytes: u64) -> Result<i64> {
        self.0.execute(
            "INSERT INTO cleanups (at, title, path, action, bytes) VALUES (?, ?, ?, ?, ?)",
            params![now(), title, path.to_string_lossy(), action, bytes as i64],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn finish_cleanup(&self, id: i64, result: &str) -> Result<()> {
        self.0.execute("UPDATE cleanups SET result = ? WHERE id = ?", params![result, id])?;
        Ok(())
    }

    pub fn cleanups(&self, limit: u32) -> Result<Vec<Cleanup>> {
        let mut q = self.0.prepare(
            "SELECT at, title, path, action, bytes, result FROM cleanups ORDER BY id DESC LIMIT ?",
        )?;
        let rows = q.query_map([limit], |r| {
            Ok(Cleanup {
                at: r.get(0)?,
                title: r.get(1)?,
                path: r.get(2)?,
                action: r.get(3)?,
                bytes: r.get::<_, i64>(4)? as u64,
                result: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_memory(&mut self, at: i64, s: &memory::System, apps: &[(String, u64)]) -> Result<()> {
        let t = self.0.transaction()?;
        t.execute(
            "INSERT OR REPLACE INTO memory VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                at,
                s.used() as i64,
                s.compressed as i64,
                s.cached as i64,
                s.swap_used as i64,
                s.pressure as i64,
                s.available_percent
            ],
        )?;
        {
            let mut add = t.prepare_cached("INSERT INTO app_memory VALUES (?, ?, ?)")?;
            for (app, bytes) in apps {
                add.execute(params![at, app, *bytes as i64])?;
            }
        }
        t.commit()
    }

    pub fn forget_old_memory(&self) -> Result<()> {
        let day = 86_400;
        self.0.execute("DELETE FROM memory WHERE at < ?", [now() - MEMORY_DAYS * day])?;
        self.0.execute("DELETE FROM app_memory WHERE at < ?", [now() - APP_DAYS * day])?;
        self.0.execute("DELETE FROM live WHERE at < ?", [now() - MEMORY_DAYS * day])?;
        self.0.execute("DELETE FROM app_use WHERE day < ?", [today() - USE_DAYS])?;
        Ok(())
    }

    pub fn memory_since(&self, at: i64) -> Result<Vec<MemorySample>> {
        let mut q = self.0.prepare(
            "SELECT at, used, compressed, cached, swap, pressure, available
             FROM memory WHERE at >= ? ORDER BY at",
        )?;
        let rows = q.query_map([at], |r| {
            Ok(MemorySample {
                at: r.get(0)?,
                used: r.get::<_, i64>(1)? as u64,
                compressed: r.get::<_, i64>(2)? as u64,
                cached: r.get::<_, i64>(3)? as u64,
                swap: r.get::<_, i64>(4)? as u64,
                pressure: r.get(5)?,
                available: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    /// Samples by app, oldest first.
    pub fn apps_since(&self, at: i64) -> Result<HashMap<String, Vec<(i64, u64)>>> {
        let mut q =
            self.0.prepare("SELECT app, at, bytes FROM app_memory WHERE at >= ? ORDER BY at")?;
        let mut rows = q.query([at])?;
        let mut all: HashMap<String, Vec<(i64, u64)>> = HashMap::new();
        while let Some(r) = rows.next()? {
            let bytes = r.get::<_, i64>(2)? as u64;
            all.entry(r.get(0)?).or_default().push((r.get(1)?, bytes));
        }
        Ok(all)
    }

    pub fn add_live(&self, s: &LiveSample) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT OR REPLACE INTO live VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                s.at, s.seconds, s.cpu, s.gpu, s.received, s.sent, s.read, s.written, s.celsius,
                s.watts, s.battery
            ])?;
        Ok(())
    }

    /// Samples since `at`, with means over steps of `step` seconds.
    pub fn live_since(&self, at: i64, step: i64) -> Result<Vec<LiveSample>> {
        let mut q = self.0.prepare(
            "SELECT max(at), sum(seconds), sum(cpu * seconds) / sum(seconds),
                    sum(gpu * seconds) / sum(seconds), sum(received), sum(sent), sum(read),
                    sum(written), avg(celsius), avg(watts), avg(battery)
             FROM live WHERE at >= ? AND seconds > 0 GROUP BY at / ? ORDER BY at",
        )?;
        let rows = q.query_map([at, step.max(1)], |r| {
            Ok(LiveSample {
                at: r.get(0)?,
                seconds: r.get(1)?,
                cpu: r.get(2)?,
                gpu: r.get(3)?,
                received: r.get(4)?,
                sent: r.get(5)?,
                read: r.get(6)?,
                written: r.get(7)?,
                celsius: r.get(8)?,
                watts: r.get(9)?,
                battery: r.get(10)?,
            })
        })?;
        rows.collect()
    }

    /// Adds what apps used to the sums of the day.
    pub fn add_use(&mut self, day: i64, apps: &[AppUse]) -> Result<()> {
        let t = self.0.transaction()?;
        {
            let mut add = t.prepare_cached(
                "INSERT INTO app_use VALUES (?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(day, app) DO UPDATE SET
                    cpu = cpu + excluded.cpu, read = read + excluded.read,
                    written = written + excluded.written, energy = energy + excluded.energy,
                    received = received + excluded.received, sent = sent + excluded.sent",
            )?;
            for a in apps {
                add.execute(params![
                    day, a.app, a.cpu, a.read as i64, a.written as i64, a.energy,
                    a.received as i64, a.sent as i64
                ])?;
            }
        }
        t.commit()
    }

    /// Sums by app since a day, that day included.
    pub fn use_since(&self, day: i64) -> Result<Vec<AppUse>> {
        let mut q = self.0.prepare(
            "SELECT app, sum(cpu), sum(read), sum(written), sum(energy), sum(received), sum(sent)
             FROM app_use WHERE day >= ? GROUP BY app",
        )?;
        let rows = q.query_map([day], |r| {
            Ok(AppUse {
                app: r.get(0)?,
                cpu: r.get(1)?,
                read: r.get::<_, i64>(2)? as u64,
                written: r.get::<_, i64>(3)? as u64,
                energy: r.get(4)?,
                received: r.get::<_, i64>(5)? as u64,
                sent: r.get::<_, i64>(6)? as u64,
            })
        })?;
        rows.collect()
    }

    pub fn last_scan_at(&self) -> Result<Option<i64>> {
        self.0
            .query_row("SELECT at FROM scans ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
            .optional()
    }
}

fn collect(node: &scan::Node, path: &Path, depth: usize, out: &mut Vec<(PathBuf, u64)>) {
    if node.sizes.on_disk < FOLDER_KEPT || !node.is_dir() {
        return;
    }
    out.push((path.to_path_buf(), node.sizes.on_disk));
    if depth < FOLDER_DEPTH {
        for child in &node.children {
            collect(child, &path.join(&child.name), depth + 1, out);
        }
    }
}

/// Keeps the deepest folder that explains most of a change, so that one new
/// file is not reported again for every folder above it.
fn changes(before: &HashMap<PathBuf, u64>, after: &HashMap<PathBuf, u64>) -> Vec<Change> {
    let mut all: HashMap<&Path, Change> = HashMap::new();
    for path in before.keys().chain(after.keys()) {
        let change = Change {
            path: path.clone(),
            before: before.get(path).copied().unwrap_or(0),
            after: after.get(path).copied().unwrap_or(0),
        };
        if change.delta().unsigned_abs() >= FOLDER_KEPT {
            all.insert(path, change);
        }
    }
    let mut explained: HashMap<&Path, i64> = HashMap::new();
    for (path, change) in &all {
        if let Some(parent) = path.parent() {
            *explained.entry(parent).or_default() += change.delta();
        }
    }
    let mut kept: Vec<Change> = all
        .iter()
        .filter(|(path, change)| {
            let rest = change.delta() - explained.get(*path).copied().unwrap_or(0);
            rest.unsigned_abs() >= FOLDER_KEPT
                && rest.unsigned_abs() * 5 >= change.delta().unsigned_abs()
        })
        .map(|(_, change)| change.clone())
        .collect();
    kept.sort_by(|a, b| {
        b.delta().unsigned_abs().cmp(&a.delta().unsigned_abs()).then(a.path.cmp(&b.path))
    });
    kept
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const MB: u64 = 1_000_000;

    fn map(list: &[(&str, u64)]) -> HashMap<PathBuf, u64> {
        list.iter().map(|(p, mb)| (PathBuf::from(p), mb * MB)).collect()
    }

    #[test]
    fn a_change_is_reported_where_it_happened() {
        let before = map(&[("/", 1000), ("/a", 600), ("/a/b", 500), ("/c", 300)]);
        let after = map(&[("/", 1900), ("/a", 1400), ("/a/b", 1300), ("/c", 400)]);
        let found: Vec<_> =
            changes(&before, &after).into_iter().map(|c| (c.path, c.after - c.before)).collect();
        assert_eq!(found, [("/a/b".into(), 800 * MB), ("/c".into(), 100 * MB)]);
    }

    #[test]
    fn a_new_and_a_gone_folder_count() {
        let found = changes(&map(&[("/old", 200)]), &map(&[("/new", 300)]));
        assert_eq!(found[0], Change { path: "/new".into(), before: 0, after: 300 * MB });
        assert_eq!(found[1].delta(), -200 * MB as i64);
    }

    #[test]
    fn cleanups_and_memory_come_back() {
        let mut store = Store::in_memory().unwrap();
        let id = store.start_cleanup("Cache", Path::new("/x"), "delete", 5).unwrap();
        assert_eq!(store.cleanups(9).unwrap()[0].result, None);
        store.finish_cleanup(id, "done").unwrap();
        assert_eq!(store.cleanups(9).unwrap()[0].result.as_deref(), Some("done"));

        let system = memory::system().unwrap();
        store.add_memory(100, &system, &[("A".into(), 7)]).unwrap();
        store.add_memory(160, &system, &[("A".into(), 9)]).unwrap();
        assert_eq!(store.memory_since(150).unwrap().len(), 1);
        assert_eq!(store.apps_since(0).unwrap()["A"], [(100, 7), (160, 9)]);
        store.forget_old_memory().unwrap();
        assert!(store.memory_since(0).unwrap().is_empty());
    }

    #[test]
    fn live_samples_become_means() {
        let store = Store::in_memory().unwrap();
        let sample = |at, seconds, cpu, sent| LiveSample {
            at, seconds, cpu, sent, battery: Some(50.0), ..LiveSample::default()
        };
        store.add_live(&sample(600, 60.0, 0.2, 100.0)).unwrap();
        store.add_live(&sample(660, 20.0, 0.6, 300.0)).unwrap();
        store.add_live(&sample(1300, 60.0, 0.5, 1.0)).unwrap();
        let all = store.live_since(0, 600).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].at, all[0].seconds, all[0].sent), (660, 80.0, 400.0));
        assert!((all[0].cpu - 0.3).abs() < 1e-9);
        assert_eq!((all[0].celsius, all[0].battery), (None, Some(50.0)));
        assert_eq!(store.live_since(1000, 60).unwrap().len(), 1);
    }

    #[test]
    fn a_reader_sees_new_figures_and_changes_nothing() {
        let folder = std::env::temp_dir().join(format!("store read?-{}", std::process::id()));
        let path = folder.join("history.db");
        assert!(Store::open_to_read(&path).is_err());
        assert!(!path.exists());
        let store = Store::open(&path).unwrap();
        let reader = Store::open_to_read(&path).unwrap();
        store.start_cleanup("Cache", Path::new("/x"), "delete", 5).unwrap();
        assert_eq!(reader.cleanups(9).unwrap().len(), 1);
        assert!(reader.start_cleanup("Cache", Path::new("/x"), "delete", 5).is_err());
        // Also in a folder that it can't write to, with nobody else there.
        drop((reader, store));
        assert!(!folder.join("history.db-wal").exists());
        let mode = |m| std::fs::set_permissions(&folder, PermissionsExt::from_mode(m)).unwrap();
        mode(0o500);
        let found = Store::open_to_read(&path).and_then(|s| s.cleanups(9));
        mode(0o700);
        assert_eq!(found.unwrap().len(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn use_adds_up_by_day() {
        let mut store = Store::in_memory().unwrap();
        let used = |app: &str, cpu, written| AppUse {
            app: app.into(), cpu, written, ..AppUse::default()
        };
        store.add_use(10, &[used("A", 1.0, 5), used("B", 2.0, 0)]).unwrap();
        store.add_use(10, &[used("A", 0.5, 7)]).unwrap();
        store.add_use(11, &[used("A", 1.0, 1)]).unwrap();
        let mut all = store.use_since(10).unwrap();
        all.sort_by(|a, b| a.app.cmp(&b.app));
        assert_eq!(all, [used("A", 2.5, 13), used("B", 2.0, 0)]);
        assert_eq!(store.use_since(11).unwrap(), [used("A", 1.0, 1)]);
    }
}
