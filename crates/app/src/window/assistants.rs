//! AI assistants: who may ask what, who is connected, and what they suggest.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clean::{Item, Plan, Verdict};
use eframe::egui::{self, Align, Color32, Frame, Label, Layout, Margin, RichText, Ui};
use shared::assist::{self, APP_MOST, Answer, Choices, Client, Decision, Suggestion, Topic, plain};
use shared::settings::{Assistants, Level};

use super::memory_page::{self, can_quit};
use super::settings_page::option_row;
use super::theme::{self, Hue, Status, theme};
use super::{App, icons};
use crate::connect::{self, Look, State};
use crate::format::{ago, clock, count, date, memory, size};
use crate::paths;

const LOOK_EVERY: Duration = Duration::from_secs(5);
const QUESTIONS_SHOWN: usize = 5;

#[derive(Default)]
pub struct Page {
    pub look: Option<Look>,
    looked: Option<Instant>,
    pub ask: Option<Ask>,
    /// Shows the card at once, for its picture.
    pub in_view: bool,
    /// What assistants ask for, until the person answers.
    pub wishes: HashMap<Topic, Suggestion>,
    pub quit: Option<QuitWish>,
    /// Scans now because an assistant asked for it.
    scanning: bool,
    /// The cleanup list as it was saved for the assistants.
    choices: Option<Choices>,
    /// Shows only what was suggested.
    pub only: bool,
}

/// The question about apps that an assistant would quit, as it was when it opened.
pub struct QuitWish {
    id: String,
    restart: bool,
    /// With what the person ticked.
    apps: Vec<(memory::App, bool)>,
}

/// What was pressed on the card of a wish.
#[derive(PartialEq)]
enum Pressed {
    Nothing,
    Main,
    Other,
    Dismiss,
}

/// Seconds after which nobody waits for an answer any more.
fn too_old(topic: Topic) -> i64 {
    match topic {
        Topic::Cleanup => 7 * 86_400,
        Topic::Apps => 3600,
        Topic::Scan => 86_400,
    }
}

/// The dialog about a connection.
pub struct Ask {
    pub client: Client,
    pub step: Step,
}

pub enum Step {
    Question,
    Working,
    Done(Result<(), String>),
}

