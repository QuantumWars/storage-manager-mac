//! The menu bar item. It is a program of its own, so that it stays small while
//! the window is closed.

use std::error::Error;
use std::fs::File;
use std::sync::Arc;

use shared::{format, paths};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
use winit::window::WindowId;

mod alerts;
mod icon;
mod notify;
mod watch;

use watch::Reading;

enum Event {
    Read(Reading),
    Menu(MenuEvent),
}

const OPEN: &str = "open";
const QUIT: &str = "quit";
const APPS_SHOWN: usize = 5;

/// Lines that only tell something. macOS shows disabled ones in gray.
struct Item {
    tray: TrayIcon,
    disk: MenuItem,
    pressure: MenuItem,
    apps: Vec<MenuItem>,
    /// The percentage that the icon shows.
    shown: u64,
}

impl Item {
    fn new() -> Result<Item, Box<dyn Error>> {
        let line = || MenuItem::new("…", false, None);
        let (disk, pressure) = (line(), line());
        let apps: Vec<MenuItem> = (0..APPS_SHOWN).map(|_| line()).collect();
        let menu = Menu::new();
        menu.append_items(&[&disk, &pressure, &PredefinedMenuItem::separator()])?;
        menu.append(&MenuItem::new("Most memory", false, None))?;
        for app in &apps {
            menu.append(app)?;
        }
        menu.append_items(&[
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(OPEN, "Open Storage Manager", true, None),
            &MenuItem::with_id(QUIT, "Quit", true, None),
        ])?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon_templated(Icon::from_rgba(icon::pixels(0.0), icon::WIDTH, icon::HEIGHT)?)
            .build()?;
        Ok(Item { tray, disk, pressure, apps, shown: 0 })
    }

    fn show(&mut self, r: &Reading) {
        let free = format::size(r.free);
        // The space in numbers only when it matters. The icon shows the rest.
        let title = alerts::is_low(r.free, r.size).then(|| format!("{free} left"));
        self.tray.set_title(title);
        self.disk.set_text(format!("Disk: {free} free of {}", format::size(r.size)));
        self.pressure.set_text(format!("Memory pressure: {}", r.pressure.label().to_lowercase()));
        for (i, item) in self.apps.iter().enumerate() {
            let text = r.apps.get(i).map_or(String::new(), |(name, bytes)| {
                format!("{}  {name}", format::memory(*bytes))
            });
            item.set_text(text);
        }
        let used = 100 - 100 * r.free.min(r.size) / r.size.max(1);
        if used != self.shown {
            self.shown = used;
            let pixels = icon::pixels(used as f32 / 100.0);
            if let Ok(icon) = Icon::from_rgba(pixels, icon::WIDTH, icon::HEIGHT) {
                let _ = self.tray.set_icon_templated(Some(icon));
            }
        }
    }
}

#[derive(Default)]
struct App {
    item: Option<Item>,
}

impl ApplicationHandler<Event> for App {
    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        if cause == StartCause::Init {
            events.set_control_flow(ControlFlow::Wait);
            match Item::new() {
                Ok(item) => self.item = Some(item),
                Err(e) => {
                    eprintln!("no menu bar item: {e}");
                    events.exit();
                }
            }
            notify::ask();
        }
    }

    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        match event {
            Event::Read(reading) => {
                if let Some(item) = &mut self.item {
                    item.show(&reading);
                }
                reading.alerts.iter().for_each(notify::show);
            }
            Event::Menu(e) if e.id() == OPEN => {
                if let Some(app) = paths::main_app() {
                    let _ = std::process::Command::new("/usr/bin/open").arg(app).spawn();
                }
            }
            Event::Menu(e) if e.id() == QUIT => events.exit(),
            Event::Menu(_) => {}
        }
    }
}

/// Only one item may run. The lock goes away with the program.
fn lock() -> std::io::Result<File> {
    let path = paths::database().with_file_name("menu.lock");
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let file = File::create(path)?;
    file.try_lock()?;
    Ok(file)
}

fn main() -> Result<(), Box<dyn Error>> {
    let Ok(_lock) = lock() else { return Ok(()) };
    let events = EventLoop::<Event>::with_user_event()
        .with_activation_policy(ActivationPolicy::Accessory)
        .build()?;
    let proxy = events.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e| {
        let _ = proxy.send_event(Event::Menu(e));
    })));
    let proxy = events.create_proxy();
    std::thread::spawn(move || watch::watch(|r| proxy.send_event(Event::Read(r)).is_ok()));
    events.run_app(&mut App::default())?;
    Ok(())
}
