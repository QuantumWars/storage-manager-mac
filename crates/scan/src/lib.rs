//! Finds out what uses the disk, with numbers that add up.

pub mod artifacts;
pub mod bulk;
pub mod ledger;
pub mod measure;
pub mod volume;
pub mod walk;

pub use artifacts::ArtifactKind;
pub use ledger::{Category, Ledger, display_path, ledger};
pub use walk::{Artifact, FileId, Node, Progress, Scan, Sizes, scan};

/// The whole Data volume of the startup disk.
pub const DATA_VOLUME: &str = "/System/Volumes/Data";
