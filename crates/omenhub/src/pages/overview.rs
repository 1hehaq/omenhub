//! Everything at a glance.

use omen_core::{FanState, Gpu};
use rune::{El, Icon, col, icon, row, text};
use super::{columns, history, metered, numbered, worded};
use crate::app::{App, DISK, MEMORY, NETWORK};
use crate::icons;
use crate::now::{CPU_HEAT, GPU_HEAT, Level, Value};
use crate::theme::{FIGURE, Heat, Look, NUMBER, NUMBER_MEDIUM, READOUT};
use crate::ui::chart::ChartId;
use crate::ui::gauge::ring;
use crate::ui::tile::tile;
use crate::ui::{card, card_head};

pub const RING: f32 = 128.0;
/// The ring is open at the bottom, so its card needs less than all of it.
pub const FACE: f32 = 118.0;

pub fn view(s: &App, look: &'static Look, width: f32, parts: &mut Vec<El>) {
    let across = if width < 780.0 { 2 } else { 4 };
    parts.push(columns("cards", across, vec![processor(s, look), graphics(s, look), fans(s, look), battery(s, look)]));

    parts.push(history(s, look, width, &[ChartId::Temperature, ChartId::Power]));
    let across = if width < 780.0 { 1 } else { 3 };
    parts.push(columns("tiles", across, vec![memory(s, look), disk(s, look), network(s, look)]));
}

/// A card with something round on top and rows of numbers under it.
fn vital(look: &Look, key: &'static str, glyph: &'static Icon, title: &str, end: Option<El>, face: El, rows: Vec<El>) -> El {
    let k = look.k;
    card(k)
        .key(key)
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .px(18.0)
        .pt(16.0)
        .pb(16.0)
        .gap(14.0)
        .child(card_head(k, Some(glyph), title, end))
        .child(row().key("face").w_full().h(FACE).items_start().justify_center().child(face))
        .child(col().key("rows").w_full().gap(10.0).children(rows))
}

pub fn figure(s: &App, look: &Look, value: Value, heat: Heat, unit: &str) -> El {
    let k = look.k;
    col()
        .key("figure")
        .items_center()
        .child(s.readouts.text(value, FIGURE).color(look.heat(heat)))
        .child(text(unit).font(k.ty.small).color(k.c.text_muted))
}

/// Where a temperature ring turns warm and hot.
pub fn bands(look: &Look, (warm, hot): (f32, f32)) -> [(f32, f32, rune::Color); 2] {
    let gap = 0.012;
    let c = &look.k.c;
    [(warm / 100.0 + gap, hot / 100.0 - gap, c.warning.fg.alpha(0.55)), (hot / 100.0 + gap, 1.0, look.omen.alpha(0.7))]
}

fn processor(s: &App, look: &Look) -> El {
    let heat = s.now.cpu_heat();
    let ink = if heat == Heat::Calm { look.cpu } else { look.heat(heat) };
    let middle = figure(s, look, Value::CpuTemp, heat, s.prefs.degrees.unit());
    let face = ring(look.k, RING, s.readouts.arc(Level::CpuTemp), ink, &bands(look, CPU_HEAT), middle);
    let rows = vec![
        metered(s, look, "Load", Value::CpuLoad, "%", Level::CpuLoad, look.cpu),
        numbered(s, look, "Clock", Value::CpuClock, "GHz"),
        numbered(s, look, "Power", Value::CpuWatts, "W"),
    ];
    vital(look, "processor", &icons::CHIP, "Processor", None, face, rows)
}

fn graphics(s: &App, look: &Look) -> El {
    let k = look.k;
    let resting = |glyph: &'static Icon, word: &str| {
        col()
            .key("resting")
            .items_center()
            .gap(6.0)
            .child(icon(glyph, 20.0).color(k.c.icon_muted))
            .child(text(word).font(NUMBER_MEDIUM).color(k.c.text_muted))
    };
    let heat = s.now.gpu_heat();
    let ink = if heat == Heat::Calm { look.gpu } else { look.heat(heat) };
    let middle = match s.now.gpu {
        Gpu::Awake(_) => figure(s, look, Value::GpuTemp, heat, s.prefs.degrees.unit()),
        Gpu::Asleep => resting(&icons::MOON, "Asleep"),
        Gpu::Idle => resting(&icons::MOON, "Idle"),
        Gpu::Absent => resting(&icons::GRAPHICS, "Off"),
    };
    let face = ring(k, RING, s.readouts.arc(Level::GpuTemp), ink, &bands(look, GPU_HEAT), middle);
    let rows = vec![
        metered(s, look, "Load", Value::GpuLoad, "%", Level::GpuLoad, look.gpu),
        numbered(s, look, "Clock", Value::GpuClock, "GHz"),
        numbered(s, look, "Power", Value::GpuWatts, "W"),
    ];
    vital(look, "graphics", &icons::GRAPHICS, "Graphics", None, face, rows)
}

