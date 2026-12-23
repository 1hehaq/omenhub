//! The editor for a fan curve: its points can be dragged, added, taken out and moved with the
//! arrow keys, over what the laptop is doing right now.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use omen_core::{Curve, HEAT_FLOOR, Point, Profile, Tuning};
use rune::{
    Color, Cursor, Drag, El, Key, KeyEvent, LineCap, LiveRev, Phase, Shape, ShapeGradient, Tx, canvas_with_live, col,
    el, row, text,
};

use super::chart::dot;
use crate::app::App;
use crate::history::{History, Series};
use crate::pages::can;
use crate::theme::{Look, NUMBER_MEDIUM, TICK};

const HEIGHT: f32 = 264.0;
const GUTTER: f32 = 44.0;
const TEMPS: (f32, f32) = (30.0, 100.0);
/// The lower end of the axis, in rpm.
const SLOWEST: u16 = 1500;
/// How far around a point a press still takes it.
const REACH: f32 = 28.0;

#[derive(Debug)]
pub struct Editor {
    /// Whose curve is being edited: 0 the processor's, 1 the graphics chip's.
    pub fan: usize,
    /// The point that is being dragged or has the keyboard. It shows its numbers.
    held: Option<usize>,
    /// The curve as it was when the drag began.
    before: Option<Curve>,
    /// The plot's size, as it was last drawn.
    size: Rc<Cell<[f32; 2]>>,
    history: Rc<RefCell<History>>,
    rev: LiveRev,
}

impl Editor {
    pub fn new(history: &Rc<RefCell<History>>) -> Editor {
        Editor {
            fan: 0,
            held: None,
            before: None,
            size: Rc::new(Cell::new([600.0, HEIGHT])),
            history: history.clone(),
            rev: LiveRev::new(),
        }
    }

    pub fn refresh(&self) {
        self.rev.bump();
    }

}

/// The axis for fans that reach `top` rpm: up to the next 500 above it.
fn speeds(top: u16) -> (f32, f32) {
    (SLOWEST.into(), f32::from((top / 500 + 1) * 500))
}

/// The speeds that have a line and a number.
fn marks((_, end): (f32, f32)) -> impl Iterator<Item = u16> {
    (2000..end as u16).step_by(1000)
}

/// Where a point is, as shares of the plot.
fn place(p: Point, speeds: (f32, f32)) -> [f32; 2] {
    [share(p.temp.into(), TEMPS), 1.0 - share(p.rpm.into(), speeds)]
}

fn share(v: f32, (lo, hi): (f32, f32)) -> f32 {
    (v - lo) / (hi - lo)
}

fn curve(tuning: &Tuning, fan: usize) -> &Curve {
    if fan == 0 { &tuning.cpu_curve } else { &tuning.gpu_curve }
}

fn curve_mut(tuning: &mut Tuning, fan: usize) -> &mut Curve {
    if fan == 0 { &mut tuning.cpu_curve } else { &mut tuning.gpu_curve }
}

/// Puts another curve in place of the one being edited; with `done` the service hears of it.
/// Without anybody to follow it, the curve stays.
fn put(s: &mut App, curve: Curve, done: bool) {
    if !can(s, s.status.caps.fans) {
        return;
    }
    let (fan, profile) = (s.editor.fan, s.profile());
    s.edit(|settings| *curve_mut(settings.tuning_mut(profile), fan) = curve);
    if done {
        s.commit();
    }
}

fn current(s: &App) -> &Curve {
    curve(s.settings.tuning(s.profile()), s.editor.fan)
}

