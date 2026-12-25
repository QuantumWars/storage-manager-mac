//! Colors, type and the parts that all pages share. The colors are a set that was
//! checked for color blindness and contrast in both modes.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use eframe::egui::epaint::RectShape;
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Layout, Margin, Rect, Response, RichText, Sense, Shadow, Shape,
    Stroke, StrokeKind, TextStyle, TextureHandle, TextureOptions, Theme as Mode, Ui, UiBuilder,
    Vec2, Visuals, WidgetInfo, pos2, vec2,
};

use super::icons;
use super::paint::{capsule, mix};

/// The room between cards.
pub const GAP: f32 = 12.0;
const ROUND: u8 = 14;

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub page: Color32,
    pub side: Color32,
    pub card: Color32,
    /// Buttons and what else stands out from a card.
    pub raised: Color32,
    pub line: Color32,
    pub track: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    /// For scales and other small print.
    pub ink3: Color32,
    series: [Color32; 8],
}

/// Colors by name, in an order that keeps neighbours apart for everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hue {
    Blue,
    Orange,
    Aqua,
    Yellow,
    Magenta,
    Green,
    Violet,
    Red,
}

impl Theme {
    pub fn hue(&self, hue: Hue) -> Color32 {
        self.series[hue as usize]
    }

    pub fn accent(&self) -> Color32 {
        self.series[0]
    }

    /// A surface with some of a color in it.
    pub fn tint(&self, color: Color32, strength: f32) -> Color32 {
        mix(self.card, color, strength)
    }
}

const LIGHT: Theme = Theme {
    dark: false,
    page: rgb(0xF2F3F6),
    side: rgb(0xFAFBFC),
    card: rgb(0xFFFFFF),
    raised: rgb(0xF0F1F4),
    line: rgb(0xE4E6EA),
    track: rgb(0xE8EAEE),
    ink: rgb(0x14161A),
    ink2: rgb(0x585D68),
    ink3: rgb(0x727883),
    series: [
        rgb(0x257DE0),
        rgb(0xF47230),
        rgb(0x00B894),
        rgb(0xF2A600),
        rgb(0xEE7FAC),
        rgb(0x008A17),
        rgb(0x6A4CE2),
        rgb(0xEC4647),
    ],
};

const DARK: Theme = Theme {
    dark: true,
    page: rgb(0x0D0E11),
    side: rgb(0x121317),
    card: rgb(0x17181D),
    raised: rgb(0x23252C),
    line: rgb(0x25272E),
    track: rgb(0x2A2C34),
    ink: rgb(0xF3F4F6),
    ink2: rgb(0xA3A7B1),
    ink3: rgb(0x80858F),
    series: [
        rgb(0x338CED),
        rgb(0xE76624),
        rgb(0x00A888),
        rgb(0xD28E05),
        rgb(0xE24D8B),
        rgb(0x0AAC23),
        rgb(0x9887EF),
        rgb(0xEB6263),
    ],
};

pub fn theme(ui: &Ui) -> Theme {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Good,
    Warning,
    Critical,
}

impl Status {
    pub fn color(self) -> Color32 {
        match self {
            Status::Good => rgb(0x0AAC23),
            Status::Warning => rgb(0xFBB315),
            Status::Critical => rgb(0xDC3C3D),
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Status::Good => "checkmark.circle.fill",
            Status::Warning => "exclamationmark.triangle.fill",
            Status::Critical => "xmark.octagon.fill",
        }
    }
}

// Type.

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// Wide letters for large figures.
fn wide() -> FontFamily {
    FontFamily::Name("wide".into())
}

/// A texture that fades from the top to the bottom, for the light on cards.
#[derive(Clone)]
struct Sheen(TextureHandle);

