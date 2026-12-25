//! A scan and what the pages show about it.

use std::io;
use std::path::Path;
use std::time::Instant;

use clean::{Plan, Running};
use scan::{Ledger, Progress, volume};
use shared::last::Saved;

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
