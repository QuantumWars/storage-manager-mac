//! History: what the disk looked like, what was cleaned, how memory did.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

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
";

/// Folders smaller than this are not kept in the history.
const FOLDER_KEPT: u64 = 50_000_000;
const FOLDER_DEPTH: usize = 8;
const SCANS_KEPT: i64 = 60;
const MEMORY_DAYS: i64 = 30;
const APP_DAYS: i64 = 7;

pub struct Store(Connection);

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

    /// The folders behind the change between two scans, the largest change first.
    pub fn changes(&self, before: i64, after: i64) -> Result<Vec<Change>> {
        Ok(changes(&self.folders(before)?, &self.folders(after)?))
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
}
