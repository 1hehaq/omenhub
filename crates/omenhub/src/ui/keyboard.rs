//! The laptop's keyboard, lit the way the real one is at this moment.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use omen_core::{Rgb, Zone};
use rune::{Color, Cursor, Drag, El, Live, LiveRev, Phase, Shape, TextStyle, Tx, canvas_with, canvas_with_live, el, icon, row, text};

use crate::app::App;
use crate::icons;

/// One key, in units of a letter key's width from the top left.
#[derive(Clone, Copy, Debug)]
struct Cap {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    zone: Zone,
    legend: &'static str,
}

/// The keys of a row: legend and width.
type Keys = &'static [(&'static str, f32)];

/// Top row keys share the width of fifteen.
const F: f32 = 15.0 / 14.0;

/// The main block. After each row: at which key the middle zone begins, and the right one.
const ROWS: [(Keys, usize, usize); 6] = [
    (
        &[
            ("esc", F),
            ("f1", F),
            ("f2", F),
            ("f3", F),
            ("f4", F),
            ("f5", F),
            ("f6", F),
            ("f7", F),
            ("f8", F),
            ("f9", F),
            ("f10", F),
            ("f11", F),
            ("f12", F),
            ("prt sc", F),
        ],
        6,
        13,
    ),
    (
        &[
            ("`", 1.0),
            ("1", 1.0),
            ("2", 1.0),
            ("3", 1.0),
            ("4", 1.0),
            ("5", 1.0),
            ("6", 1.0),
            ("7", 1.0),
            ("8", 1.0),
            ("9", 1.0),
            ("0", 1.0),
            ("-", 1.0),
            ("=", 1.0),
            ("backspace", 2.0),
        ],
        6,
        13,
    ),
    (
        &[
            ("tab", 1.5),
            ("Q", 1.0),
            ("W", 1.0),
            ("E", 1.0),
            ("R", 1.0),
            ("T", 1.0),
            ("Y", 1.0),
            ("U", 1.0),
            ("I", 1.0),
            ("O", 1.0),
            ("P", 1.0),
            ("[", 1.0),
            ("]", 1.0),
            ("\\", 1.5),
        ],
        5,
        13,
    ),
    (
        &[
            ("caps", 1.75),
            ("A", 1.0),
            ("S", 1.0),
            ("D", 1.0),
            ("F", 1.0),
            ("G", 1.0),
            ("H", 1.0),
            ("J", 1.0),
            ("K", 1.0),
            ("L", 1.0),
            (";", 1.0),
            ("'", 1.0),
            ("enter", 2.25),
        ],
        5,
        12,
    ),
    (
        &[
            ("shift", 2.25),
            ("Z", 1.0),
            ("X", 1.0),
            ("C", 1.0),
            ("V", 1.0),
            ("B", 1.0),
            ("N", 1.0),
            ("M", 1.0),
            (",", 1.0),
            (".", 1.0),
            ("/", 1.0),
            ("shift", 2.75),
        ],
        5,
        11,
    ),
    (
        &[
            ("ctrl", 1.25),
            ("fn", 1.0),
            ("win", 1.0),
            ("alt", 1.25),
            ("", 6.25),
            ("alt", 1.25),
            ("menu", 1.5),
            ("ctrl", 1.5),
        ],
        4,
        6,
    ),
];

/// Beside the main block, all in the right zone: legend, column, row.
const CLUSTER: [(&str, f32, usize); 12] = [
    ("calc", 0.0, 0),
    ("omen", 1.0, 0),
    ("pause", 2.0, 0),
    ("ins", 0.0, 1),
    ("home", 1.0, 1),
    ("pg up", 2.0, 1),
    ("del", 0.0, 2),
    ("end", 1.0, 2),
    ("pg dn", 2.0, 2),
    ("↑", 1.0, 4),
    ("←", 0.0, 5),
    ("↓", 1.0, 5),
];
const CLUSTER_X: f32 = 15.35;
const WIDTH: f32 = CLUSTER_X + 3.0;
const TOP_ROW: f32 = 0.78;
const ROWS_H: f32 = TOP_ROW + 5.0;
/// Space between the caps, where the light comes through.
const GAP: f32 = 0.1;
/// The deck around the keys.
const DECK: f32 = 0.38;