fn words(tool: &str) -> String {
    let mut text = tool.replace('_', " ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

fn symbol(client: Client) -> &'static str {
    if client == Client::ClaudeDesktop {
        "macwindow"
    } else {
        "terminal.fill"
    }
}

impl App {
    pub fn assistants_card(&mut self, ui: &mut Ui, a: &mut Assistants) {
        let t = theme(ui);
        if self.assist.in_view {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
        theme::section(ui, "AI assistants", "Ask Claude or Codex about this Mac");
        let mut on = a.on();
        let help = "They can ask what the app knows. They can't change anything by themselves";
        option_row(
            ui,
            "sparkles",
            t.hue(Hue::Violet),
            "Let assistants ask",
            help,
            |ui| {
                if theme::switch(ui, &mut on, "Let assistants ask").changed() {
                    a.level = if on { Level::Figures } else { Level::Off };
                }
            },
        );
        if !a.on() {
            return;
        }
        let help = match a.level {
            Level::Names => {
                "Not what is in Mail, Messages, photo libraries and other private places"
            }
            _ => "Sizes by category, load, and the names of apps. No names of files or folders",
        };
        option_row(
            ui,
            "eye.fill",
            t.hue(Hue::Violet),
            "What they may see",
            help,
            |ui| {
                let choices = [Level::Figures, Level::Names].map(|l| {
                    let name = if l == Level::Names {
                        "Also file names"
                    } else {
                        "Sizes only"
                    };
                    (name.to_string(), l == a.level)
                });
                match theme::segments(ui, &choices) {
                    Some(0) => a.level = Level::Figures,
                    Some(_) => a.level = Level::Names,
                    None => {}
                }
            },
        );
        let help = "It shows up under Clean up or Overview. You confirm it each time";
        option_row(
            ui,
            "lightbulb.fill",
            t.hue(Hue::Violet),
            "Let them suggest a cleanup or a scan",
            help,
            |ui| {
                theme::switch(ui, &mut a.suggest, "Let them suggest a cleanup or a scan");
            },
        );
        let help = "It shows up under Memory. You confirm it each time, and apps can ask to save";
        option_row(
            ui,
            "xmark.circle.fill",
            t.hue(Hue::Violet),
            "Let them suggest to quit apps",
            help,
            |ui| {
                theme::switch(ui, &mut a.apps, "Let them suggest to quit apps");
            },
        );
        ui.label(theme::small(
            ui,
            "What an assistant reads here goes to the company that runs it, such as Anthropic or OpenAI.",
        ));
        ui.add_space(8.0);
        self.look_at_assistants();
        let Some(look) = &self.assist.look else {
            theme::spinner(ui);
            return;
        };
        let server = connect::server();
        let mut pressed = None;
        for (client, state) in &look.clients {
            let last = look.asked.iter().find(|a| a.client == *client);
            let help = match (state, last) {
                (State::Missing, _) => "Not found on this Mac".into(),
                (State::Off, _) => "Not connected".into(),
                (State::Other, _) => "Connected to another copy of this app".into(),
                (State::On, None) => "It has not asked anything yet".into(),
                (State::On, Some(a)) => format!("Last asked {}", ago(a.at)),
            };
            option_row(
                ui,
                symbol(*client),
                t.accent(),
                client.label(),
                &help,
                |ui| match (&server, state) {
                    (_, State::Missing) => {}
                    (_, State::On) => {
                        if ui.button("Disconnect").clicked() {
                            pressed = Some((*client, true));
                        }
                        theme::status(ui, Status::Good, "Connected");
                    }
                    (Err(why), _) => drop(ui.label(theme::small(ui, *why))),
                    (Ok(_), State::Other) => {
                        if ui.button("Connect again…").clicked() {
                            pressed = Some((*client, false));
                        }
                    }
                    (Ok(_), State::Off) => {
                        if ui.button("Connect…").clicked() {
                            pressed = Some((*client, false));
                        }
                    }
                },
            );
        }
        if !look.asked.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(theme::strong("What they asked"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, "magnifyingglass", "Show the whole log in Finder") {
                        paths::reveal(&paths::from_assistants().join("log.jsonl"));
                    }
                });
            });
            for a in look.asked.iter().take(QUESTIONS_SHOWN) {
                let mut text = format!(
                    "{} {}   {}   {}",
                    date(a.at),
                    clock(a.at),
                    a.client.label(),
                    words(&a.tool)
                );
                if !a.about.is_empty() {
                    text += &format!("   {}", a.about);
                }
                if a.level == Level::Off {
                    text += "   (refused)";
                }
                ui.add(Label::new(theme::small(ui, text)).truncate());
            }
        }
        match pressed {
            Some((client, true)) => {
                self.assist.ask = Some(Ask {
                    client,
                    step: Step::Working,
                });
                self.mail.connect(client, self.home.clone(), None);
            }
            Some((client, false)) => {
                self.assist.ask = Some(Ask {
                    client,
                    step: Step::Question,
                });
            }
            None => {}
        }
    }

    /// The files of the assistants may be large, so they are read in the background.
    fn look_at_assistants(&mut self) {
        let fresh = self.assist.looked.is_some_and(|l| l.elapsed() < LOOK_EVERY);
        if !fresh && !self.pictures {
            self.assist.looked = Some(Instant::now());
            self.mail.look_at_assistants(self.home.clone());
        }
    }

    pub fn connected(&mut self, result: Result<(), String>) {
        self.assist.looked = None;
        if let Some(ask) = &mut self.assist.ask {
            ask.step = Step::Done(result);
        }
    }

    pub fn connect_dialog(&mut self, ctx: &egui::Context) {
        let Some(Ask { client, step }) = &self.assist.ask else {
            return;
        };
        let client = *client;
        let server = connect::server().unwrap_or_default();
        let (mut go, mut close) = (false, false);
        theme::dialog(ctx, "connect", 520.0, |ui| {
            let name = client.label();
            let how = connect::in_words(client, &server);
            match step {
                Step::Working => {
                    ui.vertical_centered(|ui| {
                        theme::spinner(ui);
                        ui.label(theme::strong(format!("Changing the settings of {name}")));
                    });
                    return;
                }
                Step::Question => {
                    ui.label(theme::display(format!("Connect {name}?"), 19.0));
                    ui.add_space(4.0);
                    ui.label(match client {
                        Client::ClaudeDesktop => {
                            "This adds the lines below to its settings file. A copy of the old file \
                             stays next to it."
                        }
                        _ => "This runs the command below, which adds the app to its settings.",
                    });
                    ui.add_space(4.0);
                    code(ui, &how);
                }
                Step::Done(Ok(())) => {
                    let on = self
                        .assist
                        .look
                        .as_ref()
                        .is_some_and(|l| l.clients.contains(&(client, State::On)));
                    ui.label(theme::display(
                        format!(
                            "{name} is {}",
                            if on { "connected" } else { "disconnected" }
                        ),
                        19.0,
                    ));
                    ui.add_space(4.0);
                    ui.label(match client {
                        Client::ClaudeDesktop => {
                            "Quit Claude and open it again, so that it reads its settings."
                        }
                        _ => "It counts for new sessions.",
                    });
                }
                Step::Done(Err(why)) => {
                    ui.label(theme::display("That did not work", 19.0));
                    ui.add_space(4.0);
                    ui.add(Label::new(why).wrap());
                    ui.add_space(4.0);
                    code(ui, &how);
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                match step {
                    Step::Question => go = theme::main_button(ui, "Connect", true),
                    _ => close = theme::main_button(ui, "Done", true),
                }
                if !matches!(step, Step::Done(Ok(()))) && ui.button("Copy").clicked() {
                    ui.ctx().copy_text(how);
                }
                if matches!(step, Step::Question) && ui.button("Cancel").clicked() {
                    close = true;
                }
                close |= ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
        });
        if close {
            self.assist.ask = None;
        } else if go && !self.pictures {
            self.assist.ask = Some(Ask {
                client,
                step: Step::Working,
            });
            self.mail.connect(client, self.home.clone(), Some(server));
        }
    }

    /// Saves the cleanup list for the assistants, without what is gone.
    pub fn save_choices(&mut self) {
        let Some(plan) = &self.plan else { return };
        let file = paths::last_plan();
        // With the same key as before, so that ids stay the same.
        let old = self.assist.choices.take().or_else(|| Choices::load(&file));
        let key = old.map_or_else(assist::new_key, |c| Ok(c.key));
        let saved = key.and_then(|key| {
            let choices = Choices::of(plan, &self.gone, key);
            if !self.pictures {
                choices.save(&file)?;
            }
            Ok(choices)
        });
        match saved {
            Ok(choices) => self.assist.choices = Some(choices),
            Err(e) => eprintln!("could not save the cleanup list: {e}"),
        }
    }

    pub fn take_suggestion(&mut self, topic: Topic, s: Suggestion) {
        let file = topic.answer_file(&paths::folder());
        let answered = Answer::load(&file).is_some_and(|a| a.id == s.id);
        let recent = (0..too_old(topic)).contains(&(store::now() - s.at));
        if self.settings.assistants.may(topic) && recent && !answered {
            if topic == Topic::Cleanup {
                self.assist.only = false;
            }
            self.assist.wishes.insert(topic, s);
        }
    }

    /// Drops what may not be asked any more, and what is done already.
    pub fn look_after_wishes(&mut self) {
        let may = self.settings.assistants;
        self.assist.wishes.retain(|topic, _| may.may(*topic));
        if !self.assist.wishes.contains_key(&Topic::Cleanup) {
            self.assist.only = false;
        }
        if !may.may(Topic::Apps) {
            self.assist.quit = None;
        }
        // Also if the person started the scan without looking at the wish.
        let scanned = self.data.as_ref().map(|d| d.saved.at);
        let wish = self.assist.wishes.get(&Topic::Scan);
        if wish.is_some_and(|s| scanned.is_some_and(|at| at >= s.at)) {
            self.answer(Topic::Scan, Decision::Done, 0, 0);
            self.assist.scanning = false;
        }
    }

    pub fn scan_failed(&mut self) {
        if std::mem::take(&mut self.assist.scanning) {
            self.answer(Topic::Scan, Decision::Failed, 0, 0);
        }
    }

    pub fn suggested(&self) -> HashSet<PathBuf> {
        let wish = self.assist.wishes.get(&Topic::Cleanup);
        match (wish, &self.plan, &self.assist.choices) {
            (Some(s), Some(plan), Some(choices)) => matching(s, choices, plan, &self.gone),
            _ => HashSet::new(),
        }
    }

    /// Made up from the real lists, to see the cards.
    pub fn suggest_for_a_picture(&mut self, topic: Topic) {
        let items = match topic {
            Topic::Cleanup => {
                let items = self.assist.choices.iter().flat_map(|c| &c.items);
                let can_go = items.filter(|c| c.refused.is_none());
                can_go.take(3).map(|c| c.id.clone()).collect()
            }
            Topic::Apps => {
                let apps = self.memory.iter().flat_map(|m| &m.apps);
                let names = apps.filter(|a| can_quit(a)).take(3);
                names.map(|a| plain(&a.name, APP_MOST)).collect()
            }
            Topic::Scan => Vec::new(),
        };
        let reason = match topic {
            Topic::Cleanup => {
                "These projects have not changed for months, and one command brings the folders back."
            }
            Topic::Apps => "They hold the most memory, and the Mac is moving memory to the disk.",
            Topic::Scan => "The last scan is some hours old, and free space changed since then.",
        };
        let wish = Suggestion {
            id: "picture".into(),
            at: store::now() + 60,
            client: Client::ClaudeCode,
            reason: reason.into(),
            items,
            restart: false,
        };
        self.assist.wishes.insert(topic, wish);
    }

    fn save_answer(&mut self, topic: Topic, answer: &Answer) {
        if !self.pictures
            && let Err(e) = answer.save(&topic.answer_file(&paths::folder()))
        {
            self.error = Some(format!("The answer could not be saved: {e}"));
        }
    }

    /// Ends a wish, and lets the assistant know what came of it.
    pub fn answer(&mut self, topic: Topic, decision: Decision, done: usize, freed: u64) {
        let Some(s) = self.assist.wishes.remove(&topic) else {
            return;
        };
        let answer = Answer {
            done,
            freed,
            ..Answer::new(s.id, decision)
        };
        self.save_answer(topic, &answer);
    }

    /// A wish with its buttons. Each of them only leads to a question or to the scan.
    fn wish_card(
        &self,
        ui: &mut Ui,
        title: String,
        detail: String,
        main: Option<&str>,
        other: Option<&str>,
    ) -> Pressed {
        let t = theme(ui);
        let mut pressed = Pressed::Nothing;
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::chip(ui, "lightbulb.fill", t.hue(Hue::Violet), 34.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Dismiss").clicked() {
                        pressed = Pressed::Dismiss;
                    }
                    if other.is_some_and(|text| ui.button(text).clicked()) {
                        pressed = Pressed::Other;
                    }
                    if main.is_some_and(|text| ui.button(text).clicked()) {
                        pressed = Pressed::Main;
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(theme::strong(title).size(14.0));
                        ui.add(Label::new(RichText::new(detail).color(t.ink2)).wrap());
                    });
                });
            });
        });
        pressed
    }

    /// Tells if the person wants to clean what was suggested. The question about that
    /// still follows.
    pub fn suggestion_card(&mut self, ui: &mut Ui, items: &[&Item]) -> bool {
        let Some(s) = self.assist.wishes.get(&Topic::Cleanup) else {
            return false;
        };
        let wanted = self.suggested();
        let frees = items
            .iter()
            .filter(|i| wanted.contains(&i.target.path))
            .map(|i| i.frees)
            .sum();
        let title = match wanted.len() {
            0 => format!("{} suggested something that can't go now", s.client.label()),
            n => format!(
                "{} suggests {}, {}",
                s.client.label(),
                count(n, "item", "items"),
                size(frees)
            ),
        };
        let only = self.assist.only;
        let show = if only { "Show all" } else { "Show only these" };
        let some = !wanted.is_empty();
        let pressed = self.wish_card(
            ui,
            title,
            says(s),
            some.then_some("Clean these…"),
            some.then_some(show),
        );
        match pressed {
            Pressed::Other => self.assist.only = !only,
            Pressed::Dismiss if some => self.answer(Topic::Cleanup, Decision::Declined, 0, 0),
            Pressed::Dismiss => self.answer(Topic::Cleanup, Decision::Failed, 0, 0),
            Pressed::Main | Pressed::Nothing => {}
        }
        pressed == Pressed::Main
    }

    pub fn scan_card(&mut self, ui: &mut Ui) {
        let Some(s) = self.assist.wishes.get(&Topic::Scan) else {
            return;
        };
        if self.scanning.is_some() {
            return;
        }
        let title = format!("{} suggests a new scan", s.client.label());
        let allowed = Answer::new(s.id.clone(), Decision::Allowed);
        match self.wish_card(ui, title, says(s), Some("Scan now"), None) {
            Pressed::Main if !self.pictures => {
                self.save_answer(Topic::Scan, &allowed);
                self.assist.scanning = true;
                self.start_scan();
            }
            Pressed::Dismiss => self.answer(Topic::Scan, Decision::Declined, 0, 0),
            _ => {}
        }
    }

    pub fn quit_card(&mut self, ui: &mut Ui) {
        let (Some(s), Some(m)) = (self.assist.wishes.get(&Topic::Apps), &self.memory) else {
            return;
        };
        let apps = apps_to_quit(s, &m.apps);
        let verb = if s.restart { "restart" } else { "quit" };
        let who = s.client.label();
        let title = match apps.len() {
            0 => format!("{who} suggested to {verb} what isn't open or can't be quit"),
            n => format!("{who} suggests to {verb} {}", count(n, "app", "apps")),
        };
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        let detail = match names.as_slice() {
            [] => says(s),
            names => format!("{}. {}", names.join(", "), says(s)),
        };
        let some = !apps.is_empty();
        match self.wish_card(ui, title, detail, some.then_some("Review…"), None) {
            Pressed::Main => self.open_quit_wish(),
            Pressed::Dismiss if some => self.answer(Topic::Apps, Decision::Declined, 0, 0),
            Pressed::Dismiss => self.answer(Topic::Apps, Decision::Failed, 0, 0),
            _ => {}
        }
    }

    pub fn open_quit_wish(&mut self) {
        if let (Some(s), Some(m)) = (self.assist.wishes.get(&Topic::Apps), &self.memory) {
            let apps = apps_to_quit(s, &m.apps);
            self.assist.quit = Some(QuitWish {
                id: s.id.clone(),
                restart: s.restart,
                apps: apps.into_iter().map(|a| (a, true)).collect(),
            });
        }
    }

    pub fn quit_wish_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut wish) = self.assist.quit.take() else {
            return;
        };
        let verb = if wish.restart { "Restart" } else { "Quit" };
        let (mut go, mut close) = (false, false);
        theme::dialog(ctx, "quit-wish", 400.0, |ui| {
            let ticked = wish.apps.iter().filter(|(_, on)| *on).count();
            let what = format!("{verb} {}", count(ticked, "app", "apps"));
            ui.label(theme::display(format!("{what}?"), 19.0));
            ui.add_space(4.0);
            ui.label("Each app can still ask you to save your work, as when you quit it yourself.");
            ui.add_space(6.0);
            for (app, on) in &mut wish.apps {
                ui.horizontal(|ui| {
                    ui.set_height(32.0);
                    theme::tick(ui, on, true, &app.name);
                    icons::file(ui, &app.path, 24.0);
                    ui.label(theme::strong(&app.name));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(theme::small(ui, memory(app.footprint)));
                    });
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                go = theme::main_button(ui, &what, ticked > 0);
                close =
                    ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
        });
        if go && !self.pictures {
            self.quit_wished(wish);
        } else if !close {
            self.assist.quit = Some(wish);
        }
    }

    /// Asks the ticked apps to quit, after the person confirmed it.
    fn quit_wished(&mut self, wish: QuitWish) {
        let ticked = wish.apps.iter().filter(|(_, on)| *on);
        let open: Vec<(i32, u64)> = ticked
            .filter_map(|(app, _)| Some((memory_page::quit(app, wish.restart)?, app.footprint)))
            .collect();
        if self
            .assist
            .wishes
            .get(&Topic::Apps)
            .is_some_and(|s| s.id == wish.id)
        {
            self.assist.wishes.remove(&Topic::Apps);
        }
        let mut answer = Answer::new(wish.id, Decision::Allowed);
        answer.waiting = open.len();
        if open.is_empty() {
            answer.decision = Decision::Failed;
            self.error = Some("The apps could not be asked to quit".into());
        }
        self.save_answer(Topic::Apps, &answer);
        if !open.is_empty() {
            let file = Topic::Apps.answer_file(&paths::folder());
            std::thread::spawn(move || {
                follow(
                    open,
                    answer,
                    memory_page::is_open,
                    memory_page::PATIENCE,
                    |a| {
                        let _ = a.save(&file);
                    },
                );
            });
        }
    }
}