/// Moves point `i` with a hand that has gone `dx`, `dy` since it took it.
fn drag(s: &mut App, i: usize, phase: Phase, [dx, dy]: [f32; 2]) {
    if phase == Phase::Down {
        s.editor.held = Some(i);
        s.editor.before = Some(current(s).clone());
        return;
    }
    let Some(before) = s.editor.before.clone() else { return };
    let Some(&from) = before.points().get(i) else { return };
    let [w, h] = s.editor.size.get();
    let temp = f32::from(from.temp) + dx / w * (TEMPS.1 - TEMPS.0);
    let [_, top] = s.fan_range();
    let (low, high) = speeds(top);
    let rpm = f32::from(from.rpm) - dy / h * (high - low);
    // From where the drag began, so that a point pushed against a neighbour comes back with the
    // hand.
    let moved = before.with_point(i, temp, rpm, top);
    if phase == Phase::Up {
        s.editor.before = None;
        put(s, moved, true);
    } else {
        put(s, moved, false);
    }
}

/// Lets go of a point and leaves the curve as it was.
fn cancel(s: &mut App) {
    if let Some(before) = s.editor.before.take() {
        put(s, before, true);
    }
}

fn key(s: &mut App, i: usize, event: &KeyEvent) -> bool {
    let Some(&p) = current(s).points().get(i) else { return false };
    let n = if event.mods.shift { 5.0 } else { 1.0 };
    let (temp, rpm) = match event.key {
        Key::Left => (-n, 0.0),
        Key::Right => (n, 0.0),
        Key::Up => (0.0, 100.0 * n),
        Key::Down => (0.0, -100.0 * n),
        Key::Delete | Key::Backspace => {
            remove(s, i);
            return true;
        }
        _ => return false,
    };
    let moved = current(s).with_point(i, f32::from(p.temp) + temp, f32::from(p.rpm) + rpm, s.fan_range()[1]);
    put(s, moved, true);
    true
}

fn remove(s: &mut App, i: usize) {
    if let Some(curve) = current(s).removed(i) {
        s.editor.held = None;
        put(s, curve, true);
    }
}

/// Adds a point on the line, at a share of the width.
fn insert(s: &mut App, x: f32) {
    let temp = TEMPS.0 + x * (TEMPS.1 - TEMPS.0);
    if let Some((curve, i)) = current(s).inserted(temp) {
        s.editor.held = Some(i);
        put(s, curve, true);
    }
}

/// Puts the curve back that the profile came with.
pub fn reset(s: &mut App) {
    let builtin = Tuning::builtin(s.profile(), s.fan_range()[1]);
    s.editor.held = None;
    put(s, curve(&builtin, s.editor.fan).clone(), true);
}

/// Whether the curve is still the one that the profile came with.
pub fn is_builtin(s: &App, profile: Profile) -> bool {
    current(s) == curve(&Tuning::builtin(profile, s.fan_range()[1]), s.editor.fan)
}

pub fn ink(look: &Look, fan: usize) -> Color {
    if fan == 0 { look.cpu } else { look.gpu }
}