fn caps() -> &'static [Cap] {
    static CAPS: OnceLock<Vec<Cap>> = OnceLock::new();
    CAPS.get_or_init(|| {
        let line = |r: usize| if r == 0 { (0.0, TOP_ROW) } else { (TOP_ROW + r as f32 - 1.0, 1.0) };
        let mut caps = Vec::new();
        for (r, &(keys, middle, right)) in ROWS.iter().enumerate() {
            let (y, h) = line(r);
            let mut x = 0.0;
            for (i, &(legend, w)) in keys.iter().enumerate() {
                let zone = match legend {
                    "W" | "A" | "S" | "D" => Zone::Wasd,
                    _ if i < middle => Zone::Left,
                    _ if i < right => Zone::Centre,
                    _ => Zone::Right,
                };
                caps.push(Cap { x, y, w, h, zone, legend });
                x += w;
            }
        }
        for (legend, x, r) in CLUSTER.into_iter().chain([("→", 2.0, 5)]) {
            let (y, h) = line(r);
            caps.push(Cap { x: CLUSTER_X + x, y, w: 1.0, h, zone: Zone::Right, legend });
        }
        caps
    })
}

/// The deck is black on every OMEN 16, whatever the app looks like.
fn plate() -> Color {
    Color::srgb(0x0e0e0f)
}

/// A legend with the light off, as it looks in daylight.
fn unlit() -> Color {
    Color::srgb(0x6d6d70)
}

#[derive(Debug)]
pub struct Keyboard {
    light: Rc<Cell<[Color; 4]>>,
    legends: [Live<Color>; 4],
    rev: LiveRev,
}

impl Default for Keyboard {
    fn default() -> Keyboard {
        Keyboard {
            light: Rc::new(Cell::new([plate(); 4])),
            legends: std::array::from_fn(|_| Live::new(unlit())),
            rev: LiveRev::new(),
        }
    }
}

pub fn color(c: Rgb) -> Color {
    Color::srgb_u8(c.r, c.g, c.b)
}

impl Keyboard {
    /// Lights the zones, `level` being the brightness from 0 to 1.
    pub fn show(&self, colors: [Rgb; 4], level: f32) {
        // The eye reads a backlight at half duty as much brighter than half.
        let level = level.clamp(0.0, 1.0).powf(0.6);
        let lit = colors.map(|c| plate().mix(color(c), level));
        if self.light.replace(lit) == lit {
            return;
        }
        for ((legend, c), full) in self.legends.iter().zip(lit).zip(colors) {
            // Something of white in it keeps a deep blue legible, as the bright core of a light is.
            let shine = f32::from(full.r.max(full.g).max(full.b)) / 255.0 * level;
            legend.set(unlit().mix(c.mix(Color::WHITE, 0.35), shine));
        }
        self.rev.bump();
    }

    /// The keyboard, `width` wide. `chosen` zones are outlined; a press on a key picks its zone.
    pub fn view(&self, width: f32, chosen: Option<Zone>, pick: fn(&mut App, Zone)) -> El {
        let u = width / (WIDTH + 2.0 * DECK);
        let h = u * (ROWS_H + 2.0 * DECK);
        let light = {
            let light = self.light.clone();
            move |_: [f32; 2], _: f32, shape: Shape| glow(shape, u, light.get())
        };
        let keycaps = canvas_with(move |_, _| keycaps(u, chosen));
        let whole = |e: El| e.absolute(0.0, 0.0).size(width, h);
        let mut board = el()
            .key("keyboard")
            .size(width, h)
            .radius(u * 0.3)
            .fill(plate())
            .role("img")
            .label("The keyboard with its four lighting zones")
            .cursor(Cursor::Pointer)
            .on_drag(move |s: &mut App, d: &mut Drag, _: &mut Tx| {
                if d.phase == Phase::Down
                    && let Some(zone) = zone_at(d.x / u - DECK, d.y / u - DECK)
                {
                    pick(s, zone);
                }
            })
            .child(whole(canvas_with_live(&self.rev, light)).key("light"))
            .child(whole(keycaps).key("caps"));
        let font = TextStyle::new((u * 0.25).clamp(7.0, 11.0), 500.0).lh((u * 0.3).max(9.0));
        for (i, cap) in caps().iter().enumerate() {
            let color = &self.legends[cap.zone as usize];
            let legend = match cap.legend {
                "" => continue,
                "omen" => icon(&icons::DIAMOND, u * 0.42).live_text_color(color),
                word => text(word).font(font).live_text_color(color),
            };
            board = board.child(
                row()
                    .key(format!("k{i}"))
                    .absolute((cap.x + DECK) * u, (cap.y + DECK) * u)
                    .size(cap.w * u, cap.h * u)
                    .center()
                    .a11y_hidden()
                    .child(legend),
            );
        }
        board
    }
}