/// What is deciding how fast the fans turn, in a word.
pub fn fan_state(state: Option<FanState>) -> &'static str {
    match state {
        None | Some(FanState::Firmware) => "Automatic",
        Some(FanState::Curve) => "Curve",
        Some(FanState::Manual) => "Manual",
        Some(FanState::Max) => "Maximum",
        Some(FanState::HeatFloor) => "Raised for heat",
        Some(FanState::Guard) => "Cooling down",
        Some(FanState::Fallback) => "Back to automatic",
    }
}

fn fans(s: &App, look: &Look) -> El {
    let k = look.k;
    let fan = |i: usize, name: &str, value: Value| {
        col()
            .key(name.to_owned())
            .items_center()
            .gap(8.0)
            .child(s.rotors[i].view(look, 68.0, s.on_battery()))
            .child(s.readouts.text(value, READOUT).color(k.c.text_base))
            .child(text(name).font(k.ty.small).color(k.c.text_muted).mt(-6.0))
    };
    let face = row()
        .key("rotors")
        .w_full()
        .justify_evenly()
        .child(fan(0, "Processor", Value::CpuFan))
        .child(fan(1, "Graphics", Value::GpuFan));
    let rows = vec![
        metered(s, look, "Speed", Value::FanPercent, "%", Level::Fans, k.c.icon_base),
        worded(look, "Control", fan_state(s.status.fan_state)),
        numbered(s, look, "Keyboard deck", Value::DeckTemp, s.prefs.degrees.unit()),
    ];
    let unit = text("rpm").font(k.ty.small).color(k.c.text_faint);
    vital(look, "fans", &icons::FAN, "Fans", Some(unit), face, rows)
}

fn battery(s: &App, look: &Look) -> El {
    let k = look.k;
    let low = s.battery_is_low();
    let ink = if low { look.omen } else { k.c.icon_base };
    let middle = figure(s, look, Value::BatteryPercent, if low { Heat::Hot } else { Heat::Calm }, "%");
    let face = ring(k, RING, s.readouts.arc(Level::Battery), ink, &[], middle);
    let rows = vec![
        metered(s, look, "Health", Value::BatteryHealth, "%", Level::BatteryHealth, k.c.icon_base),
        worded(look, "State", super::battery::state(s)),
        numbered(s, look, "Power", Value::BatteryWatts, "W"),
    ];
    let source = match s.now.sample.on_ac {
        Some(true) => Some(icon(&icons::PLUG, 16.0).color(k.c.icon_muted)),
        _ => None,
    };
    vital(look, "battery", &icons::BATTERY, "Battery", source, face, rows)
}

fn memory(s: &App, look: &'static Look) -> El {
    let k = look.k;
    let total = s.now.sample.memory.map_or(0.0, |m| m.total as f32 / 1024f32.powi(3));
    let used = row()
        .items_baseline()
        .gap(4.0)
        .child(s.readouts.text(Value::MemoryUsed, READOUT).color(k.c.text_base))
        .child(text(format!("of {total:.1} GB")).font(k.ty.small).color(k.c.text_muted));
    let end = row()
        .center_y()
        .child(s.readouts.text(Value::MemoryPercent, NUMBER).color(k.c.text_muted))
        .child(text("%").font(k.ty.small).color(k.c.text_faint).pl(3.0));
    tile(look, "memory", &icons::MEMORY, "Memory", Some(end), vec![("In use", used)], &s.sparks[MEMORY])
}

fn disk(s: &App, look: &'static Look) -> El {
    let ink = look.k.c.text_base;
    let numbers = vec![
        ("Read", s.readouts.text(Value::DiskRead, READOUT).color(ink)),
        ("Written", s.readouts.text(Value::DiskWrite, READOUT).color(ink)),
    ];
    let end = row()
        .center_y()
        .child(s.readouts.text(Value::SsdTemp, NUMBER).color(look.k.c.text_muted))
        .child(text(s.prefs.degrees.unit()).font(look.k.ty.small).color(look.k.c.text_faint).pl(3.0));
    tile(look, "disk", &icons::DISK, "Disk", Some(end), numbers, &s.sparks[DISK])
}

fn network(s: &App, look: &'static Look) -> El {
    let ink = look.k.c.text_base;
    let numbers = vec![
        ("Down", s.readouts.text(Value::NetDown, READOUT).color(ink)),
        ("Up", s.readouts.text(Value::NetUp, READOUT).color(ink)),
    ];
    tile(look, "network", &icons::NETWORK, "Network", None, numbers, &s.sparks[NETWORK])
}
