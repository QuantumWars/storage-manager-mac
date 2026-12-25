//! Tells the assistants on this Mac about the server that comes with the app.
//!
//! Claude Code and Codex have a command for that, which knows their own files best.
//! Claude Desktop has none, so its settings file gets one more entry.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};
use shared::assist::{Asked, Client, plain};
use shared::{files, paths};

/// The name of the server in the settings of each assistant.
const NAME: &str = "storage-manager";
const COMMAND_LIMIT: Duration = Duration::from_secs(60);
/// Claude Code keeps more in its file than settings.
const FILE_MOST: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The assistant is not on this Mac.
    Missing,
    Off,
    On,
    /// It starts the server of another copy of this app, which may be gone.
    Other,
}

/// What the settings page shows.
pub struct Look {
    pub clients: Vec<(Client, State)>,
    /// Newest first.
    pub asked: Vec<Asked>,
}

pub fn look(home: &Path, server: Option<&Path>) -> Look {
    Look {
        clients: Client::ALL.map(|c| (c, state(c, home, server))).to_vec(),
        asked: Asked::last(&paths::from_assistants(), 200),
    }
}

/// The server inside this app, or why it can't be connected.
pub fn server() -> Result<PathBuf, &'static str> {
    if cfg!(feature = "shoot") {
        return Ok("/Applications/Storage Manager.app/Contents/Helpers/storage-manager-mcp".into());
    }
    let program = std::env::current_exe().ok();
    let app = program
        .as_deref()
        .and_then(paths::bundle)
        .ok_or("Only in the installed app")?;
    // macOS runs an app from such a place until the person moves it.
    let passing =
        app.starts_with("/Volumes") || app.to_string_lossy().contains("/AppTranslocation/");
    if passing {
        return Err("Move the app to Applications first");
    }
    let server = app.join("Contents/Helpers/storage-manager-mcp");
    if server.is_file() {
        Ok(server)
    } else {
        Err("The server is missing in this app")
    }
}

fn desktop_file(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Claude/claude_desktop_config.json")
}

/// Where a command may be. An app doesn't know the `PATH` of the terminal.
fn folders(home: &Path) -> [PathBuf; 5] {
    [
        home.join(".local/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        home.join(".claude/local"),
        home.join(".codex/packages/standalone/current/bin"),
    ]
}

fn name_of(client: Client) -> &'static str {
    if client == Client::Codex {
        "codex"
    } else {
        "claude"
    }
}

fn program(client: Client, home: &Path) -> Option<PathBuf> {
    folders(home)
        .into_iter()
        .map(|f| f.join(name_of(client)))
        .find(|p| p.is_file())
}

/// The command that the settings of an assistant have for the server.
fn entry(client: Client, home: &Path) -> Option<PathBuf> {
    let read = |path: PathBuf| files::read_small(&path.canonicalize().ok()?, FILE_MOST).ok();
    let command = if client == Client::Codex {
        let text = String::from_utf8(read(home.join(".codex/config.toml"))?).ok()?;
        let all: toml::Table = text.parse().ok()?;
        all.get("mcp_servers")?
            .get(NAME)?
            .get("command")?
            .as_str()?
            .to_owned()
    } else {
        let desktop = client == Client::ClaudeDesktop;
        let file = if desktop {
            desktop_file(home)
        } else {
            home.join(".claude.json")
        };
        let all: Value = serde_json::from_slice(&read(file)?).ok()?;
        all.get("mcpServers")?
            .get(NAME)?
            .get("command")?
            .as_str()?
            .to_owned()
    };
    Some(command.into())
}

fn is_here(client: Client, home: &Path) -> bool {
    let app = |name: &str| {
        Path::new("/Applications").join(name).exists()
            || home.join("Applications").join(name).exists()
    };
    match client {
        Client::ClaudeDesktop => app("Claude.app"),
        Client::ClaudeCode => program(client, home).is_some() || home.join(".claude.json").exists(),
        Client::Codex => {
            program(client, home).is_some() || home.join(".codex/config.toml").exists()
        }
        Client::Other => false,
    }
}

pub fn state(client: Client, home: &Path, server: Option<&Path>) -> State {
    match entry(client, home) {
        Some(command) if Some(command.as_path()) == server => State::On,
        Some(_) => State::Other,
        None if is_here(client, home) => State::Off,
        None => State::Missing,
    }
}

