//! What a deletion of some paths together would free.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::bulk::{self, Buffer, Entry, Kind};

#[derive(Default)]
struct Group {
    expected: u32,
    seen: u32,
    bytes: u64,
}

#[derive(Default)]
struct Measure {
    freed: u64,
    links: HashMap<(i32, u64), Group>,
    clones: HashMap<(i32, u64), Group>,
}

impl Measure {
    fn file(&mut self, e: &Entry<'_>) {
        if e.links > 1 {
            let g = self.links.entry((e.dev, e.inode)).or_default();
            g.expected = e.links;
            g.bytes = e.private;
            g.seen += 1;
            if g.seen > 1 {
                return;
            }
        } else {
            self.freed += e.private;
        }
        let shared = e.allocated - e.private;
        if shared > 0 && e.clone_refs > 1 {
            let g = self.clones.entry((e.dev, e.clone_id)).or_default();
            g.expected = e.clone_refs;
            g.bytes = shared;
            g.seen += 1;
        }
    }

    fn folder(&mut self, path: &Path, buffer: &mut Buffer) {
        let Ok(dir) = bulk::open_dir(path) else { return };
        let mut subs = Vec::new();
        let _ = bulk::list(&dir, buffer, |e| match e.kind {
            Kind::Dir if !e.mount_point && !e.dataless => {
                use std::os::unix::ffi::OsStrExt;
                subs.push(path.join(std::ffi::OsStr::from_bytes(e.name)));
            }
            Kind::Dir => {}
            _ => self.file(&e),
        });
        drop(dir);
        for sub in subs {
            self.folder(&sub, buffer);
        }
    }

    fn total(self) -> u64 {
        let whole = |groups: HashMap<_, Group>| -> u64 {
            groups.into_values().filter(|g| g.seen >= g.expected).map(|g| g.bytes).sum()
        };
        self.freed + whole(self.links) + whole(self.clones)
    }
}

/// Bytes that come free if all of `folders` go. Blocks that a clone or a hard
/// link elsewhere still uses are left out, and so are those in a snapshot.
pub fn freed_by(folders: &[PathBuf]) -> u64 {
    let mut m = Measure::default();
    let mut buffer = Buffer::default();
    for folder in folders {
        m.folder(folder, &mut buffer);
    }
    m.total()
}
