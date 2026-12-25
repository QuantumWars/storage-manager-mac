//! Work in the background. Each job answers with one message.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::time::Duration;

use clean::finds::{Copies, Copy};
use clean::{Item, Outcome, Plan, Running, Target};
use eframe::egui::Context;
use scan::Progress;
use store::Store;

use shared::assist::Client;
use shared::last::{self, Saved};

use crate::connect::{self, Look};
use crate::data::{self, Data};
use crate::paths;

pub enum Msg {
    Loaded(Option<Arc<Data>>),
    Scanned(Result<Arc<Data>, String>),
    /// Follows after a scan was loaded or made.
    Planned(Plan),
    Freed(u64),
    Cleaned(Report),
    Found(Finds),
    Memory(Box<Memory>),
    Looked(Look),
    Connected(Result<(), String>),
}

#[derive(Default)]
pub struct Finds {
    pub copies: Vec<Copies>,
    pub old: Vec<Copy>,
    pub leftovers: Vec<Item>,
}

pub struct Memory {
    pub system: memory::System,
    pub apps: Vec<memory::App>,
}

/// One thing to clean.
#[derive(Clone)]
pub struct Task {
    pub item: Item,
    /// For a duplicate, the copy that stays. It must still be there.
    pub keeps: Option<Target>,
}

pub struct Report {
    pub done: Vec<(Item, Outcome)>,
    /// The measured change in free space.
    pub freed: u64,
}

/// Sends messages to the window and wakes it.
#[derive(Clone)]
pub struct Mail {
    pub tx: Sender<Msg>,
    pub ctx: Context,
}

impl Mail {
    fn send(&self, msg: Msg) -> bool {
        let sent = self.tx.send(msg).is_ok();
        self.ctx.request_repaint();
        sent
    }

    fn job(&self, work: impl FnOnce() -> Msg + Send + 'static) {
        let mail = self.clone();
        std::thread::spawn(move || {
            mail.send(work());
            give_back();
        });
    }

    pub fn load(&self, home: PathBuf) {
        let mail = self.clone();
        std::thread::spawn(move || {
            let saved = last::load(&paths::last_scan());
            let data = saved.map(|s| Arc::new(Data::new(s, &home)));
            mail.send(Msg::Loaded(data.clone()));
            if let Some(data) = data {
                mail.send(Msg::Planned(data.plan(&home)));
            }
            give_back();
        });
    }

    pub fn scan(&self, home: PathBuf, progress: Arc<Progress>) {
        let mail = self.clone();
        std::thread::spawn(move || {
            let result = data::scan_now(&progress).map_err(|e| e.to_string());
            let result = if progress.cancel.load(Relaxed) {
                Err("The scan was stopped".into())
            } else {
                result.map(|saved| Arc::new(keep(saved, &home)))
            };
            mail.send(Msg::Scanned(result.clone()));
            if let Ok(data) = result {
                mail.send(Msg::Planned(data.plan(&home)));
            }
            give_back();
        });
    }

    pub fn measure(&self, folders: Vec<PathBuf>) {
        self.job(move || Msg::Freed(scan::measure::freed_by(&folders)));
    }

    pub fn clean(&self, tasks: Vec<Task>, home: PathBuf, removed: Arc<AtomicU64>) {
        self.job(move || Msg::Cleaned(clean_all(tasks, &home, &removed)));
    }

    pub fn find(&self, data: Arc<Data>, home: PathBuf, read: Arc<AtomicU64>) {
        self.job(move || {
            let scan = &data.saved.scan;
            Msg::Found(Finds {
                copies: clean::finds::duplicates(scan, &home, 1 << 20, &read),
                old: clean::finds::old_files(scan, &home, 100_000_000, 180),
                leftovers: clean::finds::leftovers(
                    scan,
                    &home,
                    &clean::finds::installed_apps(&home),
                    5_000_000,
                ),
            })
        });
    }

    pub fn look_at_assistants(&self, home: PathBuf) {
        self.job(move || Msg::Looked(connect::look(&home, connect::server().ok().as_deref())));
    }

    /// Connects an assistant to the server, or disconnects it if there is none.
    pub fn connect(&self, client: Client, home: PathBuf, server: Option<PathBuf>) {
        let mail = self.clone();
        std::thread::spawn(move || {
            let result = match &server {
                Some(server) => connect::connect(client, &home, server),
                None => connect::disconnect(client, &home),
            };
            // First what is true now, since the dialog tells it.
            mail.send(Msg::Looked(connect::look(&home, connect::server().ok().as_deref())));
            mail.send(Msg::Connected(result));
        });
    }