/// A file as memory that macOS reads when it is needed and can drop at any time.
/// It stays until the end of the program.
fn mapped(path: &Path) -> Option<&'static [u8]> {
    use std::os::fd::AsRawFd;
    let file = std::fs::File::open(path).ok()?;
    let length = usize::try_from(file.metadata().ok()?.len())
        .ok()
        .filter(|l| *l > 0)?;
    // SAFETY: a new private mapping of an open file, for reading only. It is never
    // unmapped. The file is on the sealed volume of macOS, so it does not change.
    unsafe {
        let start = libc::mmap(
            std::ptr::null_mut(),
            length,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            file.as_raw_fd(),
            0,
        );
        (start != libc::MAP_FAILED).then(|| std::slice::from_raw_parts(start.cast(), length))
    }
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut plain = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    // The Mac's own font, in the cuts that it has for small text, for headings and
    // for display. Without it, egui's built-in one is used.
    let cuts: [(&str, &[(&[u8; 4], f32)]); 3] = [
        ("sf", &[(b"opsz", 17.0), (b"wght", 420.0)]),
        ("sf-bold", &[(b"opsz", 19.0), (b"wght", 610.0)]),
        (
            "sf-wide",
            &[(b"opsz", 40.0), (b"wdth", 114.0), (b"wght", 620.0)],
        ),
    ];
    let mut names = Vec::new();
    if let Some(bytes) = mapped(Path::new("/System/Library/Fonts/SFNS.ttf")) {
        for (name, axes) in cuts {
            let mut font = FontData::from_static(bytes);
            font.tweak.coords =
                egui::epaint::text::VariationCoords::new(axes.iter().map(|(tag, v)| (*tag, *v)));
            fonts.font_data.insert(name.into(), Arc::new(font));
            names.push(name);
        }
    }
    for (i, family) in [FontFamily::Proportional, bold(), wide()]
        .into_iter()
        .enumerate()
    {
        let mut list = plain.clone();
        if let Some(name) = names.get(i) {
            list.insert(0, (*name).into());
        }
        fonts.families.insert(family, list);
    }
    plain.clear();
    ctx.set_fonts(fonts);

    let ramp: Vec<Color32> = (0..64)
        .map(|i| Color32::from_white_alpha(255 - (i * 255 / 63) as u8))
        .collect();
    let ramp = ColorImage::new([1, 64], ramp);
    let sheen = Sheen(ctx.load_texture("sheen", ramp, TextureOptions::LINEAR));
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("sheen"), sheen));

    for (mode, t) in [(Mode::Light, LIGHT), (Mode::Dark, DARK)] {
        let mut v = if mode == Mode::Dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        v.panel_fill = t.page;
        v.window_fill = if t.dark { t.raised } else { t.card };
        v.window_stroke = Stroke::new(1.0, t.line);
        v.window_corner_radius = CornerRadius::same(ROUND);
        v.menu_corner_radius = CornerRadius::same(9);
        v.override_text_color = Some(t.ink);
        v.weak_text_color = Some(t.ink2);
        v.hyperlink_color = t.accent();
        v.selection.bg_fill = t.accent();
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.line);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(8);
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
        }
        let over = mix(t.raised, t.ink, 0.07);
        (v.widgets.inactive.weak_bg_fill, v.widgets.inactive.bg_fill) = (t.raised, t.raised);
        (v.widgets.hovered.weak_bg_fill, v.widgets.hovered.bg_fill) = (over, over);
        (v.widgets.active.weak_bg_fill, v.widgets.active.bg_fill) = (over, over);
        ctx.set_visuals_of(mode, v);
    }
    ctx.all_styles_mut(|s| {
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(13.0));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(13.0));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(11.5));
        s.text_styles
            .insert(TextStyle::Heading, FontId::new(24.0, wide()));
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.interaction.selectable_labels = false;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
    });
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(bold())
}

pub fn display(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(wide()).size(size)
}

pub fn small(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(theme(ui).ink2)
}

pub fn small_font() -> FontId {
    FontId::proportional(11.5)
}

pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, bold())
}

pub fn wide_font(size: f32) -> FontId {
    FontId::new(size, wide())
}

/// Splits a figure into its numbers, which are true, and its units.
fn parts(text: &str) -> Vec<(bool, Range<usize>)> {
    let is_number = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '−' | '-' | '+');
    let mut out: Vec<(bool, Range<usize>)> = Vec::new();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let kind = is_number(c);
        match out.last_mut() {
            Some((k, range)) if *k == kind => range.end = end,
            _ => out.push((kind, i..end)),
        }
    }
    out
}

/// A figure in large type with smaller, quieter units.
pub fn figure_job(ui: &Ui, text: &str, size: f32) -> LayoutJob {
    let t = theme(ui);
    let mut job = LayoutJob::default();
    let has_number = text.chars().any(|c| c.is_ascii_digit());
    for (number, range) in parts(text) {
        let big = number || !has_number;
        let font = if big {
            wide_font(size)
        } else {
            bold_font((size * 0.58).max(11.0))
        };
        let color = if big { t.ink } else { t.ink2 };
        let part = &text[range];
        // Room before the unit, in the size of the unit.
        let format = TextFormat {
            font_id: font,
            color,
            valign: Align::BOTTOM,
            ..Default::default()
        };
        job.append(part, 0.0, format);
    }
    job.wrap = TextWrapping::no_max_width();
    job
}

