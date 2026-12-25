//! Talks to the real server over its standard input and output, as the apps do.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use scan::volume::Container;
use serde_json::{Value, json};
use shared::assist::{Answer, Asked, Choices, Client, Decision, Suggestion, Topic, new_key};
use shared::last::{self, Saved};
use shared::settings::{Assistants, Level, Settings};
use store::Store;

/// In the name of everything private.
const HUSH: &str = "hush";

struct Mac {
    _dir: tempfile::TempDir,
    home: PathBuf,
    folder: PathBuf,
}

fn file(path: PathBuf, megabytes: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, vec![7; megabytes * 1_000_000]).unwrap();
}

impl Mac {
    fn new() -> Mac {
        Mac::at(tempfile::tempdir().unwrap())
    }

    fn at(dir: tempfile::TempDir) -> Mac {
        let home = clean::true_path(dir.path()).unwrap();
        let folder = home.join("Library/Application Support/Storage Manager");
        std::fs::create_dir_all(&folder).unwrap();
        file(home.join("code/web/node_modules/lib.js"), 30);
        file(home.join("code/web/package.json"), 0);
        file(home.join("code/web/package-lock.json"), 0);
        file(home.join("Movies/Trip\u{202e} to Rome\u{200b}.mov"), 5);
        file(home.join("Library/Mail/V10/hush-boss/a.mbox"), 6);
        file(home.join("Library/Containers/net.chat/Data/hush-photo"), 7);
        file(home.join("Pictures/A.photoslibrary/hush-b/c.jpg"), 8);
        file(home.join("Library/Caches/Google/Chrome/x"), 60);
        Mac { _dir: dir, home, folder }
    }

    fn allow(&self, level: Level, suggest: bool) {
        self.allow_all(Assistants { level, suggest, apps: false });
    }

    fn allow_all(&self, assistants: Assistants) {
        let settings = Settings { assistants, ..Settings::default() };
        settings.save(&self.folder.join("settings.json")).unwrap();
    }

    /// Scans and saves, as the window does.
    fn scan(&self) -> Choices {
        let scan = scan::scan(&self.home, &scan::Progress::default()).unwrap();
        let container = Container { size: 1_000_000_000, free: 400_000_000, volumes: Vec::new() };
        let ledger = scan::ledger(&scan, &container, &self.home);
        let mut store = Store::open(&self.folder.join("history.db")).unwrap();
        store.add_scan(&scan, &ledger, 1.0).unwrap();
        let plan = clean::propose(&scan, &self.home, &clean::Running::default());
        let choices = Choices::of(&plan, &HashSet::new(), new_key().unwrap());
        choices.save(&self.folder.join("last-plan.json")).unwrap();
        let (at, snapshots) = (store::now(), Vec::new());
        let saved = Saved { at, seconds: 1.0, scan, container, snapshots, purgeable: 0 };
        last::save(&saved, &self.folder.join("last-scan.bin")).unwrap();
        choices
    }

    fn start(&self) -> Talk {
        let mut child = Command::new(env!("CARGO_BIN_EXE_storage-manager-mcp"))
            .args(["--client", "claude-code"])
            .env("HOME", &self.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Talk { child, input, output, id: 0, meta: None }
    }
}

struct Talk {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
    /// What a client of 2026 puts into each request.
    meta: Option<Value>,
}

impl Talk {
    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").unwrap();
    }

