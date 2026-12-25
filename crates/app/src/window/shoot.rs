//! Takes a picture of every page, to check the design without a person at the
//! screen. Run `cargo run -p storage-manager --features shoot -- --shoot FOLDER`, with
//! `scan` at the end to scan first, or with names such as `battery` and `clean-up` for
//! the pictures of some pages. The installed app can't do this.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use eframe::egui::{ColorImage, Context, Theme, ViewportCommand};

use shared::assist::{Asked, Client, Topic};
use shared::settings::{Assistants, Level};

use super::assistants::{Ask, Step};
use super::chart::Range;
use super::files::Tab;
use super::{App, Page};
use crate::connect::{Look, State};

pub struct Shoot {
    folder: PathBuf,
    scan_first: bool,
    /// The names of pages. All of them if it is empty.
    only: Vec<String>,
    step: usize,
    /// Frames since the step began, so that the layout settles.
    frames: u32,
    asked: bool,
    saved: Arc<AtomicUsize>,
}

impl Shoot {
    #[cfg_attr(not(feature = "shoot"), allow(dead_code))]
    pub fn new(folder: PathBuf, mut words: Vec<String>) -> Shoot {
        let all = words.len();
        words.retain(|w| w != "scan");
        let scan_first = words.len() < all;
        Shoot {
            folder,
            scan_first,
            only: words,
            step: 0,
            frames: 0,
            asked: false,
            saved: Arc::default(),
        }
    }
}

const SETTLE: u32 = 12;

/// What a picture shows, apart from the pages as they open.
#[derive(Clone, Copy)]
enum Shot {
    Page(Page),
    OpenCategory,
    Home,
    Question,
    Quit,
    Files(Tab),
    Report,
    Past(Page),
    Assistants,
    Connect,
    Suggested(Topic),
    QuitWish,
}

/// Each of them in dark and in light.
const SHOTS: [Shot; 29] = [
    Shot::Page(Page::Overview),
    Shot::Page(Page::Map),
    Shot::Page(Page::Cleanup),
    Shot::Page(Page::Files),
    Shot::Page(Page::History),
    Shot::Page(Page::Live),
    Shot::Page(Page::Processor),
    Shot::Page(Page::Memory),
    Shot::Page(Page::Activity),
    Shot::Page(Page::Network),
    Shot::Page(Page::Battery),
    Shot::Page(Page::Sensors),
    Shot::Page(Page::Settings),
    Shot::OpenCategory,
    Shot::Home,
    Shot::Question,
    Shot::Quit,
    Shot::Files(Tab::Old),
    Shot::Files(Tab::Leftovers),
    Shot::Report,
    Shot::Past(Page::Processor),
    Shot::Past(Page::Network),
    Shot::Past(Page::Battery),
    Shot::Assistants,
    Shot::Connect,
    Shot::Suggested(Topic::Cleanup),
    Shot::Suggested(Topic::Apps),
    Shot::Suggested(Topic::Scan),
    Shot::QuitWish,
];
const PICTURES: usize = 2 * SHOTS.len();

fn file_name(page: Page) -> String {
    page.label().replace(' ', "-").to_lowercase()
}

fn save(path: &Path, image: &ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, image.width() as u32, image.height() as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(image.as_raw())?;
    Ok(())
}