pub fn figure(ui: &mut Ui, text: &str, size: f32) -> Response {
    let job = figure_job(ui, text, size);
    ui.add(egui::Label::new(job).selectable(false))
}

/// A figure around the middle of a ring.
pub fn figure_at(ui: &Ui, center: egui::Pos2, text: &str, size: f32) {
    let galley = ui.painter().layout_job(figure_job(ui, text, size));
    let corner = center - galley.size() / 2.0;
    ui.painter().galley(corner, galley, theme(ui).ink);
}

// Motion.

/// Starts the short movement with which a page appears.
pub fn page_opens(ctx: &egui::Context, still: bool) {
    let now = ctx.input(|i| i.time);
    let start = if still { now - 60.0 } else { now };
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("opened"), start));
}

/// How far the page has appeared, from 0 to 1. Moves only for half a second.
pub fn appear(ui: &Ui) -> f32 {
    const SECONDS: f64 = 0.55;
    let now = ui.input(|i| i.time);
    let start = ui
        .data(|d| d.get_temp::<f64>(egui::Id::unique("opened")))
        .unwrap_or(now - 60.0);
    let t = ((now - start) / SECONDS).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    1.0 - (1.0 - t).powi(3)
}

/// Shows that work goes on. egui's own spinner draws the window anew as often as
/// the screen allows, which slows the work down.
pub fn spinner(ui: &mut Ui) {
    const DOTS: usize = 8;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
    let first = (ui.input(|i| i.time) * 12.0) as usize % DOTS;
    let ink = theme(ui).ink2;
    for i in 0..DOTS {
        let turn = std::f32::consts::TAU * ((first + i) % DOTS) as f32 / DOTS as f32;
        let at = rect.center() + Vec2::angled(turn) * 6.5;
        ui.painter()
            .circle_filled(at, 1.5, ink.gamma_multiply((i + 1) as f32 / DOTS as f32));
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(83));
}

// Surfaces.

/// The title of a page, with room for a control at the right.
pub fn header(ui: &mut Ui, text: &str, under: &str, right: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 44.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if under.is_empty() {
                    ui.add_space(6.0);
                }
                ui.heading(text);
                if !under.is_empty() {
                    ui.label(RichText::new(under).color(theme(ui).ink2));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), right);
        },
    );
    ui.add_space(8.0);
}

pub fn title(ui: &mut Ui, text: &str, under: &str) {
    header(ui, text, under, |_| {});
}

fn panel<R>(
    ui: &mut Ui,
    least: f32,
    padding: f32,
    lit: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> (R, Rect) {
    let t = theme(ui);
    let [far, near, fill, light] = std::array::from_fn(|_| ui.painter().add(Shape::Noop));
    let shown = Frame::new()
        .inner_margin(Margin::same(padding as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height((least - 2.0 * padding).max(0.0));
            add(ui)
        });
    let rect = shown.response.rect;
    let radius = CornerRadius::same(ROUND);
    let p = ui.painter();
    if !t.dark {
        let shadow = |y, blur, alpha| Shadow {
            offset: [0, y],
            blur,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        };
        p.set(
            far,
            shadow(6, 22, if lit { 22 } else { 11 }).as_shape(rect, radius),
        );
        p.set(near, shadow(1, 3, 12).as_shape(rect, radius));
    }
    let edge = if lit {
        mix(t.line, t.ink, 0.22)
    } else {
        t.line
    };
    let color = if lit && t.dark {
        mix(t.card, t.ink, 0.025)
    } else {
        t.card
    };
    p.set(
        fill,
        RectShape::new(
            rect,
            radius,
            color,
            Stroke::new(1.0, edge),
            StrokeKind::Inside,
        ),
    );
    if t.dark
        && let Some(Sheen(texture)) = ui.data(|d| d.get_temp::<Sheen>(egui::Id::unique("sheen")))
    {
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let inner = RectShape::filled(rect, radius, Color32::from_white_alpha(9));
        p.set(light, inner.with_texture(texture.id(), whole));
    }
    (shown.inner, rect)
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_h(ui, 0.0, add)
}

/// A card that is at least this tall, to match its neighbours.
pub fn card_h<R>(ui: &mut Ui, least: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let out = panel(ui, least, 16.0, false, add).0;
    ui.add_space(GAP - ui.spacing().item_spacing.y);
    out
}

/// A card that leads somewhere. Tells if it was clicked.
pub fn card_link(ui: &mut Ui, name: &str, least: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let id = ui.scope_id().with(("card", name));
    let lit = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let (_, rect) = panel(ui, least, 16.0, lit, add);
    let click = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    click.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, name));
    ui.add_space(GAP - ui.spacing().item_spacing.y);
    click.clicked()
}

