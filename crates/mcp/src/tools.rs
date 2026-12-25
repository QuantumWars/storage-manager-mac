//! What an assistant can ask. All of it comes from files that the app saved.

use std::path::{Path, PathBuf};

use scan::{Ledger, Node, Scan};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared::assist::{
    APP_MOST, Answer, Choice, Choices, Client, Decision, ITEMS_MOST, REASON_MOST, Suggestion,
    Topic, plain,
};
use shared::format::{ago, celsius, change, clock, date, memory, percent, size, speed, watts, work};
use shared::last::{self, Saved};
use shared::settings::{Assistants, Level};
use store::{LiveSample, Store};

use crate::Places;
use crate::share;

/// Rows in an answer.
const ROWS: usize = 50;
/// Seconds between two requests of a kind, also of different assistants.
const SUGGESTION_EVERY: i64 = 60;
/// A scan that is not older than this needs no new one.
const FRESH: i64 = 600;
/// Nobody wants to look through more apps at once.
const APPS_MOST: usize = 10;
/// The app keeps figures for 30 days.
const MINUTES_MOST: i64 = 30 * 1440;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    StorageOverview,
    ListFolder,
    WhatGrew,
    MacLoad,
    CleanupCandidates,
    CleanupHistory,
    SuggestCleanup,
    SuggestQuit,
    SuggestScan,
    SuggestionStatus,
}

impl Kind {
    /// Always in this order, so that clients can keep the list.
    pub const ALL: [Kind; 10] = [
        Kind::StorageOverview,
        Kind::ListFolder,
        Kind::WhatGrew,
        Kind::MacLoad,
        Kind::CleanupCandidates,
        Kind::CleanupHistory,
        Kind::SuggestCleanup,
        Kind::SuggestQuit,
        Kind::SuggestScan,
        Kind::SuggestionStatus,
    ];