    fn ask(&mut self, method: &str, mut params: Value) -> Value {
        self.id += 1;
        if let Some(meta) = &self.meta {
            params["_meta"] = meta.clone();
        }
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], self.id, "{answer}");
        answer
    }

    fn hello(&mut self) -> Value {
        let answer = self.ask(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        answer["result"].clone()
    }

    fn call(&mut self, tool: &str, input: Value) -> Result<Value, String> {
        let answer = self.ask("tools/call", json!({"name": tool, "arguments": input}));
        let result = &answer["result"];
        let value = result["structuredContent"].clone();
        // Older clients read the text.
        let text = result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));
        assert_eq!(serde_json::from_str::<Value>(text).unwrap(), value);
        match result["isError"].as_bool() {
            Some(true) => Err(value["error"].as_str().unwrap().to_string()),
            _ => Ok(value),
        }
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const READING: [(&str, &str); 6] = [
    ("storage_overview", "{}"),
    ("list_folder", r#"{"folder": "~"}"#),
    ("what_grew", "{}"),
    ("mac_load", "{}"),
    ("cleanup_candidates", "{}"),
    ("cleanup_history", "{}"),
];

#[test]
fn both_kinds_of_clients_are_understood() {
    let mac = Mac::new();
    mac.scan();
    mac.allow(Level::Figures, true);

    let mut old = mac.start();
    let hello = old.hello();
    assert_eq!(hello["protocolVersion"], "2025-11-25");
    assert_eq!(hello["serverInfo"]["name"], "storage-manager");
    let tools = old.ask("tools/list", json!({}))["result"]["tools"].clone();
    assert_eq!(tools.as_array().unwrap().len(), 10);
    assert!(old.call("storage_overview", json!({})).is_ok());

    let mut new = mac.start();
    new.meta = Some(json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {}
    }));
    let found = new.ask("server/discover", json!({}))["result"].clone();
    let versions = found["supportedVersions"].as_array().unwrap_or_else(|| panic!("{found}"));
    assert!(versions.contains(&"2026-07-28".into()));
    assert_eq!(new.ask("tools/list", json!({}))["result"]["tools"], tools);
    assert!(new.call("storage_overview", json!({})).is_ok());
}

#[test]
fn nothing_is_told_while_it_is_off() {
    let mac = Mac::new();
    mac.scan();
    let mut talk = mac.start();
    talk.hello();
    for (tool, input) in READING {
        let why = talk.call(tool, serde_json::from_str(input).unwrap()).unwrap_err();
        assert!(why.contains("switched off"), "{tool}: {why}");
    }
    // The switch works at once, in both directions.
    mac.allow(Level::Figures, true);
    assert!(talk.call("storage_overview", json!({})).is_ok());
    mac.allow(Level::Off, true);
    assert!(talk.call("storage_overview", json!({})).is_err());
    std::fs::write(mac.folder.join("settings.json"), "broken").unwrap();
    assert!(talk.call("storage_overview", json!({})).is_err());

    let asked = Asked::last(&mac.folder.join("ai"), 99);
    assert_eq!(asked.len(), READING.len() + 3);
    assert!(asked.iter().all(|a| a.client == Client::ClaudeCode));
    assert_eq!(asked[2].level, Level::Figures);
}

#[test]
fn each_level_tells_no_more_than_it_says() {
    let mac = Mac::new();
    mac.scan();
    let store = Store::open(&mac.folder.join("history.db")).unwrap();
    for path in ["code/web/node_modules", "Library/Mail/V10/hush-boss"] {
        let id = store.start_cleanup(path, &mac.home.join(path), "Delete", 5_000_000).unwrap();
        store.finish_cleanup(id, "Deleted").unwrap();
    }
    file(mac.home.join("code/film/raw"), 200);
    file(mac.home.join("Library/Mail/V10/hush-boss/b"), 150);
    mac.scan();
    let mut talk = mac.start();
    talk.hello();

    mac.allow(Level::Figures, true);
    let mut told = String::new();
    for (tool, input) in READING {
        match talk.call(tool, serde_json::from_str(input).unwrap()) {
            Ok(answer) => told += &answer.to_string(),
            Err(why) => assert!(tool == "list_folder" || tool == "mac_load", "{tool}: {why}"),
        }
    }
    for name in [HUSH, "web", "film", "Rome", "net.chat", "Trip", "/Users", "/private", "~"] {
        assert!(!told.contains(name), "{name} in {told}");
    }
    assert!(told.contains("node_modules of a project") && told.contains("Google Chrome cache"));

    mac.allow(Level::Names, true);
    let mut told = String::new();
    for (tool, input) in READING {
        match talk.call(tool, serde_json::from_str(input).unwrap()) {
            Ok(answer) => told += &answer.to_string(),
            Err(why) => assert_eq!(tool, "mac_load", "{why}"),
        }
    }
    let home = mac.home.to_str().unwrap();
    for name in [HUSH, home, "V10"] {
        assert!(!told.contains(name), "{name} in {told}");
    }
    let grew = talk.call("what_grew", json!({})).unwrap();
    let folders = grew["folders"].to_string();
    assert!(folders.contains("~/code/film") && folders.contains("~/Library/Mail"), "{folders}");
}

