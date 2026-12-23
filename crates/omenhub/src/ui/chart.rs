//! A line chart of the last minutes: drawn from what was measured, redrawn with every reading
//! without building the page again, and readable at any moment with the pointer or arrow keys.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rune::{
    Align, Color, El, Key, KeyEvent, LineCap, Live, LiveRev, LiveText, Shadow, Shape, ShapeGradient, Tx, canvas_with_live, col,
    el, row, text,
};
use rune_kit::Kit;

use super::plot::{Frame, round_scale, smooth, wash};
use super::{card, card_head, swatch};
use crate::app::App;
use crate::history::{History, Row, Series, Summary};
use crate::now::{Degrees, UNKNOWN, watts};
use crate::theme::{Look, NUMBER, NUMBER_MEDIUM, TICK};

/// How far back the charts look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    #[default]
    Minute,
    TenMinutes,
    Hour,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Minute, Range::TenMinutes, Range::Hour];

    pub fn id(self) -> &'static str {
        match self {
            Range::Minute => "minute",
            Range::TenMinutes => "ten-minutes",
            Range::Hour => "hour",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Range::Minute => "1 min",
            Range::TenMinutes => "10 min",
            Range::Hour => "1 hour",
        }
    }

    pub fn seconds(self) -> f64 {
        match self {
            Range::Minute => 60.0,
            Range::TenMinutes => 600.0,
            Range::Hour => 3600.0,
        }
    }

    fn ticks(self) -> &'static [&'static str] {
        match self {
            Range::Minute => &["60 s", "45 s", "30 s", "15 s"],
            Range::TenMinutes => &["10 min", "8 min", "6 min", "4 min", "2 min"],
            Range::Hour => &["60 min", "45 min", "30 min", "15 min"],
        }
    }
}

/// Whose line it is. A thing keeps its colour in every chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Cpu,
    Gpu,
    /// What goes out, or the one thing there is.
    Third,
    /// What comes in, beside what goes out.
    Muted,
    /// The one thing there is, beside such a pair.
    Strong,
}

impl Ink {
    pub fn color(self, look: &Look) -> Color {
        match self {
            Ink::Cpu => look.cpu,
            Ink::Gpu => look.gpu,
            Ink::Third => look.third,
            Ink::Muted => look.k.c.icon_muted,
            Ink::Strong => look.k.c.icon_base,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub series: Series,
    pub name: &'static str,
    pub ink: Ink,
}

/// What the numbers of a chart count. `top` is the end of its scale: all numbers of a chart have one
/// unit, and the largest decides between kB and MB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Temperature,
    Watts,
    Rpm,
    Percent,
    /// Of data, from bytes a second.
    Rate,
    Millis,
}

impl Unit {
    fn name(self, degrees: Degrees, top: f32) -> &'static str {
        match self {
            Unit::Temperature => degrees.unit(),
            Unit::Watts => "W",
            Unit::Rpm => "rpm",
            Unit::Percent => "%",
            Unit::Rate => rate_unit(top).1,
            Unit::Millis => "ms",
        }
    }

    /// A number along the axis. Those are round.
    fn tick(self, value: f32, degrees: Degrees, top: f32) -> String {
        let plain = |v: f32| ((v * 100.0).round() / 100.0).to_string();
        match self {
            Unit::Watts | Unit::Millis => plain(value),
            Unit::Rate => plain(value / rate_unit(top).0),
            _ => self.show(value, degrees, top),
        }
    }

    fn show(self, value: f32, degrees: Degrees, top: f32) -> String {
        match self {
            Unit::Temperature => format!("{:.0}", degrees.of(value)),
            Unit::Watts => watts(Some(value)).unwrap_or_default(),
            Unit::Rpm => format!("{value:.0}"),
            Unit::Percent => format!("{:.0}", value * 100.0),
            Unit::Rate => brief(value / rate_unit(top).0),
            Unit::Millis => brief(value),
        }
    }
}

/// The bytes a second that a scale up to `top` counts in, and what they are called.
fn rate_unit(top: f32) -> (f32, &'static str) {
    match top {
        t if t < 1e6 => (1e3, "kB/s"),
        t if t < 1e9 => (1e6, "MB/s"),
        _ => (1e9, "GB/s"),
    }
}

