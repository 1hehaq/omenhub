//! The screens and how often they draw.

use omen_hw::Output;
use rune::{El, col, el, icon, row, text};
use rune_kit::{Badge, BadgeVariant, Callout, SegmentedControl};
use rune_theme_opencode::icons as ic;

use super::{GAP, columns, fact, menu};
use crate::app::App;
use crate::screens::{self, Monitor, Way};
use crate::theme::{FIGURE, Look, NUMBER, NUMBER_MEDIUM};
use crate::ui::{about_text, card, card_head};

const PAD_X: f32 = 20.0;
/// What a refresh rate takes in a row of them.
const RATE_W: f32 = 68.0;

pub fn view(s: &App, look: &Look, width: f32, parts: &mut Vec<El>, overlays: &mut Vec<El>) {
    let k = look.k;
    // It takes a moment until somebody has looked.
    let Some(displays) = &s.displays else { return };
    let across = if width < 760.0 { 1 } else { 2 };
    let Some(screens) = &displays.screens else {
        let words = "This desktop lets no other program see or set its refresh rates. Use its own display settings for that.";
        parts.push(Callout::neutral().title("Your desktop keeps this to itself").description(words).build(k).key("elsewhere"));
        parts.push(columns("monitors", across, displays.outputs.iter().map(|o| output(look, o)).collect()));
        return;
    };
    let room = (width - GAP * (across - 1) as f32) / across as f32 - 2.0 * PAD_X;
    let cards = screens.monitors.iter().map(|m| monitor(s, look, screens.way, m, room, overlays)).collect();
    parts.push(columns("monitors", across, cards));
    parts.push(about_text(k, &format!("A lower refresh rate saves power on battery. {}", lasts(screens.way))));
}

/// What becomes of a change.
fn lasts(way: Way) -> &'static str {
    match way {
        Way::Mutter | Way::Muffin => "Your desktop asks you whether to keep a change.",
        Way::KScreen => "Your desktop keeps a change until you make another.",
        Way::Wlr | Way::Xrandr => "A change lasts until you log out. To keep it, set it in your desktop's own configuration too.",
    }
}

/// What is known of a screen without the desktop.
fn output(look: &Look, o: &Output) -> El {
    let title = if o.is_internal() { "Built-in screen" } else { o.model.as_deref().unwrap_or("External screen") };
    let size = o.size.map(|(w, h)| fact(look, "Native resolution", text(format!("{w} × {h}")).font(NUMBER_MEDIUM), ""));
    let connector = fact(look, "Connector", text(o.name.clone()).font(NUMBER_MEDIUM), "");
    screen(look, &o.name, title, o.size.unwrap_or((16, 9)), None, None, [Some(connector), size].into_iter().flatten())
}

/// The card of a screen, with a drawing of it in its own proportions.
fn screen(
    look: &Look,
    connector: &str,
    title: &str,
    (w, h): (u32, u32),
    badge: Option<El>,
    inside: Option<El>,
    facts: impl IntoIterator<Item = El>,
) -> El {
    let k = look.k;
    let tall = 104.0;
    let wide = tall * w.max(1) as f32 / h.max(1) as f32;
    let screen = el()
        .key("screen")
        .size(wide.min(230.0), tall)
        .radius(6.0)
        .fill(k.c.bg_base)
        .border(2.0, k.c.border_strong)
        .center()
        .children(inside);
    let foot = el().key("foot").size(48.0, 3.0).radius(1.5).fill(k.c.border_strong);
    card(k)
        .key(connector.to_owned())
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .px(PAD_X)
        .pt(16.0)
        .pb(18.0)
        .gap(16.0)
        .child(card_head(k, Some(&ic::MONITOR), title, badge))
        .child(col().key("drawing").w_full().items_center().gap(5.0).child(screen).child(foot))
        .child(col().key("facts").w_full().gap(10.0).children(facts))
}

fn monitor(s: &App, look: &Look, way: Way, m: &Monitor, room: f32, overlays: &mut Vec<El>) -> El {
    let k = look.k;
    let title = if m.is_internal() { "Built-in screen" } else { &m.model };
    let vrr = m.vrr.then(|| Badge::new("Variable").variant(BadgeVariant::Subtle).build(k));
    let rate = row()
        .items_baseline()
        .gap(6.0)
        .child(text(format!("{:.0}", m.mode.rate)).font(FIGURE).color(k.c.text_base))
        .child(text("Hz").font(k.ty.small).color(k.c.text_faint));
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
                s.run(move || screens::set_rate(way, &m, rate));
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
    let facts = [
        fact(look, "Connector", value(m.name.clone()), ""),
        fact(look, "Resolution", value(format!("{} × {}", m.mode.width, m.mode.height)), ""),
        fact(look, "Scale", value(format!("{:.0}", m.scale * 100.0)), "%"),
    ];
    // A screen that only exists in memory has none.
    let rate = (m.mode.rate > 0.0).then_some(rate);
    screen(look, &m.name, title, (m.mode.width, m.mode.height), vrr, rate, facts)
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
