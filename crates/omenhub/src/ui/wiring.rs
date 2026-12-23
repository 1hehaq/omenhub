//! How pictures get from the graphics chips to the screens, as the laptop is wired now.

use omen_core::Gpu;
use omen_hw::{Maker, Output};
use rune::{Color, El, Icon, LineCap, Path, Shape, StrokeStyle, canvas, col, el, icon, row, text};
use rune_theme_opencode::icons as ic;

use crate::app::App;
use crate::icons;
use crate::theme::{CARD_TITLE, Look};

const NODE_H: f32 = 58.0;
const STEP: f32 = 72.0;
/// Below this a box has room for its name only without the square around the icon.
const NARROW: f32 = 200.0;

struct Node {
    at: [f32; 2],
    glyph: &'static Icon,
    name: String,
    about: String,
    /// Has a part in the picture now.
    works: bool,
    ink: Color,
}

/// Which row each screen is drawn in, and the row of the integrated graphics. The NVIDIA chip
/// is in the first row, and its screens above the others, so that no wire crosses a box.
fn rows(outputs: &[Output]) -> (Vec<usize>, usize) {
    let direct = outputs.iter().filter(|o| o.gpu == Maker::Nvidia).count();
    let chip = direct.max(1);
    let mut above = 0;
    // A single screen lies straight behind its chip.
    let mut below = if direct == 0 && outputs.len() == 1 { chip } else { direct };
    let place = outputs.iter().map(|o| {
        let next = if o.gpu == Maker::Nvidia { &mut above } else { &mut below };
        *next += 1;
        *next - 1
    });
    (place.collect(), chip)
}

pub fn view(s: &App, look: &Look, width: f32) -> El {
    let k = look.k;
    let node_w = (width * 0.3).min(250.0);
    let gap = (width - 3.0 * node_w) / 2.0;
    let column = |i: f32| i * (node_w + gap);
    let (places, chip) = rows(&s.outputs);
    let last = places.iter().copied().max().unwrap_or(0).max(chip);
    let height = last as f32 * STEP + NODE_H;

    let integrated = s.outputs.iter().any(|o| o.gpu != Maker::Nvidia);
    let rendering = matches!(s.now.gpu, Gpu::Awake(_));
    let state = match s.now.gpu {
        Gpu::Awake(_) => "Awake",
        Gpu::Idle => "Idle, about to sleep",
        Gpu::Asleep => "Asleep until needed",
        Gpu::Absent => "Not available",
    };
    let mut nodes = vec![
        Node {
            at: [0.0, 0.0],
            glyph: &icons::GRAPHICS,
            name: s.machine.gpu.clone().unwrap_or_else(|| "NVIDIA graphics".to_owned()),
            about: state.to_owned(),
            works: s.now.gpu != Gpu::Absent,
            ink: look.gpu,
        },
        Node {
            at: [column(1.0), chip as f32 * STEP],
            glyph: &icons::CHIP,
            name: s.machine.igpu.clone().unwrap_or_else(|| "Integrated graphics".to_owned()),
            about: if integrated { "In the processor" } else { "Drives no screen" }.to_owned(),
            works: integrated,
            ink: look.cpu,
        },
    ];
    let middle = |at: [f32; 2]| at[1] + NODE_H / 2.0;
    let mut wires = Shape::new();
    let mut wire = |from: [f32; 2], to: [f32; 2], ink: Color, live: bool| {
        let (a, b) = ([from[0] + node_w, middle(from)], [to[0], middle(to)]);
        let bend = (b[0] - a[0]) * 0.5;
        let path = Path::new().move_to(a).cubic_to([a[0] + bend, a[1]], [b[0] - bend, b[1]], b);
        let style = StrokeStyle::new().with_cap(LineCap::Round);
        let style = if live { style } else { style.with_dash_array([0.5, 6.0]) };
        wires = std::mem::take(&mut wires).stroke_path_styled(&path, 2.0, &style, ink);
    };
    if integrated {
        wire(nodes[0].at, nodes[1].at, if rendering { look.gpu } else { k.c.border_strong }, rendering);
    }
    for (output, place) in s.outputs.iter().zip(places) {
        let at = [column(2.0), place as f32 * STEP];
        let by = usize::from(output.gpu != Maker::Nvidia);
        wire(nodes[by].at, at, nodes[by].ink, true);
        nodes.push(Node { at, glyph: &ic::MONITOR, name: name(s, output), about: about(s, output), works: true, ink: k.c.icon_base });
    }

    let mut area = el().key("wiring").w_full().h(height).child(canvas(wires).key("wires").absolute(0.0, 0.0).size(width, height));
    for (i, node) in nodes.into_iter().enumerate() {
        area = area.child(boxed(look, node, node_w).key(format!("node-{i}")));
    }
    area
}

fn boxed(look: &Look, node: Node, width: f32) -> El {
    let k = look.k;
    let glyph = icon(node.glyph, 16.0).color(node.ink);
    let glyph = if width < NARROW { glyph } else { row().size(32.0, 32.0).center().radius(k.radius.md).fill(node.ink.alpha(0.14)).child(glyph) };
    // The number says more than the family.
    let name = if width < NARROW { node.name.trim_start_matches("GeForce ") } else { &node.name };
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(text(name).font(CARD_TITLE).color(k.c.text_base).truncate())
        .child(text(node.about).font(k.ty.small).color(k.c.text_muted).truncate());
    row()
        .absolute(node.at[0], node.at[1])
        .size(width, NODE_H)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(glyph)
        .child(words)
        .children((!node.works).then(|| {
            // Stays legible, but steps back.
            el().key("veil").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(k.radius.lg).fill(k.c.bg_base.alpha(0.6))
        }))
}

fn name(s: &App, output: &Output) -> String {
    if output.is_internal() {
        return "Built-in screen".to_owned();
    }
    let monitor = s.monitors.iter().flatten().find(|m| m.name == output.name);
    monitor.map_or_else(|| "External screen".to_owned(), |m| m.model.clone())
}

fn about(s: &App, output: &Output) -> String {
    match s.monitors.iter().flatten().find(|m| m.name == output.name) {
        Some(m) => format!("{}, {:.0} Hz", output.name, m.mode.rate),
        None => output.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_wire_has_to_cross_a_box() {
        let of = |gpus: &[Maker]| rows(&gpus.iter().map(|&gpu| Output { name: String::new(), gpu }).collect::<Vec<_>>());
        let (amd, nvidia) = (Maker::Amd, Maker::Nvidia);
        assert_eq!(of(&[amd]), (vec![1], 1), "straight behind its chip");
        assert_eq!(of(&[amd, amd]), (vec![0, 1], 1));
        assert_eq!(of(&[amd, nvidia]), (vec![1, 0], 1), "the NVIDIA chip's screen comes first");
        assert_eq!(of(&[amd, nvidia, nvidia]), (vec![2, 0, 1], 2));
        assert_eq!(of(&[nvidia, nvidia]), (vec![0, 1], 2), "a chip without a screen goes below");
        assert_eq!(of(&[]), (vec![], 1));
    }
}
