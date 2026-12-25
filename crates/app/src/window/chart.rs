//! One kind of chart for all pages: lines over time, with one scale.

use std::time::Duration;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use store::LiveSample;

use super::App;
use super::feed::Point;
use super::paint::soft_line;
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
    pub height: f32,
    /// The top of the scale, if it has a natural one.
    pub top: Option<f64>,
    /// The scale never gets smaller than this, so that noise stays small.
    pub least: f64,
    pub text: fn(f64) -> String,
    /// The first series goes up from the middle, and the second one down.
    pub mirror: bool,
}

impl App {
    /// The choice of the time that the charts and lists cover.
    pub fn range_choice(&mut self, ui: &mut Ui) {
        let choices = Range::ALL.map(|r| (r.label().to_owned(), r == self.range));
        if let Some(i) = theme::segments(ui, &choices) {
            self.range = Range::ALL[i];
        }
        self.read_charted(self.range);
    }

    fn read_charted(&mut self, range: Range) {
        let now = store::now();
        if self
            .charted
            .of
            .is_some_and(|(r, at)| r == range && now - at < 60)
        {
            return;
        }
        let Some(store) = &self.store else { return };
        let since = now - range.days() * 86_400;
        let points = store.live_since(since, range.step()).unwrap_or_default();
        self.charted = Past {
            of: Some((range, now)),
            points: points.iter().map(point).collect(),
            used: store
                .use_since(store::today() - range.days_before())
                .unwrap_or_default(),
        };
    }
}