/// Lays out cards in equal columns.
pub fn columns(ui: &mut Ui, count: usize, add: impl FnMut(&mut Ui, usize)) {
    columns_apart(ui, count, GAP, add);
}

/// Lays out equal columns inside a card, which need more room between them.
pub fn inner_columns(ui: &mut Ui, count: usize, add: impl FnMut(&mut Ui, usize)) {
    columns_apart(ui, count, 36.0, add);
}

fn columns_apart(ui: &mut Ui, count: usize, gap: f32, mut add: impl FnMut(&mut Ui, usize)) {
    let spacing = ui.spacing().item_spacing;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.columns(count, |cols| {
            for (i, col) in cols.iter_mut().enumerate() {
                col.spacing_mut().item_spacing = spacing;
                add(col, i);
            }
        });
    });
    // The cards inside have added the room below them already.
    ui.add_space(-spacing.y);
}

/// Two columns, of which the first takes a share of the width.
pub fn split(ui: &mut Ui, share: f32, mut add: impl FnMut(&mut Ui, usize)) {
    let spacing = ui.spacing().item_spacing;
    let all = ui.available_width() - GAP;
    let top = ui.cursor().min;
    let mut bottom = top.y;
    let widths = [(all * share).round(), all - (all * share).round()];
    let mut left = top.x;
    for (i, width) in widths.into_iter().enumerate() {
        let rect = Rect::from_min_size(pos2(left, top.y), vec2(width, ui.available_height()));
        let mut col = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        col.spacing_mut().item_spacing = spacing;
        add(&mut col, i);
        bottom = bottom.max(col.min_rect().bottom());
        left += width + GAP;
    }
    ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(top.x + all + GAP, bottom)));
    ui.add_space(-spacing.y);
}

/// A question or result in front of the page.
pub fn dialog(ctx: &egui::Context, id: &'static str, width: f32, add: impl FnOnce(&mut Ui)) {
    let frame = Frame::popup(&ctx.global_style())
        .corner_radius(CornerRadius::same(18))
        .shadow(Shadow {
            offset: [0, 18],
            blur: 60,
            spread: 0,
            color: Color32::from_black_alpha(110),
        })
        .inner_margin(Margin::same(24));
    egui::Modal::new(egui::Id::unique(id))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width);
            // The usual color of a button is that of the dialog.
            let track = theme(ui).track;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = track;
            add(ui);
        });
}

// Small parts.

/// A symbol on a rounded square in its color.
pub fn chip(ui: &mut Ui, symbol: &str, color: Color32, side: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    paint_chip(ui, rect, symbol, color);
    response
}

pub fn paint_chip(ui: &Ui, rect: Rect, symbol: &str, color: Color32) {
    let t = theme(ui);
    let side = rect.width();
    ui.painter().rect_filled(
        rect,
        side * 0.28,
        t.tint(color, if t.dark { 0.24 } else { 0.14 }),
    );
    let ink = if t.dark {
        mix(color, Color32::WHITE, 0.25)
    } else {
        mix(color, Color32::BLACK, 0.12)
    };
    icons::paint(ui, symbol, rect.center(), side * 0.48, ink);
}

/// The head of a card: a symbol, a name and a line of detail.
pub fn section(ui: &mut Ui, name: &str, detail: &str) {
    ui.horizontal(|ui| {
        ui.label(strong(name).size(14.0));
        if !detail.is_empty() {
            ui.add(egui::Label::new(small(ui, detail)).truncate());
        }
    });
    ui.add_space(4.0);
}

/// A name with a symbol, a figure and a line of help, for a small card.
pub fn stat(ui: &mut Ui, symbol: &str, color: Color32, name: &str, value: &str, help: &str) {
    ui.spacing_mut().item_spacing.y = 3.0;
    label_with_symbol(ui, symbol, color, name);
    ui.add_space(2.0);
    figure(ui, value, 25.0);
    ui.add(egui::Label::new(small(ui, help)).truncate());
}