#[test]
fn numbers_that_look_odd_come_with_the_reason() {
    let mac = Mac::new();
    mac.scan();
    let mut choices = mac.scan();
    mac.allow(Level::Figures, true);
    let mut talk = mac.start();
    talk.hello();

    let grew = talk.call("what_grew", json!({})).unwrap();
    assert!(grew["time_between"].is_string() && grew["note"].is_null(), "{grew}");
    let week = talk.call("what_grew", json!({"days": 7})).unwrap();
    assert!(week["note"].as_str().unwrap().starts_with("No scan is 7 days older"), "{week}");

    let told = talk.call("cleanup_candidates", json!({})).unwrap();
    assert!(!told.to_string().contains("frees_more_because"), "{told}");
    choices.items[0].frees = choices.items[0].bytes * 3;
    choices.save(&mac.folder.join("last-plan.json")).unwrap();
    let told = talk.call("cleanup_candidates", json!({})).unwrap();
    assert_eq!(told.to_string().matches("It grew after the scan").count(), 1, "{told}");
}

#[test]
fn the_history_can_be_read_whoever_else_has_it_open() {
    let mac = Mac::new();
    mac.scan();
    mac.allow(Level::Figures, true);
    let mut talk = mac.start();
    talk.hello();
    let count = |talk: &mut Talk| {
        talk.call("cleanup_history", json!({})).unwrap()["items"].as_array().unwrap().len()
    };
    let path = mac.folder.join("history.db");
    let extra = |end: &str| mac.folder.join(format!("history.db{end}"));
    assert!(!extra("-wal").exists());
    assert_eq!(count(&mut talk), 0);

    let store = Store::open(&path).unwrap();
    store.start_cleanup("Cache", Path::new("/x"), "Delete", 5).unwrap();
    assert_eq!(count(&mut talk), 1);

    // As after a crash: the last lines are only in the extra files, and nobody
    // else is there to put them in order.
    let ends = ["", "-wal", "-shm"];
    let kept = ends.map(|end| std::fs::read(extra(end)).unwrap());
    drop(store);
    for (end, bytes) in ends.iter().zip(kept) {
        std::fs::write(extra(end), bytes).unwrap();
    }
    assert_eq!(count(&mut talk), 1);
}

#[test]
fn the_load_comes_from_the_history() {
    let mac = Mac::new();
    mac.allow(Level::Figures, true);
    let mut store = Store::open(&mac.folder.join("history.db")).unwrap();
    let now = store::now();
    let sample = |ago, cpu| store::LiveSample { at: now - ago, seconds: 60.0, cpu, ..Default::default() };
    for (ago, cpu) in [(3 * 86_400, 0.9), (1800, 0.2), (60, 0.4)] {
        store.add_live(&sample(ago, cpu)).unwrap();
    }
    let used = |app: &str, cpu| store::AppUse { app: app.into(), cpu, ..Default::default() };
    store.add_use(store::today(), &[used("Xcode", 90.0)]).unwrap();
    store.add_use(store::today() - 3, &[used("Old", 500.0)]).unwrap();
    let mut talk = mac.start();
    talk.hello();
    let hour = talk.call("mac_load", json!({})).unwrap();
    assert_eq!((&hour["average"]["cpu"], &hour["highest_cpu"]), (&"30%".into(), &"40%".into()));
    assert_eq!(hour["apps_by_work"].as_array().unwrap().len(), 1);
    let week = talk.call("mac_load", json!({"minutes": 7 * 1440})).unwrap();
    assert_eq!((&week["average"]["cpu"], &week["highest_cpu"]), (&"50%".into(), &"90%".into()));
    assert_eq!(week["apps_by_work"][0]["app"], "Old");
}