    pub fn named(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::StorageOverview => "storage_overview",
            Kind::ListFolder => "list_folder",
            Kind::WhatGrew => "what_grew",
            Kind::MacLoad => "mac_load",
            Kind::CleanupCandidates => "cleanup_candidates",
            Kind::CleanupHistory => "cleanup_history",
            Kind::SuggestCleanup => "suggest_cleanup",
            Kind::SuggestQuit => "suggest_quit",
            Kind::SuggestScan => "suggest_scan",
            Kind::SuggestionStatus => "suggestion_status",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::StorageOverview => "What uses the disk",
            Kind::ListFolder => "Sizes in a folder",
            Kind::WhatGrew => "What grew between scans",
            Kind::MacLoad => "Load, heat and memory",
            Kind::CleanupCandidates => "What could be cleaned",
            Kind::CleanupHistory => "What was cleaned",
            Kind::SuggestCleanup => "Suggest a cleanup",
            Kind::SuggestQuit => "Suggest to quit apps",
            Kind::SuggestScan => "Suggest a new scan",
            Kind::SuggestionStatus => "What became of the suggestions",
        }
    }

    pub fn writes(self) -> bool {
        matches!(self, Kind::SuggestCleanup | Kind::SuggestQuit | Kind::SuggestScan)
    }

    pub fn description(self) -> &'static str {
        match self {
            Kind::StorageOverview => {
                "What uses the startup disk of this Mac, by category, from the last scan. Start here."
            }
            Kind::ListFolder => {
                "The largest files and folders in a folder, from the last scan. Only works if the \
                 person shares names. Private folders, such as Mail and Messages, show only a total."
            }
            Kind::WhatGrew => {
                "What grew or shrank on the disk between the last scan and an earlier one."
            }
            Kind::MacLoad => {
                "Processor, graphics, memory, heat, power and network of this Mac over the last \
                 minutes, hours or days, and the apps that used the most."
            }
            Kind::CleanupCandidates => {
                "Caches and build folders that could be removed, with an id for each, the space it \
                 frees and how it comes back. Removes nothing."
            }
            Kind::CleanupHistory => "What the person removed with the app, newest first.",
            Kind::SuggestCleanup => {
                "Shows the person a list of items from cleanup_candidates in the app, with your \
                 reason. Removes nothing: the person looks at it and decides there."
            }
            Kind::SuggestQuit => {
                "Asks the person in the app to quit or restart apps, with your reason. Quits \
                 nothing: the person confirms it there, and an app can still ask to save work. Take \
                 the names from mac_load. Leave out the app that you run in."
            }
            Kind::SuggestScan => {
                "Asks the person in the app for a new scan of the disk, if the last one is too old. \
                 It starts when the person confirms it."
            }
            Kind::SuggestionStatus => {
                "Tells what the person decided about your last suggestions, and what came of it."
            }
        }
    }

    /// The schema of what the tool takes.
    pub fn input(self) -> Value {
        let reason = json!({
            "type": "string", "maxLength": REASON_MOST,
            "description": "One or two plain sentences for the person"
        });
        let properties = match self {
            Kind::ListFolder => json!({
                "folder": {
                    "type": "string",
                    "description": "A full path, or one that starts with ~ for the home folder"
                }
            }),
            Kind::WhatGrew => json!({
                "days": {
                    "type": "integer", "minimum": 1, "maximum": 3650,
                    "description": "Compare with the scan from about this many days before the last \
                                    one. Without it, with the scan just before"
                }
            }),
            Kind::MacLoad => json!({
                "minutes": {
                    "type": "integer", "minimum": 5, "maximum": MINUTES_MOST,
                    "description": "How far to look back, up to 30 days. 60 if left out"
                }
            }),
            Kind::SuggestCleanup => json!({
                "ids": {
                    "type": "array", "items": { "type": "string" },
                    "minItems": 1, "maxItems": ITEMS_MOST,
                    "description": "Ids from cleanup_candidates"
                },
                "reason": reason
            }),
            Kind::SuggestQuit => json!({
                "apps": {
                    "type": "array", "items": { "type": "string" },
                    "minItems": 1, "maxItems": APPS_MOST,
                    "description": "Names of apps, as mac_load gives them"
                },
                "restart": {
                    "type": "boolean",
                    "description": "Open them again after they quit. This gives back the memory of \
                                    an app that kept growing"
                },
                "reason": reason
            }),
            Kind::SuggestScan => json!({ "reason": reason }),
            _ => json!({}),
        };
        let required = match self {
            Kind::ListFolder => json!(["folder"]),
            Kind::SuggestCleanup => json!(["ids", "reason"]),
            Kind::SuggestQuit => json!(["apps", "reason"]),
            Kind::SuggestScan => json!(["reason"]),
            _ => json!([]),
        };
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderInput {
    folder: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DaysInput {
    days: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MinutesInput {
    minutes: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SuggestInput {
    ids: Vec<String>,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuitInput {
    apps: Vec<String>,
    #[serde(default)]
    restart: bool,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScanInput {
    reason: String,
}

const NO_SUGGESTIONS: &str =
    "The person switched suggestions off. Tell them in the chat what you would do";

fn input<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("The input is wrong: {}", plain(&e.to_string(), 200)))
}

fn when(at: i64) -> String {
    format!("{} {} ({})", date(at), clock(at), ago(at))
}

/// How long something took, so that nobody has to work it out from two times.
fn span(seconds: i64) -> String {
    let some = |n: i64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    match seconds {
        ..60 => "less than a minute".into(),
        60..3_600 => some(seconds / 60, "minute"),
        3_600..172_800 => some(seconds / 3_600, "hour"),
        _ => some(seconds / 86_400, "day"),
    }
}

const NO_SCAN: &str = "There is no scan yet. The person can start one in Storage Manager";
const NO_HISTORY: &str = "The history of the app could not be read. Is Storage Manager set up?";

pub struct Tools {
    places: Places,
    client: Client,
}

impl Tools {
    pub fn new(places: Places, client: Client) -> Tools {
        Tools { places, client }
    }

    /// Answers a call that is allowed. The text of an error is for the assistant.
    pub fn call(&mut self, kind: Kind, value: Value, may: Assistants) -> Result<Value, String> {
        let names = may.level >= Level::Names;
        match kind {
            Kind::StorageOverview => {
                input::<Nothing>(value)?;
                self.overview(names)
            }
            Kind::ListFolder => {
                let asked = input::<FolderInput>(value)?;
                if !names {
                    return Err("The person shares sizes only, and no names of folders. They can \
                                change that in Storage Manager, under Settings, AI assistants"
                        .into());
                }
                self.list_folder(&asked.folder)
            }
            Kind::WhatGrew => self.what_grew(input::<DaysInput>(value)?.days, names),
            Kind::MacLoad => self.load(input::<MinutesInput>(value)?.minutes, may.may(Topic::Apps)),
            Kind::CleanupCandidates => {
                input::<Nothing>(value)?;
                self.candidates(names, may.may_suggest())
            }
            Kind::CleanupHistory => {
                input::<Nothing>(value)?;
                self.history(names)
            }
            Kind::SuggestCleanup => {
                let asked = input::<SuggestInput>(value)?;
                if !may.may(Topic::Cleanup) {
                    return Err(NO_SUGGESTIONS.into());
                }
                self.suggest(asked)
            }
            Kind::SuggestQuit => {
                let asked = input::<QuitInput>(value)?;
                if !may.may(Topic::Apps) {
                    return Err("The person did not switch this on. Tell them in the chat which apps \
                                you would quit. They can allow you to ask in Storage Manager, under \
                                Settings, AI assistants"
                        .into());
                }
                self.suggest_quit(asked)
            }
            Kind::SuggestScan => {
                let asked = input::<ScanInput>(value)?;
                if !may.may(Topic::Scan) {
                    return Err(NO_SUGGESTIONS.into());
                }
                self.suggest_scan(&asked.reason)
            }
            Kind::SuggestionStatus => {
                input::<Nothing>(value)?;
                Ok(self.status())
            }
        }
    }

    fn store(&self) -> Result<Store, String> {
        Store::open_to_read(&self.places.history).map_err(|_| NO_HISTORY.into())
    }

    fn saved(&self) -> Result<Saved, String> {
        last::load(&self.places.last_scan).ok_or_else(|| NO_SCAN.into())
    }

    fn overview(&self, names: bool) -> Result<Value, String> {
        let home = &self.places.home;
        let saved = self.saved()?;
        let ledger: Ledger = scan::ledger(&saved.scan, &saved.container, home);
        let parts: Vec<Value> = ledger
            .lines
            .iter()
            .filter(|l| l.bytes > 0)
            .map(|line| {
                let mut part = json!({
                    "name": line.category.label(),
                    "size": size(line.bytes),
                    "what": line.category.explain(),
                });
                if names {
                    part["largest"] = largest(&line.top, &saved.scan, home);
                }
                part
            })
            .collect();
        Ok(json!({
            "scanned": when(saved.at),
            "disk": size(ledger.size),
            "free_at_the_scan": size(saved.container.free),
            "free_now": scan::volume::free_now().ok().map(size),
            "macos_could_purge": size(saved.purgeable),
            "local_snapshots": saved.snapshots.len(),
            "parts": parts,
        }))
    }

    fn list_folder(&self, folder: &str) -> Result<Value, String> {
        let home = &self.places.home;
        let asked = share::asked_for(folder, home)
            .ok_or("Give a full path, such as ~/Documents, without . or ..")?;
        let saved = self.saved()?;
        let missing = || {
            "The last scan has no such folder. It may be under 1 MB, newer than the scan, or on \
             another disk"
                .to_string()
        };
        // Names from the disk decide what is private, and not the spelling of the
        // question: the disk takes `library/mail` for `Library/Mail`.
        let asked = scan::display_path(&asked);
        let mut path = scan::display_path(&saved.scan.root);
        let mut node = &saved.scan.tree;
        for part in asked.strip_prefix(&path).map_err(|_| missing())?.components() {
            node = node.child(part.as_os_str()).ok_or_else(missing)?;
            path.push(&node.name);
            if share::is_private(&path, home) {
                // What follows in the question is not answered, not even if it exists.
                return Ok(json!({
                    "folder": share::shown(&path, home),
                    "scanned": when(saved.at),
                    "size": size(node.sizes.on_disk),
                    "private": "Its contents are not shared, only this total",
                }));
            }
        }
        let rows: Vec<Value> = node.children.iter().take(ROWS).map(|c| row(c, &path, home)).collect();
        let listed: u64 = node.children.iter().take(ROWS).map(|c| c.sizes.on_disk).sum();
        Ok(json!({
            "folder": share::shown(&path, home),
            "scanned": when(saved.at),
            "size": size(node.sizes.on_disk),
            "items": rows,
            "smaller_items_together": size(node.sizes.on_disk.saturating_sub(listed)),
        }))
    }

    fn what_grew(&self, days: Option<i64>, names: bool) -> Result<Value, String> {
        let home = &self.places.home;
        let store = self.store()?;
        let fail = |_| NO_HISTORY.to_string();
        let scans = store.scans().map_err(fail)?;
        let [now, earlier @ ..] = scans.as_slice() else { return Err(NO_SCAN.into()) };
        let before = match days {
            None => earlier.first(),
            Some(days) => {
                let wanted = now.at - days.clamp(1, 3650) * 86_400;
                earlier.iter().min_by_key(|s| (s.at - wanted).abs())
            }
        };
        let Some(before) = before else {
            return Err("There is only one scan so far, so nothing to compare it with".into());
        };
        let (old, new) = (store.parts(before.id).map_err(fail)?, store.parts(now.id).map_err(fail)?);
        let find = |list: &[(String, u64)], name: &str| {
            list.iter().find(|(n, _)| n == name).map_or(0, |(_, bytes)| *bytes as i64)
        };
        let mut all: Vec<&str> = new.iter().chain(&old).map(|(n, _)| n.as_str()).collect();
        all.sort_unstable();
        all.dedup();
        let mut parts: Vec<(&str, i64)> =
            all.into_iter().map(|n| (n, find(&new, n) - find(&old, n))).collect();
        parts.retain(|(_, delta)| delta.unsigned_abs() >= 1_000_000);
        parts.sort_by_key(|(_, delta)| std::cmp::Reverse(delta.unsigned_abs()));
        let parts: Vec<Value> =
            parts.iter().map(|(n, delta)| json!({ "name": n, "change": change(*delta) })).collect();
        let mut answer = json!({
            "from": when(before.at),
            "to": when(now.at),
            "time_between": span(now.at - before.at),
            "free": change(now.free as i64 - before.free as i64),
            "parts": parts,
        });
        if let Some(days) = days.map(|d| d.clamp(1, 3650))
            && (now.at - before.at) < days * 86_400 / 2
        {
            answer["note"] = format!(
                "No scan is {} older than the last one. This compares with the nearest one there is",
                span(days * 86_400)
            )
            .into();
        }
        if names {
            let open = |path: &Path| share::public_part(path, home) == path;
            let changes = store.changes_in(before.id, now.id, open).map_err(fail)?;
            let folders: Vec<Value> = changes
                .iter()
                .take(ROWS)
                .map(|c| {
                    json!({
                        "folder": share::shown(&c.path, home),
                        "change": change(c.delta()),
                        "size_now": size(c.after),
                    })
                })
                .collect();
            answer["folders"] = folders.into();
        }
        Ok(answer)
    }

    fn load(&self, minutes: Option<i64>, may_quit: bool) -> Result<Value, String> {
        let minutes = minutes.unwrap_or(60).clamp(5, MINUTES_MOST);
        let since = store::now() - minutes * 60;
        let store = self.store()?;
        let fail = |_| NO_HISTORY.to_string();
        let samples = store.live_since(since, 1).map_err(fail)?;
        let Some(last) = samples.last() else {
            return Err("Nothing was measured in this time. Storage Manager measures while its \
                        item in the menu bar is on"
                .into());
        };
        let mut answer = json!({
            "minutes": minutes,
            "last_measured": when(last.at),
            "average": averages(&samples),
            "highest_cpu": percent(samples.iter().map(|s| s.cpu).fold(0.0, f64::max)),
            "last": averages(&samples[samples.len() - 1..]),
        });
        if let Some(m) = store.memory_since(since).map_err(fail)?.last() {
            answer["memory"] = json!({
                "used": memory(m.used),
                "compressed": memory(m.compressed),
                "swap": memory(m.swap),
                "available": format!("{}%", m.available),
                "pressure": match m.pressure { 0 => "normal", 1 => "high", _ => "critical" },
            });
        }
        let mut by_memory: Vec<(String, u64)> = store
            .apps_since(since.max(last.at - 600))
            .map_err(fail)?
            .into_iter()
            .filter_map(|(app, samples)| Some((app, samples.last()?.1)))
            .collect();
        by_memory.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
        let by_memory: Vec<Value> = by_memory
            .iter()
            .take(10)
            .map(|(app, bytes)| json!({ "app": share::name(app), "memory": memory(*bytes) }))
            .collect();
        // The use of apps is kept by the day.
        let days = (minutes - 1) / 1440;
        let mut by_work = store.use_since(store::today() - days).map_err(fail)?;
        by_work.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        let by_work: Vec<Value> = by_work
            .iter()
            .take(10)
            .map(|a| {
                json!({
                    "app": share::name(&a.app),
                    "processor_time": work(a.cpu),
                    "received": size(a.received),
                    "sent": size(a.sent),
                })
            })
            .collect();
        answer["apps_by_memory"] = by_memory.into();
        answer["apps_by_work"] = by_work.into();
        answer["apps_by_work_covers"] = match days {
            0 => "Today, since midnight".into(),
            n => format!("Today and the {n} days before").into(),
        };
        if may_quit {
            answer["next"] = "To ask the person to quit or restart apps, call suggest_quit with their \
                              names. Parts of macOS can't be quit"
                .into();
        }
        Ok(answer)
    }

    fn choices(&self) -> Result<Choices, String> {
        Choices::load(&self.places.last_plan).ok_or_else(|| {
            "The app has no cleanup list yet. The person can open Storage Manager, which makes one \
             after a scan"
                .into()
        })
    }

    fn candidates(&self, names: bool, may_suggest: bool) -> Result<Value, String> {
        let home = &self.places.home;
        let mut all = self.choices()?;
        all.items.sort_by_key(|c| std::cmp::Reverse(c.frees));
        let tell = |c: &Choice| {
            let mut item = json!({
                "id": c.id,
                "what": c.kind,
                "group": c.group,
                "size_at_the_scan": size(c.bytes),
                "frees": size(c.frees),
            });
            // What it frees was measured later.
            if c.frees > c.bytes + c.bytes / 20 {
                item["frees_more_because"] = "It grew after the scan".into();
            }
            if names {
                item["folder"] = share::shown(&c.path, home).into();
                if !share::is_private(&c.path, home) {
                    item["what"] = share::name(&c.title).into();
                }
            }
            item
        };
        let (can_go, blocked): (Vec<_>, Vec<_>) = all.items.iter().partition(|c| c.refused.is_none());
        let items: Vec<Value> = can_go
            .iter()
            .take(ROWS)
            .map(|c| {
                let mut item = tell(c);
                item["comes_back"] = plain(&c.rebuild, 200).into();
                item["goes_to"] = if c.to_trash { "the Trash" } else { "nowhere, it is deleted" }.into();
                item["storage_manager_would_tick_it"] = c.ticked.into();
                if !c.note.is_empty() {
                    item["note"] = plain(&c.note, 200).into();
                }
                item
            })
            .collect();
        let blocked: Vec<Value> = blocked
            .iter()
            .take(ROWS / 5)
            .map(|c| {
                let mut item = tell(c);
                item["why_not"] = plain(c.refused.as_deref().unwrap_or_default(), 200).into();
                item
            })
            .collect();
        Ok(json!({
            "list_made": when(all.at),
            "all_together": size(can_go.iter().map(|c| c.frees).sum()),
            "not_shown": can_go.len().saturating_sub(ROWS),
            "items": items,
            "cannot_go_now": blocked,
            "next": if may_suggest {
                "To suggest some of these, call suggest_cleanup with their ids. The person then \
                 sees the list in Storage Manager and decides there"
            } else {
                "The person can remove them in Storage Manager, under Clean up"
            },
        }))
    }

    fn history(&self, names: bool) -> Result<Value, String> {
        let home = &self.places.home;
        let all = self.store()?.cleanups(ROWS as u32).map_err(|_| NO_HISTORY)?;
        let items: Vec<Value> = all
            .iter()
            .map(|c| {
                let mut item = json!({
                    "when": when(c.at),
                    "size": size(c.bytes),
                    "removed": c.worked(),
                });
                if names {
                    let path = Path::new(&c.path);
                    item["folder"] = share::shown(path, home).into();
                    if !share::is_private(path, home) {
                        item["what"] = share::name(&c.title).into();
                    }
                }
                item
            })
            .collect();
        Ok(json!({ "items": items }))
    }

    /// Leaves a request for the window. That is all that this program can do.
    fn hand_over(&self, topic: Topic, reason: &str, items: Vec<String>, restart: bool) -> Result<(), String> {
        let reason = plain(reason.trim(), REASON_MOST);
        if reason.is_empty() {
            return Err("Give the person a reason".into());
        }
        let (ai, now) = (&self.places.ai, store::now());
        let last = Suggestion::load(ai, topic);
        if last.is_some_and(|s| (0..SUGGESTION_EVERY).contains(&(now - s.at))) {
            return Err("There was a suggestion a moment ago. Wait a minute".into());
        }
        let id = now.to_string();
        Suggestion { id, at: now, client: self.client, reason, items, restart }
            .save(ai, topic)
            .map_err(|_| "The suggestion could not be saved".into())
    }

    fn suggest_quit(&self, asked: QuitInput) -> Result<Value, String> {
        if asked.apps.is_empty() || asked.apps.len() > APPS_MOST {
            return Err(format!("Give 1 to {APPS_MOST} names of apps"));
        }
        let store = self.store()?;
        let fail = |_| NO_HISTORY.to_string();
        let mut known: Vec<String> =
            store.apps_since(store::now() - 3600).map_err(fail)?.into_keys().collect();
        known.extend(store.use_since(store::today()).map_err(fail)?.into_iter().map(|a| a.app));
        let mut apps: Vec<String> = Vec::new();
        for name in &asked.apps {
            let Some(app) = known.iter().find(|k| share::name(k) == *name) else {
                return Err(format!(
                    "{} is not an app that ran lately. Call mac_load for the names",
                    share::name(name)
                ));
            };
            let app = plain(app, APP_MOST);
            if !apps.contains(&app) {
                apps.push(app);
            }
        }
        let count = apps.len();
        self.hand_over(Topic::Apps, &asked.reason, apps, asked.restart)?;
        Ok(json!({
            "shown_to_the_person": true,
            "apps": count,
            "next": "Nothing has quit yet. Tell the person to open Storage Manager, Memory, where \
                     they decide. suggestion_status tells what they did",
        }))
    }

    fn suggest_scan(&self, reason: &str) -> Result<Value, String> {
        if let Ok(saved) = self.saved()
            && (0..FRESH).contains(&(store::now() - saved.at))
        {
            return Err(format!("The last scan was {}, so its figures are fresh", ago(saved.at)));
        }
        self.hand_over(Topic::Scan, reason, Vec::new(), false)?;
        Ok(json!({
            "shown_to_the_person": true,
            "next": "No scan runs yet. Tell the person to open Storage Manager, Overview, where they \
                     start it. suggestion_status tells when it is done",
        }))
    }

    fn suggest(&self, asked: SuggestInput) -> Result<Value, String> {
        if asked.ids.is_empty() || asked.ids.len() > ITEMS_MOST {
            return Err(format!("Give 1 to {ITEMS_MOST} ids"));
        }
        let all = self.choices()?;
        let mut items: Vec<String> = Vec::new();
        let mut frees = 0;
        for id in &asked.ids {
            let Some(choice) = all.items.iter().find(|c| c.id == *id) else {
                return Err(format!(
                    "{} is not an id on the list. Call cleanup_candidates for the present list",
                    plain(id, 40)
                ));
            };
            if let Some(why) = &choice.refused {
                return Err(format!("{id} can't go now: {}", plain(why, 200)));
            }
            if !items.contains(id) {
                items.push(id.clone());
                frees += choice.frees;
            }
        }
        let count = items.len();
        self.hand_over(Topic::Cleanup, &asked.reason, items, false)?;
        Ok(json!({
            "shown_to_the_person": true,
            "items": count,
            "would_free": size(frees),
            "next": "Nothing is removed yet. Tell the person to open Storage Manager, Clean up, \
                     where they decide. suggestion_status tells what they did",
        }))
    }

    /// What became of the last request of each kind.
    fn status(&self) -> Value {
        let mut all = json!({});
        for (topic, name) in
            [(Topic::Cleanup, "cleanup"), (Topic::Apps, "apps"), (Topic::Scan, "scan")]
        {
            if let Some(s) = Suggestion::load(&self.places.ai, topic) {
                all[name] = self.status_of(topic, &s);
            }
        }
        if all.as_object().is_some_and(|a| a.is_empty()) {
            all["state"] = "There is no suggestion".into();
        }
        all
    }

    fn status_of(&self, topic: Topic, s: &Suggestion) -> Value {
        let answer = Answer::load(&topic.answer_file(&self.places.folder)).filter(|a| a.id == s.id);
        let waiting = answer.as_ref().map_or(0, |a| a.waiting);
        let state = match (answer.as_ref().map(|a| a.decision), topic) {
            (None, _) => "The person has not decided yet",
            (Some(Decision::Declined), _) => "The person declined it. Don't suggest the same again",
            (Some(Decision::Failed), Topic::Cleanup) => "None of it can go now",
            (Some(Decision::Failed), Topic::Apps) => {
                "Storage Manager can't quit them: they are not open, or parts of macOS"
            }
            (Some(Decision::Failed), Topic::Scan) => "The scan did not finish",
            (Some(Decision::Allowed), Topic::Cleanup) => "The person confirmed it, and it runs now",
            (Some(Decision::Allowed), Topic::Apps) => "The person confirmed it. The apps quit now",
            (Some(Decision::Allowed), Topic::Scan) => "The person confirmed it. The scan runs now",
            (Some(Decision::Done), Topic::Cleanup) => "The person cleaned items from it",
            (Some(Decision::Done), Topic::Apps) if waiting > 0 => {
                "The person confirmed it. Some apps are still open and may ask to save work"
            }
            (Some(Decision::Done), Topic::Apps) if s.restart => "The apps were restarted",
            (Some(Decision::Done), Topic::Apps) => "The apps have quit",
            (Some(Decision::Done), Topic::Scan) => {
                "The scan is done. storage_overview has the new figures"
            }
        };
        let mut status =
            json!({ "suggested": when(s.at), "by": s.client.label(), "state": state });
        if topic != Topic::Scan {
            status["items"] = s.items.len().into();
        }
        let Some(a) = answer else { return status };
        status["decided"] = when(a.at).into();
        match (topic, a.decision) {
            (Topic::Cleanup, Decision::Done) => {
                status["cleaned_items"] = a.done.into();
                status["freed"] = size(a.freed).into();
            }
            (Topic::Apps, Decision::Allowed | Decision::Done) => {
                status["apps_that_quit"] = a.done.into();
                status["still_open"] = a.waiting.into();
                status["memory_they_used"] = memory(a.freed).into();
            }
            _ => {}
        }
        status
    }
}

fn row(node: &Node, folder: &Path, home: &Path) -> Value {
    let mut item = json!({
        "name": share::name(&node.name.to_string_lossy()),
        "size": size(node.sizes.on_disk),
        "kind": if node.is_dir() { "folder" } else { "file" },
    });
    if share::is_private(&folder.join(&node.name), home) {
        item["private"] = true.into();
    }
    if node.sizes.cloud_only > 0 {
        item["only_in_icloud"] = size(node.sizes.cloud_only).into();
    }
    item
}

/// The largest folders of a category. One that lies in a private folder stands for
/// all of that folder.
fn largest(top: &[(PathBuf, u64)], scan: &Scan, home: &Path) -> Value {
    let root = scan::display_path(&scan.root);
    let mut rows: Vec<(PathBuf, u64)> = Vec::new();
    for (path, bytes) in top {
        let public = share::public_part(path, home);
        if rows.iter().any(|(p, _)| *p == public) {
            continue;
        }
        let whole = public.strip_prefix(&root).ok().and_then(|p| scan.tree.at(p));
        let bytes = if public == *path { *bytes } else { whole.map_or(*bytes, |n| n.sizes.on_disk) };
        rows.push((public, bytes));
    }
    rows.iter()
        .take(5)
        .map(|(path, bytes)| json!({ "folder": share::shown(path, home), "size": size(*bytes) }))
        .collect()
}

fn averages(samples: &[LiveSample]) -> Value {
    let seconds: f64 = samples.iter().map(|s| s.seconds).sum();
    let share = |of: fn(&LiveSample) -> f64| {
        percent(samples.iter().map(|s| of(s) * s.seconds).sum::<f64>() / seconds)
    };
    let rate = |of: fn(&LiveSample) -> f64| speed(samples.iter().map(of).sum::<f64>() / seconds);
    let mean = |of: fn(&LiveSample) -> Option<f64>| {
        let known: Vec<f64> = samples.iter().filter_map(of).collect();
        (!known.is_empty()).then(|| known.iter().sum::<f64>() / known.len() as f64)
    };
    json!({
        "cpu": share(|s| s.cpu),
        "graphics": share(|s| s.gpu),
        "received": rate(|s| s.received),
        "sent": rate(|s| s.sent),
        "disk_read": rate(|s| s.read),
        "disk_written": rate(|s| s.written),
        "heat": mean(|s| s.celsius).map(celsius),
        "power": mean(|s| s.watts).map(watts),
        "battery": mean(|s| s.battery).map(|b| format!("{b:.0}%")),
    })
}

#[cfg(test)]
mod tests {
    use super::span;

    #[test]
    fn a_span_reads_like_a_person_would_say_it() {
        let told = [0, 59, 60, 240, 3_599, 3_600, 90_000, 172_799, 172_800, 604_800].map(span);
        let wanted = [
            "less than a minute", "less than a minute", "1 minute", "4 minutes", "59 minutes",
            "1 hour", "25 hours", "47 hours", "2 days", "7 days",
        ];
        assert_eq!(told, wanted);
    }
}
