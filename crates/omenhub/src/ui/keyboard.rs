//! The laptop's keyboard, lit the way the real one is at this moment.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use omen_core::{Rgb, Zone};
use rune::{Color, Cursor, Drag, El, Icon, Live, LiveRev, Phase, Shape, TextStyle, Tx, canvas_with, canvas_with_live, el, icon, row, text};

use crate::app::App;
use crate::icons;

/// The mainboard of the laptop whose keys are drawn here.
pub const DRAWN: &str = "8BCD";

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

/// The main block's width, which every row fills.
const MAIN: f32 = 14.35;
/// Fifteen keys share the top row.
const F: f32 = MAIN / 15.0;

/// The main block. After each row: at which key the middle zone begins, and the right one.
#[rustfmt::skip]
const ROWS: [(Keys, usize, usize); 6] = [
    (&[("ESC", F), ("F1", F), ("F2", F), ("F3", F), ("F4", F), ("F5", F), ("F6", F), ("F7", F), ("F8", F), ("F9", F),
        ("F10", F), ("F11", F), ("F12", F), ("power", F), ("DELETE", F)], 6, 13),
    (&[("`", 0.8), ("1", 1.0), ("2", 1.0), ("3", 1.0), ("4", 1.0), ("5", 1.0), ("6", 1.0), ("7", 1.0), ("8", 1.0),
        ("9", 1.0), ("0", 1.0), ("-", 1.0), ("=", 1.0), ("backspace", 1.55)], 6, 13),
    (&[("TAB", 1.25), ("Q", 1.0), ("W", 1.0), ("E", 1.0), ("R", 1.0), ("T", 1.0), ("Y", 1.0), ("U", 1.0), ("I", 1.0),
        ("O", 1.0), ("P", 1.0), ("[", 1.0), ("]", 1.0), ("\\", 1.1)], 5, 13),
    (&[("CAPS LOCK", 1.5), ("A", 1.0), ("S", 1.0), ("D", 1.0), ("F", 1.0), ("G", 1.0), ("H", 1.0), ("J", 1.0),
        ("K", 1.0), ("L", 1.0), (";", 1.0), ("'", 1.0), ("enter", 1.85)], 5, 12),
    (&[("shift", 2.0), ("Z", 1.0), ("X", 1.0), ("C", 1.0), ("V", 1.0), ("B", 1.0), ("N", 1.0), ("M", 1.0),
        (",", 1.0), (".", 1.0), ("/", 1.0), ("shift", 2.35)], 5, 11),
    (&[("CTRL", 1.0), ("FN", 1.0), ("super", 1.0), ("ALT", 1.0), ("", 6.35), ("ALT", 1.0), ("menu", 1.0),
        ("FN", 1.0), ("CTRL", 1.0)], 4, 6),
];

/// Beside the main block, all in the right zone: legend, column, row.
#[rustfmt::skip]
const CLUSTER: [(&str, u8, usize); 13] = [
    ("omen", 0, 0), ("calculator", 1, 0), ("PRT SC", 2, 0),
    ("INSERT", 0, 1), ("HOME", 1, 1), ("PG UP", 2, 1),
    ("PAUSE", 0, 2), ("END", 1, 2), ("PG DN", 2, 2),
    ("up", 1, 4),
    ("left", 0, 5), ("down", 1, 5), ("right", 2, 5),
];
const CLUSTER_X: f32 = MAIN + 0.1;
/// These keys are a little narrower than letter keys.
const CLUSTER_KEY: f32 = 0.89;
const WIDTH: f32 = CLUSTER_X + 3.0 * CLUSTER_KEY;
const TOP_ROW: f32 = 0.82;
const ROWS_H: f32 = TOP_ROW + 5.0;
/// Space between the caps, where the light comes through.
const GAP: f32 = 0.12;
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
        for (legend, column, r) in CLUSTER {
            let (y, h) = line(r);
            caps.push(Cap { x: CLUSTER_X + f32::from(column) * CLUSTER_KEY, y, w: CLUSTER_KEY, h, zone: Zone::Right, legend });
        }
        caps
    })
}

/// What is printed on a key: a sign, a word or both.
fn print(legend: &'static str) -> (Option<&'static Icon>, &'static str) {
    match legend {
        "power" => (Some(&icons::POWER), ""),
        "omen" => (Some(&icons::OMEN_KEY), ""),
        "calculator" => (Some(&icons::CALCULATOR), ""),
        "super" => (Some(&icons::SUPER), ""),
        "menu" => (Some(&icons::MENU_KEY), ""),
        "up" => (Some(&icons::KEY_UP), ""),
        "down" => (Some(&icons::KEY_DOWN), ""),
        "left" => (Some(&icons::KEY_LEFT), ""),
        "right" => (Some(&icons::KEY_RIGHT), ""),
        "shift" => (Some(&icons::KEY_UP), "SHIFT"),
        "backspace" => (Some(&icons::KEY_LEFT), "BACKSPACE"),
        "enter" => (Some(&icons::KEY_RETURN), "ENTER"),
        word => (None, word),
    }
}