#[test]
fn private_folders_stay_closed_however_they_are_spelled() {
    let mac = Mac::new();
    mac.scan();
    mac.allow(Level::Names, true);
    let mut talk = mac.start();
    talk.hello();
    let home = mac.home.to_str().unwrap().to_string();
    for folder in [
        "~/Library/Mail".to_string(),
        "~/Library/Mail/V10".into(),
        "~/Library/Mail/V10/hush-boss".into(),
        "~/library/MAIL/v10".into(),
        "~/Library/Mail/no-such-folder".into(),
        "~/Pictures/A.photoslibrary/hush-b".into(),
        "~/pictures/a.PHOTOSLIBRARY/HUSH-b".into(),
        "~/Library/Containers/net.chat/Data".into(),
        format!("{home}/Library/Mail/V10"),
        format!("/System/Volumes/Data{home}/Library/Mail/V10"),
        format!("{}/library/mail/v10", home.to_uppercase()),
    ] {
        match talk.call("list_folder", json!({"folder": folder})) {
            Ok(answer) => {
                assert!(answer.get("private").is_some(), "{folder}: {answer}");
                assert!(answer.get("items").is_none(), "{folder}: {answer}");
                assert!(!answer.to_string().contains(HUSH), "{folder}: {answer}");
            }
            // The tests scan a home and not the disk, so its path must be exact.
            Err(why) => assert!(folder.contains("LIBRARY") || why.contains("no such"), "{why}"),
        }
    }
    for folder in ["~/../x", "~/code/../Library/Mail", "~/code/./web", "code", ""] {
        let why = talk.call("list_folder", json!({"folder": folder})).unwrap_err();
        assert!(why.contains("full path"), "{folder}: {why}");
    }
    let films = talk.call("list_folder", json!({"folder": "~/Movies"})).unwrap();
    assert_eq!(films["items"][0]["name"], "Trip to Rome.mov");
}

#[test]
fn a_suggestion_waits_for_the_person() {
    let mac = Mac::new();
    let choices = mac.scan();
    mac.allow(Level::Figures, false);
    let ai = mac.folder.join("ai");
    let mut talk = mac.start();
    talk.hello();
    let id = &choices.items[0].id;
    let good = json!({"ids": [id, id], "reason": "Old\u{202e} build\nfolders"});
    let why = talk.call("suggest_cleanup", good.clone()).unwrap_err();
    assert!(why.contains("switched suggestions off"), "{why}");
    mac.allow(Level::Figures, true);
    for (bad, part) in [
        (json!({"ids": [], "reason": "x"}), "1 to 50"),
        (json!({"ids": ["0123456789ab"], "reason": "x"}), "not an id"),
        (json!({"ids": ["~/Documents"], "reason": "x"}), "not an id"),
        (json!({"ids": [id], "reason": " \u{200b}"}), "a reason"),
        (json!({"ids": [id], "reason": "x", "path": "/"}), "input is wrong"),
        (json!({"ids": id, "reason": "x"}), "input is wrong"),
    ] {
        let why = talk.call("suggest_cleanup", bad.clone()).unwrap_err();
        assert!(why.contains(part), "{bad}: {why}");
    }
    assert_eq!(Suggestion::load(&ai, Topic::Cleanup), None);
    let none = talk.call("suggestion_status", json!({})).unwrap();
    assert_eq!(none["state"], "There is no suggestion");

    let done = talk.call("suggest_cleanup", good.clone()).unwrap();
    assert_eq!(done["items"], 1);
    let made = Suggestion::load(&ai, Topic::Cleanup).unwrap();
    assert_eq!((made.items.as_slice(), made.reason.as_str()), ([id.clone()].as_slice(), "Old buildfolders"));
    assert!(mac.home.join("code/web/node_modules/lib.js").exists());
    assert!(talk.call("suggest_cleanup", good).unwrap_err().contains("Wait a minute"));

    let state =
        |talk: &mut Talk| talk.call("suggestion_status", json!({})).unwrap()["cleanup"].clone();
    assert!(state(&mut talk)["state"].as_str().unwrap().contains("not decided"));
    let mut answer =
        Answer { done: 1, freed: 30_000_000, ..Answer::new("other".into(), Decision::Done) };
    let path = mac.folder.join("suggestion-answer.json");
    answer.save(&path).unwrap();
    assert!(state(&mut talk)["state"].as_str().unwrap().contains("not decided"));
    answer.id = made.id;
    answer.save(&path).unwrap();
    assert_eq!(state(&mut talk)["freed"], "30 MB");
}