pub fn label_with_symbol(ui: &mut Ui, symbol: &str, color: Color32, name: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        icons::symbol(ui, symbol, 16.0, 12.5, color);
        ui.label(RichText::new(name).color(theme(ui).ink2));
    });
}

/// A bar on a track, for a share between 0 and 1.
pub fn bar(ui: &mut Ui, width: f32, share: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
    let track = Rect::from_center_size(rect.center(), vec2(width, 6.0));
    let share = if share > 0.0 { share * appear(ui) } else { 0.0 };
    capsule(ui.painter(), track, share, color, theme(ui).track);
    response
}

/// A state with a sign and a word, so that color is never alone.
pub fn status(ui: &mut Ui, state: Status, text: &str) {
    let font = FontId::proportional(13.0);
    let width = (text_width(ui, text, font.clone()) + 23.0).min(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, text));
    icons::paint(
        ui,
        state.symbol(),
        rect.left_center() + vec2(8.0, 0.0),
        13.0,
        state.color(),
    );
    let cell = Rect::from_min_max(rect.min + vec2(22.0, 2.0), rect.max);
    cut_text(ui, cell, text, font, theme(ui).ink);
}

/// A state with a line of detail below its name.
pub fn status_with_detail(ui: &mut Ui, state: Status, text: &str, detail: &str) {
    ui.horizontal(|ui| {
        icons::symbol(ui, state.symbol(), 18.0, 14.0, state.color());
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(text);
            ui.add(egui::Label::new(small(ui, detail)).wrap());
        });
    });
}

/// Something to know about the page, with a button to act on it.
pub fn notice(ui: &mut Ui, state: Status, text: &str, action: Option<&str>) -> bool {
    let mut clicked = false;
    let t = theme(ui);
    Frame::new()
        .fill(t.tint(state.color(), if t.dark { 0.11 } else { 0.09 }))
        .stroke(Stroke::new(1.0, t.tint(state.color(), 0.26)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                icons::symbol(ui, state.symbol(), 20.0, 15.0, state.color());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(action) = action {
                        clicked = ui.button(action).clicked();
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(text).wrap());
                    });
                });
            });
        });
    ui.add_space(GAP - ui.spacing().item_spacing.y);
    clicked
}

/// The one button that a page is about.
pub fn main_button(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    let t = theme(ui);
    let fill = if t.dark { t.accent() } else { rgb(0x2370CD) };
    let text = RichText::new(text).color(Color32::WHITE).family(bold());
    let button = egui::Button::new(text)
        .fill(fill)
        .corner_radius(9)
        .min_size(vec2(0.0, 32.0));
    ui.add_enabled(enabled, button)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

/// A button that is only a symbol. `hint` says what it does.
pub fn icon_button(ui: &mut Ui, symbol: &str, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let t = theme(ui);
    let over = response.hovered() || response.has_focus();
    if over {
        ui.painter().rect_filled(rect, 7, t.raised);
    }
    icons::paint(
        ui,
        symbol,
        rect.center(),
        12.5,
        if over { t.ink } else { t.ink3 },
    );
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, hint));
    response.on_hover_text(hint).clicked()
}

