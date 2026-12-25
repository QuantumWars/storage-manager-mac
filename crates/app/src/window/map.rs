//! The storage map: folders as areas.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, CursorIcon, Rect, RichText, Sense, Ui, vec2};
use scan::Node;

use super::App;
use super::theme::{self, theme};
use super::treemap::layout;
use super::work::Task;
use crate::data::Data;
use crate::format::{count, size};
use crate::paths;

/// Items whose cells would be smaller than this share one cell.
const MIN_AREA: f32 = 220.0;

/// What a click or a menu in the map asks for.
enum Action {
    Open(Vec<OsString>),
    Reveal(PathBuf),
    Trash(PathBuf, u64),
}

impl App {
    pub fn show_in_map(&mut self, path: &Path) {
        self.map_path = path
            .strip_prefix("/")
            .unwrap_or(path)
            .components()
            .map(|c| c.as_os_str().to_os_string())
            .collect();
        self.page = super::Page::Map;
    }

    fn map_folder(&self) -> PathBuf {
        let mut path = PathBuf::from("/");
        path.extend(&self.map_path);
        path
    }

    pub fn map_page(&mut self, ui: &mut Ui, data: &Data) {
        // Start in the home, which holds most of what a person can change.
        let tree = &data.saved.scan.tree;
        while tree.at(&self.map_path.iter().collect::<PathBuf>()).is_none() {
            self.map_path.pop();
        }
        let node = tree.at(&self.map_path.iter().collect::<PathBuf>()).unwrap_or(tree);
        theme::title(ui, "Storage map", "");
        self.crumbs(ui, node);
        ui.add_space(4.0);

        let hint = "Click a folder to open it. Right-click for more.";
        let height = (ui.available_height() - 22.0).max(200.0);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let folder = self.map_folder();
        let action = self.draw_map(ui, area, node, &folder);
        ui.label(theme::small(ui, hint));
        match action {
            Some(Action::Open(path)) => self.map_path = path,
            Some(Action::Reveal(path)) => paths::reveal(&path),
            Some(Action::Trash(path, bytes)) => self.trash_from_map(&path, bytes),
            None => {}
        }
    }

    fn trash_from_map(&mut self, path: &Path, bytes: u64) {
        let title = path.display().to_string();
        let Some(item) = clean::item_for_choice(path, &self.home, bytes, title) else {
            self.error = Some("It is not there any more. Scan again to update the map".into());
            return;
        };
        match item.verdict {
            clean::Verdict::Refuse(r) => {
                self.error = Some(format!("This can't go to the Trash. {}", clean::explain(r)));
            }
            _ => self.ask_to_clean(vec![Task { item, keeps: None }]),
        }
    }

