//! The window: its state, the sidebar and the messages from background work.

mod assistants;
mod chart;
mod cleanup;
mod disk;
mod feed;
mod files;
mod history;
mod icons;
mod live_pages;
mod login;
mod map;
mod memory_page;
mod overview;
mod paint;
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

use eframe::egui::{
    self, Align, CentralPanel, Frame, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Ui,
    UiBuilder, ViewportCommand, vec2,
};
use scan::Progress;
use shared::assist::{Decision, Topic};
use shared::settings::Settings;
use store::Store;

use crate::data::Data;
use crate::format::{ago, count, percent, size, speed};
use crate::paths;
use disk::Family;
pub use shoot::Shoot;
use theme::{Hue, Status, theme};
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
        (
            "Storage",
            &[
                Page::Overview,
                Page::Map,
                Page::Cleanup,
                Page::Files,
                Page::History,
            ],
        ),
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

    fn symbol(self) -> &'static str {
        match self {
            Page::Overview => "chart.pie.fill",
            Page::Map => "rectangle.3.group.fill",
            Page::Cleanup => "sparkles",
            Page::Files => "doc.on.doc.fill",
            Page::History => "clock.arrow.circlepath",
            Page::Live => "waveform.path.ecg",
            Page::Processor => "cpu.fill",
            Page::Memory => "memorychip.fill",
            Page::Activity => "internaldrive.fill",
            Page::Network => "network",
            Page::Battery => "battery.100percent",
            Page::Sensors => "thermometer.medium",
            Page::Settings => "gearshape.fill",
        }
    }

    /// Each figure of the Mac has one color everywhere.
    fn hue(self) -> Hue {
        match self {
            Page::Memory => Hue::Aqua,
            Page::Activity => Hue::Yellow,
            Page::Network => Hue::Magenta,
            Page::Battery => Hue::Green,
            Page::Sensors => Hue::Red,
            _ => Hue::Blue,
        }
    }

    fn named(label: &str) -> Option<Page> {
        let mut all = Page::GROUPS
            .iter()
            .flat_map(|(_, pages)| pages.iter().copied());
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

    /// The page that was drawn last, and if it had something to show.
    shown: Option<(Page, bool)>,

    open_category: Option<scan::Category>,
    /// The part of the disk that the pointer is on.
    lit: Option<Family>,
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
    /// Closes the window after the cleanup that runs now.
    leaving: bool,

    /// Only in the installed app, which holds the menu bar item.
    login: Option<login::Login>,
    assist: assistants::Page,
    shoot: Option<Shoot>,
    /// Only takes pictures, so it must not save or change anything.
    pictures: bool,
}

