//! Reads the live figures in the background, for as long as the window is open.
//! What costs more is read only for the page that shows it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::Context;
use live::battery::{self, Awake, Device};
use live::disk::Health;
use live::net::Link;
use live::usage::{Also, Tracker, Usage};
use live::{Monitor, Place, Snapshot, Want};

use shared::assist::{Suggestion, Topic};
use shared::settings::changed_at;

use super::Page;
use crate::paths;

const STEP: Duration = Duration::from_secs(2);
/// Half an hour of points.
const KEPT: usize = 900;

/// One moment in the charts. Times are seconds since 1970.
#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub at: f64,
    pub cpu: f64,
    pub gpu: f64,
    pub memory: f64,
    /// Bytes per second.
    pub received: f64,
    pub sent: f64,
    pub read: f64,
    pub written: f64,
    pub celsius: Option<f64>,
    pub watts: Option<f64>,
    pub battery: Option<f64>,
}

#[derive(Default)]
pub struct Live {
    pub now: Option<Snapshot>,
    pub system: Option<memory::System>,
    pub past: VecDeque<Point>,
    pub usage: Usage,
    pub top_speeds: [Option<f64>; 2],
    pub health: Option<Health>,
    /// `None` until it was looked up. Then `None` inside if there is no network.
    pub link: Option<Option<Link>>,
    /// What macOS says in its settings.
    pub official_health: Option<u32>,
    pub awake: Vec<(String, Awake)>,
    pub devices: Option<Vec<Device>>,
}

pub struct Feed {
    live: Mutex<Live>,
    page: Mutex<Page>,
    /// Reads everything, for the pictures of all pages.
    pub all: AtomicBool,
    start: Instant,
    /// Milliseconds after the start when the window was drawn last.
    drawn: AtomicU64,
    wanted: Mutex<Option<String>>,
    suggestions: Mutex<Vec<(Topic, Suggestion)>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // The figures stay good even if a thread stopped in the middle.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Something to do at once, and then again after a while.
struct Every(Duration, Option<Instant>);

impl Every {
    fn seconds(seconds: u64) -> Every {
        Every(Duration::from_secs(seconds), None)
    }

    fn due(&mut self) -> bool {
        let due = self.1.is_none_or(|last| last.elapsed() >= self.0);
        if due {
            self.1 = Some(Instant::now());
        }
        due
    }
}

impl Feed {
    pub fn start(ctx: Context) -> Arc<Feed> {
        let feed = Arc::new(Feed {
            live: Mutex::default(),
            page: Mutex::new(Page::Overview),
            all: AtomicBool::new(false),
            start: Instant::now(),
            drawn: AtomicU64::new(0),
            wanted: Mutex::default(),
            suggestions: Mutex::default(),
        });
        let weak = Arc::downgrade(&feed);
        std::thread::spawn(move || {
            let mut reader = Reader::new();
            let folder = paths::from_assistants();
            let mut changed = Topic::ALL.map(|_| None);
            // Ends when the window lets go of the feed.
            while let Some(feed) = weak.upgrade() {
                reader.step(&feed, &ctx);
                for _ in 0..4 {
                    if let Some(page) = paths::take_wanted_page() {
                        *lock(&feed.wanted) = Some(page);
                        ctx.request_repaint();
                    }
                    for (topic, changed) in Topic::ALL.into_iter().zip(&mut changed) {
                        let now = changed_at(&topic.file(&folder));
                        if now != *changed {
                            *changed = now;
                            let new = Suggestion::load(&folder, topic).map(|s| (topic, s));
                            lock(&feed.suggestions).extend(new);
                            ctx.request_repaint();
                        }
                    }
                    std::thread::sleep(STEP / 4);
                }
            }
        });
        feed
    }

    pub fn live(&self) -> MutexGuard<'_, Live> {
        lock(&self.live)
    }

    /// Tells which page is drawn now.
    pub fn shows(&self, page: Page) {
        *lock(&self.page) = page;
        self.drawn
            .store(self.start.elapsed().as_millis() as u64, Relaxed);
    }

    /// A page that the menu bar item asked for.
    pub fn wanted_page(&self) -> Option<String> {
        lock(&self.wanted).take()
    }

    /// What assistants suggested since the last time this was asked.
    pub fn suggestions(&self) -> Vec<(Topic, Suggestion)> {
        std::mem::take(&mut lock(&self.suggestions))
    }

