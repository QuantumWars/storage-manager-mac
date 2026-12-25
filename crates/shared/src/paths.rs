//! Where the app finds and keeps things.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    clean::true_path(&home).unwrap_or(home)
}

/// Where the app keeps its own files.
pub fn folder() -> PathBuf {
    home().join("Library/Application Support/Storage Manager")
}

pub fn database() -> PathBuf {
    folder().join("history.db")
}

/// Closes the files of the app to other people on this Mac. They hold names from
/// folders that macOS protects.
pub fn make_private() {
    if let Err(e) = crate::files::make_private(&folder()) {
        eprintln!("could not close the folder of the app to others: {e}");
    }
}

/// The last scan, so that the window has something to show at once.
pub fn last_scan() -> PathBuf {
    folder().join("last-scan.bin")
}

pub fn settings() -> PathBuf {
    folder().join("settings.json")
}

/// The cleanup list as the window last made it, for assistants.
pub fn last_plan() -> PathBuf {
    folder().join("last-plan.json")
}

/// The only place where the server for assistants can write. Nothing in here can
/// be trusted.
pub fn from_assistants() -> PathBuf {
    folder().join("ai")
}

fn wanted_page() -> PathBuf {
    folder().join("open-page")
}

/// Opens the main app at a page. The app may run already, and macOS hands no
/// arguments to a running app, so the name of the page goes through a file.
pub fn open_main_app_at(page: &str) {
    let _ = std::fs::write(wanted_page(), page);
    if let Some(app) = main_app() {
        let _ = Command::new("/usr/bin/open").arg(app).spawn();
    }
}

/// The page that the menu bar item asked for, once.
pub fn take_wanted_page() -> Option<String> {
    let page = std::fs::read_to_string(wanted_page()).ok()?;
    let _ = std::fs::remove_file(wanted_page());
    Some(page)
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
pub fn bundle(program: &Path) -> Option<&Path> {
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
