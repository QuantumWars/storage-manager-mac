//! The items in the menu bar. They are a program of their own, so that it stays
//! small while the window is closed.

use std::error::Error;
use std::fs::File;
use std::sync::Arc;

use shared::paths;
use shared::settings::Item as Choice;
use tray_icon::menu::MenuEvent;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
use winit::window::WindowId;

mod alerts;
mod icon;
mod items;
mod notify;
mod show;
mod watch;

use items::Item;
use watch::Reading;

enum Event {
    Read(Box<Reading>),
    Menu(MenuEvent),
}

#[derive(Default)]
struct App {
    items: Vec<Item>,
    chosen: Option<Vec<Choice>>,
}

impl App {
    fn choose(&mut self, chosen: Vec<Choice>) {
        if self.chosen.as_ref() == Some(&chosen) {
            return;
        }
        self.items.clear();
        // macOS puts each new item to the left of the others.
        for choice in chosen.iter().rev() {
            match Item::new(*choice) {
                Ok(item) => self.items.push(item),
                Err(e) => eprintln!("no menu bar item: {e}"),
            }
        }
        self.chosen = Some(chosen);
    }
}

impl ApplicationHandler<Event> for App {
    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        if cause == StartCause::Init {
            events.set_control_flow(ControlFlow::Wait);
            notify::ask();
        }
    }

    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        match event {
            Event::Read(mut reading) => {
                if let Some(settings) = reading.settings.take() {
                    self.choose(settings.menu);
                }
                self.items.iter_mut().for_each(|item| item.show(&reading));
                reading.alerts.iter().for_each(notify::show);
            }
            Event::Menu(e) if e.id() == items::QUIT => events.exit(),
            Event::Menu(e) => {
                if let Some(page) = e.id().as_ref().strip_prefix(items::OPEN) {
                    paths::open_main_app_at(page);
                }
            }
        }
    }
}

/// Only one of these programs may run. The lock goes away with it.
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, folder] = args.as_slice()
        && flag == "--show"
    {
        return show::show(folder.as_ref());
    }
    paths::make_private();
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