    fn crumbs(&mut self, ui: &mut Ui, node: &Node) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let mut go = None;
            if ui.link("Disk").clicked() {
                go = Some(0);
            }
            for (i, part) in self.map_path.iter().enumerate() {
                ui.label(RichText::new("›").color(theme(ui).ink2));
                let name = part.to_string_lossy();
                if i + 1 == self.map_path.len() {
                    ui.label(theme::strong(name));
                } else if ui.link(name).clicked() {
                    go = Some(i + 1);
                }
            }
            ui.label(RichText::new(size(node.sizes.on_disk)).color(theme(ui).ink2));
            if let Some(n) = go {
                self.map_path.truncate(n);
            }
        });
    }

    fn draw_map(&self, ui: &Ui, area: Rect, node: &Node, folder: &Path) -> Option<Action> {
        let mut action = None;
        self.draw_level(ui, area, node, folder, &self.map_path, 0, &mut action);
        action
    }

    #[expect(clippy::too_many_arguments)]
    fn draw_level(
        &self,
        ui: &Ui,
        area: Rect,
        node: &Node,
        folder: &Path,
        path: &[OsString],
        depth: usize,
        action: &mut Option<Action>,
    ) {
        let shown: Vec<&Node> = node
            .children
            .iter()
            .filter(|c| c.sizes.on_disk > 0 && !self.gone.contains(&folder.join(&c.name)))
            .collect();
        let mut sizes: Vec<u64> = shown.iter().map(|c| c.sizes.on_disk).collect();
        // What has no node of its own: files under 1 MB.
        let mut rest = node
            .sizes
            .on_disk
            .saturating_sub(node.children.iter().map(|c| c.sizes.on_disk).sum());
        let total = sizes.iter().sum::<u64>() + rest;
        let least = total as f64 * f64::from(MIN_AREA / (area.width() * area.height()).max(1.0));
        let cut = sizes.partition_point(|s| *s as f64 >= least);
        rest += sizes.drain(cut..).sum::<u64>();
        let at = sizes.partition_point(|s| *s >= rest);
        let has_rest = rest as f64 >= least && rest > 0;
        if has_rest {
            sizes.insert(at, rest);
        }
        for (i, rect) in layout(area, &sizes).into_iter().enumerate() {
            if has_rest && i == at {
                cell(ui, rect, "Smaller items", rest, theme(ui).file, depth);
                continue;
            }
            let child = shown[if has_rest && i > at { i - 1 } else { i }];
            self.draw_cell(ui, rect, child, folder, path, depth, action);
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn draw_cell(
        &self,
        ui: &Ui,
        rect: Rect,
        child: &Node,
        folder: &Path,
        path: &[OsString],
        depth: usize,
        action: &mut Option<Action>,
    ) {
        let t = theme(ui);
        let name = child.name.to_string_lossy();
        let full = folder.join(&child.name);
        let color = if child.is_dir() { t.folder[depth.min(1)] } else { t.file };
        cell(ui, rect, &name, child.sizes.on_disk, color, depth);

        let mut below = path.to_vec();
        below.push(child.name.clone());
        let roomy = rect.width() > 90.0 && rect.height() > 64.0;
        let id = ui.scope_id().with(&full);
        let response = ui.interact(rect.shrink(1.0), id, Sense::click());
        if depth == 0 && child.is_dir() && roomy && !child.children.is_empty() {
            let mut inner = rect.shrink(5.0);
            inner.min.y += 18.0;
            self.draw_level(ui, inner, child, &full, &below, 1, action);
        }
        if response.hovered() {
            let ink = t.ink.gamma_multiply(0.6);
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                4,
                egui::Stroke::new(1.5, ink),
                egui::StrokeKind::Inside,
            );
            if child.is_dir() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        if response.clicked() && child.is_dir() && !child.children.is_empty() {
            *action = Some(Action::Open(below));
        }
        response.context_menu(|ui| {
            if ui.button("Show in Finder").clicked() {
                *action = Some(Action::Reveal(full.clone()));
                ui.close();
            }
            if ui.button("Move to Trash…").clicked() {
                *action = Some(Action::Trash(full.clone(), child.sizes.on_disk));
                ui.close();
            }
        });
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(theme::strong(name.clone()));
            let files = count(child.sizes.files as usize, "file", "files");
            let what = if child.is_dir() { files } else { "File".into() };
            ui.label(format!("{}, {what}", size(child.sizes.on_disk)));
            ui.label(theme::small(ui, full.display().to_string()));
        });
    }
}

fn cell(ui: &Ui, rect: Rect, name: &str, bytes: u64, color: Color32, depth: usize) {
    let t = theme(ui);
    let rect = rect.shrink(1.0);
    let radius = (rect.width().min(rect.height()) / 5.0).clamp(1.0, 4.0);
    ui.painter().rect_filled(rect, radius, color);
    if name.is_empty() || rect.width() < 40.0 || rect.height() < 16.0 {
        return;
    }
    let inner = rect.shrink2(vec2(6.0, 3.0));
    let text_size = if depth == 0 { 12.0 } else { 11.0 };
    if rect.height() > 36.0 && depth == 1 || rect.width() < 130.0 && rect.height() > 36.0 {
        theme::cut_text(ui, inner, name, text_size, t.ink);
        let mut under = inner;
        under.min.y += 14.0;
        let bytes = size(bytes);
        // Half a number would mislead.
        if theme::text_width(ui, &bytes, text_size) <= under.width() {
            theme::cut_text(ui, under, &bytes, text_size, t.ink);
        }
    } else {
        theme::cut_text(ui, inner, &format!("{name}  {}", size(bytes)), text_size, t.ink);
    }
}
