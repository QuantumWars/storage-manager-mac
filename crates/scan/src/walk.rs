//! The parallel walk that turns a folder into a tree of sizes.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::artifacts::ArtifactKind;
use crate::bulk::{self, Buffer, Kind};

/// Files and folders of at least this size get their own node.
pub const NODE_MIN: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sizes {
    /// Blocks on disk, with each hard link and each full clone counted once.
    pub on_disk: u64,
    /// Blocks on disk as `du` counts them, so clones count every time.
    pub allocated: u64,
    /// What a deletion is sure to free, since nothing else shares it.
    pub private: u64,
    /// Length of the contents.
    pub logical: u64,
    /// Contents that are only in iCloud.
    pub cloud_only: u64,
    pub files: u64,
    /// Folders that could not be read.
    pub unreadable: u64,
}

impl Sizes {
    pub fn add(&mut self, o: &Sizes) {
        self.on_disk += o.on_disk;
        self.allocated += o.allocated;
        self.private += o.private;
        self.logical += o.logical;
        self.cloud_only += o.cloud_only;
        self.files += o.files;
        self.unreadable += o.unreadable;
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct FileId {
    pub dev: i32,
    pub inode: u64,
    pub clone_id: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub name: OsString,
    pub sizes: Sizes,
    /// Seconds since 1970 of the newest file in here, build output left out.
    pub newest: i64,
    /// Set for a file, `None` for a folder.
    pub file: Option<FileId>,
    /// Largest first. What is under 1 MiB counts in the sizes, but has no node.
    pub children: Vec<Node>,
}

impl Node {
    pub fn is_dir(&self) -> bool {
        self.file.is_none()
    }

    /// Most folders are tiny. Together they would take most of the memory, and no
    /// page can show them.
    fn is_worth_a_node(&self) -> bool {
        self.sizes.on_disk >= NODE_MIN || self.sizes.logical >= NODE_MIN
    }

    pub fn child(&self, name: &OsStr) -> Option<&Node> {
        self.children.iter().find(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// The node at a path relative to this one.
    pub fn at(&self, relative: &Path) -> Option<&Node> {
        relative.components().try_fold(self, |n, c| n.child(c.as_os_str()))
    }
}

/// A folder in a project that a tool can make again.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Artifact {
    pub kind: ArtifactKind,
    pub path: PathBuf,
    pub sizes: Sizes,
    /// Newest change in the project outside its build output.
    pub project_newest: i64,
}

#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scan {
    pub root: PathBuf,
    pub tree: Node,
    pub artifacts: Vec<Artifact>,
    /// Folders that could not be read, up to a limit.
    pub unreadable: Vec<PathBuf>,
}

const UNREADABLE_KEPT: usize = 2000;
const SHARDS: usize = 64;
/// APFS serialises much of its metadata work. More threads than this made the
/// walk slower and used three times the processor time on an M1 Max.
const THREADS: usize = 4;

/// A set that many threads insert into. `insert` tells if the key is new.
struct Seen(Vec<Mutex<HashSet<(i32, u64)>>>);

impl Seen {
    fn new() -> Self {
        Seen((0..SHARDS).map(|_| Mutex::default()).collect())
    }

    fn insert(&self, dev: i32, id: u64) -> bool {
        let shard = &self.0[(id as usize) % SHARDS];
        shard.lock().unwrap_or_else(|e| e.into_inner()).insert((dev, id))
    }
}

struct Walk<'a> {
    dev: i32,
    links: Seen,
    clones: Seen,
    artifacts: Mutex<Vec<Artifact>>,
    unreadable: Mutex<Vec<PathBuf>>,
    progress: &'a Progress,
}

struct Sub {
    name: OsString,
    artifact: Option<ArtifactKind>,
}

thread_local! {
    static BUFFER: RefCell<Buffer> = RefCell::default();
}

impl Walk<'_> {
    fn refuse(&self, path: &Path, node: &mut Node) {
        node.sizes.unreadable += 1;
        let mut list = self.unreadable.lock().unwrap_or_else(|e| e.into_inner());
        if list.len() < UNREADABLE_KEPT {
            list.push(path.to_path_buf());
        }
    }

