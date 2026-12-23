//! Meters: a ring for the number a card is about, and a bar for a part of a whole.

use std::f32::consts::PI;

use rune::{Color, El, LineCap, Live, Path, Shape, Spring, canvas, col, el};
use rune_kit::Kit;

/// How a meter moves to its next value: quickly, and without passing it.
pub const GLIDE: Spring = Spring::new(0.35, 0.0);

const START: f32 = PI * 0.75;
const SWEEP: f32 = PI * 1.5;
const WIDTH: f32 = 7.0;

/// A three-quarter ring around `middle`, filled as far as `arc` says. `marks` are the shares of
/// it where a band begins, with the band's colour.
pub fn ring(k: &Kit, size: f32, arc: &Live<[f32; 2]>, ink: Color, marks: &[(f32, f32, Color)], middle: El) -> El {
    let center = [size / 2.0; 2];
    let radius = size / 2.0 - WIDTH / 2.0;
    let path = |from: f32, to: f32, r: f32| Path::arc(center, r, START + SWEEP * from, START + SWEEP * to);
    let mut track = Shape::new().stroke_path(&path(0.0, 1.0, radius), WIDTH, LineCap::Round, k.c.layer_03);
    for &(from, to, color) in marks {
        track = track.stroke_path(&path(from, to, radius - WIDTH), 2.0, LineCap::Round, color);
    }
    let value = Shape::new().stroke_path(&path(0.0, 1.0, radius), WIDTH, LineCap::Round, ink);
    let whole = |e: El| e.absolute(0.0, 0.0).size(size, size);
    el().size(size, size)
        .child(whole(canvas(track)).key("track"))
        .child(whole(canvas(value)).key("value").live_trim(arc.smooth(GLIDE)))
        .child(whole(col()).key("middle").center().child(middle))
}

/// A bar filled as far as `level` says.
pub fn bar(k: &Kit, level: &Live<f32>, ink: Color) -> El {
    let fill = el().key("fill").w_full().h_full().radius(2.0).fill(ink).origin(0.0, 0.5);
    let track = el().key("bar").w_full().h(4.0).radius(2.0).fill(k.c.layer_03).clip_rounded(2.0).a11y_hidden();
    track.child(fill.live_w_frac(level.smooth(GLIDE)))
}