pub fn run(shoot: Option<Shoot>) -> ExitCode {
    // The window for pictures looks like the real one. It must not do anything
    // if somebody clicks in it, so clicks go to what is behind it.
    let real = shoot.is_none();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if real {
                "Storage Manager"
            } else {
                "Taking pictures"
            })
            // An empty one leaves the icon of the app in the Dock as it is.
            .with_icon(egui::IconData::default())
            .with_active(real)
            .with_mouse_passthrough(!real)
            .with_inner_size(vec2(1180.0, 800.0))
            .with_min_inner_size(vec2(980.0, 690.0))
            // The pages reach up to the top, with only the three buttons over them.
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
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
        let mail = Mail {
            tx,
            ctx: ctx.clone(),
        };
        let home = paths::home();
        let watch = Arc::new(AtomicBool::new(false));
        mail.load(home.clone());
        mail.watch_memory(watch.clone());
        if let (Some(menu), None) = (paths::menu_app(), &shoot) {
            // Does nothing if the item is there already.
            let _ = std::process::Command::new("/usr/bin/open")
                .arg("-g")
                .arg(menu)
                .spawn();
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
            shown: None,
            open_category: None,
            lit: None,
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
            leaving: false,
            login: login::Login::new(),
            assist: assistants::Page::default(),
            pictures: shoot.is_some(),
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
        let log = self
            .store
            .as_ref()
            .and_then(|s| s.cleanups(LAST).ok())
            .unwrap_or_default();
        log.into_iter()
            .filter(|c| c.at >= at && c.worked())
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
                        Err(e) => {
                            self.error = Some(e);
                            self.scan_failed();
                        }
                    }
                }
                Msg::Planned(plan) => {
                    let suggested = plan.items.iter().filter(|i| i.suggested);
                    let paths = suggested.map(|i| i.target.path.clone());
                    self.ticked = paths.filter(|p| !self.gone.contains(p)).collect();
                    self.plan = Some(Arc::new(plan));
                    self.save_choices();
                }
                Msg::Freed(bytes) => {
                    if let Some(c) = &mut self.confirm {
                        c.frees = Some(bytes);
                    }
                }
                Msg::Cleaned(report) => {
                    self.cleaning = None;
                    let suggested = self.suggested();
                    let (mut tried, mut cleaned, mut frees) = (0, 0, 0);
                    for (item, outcome) in &report.done {
                        let was_suggested = suggested.contains(&item.target.path);
                        tried += usize::from(was_suggested);
                        if outcome.worked() {
                            if was_suggested {
                                cleaned += 1;
                                frees += item.frees;
                            }
                            self.gone.insert(item.target.path.clone());
                            self.ticked.remove(&item.target.path);
                            self.picked.remove(&item.target.path);
                        }
                    }
                    if tried > 0 {
                        let decision = if cleaned > 0 {
                            Decision::Done
                        } else {
                            Decision::Failed
                        };
                        // Not what else went at the same time.
                        let freed = report.freed.min(frees);
                        self.answer(Topic::Cleanup, decision, cleaned, freed);
                    }
                    self.save_choices();
                    self.past.stale = true;
                    self.report = Some(report);
                }
                Msg::Found(finds) => {
                    self.finding = None;
                    self.finds = Some(finds);
                }
                Msg::Memory(m) => self.memory = Some(m),
                Msg::Looked(look) => self.assist.look = Some(look),
                Msg::Connected(result) => self.connected(result),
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
        // Room for the buttons of the window.
        ui.add_space(34.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let values = self.values_now();
        for (name, pages) in Page::GROUPS {
            if name.is_empty() {
                ui.add_space(8.0);
            } else {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(theme::strong(name).size(11.0).color(theme(ui).ink3));
                });
                ui.add_space(3.0);
            }
            for page in pages {
                let value = values
                    .iter()
                    .find(|(p, _)| p == page)
                    .map_or("", |(_, v)| v);
                self.page_button(ui, *page, value);
            }
        }
        let area = ui.max_rect();
        let height = if self.data.is_some() || self.scanning.is_some() {
            80.0
        } else {
            52.0
        };
        let place = Rect::from_min_max(egui::pos2(area.left(), area.bottom() - height), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| self.disk_status(ui));
    }

    /// Figures next to the names of the live pages.
    fn values_now(&self) -> Vec<(Page, String)> {
        let mut out: Vec<(Page, String)> = self
            .assist
            .wishes
            .keys()
            .filter_map(|topic| Some((Page::named(topic.page())?, "Suggestion".into())))
            .collect();
        let live = self.feed.live();
        let Some(p) = live.past.back() else {
            return out;
        };
        // These are not read every time.
        let last =
            |value: fn(&feed::Point) -> Option<f64>| live.past.iter().rev().take(8).find_map(value);
        // A page shows the first one that is for it.
        out.extend([
            (Page::Processor, percent(p.cpu)),
            (Page::Memory, percent(p.memory)),
            (Page::Activity, speed(p.read + p.written)),
            (Page::Network, speed(p.received + p.sent)),
        ]);
        out.extend(last(|p| p.battery).map(|b| (Page::Battery, format!("{b:.0}%"))));
        out.extend(last(|p| p.celsius).map(|c| (Page::Sensors, crate::format::celsius(c))));
        out
    }

    fn page_button(&mut self, ui: &mut Ui, page: Page, value: &str) {
        let t = theme(ui);
        let on = self.page == page;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, page.label()));
        if on || response.hovered() {
            let fill = if on {
                t.raised
            } else {
                t.raised.gamma_multiply(0.5)
            };
            ui.painter().rect_filled(rect, 8, fill);
        }
        let color = if on || page.is_live() {
            t.hue(page.hue())
        } else {
            t.ink2
        };
        icons::paint(
            ui,
            page.symbol(),
            rect.left_center() + vec2(20.0, 0.0),
            13.0,
            color,
        );
        let font = if on {
            theme::bold_font(13.0)
        } else {
            egui::FontId::proportional(13.0)
        };
        let ink = if on || response.hovered() {
            t.ink
        } else {
            t.ink2
        };
        let at = rect.left_center() + vec2(38.0, 0.0);
        ui.painter()
            .text(at, egui::Align2::LEFT_CENTER, page.label(), font, ink);
        let at = rect.right_center() - vec2(10.0, 0.0);
        ui.painter().text(
            at,
            egui::Align2::RIGHT_CENTER,
            value,
            egui::FontId::proportional(11.0),
            t.ink3,
        );
        if response.clicked() {
            self.page = page;
        }
    }

    /// The disk at the bottom of the sidebar, with the scan.
    fn disk_status(&mut self, ui: &mut Ui) {
        let t = theme(ui);
        let frame = Frame::new()
            .fill(if t.dark { t.card } else { t.page })
            .stroke(egui::Stroke::new(1.0, t.line))
            .corner_radius(12)
            .inner_margin(Margin::symmetric(12, 11));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if let Some(progress) = self.scanning.clone() {
                    let bytes = progress.bytes.load(Relaxed);
                    ui.horizontal(|ui| {
                        ui.label(theme::strong("Scanning"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::icon_button(ui, "xmark", "Stop the scan") {
                                progress.cancel.store(true, Relaxed);
                            }
                        });
                    });
                    let share = scanned_share(bytes);
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
                    paint::capsule(ui.painter(), rect, share, t.accent(), t.track);
                    let files = progress.files.load(Relaxed);
                    ui.label(theme::small(
                        ui,
                        format!("{} in {files} files", size(bytes)),
                    ));
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(200));
                    return;
                }
                let free = scan::volume::free_now().unwrap_or(0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    theme::figure(ui, &size(free), 15.0);
                    ui.label(RichText::new("free").color(t.ink2));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.loading {
                            theme::spinner(ui);
                        } else if theme::icon_button(ui, "arrow.clockwise", "Scan the disk again") {
                            self.start_scan();
                        }
                    });
                });
                if let Some(data) = &self.data {
                    families_bar(ui, data);
                    ui.label(theme::small(ui, format!("Scanned {}", ago(data.saved.at))));
                }
            });
        });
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
            return self.first_look(ui);
        };
        match self.page {
            Page::Overview => self.overview_page(ui, &data),
            Page::Map => self.map_page(ui, &data),
            Page::Cleanup => self.cleanup_page(ui),
            Page::Files => self.files_page(ui, &data),
            _ => {}
        }
    }

    /// What stands on the storage pages before there is a scan.
    fn first_look(&mut self, ui: &mut Ui) {
        const SIDE: f32 = 240.0;
        ui.add_space((ui.available_height() / 2.0 - 230.0).max(20.0));
        ui.vertical_centered(|ui| {
            let t = theme(ui);
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(SIDE), Sense::hover());
            let (p, center) = (ui.painter(), rect.center());
            paint::glow(p, center, egui::Vec2::splat(SIDE * 0.7), t.accent(), 0.16);
            if let Some(progress) = &self.scanning {
                let bytes = progress.bytes.load(Relaxed);
                paint::ring(
                    p,
                    center,
                    SIDE * 0.42,
                    16.0,
                    scanned_share(bytes),
                    t.accent(),
                    t.track,
                );
                disk::middle_text(ui, center, SIDE * 0.6, "Looked at", &size(bytes), "so far");
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
            } else {
                paint::ring(p, center, SIDE * 0.42, 16.0, 0.0, t.accent(), t.track);
                icons::paint(ui, "internaldrive.fill", center, 54.0, t.accent());
            }
            ui.add_space(14.0);
            if self.scanning.is_some() || self.loading {
                ui.label(theme::display("Looking at your disk", 20.0));
                let text = "A full scan takes under a minute. Nothing is changed.";
                ui.label(RichText::new(text).color(t.ink2));
                return;
            }
            if self.full_access {
                ui.label(theme::display("See where your space went", 20.0));
                ui.add_space(8.0);
            } else {
                ui.label(theme::display("Turn on Full Disk Access first", 20.0));
                let text = "Without it the scan misses the data of many apps, and macOS asks you \
                            about one folder after the other. Open the app again afterwards.";
                ui.scope(|ui| {
                    ui.set_max_width(460.0);
                    ui.label(RichText::new(text).color(t.ink2));
                });
                ui.add_space(8.0);
                if theme::main_button(ui, "Open Settings", true) {
                    paths::open_full_disk_access_settings();
                }
                ui.add_space(4.0);
            }
            if ui.button("Scan this Mac").clicked() {
                self.start_scan();
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        self.confirm_dialog(ctx);
        self.cleaning_dialog(ctx);
        self.report_dialog(ctx);
        self.quit_dialog(ctx);
        self.quit_wish_dialog(ctx);
        self.connect_dialog(ctx);
    }

    fn cleaning_dialog(&mut self, ctx: &egui::Context) {
        let Some((items, removed)) = &self.cleaning else {
            return;
        };
        theme::dialog(ctx, "cleaning", 320.0, |ui| {
            ui.vertical_centered(|ui| {
                theme::spinner(ui);
                ui.label(theme::strong(format!(
                    "Cleaning {}",
                    count(*items, "item", "items")
                )));
                let files = removed.load(Relaxed);
                ui.label(theme::small(ui, format!("{files} files removed so far")));
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if self.shoot.is_some() {
            input.events.clear();
        }
    }

    /// Also runs while the window is hidden, when nothing is drawn.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive();
        // The log needs the result of a cleanup, so the window waits for it.
        if self.cleaning.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.leaving = true;
        } else if self.leaving && self.cleaning.is_none() {
            self.leaving = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if let Some(page) = self
            .feed
            .wanted_page()
            .and_then(|label| Page::named(&label))
        {
            self.page = page;
        }
        for (topic, suggestion) in self.feed.suggestions() {
            self.take_suggestion(topic, suggestion);
        }
        self.look_after_wishes();
        let memory = matches!(self.page, Page::Memory | Page::Live) || self.memory.is_none();
        self.watch.store(memory, Relaxed);
        self.shoot_step(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.feed.shows(self.page);
        let ready = if self.page.is_live() {
            self.feed.live().now.is_some()
        } else {
            self.data.is_some()
        };
        if self.shown != Some((self.page, ready)) {
            self.shown = Some((self.page, ready));
            theme::page_opens(ui.ctx(), self.shoot.is_some() || icons::less_motion());
        }
        window_handle(ui);
        let t = theme(ui);
        let side = Frame::new().fill(t.side).inner_margin(Margin::same(10));
        Panel::left("pages")
            .exact_size(214.0)
            .resizable(false)
            .frame(side)
            .show(ui, |ui| {
                self.sidebar(ui);
            });
        CentralPanel::default()
            .frame(Frame::new().fill(t.page))
            .show(ui, |ui| {
                // The map fits the window. The other pages scroll.
                if self.page == Page::Map && self.data.is_some() {
                    let area = ui.max_rect().shrink2(vec2(24.0, 18.0));
                    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| self.page(ui));
                    return;
                }
                let scroll = ScrollArea::vertical()
                    .id_salt(self.page.label())
                    .auto_shrink(false);
                scroll.show(ui, |ui| {
                    // Lines get too long to read in a very wide window.
                    const WIDEST: f32 = 1240.0;
                    let side = ((ui.available_width() - WIDEST) / 2.0).max(24.0);
                    let mut area = ui.max_rect().shrink2(vec2(side, 0.0));
                    area.min.y += 18.0;
                    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| self.page(ui));
                    ui.add_space(14.0);
                });
            });
        self.dialogs(&ui.ctx().clone());
    }
}

/// The top of the window moves it, as a title bar does.
fn window_handle(ui: &mut Ui) {
    let strip = Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), 40.0));
    let handle = ui.interact(
        strip,
        egui::Id::unique("window-handle"),
        Sense::click_and_drag(),
    );
    if handle.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if handle.double_clicked() {
        let large = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!large));
    }
}

/// How far a scan is, from what the disk has in use.
fn scanned_share(bytes: u64) -> f32 {
    let used = scan::volume::used_now().unwrap_or(0).max(1);
    (bytes as f32 / used as f32).min(1.0)
}

/// The disk as one thin bar in the colors of its families.
fn families_bar(ui: &mut Ui, data: &Data) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
    let whole = data.ledger.size.max(1) as f32;
    let p = ui.painter();
    p.rect_filled(rect, 3.5, t.track);
    let mut x = rect.left();
    for family in Family::ALL.into_iter().filter(|f| *f != Family::Free) {
        let width = family.bytes(&data.ledger) as f32 / whole * rect.width();
        let part = Rect::from_min_size(
            egui::pos2(x, rect.top()),
            vec2((width - 1.0).max(0.0), rect.height()),
        );
        x += width;
        if part.width() > 0.8 {
            p.rect_filled(part, (part.width() / 2.0).min(2.0), family.color(&t));
        }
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