fn says(s: &Suggestion) -> String {
    format!("It says: “{}”", s.reason)
}

/// Writes down which apps have quit, until all have or nobody waits any more.
fn follow(
    mut open: Vec<(i32, u64)>,
    mut answer: Answer,
    is_open: impl Fn(i32) -> bool,
    patience: Duration,
    save: impl Fn(&Answer),
) {
    let start = Instant::now();
    loop {
        std::thread::sleep((patience / 10).min(Duration::from_millis(300)));
        let before = open.len();
        open.retain(|(pid, bytes)| {
            let still = is_open(*pid);
            if !still {
                answer.done += 1;
                answer.freed += bytes;
            }
            still
        });
        answer.waiting = open.len();
        let over = open.is_empty() || start.elapsed() > patience;
        if over {
            answer.decision = Decision::Done;
        }
        if over || open.len() < before {
            save(&answer);
        }
        if over {
            return;
        }
    }
}

/// The open apps that an assistant named, as far as a person could quit them here. A
/// name that fits none of them means nothing.
fn apps_to_quit(s: &Suggestion, apps: &[memory::App]) -> Vec<memory::App> {
    let named = |a: &&memory::App| s.items.contains(&plain(&a.name, APP_MOST));
    apps.iter()
        .filter(|a| can_quit(a))
        .filter(named)
        .cloned()
        .collect()
}