fn add_words(client: Client, server: &str) -> Vec<String> {
    let words: &[&str] = match client {
        Client::Codex => &["mcp", "add", NAME, "--", server, "--client", client.flag()],
        _ => &[
            "mcp",
            "add",
            "--transport",
            "stdio",
            "--scope",
            "user",
            NAME,
            "--",
            server,
            "--client",
            client.flag(),
        ],
    };
    words.iter().map(ToString::to_string).collect()
}

fn remove_words(client: Client) -> Vec<String> {
    let words: &[&str] = match client {
        Client::Codex => &["mcp", "remove", NAME],
        _ => &["mcp", "remove", "--scope", "user", NAME],
    };
    words.iter().map(ToString::to_string).collect()
}

/// One entry of `mcpServers` for Claude Desktop.
fn desktop_entry(server: &str) -> Value {
    json!({ "command": server, "args": ["--client", Client::ClaudeDesktop.flag()] })
}

/// What `connect` does, for the person to read, and to do by hand.
pub fn in_words(client: Client, server: &Path) -> String {
    let server = server.to_string_lossy();
    if client == Client::ClaudeDesktop {
        let all = json!({ "mcpServers": { NAME: desktop_entry(&server) } });
        return serde_json::to_string_pretty(&all).unwrap_or_default();
    }
    let quoted = |word: &String| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
        if word.chars().all(plain) {
            word.clone()
        } else {
            format!("'{}'", word.replace('\'', r"'\''"))
        }
    };
    let words: Vec<String> = add_words(client, &server).iter().map(quoted).collect();
    format!("{} {}", name_of(client), words.join(" "))
}

fn run(client: Client, home: &Path, words: &[String]) -> Result<(), String> {
    let program = program(client, home).ok_or_else(|| {
        format!(
            "The command `{}` was not found. Copy the line and run it in the terminal",
            name_of(client)
        )
    })?;
    let folders = folders(home);
    let system = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(Path::new);
    let path = std::env::join_paths(folders.iter().map(PathBuf::as_path).chain(system))
        .map_err(|e| e.to_string())?;
    let words: Vec<&OsStr> = words.iter().map(OsStr::new).collect();
    // It lies in a folder that any program can write to, so it must not get the
    // access to files that this app has.
    match apart::run(&program, &words, &path, COMMAND_LIMIT) {
        Ok(done) if done.success => Ok(()),
        Ok(done) => Err(format!(
            "{} said: {}",
            client.label(),
            plain(done.text.trim(), 300)
        )),
        Err(e) => Err(format!("`{}` did not work: {e}", name_of(client))),
    }
}

/// Sets or removes the entry in the file of Claude Desktop, and leaves all else in
/// it as it is.
fn change_desktop(home: &Path, server: Option<&str>) -> Result<(), String> {
    let path = desktop_file(home);
    // The file may be a link to one that the person keeps elsewhere.
    let path = path.canonicalize().unwrap_or(path);
    let old = match files::read_small(&path, FILE_MOST) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("The settings of Claude could not be read: {e}")),
    };
    let unclear = "The settings file of Claude is not as expected, so it was left alone";
    let mut all: Map<String, Value> = if old.trim_ascii().is_empty() {
        Map::new()
    } else {
        serde_json::from_slice(&old).map_err(|_| unclear)?
    };
    let servers = all.entry("mcpServers").or_insert_with(|| json!({}));
    let servers = servers.as_object_mut().ok_or(unclear)?;
    match server {
        Some(server) => drop(servers.insert(NAME.into(), desktop_entry(server))),
        None => drop(servers.shift_remove(NAME)),
    }
    let failed = |e: std::io::Error| format!("The settings of Claude could not be changed: {e}");
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    if !old.is_empty() {
        let copy = path.with_file_name("claude_desktop_config.before-storage-manager.json");
        files::write(&copy, &old).map_err(failed)?;
    }
    let mut new = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    new.push(b'\n');
    files::write(&path, &new).map_err(failed)
}

pub fn connect(client: Client, home: &Path, server: &Path) -> Result<(), String> {
    let text = server
        .to_str()
        .ok_or("The path of the app has signs that are not text")?;
    if client == Client::ClaudeDesktop {
        change_desktop(home, Some(text))?;
    } else {
        if state(client, home, Some(server)) != State::Off {
            run(client, home, &remove_words(client))?;
        }
        run(client, home, &add_words(client, text))?;
    }
    if state(client, home, Some(server)) == State::On {
        Ok(())
    } else {
        Err(format!("{} did not keep the entry", client.label()))
    }
}

