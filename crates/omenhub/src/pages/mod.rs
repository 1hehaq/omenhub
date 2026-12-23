//! What is in the panel beside the sidebar.

mod battery;
mod cooling;
mod display;
mod graphics;
mod lighting;
mod overview;
mod performance;
mod settings;

use omen_core::wire::Request;
use omen_core::{FanState, Profile, Status};
use rune::{El, Icon, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Callout, ControlSize, SegmentedControl, Select};

pub use lighting::zone_color;

use crate::app::{App, Page, Service};
use crate::{desktop, icons};
use crate::link::Absence;
use crate::now::Value;
use crate::theme::{Look, NUMBER, NUMBER_MEDIUM, SECTION};
use crate::ui;
use crate::ui::chart::{ChartId, LEAST_W, Range, chart};
use crate::ui::gauge::bar;

pub fn view(s: &App, look: &'static Look, panel: f32, overlays: &mut Vec<El>) -> El {
    let width = ui::content_width(panel);
    let mut parts: Vec<El> = notices(s, look);
    match s.page {
        Page::Overview => overview::view(s, look, width, &mut parts),
        Page::Performance => performance::view(s, look, width, &mut parts),
        Page::Cooling => cooling::view(s, look, width, &mut parts),
        Page::Lighting => lighting::view(s, look, width, &mut parts),
        Page::Graphics => graphics::view(s, look, width, &mut parts, overlays),
        Page::Display => display::view(s, look, width, &mut parts, overlays),
        Page::Battery => battery::view(s, look, width, &mut parts, overlays),
        Page::Settings => settings::view(s, look, &mut parts),
    }
    ui::page(s.page.title(), parts)
}

/// What the user should know on any page.
fn notices(s: &App, look: &Look) -> Vec<El> {
    let k = look.k;
    let mut notices = Vec::new();
    if let Some(alert) = &s.status.alert {
        notices.push(Callout::warning().title(alert_title(&s.status)).description(alert.clone()).build(k).key("alert"));
    }
    if let Some(why) = &s.trouble {
        let callout = Callout::danger().title("That did not work").description(why.clone());
        notices.push(callout.on_close(|s: &mut App| s.trouble = None).build(k).key("trouble"));
    }
    if let Service::Absent(absence) = s.service {
        let callout = Callout::neutral().title("Watching only");
        let callout = match absence {
            Absence::Missing => callout.description("Nothing can be changed yet, because the omenhub service is not installed."),
            Absence::Forbidden => {
                callout.description("Only administrators may change how this laptop runs, and your account is not in the wheel group.")
            }
            Absence::Stopped => callout
                .description("Nothing can be changed until the omenhub service runs.")
                .action(start_service(s, look)),
        };
        notices.push(callout.build(k).key("absent"));
    } else if s.service == Service::Here && !s.status.module {
        let why = s.status.module_note.as_deref().unwrap_or("Fans, lighting and power limits can only be watched.");
        notices.push(Callout::neutral().title("The kernel module is not loaded").description(why).build(k).key("module"));
    }
    notices
}

/// What the service's warning is about.
fn alert_title(status: &Status) -> &'static str {
    match status.fan_state {
        Some(FanState::Guard | FanState::Fallback) => "Look after the cooling",
        _ => "Not everything worked",
    }
}

/// Asks systemd for the service. The desktop asks for the password.
fn start_service(s: &App, look: &Look) -> El {
    Button::new("Start service")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .disabled(s.busy)
        .on_press(|s: &mut App| {
            s.run(|| desktop::command("systemctl", &["start", desktop::SERVICE]));
        })
        .build(look.k)
}

pub const PROFILES: [(Profile, &str, &Icon); 3] = [
    (Profile::Eco, "Eco", &icons::LEAF),
    (Profile::Balanced, "Balanced", &icons::BALANCE),
    (Profile::Performance, "Performance", &icons::BOLT),
];

/// The width from which the toolbar has room for the vital numbers, however long they get.
const VITALS_FROM: f32 = 810.0;

/// The end of the toolbar: the vital numbers on pages that do not show them, and the profile.
pub fn toolbar(s: &App, look: &Look, panel: f32) -> El {
    let k = look.k;
    let mut vitals = row().key("vitals").center_y().gap(18.0).pr(16.0);
    if s.page != Page::Overview && panel >= VITALS_FROM {
        let degrees = s.prefs.degrees.unit();
        for (glyph, value, unit) in [
            (&icons::CHIP, Value::CpuTemp, degrees),
            (&icons::GRAPHICS, Value::GpuTemp, degrees),
            (&icons::FAN, Value::CpuFan, "rpm"),
        ] {
            vitals = vitals.child(
                row()
                    .key(glyph.name)
                    .center_y()
                    .gap(6.0)
                    .child(icon(glyph, 16.0).color(k.c.icon_muted))
                    .child(s.readouts.text(value, NUMBER_MEDIUM).color(k.c.text_base))
                    .child(text(unit).font(k.ty.small).color(k.c.text_faint).ml(-2.0)),
            );
        }
    }
    vitals.child(profile_switch(s, look))
}

