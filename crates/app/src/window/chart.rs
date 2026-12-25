//! One kind of chart for all pages: lines over time, with one scale.

use std::time::Duration;

use eframe::egui::{self, Color32, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_plot::{GridInput, GridMark, HoverPosition, Line, Plot, PlotPoints};
use store::LiveSample;

use super::App;
use super::feed::Point;
use super::theme::{self, theme};
use crate::format::{ahead_of_utc, clock, clock_with_seconds, date};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Now,
    Day,
    Week,
    Month,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::Now, Range::Day, Range::Week, Range::Month];

    fn label(self) -> &'static str {
        match self {
            Range::Now => "Last minutes",
            Range::Day => "24 hours",
            Range::Week => "7 days",
            Range::Month => "30 days",
        }
    }

    fn days(self) -> i64 {
        match self {
            Range::Now | Range::Day => 1,
            Range::Week => 7,
            Range::Month => 30,
        }
    }

    /// Days of use by app that go with this range, before today.
    pub fn days_before(self) -> i64 {
        self.days() - 1
    }

    pub fn use_label(self) -> &'static str {
        match self {
            Range::Now | Range::Day => "today",
            Range::Week => "in 7 days",
            Range::Month => "in 30 days",
        }
    }

    /// Seconds between two points. A longer pause is a gap in the line.
    fn step(self) -> i64 {
        match self {
            Range::Now => 2,
            Range::Day => 120,
            Range::Week => 900,
            Range::Month => 3600,
        }
    }
}

/// The history that the charts show, read again once a minute.
#[derive(Default)]
pub struct Past {
    of: Option<(Range, i64)>,
    pub points: Vec<Point>,
    pub used: Vec<store::AppUse>,
}

fn point(s: &LiveSample) -> Point {
    let rate = |bytes: f64| bytes / s.seconds.max(0.001);
    Point {
        at: s.at as f64,
        cpu: s.cpu,
        gpu: s.gpu,
        memory: 0.0,
        received: rate(s.received),
        sent: rate(s.sent),
        read: rate(s.read),
        written: rate(s.written),
        celsius: s.celsius,
        watts: s.watts,
        battery: s.battery,
    }
}

pub struct Series {
    pub name: &'static str,
    pub color: Color32,
    pub value: fn(&Point) -> Option<f64>,
}

pub struct Chart {
    pub id: &'static str,
    /// The top of the scale, if it has a natural one.
    pub top: Option<f64>,
    /// The scale never gets smaller than this, so that noise stays small.
    pub least: f64,
    pub text: fn(f64) -> String,
}

impl App {
    /// The choice of the time that the charts and lists cover.
    pub fn range_choice(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for range in Range::ALL {
                if ui.add(theme::choice(ui, range.label(), self.range == range)).clicked() {
                    self.range = range;
                }
            }
        });
        ui.add_space(2.0);
        self.read_charted(self.range);
    }

    fn read_charted(&mut self, range: Range) {
        let now = store::now();
        if self.charted.of.is_some_and(|(r, at)| r == range && now - at < 60) {
            return;
        }
        let Some(store) = &self.store else { return };
        let since = now - range.days() * 86_400;
        let points = store.live_since(since, range.step()).unwrap_or_default();
        self.charted = Past {
            of: Some((range, now)),
            points: points.iter().map(point).collect(),
            used: store.use_since(store::today() - range.days_before()).unwrap_or_default(),
        };
    }
}

