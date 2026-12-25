//! Redundant data: exact duplicates, large files that nobody changed for long,
//! and what removed apps left behind.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use rayon::prelude::*;
use rules::Verdict;
use scan::{ArtifactKind, Node, Scan, display_path};

use crate::propose::{Item, days_since, item_for_choice};

/// Files with the same contents.
#[derive(Clone, Debug)]
pub struct Copies {
    /// Of one file.
    pub bytes: u64,
    /// The one to keep comes first: the oldest, then the shortest path.
    pub files: Vec<Copy>,
}

#[derive(Clone, Debug)]
pub struct Copy {
    pub item: Item,
    pub changed: i64,
}

impl Copies {
    pub fn wasted(&self) -> u64 {
        self.bytes * (self.files.len() as u64 - 1)
    }
}

#[derive(Clone)]
struct Candidate {
    path: PathBuf,
    bytes: u64,
    changed: i64,
}

/// Calls `each` with every large file that a person may have put there.
fn personal_files(scan: &Scan, home: &Path, each: &mut dyn FnMut(PathBuf, &Node)) {
    let root = display_path(&scan.root);
    let Some(node) = home.strip_prefix(&root).ok().and_then(|r| scan.tree.at(r)) else { return };
    let mut open: Vec<(PathBuf, &Node)> = vec![(home.to_path_buf(), node)];
    while let Some((path, node)) = open.pop() {
        for child in &node.children {
            let name = child.name.as_encoded_bytes();
            if name.starts_with(b".") || (path == home && name.eq_ignore_ascii_case(b"Library")) {
                continue;
            }
            let path = path.join(&child.name);
            if !child.is_dir() {
                each(path, child);
            } else if ArtifactKind::of_folder(name).is_none() && !is_package(&path) {
                open.push((path, child));
            }
        }
    }
}

/// Folders that Finder shows as one file. Taking a part out breaks them.
fn is_package(path: &Path) -> bool {
    const PACKAGES: &[&str] = &[
        "app", "appex", "framework", "bundle", "plugin", "photoslibrary", "musiclibrary",
        "tvlibrary", "aplibrary", "fcpbundle", "logicx", "band", "xcarchive", "xcodeproj",
        "pages", "numbers", "key", "sparsebundle", "utm", "pvm", "vmwarevm",
    ];
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PACKAGES.iter().any(|p| p.eq_ignore_ascii_case(e)))
}

/// Hashes the start and the end of a file, which tells most files apart.
fn quick_hash(path: &Path, bytes: u64) -> io::Result<blake3::Hash> {
    const PIECE: u64 = 64 << 10;
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    io::copy(&mut (&mut file).take(PIECE), &mut hasher)?;
    if bytes > PIECE {
        file.seek(SeekFrom::End(-(PIECE as i64)))?;
        io::copy(&mut file.take(PIECE), &mut hasher)?;
    }
    Ok(hasher.finalize())
}

fn full_hash(path: &Path, read: &AtomicU64) -> io::Result<blake3::Hash> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(hasher.finalize());
        }
        hasher.update(&buffer[..n]);
        read.fetch_add(n as u64, Relaxed);
    }
}

fn split_by<K: Eq + std::hash::Hash + Send>(
    groups: Vec<Vec<Candidate>>,
    key: impl Fn(&Candidate) -> Option<K> + Sync,
) -> Vec<Vec<Candidate>> {
    groups
        .into_par_iter()
        .flat_map(|group| {
            let mut by: HashMap<K, Vec<Candidate>> = HashMap::new();
            let keyed: Vec<_> = group.into_par_iter().map(|c| (key(&c), c)).collect();
            for (k, c) in keyed {
                if let Some(k) = k {
                    by.entry(k).or_default().push(c);
                }
            }
            by.into_values().filter(|g| g.len() > 1).collect::<Vec<_>>()
        })
        .collect()
}

/// Exact duplicates of `at_least` bytes or more, the most wasteful first.
/// `read` counts the bytes that were compared.
pub fn duplicates(scan: &Scan, home: &Path, at_least: u64, read: &AtomicU64) -> Vec<Copies> {
    let mut by_size: HashMap<u64, Vec<Candidate>> = HashMap::new();
    let mut seen = HashSet::new();
    personal_files(scan, home, &mut |path, node| {
        let (bytes, Some(id)) = (node.sizes.logical, node.file) else { return };
        // Hard links and full clones share their blocks, so they waste nothing.
        let first_link = seen.insert((id.dev, id.inode, 0));
        let first_clone = id.clone_id == 0 || seen.insert((id.dev, 0, id.clone_id));
        if bytes >= at_least && first_link && first_clone {
            by_size.entry(bytes).or_default().push(Candidate {
                path,
                bytes,
                changed: node.newest,
            });
        }
    });
    let groups = by_size.into_values().filter(|g| g.len() > 1).collect();
    let work = || {
        let groups = split_by(groups, |c| quick_hash(&c.path, c.bytes).ok());
        split_by(groups, |c| full_hash(&c.path, read).ok())
    };
    // Two readers keep the disk busy and leave the Mac usable.
    let same = match rayon::ThreadPoolBuilder::new().num_threads(2).build() {
        Ok(pool) => pool.install(work),
        Err(_) => work(),
    };

    let mut found: Vec<Copies> = same
        .into_iter()
        .filter_map(|mut group| {
            group.sort_by(|a, b| {
                let length = |c: &Candidate| c.path.as_os_str().len();
                a.changed.cmp(&b.changed).then(length(a).cmp(&length(b))).then(a.path.cmp(&b.path))
            });
            let bytes = group[0].bytes;
            let files: Vec<Copy> = group
                .into_iter()
                .filter_map(|c| {
                    let title = c.path.file_name()?.to_string_lossy().into_owned();
                    let mut item = item_for_choice(&c.path, home, c.bytes, title)?;
                    item.frees = c.bytes;
                    Some(Copy { item, changed: c.changed })
                })
                .collect();
            (files.len() > 1).then_some(Copies { bytes, files })
        })
        .collect();
    found.sort_by(|a, b| {
        b.wasted().cmp(&a.wasted()).then_with(|| {
            a.files[0].item.target.path.cmp(&b.files[0].item.target.path)
        })
    });
    found
}