pub fn disconnect(client: Client, home: &Path) -> Result<(), String> {
    if client == Client::ClaudeDesktop {
        change_desktop(home, None)?;
    } else {
        run(client, home, &remove_words(client))?;
    }
    match entry(client, home) {
        None => Ok(()),
        Some(_) => Err(format!("{} still has the entry", client.label())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "/Applications/Storage Manager.app/Contents/Helpers/storage-manager-mcp";

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn the_settings_of_claude_desktop_keep_all_else() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let (client, server) = (Client::ClaudeDesktop, Path::new(SERVER));
        let file = desktop_file(home);
        let old = r#"{"z": 1, "mcpServers": {"b": {"command": "x"}, "a": {"command": "y"}}, "c": [1.50]}"#;
        write(file.clone(), old);
        connect(client, home, server).unwrap();
        connect(client, home, server).unwrap();
        assert_eq!(state(client, home, Some(server)), State::On);
        assert_eq!(
            state(client, home, Some(Path::new("/elsewhere"))),
            State::Other
        );
        let new: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&new), ["z", "mcpServers", "c"]);
        assert_eq!(keys(&new["mcpServers"]), ["b", "a", NAME]);
        disconnect(client, home).unwrap();
        let back: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(back, serde_json::from_str::<Value>(old).unwrap());
    }

    #[test]
    fn a_strange_settings_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let file = desktop_file(home);
        for text in ["{\"a\": 1,}", "[1]", r#"{"mcpServers": []}"#, "// mine\n{}"] {
            write(file.clone(), text);
            assert!(
                connect(Client::ClaudeDesktop, home, Path::new(SERVER)).is_err(),
                "{text}"
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        // A new one is made if there is none, and a link stays a link.
        std::fs::remove_file(&file).unwrap();
        write(home.join("dotfiles/claude.json"), "");
        std::os::unix::fs::symlink(home.join("dotfiles/claude.json"), &file).unwrap();
        connect(Client::ClaudeDesktop, home, Path::new(SERVER)).unwrap();
        assert!(file.is_symlink());
        assert_eq!(
            state(Client::ClaudeDesktop, home, Some(Path::new(SERVER))),
            State::On
        );
    }

    #[test]
    fn the_files_of_the_others_are_understood() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let server = Some(Path::new(SERVER));
        let codex = format!(
            "model = \"x\"\n\n[mcp_servers.storage-manager]\ncommand = \"{SERVER}\"\nargs = [\"--client\", \"codex\"]\n"
        );
        write(home.join(".codex/config.toml"), &codex);
        assert_eq!(state(Client::Codex, home, server), State::On);
        write(home.join(".codex/config.toml"), "model = \"x\"\n");
        assert_eq!(state(Client::Codex, home, server), State::Off);
        write(home.join(".claude.json"), "{}");
        assert_eq!(state(Client::ClaudeCode, home, server), State::Off);
        let entry = json!({"mcpServers": {NAME: {"type": "stdio", "command": "/old"}}});
        write(home.join(".claude.json"), &entry.to_string());
        assert_eq!(state(Client::ClaudeCode, home, server), State::Other);
    }

    #[test]
    fn the_command_can_be_pasted() {
        assert_eq!(
            in_words(Client::Codex, Path::new(SERVER)),
            format!("codex mcp add storage-manager -- '{SERVER}' --client codex")
        );
        let text = in_words(Client::ClaudeCode, Path::new("/a'b"));
        assert!(
            text.contains(r"-- '/a'\''b' --client claude-code"),
            "{text}"
        );
    }

    /// With the real programs of this Mac, and settings of their own:
    /// `cargo test -p storage-manager real_programs -- --ignored`
    #[test]
    #[ignore = "needs Claude Code and Codex"]
    fn real_programs_connect_and_disconnect() {
        let real = PathBuf::from(std::env::var_os("HOME").unwrap());
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        for client in [Client::ClaudeCode, Client::Codex] {
            let program = program(client, &real).unwrap().canonicalize().unwrap();
            let script = format!(
                "#!/bin/sh\nexport HOME='{0}' CODEX_HOME='{0}/.codex'\nunset CLAUDE_CONFIG_DIR\nexec '{1}' \"$@\"\n",
                home.display(),
                program.display()
            );
            let link = home.join(".local/bin").join(name_of(client));
            write(link.clone(), &script);
            std::process::Command::new("/bin/chmod")
                .arg("+x")
                .arg(link)
                .status()
                .unwrap();
            for server in [Path::new("/old copy/server"), Path::new(SERVER)] {
                connect(client, &home, server).unwrap();
                assert_eq!(state(client, &home, Some(server)), State::On);
            }
            disconnect(client, &home).unwrap();
            assert_eq!(state(client, &home, Some(Path::new(SERVER))), State::Off);
        }
    }
}