/// A row of choices, of which one is on. Gives the one that was clicked.
pub fn segments(ui: &mut Ui, choices: &[(String, bool)]) -> Option<usize> {
    const HEIGHT: f32 = 30.0;
    let t = theme(ui);
    let text = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), FontId::proportional(12.5), t.ink)
    };
    let galleys: Vec<_> = choices.iter().map(|(name, _)| text(name)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 26.0).collect();
    let all = vec2(widths.iter().sum::<f32>() + 6.0, HEIGHT);
    let (rect, _) = ui.allocate_exact_size(all, Sense::hover());
    ui.painter()
        .rect_filled(rect, 9, if t.dark { t.card } else { t.track });
    if t.dark {
        ui.painter()
            .rect_stroke(rect, 9, Stroke::new(1.0, t.line), StrokeKind::Inside);
    }
    let mut clicked = None;
    let mut x = rect.left() + 3.0;
    for (i, ((name, on), galley)) in choices.iter().zip(galleys).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(widths[i], HEIGHT - 6.0));
        x += widths[i];
        let response = ui.interact(cell, ui.scope_id().with(("segment", name)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(egui::Role::RadioButton, true, *on, name));
        if *on {
            let fill = if t.dark {
                mix(t.raised, t.ink, 0.06)
            } else {
                t.card
            };
            if !t.dark {
                let shadow = Shadow {
                    offset: [0, 1],
                    blur: 3,
                    spread: 0,
                    color: Color32::from_black_alpha(30),
                };
                ui.painter().add(shadow.as_shape(cell, 7));
            }
            ui.painter().rect_filled(cell, 7, fill);
        }
        let color = if *on || response.hovered() {
            t.ink
        } else {
            t.ink2
        };
        let corner = cell.center() - galley.size() / 2.0;
        ui.painter()
            .galley_with_override_text_color(corner, galley, color);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// A switch, as in the settings of macOS.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(36.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, true, *on, name));
    let t = theme(ui);
    let share = ui.ctx().animate_bool_with_time(response.id, *on, 0.14);
    let p = ui.painter();
    p.rect_filled(
        rect,
        11,
        mix(
            if t.dark {
                mix(t.track, t.ink, 0.1)
            } else {
                mix(t.track, t.ink, 0.12)
            },
            t.accent(),
            share,
        ),
    );
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, share);
    p.circle_filled(pos2(x, rect.center().y), 9.0, Color32::WHITE);
    if response.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            13,
            Stroke::new(1.5, t.accent()),
            StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A box to tick.
pub fn tick(ui: &mut Ui, on: &mut bool, enabled: bool, name: &str) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(vec2(24.0, 24.0), sense);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, name));
    let t = theme(ui);
    let cell = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
    let p = ui.painter();
    if *on {
        p.rect_filled(cell, 6, if enabled { t.accent() } else { t.track });
        let c = cell.center();
        let check = vec![
            c + vec2(-3.8, 0.3),
            c + vec2(-1.1, 3.0),
            c + vec2(4.0, -2.9),
        ];
        p.line(check, Stroke::new(1.9, Color32::WHITE));
    } else {
        let strength = if !enabled {
            0.12
        } else if response.hovered() {
            0.55
        } else {
            0.32
        };
        let edge = mix(t.card, t.ink, strength);
        p.rect_stroke(cell, 6, Stroke::new(1.3, edge), StrokeKind::Inside);
    }
    if response.has_focus() {
        p.rect_stroke(
            cell.expand(2.0),
            8,
            Stroke::new(1.5, t.accent()),
            StrokeKind::Outside,
        );
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Right-aligned text in a cell of a fixed width.
pub fn fixed(ui: &mut Ui, width: f32, text: RichText) {
    ui.allocate_ui_with_layout(
        vec2(width, 20.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.set_width(width);
            ui.label(text);
        },
    );
}

/// A name and its value, in a list of facts.
pub fn fact(ui: &mut Ui, name: &str, value: impl Into<String>) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::hover());
    let p = ui.painter();
    p.hline(
        rect.x_range(),
        rect.bottom() + 2.5,
        Stroke::new(1.0, t.line),
    );
    let left = p.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(13.0),
        t.ink2,
    );
    let cell = Rect::from_min_max(pos2(left.right() + 12.0, rect.top()), rect.max);
    let mut job = LayoutJob::simple_singleline(value.into(), FontId::proportional(13.0), t.ink);
    job.wrap = TextWrapping::truncate_at_width(cell.width());
    let galley = p.layout_job(job);
    let corner = pos2(
        cell.right() - galley.size().x,
        cell.center().y - galley.size().y / 2.0,
    );
    p.galley(corner, galley, t.ink);
}

/// The width of a text in one line.
pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::BLACK)
        .size()
        .x
}

/// Text in one line that ends in an ellipsis if its cell is too narrow.
pub fn cut_text(ui: &Ui, rect: Rect, text: &str, font: FontId, color: Color32) {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let galley = p.layout_job(job);
    p.galley(rect.left_top(), galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_split_into_numbers_and_units() {
        let of = |s: &'static str| -> Vec<(bool, &str)> {
            parts(s).into_iter().map(|(n, r)| (n, &s[r])).collect()
        };
        assert_eq!(of("57.2 GB"), [(true, "57.2"), (false, " GB")]);
        assert_eq!(of("38%"), [(true, "38"), (false, "%")]);
        assert_eq!(
            of("2 h 5 min"),
            [(true, "2"), (false, " h "), (true, "5"), (false, " min")]
        );
        assert_eq!(of("Normal"), [(false, "Normal")]);
    }
}
