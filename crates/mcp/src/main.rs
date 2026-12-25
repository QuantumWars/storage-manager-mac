//! Lets an AI assistant ask about this Mac. The assistant's app starts this
//! program and talks to it over the standard input and output (MCP).
//!
//! It is not part of the app that has Full Disk Access. It only reads what that app
//! saved, and can't delete anything. See docs/mcp.md.

use std::process::ExitCode;

use rmcp::ServiceExt;
use shared::assist::Client;
use shared::paths;

mod lock;
mod server;
mod share;
mod tools;

/// Where things are, found before the lock.
#[derive(Clone, Debug)]
pub struct Places {
    pub home: std::path::PathBuf,
    pub history: std::path::PathBuf,
    pub last_scan: std::path::PathBuf,
    pub last_plan: std::path::PathBuf,
    pub settings: std::path::PathBuf,
    /// The folder of the app, with the answers of the person.
    pub folder: std::path::PathBuf,
    pub ai: std::path::PathBuf,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // The standard output belongs to the protocol.
            eprintln!("storage-manager-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let client = match args.as_slice() {
        [] => Client::Other,
        [flag, name] if flag == "--client" => Client::of_flag(name),
        _ => return Err("the only option is --client NAME".into()),
    };
    let places = Places {
        home: paths::home(),
        history: paths::database(),
        last_scan: paths::last_scan(),
        last_plan: paths::last_plan(),
        settings: paths::settings(),
        folder: paths::folder(),
        ai: paths::from_assistants(),
    };
    shared::files::make_private(&places.ai)?;
    // The lock goes by the true path.
    let folder = paths::folder().canonicalize()?;
    // Reads the time zone while that is easy.
    shared::format::ahead_of_utc(store::now());
    lock::lock(&folder, &folder.join("ai")).map_err(|e| format!("could not lock itself in: {e}"))?;
    lock::check(&places.home).map_err(|e| format!("the lock does not hold: {e}"))?;

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let server = server::Server::new(places, client);
        server.serve(rmcp::transport::stdio()).await?.waiting().await?;
        Ok(())
    })
}