pub fn view(s: &App, look: &'static Look) -> El {
    let k = look.k;
    let editor = &s.editor;
    let tuning = s.settings.tuning(s.profile());
    let active = curve(tuning, editor.fan);
    let degrees = s.prefs.degrees;
    let [_, top] = s.fan_range();
    let speeds = speeds(top);

    let mut gutter = el().key("axis").w(GUTTER).h(HEIGHT);
    for rpm in marks(speeds) {
        let y = HEIGHT * (1.0 - share(rpm.into(), speeds));
        let label = text(rpm.to_string()).font(TICK).color(k.c.text_faint);
        gutter = gutter.child(row().key(format!("y{rpm}")).pin(Some(0.0), Some(y - 6.0), Some(10.0), None).justify_end().child(label));
    }
    let mut temps = el().key("temps").grow(1.0).h(14.0);
    for t in (30..=100).step_by(10) {
        let x = share(t as f32, TEMPS);
        let label = text(format!("{:.0}°", degrees.of(t as f32))).font(TICK).color(k.c.text_faint);
        temps = temps.child(row().key(format!("t{t}")).absolute_frac(x, 0.0).w(0.0).justify_center().child(label));
    }

    let paint = {
        let (history, size) = (editor.history.clone(), editor.size.clone());
        let (active, other, fan) = (active.clone(), curve(tuning, 1 - editor.fan).clone(), editor.fan);
        move |wh: [f32; 2], scale: f32, shape: Shape| {
            size.set(wh);
            paint(look, &active, &other, fan, top, &history.borrow(), wh, scale, shape)
        }
    };
    let surface = canvas_with_live(&editor.rev, paint).key("lines").w_full().h(HEIGHT);
    let floor = col()
        .key("floor")
        .pin(None, None, Some(8.0), Some(8.0))
        .items_end()
        .a11y_hidden()
        .child(text("Hot").font(TICK).color(look.omen))
        .child(text(format!("at least {} rpm", HEAT_FLOOR.1.min(top))).font(TICK).color(k.c.text_muted));
    let mut plot = el()
        .key("plot")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(HEIGHT)
        .role("group")
        .label("Fan curve")
        .on_drag(|s: &mut App, d: &mut Drag, _: &mut Tx| {
            if d.phase == Phase::Down && d.clicks == 2 {
                insert(s, d.x / d.w.max(1.0));
            }
        })
        .child(surface)
        .child(floor);
    let color = ink(look, editor.fan);
    for (i, &p) in active.points().iter().enumerate() {
        let handle = handle(look, i, p, place(p, speeds), color, editor.held == Some(i), degrees);
        plot = plot.child(handle.aria_disabled(!can(s, s.status.caps.fans)));
    }
    if let Some(&p) = editor.held.and_then(|i| active.points().get(i)) {
        plot = plot.child(tag(look, place(p, speeds), format!("{}   {} rpm", degrees.show(p.temp.into()), p.rpm)));
    }
    col()
        .key("curve")
        .w_full()
        .gap(8.0)
        .child(row().w_full().child(gutter).child(plot))
        .child(row().key("across").w_full().pl(GUTTER).child(temps))
}

fn handle(look: &Look, i: usize, p: Point, [x, y]: [f32; 2], color: Color, held: bool, degrees: crate::now::Degrees) -> El {
    let size = if held { 16.0 } else { 12.0 };
    let knob = el().size(size, size).radius(size / 2.0).fill(look.k.c.layer_01).border(2.5, color);
    row()
        .key(format!("point-{i}"))
        .absolute_frac(x, y)
        .ml(-REACH / 2.0)
        .mt(-REACH / 2.0)
        .size(REACH, REACH)
        .radius(REACH / 2.0)
        .center()
        .role("slider")
        .label(format!("Point {}: {}, {} rpm", i + 1, degrees.show(p.temp.into()), p.rpm))
        .focusable(true)
        .cursor(if held { Cursor::Grabbing } else { Cursor::Grab })
        .hover(color.alpha(0.14))
        .on_drag(move |s: &mut App, d: &mut Drag, _: &mut Tx| if d.escaped { cancel(s) } else { drag(s, i, d.phase, [d.dx, d.dy]) })
        .on_key(move |s: &mut App, event, _: &mut Tx| key(s, i, event))
        .on_focus_change(move |s: &mut App, focused, _: &mut Tx| {
            if focused {
                s.editor.held = Some(i);
            } else if s.editor.held == Some(i) && s.editor.before.is_none() {
                s.editor.held = None;
            }
        })
        .child(knob)
}

/// The numbers of the point in hand, above it or, near the top, below it.
fn tag(look: &Look, [x, y]: [f32; 2], words: String) -> El {
    let k = look.k;
    let pill = row()
        .h(24.0)
        .px(8.0)
        .center()
        .radius(k.radius.sm)
        .fill(k.c.layer_03)
        .border(0.5, k.c.border_strong)
        .child(text(words).font(NUMBER_MEDIUM).color(k.c.text_base));
    row()
        .key("tag")
        .absolute_frac(x.clamp(0.1, 0.9), y)
        .mt(if y < 0.2 { 28.0 } else { -28.0 })
        .size(0.0, 0.0)
        .center()
        .a11y_hidden()
        .child(pill)
}

