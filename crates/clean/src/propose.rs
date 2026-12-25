//! Turns a scan into a list of things that could be cleaned.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rules::catalog::{CACHES, Cost};
use rules::{Facts, Origin, Refusal, Request, Verdict};
use scan::{ArtifactKind, Node, Scan, display_path};

use crate::remove::Target;
use crate::running::Running;

/// Smaller finds are not worth a line.
const WORTH_SHOWING: u64 = 20_000_000;
const UNKNOWN_WORTH_SHOWING: u64 = 100_000_000;
/// A project that nobody touched for this long is idle.
const IDLE_DAYS: i64 = 30;
const LOCK_FILES: &[&str] =
    &["package-lock.json", "yarn.lock", "pnpm-lock.yaml", "bun.lock", "bun.lockb"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    AppCaches,
    Builds,
    Models,
    Unknown,
    Chosen,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::AppCaches => "Caches of apps and tools",
            Group::Builds => "Build folders of projects",
            Group::Models => "Downloaded AI models",
            Group::Unknown => "Unknown caches",
            Group::Chosen => "Files you picked",
        }
    }

    pub fn explain(self) -> &'static str {
        match self {
            Group::AppCaches => "Deleted at once. The owner makes them again when it needs them.",
            Group::Builds => {
                "Deleted at once. Ticked only if the project was idle for 30 days."
            }
            Group::Models => "Deleted at once, but slow to download again. Never ticked for you.",
            Group::Unknown => {
                "In a cache folder, but not on the list of known caches. These go to the Trash."
            }
            Group::Chosen => "These go to the Trash, so you can put them back.",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub group: Group,
    pub title: String,
    pub target: Target,
    pub origin: Origin,
    pub verdict: Verdict,
    /// Space on disk, with shared blocks counted once.
    pub bytes: u64,
    /// What comes free if only this item goes.
    pub frees: u64,
    /// Suggested to the person. Nothing goes without a confirmation.
    pub suggested: bool,
    pub note: String,
    pub rebuild: String,
    /// The owner's own cleanup command.
    pub tool: Option<Vec<String>>,
    /// Keep the folder itself and remove only what is in it.
    pub keep_folder: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub items: Vec<Item>,
}

fn verdict(path: &Path, home: &Path, origin: Origin, in_use: bool) -> Verdict {
    use std::os::unix::ffi::OsStrExt;
    let facts = Facts { same_file: true, is_link: false, in_use, has_marker: true };
    rules::decide(&Request {
        path: path.as_os_str().as_bytes(),
        home: home.as_os_str().as_bytes(),
        origin,
        facts,
    })
}

/// Shared blocks need a closer look, which most folders don't need.
fn frees(path: &Path, sizes: scan::Sizes) -> u64 {
    if sizes.private >= sizes.on_disk / 50 * 49 {
        sizes.private
    } else {
        scan::measure::freed_by(&[path.to_path_buf()])
    }
}

pub fn days_since(seconds: i64) -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    (now - seconds).max(0) / 86_400
}