/// The deck is dark on most of these laptops, whatever the app looks like.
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
            .label("The keyboard, lit like the real one")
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
        for (i, cap) in caps().iter().enumerate() {
            let color = &self.legends[cap.zone as usize];
            let (sign, word) = print(cap.legend);
            let wide = cap.w > 1.2 && !cap.legend.is_empty();
            let size = match word.chars().count() {
                1 => 0.31,
                _ if word.starts_with('F') && word != "FN" => 0.21,
                _ => 0.165,
            };
            let font = TextStyle::new(u * size, if size > 0.3 { 500.0 } else { 600.0 }).lh(u * size * 1.25);
            let small = if word.is_empty() { 0.38 } else { 0.27 };
            let sign = sign.map(|i| icon(i, u * small).live_text_color(color));
            let word = (!word.is_empty()).then(|| text(word).font(font).live_text_color(color));
            // Wide keys have it at the outer end, with the sign on the inside.
            let first = cap.x == 0.0;
            let both: [Option<El>; 2] = if first { [word, sign] } else { [sign, word] };
            let key = row()
                .key(format!("k{i}"))
                .absolute((cap.x + DECK) * u, (cap.y + DECK) * u)
                .size(cap.w * u, cap.h * u)
                .center_y()
                .gap(u * 0.07)
                .a11y_hidden()
                .children(both.into_iter().flatten());
            board = board.child(match (wide, first) {
                (false, _) => key.justify_center(),
                (true, true) => key.pl(u * 0.19),
                (true, false) => key.justify_end().pr(u * 0.19),
            });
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

    fn key(legend: &str) -> &'static Cap {
        caps().iter().find(|c| c.legend == legend).unwrap_or_else(|| panic!("no key {legend}"))
    }

    /// The left and the right edge of keys on a photo of the real keyboard, in its pixels.
    const PHOTO: [&[(&str, f32, f32)]; 6] = [
        &[
            ("ESC", 56.0, 94.0),
            ("F1", 97.0, 137.0),
            ("F12", 592.0, 632.0),
            ("power", 637.0, 676.0),
            ("DELETE", 681.0, 718.0),
            ("omen", 732.0, 768.0),
            ("calculator", 774.0, 809.0),
            ("PRT SC", 815.0, 851.0),
        ],
        &[
            ("`", 54.0, 87.0),
            ("1", 91.0, 132.0),
            ("0", 512.0, 553.0),
            ("=", 605.0, 647.0),
            ("backspace", 651.0, 720.0),
            ("INSERT", 732.0, 768.0),
            ("HOME", 774.0, 810.0),
            ("PG UP", 816.0, 852.0),
        ],
        &[
            ("TAB", 53.0, 107.0),
            ("Q", 112.0, 153.0),
            ("P", 537.0, 578.0),
            ("]", 630.0, 671.0),
            ("\\", 676.0, 720.0),
            ("PAUSE", 732.0, 768.0),
            ("END", 774.0, 810.0),
            ("PG DN", 816.0, 852.0),
        ],
        &[("CAPS LOCK", 52.0, 117.0), ("A", 122.0, 163.0), ("L", 500.0, 541.0), ("'", 594.0, 636.0), ("enter", 640.0, 721.0)],
        &[("shift", 51.0, 139.0), ("Z", 145.0, 186.0), ("/", 572.0, 614.0), ("up", 778.0, 814.0)],
        &[
            ("CTRL", 50.0, 93.0),
            ("FN", 98.0, 139.0),
            ("super", 144.0, 186.0),
            ("ALT", 191.0, 233.0),
            ("", 238.0, 538.0),
            ("menu", 590.0, 632.0),
            ("left", 735.0, 772.0),
            ("down", 777.0, 814.0),
            ("right", 820.0, 856.0),
        ],
    ];

    #[test]
    fn the_keys_lie_where_they_do_on_the_laptop() {
        // A letter key and the space beside it take 47.2 pixels of the photo, which is not quite level.
        let pixels = |x: f32| 48.25 + x * 47.2;
        for (r, keys) in PHOTO.into_iter().enumerate() {
            for &(legend, left, right) in keys {
                let c = key(legend);
                let (l, r_) = (pixels(c.x + GAP / 2.0), pixels(c.x + c.w - GAP / 2.0));
                assert!((l - left).abs() < 6.0 && (r_ - right).abs() < 6.0, "{legend:?} lies at {l} to {r_}, not at {left} to {right}");
                assert_eq!(c.y, if r == 0 { 0.0 } else { TOP_ROW + r as f32 - 1.0 }, "{legend:?}");
            }
        }
        assert_eq!(caps().len(), 15 + 14 + 14 + 13 + 12 + 9 + 13);
        for legend in ["shift", "CTRL", "FN", "ALT"] {
            assert_eq!(caps().iter().filter(|c| c.legend == legend).count(), 2, "{legend}");
        }
    }

    #[test]
    fn zones_end_where_they_do_on_the_laptop() {
        for (last, first, (a, b)) in [
            ("F5", "F6", (Zone::Left, Zone::Centre)),
            ("5", "6", (Zone::Left, Zone::Centre)),
            ("R", "T", (Zone::Left, Zone::Centre)),
            ("F", "G", (Zone::Left, Zone::Centre)),
            ("V", "B", (Zone::Left, Zone::Centre)),
            ("F12", "power", (Zone::Centre, Zone::Right)),
            ("=", "backspace", (Zone::Centre, Zone::Right)),
            ("]", "\\", (Zone::Centre, Zone::Right)),
            ("'", "enter", (Zone::Centre, Zone::Right)),
            ("", "menu", (Zone::Centre, Zone::Right)),
        ] {
            assert_eq!((key(last).zone, key(first).zone), (a, b), "{last} {first}");
        }
        assert_eq!(caps().iter().filter(|c| c.zone == Zone::Wasd).count(), 4);
    }

    #[test]
    fn a_press_finds_the_zone_of_its_key() {
        assert_eq!(zone_at(0.5, 0.3), Some(Zone::Left));
        assert_eq!(zone_at(2.7, TOP_ROW + 1.5), Some(Zone::Wasd));
        assert_eq!(zone_at(WIDTH - 0.5, ROWS_H - 0.5), Some(Zone::Right));
        assert_eq!(zone_at(CLUSTER_X - 0.05, 2.0), None, "between the blocks");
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
