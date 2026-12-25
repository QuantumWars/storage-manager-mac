//! Takes a picture of every page, to check the design without a person at the
//! screen. Run `storage-manager --shoot FOLDER`, with `scan` at the end to scan first.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use eframe::egui::{ColorImage, Context, Theme, ViewportCommand};

use super::files::Tab;
use super::{App, Page};

pub struct Shoot {
    folder: PathBuf,
    scan_first: bool,
    step: usize,
    /// Frames since the step began, so that the layout settles.
    frames: u32,
    asked: bool,
    saved: Arc<AtomicUsize>,
}

impl Shoot {
    pub fn new(folder: PathBuf, scan_first: bool) -> Shoot {
        Shoot { folder, scan_first, step: 0, frames: 0, asked: false, saved: Arc::default() }
    }
}

const SETTLE: u32 = 12;
const STEPS: usize = 16;

fn save(path: &Path, image: &ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, image.width() as u32, image.height() as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(image.as_raw())?;
    Ok(())
}

impl App {
    /// Sets the window up for a step, and gives the name of its picture.
    fn shoot_set(&mut self, ctx: &Context, step: usize) -> String {
        ctx.set_theme(if (9..13).contains(&step) { Theme::Dark } else { Theme::Light });
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        self.confirm = None;
        self.report = None;
        self.open_category = None;
        self.files_tab = Tab::Copies;
        match step {
            0..6 => self.page = Page::ALL[step],
            6 => {
                self.page = Page::Overview;
                self.open_category = Some(scan::Category::Caches);
            }
            7 => {
                let home = self.home.clone();
                self.show_in_map(&home);
            }
            8 => {
                self.page = Page::Cleanup;
                let tasks = self.plan.as_ref().map(|p| {
                    let items = p.items.iter().filter(|i| i.suggested).cloned();
                    items.map(|item| super::Task { item, keeps: None }).collect()
                });
                // Only shows the question. Nothing here answers it.
                self.confirm = Some(super::Confirm {
                    tasks: tasks.unwrap_or_default(),
                    frees: Some(1_234_567_890),
                });
            }
            9..13 => {
                self.page = [Page::Overview, Page::Map, Page::Cleanup, Page::Memory][step - 9];
            }
            13 => {
                self.page = Page::Files;
                self.files_tab = Tab::Old;
            }
            14 => {
                self.page = Page::Files;
                self.files_tab = Tab::Leftovers;
            }
            _ => {
                self.page = Page::Cleanup;
                // Made up, to see the dialog. Nothing was cleaned.
                let items = self.plan.iter().flat_map(|p| p.items.iter().take(3).cloned());
                let outcomes = [
                    clean::Outcome::Deleted { files: 10, left: 0 },
                    clean::Outcome::Deleted { files: 10, left: 2 },
                    clean::Outcome::Failed("The disk said no".into()),
                ];
                self.report =
                    Some(super::Report { done: items.zip(outcomes).collect(), freed: 1 << 30 });
            }
        }
        let mode = if (9..13).contains(&step) { "dark" } else { "light" };
        format!("{step:02}-{mode}-{}.png", self.page.label().replace(' ', "-").to_lowercase())
    }

    pub fn shoot_step(&mut self, ctx: &Context) {
        let Some(mut shoot) = self.shoot.take() else { return };
        if shoot.scan_first && !self.loading {
            shoot.scan_first = false;
            self.start_scan();
        }
        let ready = self.plan.is_some() && self.memory.is_some() && self.scanning.is_none();
        if ready && self.finds.is_none() && self.finding.is_none() {
            if let Some(data) = self.data.clone() {
                self.start_finds(&data);
            }
        }
        if !ready || self.finds.is_none() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            self.shoot = Some(shoot);
            return;
        }
        ctx.request_repaint();
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        if shoot.step >= STEPS {
            // Leave once every picture is on the disk.
            if shoot.saved.load(Relaxed) >= STEPS {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            self.shoot = Some(shoot);
            return;
        }
        let name = self.shoot_set(ctx, shoot.step);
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
