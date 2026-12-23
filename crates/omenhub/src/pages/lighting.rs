//! The keyboard's light.

use omen_core::{Effect, Lighting, Rgb, Zone};
use rune::{Align, Cursor, El, Icon, col, el, icon, row, text};

use rune_kit::{ColorPicker, Hsv, SegmentedControl, Slider, Switch};

use super::{can, columns, has};
use crate::app::App;
use crate::icons;
use crate::theme::{CARD_TITLE, Look, NUMBER_MEDIUM};
use crate::ui::keyboard::{self, color};
use crate::ui::{about_text, card, card_head, section};

/// As the keyboard has them from left to right, with everything first.
const ZONES: [(Option<Zone>, &str); 5] = [
    (None, "All"),
    (Some(Zone::Left), "Left"),
    (Some(Zone::Wasd), "WASD"),
    (Some(Zone::Centre), "Centre"),
    (Some(Zone::Right), "Right"),
];

const EFFECTS: [(Effect, &str, &Icon, &str); 5] = [
    (Effect::Static, "Still", &icons::DROP, "The colours you pick."),
    (Effect::Breathing, "Breathing", &icons::BREATH, "Your colours, coming and going."),
    (Effect::Cycle, "Cycle", &icons::CYCLE, "The whole keyboard through every colour."),
    (Effect::Wave, "Wave", &icons::WAVE, "A rainbow that moves across the zones."),
    (Effect::Temperature, "Heat", &icons::THERMOMETER, "From blue to red with the processor."),
];

/// Ready-made sets, in the order the zones are stored: right, centre, left, WASD.
const PRESETS: [(&str, [u32; 4]); 7] = [
    ("Omen", [0xff142d, 0xff142d, 0xff142d, 0xff142d]),
    ("Ember", [0xffa000, 0xff5000, 0xff1400, 0xffffff]),
    ("Sunset", [0xff2d95, 0xff4a3a, 0xff9d00, 0xffe05a]),
    ("Aurora", [0x00ffa0, 0x00c8ff, 0x7a4cff, 0x00ff60]),
    ("Ice", [0x00c8ff, 0x3d7bff, 0x6a4cff, 0xffffff]),
    ("Orchid", [0xff3df0, 0xa53dff, 0x5a3dff, 0xff3da0]),
    ("White", [0xffffff, 0xffffff, 0xffffff, 0xffffff]),
];

fn preset(colors: [u32; 4]) -> [Rgb; 4] {
    colors.map(|c| Rgb::new((c >> 16) as u8, (c >> 8) as u8, c as u8))
}

/// The colour the picker starts from.
pub fn zone_color(light: &Lighting, zone: Option<Zone>) -> Rgb {
    light.colors[zone.unwrap_or(Zone::Left) as usize]
}

fn paint(s: &mut App, color: Rgb) {
    let zone = s.zone;
    s.change_light(|light| match zone {
        Some(zone) => light.colors[zone as usize] = color,
        None => light.colors = [color; 4],
    });
}

