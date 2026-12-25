//! How the memory of the Mac is doing, and which apps use it.

mod process;
mod system;

pub use process::{App, Process, apps, arguments_of, folder_of, footprints_of_all, processes};
pub use system::{Pressure, System, system};
