//! The window: its state, the sidebar and the messages from background work.

mod cleanup;
mod files;
mod history;
mod login;
mod map;
mod memory_page;
mod overview;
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
    Memory,
    History,
}

impl Page {
    pub const ALL: [Page; 6] =
        [Page::Overview, Page::Map, Page::Cleanup, Page::Files, Page::Memory, Page::History];

    fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Map => "Storage map",
            Page::Cleanup => "Clean up",
            Page::Files => "Redundant files",
            Page::Memory => "Memory",
            Page::History => "History",
        }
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
            .with_min_inner_size(vec2(860.0, 560.0)),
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

    fn show_data(&mut self, data: Arc<Data>) {
        self.plan = None;
        self.ticked.clear();
        self.gone.clear();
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
                    self.ticked = suggested.map(|i| i.target.path.clone()).collect();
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
        ui.add_space(10.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        for page in Page::ALL {
            let on = self.page == page;
            let button = theme::choice(ui, page.label(), on)
                .frame(on)
                .min_size(vec2(ui.available_width(), 28.0));
            let left = egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Min);
            let clicked = ui
                .allocate_ui_with_layout(vec2(ui.available_width(), 28.0), left, |ui| {
                    ui.add(button.right_text(""))
                })
                .inner
                .clicked();
            if clicked {
                self.page = page;
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            if let Some(login) = &mut self.login {
                if let Err(e) = login.checkbox(ui) {
                    self.error = Some(e);
                }
                ui.add_space(8.0);
            }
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

    fn page(&mut self, ui: &mut Ui) {
        if let Some(error) = self.error.clone() {
            if theme::notice(ui, Status::Warning, &error, Some("Dismiss")) {
                self.error = None;
            }
        }
        match self.page {
            Page::Memory => return self.memory_page(ui),
            Page::History => return self.history_page(ui),
            _ => {}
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
            Page::Memory | Page::History => {}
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
        self.watch.store(self.page == Page::Memory || self.memory.is_none(), Relaxed);
        self.shoot_step(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {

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