fn age(days: i64) -> String {
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..60 => format!("{days} days ago"),
        60..730 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

/// `home` as the file system spells it. The scan covers the home or more.
pub fn propose(scan: &Scan, home: &Path, running: &Running) -> Plan {
    let root = display_path(&scan.root);
    let mut items = Vec::new();
    if let Some(node) = home.strip_prefix(&root).ok().and_then(|r| scan.tree.at(r)) {
        caches(node, home, running, &mut items);
        unknown(node, home, running, &mut items);
    }
    builds(scan, home, running, &mut items);
    items.sort_by(|a, b| a.group.cmp(&b.group).then(b.bytes.cmp(&a.bytes)));
    Plan { items }
}

fn caches(home_node: &Node, home: &Path, running: &Running, items: &mut Vec<Item>) {
    for (index, cache) in CACHES.iter().enumerate() {
        let Some(node) = home_node.at(Path::new(cache.path)) else { continue };
        let folder = home.join(cache.path);
        let origin = Origin::Cache(index);
        let owner = running.owner(cache.owners);
        let busy = owner.is_some() || running.works_in(&folder);
        let note = match owner {
            Some(o) => format!("Quit {o} first"),
            None if busy => "A running program was started from it".to_string(),
            None => String::new(),
        };
        let mut push = |title: String, path: PathBuf, node: &Node, keep_folder: bool| {
            if node.sizes.on_disk < WORTH_SHOWING {
                return;
            }
            let Some(target) = Target::now(&path) else { return };
            let node_frees = frees(&path, node.sizes);
            let verdict = verdict(&path, home, origin, busy);
            items.push(Item {
                group: if cache.cost == Cost::High { Group::Models } else { Group::AppCaches },
                title,
                target,
                origin,
                verdict,
                bytes: node.sizes.on_disk,
                frees: node_frees,
                suggested: verdict == Verdict::Delete && cache.cost == Cost::Low,
                note: note.clone(),
                rebuild: cache.rebuild.to_string(),
                tool: (!cache.tool.is_empty())
                    .then(|| cache.tool.iter().map(ToString::to_string).collect()),
                keep_folder,
            });
        };
        if cache.each {
            for child in &node.children {
                let name = child.name.to_string_lossy();
                let nice = name.trim_start_matches("models--").replace("--", "/");
                push(format!("{}: {nice}", cache.title), folder.join(&child.name), child, false);
            }
        } else {
            push(cache.title.to_string(), folder, node, true);
        }
    }
}

/// Large folders in the places for caches that no rule knows.
fn unknown(home_node: &Node, home: &Path, running: &Running, items: &mut Vec<Item>) {
    for place in ["Library/Caches", ".cache"] {
        let Some(node) = home_node.at(Path::new(place)) else { continue };
        for child in &node.children {
            let relative = Path::new(place).join(&child.name);
            let known = CACHES.iter().any(|c| {
                let c = Path::new(c.path);
                c.starts_with(&relative) || relative.starts_with(c)
            });
            if known || child.sizes.on_disk < UNKNOWN_WORTH_SHOWING {
                continue;
            }
            let path = home.join(&relative);
            let busy = running.works_in(&path);
            let verdict = verdict(&path, home, Origin::Choice, busy);
            if verdict == Verdict::Refuse(Refusal::Protected) {
                continue;
            }
            let Some(target) = Target::now(&path) else { continue };
            items.push(Item {
                group: Group::Unknown,
                title: child.name.to_string_lossy().into_owned(),
                target,
                origin: Origin::Choice,
                verdict,
                bytes: child.sizes.on_disk,
                frees: frees(&home.join(&relative), child.sizes),
                suggested: false,
                note: format!("Last changed {}", age(days_since(child.newest))),
                rebuild: "Not known. Look inside before you remove it".into(),
                tool: None,
                keep_folder: false,
            });
        }
    }
}

fn builds(scan: &Scan, home: &Path, running: &Running, items: &mut Vec<Item>) {
    for a in &scan.artifacts {
        if a.sizes.on_disk < WORTH_SHOWING {
            continue;
        }
        let path = display_path(&a.path);
        let Some(project) = path.parent() else { continue };
        let busy = running.works_in(project);
        let verdict = verdict(&path, home, Origin::Build, busy);
        if matches!(verdict, Verdict::Refuse(r) if r != Refusal::InUse) {
            continue;
        }
        let Some(target) = Target::now(&path) else { continue };
        let days = days_since(a.project_newest);
        let shown = project.strip_prefix(home).unwrap_or(project).display();
        let folder = path.file_name().unwrap_or_default().to_string_lossy();
        let frees = frees(&path, a.sizes);
        // A packaged copy of an app has a package.json too, but no lock file.
        let exact = a.kind != ArtifactKind::NodeModules
            || LOCK_FILES.iter().any(|f| project.join(f).is_file());
        let note = if busy {
            "A program is working in this project".to_string()
        } else {
            format!("Project last changed {}", age(days))
        };
        items.push(Item {
            group: Group::Builds,
            title: format!("{folder} in {shown}"),
            target,
            origin: Origin::Build,
            verdict,
            bytes: a.sizes.on_disk,
            frees,
            suggested: verdict == Verdict::Delete
                && days >= IDLE_DAYS
                && exact
                && a.kind != ArtifactKind::PythonEnv,
            note,
            rebuild: format!("Comes back with: {}", a.kind.how_to_rebuild()),
            tool: None,
            keep_folder: false,
        });
    }
}

/// An item for something that the person picked, such as a duplicate.
pub fn item_for_choice(path: &Path, home: &Path, bytes: u64, title: String) -> Option<Item> {
    let target = Target::now(path)?;
    Some(Item {
        group: Group::Chosen,
        title,
        verdict: verdict(path, home, Origin::Choice, false),
        target,
        origin: Origin::Choice,
        bytes,
        frees: 0,
        suggested: false,
        note: String::new(),
        rebuild: "Put it back from the Trash".into(),
        tool: None,
        keep_folder: false,
    })
}
