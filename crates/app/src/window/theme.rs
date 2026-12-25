//! Colors, fonts and the small parts that the pages share. The colors are a set
//! that was checked for color blindness and contrast in both modes.

use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Margin, Rect, Response, RichText, Sense, Stroke, TextStyle, Theme as Mode, Ui, Vec2, Visuals,
    vec2,
};

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub surface: Color32,
    pub page: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    pub line: Color32,
    pub track: Color32,
    /// The edge of controls.
    pub edge: Color32,
    /// Categories, in an order that keeps neighbours apart for everyone.
    pub series: [Color32; 4],
    pub grew: Color32,
    pub shrank: Color32,
    pub neutral: Color32,
    /// Treemap folders by depth, and files.
    pub folder: [Color32; 2],
    pub file: Color32,
}

const LIGHT: Theme = Theme {
    surface: rgb(0xFFFFFF),
    page: rgb(0xF6F6F6),
    ink: rgb(0x191919),
    ink2: rgb(0x666666),
    line: rgb(0xE7E7E7),
    track: rgb(0xEFEFEF),
    edge: rgb(0xC2C2C2),
    series: [rgb(0x257DE0), rgb(0xF47230), rgb(0x00B894), rgb(0xF2A600)],
    grew: rgb(0xEC4647),
    shrank: rgb(0x257DE0),
    neutral: rgb(0xD9D9D9),
    folder: [rgb(0xCCE3FD), rgb(0x9DC8F7)],
    file: rgb(0xE4E4E4),
};

const DARK: Theme = Theme {
    surface: rgb(0x191919),
    page: rgb(0x0F0F0F),
    ink: rgb(0xEFEFEF),
    ink2: rgb(0x9C9C9C),
    line: rgb(0x303030),
    track: rgb(0x2A2A2A),
    edge: rgb(0x5A5A5A),
    series: [rgb(0x338CED), rgb(0xE76624), rgb(0x00A888), rgb(0xD28E05)],
    grew: rgb(0xEB6263),
    shrank: rgb(0x338CED),
    neutral: rgb(0x484848),
    folder: [rgb(0x12305A), rgb(0x1757AC)],
    file: rgb(0x3A3A3A),
};

pub fn theme(ui: &Ui) -> Theme {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Good,
    Warning,
    Critical,
}

impl Status {
    fn color(self) -> Color32 {
        match self {
            Status::Good => rgb(0x0AAC23),
            Status::Warning => rgb(0xFBB315),
            Status::Critical => rgb(0xDC3C3D),
        }
    }

}

/// The sign of a state. It is drawn, since the Mac's font has no such letters.
fn sign(ui: &mut Ui, state: Status) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
    let (p, c) = (ui.painter(), rect.center());
    let at = |x: f32, y: f32| c + vec2(x, y);
    let white = Stroke::new(1.6, Color32::WHITE);
    match state {
        Status::Good => {
            p.circle_filled(c, 7.0, state.color());
            p.line(vec![at(-3.2, 0.2), at(-0.9, 2.6), at(3.3, -2.4)], white);
        }
        Status::Warning => {
            let corners = vec![at(0.0, -6.5), at(7.2, 6.0), at(-7.2, 6.0)];
            p.add(egui::Shape::convex_polygon(corners, state.color(), Stroke::NONE));
            let dark = Stroke::new(1.6, rgb(0x191919));
            p.line_segment([at(0.0, -2.4), at(0.0, 1.8)], dark);
            p.circle_filled(at(0.0, 4.0), 0.9, rgb(0x191919));
        }
        Status::Critical => {
            p.circle_filled(c, 7.0, state.color());
            p.line_segment([at(-2.5, -2.5), at(2.5, 2.5)], white);
            p.line_segment([at(2.5, -2.5), at(-2.5, 2.5)], white);
        }
    }
}

/// Shows that work goes on. egui's own spinner draws the window anew as often as
/// the screen allows, which slows the work down.
pub fn spinner(ui: &mut Ui) {
    const DOTS: usize = 8;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    let first = (ui.input(|i| i.time) * 12.0) as usize % DOTS;
    let ink = theme(ui).ink2;
    for i in 0..DOTS {
        let turn = std::f32::consts::TAU * ((first + i) % DOTS) as f32 / DOTS as f32;
        let at = rect.center() + Vec2::angled(turn) * 6.0;
        ui.painter().circle_filled(at, 1.4, ink.gamma_multiply((i + 1) as f32 / DOTS as f32));
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(83));
}

/// Points right when closed and down when open.
pub fn chevron(ui: &mut Ui, open: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let c = rect.center();
    let points = if open {
        vec![c + vec2(-3.5, -1.8), c + vec2(0.0, 1.8), c + vec2(3.5, -1.8)]
    } else {
        vec![c + vec2(-1.8, -3.5), c + vec2(1.8, 0.0), c + vec2(-1.8, 3.5)]
    };
    ui.painter().line(points, Stroke::new(1.5, theme(ui).ink2));
}

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // The Mac's own font. Without it, egui's built-in one is used.
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
        let mut strong = FontData::from_owned(bytes.clone());
        strong.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 600.0)]);
        fonts.font_data.insert("sf".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.font_data.insert("sf-bold".into(), Arc::new(strong));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "sf".into());
    }
    let mut family = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if fonts.font_data.contains_key("sf-bold") {
        family.insert(0, "sf-bold".into());
    }
    fonts.families.insert(bold(), family);
    ctx.set_fonts(fonts);

    for (mode, t) in [(Mode::Light, LIGHT), (Mode::Dark, DARK)] {
        let mut v = if mode == Mode::Dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = t.page;
        v.window_fill = t.surface;
        v.window_stroke = Stroke::new(1.0, t.line);
        v.override_text_color = Some(t.ink);
        v.weak_text_color = Some(t.ink2);
        v.hyperlink_color = t.series[0];
        v.selection.bg_fill = t.series[0];
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.line);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.corner_radius = CornerRadius::same(6);
        }
        v.widgets.inactive.weak_bg_fill = t.track;
        v.widgets.inactive.bg_fill = t.track;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.edge);
        ctx.set_visuals_of(mode, v);
    }
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        s.text_styles.insert(TextStyle::Heading, FontId::new(20.0, bold()));
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.interaction.selectable_labels = false;
    });
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(bold())
}