    /// Reads the memory every two seconds while `wanted` is set.
    pub fn watch_memory(&self, wanted: Arc<AtomicBool>) {
        let mail = self.clone();
        std::thread::spawn(move || {
            let mut all = std::collections::HashMap::new();
            let mut round = 0u32;
            loop {
                if wanted.load(Relaxed) {
                    if round.is_multiple_of(5) {
                        all = memory::footprints_of_all();
                    }
                    round += 1;
                    let mut processes = memory::processes();
                    for p in &mut processes {
                        p.footprint = p.footprint.or_else(|| all.get(&p.pid).copied());
                    }
                    if let Ok(system) = memory::system() {
                        let apps = memory::apps(processes);
                        if !mail.send(Msg::Memory(Box::new(Memory { system, apps }))) {
                            return;
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
}

/// Saves a scan. The window shows it even if that fails.
fn keep(saved: Saved, home: &Path) -> Data {
    if let Err(e) = last::save(&saved, &paths::last_scan()) {
        eprintln!("could not save the scan: {e}");
    }
    let data = Data::new(saved, home);
    let added = Store::open(&paths::database())
        .and_then(|mut s| s.add_scan(&data.saved.scan, &data.ledger, data.saved.seconds));
    if let Err(e) = added {
        eprintln!("could not add to the history: {e}");
    }
    data
}

/// Hands memory that is no longer in use back to macOS. Otherwise the allocator
/// keeps it for later, and a large job happens only now and then.
fn give_back() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
    }
    // SAFETY: no zone means all of them, and no goal means as much as possible.
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

fn clean_all(tasks: Vec<Task>, home: &Path, removed: &AtomicU64) -> Report {
    let store = Store::open(&paths::database());
    let before = scan::volume::free_now().unwrap_or(0);
    let mut done = Vec::new();
    for task in &tasks {
        let item = &task.item;
        let outcome = clean_one(task, &tasks, home, removed, store.as_ref().ok());
        done.push((item.clone(), outcome));
    }
    // APFS gives blocks back shortly after the files are gone.
    let mut free = scan::volume::free_now().unwrap_or(0);
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(500));
        let now = scan::volume::free_now().unwrap_or(0);
        if now <= free {
            break;
        }
        free = now;
    }
    Report { done, freed: free.saturating_sub(before) }
}

fn clean_one(
    task: &Task,
    all: &[Task],
    home: &Path,
    removed: &AtomicU64,
    store: Option<&Store>,
) -> Outcome {
    let item = &task.item;
    if let Some(keeps) = &task.keeps {
        let goes_too = all.iter().any(|t| t.item.target.path == keeps.path);
        if goes_too || !keeps.is_unchanged() {
            return Outcome::Failed("The copy to keep is gone or changed, so this one stays".into());
        }
    }
    // Without a log there is no cleanup.
    let Some(store) = store else {
        return Outcome::Failed("The history could not be opened, so nothing was removed".into());
    };
    let action = format!("{:?}", item.verdict);
    let id = match store.start_cleanup(&item.title, &item.target.path, &action, item.frees) {
        Ok(id) => id,
        Err(e) => return Outcome::Failed(format!("The history could not be written: {e}")),
    };
    let outcome = clean::clean_item(item, home, &Running::now(), removed);
    let _ = store.finish_cleanup(id, &describe(&outcome));
    outcome
}

/// `store::Cleanup::worked` reads these words.
pub fn describe(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Deleted { left: 0, .. } => "Deleted".into(),
        Outcome::Deleted { left, .. } => {
            format!("Deleted, but {left} files or folders could not be removed")
        }
        Outcome::ByTool(tool) => format!("Cleaned with {tool}"),
        Outcome::Trashed(_) => "Moved to the Trash".into(),
        Outcome::Refused(r) => format!("Left alone. {}", clean::explain(*r)),
        Outcome::Failed(e) => format!("Failed. {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file in a home of its own, and a task to remove it.
    fn task(name: &str) -> (PathBuf, Task) {
        let home = std::env::temp_dir().join(format!("sm-work-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let home = clean::true_path(&home).unwrap();
        let file = home.join("copy");
        std::fs::write(&file, "same").unwrap();
        let item = clean::item_for_choice(&file, &home, 4, "copy".into()).unwrap();
        (home, Task { item, keeps: None })
    }

    #[test]
    fn the_log_tells_what_was_cleaned() {
        let outcomes = [
            Outcome::Deleted { files: 3, left: 0 },
            Outcome::Deleted { files: 3, left: 1 },
            Outcome::ByTool("npm cache clean --force".into()),
            Outcome::Trashed("/x".into()),
            Outcome::Failed("The disk said no".into()),
        ];
        for o in &outcomes {
            let noted = store::Cleanup {
                at: 0,
                title: String::new(),
                path: String::new(),
                action: String::new(),
                bytes: 0,
                result: Some(describe(o)),
            };
            assert_eq!(noted.worked(), o.worked(), "{o:?}");
        }
    }

    #[test]
    fn a_copy_stays_if_the_kept_one_is_gone() {
        let (home, mut task) = task("kept");
        let kept = home.join("kept");
        std::fs::write(&kept, "same").unwrap();
        task.keeps = clean::item_for_choice(&kept, &home, 4, "kept".into()).map(|i| i.target);
        std::fs::remove_file(&kept).unwrap();

        let store = Store::in_memory().unwrap();
        let all = [task.clone()];
        let outcome = clean_one(&task, &all, &home, &AtomicU64::new(0), Some(&store));
        assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
        assert!(home.join("copy").exists());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn nothing_goes_without_a_log() {
        let (home, task) = task("log");
        let all = [task.clone()];
        let outcome = clean_one(&task, &all, &home, &AtomicU64::new(0), None);
        assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
        assert!(home.join("copy").exists());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