/// Draws the last minutes, or the history if a longer range is chosen.
pub fn chart(ui: &mut Ui, range: Range, live: &[Point], past: &[Point], c: &Chart, series: &[Series]) {
    let points = if range == Range::Now { live } else { past };
    if series.len() > 1 {
        legend(ui, series);
    }
    if points.iter().filter(|p| series.iter().any(|s| (s.value)(p).is_some())).count() < 3 {
        ui.label(theme::small(
            ui,
            "Not enough history yet. The menu bar item adds a point every minute while it runs.",
        ));
        return;
    }
    let pause = (range.step() * 5 / 2).max(150) as f64;
    let highest = points.iter().flat_map(|p| series.iter().filter_map(|s| (s.value)(p)));
    let top = c.top.unwrap_or_else(|| highest.fold(c.least, f64::max) * 1.05);
    let (text, long) = (c.text, range.days() > 1);
    let live = range == Range::Now;
    let when = move |at: f64| match at as i64 {
        at if long => format!("{} {}", date(at), clock(at)),
        at if live => clock_with_seconds(at),
        at => clock(at),
    };
    Plot::new(c.id)
        .height(170.0)
        .include_y(0.0)
        .include_y(top)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .allow_axis_zoom_drag(false)
        .show_background(false)
        .show_grid([false, true])
        .x_grid_spacer(|input| even_times(input.bounds))
        .y_grid_spacer(even_steps)
        .y_axis_min_width(62.0)
        .x_axis_formatter(move |mark, range| {
            let at = mark.value as i64;
            let span = range.end() - range.start();
            // A label this close to the end would stick out of the card.
            if range.end() - mark.value < 0.04 * span {
                return String::new();
            }
            match mark.step_size {
                0.0..60.0 => clock_with_seconds(at),
                60.0..DAY => clock(at),
                _ => date(at),
            }
        })
        .y_axis_formatter(move |mark, _| text(mark.value))
        .label_formatter(move |at| match at {
            HoverPosition::NearDataPoint { plot_name, position, .. } => {
                Some(format!("{}\n{plot_name}: {}", when(position.x), text(position.y)))
            }
            HoverPosition::Elsewhere { .. } => None,
        })
        .show(ui, |plot| {
            for s in series {
                for run in runs(points, s.value, pause) {
                    let mut line = Line::new(s.name, PlotPoints::from(run)).color(s.color).width(2.0);
                    if series.len() == 1 {
                        line = line.fill(0.0).fill_alpha(0.1);
                    }
                    plot.line(line);
                }
            }
        });
}

const DAY: f64 = 86_400.0;

/// Up to seven marks at times that a clock on the wall would show.
pub fn even_times((low, high): (f64, f64)) -> Vec<GridMark> {
    const MINUTE: f64 = 60.0;
    const HOUR: f64 = 3600.0;
    const STEPS: [f64; 17] = [
        5.0,
        10.0,
        30.0,
        MINUTE,
        2.0 * MINUTE,
        5.0 * MINUTE,
        10.0 * MINUTE,
        15.0 * MINUTE,
        30.0 * MINUTE,
        HOUR,
        2.0 * HOUR,
        4.0 * HOUR,
        6.0 * HOUR,
        12.0 * HOUR,
        DAY,
        2.0 * DAY,
        5.0 * DAY,
    ];
    if !(high - low).is_finite() || high - low > 100.0 * DAY {
        return Vec::new();
    }
    let step = STEPS.into_iter().find(|s| (high - low) / s <= 6.0).unwrap_or(10.0 * DAY);
    // Full hours and days count from midnight here, not from midnight in UTC.
    let ahead = ahead_of_utc(high as i64) as f64;
    let first = ((low + ahead) / step).ceil() as i64;
    let last = ((high + ahead) / step).floor() as i64;
    let marks = first..=last;
    marks.map(|i| GridMark { value: i as f64 * step - ahead, step_size: step }).collect()
}

/// Up to six lines at round numbers, so that each has room for its label.
fn even_steps(input: GridInput) -> Vec<GridMark> {
    let (low, high) = input.bounds;
    let step = round_step((high - low) / 5.0);
    let first = (low / step).ceil() as i64;
    let last = (high / step).floor() as i64;
    (first..=last).map(|i| GridMark { value: i as f64 * step, step_size: step }).collect()
}

/// The smallest of 1, 2 or 5 times a power of ten that is not below `step`.
fn round_step(step: f64) -> f64 {
    if step <= 0.0 || !step.is_finite() {
        return 1.0;
    }
    let ten = 10f64.powf(step.log10().floor());
    [1.0, 2.0, 5.0].into_iter().map(|n| n * ten).find(|n| *n >= step).unwrap_or(10.0 * ten)
}

