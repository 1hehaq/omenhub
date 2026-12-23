//! The screens and how often they draw.

use rune::{El, col, el, icon, row, text};
use rune_kit::{Badge, BadgeVariant, Callout, SegmentedControl};
use rune_theme_opencode::icons as ic;

use super::{GAP, columns, fact, menu};
use crate::app::App;
use crate::hypr::{self, Monitor};
use crate::theme::{FIGURE, Look, NUMBER, NUMBER_MEDIUM};
use crate::ui::{about_text, card, card_head};

const PAD_X: f32 = 20.0;
/// What a refresh rate takes in a row of them.
const RATE_W: f32 = 68.0;

pub fn view(s: &App, look: &Look, width: f32, parts: &mut Vec<El>, overlays: &mut Vec<El>) {
    let k = look.k;
    let Some(monitors) = s.monitors.as_deref() else {
        let words = "Refresh rates can be set here under Hyprland. In another desktop, use its own display settings.";
        parts.push(Callout::neutral().title("No Hyprland").description(words).build(k).key("elsewhere"));
        return;
    };
    let across = if width < 760.0 { 1 } else { 2 };
    let room = (width - GAP * (across - 1) as f32) / across as f32 - 2.0 * PAD_X;
    let cards = monitors.iter().map(|m| monitor(s, look, m, room, overlays)).collect();
    parts.push(columns("monitors", across, cards));
    parts.push(about_text(k, "A lower rate saves power on battery: the built-in screen draws less at 60 Hz than at 165 Hz."));
}

fn monitor(s: &App, look: &Look, m: &Monitor, room: f32, overlays: &mut Vec<El>) -> El {
    let k = look.k;
    let internal = m.name.starts_with("eDP");
    let title = if internal { "Built-in screen".to_owned() } else { m.model.clone() };
    let vrr = m.vrr.then(|| Badge::new("Variable").variant(BadgeVariant::Subtle).build(k));
    let rate = row()
        .items_baseline()
        .gap(6.0)
        .child(text(format!("{:.0}", m.mode.rate)).font(FIGURE).color(k.c.text_base))
        .child(text("Hz").font(k.ty.small).color(k.c.text_faint));
    // The screen in its own proportions.
    let (w, h) = (m.mode.width.max(1) as f32, m.mode.height.max(1) as f32);
    let tall = 104.0;
    let screen = el()
        .key("screen")
        .size((tall * w / h).min(230.0), tall)
        .radius(6.0)
        .fill(k.c.bg_base)
        .border(2.0, k.c.border_strong)
        .center()
        .child(rate);
    let foot = el().key("foot").size(48.0, 3.0).radius(1.5).fill(k.c.border_strong);
    let rates = m.rates();
    let now = rates.iter().position(|r| (r - m.mode.rate).abs() < 1.0);
    let labels: Vec<String> = rates.iter().map(|r| format!("{r:.0} Hz")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let picker = (rates.len() > 1).then(|| {
        let (own, names) = (m.clone(), labels.iter().map(|&l| l.to_owned()).collect::<Vec<_>>());
        let rates_shown = rates.len() as f32;
        let pick = move |s: &mut App, i: usize| {
            if !s.busy && now != Some(i) {
                let (m, rate) = (own.clone(), rates[i]);
                s.run(move || hypr::set_rate(&m, rate));
            }
        };
        if rates_shown * RATE_W <= room {
            let row = SegmentedControl::new(&labels, now).key("rates").label("Refresh rate").fit().aria_disabled(s.busy);
            return row.on_pick(move |s: &mut App, i, _| pick(s, i)).build(k);
        }
        let menu = menu(s, &format!("{}-rates", m.name), &labels).label("Refresh rate").disabled(s.busy);
        menu.current(now.map(|i| labels[i]))
            .on_choose(move |s: &mut App, picked: &str, _| {
                if let Some(i) = names.iter().position(|n| n == picked) {
                    pick(s, i);
                }
            })
            .build(k, overlays)
    });
    let value = |words: String| text(words).font(NUMBER_MEDIUM);
    card(k)
        .key(m.name.clone())
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .px(PAD_X)
        .pt(16.0)
        .pb(18.0)
        .gap(16.0)
        .child(card_head(k, Some(&ic::MONITOR), &title, vrr))
        .child(col().key("drawing").w_full().items_center().gap(5.0).child(screen).child(foot))
        .child(
            col()
                .key("facts")
                .w_full()
                .gap(10.0)
                .child(fact(look, "Connector", value(m.name.clone()), ""))
                .child(fact(look, "Resolution", value(format!("{} × {}", m.mode.width, m.mode.height)), ""))
                .child(fact(look, "Scale", value(format!("{:.0}", m.scale * 100.0)), "%")),
        )
        .children(picker.map(|p| {
            let name = text("Refresh rate").font(NUMBER).color(k.c.text_muted);
            col().key("rate").w_full().gap(8.0).child(name).child(row().child(p))
        }))
        .children(icon_note(look, m))
}

fn icon_note(look: &Look, m: &Monitor) -> Option<El> {
    let k = look.k;
    m.vrr.then(|| {
        row()
            .key("vrr")
            .w_full()
            .gap(8.0)
            .items_start()
            .child(icon(&ic::INFO, 16.0).color(k.c.icon_muted))
            .child(about_text(k, "It follows the frame rate of games, up to the rate above.").grow(1.0).shrink().min_w(0.0))
    })
}