/// Draws the last minutes, or the history if a longer range is chosen.
pub fn chart(
    ui: &mut Ui,
    range: Range,
    live: &[Point],
    past: &[Point],
    c: &Chart,
    series: &[Series],
) {
    let points = if range == Range::Now { live } else { past };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), c.height), Sense::hover());
    let t = theme(ui);
    let p = ui.painter_at(rect.expand(2.0));
    let small = FontId::proportional(10.5);
    let known = points
        .iter()
        .filter(|p| series.iter().any(|s| (s.value)(p).is_some()))
        .count();
    if known < 3 {
        let text = if range == Range::Now {
            "Drawing starts in a few seconds"
        } else {
            "Not enough history yet. The menu bar item adds a point every minute while it runs"
        };
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            theme::small_font(),
            t.ink2,
        );
        return;
    }
    let plot = Rect::from_min_max(rect.min + vec2(58.0, 8.0), rect.max - vec2(6.0, 22.0));
    let end = points[points.len() - 1].at;
    // The first minutes fill the chart from the right.
    let least_span = if range == Range::Now { 30.0 } else { 600.0 };
    let start = points[0].at.min(end - least_span);
    let highest = points
        .iter()
        .flat_map(|p| series.iter().filter_map(|s| (s.value)(p)));
    let highest = highest.fold(c.least, f64::max);
    let step = round_step(c.top.unwrap_or(highest) / if c.mirror { 2.0 } else { 4.0 });
    let top = c
        .top
        .unwrap_or_else(|| (highest * 1.02 / step).ceil() * step);

    let x = |at: f64| plot.left() + ((at - start) / (end - start)) as f32 * plot.width();
    let base = if c.mirror {
        plot.center().y
    } else {
        plot.bottom()
    };
    let room = if c.mirror {
        plot.height() / 2.0
    } else {
        plot.height()
    };
    let y = |v: f64, down: bool| {
        let away = (v / top).min(1.02) as f32 * room;
        if down { base + away } else { base - away }
    };

    let mut value = 0.0;
    while value <= top * 1.001 {
        for down in [false, true] {
            if down && (!c.mirror || value == 0.0) {
                continue;
            }
            let at = y(value, down);
            p.hline(plot.x_range(), at, Stroke::new(1.0, t.line));
            let place = pos2(plot.left() - 8.0, at);
            p.text(
                place,
                Align2::RIGHT_CENTER,
                (c.text)(value),
                small.clone(),
                t.ink3,
            );
        }
        value += step;
    }
    let (marks, unit) = even_times((start, end));
    for at in marks {
        let label = match unit {
            0.0..60.0 => clock_with_seconds(at as i64),
            60.0..DAY => clock(at as i64),
            _ => date(at as i64),
        };
        let half = theme::text_width(ui, &label, small.clone()) / 2.0;
        // A label that would stick out is left out. Moved, it would tell a wrong time.
        if x(at) - half > rect.left() && x(at) + half < rect.right() {
            let place = pos2(x(at), plot.bottom() + 14.0);
            p.text(place, Align2::CENTER_CENTER, label, small.clone(), t.ink3);
        }
    }

    let pause = (range.step() * 5 / 2).max(150) as f64;
    let shown = egui::lerp(plot.left()..=plot.right() + 6.0, theme::appear(ui));
    let drawn = p.with_clip_rect(Rect::from_min_max(rect.min, pos2(shown, rect.max.y)));
    for (i, s) in series.iter().enumerate() {
        let down = c.mirror && i == 1;
        let far = if down { plot.bottom() } else { plot.top() };
        for run in runs(points, s.value, pause) {
            let line: Vec<Pos2> = run
                .iter()
                .map(|[at, v]| pos2(x(*at), y(*v, down)))
                .collect();
            soft_line(&drawn, &line, base, far, s.color, 2.0);
        }
    }

    let Some(pointer) = response
        .hover_pos()
        .filter(|at| plot.expand(4.0).contains(*at))
    else {
        return;
    };
    let at = start + f64::from((pointer.x - plot.left()) / plot.width()) * (end - start);
    let near = points
        .iter()
        .min_by(|a, b| (a.at - at).abs().total_cmp(&(b.at - at).abs()));
    let Some(near) = near else { return };
    p.vline(x(near.at), plot.y_range(), Stroke::new(1.0, t.ink3));
    for (i, s) in series.iter().enumerate() {
        if let Some(v) = (s.value)(near) {
            let dot = pos2(x(near.at), y(v, c.mirror && i == 1));
            p.circle_filled(dot, 6.0, t.card);
            p.circle_filled(dot, 4.0, s.color);
        }
    }
    let when = match range {
        Range::Now => clock_with_seconds(near.at as i64),
        Range::Day => clock(near.at as i64),
        _ => format!("{}, {}", date(near.at as i64), clock(near.at as i64)),
    };
    response.on_hover_ui_at_pointer(|ui| {
        ui.label(theme::small(ui, when));
        for s in series {
            if let Some(v) = (s.value)(near) {
                ui.horizontal(|ui| {
                    dot(ui, s.color);
                    ui.label(theme::strong((c.text)(v)));
                    ui.label(theme::small(ui, s.name));
                });
            }
        }
    });
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// Names a line of a chart next to its value now.
pub fn key(ui: &mut Ui, name: &str, color: Color32, value: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            dot(ui, color);
            ui.label(theme::small(ui, name));
        });
        theme::figure(ui, value, 24.0);
    });
    ui.add_space(26.0);
}

const DAY: f64 = 86_400.0;

/// Up to seven times that a clock on the wall would show, and the step between them.
pub fn even_times((low, high): (f64, f64)) -> (Vec<f64>, f64) {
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
        return (Vec::new(), DAY);
    }
    let step = STEPS
        .into_iter()
        .find(|s| (high - low) / s <= 6.0)
        .unwrap_or(10.0 * DAY);
    // Full hours and days count from midnight here, not from midnight in UTC.
    let ahead = ahead_of_utc(high as i64) as f64;
    let first = ((low + ahead) / step).ceil() as i64;
    let last = ((high + ahead) / step).floor() as i64;
    (
        (first..=last).map(|i| i as f64 * step - ahead).collect(),
        step,
    )
}

