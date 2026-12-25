//! The window: its state, the sidebar and the messages from background work.

mod chart;
mod cleanup;
mod feed;
mod files;
mod history;
mod live_pages;
mod login;
mod map;
mod memory_page;
mod overview;
mod power_pages;
mod settings_page;
mod shoot;
mod theme;
mod treemap;
mod work;

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, CentralPanel, Frame, Margin, Panel, ScrollArea, Ui, vec2};
use scan::Progress;
use shared::settings::Settings;
use store::Store;

use crate::data::Data;
use crate::format::{ago, count, size};
use crate::paths;
pub use shoot::Shoot;
use theme::{Status, theme};
use work::{Finds, Mail, Memory, Msg, Report, Task};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Map,
    Cleanup,
    Files,
    History,
    Live,
    Processor,
    Memory,
    Activity,
    Network,
    Battery,
    Sensors,
    Settings,
}

impl Page {
    /// The sidebar, in groups.
    const GROUPS: [(&'static str, &'static [Page]); 3] = [
        ("Storage", &[Page::Overview, Page::Map, Page::Cleanup, Page::Files, Page::History]),
        (
            "This Mac now",
            &[
                Page::Live,
                Page::Processor,
                Page::Memory,
                Page::Activity,
                Page::Network,
                Page::Battery,
                Page::Sensors,
            ],
        ),
        ("", &[Page::Settings]),
    ];

    fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Map => "Storage map",
            Page::Cleanup => "Clean up",
            Page::Files => "Redundant files",
            Page::History => "History",
            Page::Live => "Live",
            Page::Processor => "Processor",
            Page::Memory => "Memory",
            Page::Activity => "Disk activity",
            Page::Network => "Network",
            Page::Battery => "Battery",
            Page::Sensors => "Sensors",
            Page::Settings => "Settings",
        }
    }

    fn named(label: &str) -> Option<Page> {
        let mut all = Page::GROUPS.iter().flat_map(|(_, pages)| pages.iter().copied());
        all.find(|p| p.label() == label)
    }

    /// Shows figures that change all the time.
    fn is_live(self) -> bool {
        Page::GROUPS[1].1.contains(&self)
    }
}

/// The cleanup that waits for a yes.
struct Confirm {
    tasks: Vec<Task>,
    /// What will come free, once it is measured.
    frees: Option<u64>,
}

struct App {
    home: PathBuf,
    mail: Mail,
    rx: Receiver<Msg>,
    store: Option<Store>,
    page: Page,
    loading: bool,
    scanning: Option<Arc<Progress>>,
    error: Option<String>,
    data: Option<Arc<Data>>,
    /// Comes some time after the data.
    plan: Option<Arc<clean::Plan>>,
    full_access: bool,

    open_category: Option<scan::Category>,
    map_path: Vec<OsString>,
    ticked: HashSet<PathBuf>,
    /// Folders of this app that were cleaned since the scan.
    gone: HashSet<PathBuf>,

    finds: Option<Finds>,
    finding: Option<Arc<AtomicU64>>,
    files_tab: files::Tab,
    picked: HashSet<PathBuf>,

    memory: Option<Box<Memory>>,
    watch: Arc<AtomicBool>,
    growth: HashMap<String, memory::Growth>,
    growth_at: i64,
    samples: Vec<store::MemorySample>,
    quit: Option<(memory::App, bool)>,

    past: history::Past,

    feed: Arc<feed::Feed>,
    range: chart::Range,
    charted: chart::Past,
    settings: Settings,

    confirm: Option<Confirm>,
    cleaning: Option<(usize, Arc<AtomicU64>)>,
    report: Option<Report>,

    /// Only in the installed app, which holds the menu bar item.
    login: Option<login::Login>,
    shoot: Option<Shoot>,
}

pub fn run(shoot: Option<Shoot>) -> ExitCode {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Storage Manager")
            .with_inner_size(vec2(1120.0, 740.0))
            .with_min_inner_size(vec2(900.0, 640.0)),
        ..Default::default()
    };
    let done = eframe::run_native(
        "Storage Manager",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(App::new(&cc.egui_ctx, shoot)))
        }),
    );
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