pub fn view(s: &App, look: &'static Look, width: f32, parts: &mut Vec<El>) {
    let k = look.k;
    let light = s.light();
    let able = can(s, s.status.caps.lighting);
    let on = able && light.on;
    // A keyboard with one zone has nothing to choose between, and nothing a wave could move across.
    let zoned = s.status.zones != Some(1);

    let switch = Switch::new(on)
        .key("lit")
        .label("Light the keyboard")
        .hide_label()
        .disabled(!able)
        .on_toggle(|s: &mut App| s.change_light(|light| light.on ^= true))
        .build(k);
    let colored = matches!(light.effect, Effect::Static | Effect::Breathing);
    let outlined = if on && colored && zoned { s.zone } else { None };
    let board = s.keyboard.view((width - 40.0).min(820.0), outlined, |s, zone| {
        if s.status.zones != Some(1) {
            s.pick_zone(Some(zone));
        }
    });
    let words = match (able, on, colored) {
        (false, ..) if !has(s, |c| c.lighting) => "The firmware knows no colours for this keyboard.",
        (false, ..) => "Its light cannot be changed at the moment.",
        (true, false, _) => "It is dark, and stays dark when the laptop starts again.",
        (true, true, true) if zoned => "Press a key to colour its zone.",
        (true, true, true) => "All keys have the same colour.",
        (true, true, false) => "The effect, as it runs on the keyboard.",
    };
    parts.push(
        card(k)
            .key("board")
            .w_full()
            .px(20.0)
            .pt(16.0)
            .pb(20.0)
            .gap(14.0)
            .child(card_head(k, None, "Light the keyboard", Some(switch)))
            .child(about_text(k, words).mt(-10.0))
            .child(row().w_full().justify_center().child(board))
            .children((s.machine.board != keyboard::DRAWN).then(|| {
                let words = "Drawn from an OMEN 16. On other models some keys lie elsewhere, but the zones are the same.";
                text(words).key("drawn").font(k.ty.small).color(k.c.text_faint).wrap()
            })),
    );
    if !on {
        return;
    }

    let effects = EFFECTS.into_iter().filter(|(effect, ..)| zoned || *effect != Effect::Wave);
    let effects: Vec<El> = effects
        .map(|(effect, title, glyph, about)| {
            let choice = crate::ui::Choice { key: title, glyph, title, about, chosen: light.effect == effect, enabled: able, ink: k.c.icon_base };
            choice.build(k, move |s| s.change_light(|light| light.effect = effect))
        })
        .collect();
    let across = if width < 700.0 { 3 } else { effects.len() };
    let effects = columns("effects", across, effects).role("radiogroup").label("Effect").focus_group();
    parts.push(section(k, "Effect", None, effects));

    let two = width >= 640.0;
    if !colored {
        parts.push(levels(look, &light, able, two).w_full());
        return;
    }
    let across = if two { 2 } else { 1 };
    let inner = (width - 12.0 * (across as f32 - 1.0)) / across as f32 - 40.0;
    let mut sets: Vec<El> = Vec::new();
    if let Some(color) = s.accent {
        sets.push(set(look, "Desktop accent", [color; 4], light.colors == [color; 4], able));
    }
    for (name, colors) in PRESETS {
        let mut colors = preset(colors);
        if !zoned {
            colors = [colors[Zone::Centre as usize]; 4];
        }
        sets.push(set(look, name, colors, light.colors == colors, able));
    }
    let sets = row().key("sets").w_full().flex_wrap().gap(8.0).children(sets);
    let ready = col().key("ready").w_full().gap(10.0).child(text("Ready-made").font(CARD_TITLE).color(k.c.text_base)).child(sets);
    let levels = levels(look, &light, able, false).child(ready).grow(1.0).w(0.0).min_w(0.0);
    parts.push(columns("tuning", across, vec![colors(s, look, able, inner), levels]));
}

fn colors(s: &App, look: &Look, able: bool, width: f32) -> El {
    let k = look.k;
    let zones = SegmentedControl::new(&ZONES.map(|z| z.1), ZONES.iter().position(|z| z.0 == s.zone)).key("zones").label("Zone");
    // Beside the title where there is room for both, and under it otherwise.
    let beside = width >= 392.0;
    let zones = if beside { zones.fit() } else { zones.width(Some(width)) };
    let zones = zones.on_pick(|s: &mut App, i, _| s.pick_zone(ZONES[i].0)).build(k);
    let (at_the_end, under) = match (s.status.zones == Some(1), beside) {
        (true, _) => (None, None),
        (false, true) => (Some(zones), None),
        (false, false) => (None, Some(zones)),
    };
    let picker = ColorPicker::new(s.hsv)
        .size(width, 168.0)
        .inputs(&s.typed, |s: &mut App| &mut s.typed)
        .disabled(!able)
        .on_change(|s: &mut App, hsv: Hsv, _| {
            s.hsv = hsv;
            let [r, g, b] = hsv.to_srgb8();
            paint(s, Rgb::new(r, g, b));
        })
        .build(k)
        .label("Colour");
    card(k)
        .key("colour")
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .px(20.0)
        .pt(16.0)
        .pb(18.0)
        .gap(14.0)
        .child(card_head(k, None, "Colour", at_the_end))
        .children(under)
        .child(picker)
}