/// The smallest of 1, 2 or 5 times a power of ten that is not below `step`.
pub fn round_step(step: f64) -> f64 {
    if step <= 0.0 || !step.is_finite() {
        return 1.0;
    }
    let ten = 10f64.powf(step.log10().floor());
    [1.0, 2.0, 5.0]
        .into_iter()
        .map(|n| n * ten)
        .find(|n| *n >= step * 0.999)
        .unwrap_or(10.0 * ten)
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

/// How many values a small line shows at most, and how many fill it at first.
const SHOWN: usize = 90;
const FILLED: usize = 24;

/// A small line without a scale. The pointer shows the values.
pub fn spark(
    ui: &mut Ui,
    height: f32,
    values: &[f64],
    top: f64,
    color: Color32,
    text: fn(f64) -> String,
) {
    sparks(ui, height, &[(values, color)], top, text);
}

/// One small line, or a second one that goes down from the middle.
pub fn sparks(
    ui: &mut Ui,
    height: f32,
    lines: &[(&[f64], Color32)],
    top: f64,
    text: fn(f64) -> String,
) {
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let t = theme(ui);
    let mirror = lines.len() > 1;
    let base = if mirror {
        rect.center().y
    } else {
        rect.bottom() - 1.0
    };
    let room = if mirror {
        height / 2.0 - 3.0
    } else {
        height - 5.0
    };
    let longest = lines.iter().map(|(v, _)| v.len()).max().unwrap_or(0);
    let shown = longest.clamp(FILLED, SHOWN);
    let step = rect.width() / (shown - 1) as f32;
    let recent = |values: &[f64]| values.len().saturating_sub(SHOWN);
    let all = lines
        .iter()
        .flat_map(|(v, _)| v[recent(v)..].iter().copied());
    let top = all.fold(top, f64::max).max(f64::MIN_POSITIVE);
    let p = ui.painter_at(rect.expand(4.0));
    p.hline(rect.x_range(), base, Stroke::new(1.0, t.line));
    let mut told = Vec::new();
    for (n, (values, color)) in lines.iter().enumerate() {
        let values = &values[recent(values)..];
        let first = shown - values.len();
        let at = |i: usize| {
            let away = (values[i] / top) as f32 * room;
            let y = if n == 1 { base + away } else { base - away };
            pos2(rect.left() + (first + i) as f32 * step, y)
        };
        let line: Vec<Pos2> = (0..values.len()).map(at).collect();
        let far = if n == 1 { rect.bottom() } else { rect.top() };
        soft_line(&p, &line, base, far, *color, 1.8);
        if let Some(end) = line.last() {
            p.circle_filled(*end, 2.6, *color);
        }
        let pointed = response
            .hover_pos()
            .map(|at| ((at.x - rect.left()) / step).round() as usize);
        if let Some(i) = pointed
            .and_then(|i| i.checked_sub(first))
            .filter(|i| *i < values.len())
        {
            p.circle_filled(at(i), 5.0, t.card);
            p.circle_filled(at(i), 3.4, *color);
            told.push(text(values[i]));
        }
    }
    if !told.is_empty() {
        response.on_hover_text_at_pointer(told.join("  /  "));
    }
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
        for (span, step) in [
            (50.0, 10.0),
            (200.0, 60.0),
            (1800.0, 300.0),
            (86_400.0, 14_400.0),
        ] {
            let (marks, unit) = even_times((now - span, now));
            assert!((3..=7).contains(&marks.len()), "{span}: {}", marks.len());
            assert_eq!(unit, step, "{span}");
            let here = |at: f64| at as i64 + ahead_of_utc(at as i64);
            assert!(marks.iter().all(|m| here(*m) % step as i64 == 0), "{span}");
        }
        assert!(even_times((0.0, f64::INFINITY)).0.is_empty());
    }

    #[test]
    fn steps_are_round() {
        assert_eq!(
            (round_step(0.21), round_step(9.9), round_step(5e5)),
            (0.5, 10.0, 5e5)
        );
        assert_eq!(round_step(0.0), 1.0);
    }

    #[test]
    fn a_pause_splits_the_line() {
        let at = |at: f64, celsius| Point {
            at,
            celsius,
            ..Point::default()
        };
        let points = [
            at(0.0, Some(1.0)),
            at(60.0, Some(2.0)),
            at(120.0, None),
            at(500.0, Some(3.0)),
        ];
        let runs = runs(&points, |p| p.celsius, 150.0);
        assert_eq!(runs, [vec![[0.0, 1.0], [60.0, 2.0]], vec![[500.0, 3.0]]]);
    }
}
