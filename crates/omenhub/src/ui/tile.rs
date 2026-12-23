//! A small card for something that matters less often: its numbers and its last minute.

use std::cell::RefCell;
use std::rc::Rc;

use rune::{Color, El, Icon, LineCap, LiveRev, Shape, ShapeGradient, canvas_with_live, col, el, row, text};

use super::plot::{Frame, round_scale, smooth, wash};
use super::{card, card_head, swatch};
use crate::history::{History, Series};
use crate::theme::Look;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// What comes in.
    Plain,
    /// What goes out, or the one thing there is.
    Third,
}

impl Tint {
    fn color(self, look: &Look) -> Color {
        match self {
            Tint::Plain => look.k.c.icon_muted,
            Tint::Third => look.third,
        }
    }
}

/// The last minute of up to two things, without numbers.
#[derive(Debug)]
pub struct Spark {
    history: Rc<RefCell<History>>,
    rev: LiveRev,
    lines: &'static [(Series, Tint)],
    /// The value at the top, or a round number above what is shown.
    top: Option<f32>,
}

const SECONDS: f64 = 60.0;
const HEIGHT: f32 = 44.0;

impl Spark {
    pub fn new(history: &Rc<RefCell<History>>, lines: &'static [(Series, Tint)], top: Option<f32>) -> Spark {
        Spark { history: history.clone(), rev: LiveRev::new(), lines, top }
    }

    pub fn refresh(&self) {
        self.rev.bump();
    }

    fn view(&self, look: &'static Look) -> El {
        let (history, lines, top) = (self.history.clone(), self.lines, self.top);
        let paint = move |[w, h]: [f32; 2], _: f32, mut shape: Shape| {
            let history = history.borrow();
            let highest = lines.iter().filter_map(|l| history.summary(l.0, SECONDS)).map(|s| s.max).fold(0.0, f32::max);
            let hi = top.unwrap_or_else(|| round_scale(highest.max(1e5)).0);
            let now = history.last().map_or(0.0, |r| r.at);
            // Half a line's width of room, or a flat line at zero would be cut.
            let frame = Frame { w, h: h - 2.0, now, seconds: SECONDS, lo: 0.0, hi };
            for &(series, tint) in lines {
                let color = tint.color(look);
                for run in frame.runs(&history, series).iter().filter(|r| r.len() > 1) {
                    let fade = ShapeGradient::linear([0.0, 0.0], [0.0, h], [(0.0, color.alpha(0.18)), (1.0, color.alpha(0.0))]);
                    shape = shape.fill_path_gradient(&wash(run, h), fade);
                    shape = shape.stroke_path(&smooth(run), 1.5, LineCap::Round, color);
                }
            }
            shape
        };
        let surface = canvas_with_live(&self.rev, paint).w_full().h(HEIGHT).cache();
        el().key("spark").w_full().h(HEIGHT).clip_x().a11y_hidden().child(surface)
    }
}

/// `numbers` are the names and values under the title, each with its line's colour.
pub fn tile(look: &'static Look, key: &'static str, glyph: &'static Icon, title: &str, end: Option<El>, numbers: Vec<(&str, El)>, spark: &Spark) -> El {
    let k = look.k;
    let mut line = row().key("numbers").w_full().gap(20.0);
    for ((name, value), (_, tint)) in numbers.into_iter().zip(spark.lines) {
        let legend = row()
            .center_y()
            .gap(6.0)
            .child(swatch(tint.color(look)))
            .child(text(name).font(k.ty.small).color(k.c.text_muted));
        line = line.child(col().key(name.to_owned()).grow(1.0).w(0.0).gap(3.0).child(value).child(legend));
    }
    card(k)
        .key(key)
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .px(18.0)
        .pt(16.0)
        .pb(14.0)
        .gap(12.0)
        .child(card_head(k, Some(glyph), title, end))
        .child(line)
        .child(spark.view(look))
}