/// How bright, how fast and which way, below each other or side by side.
fn levels(look: &Look, light: &Lighting, able: bool, beside: bool) -> El {
    let k = look.k;
    type Set = fn(&mut Lighting, f32);
    let level = |key: &'static str, name: &'static str, value: f32, (lo, hi): (f32, f32), shown: String, set: Set| {
        let slider = Slider::new(key, value)
            .range(lo..=hi)
            .step(1.0)
            .keyboard_step(if hi > 50.0 { 5.0 } else { 1.0 })
            .label(name)
            .hide_label()
            .value_text(shown.clone())
            .fill()
            .disabled(!able)
            .on_change(move |s: &mut App, v, _| s.change_light(|light| set(light, v)))
            .build(k);
        let head = row()
            .w_full()
            .center_y()
            .child(text(name).font(CARD_TITLE).color(k.c.text_base).grow(1.0))
            .child(text(shown).font(NUMBER_MEDIUM).color(k.c.text_muted).align(Align::End));
        let cell = col().key(format!("level-{key}")).gap(6.0).child(head).child(slider);
        if beside { cell.grow(1.0).w(0.0) } else { cell.w_full() }
    };
    let brightness = level(
        "brightness",
        "Brightness",
        light.brightness.into(),
        // Below that it looks as if it were off, and there is a switch for that.
        (5.0, 100.0),
        format!("{} %", light.brightness),
        |l, v| l.brightness = v.round() as u8,
    );
    let mut all = vec![brightness];
    if omen_core::is_animated(light.effect) {
        all.push(level("speed", "Speed", light.speed.into(), (1.0, 10.0), light.speed.to_string(), |l, v| {
            l.speed = v.round() as u8;
        }));
    }
    if light.effect == Effect::Wave {
        let way = SegmentedControl::new(&["Left to right", "Right to left"], Some(usize::from(light.reverse)))
            .key("way")
            .label("Direction")
            .fit()
            .aria_disabled(!able)
            .on_pick(|s: &mut App, i, _| s.change_light(|light| light.reverse = i == 1))
            .build(k);
        let head = text("Direction").font(CARD_TITLE).color(k.c.text_base);
        all.push(col().key("direction").gap(8.0).child(head).child(row().child(way)));
    }
    let card = card(k).key("levels").px(20.0).pt(16.0).pb(18.0);
    if beside { card.child(row().w_full().gap(32.0).children(all)) } else { card.gap(20.0).children(all) }
}

/// A set of colours to pick at once, drawn as the zones lie.
fn set(look: &Look, name: &'static str, colors: [Rgb; 4], chosen: bool, able: bool) -> El {
    let k = look.k;
    let [right, centre, left, wasd] = colors;
    let mut stripes = row().key("stripes").size(72.0, 22.0).radius(5.0).clip_rounded(5.0);
    for (i, (c, w)) in [(left, 0.5), (wasd, 1.0), (left, 0.5), (centre, 2.0), (right, 1.2)].into_iter().enumerate() {
        stripes = stripes.child(el().key(format!("s{i}")).grow(w).h_full().fill(color(c)));
    }
    // White would be lost on a light card, and black on a dark one.
    let edge = el().key("edge").absolute(0.0, 0.0).size(72.0, 22.0).radius(5.0).border(1.0, k.c.border_muted);
    let stripes = stripes.child(edge);
    let chip = row()
        .key(name)
        .h(40.0)
        .pl(9.0)
        .pr(14.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(if chosen { 2.0 } else { 0.5 }, if chosen { k.c.border_strong } else { k.c.border_muted })
        .hover_border(k.c.border_strong)
        .role("button")
        .label(format!("Colours: {name}"))
        .focusable(true)
        .child(stripes)
        .child(text(name).font(CARD_TITLE).color(k.c.text_base))
        .children(chosen.then(|| icon(&rune_theme_opencode::icons::CHECK_SMALL, 16.0).color(k.c.icon_base)));
    if !able {
        return chip.aria_disabled(true).opacity(0.55);
    }
    chip.cursor(Cursor::Pointer).on_press(move |s: &mut App| {
        s.change_light(|light| light.colors = colors);
    })
}
