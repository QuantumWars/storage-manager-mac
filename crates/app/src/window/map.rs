//! The storage map: folders as areas, several levels deep, in the colors of what
//! they are.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Layout, Rect, Sense, Stroke,
    StrokeKind, Ui, vec2,
};
use scan::Node;
use scan::ledger::category_of;

use super::App;
use super::disk::Family;
use super::paint::mix;
use super::theme::{self, Theme, theme};
use super::treemap::layout;
use super::work::Task;
use super::{chart, icons};
use crate::data::Data;
use crate::format::{count, size};
use crate::paths;

/// Items whose cells would be smaller than this share one cell.
const MIN_AREA: f32 = 90.0;
/// How deep folders show what is in them.
const LEVELS: usize = 5;
/// The strip with the name of a folder that shows its contents.
const STRIP: f32 = 19.0;

/// What a click or a menu in the map asks for.
enum Action {
    Open(Vec<OsString>),
    Reveal(PathBuf),
    Trash(PathBuf, u64),
}

/// What all levels of the map share.
struct Map<'a> {
    app: &'a App,
    theme: Theme,
    action: Option<Action>,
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
        let tree = &data.saved.scan.tree;
        while tree
            .at(&self.map_path.iter().collect::<PathBuf>())
            .is_none()
        {
            self.map_path.pop();
        }
        let node = tree
            .at(&self.map_path.iter().collect::<PathBuf>())
            .unwrap_or(tree);
        theme::header(
            ui,
            "Storage map",
            "Click a folder to look inside. Right-click for more",
            |ui| {
                theme::figure(ui, &size(node.sizes.on_disk), 24.0);
            },
        );
        self.crumbs(ui);
        ui.add_space(8.0);

        let height = (ui.available_height() - 28.0).max(200.0);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let folder = self.map_folder();
        let mut map = Map {
            app: self,
            theme: theme(ui),
            action: None,
        };
        map.level(ui, area.expand(1.5), node, &folder, &self.map_path, 0);
        let action = map.action;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let t = theme(ui);
            for family in Family::ALL
                .into_iter()
                .filter(|f| !matches!(f, Family::Free | Family::Hidden))
            {
                chart::dot(ui, family.color(&t));
                ui.label(theme::small(ui, family.label()));
                ui.add_space(8.0);
            }
        });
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

    fn crumbs(&mut self, ui: &mut Ui) {
        let mut go = None;
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            let last = self.map_path.len();
            if crumb(ui, "Macintosh HD", Some("internaldrive.fill"), last == 0) {
                go = Some(0);
            }
            // The start of a very long path gives way.
            let first = last.saturating_sub(6);
            for (i, part) in self.map_path.iter().enumerate().skip(first) {
                icons::symbol(ui, "chevron.right", 12.0, 9.0, theme(ui).ink3);
                if crumb(ui, &part.to_string_lossy(), None, i + 1 == last) {
                    go = Some(i + 1);
                }
            }
            if last > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, "arrow.up", "Go to the folder above") {
                        go = Some(last - 1);
                    }
                });
            }
        });
        if let Some(n) = go {
            self.map_path.truncate(n);
        }
    }
}

/// A part of the path above the map. Tells if it was clicked.
fn crumb(ui: &mut Ui, name: &str, symbol: Option<&str>, last: bool) -> bool {
    let t = theme(ui);
    let font = if last {
        theme::bold_font(13.0)
    } else {
        FontId::proportional(13.0)
    };
    let icon = if symbol.is_some() { 20.0 } else { 0.0 };
    let width = theme::text_width(ui, name, font.clone()).min(180.0) + 1.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width + icon + 16.0, 26.0), Sense::click());
    if response.hovered() && !last {
        ui.painter().rect_filled(rect, 7, t.raised);
    }
    let color = if last { t.ink } else { t.ink2 };
    if let Some(symbol) = symbol {
        icons::paint(
            ui,
            symbol,
            rect.left_center() + vec2(16.0, 0.0),
            12.0,
            color,
        );
    }
    let text = Rect::from_min_size(rect.min + vec2(8.0 + icon, 5.0), vec2(width, 17.0));
    theme::cut_text(ui, text, name, font, color);
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