#[test]
fn quitting_apps_only_leaves_a_request() {
    let mac = Mac::new();
    mac.scan();
    let mut store = Store::open(&mac.folder.join("history.db")).unwrap();
    let system = memory::system().unwrap();
    let apps = [("Slack".to_string(), 900 << 20), ("Odd\u{202e} name".to_string(), 5 << 20)];
    store.add_memory(store::now(), &system, &apps).unwrap();
    let ai = mac.folder.join("ai");
    let mut talk = mac.start();
    talk.hello();
    let good = json!({"apps": ["Slack", "Odd name", "Slack"], "restart": true, "reason": "They grew"});

    // Off at first, also for somebody who allows suggestions.
    mac.allow(Level::Names, true);
    let why = talk.call("suggest_quit", good.clone()).unwrap_err();
    assert!(why.contains("did not switch this on"), "{why}");
    mac.allow_all(Assistants { level: Level::Off, suggest: true, apps: true });
    assert!(talk.call("suggest_quit", good.clone()).unwrap_err().contains("switched off"));
    mac.allow_all(Assistants { level: Level::Figures, suggest: false, apps: true });

    let many: Vec<String> = (0..11).map(|i| i.to_string()).collect();
    for (bad, part) in [
        (json!({"apps": [], "reason": "x"}), "1 to 10"),
        (json!({"apps": many, "reason": "x"}), "1 to 10"),
        (json!({"apps": ["launchd"], "reason": "x"}), "not an app"),
        (json!({"apps": ["/Applications/Slack.app"], "reason": "x"}), "not an app"),
        (json!({"apps": ["Slack"], "reason": ""}), "a reason"),
        (json!({"apps": ["Slack"], "force": true, "reason": "x"}), "input is wrong"),
        (json!({"apps": ["Slack"], "pid": 1, "reason": "x"}), "input is wrong"),
    ] {
        let why = talk.call("suggest_quit", bad.clone()).unwrap_err();
        assert!(why.contains(part), "{bad}: {why}");
    }
    assert_eq!(Suggestion::load(&ai, Topic::Apps), None);

    assert_eq!(talk.call("suggest_quit", good.clone()).unwrap()["apps"], 2);
    let made = Suggestion::load(&ai, Topic::Apps).unwrap();
    assert_eq!((made.items, made.restart), (vec!["Slack".into(), "Odd name".into()], true));
    assert!(talk.call("suggest_quit", good).unwrap_err().contains("Wait a minute"));

    let told = |talk: &mut Talk| talk.call("suggestion_status", json!({})).unwrap()["apps"].clone();
    assert!(told(&mut talk)["state"].as_str().unwrap().contains("not decided"));
    let file = Topic::Apps.answer_file(&mac.folder);
    let mut answer = Answer { waiting: 2, ..Answer::new(made.id, Decision::Allowed) };
    answer.save(&file).unwrap();
    assert_eq!(told(&mut talk)["still_open"], 2);
    answer = Answer { decision: Decision::Done, done: 1, waiting: 1, ..answer };
    answer.save(&file).unwrap();
    assert!(told(&mut talk)["state"].as_str().unwrap().contains("still open"));
    answer = Answer { done: 2, waiting: 0, ..answer };
    answer.save(&file).unwrap();
    assert_eq!(told(&mut talk)["state"], "The apps were restarted");
}