    fn is_seen(&self) -> bool {
        let now = self.start.elapsed().as_millis() as u64;
        now.saturating_sub(self.drawn.load(Relaxed)) < 8 * STEP.as_millis() as u64
    }
}

struct Reader {
    monitor: Monitor,
    tracker: Tracker,
    health: Every,
    link: Every,
    awake: Every,
    devices: Every,
    official: Every,
    /// The sidebar shows some figures on every page, but not each new one.
    sidebar: Every,
}

impl Reader {
    fn new() -> Reader {
        Reader {
            monitor: Monitor::default(),
            tracker: Tracker::default(),
            health: Every::seconds(60),
            link: Every::seconds(6),
            awake: Every::seconds(6),
            devices: Every::seconds(60),
            official: Every::seconds(3600),
            sidebar: Every::seconds(10),
        }
    }

    fn step(&mut self, feed: &Feed, ctx: &Context) {
        let page = *lock(&feed.page);
        let all = feed.all.load(Relaxed);
        let seen = all || (page.is_live() && feed.is_seen());
        let on = |wanted: &[Page]| all || (seen && wanted.contains(&page));
        let sidebar = self.sidebar.due() && feed.is_seen();
        let want = if seen {
            Want::ALL
        } else {
            Want {
                gpu: true,
                power: false,
                sensors: sidebar,
                battery: sidebar,
            }
        };
        let now = self.monitor.read(want);
        // Nothing slow happens while the figures are locked.
        let apps = on(&[
            Page::Live,
            Page::Processor,
            Page::Activity,
            Page::Network,
            Page::Battery,
        ]);
        let also = Also {
            gpu: on(&[Page::Processor]),
            network: on(&[Page::Network]),
        };
        let usage = apps
            .then(|| self.tracker.read(also))
            .filter(|u| u.seconds < 60.0);
        let overview = page == Page::Overview && feed.is_seen();
        let health = ((overview || on(&[Page::Activity, Page::Live])) && self.health.due())
            .then(live::disk::health);
        let link = (on(&[Page::Network]) && self.link.due()).then(live::net::link);
        let awake = (on(&[Page::Battery]) && self.awake.due()).then(awake);
        let devices = (on(&[Page::Battery]) && self.devices.due()).then(battery::devices);
        let official = (on(&[Page::Battery]) && self.official.due()).then(battery::official_health);
        let system = memory::system().ok();
        let memory = system
            .as_ref()
            .map_or(0.0, |s| s.used() as f64 / s.total.max(1) as f64);
        {
            let mut l = feed.live();
            if l.past.len() == KEPT {
                l.past.pop_front();
            }
            l.past.push_back(point(&now, memory));
            l.system = system;
            l.top_speeds = self.monitor.top_speeds();
            if seen {
                l.now = Some(now);
            }
            if let Some(usage) = usage {
                l.usage = usage;
            }
            if let Some(health) = health {
                l.health = health;
            }
            if link.is_some() {
                l.link = link;
            }
            if let Some(awake) = awake {
                l.awake = awake;
            }
            if devices.is_some() {
                l.devices = devices;
            }
            if let Some(official) = official {
                l.official_health = official;
            }
        }
        if seen || sidebar {
            ctx.request_repaint();
        }
    }
}

fn point(s: &Snapshot, memory: f64) -> Point {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let sensors = s.sensors.as_ref();
    Point {
        at: now.map_or(0.0, |n| n.as_secs_f64()),
        cpu: s.cpu.load.into(),
        gpu: s.gpu.map_or(0.0, |g| g.load.into()),
        memory,
        received: s.net.down,
        sent: s.net.up,
        read: s.disk.down,
        written: s.disk.up,
        celsius: sensors.and_then(|s| s.at(Place::Processor)).map(|h| h.mean),
        watts: sensors.and_then(|s| s.total_watts),
        battery: s.battery.as_ref().map(|b| b.percent.into()),
    }
}

/// With the name of the app or program. `powerd` only says that the display is on.
fn awake() -> Vec<(String, Awake)> {
    let mut all: Vec<(String, Awake)> = battery::keeps_awake()
        .into_iter()
        .filter_map(|a| Some((memory::group_of(&memory::path_of(a.pid)?).name, a)))
        .filter(|(name, _)| name != "powerd")
        .collect();
    all.sort_by(|(a, x), (b, y)| (a, &x.reason, x.display).cmp(&(b, &y.reason, y.display)));
    all.dedup_by(|(a, x), (b, y)| (a, &x.reason, x.display) == (b, &y.reason, y.display));
    all
}
