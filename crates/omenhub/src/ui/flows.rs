//! Who moves how much over the network: a bar for each program, which glides to its next length.

use std::collections::BTreeMap;

use omen_hw::Rates;
use rune::{Color, El, LineCap, Live, Path, Shape, canvas_with, col, el, row, text};

use super::chart::Ink;
use super::gauge::GLIDE;
use crate::now::rate;
use crate::theme::{Look, NUMBER, NUMBER_MEDIUM};

/// A name and what it moves.
pub type Flow = (String, Rates);

/// In bytes a second: the longest bar is never for less, or it would tremble over nothing.
const LEAST: f64 = 10_000.0;
const WIDTH: f32 = 4.0;
/// Wide enough for "999 MB/s".
const NUMBER_W: f32 = 72.0;

/// Where on its line the part of a bar for what comes in lies, and the one for what goes out.
type Bar = [Live<[f32; 2]>; 2];

#[derive(Debug, Default)]
pub struct Flows {
    flows: Vec<Flow>,
    bars: BTreeMap<String, Bar>,
}

impl Flows {
    /// Takes in what was measured. The bars of those that are still there move on from where they are.
    pub fn follow(&mut self, flows: Vec<Flow>) {
        let both = |r: &Rates| r.input + r.output;
        let longest = flows.iter().map(|f| both(&f.1)).fold(LEAST, f64::max);
        self.bars.retain(|name, _| flows.iter().any(|f| f.0 == *name));
        for (name, rates) in &flows {
            let [down, all] = [rates.input, both(rates)].map(|v| (v / longest) as f32);
            let bar = self.bars.entry(name.clone()).or_insert_with(|| [(); 2].map(|()| Live::new([0.0; 2])));
            bar[0].set([0.0, down]);
            bar[1].set([down, all]);
        }
        self.flows = flows;
    }

    pub fn is_empty(&self) -> bool {
        self.flows.is_empty()
    }

    pub fn view(&self, look: &Look) -> El {
        let k = look.k;
        let number = |e: El| row().w(NUMBER_W).justify_end().child(e);
        let head = |name: &str, ink: Ink| {
            let sign = el().size(8.0, 8.0).radius(2.0).fill(ink.color(look));
            row().w(NUMBER_W).justify_end().center_y().gap(6.0).child(sign).child(text(name).font(k.ty.small).color(k.c.text_muted))
        };
        let top = row().key("names").w_full().center_y().child(el().grow(1.0)).child(head("Down", DOWN)).child(head("Up", UP));
        let rows = self.flows.iter().filter_map(|(name, rates)| Some((name, rates, self.bars.get(name)?)));
        let rows = rows.map(|(name, rates, bar)| {
            let line = row()
                .key("line")
                .w_full()
                .center_y()
                .child(text(name.clone()).font(NUMBER).color(k.c.text_base).grow(1.0).truncate())
                .child(number(text(rate(rates.input as f32)).font(NUMBER_MEDIUM).color(k.c.text_base)))
                .child(number(text(rate(rates.output as f32)).font(NUMBER_MEDIUM).color(k.c.text_base)));
            col().key(name.clone()).w_full().gap(5.0).child(line).child(drawn(look, bar))
        });
        col().key("flows").w_full().gap(10.0).child(top).children(rows.collect::<Vec<_>>())
    }
}

const DOWN: Ink = Ink::Muted;
const UP: Ink = Ink::Third;

fn drawn(look: &Look, [down, up]: &Bar) -> El {
    let part = |key: &'static str, color: Color, width: f32, span: &Live<[f32; 2]>| {
        let line = move |[w, h]: [f32; 2], _: f32| {
            let path = Path::new().move_to([WIDTH / 2.0, h / 2.0]).line_to([w - WIDTH / 2.0, h / 2.0]);
            Shape::new().stroke_path(&path, width, LineCap::Round, color)
        };
        canvas_with(line).key(key).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).live_trim(span.smooth(GLIDE))
    };
    el()
        .key("bar")
        .w_full()
        .h(WIDTH)
        .a11y_hidden()
        .child(part("up", UP.color(look), WIDTH, up))
        // In the colour of the card, so that a hair of it shows between the two.
        .child(part("gap", look.k.c.layer_01, WIDTH * 2.0, down))
        .child(part("down", DOWN.color(look), WIDTH, down))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(name: &str, input: f64, output: f64) -> Flow {
        (name.to_owned(), Rates { input, output })
    }

    fn spans(flows: &Flows, name: &str) -> [[f32; 2]; 2] {
        flows.bars[name].each_ref().map(|b| b.get())
    }

    #[test]
    fn bars_are_shares_of_the_longest() {
        let mut flows = Flows::default();
        flows.follow(vec![flow("browser", 300_000.0, 100_000.0), flow("mail", 40_000.0, 60_000.0)]);
        assert_eq!(spans(&flows, "browser"), [[0.0, 0.75], [0.75, 1.0]]);
        assert_eq!(spans(&flows, "mail"), [[0.0, 0.1], [0.1, 0.25]]);
        flows.follow(vec![flow("mail", 1_000.0, 0.0)]);
        assert_eq!(spans(&flows, "mail"), [[0.0, 0.1], [0.1, 0.1]], "next to nothing is no long bar");
        assert_eq!(flows.bars.len(), 1, "gone with its program");
    }
}
