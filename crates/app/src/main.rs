use std::process::ExitCode;

mod connect;
mod data;
mod window;

use shared::{format, paths};

fn main() -> ExitCode {
    paths::make_private();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => window::run(None),
        // Not in the installed app: it has Full Disk Access, and any program
        // could tell it to put pictures of the pages somewhere.
        #[cfg(feature = "shoot")]
        Some("--shoot") => {
            let words = args.iter().skip(2).cloned().collect();
            window::run(
                args.get(1)
                    .map(|folder| window::Shoot::new(folder.into(), words)),
            )
        }
        Some(_) => {
            eprintln!("The app takes no commands. Use storage-manager-cli in Contents/Helpers.");
            ExitCode::from(2)
        }
    }
}
