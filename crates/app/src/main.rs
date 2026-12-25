use std::process::ExitCode;

mod cli;
mod data;
mod window;

use shared::{format, paths};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => window::run(None),
        Some("--shoot") => {
            let scan_first = args.get(2).is_some_and(|a| a == "scan");
            window::run(args.get(1).map(|folder| window::Shoot::new(folder.into(), scan_first)))
        }
        Some(_) => cli::run(&args),
    }
}
