//! Which graphics chip draws what, and what the discrete one is doing.

use omen_core::wire::Request;
use omen_core::{Gpu, Mux};
use rune::{El, Icon, col, icon, row, text};
use rune_kit::Callout;

use super::overview::{FACE, RING, bands, figure};
use super::{Question, can, columns, metered, numbered};
use crate::app::{App, Ask, Service};
use crate::icons;
use crate::now::{GPU_HEAT, Level, Value};
use crate::theme::{Heat, Look, NUMBER_MEDIUM};
use crate::ui::chart::ChartId;
use crate::ui::gauge::ring;
use crate::ui::{Choice, card, card_head, section, wiring};

const WAYS: [(Mux, &str, &Icon, &str); 2] = [
    (
        Mux::Hybrid,
        "Hybrid",
        &icons::LEAF,
        "The processor's own graphics drive the built-in screen. The discrete chip helps when needed and sleeps otherwise.",
    ),
    (
        Mux::Discrete,
        "Discrete only",
        &icons::BOLT,
        "The discrete chip drives the built-in screen itself. Shorter delays in games, but it never sleeps.",
    ),
];

pub fn view(s: &App, look: &'static Look, width: f32, parts: &mut Vec<El>, overlays: &mut Vec<El>) {
    let k = look.k;
    let (now, next) = (s.status.mux, s.status.mux_next);
    if now.is_some() && next.is_some() && now != next {
        let words = "The laptop changes over when it starts the next time. Until then everything stays as it is.";
        parts.push(Callout::info().title("Restart to finish switching").description(words).build(k).key("pending"));
    }
    let wires = card(k).key("wires").w_full().px(20.0).pt(16.0).pb(20.0).gap(16.0);
    parts.push(wires.child(card_head(k, None, "How the screens are connected", None)).child(wiring::view(s, look, width - 40.0)));

    let ways = WAYS.map(|(mux, title, glyph, about)| {
        let choice = Choice {
            key: title,
            glyph,
            title,
            about,
            chosen: next.or(now) == Some(mux),
            enabled: can(s, s.status.caps.mux),
            ink: k.c.icon_base,
        };
        choice.build(k, move |s| {
            if s.status.mux_next.or(s.status.mux) != Some(mux) {
                s.asking = Some(Ask::Mux(mux));
            }
        })
    });
    let ways = columns("ways", if width < 560.0 { 1 } else { 2 }, ways.into());
    let ways = ways.role("radiogroup").label("Built-in screen").focus_group();
    if s.service != Service::Here || s.status.caps.mux {
        parts.push(section(k, "Built-in screen", None, ways));
    }

    parts.push(chip(s, look));
    parts.push(super::history(s, look, width, &[ChartId::Load, ChartId::Temperature]));
    ask(s, look, overlays);
}

/// Asked before anything is written, because it is the one setting that can leave someone in
/// front of a screen they did not expect.
fn ask(s: &App, look: &Look, overlays: &mut Vec<El>) {
    let (open, mux) = match s.asking {
        Some(Ask::Mux(mux)) => (true, mux),
        _ => (false, Mux::Hybrid),
    };
    let (title, words) = match mux {
        Mux::Discrete => (
            "Switch to Discrete only?",
            "From the next start on, the discrete chip drives the built-in screen. The battery will not last as long. \
             You can switch back here at any time.",
        ),
        Mux::Hybrid => (
            "Switch to Hybrid?",
            "From the next start on, the processor's own graphics drive the built-in screen, and the discrete chip can sleep.",
        ),
    };
    let question = Question { key: "mux", open, title, words, yes: "Switch at the next start" };
    question.build(look.k, overlays, move |s| s.ask(Request::Mux(mux)));
}

/// The discrete chip in numbers.
fn chip(s: &App, look: &Look) -> El {
    let k = look.k;
    let resting = |word: &str| {
        let sign = icon(&icons::MOON, 20.0).color(k.c.icon_muted);
        col().key("resting").items_center().gap(6.0).child(sign).child(text(word).font(NUMBER_MEDIUM).color(k.c.text_muted))
    };
    let heat = s.now.gpu_heat();
    let ink = if heat == Heat::Calm { look.gpu } else { look.heat(heat) };
    let (middle, words) = match s.now.gpu {
        Gpu::Awake(_) => (figure(s, look, Value::GpuTemp, heat, s.prefs.degrees.unit()), "Awake"),
        Gpu::Idle => (resting("Idle"), "On, but nothing uses it. It is left alone so that it can fall asleep."),
        Gpu::Asleep => (resting("Asleep"), "Powered off until something needs it."),
        Gpu::Absent => (resting("Off"), "Its driver does not report it."),
    };
    let face = row().h(FACE).items_start().child(ring(k, RING, s.readouts.arc(Level::GpuTemp), ink, &bands(look, GPU_HEAT), middle));
    let total = match s.now.gpu {
        Gpu::Awake(g) => g.memory_total_mb.map(|m| format!("of {:.0} GB", m as f32 / 1024.0)),
        _ => None,
    };
    let left = col()
        .key("left")
        .grow(1.0)
        .w(0.0)
        .gap(14.0)
        .child(metered(s, look, "Load", Value::GpuLoad, "%", Level::GpuLoad, look.gpu))
        .child(metered(s, look, "Memory", Value::GpuMemory, total.as_deref().unwrap_or("GB"), Level::GpuMemory, look.gpu));
    let right = col()
        .key("right")
        .grow(1.0)
        .w(0.0)
        .gap(10.0)
        .child(numbered(s, look, "Clock", Value::GpuClock, "GHz"))
        .child(numbered(s, look, "Power", Value::GpuWatts, "W"))
        .child(numbered(s, look, "Power limit", Value::GpuWattLimit, "W"));
    let name = s.machine.gpu.as_deref().unwrap_or("Discrete graphics");
    let state = text(words).font(k.ty.small).color(k.c.text_muted);
    let numbers = row().key("numbers").w_full().gap(32.0).center_y().child(face).child(left).child(right);
    card(k)
        .key("chip")
        .w_full()
        .px(20.0)
        .pt(16.0)
        .pb(16.0)
        .gap(16.0)
        .child(card_head(k, Some(&icons::GRAPHICS), name, Some(state)))
        .child(numbers)
}
