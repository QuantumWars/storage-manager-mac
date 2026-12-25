//! How the memory of the Mac is doing, and which apps use it.

mod growth;
mod process;
mod system;

pub use growth::{Growth, growth};
pub use process::{
    App, Group, Process, apps, arguments_of, folder_of, footprints_of_all, group_of, path_of, pids,
    processes,
};
pub use system::{Pressure, System, system};
