//! The last scan, as the window keeps it.

use std::io;
use std::path::Path;

use scan::Scan;
use scan::volume::Container;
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

pub fn save(saved: &Saved, path: &Path) -> io::Result<()> {
    let mut bytes = FORMAT.to_le_bytes().to_vec();
    bytes.extend(postcard::to_stdvec(saved).map_err(io::Error::other)?);
    crate::files::write(path, &bytes)
}

pub fn load(path: &Path) -> Option<Saved> {
    let bytes = std::fs::read(path).ok()?;
    let (format, rest) = bytes.split_first_chunk::<4>()?;
    if u32::from_le_bytes(*format) != FORMAT {
        return None;
    }
    postcard::from_bytes(rest).ok()
}