/// With as many digits as can be read at a glance.
pub fn brief(value: f32) -> String {
    match value {
        v if v < 0.005 => "0".to_owned(),
        v if v < 0.995 => format!("{v:.2}"),
        v if v < 9.95 => format!("{v:.1}"),
        v => format!("{v:.0}"),
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Scale {
    /// Always the same, so that a glance is enough.
    Fixed { lo: f32, hi: f32, step: f32 },
    /// From zero to a round number above everything shown, but at least to `least`.
    FromZero { least: f32 },
    /// The same on both sides of zero.
    Signed { least: f32 },
}

/// What a chart shows.
#[derive(Debug)]
pub struct Plot {
    pub key: &'static str,
    pub title: &'static str,
    pub lines: &'static [Line],
    pub unit: Unit,
    pub scale: Scale,
}

/// The charts there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartId {
    Temperature,
    Power,
    Load,
    Fans,
    Battery,
    Speed,
    Delay,
}

const CPU: (&str, Ink) = ("Processor", Ink::Cpu);
const GPU: (&str, Ink) = ("Graphics", Ink::Gpu);

const fn line(series: Series, (name, ink): (&'static str, Ink)) -> Line {
    Line { series, name, ink }
}

static PLOTS: [Plot; 7] = [
    Plot {
        key: "chart-temperature",
        title: "Temperature",
        lines: &[line(Series::CpuTemp, CPU), line(Series::GpuTemp, GPU)],
        unit: Unit::Temperature,
        scale: Scale::Fixed { lo: 20.0, hi: 100.0, step: 20.0 },
    },
    Plot {
        key: "chart-power",
        title: "Power",
        lines: &[line(Series::CpuWatts, CPU), line(Series::GpuWatts, GPU)],
        unit: Unit::Watts,
        scale: Scale::FromZero { least: 30.0 },
    },
    Plot {
        key: "chart-load",
        title: "Load",
        lines: &[line(Series::CpuLoad, CPU), line(Series::GpuLoad, GPU)],
        unit: Unit::Percent,
        scale: Scale::Fixed { lo: 0.0, hi: 1.0, step: 0.25 },
    },
    Plot {
        key: "chart-fans",
        title: "Fan speed",
        lines: &[line(Series::CpuFan, ("Processor fan", Ink::Cpu)), line(Series::GpuFan, ("Graphics fan", Ink::Gpu))],
        unit: Unit::Rpm,
        scale: Scale::Fixed { lo: 0.0, hi: 8000.0, step: 2000.0 },
    },
    Plot {
        key: "chart-battery",
        title: "Into and out of the battery",
        lines: &[line(Series::BatteryWatts, ("Battery", Ink::Third))],
        unit: Unit::Watts,
        scale: Scale::Signed { least: 20.0 },
    },
    Plot {
        key: "chart-speed",
        title: "Speed",
        lines: &[line(Series::NetDown, ("Down", Ink::Muted)), line(Series::NetUp, ("Up", Ink::Third))],
        unit: Unit::Rate,
        scale: Scale::FromZero { least: 1e5 },
    },
    Plot {
        key: "chart-delay",
        title: "Delay to the router",
        lines: &[line(Series::Delay, ("Router", Ink::Strong))],
        unit: Unit::Millis,
        scale: Scale::FromZero { least: 10.0 },
    },
];

/// What the painter needs at the moment it draws.
#[derive(Debug)]
struct Shown {
    range: Cell<Range>,
    /// The scale: its ends and the distance between its lines.
    scale: Cell<[f32; 3]>,
    /// Where the reader points, as a share of the width.
    cursor: Cell<Option<f32>>,
    width: Cell<f32>,
}

#[derive(Debug)]
struct Tip {
    at: Live<[f32; 2]>,
    shown: Live<f32>,
    time: LiveText,
    values: Vec<LiveText>,
}

/// Columns of the table under a chart.
const COLUMNS: [&str; 4] = ["Now", "Low", "Average", "High"];

#[derive(Debug)]
pub struct Chart {
    plot: &'static Plot,
    history: Rc<RefCell<History>>,
    shown: Rc<Shown>,
    rev: LiveRev,
    cells: Vec<[LiveText; COLUMNS.len()]>,
    tip: Tip,
}

const HEIGHT: f32 = 152.0;
const GUTTER: f32 = 36.0;
/// Room for the marker at the newest value.
const INSET: f32 = 6.0;
const PAD_X: f32 = 18.0;
/// The box with the numbers at the pointer. They change without a new layout, so it has to be wide
/// enough for the longest from the start.
const TIP_W: f32 = 188.0;
/// How far it keeps from the pointer, and from the edge of the card.
const TIP_AWAY: f32 = 14.0;
const TIP_EDGE: f32 = 4.0;
/// The least width of a chart's card: the box finds room there wherever the pointer is.
pub const LEAST_W: f32 = 2.0 * (TIP_W + TIP_AWAY + TIP_EDGE);

/// Where the box begins for a pointer at `x` of a plot this wide: beside it, never off the card.
fn beside(x: f32, width: f32) -> f32 {
    let right = x + TIP_AWAY;
    if right + TIP_W <= width + INSET + PAD_X - TIP_EDGE { right } else { x - TIP_AWAY - TIP_W }
}

impl Chart {
    pub fn all(history: &Rc<RefCell<History>>) -> [Chart; PLOTS.len()] {
        std::array::from_fn(|i| Chart::new(&PLOTS[i], history.clone()))
    }

    fn new(plot: &'static Plot, history: Rc<RefCell<History>>) -> Chart {
        let cell = |_| LiveText::new(UNKNOWN);
        let shown = Shown {
            range: Cell::default(),
            scale: Cell::new([0.0, 1.0, 1.0]),
            cursor: Cell::default(),
            width: Cell::default(),
        };
        Chart {
            plot,
            history,
            shown: Rc::new(shown),
            rev: LiveRev::new(),
            cells: plot.lines.iter().map(|_| std::array::from_fn(cell)).collect(),
            tip: Tip {
                at: Live::new([0.0; 2]),
                shown: Live::new(0.0),
                time: LiveText::new(""),
                values: plot.lines.iter().map(|_| LiveText::new(UNKNOWN)).collect(),
            },
        }
    }

    /// Takes in what was measured since. True if the numbers along the axis changed, which the
    /// page has to be built again for.
    pub fn refresh(&self, range: Range, degrees: Degrees) -> bool {
        let history = self.history.borrow();
        let seconds = range.seconds();
        let summaries: Vec<Option<Summary>> =
            self.plot.lines.iter().map(|l| history.summary(l.series, seconds)).collect();
        let scale = match self.plot.scale {
            Scale::Fixed { lo, hi, step } => [lo, hi, step],
            Scale::FromZero { least } => {
                let highest = summaries.iter().flatten().map(|s| s.max).fold(least, f32::max);
                let (hi, step) = round_scale(highest);
                [0.0, hi, step]
            }
            Scale::Signed { least } => {
                let farthest = summaries.iter().flatten().map(|s| s.max.max(-s.min)).fold(least, f32::max);
                let (hi, _) = round_scale(farthest);
                [-hi, hi, hi / 2.0]
            }
        };
        let changed = self.shown.scale.replace(scale) != scale || self.shown.range.replace(range) != range;
        for ((line, cells), summary) in self.plot.lines.iter().zip(&self.cells).zip(&summaries) {
            let now = history.last().and_then(|r| r.get(line.series));
            let values = [now, summary.map(|s| s.min), summary.map(|s| s.mean), summary.map(|s| s.max)];
            for (cell, value) in cells.iter().zip(values) {
                cell.set(self.show(value, degrees));
            }
        }
        drop(history);
        self.point(self.shown.cursor.get(), degrees);
        self.rev.bump();
        changed
    }

    fn show(&self, value: Option<f32>, degrees: Degrees) -> String {
        value.map_or_else(|| UNKNOWN.to_owned(), |v| self.plot.unit.show(v, degrees, self.top()))
    }

    fn unit(&self, degrees: Degrees) -> &'static str {
        self.plot.unit.name(degrees, self.top())
    }

    fn top(&self) -> f32 {
        self.shown.scale.get()[1]
    }

    /// Reads the chart at a share of its width, or stops reading it.
    pub fn point(&self, share: Option<f32>, degrees: Degrees) {
        let history = self.history.borrow();
        let row = share.and_then(|s| history.nearest(self.time_at(&history, s))).copied();
        let share = share.filter(|_| row.is_some());
        let was = self.shown.cursor.replace(share);
        if let (Some(row), Some(share)) = (row, share) {
            let age = history.last().map_or(0.0, |l| l.at - row.at);
            self.tip.time.set(ago(age));
            for (line, value) in self.plot.lines.iter().zip(&self.tip.values) {
                value.set(match row.get(line.series) {
                    Some(v) => format!("{} {}", self.show(Some(v), degrees), self.unit(degrees)),
                    None => UNKNOWN.to_owned(),
                });
            }
            let width = self.shown.width.get();
            self.tip.at.set([beside(share * width, width), 8.0]);
        }
        self.tip.shown.set(if share.is_some() { 1.0 } else { 0.0 });
        if was != share {
            self.rev.bump();
        }
    }

    fn time_at(&self, history: &History, share: f32) -> f64 {
        let now = history.last().map_or(0.0, |r| r.at);
        now - self.shown.range.get().seconds() * f64::from(1.0 - share)
    }

    /// Arrow keys walk along the chart. False for keys that mean nothing here.
    pub fn key(&self, event: &KeyEvent, degrees: Degrees) -> bool {
        let step = if event.mods.shift { 0.1 } else { 1.0 / 60.0 };
        let from = self.shown.cursor.get();
        let to = match event.key {
            Key::Left => from.map_or(1.0, |s| s - step),
            Key::Right => from.map_or(1.0, |s| s + step),
            Key::Home => 0.0,
            Key::End => 1.0,
            Key::Escape if from.is_some() => {
                self.point(None, degrees);
                return true;
            }
            _ => return false,
        };
        self.point(Some(to.clamp(0.0, 1.0)), degrees);
        true
    }
}

fn ago(seconds: f64) -> String {
    let s = seconds.round() as u32;
    match s {
        0 => "Now".to_owned(),
        1..90 => format!("{s} s ago"),
        _ => format!("{} min {:02} s ago", s / 60, s % 60),
    }
}

/// A chart on its card, with the table of its numbers underneath.
pub fn chart(s: &App, look: &'static Look, id: ChartId, end: Option<El>) -> El {
    let k = look.k;
    let chart = &s.charts[id as usize];
    let degrees = s.prefs.degrees;
    let plot = chart.plot;
    let title = format!("{}, {}", plot.title, chart.unit(degrees));

    let [lo, hi, step] = chart.shown.scale.get();
    let mut gutter = el().key("axis").w(GUTTER).h(HEIGHT);
    let lines = ((hi - lo) / step).round() as u32;
    for i in 0..=lines {
        let value = lo + step * i as f32;
        let y = HEIGHT * (1.0 - i as f32 / lines as f32);
        let label = text(plot.unit.tick(value, degrees, hi)).font(TICK).color(k.c.text_faint);
        gutter = gutter.child(row().key(format!("y{i}")).pin(Some(0.0), Some(y - 6.0), Some(8.0), None).justify_end().child(label));
    }

    let painter = {
        let (history, shown) = (chart.history.clone(), chart.shown.clone());
        move |size: [f32; 2], scale: f32, shape: Shape| paint(plot, &history.borrow(), &shown, look, size, scale, shape)
    };
    // Drawn once for each reading, and a picture in between: the lines are thousands of pieces,
    // which the window would otherwise go through for every step of the turning fans.
    let surface = canvas_with_live(&chart.rev, painter).w_full().h(HEIGHT).cache();
    // The line comes in from before the left edge.
    let surface = el().key("lines").w_full().h(HEIGHT).clip_x().child(surface);
    let area = el()
        .key("area")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(HEIGHT)
        .role("img")
        .label(format!("{title}, the last {}", s.prefs.range.label()))
        .focusable(true)
        .focus_ring(2.0, 3.0, k.c.border_focus)
        .radius(2.0)
        .on_pointer_move_local(move |s: &mut App, e, tx: &mut Tx| {
            tx.live_only();
            s.charts[id as usize].point(Some((e.x / e.w.max(1.0)).clamp(0.0, 1.0)), s.prefs.degrees);
        })
        .on_hover_change(move |s: &mut App, over, tx: &mut Tx| {
            tx.live_only();
            if !over {
                s.charts[id as usize].point(None, s.prefs.degrees);
            }
        })
        .on_key(move |s: &mut App, event, tx: &mut Tx| {
            tx.live_only();
            s.charts[id as usize].key(event, s.prefs.degrees)
        })
        .on_focus_change(move |s: &mut App, focused, tx: &mut Tx| {
            tx.live_only();
            if !focused {
                s.charts[id as usize].point(None, s.prefs.degrees);
            }
        })
        .child(surface)
        .child(tip(k, look, chart));

    let mut times = row().key("times").w_full().pl(GUTTER).pr(INSET);
    let ticks = s.prefs.range.ticks();
    for (i, tick) in ticks.iter().enumerate() {
        let label = text(*tick).font(TICK).color(k.c.text_faint);
        let cell = row().key(*tick).grow(1.0).w(0.0).justify_between().child(label);
        let last = i + 1 == ticks.len();
        times = times.child(cell.children(last.then(|| text("now").font(TICK).color(k.c.text_faint))));
    }

    card(k)
        .key(plot.key)
        .grow(1.0)
        .shrink()
        .w(0.0)
        .min_w(0.0)
        .px(PAD_X)
        .pt(16.0)
        .pb(14.0)
        .gap(14.0)
        .child(card_head(k, None, &title, end))
        .child(row().key("plot").w_full().child(gutter).child(area))
        .child(times.mt(-6.0))
        .child(table(look, chart))
}

fn tip(k: &Kit, look: &Look, chart: &Chart) -> El {
    let time = text(chart.tip.time.get().to_string()).live_text(&chart.tip.time);
    let mut card = col()
        .key("tip")
        .absolute(0.0, 0.0)
        .w(TIP_W)
        .px(10.0)
        .py(8.0)
        .gap(4.0)
        .radius(k.radius.md)
        .fill(k.c.layer_02)
        .border(0.5, k.c.border_strong)
        .box_shadow(Shadow { y: 6.0, blur: 18.0, color: Color::BLACK.alpha(0.24), ..Shadow::default() })
        .a11y_hidden()
        .live_offset(&chart.tip.at)
        .live_opacity(&chart.tip.shown)
        .child(time.font(k.ty.small).color(k.c.text_muted).w_full());
    for (line, value) in chart.plot.lines.iter().zip(&chart.tip.values) {
        let number = text(value.get().to_string()).live_text(value).font(NUMBER_MEDIUM).color(k.c.text_base);
        card = card.child(
            row()
                .key(line.name)
                .w_full()
                .center_y()
                .gap(8.0)
                .child(el().size(10.0, 2.0).radius(1.0).fill(line.ink.color(look)))
                .child(text(line.name).font(k.ty.small).color(k.c.text_muted).grow(1.0).truncate())
                .child(number.w(64.0).align(Align::End)),
        );
    }
    card
}

fn table(look: &Look, chart: &Chart) -> El {
    let k = look.k;
    let cell = |e: El| e.w(58.0).align(Align::End);
    let mut head = row().key("head").w_full().child(el().grow(1.0));
    for name in COLUMNS {
        head = head.child(cell(text(name).font(k.ty.small).color(k.c.text_faint)));
    }
    let mut table = col().key("table").w_full().gap(4.0).child(head);
    for (line, cells) in chart.plot.lines.iter().zip(&chart.cells) {
        let mut row = row()
            .key(line.name)
            .w_full()
            .center_y()
            .child(swatch(line.ink.color(look)))
            .child(text(line.name).font(NUMBER).color(k.c.text_muted).pl(8.0).grow(1.0).truncate());
        for (i, value) in cells.iter().enumerate() {
            let (font, ink) = if i == 0 { (NUMBER_MEDIUM, k.c.text_base) } else { (NUMBER, k.c.text_muted) };
            row = row.child(cell(text(value.get().to_string()).live_text(value).font(font).color(ink)));
        }
        table = table.child(row);
    }
    table
}

fn paint(plot: &Plot, history: &History, shown: &Shown, look: &Look, [w, h]: [f32; 2], scale: f32, mut shape: Shape) -> Shape {
    let c = &look.k.c;
    let [lo, hi, step] = shown.scale.get();
    let w = (w - INSET).max(1.0);
    shown.width.set(w);
    let now = history.last().map_or(0.0, |r| r.at);
    let frame = Frame { w, h, now, seconds: shown.range.get().seconds(), lo, hi };
    let hair = 1.0 / scale.max(0.5);

    for i in 0..=((hi - lo) / step).round() as u32 {
        let y = (frame.y(lo + step * i as f32) * scale).round() / scale;
        let zero = (lo + step * i as f32).abs() < step * 0.01 || (i == 0 && lo > 0.0);
        let ink = if zero { c.border_strong } else { c.border_base };
        shape = shape.rect([0.0, (y - hair / 2.0).clamp(0.0, h - hair), w, hair], ink);
    }

    // Washes first, so that no line is under another's.
    let runs: Vec<_> = plot.lines.iter().map(|l| (l.ink.color(look), frame.runs(history, l.series))).collect();
    for (color, runs) in &runs {
        let ground = frame.y(lo.max(0.0));
        let fade = ShapeGradient::linear([0.0, 0.0], [0.0, ground], [(0.0, color.alpha(0.16)), (1.0, color.alpha(0.0))]);
        for run in runs.iter().filter(|r| r.len() > 1) {
            shape = shape.fill_path_gradient(&wash(run, ground), fade.clone());
        }
    }
    for (color, runs) in &runs {
        for run in runs {
            shape = match run[..] {
                [p] => dot(shape, p, 1.5, *color),
                _ => shape.stroke_path(&smooth(run), 2.0, LineCap::Round, *color),
            };
        }
    }

    let pointed = shown.cursor.get().and_then(|s| history.nearest(frame.at(s * w))).copied();
    if let Some(row) = pointed {
        shape = shape.rect([frame.x(row.at) - hair / 2.0, 0.0, hair, h], c.border_strong);
    }
    for row in history.last().copied().into_iter().chain(pointed) {
        shape = markers(shape, plot, look, &frame, &row);
    }
    shape
}

/// A dot on every line at one moment, ringed with the card's colour so that it stands off.
fn markers(mut shape: Shape, plot: &Plot, look: &Look, frame: &Frame, row: &Row) -> Shape {
    for line in plot.lines {
        if let Some(v) = row.get(line.series) {
            let at = [frame.x(row.at), frame.y(v).clamp(0.0, frame.h)];
            shape = dot(shape, at, 5.5, look.k.c.layer_01);
            shape = dot(shape, at, 3.5, line.ink.color(look));
        }
    }
    shape
}

pub fn dot(shape: Shape, [x, y]: [f32; 2], r: f32, color: Color) -> Shape {
    shape.rounded_rect([x - r, y - r, 2.0 * r, 2.0 * r], r, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(rows: u32) -> Chart {
        let history = Rc::new(RefCell::new(History::default()));
        for i in 0..rows {
            let mut row = Row::new(f64::from(i));
            row.set(Series::CpuWatts, Some(20.0 + i as f32));
            history.borrow_mut().push(row);
        }
        Chart::new(&PLOTS[ChartId::Power as usize], history)
    }

    #[test]
    fn the_scale_grows_with_what_is_shown_and_says_so() {
        let c = chart(10);
        assert!(c.refresh(Range::Minute, Degrees::Celsius), "the first scale is new");
        assert!(!c.refresh(Range::Minute, Degrees::Celsius));
        assert_eq!(c.shown.scale.get()[1], 30.0);
        let mut row = Row::new(10.0);
        row.set(Series::GpuWatts, Some(104.0));
        c.history.borrow_mut().push(row);
        assert!(c.refresh(Range::Minute, Degrees::Celsius));
        assert_eq!(c.shown.scale.get()[1], 150.0);
        let cells = &c.cells[0];
        assert_eq!([&cells[0], &cells[1], &cells[3]].map(|t| t.get().to_string()), ["–", "20", "29"]);
    }

    #[test]
    fn speeds_are_told_in_the_unit_that_suits_the_scale() {
        let history = Rc::new(RefCell::new(History::default()));
        let c = Chart::new(&PLOTS[ChartId::Speed as usize], history.clone());
        let see = |at: u32, down: f32, up: f32| {
            let mut row = Row::new(at.into());
            row.set(Series::NetDown, Some(down));
            row.set(Series::NetUp, Some(up));
            history.borrow_mut().push(row);
            c.refresh(Range::Minute, Degrees::Celsius);
            let now = [&c.cells[0][0], &c.cells[1][0]].map(|t| t.get().to_string());
            let unit = c.plot.unit;
            let top = c.shown.scale.get()[1];
            (now, unit.name(Degrees::Celsius, top), unit.tick(top, Degrees::Celsius, top))
        };
        let words = |a: &str, b: &str| [a.to_owned(), b.to_owned()];
        assert_eq!(see(0, 800.0, 0.0), (words("0.80", "0"), "kB/s", "100".into()));
        assert_eq!(see(1, 1_260_000.0, 40_000.0), (words("1.3", "0.04"), "MB/s", "1.5".into()));
        assert_eq!(see(2, 118e6, 9.7e6), (words("118", "9.7"), "MB/s", "150".into()));
        assert_eq!(see(3, 1.18e9, 0.0), (words("1.2", "0"), "GB/s", "1.5".into()));
        c.point(Some(1.0), Degrees::Celsius);
        assert_eq!(c.tip.values[0].get().to_string(), "1.2 GB/s");
    }

    #[test]
    fn numbers_along_an_axis_are_not_rounded_away() {
        let ticks = |unit: Unit, top: f32, step: f32| -> Vec<String> {
            (0..=(top / step).round() as u32).map(|i| unit.tick(step * i as f32, Degrees::Celsius, top)).collect()
        };
        assert_eq!(ticks(Unit::Millis, 10.0, 2.5), ["0", "2.5", "5", "7.5", "10"]);
        assert_eq!(ticks(Unit::Rate, 1e6, 0.25e6), ["0", "0.25", "0.5", "0.75", "1"]);
        assert_eq!(ticks(Unit::Rate, 8e5, 2e5), ["0", "200", "400", "600", "800"]);
        assert_eq!(ticks(Unit::Watts, 30.0, 10.0), ["0", "10", "20", "30"]);
    }

    #[test]
    fn keys_walk_along_it() {
        let c = chart(61);
        c.refresh(Range::Minute, Degrees::Celsius);
        let press = |key| c.key(&KeyEvent { key, mods: rune::Mods::default() }, Degrees::Celsius);
        assert!(!press(Key::Up));
        assert!(!press(Key::Escape), "nothing to close");
        assert!(press(Key::Left));
        assert_eq!(c.tip.time.get().to_string(), "Now");
        press(Key::Left);
        assert_eq!(c.tip.time.get().to_string(), "1 s ago");
        assert_eq!(c.tip.values[0].get().to_string(), "79 W");
        assert_eq!(c.tip.values[1].get().to_string(), UNKNOWN);
        press(Key::Home);
        assert_eq!(c.tip.time.get().to_string(), "60 s ago");
        assert!(press(Key::Escape));
        assert_eq!(c.tip.shown.get(), 0.0);
    }

    #[test]
    fn time_reads_like_time() {
        assert_eq!([0.2, 59.0, 89.0, 90.0, 605.0].map(ago), ["Now", "59 s ago", "89 s ago", "1 min 30 s ago", "10 min 05 s ago"]);
    }
}