/// What was suggested, as far as it is on the app's own list and may go. An id that
/// is not on that list means nothing, so a suggestion can't name anything else.
fn matching(
    s: &Suggestion,
    choices: &Choices,
    plan: &Plan,
    gone: &HashSet<PathBuf>,
) -> HashSet<PathBuf> {
    let named = choices.items.iter().filter(|c| s.items.contains(&c.id));
    let named: HashSet<&PathBuf> = named.map(|c| &c.path).collect();
    let can_go = |i: &&Item| {
        let path = &i.target.path;
        !matches!(i.verdict, Verdict::Refuse(_)) && named.contains(path) && !gone.contains(path)
    };
    plan.items
        .iter()
        .filter(can_go)
        .map(|i| i.target.path.clone())
        .collect()
}

/// Text to copy, as it is.
fn code(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    Frame::new()
        .fill(t.track)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let color: Color32 = t.ink;
            ui.add(Label::new(RichText::new(text).monospace().size(11.5).color(color)).wrap());
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_tools_read_well() {
        assert_eq!(words("list_folder"), "List folder");
        assert_eq!(words(""), "");
        assert_eq!(words("é"), "é");
    }

    #[test]
    fn only_open_apps_of_the_person_can_be_named() {
        let app = |name: &str, path: &str| memory::App {
            name: name.into(),
            path: path.into(),
            is_app: true,
            processes: Vec::new(),
            footprint: 5,
        };
        let open = [
            app("Slack", "/Applications/Slack.app"),
            app("Notes\u{200b}", "/System/Applications/Notes.app"),
            app("Finder", "/System/Library/CoreServices/Finder.app"),
            app("Storage Manager", "/Applications/Storage Manager.app"),
            app("Mail", "/System/Applications/Mail.app"),
        ];
        let names = [
            "Slack",
            "Notes",
            "Finder",
            "Storage Manager",
            "Not open",
            "/",
            "*",
            "",
        ];
        let s = Suggestion {
            id: "1".into(),
            at: 0,
            client: Client::Other,
            reason: String::new(),
            items: names.map(String::from).to_vec(),
            restart: false,
        };
        let found = apps_to_quit(&s, &open);
        let found: Vec<&str> = found.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(found, ["Slack", "Notes\u{200b}"]);
    }

    #[test]
    fn the_answer_tells_which_apps_have_quit() {
        let told = std::cell::RefCell::new(Vec::new());
        let looks = std::cell::Cell::new(0);
        // The first app quits at the third look. The second one never does.
        let is_open = |pid: i32| {
            looks.set(looks.get() + i32::from(pid == 1));
            pid == 2 || looks.get() < 3
        };
        let answer = Answer::new("1".into(), Decision::Allowed);
        let wait = Duration::from_millis(100);
        follow(vec![(1, 70), (2, 30)], answer, is_open, wait, |a| {
            told.borrow_mut()
                .push((a.decision, a.done, a.waiting, a.freed));
        });
        let wanted = [(Decision::Allowed, 1, 1, 70), (Decision::Done, 1, 1, 70)];
        assert_eq!(told.into_inner(), wanted);
    }

    #[test]
    fn a_suggestion_only_picks_from_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let home = clean::true_path(dir.path()).unwrap();
        let item = |name: &str| {
            std::fs::write(home.join(name), name).unwrap();
            clean::item_for_choice(&home.join(name), &home, 4, name.into()).unwrap()
        };
        let mut plan = Plan {
            items: vec![item("a"), item("b"), item("busy"), item("gone")],
        };
        let key = [7; 32];
        let choices = Choices::of(&plan, &HashSet::new(), key);
        let gone = HashSet::from([home.join("gone")]);
        // A program that started since then uses it.
        plan.items[2].verdict = Verdict::Refuse(clean::Refusal::InUse);
        let mut s = Suggestion {
            id: "1".into(),
            at: 0,
            client: Client::Other,
            reason: String::new(),
            items: choices.items.iter().map(|c| c.id.clone()).collect(),
            restart: false,
        };
        let found = matching(&s, &choices, &plan, &gone);
        assert_eq!(found, HashSet::from([home.join("a"), home.join("b")]));
        let path = home.join("a").display().to_string();
        s.items = vec![
            path,
            "a".into(),
            "".into(),
            "*".into(),
            assist::id_of(&home.join("a"), &[8; 32]),
        ];
        assert!(matching(&s, &choices, &plan, &gone).is_empty());
    }
}