pub fn small(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(theme(ui).ink2)
}

pub fn title(ui: &mut Ui, text: &str, under: &str) {
    ui.heading(text);
    if !under.is_empty() {
        ui.label(RichText::new(under).color(theme(ui).ink2));
    }
    ui.add_space(6.0);
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme(ui);
    Frame::new()
        .fill(t.surface)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A number with its name above it and a line of help below.
pub fn tile(ui: &mut Ui, name: &str, value: &str, help: &str) {
    tile_with_link(ui, name, value, help, "");
}

/// A tile with a link after the help. Tells if the link was clicked.
pub fn tile_with_link(ui: &mut Ui, name: &str, value: &str, help: &str, link: &str) -> bool {
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(name).color(theme(ui).ink2));
        ui.label(RichText::new(value).size(26.0).family(bold()));
        ui.horizontal(|ui| {
            ui.label(small(ui, help));
            !link.is_empty() && ui.link(RichText::new(link).small().color(theme(ui).series[0])).clicked()
        })
        .inner
    })
}

/// Lays out equal columns with a gap, all as tall as the tallest was before.
pub fn columns(ui: &mut Ui, count: usize, mut add: impl FnMut(&mut Ui, usize)) {
    ui.columns(count, |cols| {
        for (i, col) in cols.iter_mut().enumerate() {
            add(col, i);
        }
    });
}

/// A question or result in front of the page.
pub fn dialog(ctx: &egui::Context, id: &'static str, width: f32, add: impl FnOnce(&mut Ui)) {
    let frame = Frame::popup(&ctx.global_style())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(20));
    egui::Modal::new(egui::Id::unique(id)).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        add(ui);
    });
}

/// A thin bar on a track, for a share between 0 and 1.
pub fn bar(ui: &mut Ui, width: f32, share: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
    let track = Rect::from_center_size(rect.center(), vec2(width, 8.0));
    let p = ui.painter();
    p.rect_filled(track, 4, theme(ui).track);
    if share > 0.0 {
        let mut fill = track;
        fill.set_width((track.width() * share.min(1.0)).max(3.0));
        p.rect_filled(fill, 4, color);
    }
    response
}

/// Parts of a whole in one row, with a gap between them.
pub fn split_bar(ui: &mut Ui, parts: &[(&str, u64, Color32)], text: impl Fn(u64) -> String) {
    let total: u64 = parts.iter().map(|p| p.1).sum();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let mut x = rect.left();
    for (i, (name, bytes, color)) in parts.iter().enumerate() {
        let w = width * (*bytes as f32 / total.max(1) as f32);
        let part = Rect::from_min_size(egui::pos2(x, rect.top()), vec2((w - 2.0).max(1.0), 26.0));
        x += w;
        ui.painter().rect_filled(part, 4, *color);
        ui.interact(part, ui.scope_id().with(("part", i)), Sense::hover())
            .on_hover_text_at_pointer(format!("{name}: {}", text(*bytes)));
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (name, bytes, color) in parts {
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().rect_filled(dot, 3, *color);
            ui.label(*name);
            ui.label(RichText::new(text(*bytes)).color(theme(ui).ink2));
            ui.add_space(10.0);
        }
    });
}

/// A state with a line of detail below its name.
pub fn status_with_detail(ui: &mut Ui, state: Status, text: &str, detail: &str) {
    ui.horizontal(|ui| {
        sign(ui, state);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(text);
            ui.add(egui::Label::new(small(ui, detail)).wrap());
        });
    });
}

/// A state with a sign and a word, so that color is never alone.
pub fn status(ui: &mut Ui, state: Status, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        sign(ui, state);
        ui.label(text);
    });
}

pub fn notice(ui: &mut Ui, state: Status, text: &str, button: Option<&str>) -> bool {
    let mut clicked = false;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            sign(ui, state);
            if let Some(button) = button {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    clicked = ui.button(button).clicked();
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(text).wrap());
                    });
                });
            } else {
                ui.add(egui::Label::new(text).wrap());
            }
        });
    });
    clicked
}

/// The one button that a page is about.
pub fn main_button(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    let color = theme(ui).series[0];
    let text = RichText::new(text).color(Color32::WHITE).family(bold());
    ui.add_enabled(enabled, egui::Button::new(text).fill(color).stroke(Stroke::new(1.0, color))).clicked()
}

/// A choice in a row or list, of which one is on.
pub fn choice(ui: &Ui, text: impl Into<String>, on: bool) -> egui::Button<'static> {
    let ink = if on { Color32::WHITE } else { theme(ui).ink };
    let button = egui::Button::new(RichText::new(text).color(ink)).selected(on);
    if on { button.stroke(Stroke::new(1.0, theme(ui).series[0])) } else { button }
}

/// The width of a text in one line.
pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    let font = FontId::proportional(size);
    ui.painter().layout_no_wrap(text.to_owned(), font, Color32::BLACK).size().x
}

/// Text in one line that ends in an ellipsis if its cell is too narrow.
pub fn cut_text(ui: &Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    let mut job =
        LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let p = ui.painter().with_clip_rect(rect);
    let galley = p.layout_job(job);
    p.galley(rect.left_top(), galley, color);
}
