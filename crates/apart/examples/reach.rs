//! Tells if a folder can be listed by a program started the usual way and by one
//! started apart. `cargo run -p apart --example reach -- FOLDER`

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

fn main() {
    let folder = std::env::args_os().nth(1).expect("a folder");
    let usual = std::process::Command::new("/bin/ls").arg(&folder).output().expect("ls runs");
    let args = [folder.as_os_str()];
    let limit = Duration::from_secs(20);
    let apart = apart::run(Path::new("/bin/ls"), &args, OsStr::new(""), limit).expect("ls runs");
    println!("the usual way: {}, apart: {}", usual.status.success(), apart.success);
}