impl App {
    fn new(ctx: &egui::Context, shoot: Option<Shoot>) -> App {
        let (tx, rx) = channel();
        let mail = Mail { tx, ctx: ctx.clone() };
        let home = paths::home();
        let watch = Arc::new(AtomicBool::new(false));
        mail.load(home.clone());
        mail.watch_memory(watch.clone());
        if let (Some(menu), None) = (paths::menu_app(), &shoot) {
            // Does nothing if the item is there already.
            let _ = std::process::Command::new("/usr/bin/open").arg("-g").arg(menu).spawn();
        }
        let (store, error) = match Store::open(&paths::database()) {
            Ok(store) => (Some(store), None),
            Err(e) => (None, Some(format!("The history could not be opened: {e}"))),
        };
        App {
            home,
            mail,
            rx,
            store,
            page: Page::Overview,
            loading: true,
            scanning: None,
            error,
            data: None,
            plan: None,
            full_access: paths::has_full_disk_access(),
            open_category: None,
            map_path: Vec::new(),
            ticked: HashSet::new(),
            gone: HashSet::new(),
            finds: None,
            finding: None,
            files_tab: files::Tab::Copies,
            picked: HashSet::new(),
            memory: None,
            watch,
            growth: HashMap::new(),
            growth_at: 0,
            samples: Vec::new(),
            quit: None,
            past: history::Past::default(),
            feed: feed::Feed::start(ctx.clone()),
            range: chart::Range::Now,
            charted: chart::Past::default(),
            settings: Settings::load(&paths::settings()),
            confirm: None,
            cleaning: None,
            report: None,
            login: login::Login::new(),
            shoot,
        }
    }

    fn start_scan(&mut self) {
        if self.scanning.is_none() {
            let progress = Arc::new(Progress::default());
            self.error = None;
            self.mail.scan(self.home.clone(), progress.clone());
            self.scanning = Some(progress);
        }
    }

    /// What the log says was cleaned after a scan. The scan may be from before
    /// the app was opened, and still list it.
    fn cleaned_since(&self, at: i64) -> HashSet<PathBuf> {
        const LAST: u32 = 5000;
        let log = self.store.as_ref().and_then(|s| s.cleanups(LAST).ok()).unwrap_or_default();
        log.into_iter()
            .filter(|c| c.at >= at && c.result.as_deref().is_some_and(work::was_cleaned))
            .map(|c| c.path.into())
            .collect()
    }

    fn show_data(&mut self, data: Arc<Data>) {
        self.plan = None;
        self.ticked.clear();
        self.gone = self.cleaned_since(data.saved.at);
        self.finds = None;
        self.picked.clear();
        self.past.stale = true;
        self.data = Some(data);
    }

    fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Loaded(data) => {
                    self.loading = false;
                    match data {
                        Some(data) => self.show_data(data),
                        // Without the access, macOS asks about one folder after
                        // the other. The person should know that first.
                        None if self.full_access => self.start_scan(),
                        None => {}
                    }
                }
                Msg::Scanned(result) => {
                    self.scanning = None;
                    match result {
                        Ok(data) => self.show_data(data),
                        Err(e) => self.error = Some(e),
                    }
                }
                Msg::Planned(plan) => {
                    let suggested = plan.items.iter().filter(|i| i.suggested);
                    let paths = suggested.map(|i| i.target.path.clone());
                    self.ticked = paths.filter(|p| !self.gone.contains(p)).collect();
                    self.plan = Some(Arc::new(plan));
                }
                Msg::Freed(bytes) => {
                    if let Some(c) = &mut self.confirm {
                        c.frees = Some(bytes);
                    }
                }
                Msg::Cleaned(report) => {
                    self.cleaning = None;
                    for (item, outcome) in &report.done {
                        if outcome.worked() {
                            self.gone.insert(item.target.path.clone());
                            self.ticked.remove(&item.target.path);
                            self.picked.remove(&item.target.path);
                        }
                    }
                    self.past.stale = true;
                    self.report = Some(report);
                }
                Msg::Found(finds) => {
                    self.finding = None;
                    self.finds = Some(finds);
                }
                Msg::Memory(m) => self.memory = Some(m),
            }
        }
    }

    /// Asks before anything goes.
    fn ask_to_clean(&mut self, tasks: Vec<Task>) {
        if tasks.is_empty() || self.cleaning.is_some() {
            return;
        }
        let folders: Vec<PathBuf> = tasks
            .iter()
            .filter(|t| t.item.verdict == clean::Verdict::Delete)
            .map(|t| t.item.target.path.clone())
            .collect();
        self.mail.measure(folders);
        self.confirm = Some(Confirm { tasks, frees: None });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.label(theme::strong("Storage Manager").size(15.0));
        ui.spacing_mut().item_spacing.y = 1.0;
        for (name, pages) in Page::GROUPS {
            ui.add_space(9.0);
            if !name.is_empty() {
                ui.label(theme::small(ui, name));
                ui.add_space(2.0);
            }
            for page in pages {
                self.page_button(ui, *page);
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            if let Some(progress) = self.scanning.clone() {
                if ui.button("Stop").clicked() {
                    progress.cancel.store(true, Relaxed);
                }
                let files = progress.files.load(Relaxed);
                let bytes = size(progress.bytes.load(Relaxed));
                ui.label(theme::small(ui, format!("{bytes} in {files} files")));
                ui.horizontal(|ui| {
                    theme::spinner(ui);
                    ui.label("Scanning");
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            } else {
                if ui.add_enabled(!self.loading, egui::Button::new("Scan again")).clicked() {
                    self.start_scan();
                }
                if let Some(data) = &self.data {
                    ui.label(theme::small(ui, format!("Scanned {}", ago(data.saved.at))));
                }
            }
        });
    }

    fn page_button(&mut self, ui: &mut Ui, page: Page) {
        const HEIGHT: f32 = 26.0;
        let on = self.page == page;
        let size = vec2(ui.available_width(), HEIGHT);
        let button = theme::choice(ui, page.label(), on).frame(on).min_size(size);
        let left = egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Min);
        let button =
            ui.allocate_ui_with_layout(size, left, |ui| ui.add(button.right_text(""))).inner;
        if button.clicked() {
            self.page = page;
        }
    }

    fn page(&mut self, ui: &mut Ui) {
        if let Some(error) = self.error.clone()
            && theme::notice(ui, Status::Warning, &error, Some("Dismiss"))
        {
            self.error = None;
        }
        match self.page {
            Page::History => return self.history_page(ui),
            Page::Live => return self.live_page(ui),
            Page::Processor => return self.processor_page(ui),
            Page::Memory => return self.memory_page(ui),
            Page::Activity => return self.activity_page(ui),
            Page::Network => return self.network_page(ui),
            Page::Battery => return self.battery_page(ui),
            Page::Sensors => return self.sensors_page(ui),
            Page::Settings => return self.settings_page(ui),
            Page::Overview | Page::Map | Page::Cleanup | Page::Files => {}
        }
        let Some(data) = self.data.clone() else {
            ui.add_space(120.0);
            ui.vertical_centered(|ui| {
                if self.scanning.is_some() || self.loading {
                    theme::spinner(ui);
                    ui.add_space(8.0);
                    ui.label(theme::strong("Looking at your disk").size(16.0));
                    ui.label(theme::small(ui, "A full scan takes under a minute. Nothing is changed."));
                    return;
                }
                if !self.full_access {
                    ui.label(theme::strong("Turn on Full Disk Access first").size(16.0));
                    ui.label(
                        "Without it the scan misses the data of many apps, and macOS asks you \
                         about one folder after the other. Open the app again afterwards.",
                    );
                    ui.add_space(8.0);
                    if theme::main_button(ui, "Open Settings", true) {
                        paths::open_full_disk_access_settings();
                    }
                }
                if ui.button("Scan this Mac").clicked() {
                    self.start_scan();
                }
            });
            return;
        };
        match self.page {
            Page::Overview => self.overview_page(ui, &data),
            Page::Map => self.map_page(ui, &data),
            Page::Cleanup => self.cleanup_page(ui),
            Page::Files => self.files_page(ui, &data),
            _ => {}
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        self.confirm_dialog(ctx);
        self.cleaning_dialog(ctx);
        self.report_dialog(ctx);
        self.quit_dialog(ctx);
    }

    fn cleaning_dialog(&mut self, ctx: &egui::Context) {
        let Some((items, removed)) = &self.cleaning else { return };
        theme::dialog(ctx, "cleaning", 320.0, |ui| {
            ui.vertical_centered(|ui| {
                theme::spinner(ui);
                ui.label(theme::strong(format!("Cleaning {}", count(*items, "item", "items"))));
                let files = removed.load(Relaxed);
                ui.label(theme::small(ui, format!("{files} files removed so far")));
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}

impl eframe::App for App {
    /// Also runs while the window is hidden, when nothing is drawn.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive();
        if let Some(page) = self.feed.wanted_page().and_then(|label| Page::named(&label)) {
            self.page = page;
        }
        let memory = matches!(self.page, Page::Memory | Page::Live) || self.memory.is_none();
        self.watch.store(memory, Relaxed);
        self.shoot_step(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.feed.shows(self.page);
        let side = Frame::new().fill(theme(ui).surface).inner_margin(Margin::same(12));
        Panel::left("pages").exact_size(178.0).resizable(false).frame(side).show(ui, |ui| {
            self.sidebar(ui);
        });
        let body = Frame::new().fill(theme(ui).page).inner_margin(Margin::same(18));
        CentralPanel::default().frame(body).show(ui, |ui| {
            // The map fits the window. The other pages scroll.
            if self.page == Page::Map && self.data.is_some() {
                self.page(ui);
            } else {
                ScrollArea::vertical().id_salt(self.page.label()).auto_shrink(false).show(ui, |ui| {
                    self.page(ui);
                });
            }
        });
        self.dialogs(&ui.ctx().clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::settings::Kind;

    #[test]
    fn menu_bar_items_lead_to_pages() {
        for kind in Kind::ALL {
            assert!(Page::named(kind.page()).is_some(), "{kind:?}");
        }
        assert_eq!(Page::named("Settings"), Some(Page::Settings));
        assert_eq!(Page::named("Nowhere"), None);
    }
}