    fn folder(&self, path: &Path, name: OsString, in_artifact: bool) -> Node {
        let mut node =
            Node { name, sizes: Sizes::default(), newest: 0, file: None, children: Vec::new() };
        if self.progress.cancel.load(Relaxed) {
            return node;
        }
        let Ok(dir) = bulk::open_dir(path) else {
            self.refuse(path, &mut node);
            return node;
        };

        let mut subs: Vec<Sub> = Vec::new();
        let mut marks = 0u8;
        let listed = BUFFER.with_borrow_mut(|buffer| {
            bulk::list(&dir, buffer, |e| {
                if e.error != 0 {
                    return;
                }
                if e.kind == Kind::Dir {
                    // Listing a dataless folder would download it.
                    if !e.mount_point && !e.dataless && e.dev == self.dev {
                        let artifact =
                            if in_artifact { None } else { ArtifactKind::of_folder(e.name) };
                        subs.push(Sub { name: OsStr::from_bytes(e.name).into(), artifact });
                    }
                    return;
                }
                if !in_artifact {
                    marks |= ArtifactKind::marked_by(e.name);
                }
                let mut s = Sizes { files: 1, logical: e.logical, ..Sizes::default() };
                if e.dataless {
                    s.cloud_only = e.logical;
                }
                let first = e.links < 2 || self.links.insert(e.dev, e.inode);
                if first {
                    s.allocated = e.allocated;
                    let shared = e.allocated - e.private;
                    s.private = if e.links < 2 { e.private } else { 0 };
                    // Which of the clones is charged depends on the order of
                    // the walk. The total does not.
                    let charge = shared == 0
                        || e.clone_id == 0
                        || self.clones.insert(e.dev, e.clone_id);
                    s.on_disk = e.private + if charge { shared } else { 0 };
                }
                node.sizes.add(&s);
                node.newest = node.newest.max(e.mtime);
                if e.kind == Kind::File && e.logical >= NODE_MIN && !e.dataless {
                    node.children.push(Node {
                        name: OsStr::from_bytes(e.name).into(),
                        sizes: s,
                        newest: e.mtime,
                        file: Some(FileId { dev: e.dev, inode: e.inode, clone_id: e.clone_id }),
                        children: Vec::new(),
                    });
                }
            })
        });
        drop(dir);
        if listed.is_err() {
            self.refuse(path, &mut node);
        }
        self.progress.files.fetch_add(node.sizes.files, Relaxed);
        self.progress.bytes.fetch_add(node.sizes.on_disk, Relaxed);

        for sub in &mut subs {
            sub.artifact = sub.artifact.filter(|kind| marks & kind.bit() != 0);
        }
        let walk = |sub: Sub| {
            let path = path.join(&sub.name);
            let inside = in_artifact || sub.artifact.is_some();
            (self.folder(&path, sub.name, inside), sub.artifact)
        };
        let walked: Vec<_> = if subs.len() > 1 {
            subs.into_par_iter().map(walk).collect()
        } else {
            subs.into_iter().map(walk).collect()
        };

        let mut found = Vec::new();
        for (child, artifact) in walked {
            node.sizes.add(&child.sizes);
            match artifact {
                Some(kind) => found.push((kind, path.join(&child.name), child.sizes)),
                None => node.newest = node.newest.max(child.newest),
            }
            if child.is_worth_a_node() {
                node.children.push(child);
            }
        }
        if !found.is_empty() {
            let mut all = self.artifacts.lock().unwrap_or_else(|e| e.into_inner());
            all.extend(found.into_iter().map(|(kind, path, sizes)| Artifact {
                kind,
                path,
                sizes,
                project_newest: node.newest,
            }));
        }

        node.children.sort_unstable_by(|a, b| {
            b.sizes.on_disk.cmp(&a.sizes.on_disk).then_with(|| a.name.cmp(&b.name))
        });
        node.children.shrink_to_fit();
        node
    }
}

/// Never download a file from iCloud because this process looked at it.
fn keep_cloud_files_in_the_cloud() {
    const TYPE_MATERIALIZE_DATALESS: libc::c_int = 3;
    const SCOPE_PROCESS: libc::c_int = 0;
    const MATERIALIZE_OFF: libc::c_int = 1;
    unsafe extern "C" {
        fn setiopolicy_np(kind: libc::c_int, scope: libc::c_int, policy: libc::c_int)
        -> libc::c_int;
    }
    // SAFETY: the call takes three integers and touches no memory of ours.
    unsafe { setiopolicy_np(TYPE_MATERIALIZE_DATALESS, SCOPE_PROCESS, MATERIALIZE_OFF) };
}

/// Walks `root` without leaving its volume.
pub fn scan(root: &Path, progress: &Progress) -> std::io::Result<Scan> {
    use std::os::unix::fs::MetadataExt;

    keep_cloud_files_in_the_cloud();
    let root = root.canonicalize()?;
    let dev = std::fs::metadata(&root)?.dev() as i32;
    let walk = Walk {
        dev,
        links: Seen::new(),
        clones: Seen::new(),
        artifacts: Mutex::default(),
        unreadable: Mutex::default(),
        progress,
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(THREADS)
        .stack_size(16 << 20)
        .build()
        .map_err(std::io::Error::other)?;
    let name = root.file_name().unwrap_or(root.as_os_str()).to_os_string();
    let tree = pool.install(|| walk.folder(&root, name, false));
    let mut artifacts = walk.artifacts.into_inner().unwrap_or_else(|e| e.into_inner());
    artifacts.sort_unstable_by(|a, b| b.sizes.on_disk.cmp(&a.sizes.on_disk));
    let unreadable = walk.unreadable.into_inner().unwrap_or_else(|e| e.into_inner());
    Ok(Scan { root, tree, artifacts, unreadable })
}
