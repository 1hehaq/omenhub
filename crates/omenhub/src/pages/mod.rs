//! What is in the panel beside the sidebar.

mod battery;
mod cooling;
mod display;
mod graphics;
mod lighting;
pub mod network;
mod overview;
mod performance;
mod settings;

use omen_core::wire::Request;
use omen_core::{Caps, FanState, Profile, Status};
use rune::{El, Icon, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Callout, ControlSize, CopyButton, Dialog, Kit, SegmentedControl, Select};

pub use lighting::zone_color;

use crate::app::{App, Page, Service};
use crate::desktop::{self, Init};
use crate::icons;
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
        Page::Network => network::view(s, look, width, &mut parts),
        Page::Settings => settings::view(s, look, &mut parts, overlays),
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
            Absence::Forbidden => callout.description(
                "Only whoever is logged in at the laptop itself, its administrators and the members of the group omenhub may change how it runs.",
            ),
            Absence::Stopped => {
                let words = "Nothing can be changed until the omenhub service runs.";
                match s.init.and_then(Init::by_hand) {
                    Some([command, _]) => callout.description(format!("{words} To start it: {command}")),
                    None => start_service(s, look).into_iter().fold(callout.description(words), Callout::action),
                }
            }
        };
        notices.push(callout.build(k).key("absent"));
    } else if s.service == Service::Here && !s.status.module {
        let why = s.status.module_note.as_deref().unwrap_or("Fans, lighting and power limits can only be watched.");
        notices.push(Callout::neutral().title("The kernel module is not loaded").description(why).build(k).key("module"));
    } else if let Some(title) = untried(s) {
        let open = Button::new("Open Settings")
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut App| s.open(Page::Settings))
            .build(k);
        let words = "The laptop's firmware keeps this to itself until you allow untried controls in Settings.";
        notices.push(Callout::neutral().title(title).description(words).action(open).build(k).key("untried"));
    }
    notices
}

/// What this page could do if the user allowed it.
fn untried(s: &App) -> Option<&'static str> {
    let c = s.status.untested;
    let (it_is, title) = match s.page {
        Page::Performance => (c.cpu_limit || c.gpu_boost, "Power limits have not been tried on this model yet"),
        Page::Cooling => (c.fans, "Fan control has not been tried on this model yet"),
        Page::Lighting => (c.lighting, "The keyboard's light has not been tried on this model yet"),
        Page::Battery => (c.charge, "The charge limit has not been tried on this model yet"),
        _ => (false, ""),
    };
    (it_is && !s.settings.untested).then_some(title)
}

/// What the service's warning is about.
fn alert_title(status: &Status) -> &'static str {
    match status.fan_state {
        Some(FanState::Guard | FanState::Fallback) => "Look after the cooling",
        _ => "Not everything worked",
    }
}

/// Asks systemd for the service, where there is one. The desktop asks for the password.
fn start_service(s: &App, look: &Look) -> Option<El> {
    let start = Button::new("Start service")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .disabled(s.busy)
        .on_press(|s: &mut App| {
            s.run(|| desktop::command("systemctl", &["start", desktop::SERVICE]));
        });
    (s.init == Some(Init::Systemd)).then(|| start.build(look.k))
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
    if !has_profiles(s) {
        return row().key("profile");
    }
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

/// Whether a page has to show a control of the firmware. It does not if this laptop has none like it,
/// but as long as nobody can say, it does.
fn has(s: &App, control: fn(&Caps) -> bool) -> bool {
    s.service != Service::Here || !s.status.module || control(&s.status.caps) || control(&s.status.untested)
}

/// The same for the profiles, which the kernel offers by itself.
fn has_profiles(s: &App) -> bool {
    s.service != Service::Here || s.status.caps.profile
}

/// Asks before something is done that needs a thought.
struct Question<'a> {
    key: &'static str,
    open: bool,
    title: &'a str,
    words: &'a str,
    yes: &'a str,
}

impl Question<'_> {
    fn build(self, k: &Kit, overlays: &mut Vec<El>, act: impl Fn(&mut App) + 'static) {
        let cancel = Button::new("Cancel").variant(ButtonVariant::Outline).on_press(|s: &mut App| s.asking = None).build(k);
        let yes = Button::new(self.yes)
            .variant(ButtonVariant::Contrast)
            .on_press(move |s: &mut App| {
                s.asking = None;
                act(s);
            })
            .build(k);
        Dialog::new(self.key, self.title)
            .description(self.words)
            .width(420.0)
            .fit()
            .open(self.open)
            .on_close(|s: &mut App| s.asking = None)
            .footer(row().w_full().gap(8.0).justify_end().child(cancel).child(yes))
            .build(k, overlays);
    }
}

/// A menu. Rune leaves it to the app to remember whether one is open, and without that it never
/// opens, so the pages get theirs from here.
fn menu(s: &App, key: &str, options: &[&str]) -> Select {
    let (open, own) = (s.menus.get(key).copied().unwrap_or_default(), key.to_owned());
    Select::new(key, options).open_state(&open, move |s: &mut App| s.menus.entry(own.clone()).or_default())
}

/// A small button that copies something and says for a moment that it has.
fn copy_button(s: &App, key: &str, button: CopyButton) -> CopyButton {
    let (state, own) = (s.copies.get(key).cloned().unwrap_or_default(), key.to_owned());
    let button = button.variant(ButtonVariant::Outline).control_size(ControlSize::Small);
    button.bind(&state, move |s: &mut App| s.copies.entry(own.clone()).or_default())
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
    fn a_page_says_what_it_could_do_and_why_it_does_not() {
        let mut s = App::new(Machine::default(), Prefs::default());
        s.service = Service::Here;
        s.status = Status { module: true, untested: Caps { fans: true, charge: true, ..Caps::default() }, ..Status::default() };
        let mut said = |page, allowed| {
            (s.page, s.settings.untested) = (page, allowed);
            notices(&s, Look::of(true)).len()
        };
        assert_eq!([Page::Cooling, Page::Battery, Page::Performance, Page::Overview].map(|p| said(p, false)), [1, 1, 0, 0]);
        assert_eq!(said(Page::Cooling, true), 0, "it is allowed");
    }

    #[test]
    fn a_control_that_no_laptop_like_this_has_is_not_shown() {
        let mut s = App::new(Machine::default(), Prefs::default());
        let fans = |s: &App| has(s, |c| c.fans);
        assert!(fans(&s) && has_profiles(&s), "nobody has been asked yet");
        s.service = Service::Here;
        assert!(fans(&s), "without the module nobody knows");
        s.status.module = true;
        assert!(!fans(&s) && !has_profiles(&s));
        s.status.untested.fans = true;
        assert!(fans(&s), "it is there, if only untried");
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