impl App {
    /// Sets the window up for a picture, and gives its name.
    fn shoot_set(&mut self, ctx: &Context, step: usize) -> String {
        let shot = SHOTS[step % SHOTS.len()];
        let mode = if step < SHOTS.len() {
            Theme::Dark
        } else {
            Theme::Light
        };
        ctx.set_theme(mode);
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        self.confirm = None;
        self.report = None;
        self.quit = None;
        self.open_category = None;
        self.files_tab = Tab::Copies;
        self.range = Range::Now;
        self.assist = super::assistants::Page::default();
        self.settings.assistants = Assistants::default();
        match shot {
            Shot::Page(page) => {
                self.page = page;
                self.map_path.clear();
            }
            Shot::Quit => {
                self.page = Page::Memory;
                // Only shows the question. Nothing here answers it.
                let mut apps = self.memory.iter().flat_map(|m| m.apps.iter());
                self.quit = apps
                    .find(|a| super::memory_page::can_quit(a))
                    .cloned()
                    .map(|a| (a, true));
            }
            Shot::Past(page) => {
                self.page = page;
                self.range = Range::Day;
            }
            Shot::OpenCategory => {
                self.page = Page::Overview;
                self.open_category = Some(scan::Category::Caches);
            }
            Shot::Home => {
                let home = self.home.clone();
                self.show_in_map(&home);
            }
            Shot::Question => {
                self.page = Page::Cleanup;
                let tasks = self.plan.as_ref().map(|p| {
                    let left = |i: &&clean::Item| self.ticked.contains(&i.target.path);
                    let some = p.items.iter().any(|i| left(&i));
                    let items = p.items.iter().filter(|i| left(i) || !some).take(4).cloned();
                    items
                        .map(|item| super::Task { item, keeps: None })
                        .collect()
                });
                // Only shows the question. Nothing here answers it.
                self.confirm = Some(super::Confirm {
                    tasks: tasks.unwrap_or_default(),
                    frees: Some(1_234_567_890),
                });
            }
            Shot::Files(tab) => {
                self.page = Page::Files;
                self.files_tab = tab;
            }
            Shot::Assistants | Shot::Connect => {
                self.page = Page::Settings;
                self.settings.assistants.level = Level::Names;
                let asked = |minutes: i64, tool: &str, about: &str| Asked {
                    at: store::now() - 60 * minutes,
                    client: Client::ClaudeCode,
                    tool: tool.into(),
                    level: Level::Names,
                    about: about.into(),
                };
                // Made up. Nothing looked at the settings of real assistants.
                self.assist.look = Some(Look {
                    clients: vec![
                        (Client::ClaudeDesktop, State::Missing),
                        (Client::ClaudeCode, State::On),
                        (Client::Codex, State::Off),
                    ],
                    asked: vec![
                        asked(4, "cleanup_candidates", ""),
                        asked(5, "list_folder", "~/Movies"),
                        asked(5, "storage_overview", ""),
                    ],
                });
                self.assist.in_view = true;
                if matches!(shot, Shot::Connect) {
                    let client = if mode == Theme::Dark { Client::Codex } else { Client::ClaudeDesktop };
                    self.assist.ask = Some(Ask { client, step: Step::Question });
                }
            }
            Shot::Suggested(topic) => {
                self.page = Page::named(topic.page()).unwrap_or(Page::Overview);
                self.settings.assistants.level = Level::Names;
                self.settings.assistants.apps = true;
                self.save_choices();
                self.suggest_for_a_picture(topic);
                self.assist.only = topic == Topic::Cleanup && mode == Theme::Light;
            }
            Shot::QuitWish => {
                self.page = Page::Memory;
                self.settings.assistants.level = Level::Names;
                self.settings.assistants.apps = true;
                self.suggest_for_a_picture(Topic::Apps);
                self.open_quit_wish();
            }
            Shot::Report => {
                self.page = Page::Cleanup;
                // Made up, to see the dialog. Nothing was cleaned.
                let items = self
                    .plan
                    .iter()
                    .flat_map(|p| p.items.iter().take(3).cloned());
                let outcomes = [
                    clean::Outcome::Deleted { files: 10, left: 0 },
                    clean::Outcome::Deleted { files: 10, left: 2 },
                    clean::Outcome::Failed("The disk said no".into()),
                ];
                self.report = Some(super::Report {
                    done: items.zip(outcomes).collect(),
                    freed: 1 << 30,
                });
            }
        }
        let mode = if mode == Theme::Dark { "dark" } else { "light" };
        format!("{step:02}-{mode}-{}.png", file_name(self.page))
    }

    pub fn shoot_step(&mut self, ctx: &Context) {
        let Some(mut shoot) = self.shoot.take() else {
            return;
        };
        if shoot.scan_first && !self.loading {
            shoot.scan_first = false;
            self.start_scan();
        }
        self.feed.all.store(true, Relaxed);
        let enough = |live: &super::feed::Live| live.past.len() > 12 && live.usage.seconds > 0.0;
        let ready = self.plan.is_some()
            && self.memory.is_some()
            && self.scanning.is_none()
            && enough(&self.feed.live());
        // Comparing files takes long, and one page needs it.
        let search = shoot.only.is_empty() || shoot.only.contains(&file_name(Page::Files));
        if ready
            && search
            && self.finds.is_none()
            && self.finding.is_none()
            && let Some(data) = self.data.clone()
        {
            self.start_finds(&data);
        }
        if !ready || (search && self.finds.is_none()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            self.shoot = Some(shoot);
            return;
        }
        ctx.request_repaint();
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        if shoot.step >= PICTURES {
            // Leave once every picture is on the disk.
            if shoot.saved.load(Relaxed) >= PICTURES {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            self.shoot = Some(shoot);
            return;
        }
        let name = self.shoot_set(ctx, shoot.step);
        if !shoot.only.is_empty() && !shoot.only.contains(&file_name(self.page)) {
            shoot.step += 1;
            shoot.saved.fetch_add(1, Relaxed);
            self.shoot = Some(shoot);
            return;
        }
        shoot.frames += 1;
        if shoot.frames >= SETTLE && !shoot.asked {
            shoot.asked = true;
            let path = shoot.folder.join(name);
            let saved = shoot.saved.clone();
            ctx.request_screenshot(move |image| {
                if let Err(e) = save(&path, &image) {
                    eprintln!("{}: {e}", path.display());
                }
                saved.fetch_add(1, Relaxed);
            });
        }
        if shoot.saved.load(Relaxed) > shoot.step {
            shoot.step += 1;
            shoot.frames = 0;
            shoot.asked = false;
        }
        self.shoot = Some(shoot);
    }
}