#[allow(clippy::too_many_arguments)]
fn paint(look: &Look, active: &Curve, other: &Curve, fan: usize, top: u16, history: &History, [w, h]: [f32; 2], scale: f32, mut shape: Shape) -> Shape {
    let c = &look.k.c;
    let speeds = speeds(top);
    let hair = 1.0 / scale.max(0.5);
    let x = |t: f32| share(t, TEMPS) * w;
    let y = |rpm: f32| (1.0 - share(rpm, speeds)) * h;

    for t in (30..=100).step_by(10) {
        shape = shape.rect([x(t as f32) - hair / 2.0, 0.0, hair, h], c.border_muted);
    }
    for rpm in marks(speeds) {
        shape = shape.rect([0.0, y(rpm.into()) - hair / 2.0, w, hair], c.border_base);
    }
    let (hot, at_least) = (x(HEAT_FLOOR.0.into()), y(HEAT_FLOOR.1.min(top).into()));
    shape = shape.rect([hot, at_least, w - hot, h - at_least], look.omen.alpha(0.08));
    shape = shape.rect([hot, at_least - 0.75, w - hot, 1.5], look.omen.alpha(0.6));

    let line = |curve: &Curve| -> Vec<[f32; 2]> {
        let points = curve.points();
        let (first, last) = (points[0], points[points.len() - 1]);
        let mut line = vec![[0.0, y(first.rpm.into())]];
        line.extend(points.iter().map(|p| [x(p.temp.into()), y(p.rpm.into())]));
        line.push([w, y(last.rpm.into())]);
        line
    };
    shape = shape.stroke(line(other), 1.5, ink(look, 1 - fan).alpha(0.35));
    let (color, points) = (ink(look, fan), line(active));
    let fade = ShapeGradient::linear([0.0, 0.0], [0.0, h], [(0.0, color.alpha(0.18)), (1.0, color.alpha(0.0))]);
    let mut area = points.clone();
    area.extend([[w, h], [0.0, h]]);
    shape = shape.fill_gradient(area, fade).stroke(points, 2.0, color);

    // Where each chip is on its own line now.
    let row = history.last();
    for (curve, f) in [(other, 1 - fan), (active, fan)] {
        let series = if f == 0 { Series::CpuTemp } else { Series::GpuTemp };
        let Some(temp) = row.and_then(|r| r.get(series)) else { continue };
        let at = [x(temp.clamp(TEMPS.0, TEMPS.1)), y(curve.rpm(temp).into())];
        if f == fan {
            let mut from = at[1];
            while from < h {
                shape = shape.line([at[0], from], [at[0], (from + 4.0).min(h)], 1.0, LineCap::Butt, c.text_muted);
                from += 8.0;
            }
        }
        shape = dot(shape, at, 6.0, c.layer_01);
        shape = dot(shape, at, 4.0, if f == fan { c.text_base } else { ink(look, f) });
    }
    shape
}

#[cfg(test)]
mod tests {
    use omen_core::RPM_FLOOR;

    use super::*;
    use crate::link::{Absence, News};
    use crate::scenes::sample;

    fn app() -> App {
        let mut s = App::new(Default::default(), Default::default());
        sample::playing(&mut s);
        s.editor.size.set([700.0, 250.0]);
        s
    }

    #[test]
    fn dragging_moves_a_point_with_the_hand() {
        let mut s = app();
        let before = current(&s).points()[2];
        drag(&mut s, 2, Phase::Down, [0.0, 0.0]);
        // Ten points are one degree here, and fifty are a thousand rpm.
        drag(&mut s, 2, Phase::Move, [20.0, 25.0]);
        let now = current(&s).points()[2];
        assert_eq!((now.temp, now.rpm), (before.temp + 2, before.rpm - 500));
        drag(&mut s, 2, Phase::Up, [-30.0, 0.0]);
        let now = current(&s).points()[2];
        assert_eq!((now.temp, now.rpm), (before.temp - 3, before.rpm), "measured from where it began");
    }

