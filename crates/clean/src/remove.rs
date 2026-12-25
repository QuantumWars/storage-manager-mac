//! Removes one approved item. It opens the target once, checks what it opened,
//! and then works through that handle, so a path that changes meanwhile can't
//! lead it elsewhere.

use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use rules::catalog::CACHES;
use rules::{Facts, Origin, Refusal, Request, Verdict};
use scan::ArtifactKind;
use scan::bulk::{self, Buffer, Kind};

use crate::propose::Item;
use crate::running::Running;

/// A file or a folder as the scan saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    dev: u64,
    inode: u64,
    is_dir: bool,
    /// For a file, its size and its time of change. A folder's contents may
    /// change, and it is still the same cache.
    file: Option<(u64, i64, i64)>,
}

impl Target {
    /// Tells if this very file is still there, unchanged.
    pub fn is_unchanged(&self) -> bool {
        Target::now(&self.path).as_ref() == Some(self)
    }

    pub fn now(path: &Path) -> Option<Target> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::symlink_metadata(path).ok()?;
        Some(Target {
            path: path.to_path_buf(),
            dev: m.dev(),
            inode: m.ino(),
            is_dir: m.is_dir(),
            file: m.is_file().then(|| (m.size(), m.mtime(), m.mtime_nsec())),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `left` counts what could not be removed.
    Deleted { files: u64, left: u64 },
    /// The owner's own command did it.
    ByTool(String),
    Trashed(PathBuf),
    Refused(Refusal),
    Failed(String),
}

impl Outcome {
    pub fn worked(&self) -> bool {
        !matches!(self, Outcome::Refused(_) | Outcome::Failed(_))
    }
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

/// Opens `path` and refuses a symbolic link in any part of it.
fn open_exact(path: &Path) -> io::Result<OwnedFd> {
    let c = CString::new(path.as_os_str().as_bytes())?;
    let flags = libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOFOLLOW_ANY;
    // SAFETY: `c` is NUL-terminated and outlives the call.
    let fd = check(unsafe { libc::open(c.as_ptr(), flags) })?;
    // SAFETY: `fd` is new and has no other owner.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn path_of(fd: &OwnedFd) -> io::Result<PathBuf> {
    let mut buffer = [0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes with the closing NUL.
    check(unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) })?;
    let path = CStr::from_bytes_until_nul(&buffer).map_err(io::Error::other)?;
    Ok(PathBuf::from(OsStr::from_bytes(path.to_bytes())))
}

/// `path` as the file system spells it.
pub fn true_path(path: &Path) -> io::Result<PathBuf> {
    path_of(&open_exact(&path.canonicalize()?)?)
}

fn stat(fd: &OwnedFd) -> io::Result<libc::stat> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::zeroed();
    // SAFETY: `st` has room for the result.
    check(unsafe { libc::fstat(fd.as_raw_fd(), st.as_mut_ptr()) })?;
    // SAFETY: the call succeeded, so the kernel filled it in.
    Ok(unsafe { st.assume_init() })
}

fn has_marker(path: &Path) -> bool {
    let kind = path.file_name().and_then(|n| ArtifactKind::of_folder(n.as_bytes()));
    let (Some(kind), Some(project)) = (kind, path.parent()) else { return false };
    kind.markers().iter().any(|m| project.join(m).is_file())
}

fn in_use(item: &Item, path: &Path, running: &Running) -> bool {
    match item.origin {
        Origin::Cache(i) => CACHES
            .get(i)
            .is_none_or(|c| running.owner(c.owners).is_some() || running.works_in(path)),
        Origin::Build => running.works_in(path.parent().unwrap_or(path)),
        Origin::Choice => item.target.is_dir && running.works_in(path),
    }
}

/// Checks the item again and removes it. `running` should be from just now.
/// `removed` counts files while it works.
pub fn clean_item(item: &Item, home: &Path, running: &Running, removed: &AtomicU64) -> Outcome {
    let target = &item.target;
    let refuse = |r| Outcome::Refused(r);
    let opened = match open_exact(&target.path) {
        Ok(fd) => fd,
        Err(e) => {
            return match e.raw_os_error() {
                Some(libc::ELOOP) => refuse(Refusal::Link),
                Some(libc::ENOENT | libc::ENOTDIR) => refuse(Refusal::Changed),
                _ => Outcome::Failed(e.to_string()),
            };
        }
    };
    let (st, path) = match stat(&opened).and_then(|st| Ok((st, path_of(&opened)?))) {
        Ok(found) => found,
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    let is_dir = st.st_mode & libc::S_IFMT == libc::S_IFDIR;
    let same_file = st.st_dev as u64 == target.dev
        && st.st_ino == target.inode
        && is_dir == target.is_dir
        && target
            .file
            .is_none_or(|f| f == (st.st_size as u64, st.st_mtime, st.st_mtime_nsec));

    let verdict = rules::decide(&Request {
        path: path.as_os_str().as_bytes(),
        home: home.as_os_str().as_bytes(),
        origin: item.origin,
        facts: Facts {
            same_file,
            is_link: false,
            in_use: in_use(item, &path, running),
            has_marker: has_marker(&path),
        },
    });
    match verdict {
        Verdict::Refuse(r) => refuse(r),
        Verdict::Trash => trash(&path),
        Verdict::Delete if !is_dir => refuse(Refusal::NotOnList),
        Verdict::Delete => {
            // The command works on the real home, whatever `home` says.
            let real = std::env::var_os("HOME").and_then(|h| true_path(Path::new(&h)).ok());
            if real.as_deref() == Some(home) {
                if let Some(done) = item.tool.as_deref().and_then(run_tool) {
                    return done;
                }
            }
            delete(&opened, &path, st.st_dev, item.keep_folder, removed)
        }
    }
}

/// Emptying a large cache takes minutes. One that takes longer hangs.
const TOOL_LIMIT: Duration = Duration::from_secs(1800);

/// Runs the owner's command. `None` if it isn't installed or fails, and then
/// the folder is deleted as any other cache.
fn run_tool(tool: &[String]) -> Option<Outcome> {
    let (name, args) = tool.split_first()?;
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let folders = [
        home.join(".local/bin"),
        home.join(".cargo/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
    ];
    let program = folders.iter().map(|f| f.join(name)).find(|p| p.is_file())?;
    // npm is a script that needs to find node.
    let path = std::env::join_paths(folders.iter().map(PathBuf::as_path).chain([
        Path::new("/usr/bin"),
        Path::new("/bin"),
        Path::new("/usr/sbin"),
        Path::new("/sbin"),
    ]))
    .ok()?;
    // Any program can write to these folders, so the tool must not get the access
    // to files that this app has.
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let done = apart::run(&program, &args, &path, TOOL_LIMIT).ok()?;
    done.success.then(|| Outcome::ByTool(tool.join(" ")))
}

struct Deleter<'a> {
    dev: libc::dev_t,
    buffer: Buffer,
    files: u64,
    left: u64,
    removed: &'a AtomicU64,
}

impl Deleter<'_> {
    fn unlink(&mut self, dir: &OwnedFd, name: &CStr, flags: libc::c_int) {
        // SAFETY: `dir` is open, and `name` is NUL-terminated.
        if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), flags) } == 0 {
            self.files += 1;
            self.removed.fetch_add(1, Relaxed);
        } else {
            self.left += 1;
        }
    }

    /// Removes everything in the open folder `dir`.
    fn empty(&mut self, dir: &OwnedFd) {
        let mut files = Vec::new();
        let mut folders = Vec::new();
        let listed = bulk::list(dir, &mut self.buffer, |e| {
            let Ok(name) = CString::new(e.name) else { return };
            if e.kind == Kind::Dir { folders.push(name) } else { files.push(name) }
        });
        if listed.is_err() {
            self.left += 1;
        }
        for name in &files {
            self.unlink(dir, name, 0);
        }
        for name in &folders {
            let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
            // SAFETY: `dir` is open, and `name` is NUL-terminated.
            let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
            if fd < 0 {
                self.left += 1;
                continue;
            }
            // SAFETY: `fd` is new and has no other owner.
            let sub = unsafe { OwnedFd::from_raw_fd(fd) };
            // Another disk mounted in here is not part of the cache.
            if stat(&sub).is_ok_and(|st| st.st_dev == self.dev) {
                self.empty(&sub);
                drop(sub);
                self.unlink(dir, name, libc::AT_REMOVEDIR);
            } else {
                self.left += 1;
            }
        }
    }
}

fn delete(
    folder: &OwnedFd,
    path: &Path,
    dev: libc::dev_t,
    keep_folder: bool,
    removed: &AtomicU64,
) -> Outcome {
    let mut d = Deleter { dev, buffer: Buffer::default(), files: 0, left: 0, removed };
    d.empty(folder);
    if !keep_folder && d.left == 0 {
        // Only an empty folder can go this way, whatever is at the path now.
        let parent = path.parent().map(open_exact);
        let name = path.file_name().and_then(|n| CString::new(n.as_bytes()).ok());
        if let (Some(Ok(parent)), Some(name)) = (parent, name) {
            d.unlink(&parent, &name, libc::AT_REMOVEDIR);
        }
    }
    Outcome::Deleted { files: d.files, left: d.left }
}

fn trash(path: &Path) -> Outcome {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let Some(text) = path.to_str() else {
        return Outcome::Failed("Its name is not valid text".into());
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    let mut moved = None;
    match NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut moved))
    {
        Ok(()) => {
            let to = moved.and_then(|u| u.path()).map(|p| PathBuf::from(p.to_string()));
            Outcome::Trashed(to.unwrap_or_default())
        }
        Err(e) => Outcome::Failed(e.localizedDescription().to_string()),
    }
}
