//! A scan and what the pages show about it.

use std::io;
use std::path::Path;
use std::time::Instant;

use clean::{Plan, Running};
use scan::volume::{self, Container};
use scan::{Ledger, Progress, Scan};
use serde::{Deserialize, Serialize};

/// Changes with the layout of `Saved`.
const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
pub struct Saved {
    pub at: i64,
    pub seconds: f64,
    pub scan: Scan,
    pub container: Container,
    pub snapshots: Vec<String>,
    /// What macOS says it could purge.
    pub purgeable: u64,
}

pub struct Data {
    pub saved: Saved,
    pub ledger: Ledger,
}

impl Data {
    pub fn new(saved: Saved, home: &Path) -> Data {
        let ledger = scan::ledger(&saved.scan, &saved.container, home);
        Data { saved, ledger }
    }

    /// What can be cleaned. This takes a while, since it measures how much of
    /// each folder is shared with other files.
    pub fn plan(&self, home: &Path) -> Plan {
        clean::propose(&self.saved.scan, home, &Running::now())
    }
}

pub fn scan_now(progress: &Progress) -> io::Result<Saved> {
    let start = Instant::now();
    let scan = scan::scan(Path::new(scan::DATA_VOLUME), progress)?;
    // Taken after the walk, so that the two agree as well as they can.
    let container = volume::startup_container()?;
    let purgeable =
        volume::free_with_purgeable().unwrap_or(0).saturating_sub(volume::free_now()?);
    Ok(Saved {
        at: store::now(),
        seconds: start.elapsed().as_secs_f64(),
        scan,
        container,
        snapshots: volume::snapshots(),
        purgeable,
    })
}

pub fn save(saved: &Saved, path: &Path) -> io::Result<()> {
    let mut bytes = FORMAT.to_le_bytes().to_vec();
    bytes.extend(postcard::to_stdvec(saved).map_err(io::Error::other)?);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("new");
    std::fs::write(&new, bytes)?;
    std::fs::rename(new, path)
}

pub fn load(path: &Path) -> Option<Saved> {
    let bytes = std::fs::read(path).ok()?;
    let (format, rest) = bytes.split_first_chunk::<4>()?;
    if u32::from_le_bytes(*format) != FORMAT {
        return None;
    }
    postcard::from_bytes(rest).ok()
}
