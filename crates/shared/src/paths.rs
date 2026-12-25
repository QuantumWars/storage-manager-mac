//! Where the app finds and keeps things.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    clean::true_path(&home).unwrap_or(home)
}

pub fn database() -> PathBuf {
    home().join("Library/Application Support/Storage Manager/history.db")
}

/// The last scan, so that the window has something to show at once.
pub fn last_scan() -> PathBuf {
    home().join("Library/Application Support/Storage Manager/last-scan.bin")
}

/// Tells if macOS lets this app read every folder. The file is one that only an
/// app with Full Disk Access may open. It is opened and not read.
pub fn has_full_disk_access() -> bool {
    std::fs::File::open(home().join("Library/Application Support/com.apple.TCC/TCC.db")).is_ok()
}

pub fn open_full_disk_access_settings() {
    open(&["x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"]);
}

pub fn reveal(path: &Path) {
    let _ = Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
}

pub fn open(args: &[&str]) {
    let _ = Command::new("/usr/bin/open").args(args).spawn();
}

const MENU: &str = "Library/LoginItems/Storage Manager Menu.app";

/// The app that this program is in, if it runs from one.
fn bundle(program: &Path) -> Option<&Path> {
    program.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app"))
}

/// The menu bar item inside the main app.
pub fn menu_app() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let menu = bundle(&program)?.join("Contents").join(MENU);
    menu.exists().then_some(menu)
}

/// The main app, as seen from the menu bar item inside it.
pub fn main_app() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let contents = bundle(&program)?.to_str()?.strip_suffix(MENU)?.to_owned();
    Path::new(&contents).parent().map(Path::to_path_buf)
}
