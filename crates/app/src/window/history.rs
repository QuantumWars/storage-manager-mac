//! History: what grew between scans, and every cleanup.

use eframe::egui::{self, RichText, Ui};
use store::{Change, Cleanup, PastScan};

use super::App;
use super::overview::fixed;
use super::theme::{self, theme};
use crate::format::{change, clock, date, size};

/// What the page shows. It is read again after a scan or a cleanup.
pub struct Past {
    pub stale: bool,
    scans: Vec<PastScan>,
    /// The scan to compare the newest one with.
    against: Option<i64>,
    changes: Vec<Change>,
    cleanups: Vec<Cleanup>,
}

impl Default for Past {
    fn default() -> Self {
        Past {
            stale: true,
            scans: Vec::new(),
            against: None,
            changes: Vec::new(),
            cleanups: Vec::new(),
        }
    }
}

impl App {
    fn read_past(&mut self) {
        if !self.past.stale {
            return;
        }
        self.past.stale = false;
        let Some(store) = &self.store else { return };
        let read = || -> store::Result<(Vec<PastScan>, Vec<Cleanup>)> {
            Ok((store.scans()?, store.cleanups(100)?))
        };
        match read() {
            Ok((scans, cleanups)) => {
                self.past.scans = scans;
                self.past.cleanups = cleanups;
            }
            Err(e) => self.error = Some(format!("The history could not be read: {e}")),
        }
        let known = |id: &i64| self.past.scans.iter().skip(1).any(|s| s.id == *id);
        if !self.past.against.as_ref().is_some_and(known) {
            self.past.against = self.past.scans.get(1).map(|s| s.id);
        }
        self.past.changes = match (self.past.against, self.past.scans.first()) {
            (Some(before), Some(now)) => store.changes(before, now.id).unwrap_or_default(),
            _ => Vec::new(),
        };
    }

    pub fn history_page(&mut self, ui: &mut Ui) {
        self.read_past();
        theme::title(ui, "History", "");
        theme::card(ui, |ui| self.changes_list(ui));
        ui.add_space(4.0);
        theme::card(ui, |ui| self.cleanups_list(ui));
    }

    fn changes_list(&mut self, ui: &mut Ui) {
        ui.label(theme::strong("What changed on the disk").size(14.0));
        let Some(now) = self.past.scans.first().cloned() else {
            ui.label(theme::small(ui, "There is no scan yet."));
            return;
        };
        let when = |s: &PastScan| format!("{}, {}", date(s.at), clock(s.at));
        let Some(before) = self.past.scans.iter().find(|s| Some(s.id) == self.past.against).cloned()
        else {
            ui.label(theme::small(
                ui,
                "This is the first scan. After the next one you see here what grew.",
            ));
            return;
        };
        ui.horizontal(|ui| {
            ui.label("Since the scan of");
            egui::ComboBox::from_id_salt("against").selected_text(when(&before)).show_ui(ui, |ui| {
                for s in self.past.scans.iter().skip(1) {
                    if ui.selectable_label(s.id == before.id, when(s)).clicked() {
                        self.past.against = Some(s.id);
                        self.past.stale = true;
                    }
                }
            });
            let free = now.free as i64 - before.free as i64;
            ui.label(format!("free space changed by {}", change(free)));
        });
        ui.add_space(4.0);
        if self.past.changes.is_empty() {
            ui.label(theme::small(ui, "No folder changed by 50 MB or more."));
        }
        let t = theme(ui);
        let largest =
            self.past.changes.first().map_or(1, |c| c.delta().unsigned_abs().max(1));
        let mut show = None;
        for c in self.past.changes.iter().take(40) {
            ui.horizontal(|ui| {
                fixed(ui, 74.0, theme::strong(change(c.delta())));
                let color = if c.delta() > 0 { t.grew } else { t.shrank };
                let share = c.delta().unsigned_abs() as f32 / largest as f32;
                theme::bar(ui, 110.0, share, color)
                    .on_hover_text(format!("{} before, {} now", size(c.before), size(c.after)));
                let link = ui.add(
                    egui::Label::new(RichText::new(c.path.display().to_string()))
                        .truncate()
                        .sense(egui::Sense::click()),
                );
                if link.on_hover_text("Show it in the map").clicked() {
                    show = Some(c.path.clone());
                }
            });
        }
        if let Some(path) = show {
            self.show_in_map(&path);
        }
    }

    fn cleanups_list(&self, ui: &mut Ui) {
        ui.label(theme::strong("Cleanups").size(14.0));
        if self.past.cleanups.is_empty() {
            ui.label(theme::small(ui, "Nothing was cleaned yet."));
        }
        for c in &self.past.cleanups {
            ui.horizontal(|ui| {
                fixed(ui, 64.0, RichText::new(size(c.bytes)));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(egui::Label::new(&c.title).truncate()).on_hover_text(&c.path);
                    let result =
                        c.result.as_deref().unwrap_or("Started, but the app stopped before the end");
                    let text = format!("{}, {}. {result}", date(c.at), clock(c.at));
                    ui.add(egui::Label::new(theme::small(ui, text)).truncate());
                });
            });
        }
    }
}