impl Map<'_> {
    fn level(
        &mut self,
        ui: &Ui,
        area: Rect,
        node: &Node,
        folder: &Path,
        path: &[OsString],
        depth: usize,
    ) {
        let shown: Vec<&Node> = node
            .children
            .iter()
            .filter(|c| c.sizes.on_disk > 0 && !self.app.gone.contains(&folder.join(&c.name)))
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
                self.rest(ui, rect, folder, rest, depth);
                continue;
            }
            let child = shown[if has_rest && i > at { i - 1 } else { i }];
            self.cell(ui, rect, child, folder, path, depth);
        }
    }

    /// The surface of a cell. Deeper ones have more of their color.
    fn fill(&self, path: &Path, depth: usize, solid: bool) -> Color32 {
        let t = &self.theme;
        let color = Family::of(category_of(path, &self.app.home)).color(t);
        let strength = if solid {
            0.5 + 0.07 * depth as f32
        } else {
            0.13 + 0.05 * depth as f32
        };
        mix(
            t.card,
            color,
            if t.dark { strength } else { strength * 0.86 },
        )
    }

    fn rest(&self, ui: &Ui, rect: Rect, folder: &Path, bytes: u64, depth: usize) {
        let rect = rect.shrink(1.0);
        let fill = self.fill(folder, depth, false);
        ui.painter().rect_filled(rect, corner(rect), fill);
        label(ui, rect, "Smaller items", bytes, self.theme.ink2, None);
    }

    fn cell(
        &mut self,
        ui: &Ui,
        rect: Rect,
        child: &Node,
        folder: &Path,
        path: &[OsString],
        depth: usize,
    ) {
        let t = self.theme;
        let rect = rect.shrink(if depth == 0 { 1.5 } else { 1.0 });
        let name = child.name.to_string_lossy();
        let full = folder.join(&child.name);
        let response = ui.interact(rect, ui.scope_id().with(&full), Sense::click());

        let opens = child.is_dir() && !child.children.is_empty();
        let nested = opens && depth + 1 < LEVELS && rect.width() > 74.0 && rect.height() > 58.0;
        let fill = self.fill(&full, depth, !nested);
        ui.painter().rect_filled(rect, corner(rect), fill);
        let mut below = path.to_vec();
        below.push(child.name.clone());
        if nested {
            let strip = Rect::from_min_size(
                rect.min + vec2(7.0, 3.0),
                vec2(rect.width() - 14.0, STRIP - 4.0),
            );
            strip_label(ui, strip, &name, child.sizes.on_disk, &t, depth);
            let mut inner = rect.shrink(3.0);
            inner.min.y = rect.min.y + STRIP;
            self.level(ui, inner, child, &full, &below, depth + 1);
        } else {
            let icon = child.file.is_some() || full.extension().is_some_and(|e| e == "app");
            let ink = if t.dark { Color32::WHITE } else { t.ink };
            label(
                ui,
                rect,
                &name,
                child.sizes.on_disk,
                ink,
                icon.then_some(full.as_path()),
            );
        }
        if response.hovered() {
            let ink = if t.dark { Color32::WHITE } else { t.ink };
            let stroke = Stroke::new(1.5, ink.gamma_multiply(0.8));
            ui.painter()
                .rect_stroke(rect, corner(rect), stroke, StrokeKind::Inside);
            if opens {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        if response.clicked() && opens {
            self.action = Some(Action::Open(below));
        }
        response.context_menu(|ui| {
            if ui.button("Show in Finder").clicked() {
                self.action = Some(Action::Reveal(full.clone()));
                ui.close();
            }
            if ui.button("Move to Trash…").clicked() {
                self.action = Some(Action::Trash(full.clone(), child.sizes.on_disk));
                ui.close();
            }
        });
        response.on_hover_ui_at_pointer(|ui| {
            let category = category_of(&full, &self.app.home);
            ui.horizontal(|ui| {
                icons::file(ui, &full, 36.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(theme::strong(name.clone()));
                    let files = count(child.sizes.files as usize, "file", "files");
                    let what = if child.is_dir() { files } else { "File".into() };
                    ui.label(format!("{}, {what}", size(child.sizes.on_disk)));
                });
            });
            ui.horizontal(|ui| {
                chart::dot(ui, Family::of(category).color(&t));
                ui.label(theme::small(ui, category.label()));
            });
            ui.label(theme::small(ui, full.display().to_string()));
        });
    }
}

fn corner(rect: Rect) -> CornerRadius {
    CornerRadius::same((rect.size().min_elem() / 6.0).clamp(1.0, 7.0) as u8)
}

/// The name of a folder above its contents, with its size at the right.
fn strip_label(ui: &Ui, rect: Rect, name: &str, bytes: u64, t: &Theme, depth: usize) {
    let font = if depth == 0 {
        theme::bold_font(12.0)
    } else {
        theme::small_font()
    };
    let bytes = size(bytes);
    let small = theme::small_font();
    let width = theme::text_width(ui, &bytes, small.clone());
    let mut name_cell = rect;
    if theme::text_width(ui, name, font.clone()).min(60.0) + width + 10.0 < rect.width() {
        let mut cell = rect;
        cell.min.x = rect.max.x - width - 0.5;
        cell.min.y += 0.5;
        theme::cut_text(ui, cell, &bytes, small, t.ink2);
        name_cell.max.x = cell.min.x - 8.0;
    }
    theme::cut_text(ui, name_cell, name, font, t.ink);
}

/// Name and size in a cell, as far as there is room. Half a name or number would
/// only be noise.
fn label(ui: &Ui, rect: Rect, name: &str, bytes: u64, ink: Color32, icon: Option<&Path>) {
    let inner = rect.shrink2(vec2(7.0, 5.0));
    let font = theme::small_font();
    if inner.width() < 26.0 || inner.height() < 12.0 {
        return;
    }
    let full = theme::text_width(ui, name, font.clone());
    if full > inner.width() && inner.width() < 44.0 {
        return;
    }
    let mut top = inner.min.y;
    if let Some(path) = icon.filter(|_| inner.height() > 74.0 && inner.width() > 60.0) {
        let side = (inner.size().min_elem() * 0.4).clamp(26.0, 56.0);
        icons::paint_file(ui, path, Rect::from_min_size(inner.min, vec2(side, side)));
        top += side + 4.0;
    }
    let line = |y: f32| Rect::from_min_size(egui::pos2(inner.min.x, y), vec2(inner.width(), 15.0));
    theme::cut_text(ui, line(top), name, font.clone(), ink);
    let bytes = size(bytes);
    if top + 28.0 <= inner.max.y + 1.0
        && theme::text_width(ui, &bytes, font.clone()) <= inner.width()
    {
        theme::cut_text(ui, line(top + 14.0), &bytes, font, ink.gamma_multiply(0.75));
    }
}