fn profile_switch(s: &App, look: &Look) -> El {
    let running = PROFILES.iter().position(|p| Some(p.0) == s.status.profile);
    SegmentedControl::new(&PROFILES.map(|p| p.1), running)
        .key("profile")
        .label("Performance profile")
        .icons(&PROFILES.map(|p| Some(p.2)))
        .fit()
        .aria_disabled(!can(s, s.status.caps.profile))
        .on_pick(|s: &mut App, i, _| choose(s, PROFILES[i].0))
        .build(look.k)
}

pub fn choose(s: &mut App, profile: Profile) {
    if can(s, s.status.caps.profile) {
        s.status.profile = Some(profile);
        s.ask(Request::Profile(profile));
    }
}

fn profile_name(profile: Profile) -> &'static str {
    PROFILES[profile as usize].1
}

/// Whether a control does anything: the service is there and the machine has it.
pub fn can(s: &App, capable: bool) -> bool {
    s.service == Service::Here && capable
}

/// A menu. Rune leaves it to the app to remember whether one is open, and without that it never
/// opens, so the pages get theirs from here.
fn menu(s: &App, key: &str, options: &[&str]) -> Select {
    let (open, own) = (s.menus.get(key).copied().unwrap_or_default(), key.to_owned());
    Select::new(key, options).open_state(&open, move |s: &mut App| s.menus.entry(own.clone()).or_default())
}

/// Between the cards of a page.
const GAP: f32 = 12.0;

/// `items` in rows of `n`, all of one width and each row of one height.
fn columns(key: &str, n: usize, items: Vec<El>) -> El {
    let mut all = col().key(key.to_owned()).w_full().gap(GAP);
    let mut items = items.into_iter().peekable();
    let mut i = 0;
    while items.peek().is_some() {
        // Each in a cell of its own, for the padding of a card would count towards its share.
        let cells = (0..n).map(|j| {
            row().key(format!("cell-{j}")).grow(1.0).w(0.0).min_w(0.0).items_stretch().children(items.next())
        });
        all = all.child(row().key(format!("row-{i}")).w_full().gap(GAP).items_stretch().children(cells.collect::<Vec<_>>()));
        i += 1;
    }
    all
}

/// Charts side by side where there is room, and how far back they look above them.
fn history(s: &App, look: &'static Look, width: f32, charts: &[ChartId]) -> El {
    let shown = Range::ALL.iter().position(|&r| r == s.prefs.range);
    let ranges = SegmentedControl::new(&Range::ALL.map(Range::label), shown)
        .key("range")
        .label("How far back the charts look")
        .fit()
        .on_pick(|s: &mut App, i, _| s.change_prefs(|p| p.range = Range::ALL[i]))
        .build(look.k);
    let head = row()
        .key("head")
        .w_full()
        .center_y()
        .justify_between()
        .child(text("History").font(SECTION).color(look.k.c.text_base).role("heading"))
        .child(ranges);
    let across = if width < charts.len() as f32 * (LEAST_W + GAP) - GAP { 1 } else { charts.len() };
    let charts = charts.iter().map(|&id| chart(s, look, id, None)).collect();
    col().key("history").w_full().gap(12.0).child(head).child(columns("charts", across, charts))
}

/// A name and its live number.
fn numbered(s: &App, look: &Look, name: &str, value: Value, unit: &str) -> El {
    fact(look, name, s.readouts.text(value, NUMBER_MEDIUM), unit)
}

/// A name and a word for it.
fn worded(look: &Look, name: &str, value: &str) -> El {
    fact(look, name, text(value).font(NUMBER_MEDIUM), "")
}

fn fact(look: &Look, name: &str, value: El, unit: &str) -> El {
    let k = look.k;
    row()
        .key(name.to_owned())
        .w_full()
        .center_y()
        .child(text(name).font(NUMBER).color(k.c.text_muted).grow(1.0).truncate())
        .child(value.color(k.c.text_base))
        .children((!unit.is_empty()).then(|| text(unit).font(k.ty.small).color(k.c.text_faint).pl(4.0)))
}

/// A name, its live number, and a bar for how much of the whole that is.
fn metered(s: &App, look: &Look, name: &str, value: Value, unit: &str, level: crate::now::Level, ink: rune::Color) -> El {
    col()
        .key(format!("meter-{name}"))
        .w_full()
        .gap(6.0)
        .child(numbered(s, look, name, value, unit))
        .child(bar(look.k, s.readouts.level(level), ink))
}

#[cfg(test)]
mod tests {
    use omen_hw::Machine;

    use super::*;
    use crate::prefs::Prefs;

    #[test]
    fn nothing_is_said_to_be_missing_before_the_service_has_answered() {
        let mut s = App::new(Machine::default(), Prefs::default());
        assert_eq!(s.service, Service::Calling);
        assert_eq!(notices(&s, Look::of(true)).len(), 0);
        s.service = Service::Here;
        assert_eq!(notices(&s, Look::of(true)).len(), 1, "now it is known that there is no module");
    }

    #[test]
    fn a_warning_is_about_the_cooling_only_if_it_is() {
        let title = |fan_state| alert_title(&Status { fan_state, ..Status::default() });
        for hot in [FanState::Guard, FanState::Fallback] {
            assert_eq!(title(Some(hot)), "Look after the cooling");
        }
        for calm in [None, Some(FanState::Firmware), Some(FanState::Curve)] {
            assert_eq!(title(calm), "Not everything worked");
        }
    }
}