/// A pause, such as a night asleep, splits the line.
fn runs(points: &[Point], value: fn(&Point) -> Option<f64>, pause: f64) -> Vec<Vec<[f64; 2]>> {
    let mut runs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut before = f64::NEG_INFINITY;
    for p in points {
        let Some(v) = value(p) else { continue };
        if p.at - before > pause {
            runs.push(Vec::new());
        }
        before = p.at;
        if let Some(run) = runs.last_mut() {
            run.push([p.at, v]);
        }
    }
    runs
}

fn legend(ui: &mut Ui, series: &[Series]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for s in series {
            let (dot, _) = ui.allocate_exact_size(vec2(14.0, 10.0), Sense::hover());
            ui.painter().hline(dot.x_range(), dot.center().y, Stroke::new(2.5, s.color));
            ui.label(theme::small(ui, s.name));
            ui.add_space(8.0);
        }
    });
}

/// A small line without a scale, for a tile. The pointer shows the value.
pub fn spark(ui: &mut Ui, values: &[f64], top: f64, color: Color32, text: fn(f64) -> String) {
    const SHOWN: usize = 90;
    let values = &values[values.len().saturating_sub(SHOWN)..];
    let size = vec2(ui.available_width(), 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let top = values.iter().copied().fold(top, f64::max).max(f64::MIN_POSITIVE);
    let step = rect.width() / (SHOWN - 1) as f32;
    let first = SHOWN - values.len();
    let at = |i: usize, v: f64| {
        let x = rect.left() + (first + i) as f32 * step;
        pos2(x, rect.bottom() - 1.0 - (v / top) as f32 * (rect.height() - 3.0))
    };
    let line: Vec<_> = values.iter().enumerate().map(|(i, v)| at(i, *v)).collect();
    let p = ui.painter_at(rect.expand(1.0));
    p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme(ui).line));
    if line.len() > 1 {
        p.line(line, Stroke::new(1.8, color));
    }
    let Some(pointer) = response.hover_pos() else { return };
    let i = ((pointer.x - rect.left()) / step).round() as usize;
    if let Some(v) = i.checked_sub(first).and_then(|i| values.get(i)) {
        p.circle_filled(at(i - first, *v), 3.5, color);
        response.on_hover_text_at_pointer(text(*v));
    }
}

/// A line that names a value, for facts in a card.
pub fn fact(ui: &mut Ui, name: &str, value: impl Into<String>) {
    ui.horizontal(|ui| {
        let left = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(vec2(130.0, 18.0), left, |ui| {
            ui.set_width(130.0);
            ui.label(RichText::new(name).color(theme(ui).ink2));
        });
        ui.add(egui::Label::new(value.into()).truncate());
    });
}

/// Asks for the next frame when nothing else does, so that a page starts to live.
pub fn wait(ui: &mut Ui) {
    theme::spinner(ui);
    ui.ctx().request_repaint_after(Duration::from_millis(200));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_those_of_a_clock() {
        let now = 1_798_171_517.0;
        for (span, step) in [(50.0, 10.0), (200.0, 60.0), (1800.0, 300.0), (86_400.0, 14_400.0)] {
            let marks = even_times((now - span, now));
            assert!((3..=7).contains(&marks.len()), "{span}: {}", marks.len());
            assert!(marks.iter().all(|m| m.step_size == step), "{span}");
            let here = |m: &GridMark| m.value as i64 + ahead_of_utc(m.value as i64);
            assert!(marks.iter().all(|m| here(m) % step as i64 == 0), "{span}");
        }
        assert!(even_times((0.0, f64::INFINITY)).is_empty());
    }

    #[test]
    fn steps_are_round() {
        assert_eq!((round_step(0.21), round_step(9.9), round_step(5e5)), (0.5, 10.0, 5e5));
        assert_eq!(round_step(0.0), 1.0);
    }

    #[test]
    fn a_pause_splits_the_line() {
        let at = |at: f64, celsius| Point { at, celsius, ..Point::default() };
        let points =
            [at(0.0, Some(1.0)), at(60.0, Some(2.0)), at(120.0, None), at(500.0, Some(3.0))];
        let runs = runs(&points, |p| p.celsius, 150.0);
        assert_eq!(runs, [vec![[0.0, 1.0], [60.0, 2.0]], vec![[500.0, 3.0]]]);
    }
}