    #[test]
    fn a_point_stays_between_its_neighbours_and_above_the_floor() {
        let mut s = app();
        drag(&mut s, 1, Phase::Down, [0.0, 0.0]);
        drag(&mut s, 1, Phase::Up, [9000.0, 9000.0]);
        let points = current(&s).points();
        assert_eq!((points[1].temp, points[1].rpm), (points[2].temp - 1, points[0].rpm));
        drag(&mut s, 0, Phase::Down, [0.0, 0.0]);
        drag(&mut s, 0, Phase::Up, [0.0, 9000.0]);
        assert_eq!(current(&s).points()[0].rpm, RPM_FLOOR);
    }

    #[test]
    fn slower_fans_have_a_shorter_axis_and_no_point_above_it() {
        assert_eq!([4400, 5500, 6200, 6500].map(|top| speeds(top).1), [4500.0, 6000.0, 6500.0, 7000.0]);
        assert_eq!(marks(speeds(5500)).collect::<Vec<_>>(), [2000, 3000, 4000, 5000]);
        let mut s = app();
        s.status.fan_range = Some([2000, 5500]);
        s.settings.fit(&s.status);
        assert!(is_builtin(&s, s.profile()), "the built-in curves are made for the fans");
        let last = current(&s).points().len() - 1;
        drag(&mut s, last, Phase::Down, [0.0, 0.0]);
        drag(&mut s, last, Phase::Up, [0.0, -9000.0]);
        assert_eq!(current(&s).points()[last].rpm, 5500);
        key(&mut s, last, &KeyEvent { key: Key::Up, mods: Default::default() });
        assert_eq!(current(&s).points()[last].rpm, 5500);
    }

    #[test]
    fn escape_puts_the_curve_back() {
        let mut s = app();
        let before = current(&s).clone();
        drag(&mut s, 2, Phase::Down, [0.0, 0.0]);
        drag(&mut s, 2, Phase::Move, [60.0, 60.0]);
        assert_ne!(*current(&s), before);
        cancel(&mut s);
        assert_eq!(*current(&s), before);
    }

    #[test]
    fn the_keyboard_can_do_everything() {
        let mut s = app();
        let before = current(&s).clone();
        let mut press = |k: Key, shift: bool| {
            let event = KeyEvent { key: k, mods: rune::Mods { shift, ..Default::default() } };
            assert!(key(&mut s, 1, &event));
        };
        press(Key::Right, false);
        press(Key::Up, true);
        let (was, now) = (before.points()[1], current(&s).points()[1]);
        assert_eq!((now.temp, now.rpm), (was.temp + 1, was.rpm + 500));
        assert!(key(&mut s, 1, &KeyEvent { key: Key::Delete, mods: Default::default() }));
        assert_eq!(current(&s).points().len(), before.points().len() - 1);
        reset(&mut s);
        assert_eq!(*current(&s), before);
        assert!(is_builtin(&s, s.profile()));
    }

    #[test]
    fn without_the_service_the_curve_stays_as_it_is() {
        let mut s = app();
        s.hear(News::Lost(Absence::Stopped));
        let before = current(&s).clone();
        for phase in [Phase::Down, Phase::Move, Phase::Up] {
            drag(&mut s, 2, phase, [60.0, 60.0]);
        }
        insert(&mut s, 0.5);
        for k in [Key::Up, Key::Delete] {
            key(&mut s, 1, &KeyEvent { key: k, mods: Default::default() });
        }
        assert_eq!(*current(&s), before, "nobody is there to follow it");
    }

    #[test]
    fn a_double_click_adds_a_point_on_the_line() {
        let mut s = app();
        let before = current(&s).clone();
        insert(&mut s, (70.0 - TEMPS.0) / (TEMPS.1 - TEMPS.0));
        let after = current(&s);
        assert_eq!(after.points().len(), before.points().len() + 1);
        assert!(after.points().contains(&Point { temp: 70, rpm: before.rpm(70.0) }));
        insert(&mut s, (70.0 - TEMPS.0) / (TEMPS.1 - TEMPS.0));
        assert_eq!(current(&s).points().len(), before.points().len() + 1, "one point for each degree");
    }
}