fn zone_at(x: f32, y: f32) -> Option<Zone> {
    let inside = |c: &&Cap| (c.x..c.x + c.w).contains(&x) && (c.y..c.y + c.h).contains(&y);
    caps().iter().find(inside).map(|c| c.zone)
}

/// The light under the keys, which shows between them and a little around them.
fn glow(mut shape: Shape, u: f32, light: [Color; 4]) -> Shape {
    for (spread, alpha) in [(0.16, 0.10), (0.09, 0.22), (0.02, 1.0)] {
        for cap in caps() {
            let rect = [
                (cap.x + DECK - spread) * u,
                (cap.y + DECK - spread) * u,
                (cap.w + 2.0 * spread) * u,
                (cap.h + 2.0 * spread) * u,
            ];
            shape = shape.rounded_rect(rect, (0.12 + spread) * u, light[cap.zone as usize].alpha(alpha));
        }
    }
    shape
}

fn keycaps(u: f32, chosen: Option<Zone>) -> Shape {
    let (face, rim) = (Color::srgb(0x2a2a2c), Color::srgb(0x1b1b1d));
    let mut shape = Shape::new();
    for cap in caps() {
        let rect = [
            (cap.x + DECK + GAP / 2.0) * u,
            (cap.y + DECK + GAP / 2.0) * u,
            (cap.w - GAP) * u,
            (cap.h - GAP) * u,
        ];
        let r = 0.13 * u;
        if chosen == Some(cap.zone) {
            let [x, y, w, h] = rect;
            shape = shape.rounded_rect([x - 1.0, y - 1.0, w + 2.0, h + 2.0], r + 1.0, Color::WHITE);
        }
        shape = shape.rounded_rect(rect, r, rim);
        // A lighter face over a darker edge: the caps of this keyboard are flat with a soft rim.
        let [x, y, w, h] = rect;
        shape = shape.rounded_rect([x + 1.0, y + 0.5, w - 2.0, h - 2.0], (r - 1.0).max(0.0), face);
    }
    shape
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_straight_and_zones_end_where_they_do_on_the_laptop() {
        for (keys, ..) in ROWS {
            let width: f32 = keys.iter().map(|k| k.1).sum();
            assert!((width - 15.0).abs() < 1e-3, "{keys:?} is {width} wide");
        }
        let zone = |legend: &str| caps().iter().find(|c| c.legend == legend).map(|c| c.zone);
        for (last, first, (a, b)) in [
            ("f5", "f6", (Zone::Left, Zone::Centre)),
            ("5", "6", (Zone::Left, Zone::Centre)),
            ("R", "T", (Zone::Left, Zone::Centre)),
            ("F", "G", (Zone::Left, Zone::Centre)),
            ("V", "B", (Zone::Left, Zone::Centre)),
            ("f12", "prt sc", (Zone::Centre, Zone::Right)),
            ("=", "backspace", (Zone::Centre, Zone::Right)),
            ("]", "\\", (Zone::Centre, Zone::Right)),
            ("'", "enter", (Zone::Centre, Zone::Right)),
        ] {
            assert_eq!((zone(last), zone(first)), (Some(a), Some(b)), "{last} {first}");
        }
        assert_eq!(caps().iter().filter(|c| c.zone == Zone::Wasd).count(), 4);
    }

    #[test]
    fn a_press_finds_the_zone_of_its_key() {
        assert_eq!(zone_at(0.5, 0.3), Some(Zone::Left));
        assert_eq!(zone_at(2.9, TOP_ROW + 1.5), Some(Zone::Wasd));
        assert_eq!(zone_at(WIDTH - 0.5, ROWS_H - 0.5), Some(Zone::Right));
        assert_eq!(zone_at(15.1, 2.0), None, "between the blocks");
        assert_eq!(zone_at(-1.0, 2.0), None);
    }

    #[test]
    fn a_dark_keyboard_keeps_its_legends_readable() {
        let k = Keyboard::default();
        k.show([Rgb::new(255, 0, 0); 4], 0.0);
        assert_eq!(k.legends[0].get(), unlit());
        k.show([Rgb::new(255, 0, 0); 4], 1.0);
        assert_ne!(k.legends[0].get(), unlit());
        k.show([Rgb::BLACK; 4], 1.0);
        assert_eq!(k.legends[0].get(), unlit());
    }
}