/// Large files that nobody changed for `days`, the largest first.
pub fn old_files(scan: &Scan, home: &Path, at_least: u64, days: i64) -> Vec<Copy> {
    let mut found = Vec::new();
    personal_files(scan, home, &mut |path, node| {
        if node.sizes.on_disk < at_least || days_since(node.newest) < days {
            return;
        }
        let title = child_title(&path, home);
        if let Some(mut item) = item_for_choice(&path, home, node.sizes.on_disk, title) {
            if item.verdict == Verdict::Trash {
                item.frees = node.sizes.private;
                found.push(Copy { item, changed: node.newest });
            }
        }
    });
    found.sort_by_key(|c| std::cmp::Reverse(c.item.bytes));
    found
}

fn child_title(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).unwrap_or(path).display().to_string()
}

/// Bundle identifiers of the installed apps and of what is inside them.
pub fn installed_apps(home: &Path) -> HashSet<String> {
    let mut found = HashSet::new();
    let mut open: Vec<(PathBuf, usize)> = [
        PathBuf::from("/Applications"),
        "/System/Applications".into(),
        "/System/Library/CoreServices".into(),
        "/Library/PreferencePanes".into(),
        "/Library/Audio/Plug-Ins".into(),
        "/Library/Application Support".into(),
        home.join("Applications"),
        home.join("Library/PreferencePanes"),
    ]
    .into_iter()
    .map(|p| (p, 0))
    .collect();
    // Apps may also live anywhere else that Spotlight knows.
    if let Ok(out) = std::process::Command::new("/usr/bin/mdfind")
        .arg("kMDItemContentType == 'com.apple.application-bundle'")
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        open.extend(text.lines().map(|l| (PathBuf::from(l), 0)));
    }
    while let Some((folder, depth)) = open.pop() {
        for info in ["Contents/Info.plist", "Info.plist"] {
            let id = plist::Value::from_file(folder.join(info)).ok().and_then(|v| {
                Some(v.as_dictionary()?.get("CFBundleIdentifier")?.as_string()?.to_lowercase())
            });
            found.extend(id);
        }
        if depth < 6 {
            let Ok(entries) = std::fs::read_dir(&folder) else { continue };
            open.extend(
                entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .filter(|e| {
                        !matches!(e.file_name().to_str(), Some("Resources" | "MacOS" | "node_modules"))
                    })
                    .map(|e| (e.path(), depth + 1)),
            );
        }
    }
    found
}

/// The maker of an app: the first two parts of its identifier, without what
/// stands before them in the name of a shared container.
fn maker(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let mut parts: Vec<&str> = lower.split('.').collect();
    // A shared container starts with a team, `group`, or both.
    while parts.first().is_some_and(|p| {
        matches!(*p, "group" | "groups")
            || (p.len() == 10 && p.bytes().all(|b| b.is_ascii_alphanumeric()))
    }) {
        parts.remove(0);
    }
    (parts.len() >= 3 && parts.iter().all(|p| !p.is_empty()))
        .then(|| format!("{}.{}", parts[0], parts[1]))
}

/// Folders in the Library whose app is gone. If any app of the same maker is
/// still installed, its folders are left out.
pub fn leftovers(scan: &Scan, home: &Path, installed: &HashSet<String>, at_least: u64) -> Vec<Item> {
    // Not the caches: tools without an app keep theirs there too, and the cleanup
    // list covers them.
    const PLACES: &[&str] = &[
        "Library/Application Support",
        "Library/Containers",
        "Library/Group Containers",
        "Library/HTTPStorages",
        "Library/Saved Application State",
        "Library/WebKit",
    ];
    let makers: HashSet<String> = installed.iter().filter_map(|id| maker(&format!("{id}.x"))).collect();
    let root = display_path(&scan.root);
    let Some(home_node) = home.strip_prefix(&root).ok().and_then(|r| scan.tree.at(r)) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for place in PLACES {
        let Some(node) = home_node.at(Path::new(place)) else { continue };
        for child in node.children.iter().filter(|c| c.is_dir()) {
            let Some(name) = child.name.to_str() else { continue };
            let gone = maker(name).is_some_and(|m| !makers.contains(&m));
            if !gone || child.sizes.on_disk < at_least {
                continue;
            }
            let path = home.join(place).join(name);
            let title = format!("{name} in {}", place.trim_start_matches("Library/"));
            let Some(mut item) = item_for_choice(&path, home, child.sizes.on_disk, title) else {
                continue;
            };
            if item.verdict == Verdict::Trash {
                item.frees = child.sizes.private;
                item.note = "No installed app of this maker was found".into();
                found.push(item);
            }
        }
    }
    found.sort_by_key(|i| std::cmp::Reverse(i.bytes));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makers() {
        assert_eq!(maker("com.spotify.client").as_deref(), Some("com.spotify"));
        assert_eq!(maker("group.net.whatsapp.WhatsApp.shared").as_deref(), Some("net.whatsapp"));
        assert_eq!(maker("EQHXZ8M8AV.group.com.google.drivefs").as_deref(), Some("com.google"));
        assert_eq!(maker("Google"), None);
        assert_eq!(maker("some.folder"), None);
    }
}