#[test]
fn a_scan_is_only_asked_for_when_the_last_one_is_old() {
    let mac = Mac::new();
    mac.allow(Level::Figures, true);
    let mut talk = mac.start();
    talk.hello();
    mac.scan();
    let ask = json!({"reason": "Free space changed"});
    assert!(talk.call("suggest_scan", ask.clone()).unwrap_err().contains("fresh"));
    let file = mac.folder.join("last-scan.bin");
    let old = last::load(&file).unwrap();
    last::save(&Saved { at: store::now() - 3600, ..old }, &file).unwrap();
    mac.allow(Level::Figures, false);
    assert!(talk.call("suggest_scan", ask.clone()).unwrap_err().contains("switched suggestions off"));
    mac.allow(Level::Figures, true);
    talk.call("suggest_scan", ask).unwrap();
    let made = Suggestion::load(&mac.folder.join("ai"), Topic::Scan).unwrap();
    assert_eq!(made.reason, "Free space changed");
    Answer::new(made.id, Decision::Done).save(&Topic::Scan.answer_file(&mac.folder)).unwrap();
    let told = talk.call("suggestion_status", json!({})).unwrap();
    assert!(told["scan"]["state"].as_str().unwrap().contains("is done"), "{told}");
    assert!(told.get("cleanup").is_none() && told.get("apps").is_none(), "{told}");
}

#[test]
fn a_flood_and_nonsense_are_turned_away() {
    let mac = Mac::new();
    mac.scan();
    mac.allow(Level::Figures, true);
    let mut talk = mac.start();
    talk.hello();
    assert!(talk.call("delete_everything", json!({})).unwrap_err().contains("no such tool"));
    assert!(talk.call("storage_overview", json!({"x": 1})).is_err());
    let answers: Vec<_> = (0..70).map(|_| talk.call("suggestion_status", json!({}))).collect();
    assert_eq!(answers.iter().filter(|a| a.is_ok()).count(), 59);
    assert!(answers[69].as_ref().unwrap_err().contains("Too many"));
}

#[test]
fn without_a_log_there_is_no_answer() {
    let mac = Mac::new();
    mac.scan();
    mac.allow(Level::Names, true);
    let ai = mac.folder.join("ai");
    std::fs::create_dir_all(ai.join("log.jsonl")).unwrap();
    let mut talk = mac.start();
    talk.hello();
    assert!(talk.call("storage_overview", json!({})).unwrap_err().contains("log"));
}

#[test]
fn it_only_starts_the_way_it_should() {
    let run = |args: &[&str], home: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_storage-manager-mcp"));
        command.args(args).env("HOME", home).stdin(Stdio::null()).output().unwrap()
    };
    let mac = Mac::new();
    assert!(!run(&["--scan", "/"], &mac.home).status.success());
    // A home that the lock can't close, since it is the folder of the app itself.
    let nowhere = run(&[], Path::new("/nonexistent"));
    assert!(!nowhere.status.success() && nowhere.stdout.is_empty());
}

/// Leaves a made-up home behind, to try the server with a real assistant and with
/// nothing of this Mac: `SM_HOME=FOLDER cargo test -p storage-manager-mcp try_by_hand -- --ignored`
/// Then start the server with that folder as its `HOME`.
#[test]
#[ignore = "leaves files behind"]
fn a_home_to_try_by_hand() {
    let folder = PathBuf::from(std::env::var_os("SM_HOME").unwrap());
    let mac = Mac::at(tempfile::Builder::new().prefix("home").tempdir_in(folder).unwrap());
    mac.scan();
    file(mac.home.join("code/film/raw"), 200);
    mac.scan();
    let file = mac.folder.join("last-scan.bin");
    let old = last::load(&file).unwrap();
    last::save(&Saved { at: store::now() - 5 * 3600, ..old }, &file).unwrap();
    // Two hours in which one app keeps growing.
    let mut store = Store::open(&mac.folder.join("history.db")).unwrap();
    let system = memory::system().unwrap();
    for minute in 0..120u64 {
        let at = store::now() - 60 * (120 - minute as i64);
        let apps = [("Slack".to_string(), (900 + 60 * minute) << 20), ("Notes".to_string(), 90 << 20)];
        store.add_memory(at, &system, &apps).unwrap();
        let sample = store::LiveSample { at, seconds: 60.0, cpu: 0.4, ..Default::default() };
        store.add_live(&sample).unwrap();
    }
    mac.allow_all(Assistants { level: Level::Names, suggest: true, apps: true });
    println!("{}", mac._dir.keep().display());
}
