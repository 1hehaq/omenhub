//! The fans: what they do, and who decides it.

use omen_core::{FanMode, FanState, HEAT_FLOOR, Profile};
use rune::{Align, El, Icon, col, icon, row, rule, text};
use rune_kit::{Button, ButtonVariant, ControlSize, SegmentedControl, Slider};
use rune_theme_opencode::icons as ic;

use super::{can, columns, has, has_profiles, history, numbered, profile_name};
use crate::app::App;
use crate::icons;
use crate::now::{Level, Value};
use crate::theme::{CARD_TITLE, FIGURE, Look, NUMBER_MEDIUM, PAGE_ABOUT};
use crate::ui::chart::ChartId;
use crate::ui::{Choice, about_text, card, card_head, curve, section};

const MODES: [(FanMode, &str, &Icon, &str); 4] = [
    (FanMode::Auto, "Automatic", &icons::SHIELD, "The laptop's firmware decides."),
    (FanMode::Curve, "Curve", &icons::CURVE, "Speed follows temperature, the way you draw it."),
    (FanMode::Manual, "Manual", &icons::HAND, "Both fans hold the speeds you set."),
    (FanMode::Max, "Maximum", &icons::FAN, "Everything the fans have, always."),
];

pub fn view(s: &App, look: &'static Look, width: f32, parts: &mut Vec<El>) {
    let k = look.k;
    let profile = s.profile();
    let tuning = s.settings.tuning(profile);
    parts.push(now(s, look, width));

    let modes = MODES.map(|(mode, title, glyph, about)| {
        let choice = Choice {
            key: title,
            glyph,
            title,
            about,
            chosen: tuning.fan_mode == mode,
            enabled: can(s, s.status.caps.fans),
            ink: k.c.icon_base,
        };
        choice.build(k, move |s| s.change(|settings| settings.tuning_mut(profile).fan_mode = mode))
    });
    let modes = columns("fan-modes", if width < 700.0 { 2 } else { 4 }, modes.into());
    let modes = modes.role("radiogroup").label("Fan control").focus_group();
    if has(s, |c| c.fans) {
        let title = if has_profiles(s) { format!("Fan control in {}", profile_name(profile)) } else { "Fan control".to_owned() };
        parts.push(section(k, &title, None, modes));
        match tuning.fan_mode {
            FanMode::Curve => parts.push(curves(s, look, profile)),
            FanMode::Manual => parts.push(speeds(s, look, profile)),
            FanMode::Auto | FanMode::Max => {}
        }
    }
    parts.push(history(s, look, width, &[ChartId::Fans, ChartId::Temperature]));
}

/// What the fans do at least in the heat, in rpm.
fn floor(s: &App) -> u16 {
    HEAT_FLOOR.1.min(s.fan_range()[1])
}

/// What the fans are doing, and why.
fn now(s: &App, look: &Look, width: f32) -> El {
    let k = look.k;
    let fan = |i: usize, name: &str, value: Value, level: Level| {
        let numbers = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(text(name).font(CARD_TITLE).color(k.c.text_muted))
            .child(
                row()
                    .items_baseline()
                    .gap(5.0)
                    .child(s.readouts.text(value, FIGURE).color(k.c.text_base))
                    .child(text("rpm").font(k.ty.small).color(k.c.text_faint)),
            )
            .child(crate::ui::gauge::bar(k, s.readouts.level(level), curve::ink(look, i)).mt(6.0));
        row().key(name.to_owned()).grow(1.0).w(0.0).min_w(0.0).gap(18.0).center_y().child(s.rotors[i].view(look, 96.0, s.on_battery())).child(numbers)
    };
    let (glyph, ink, title, about) = why(s, look);
    let state = row()
        .key("state")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(icon(glyph, 16.0).color(ink))
        .child(text(title).font(CARD_TITLE).color(k.c.text_base))
        .child(text(about).font(PAGE_ABOUT).color(k.c.text_muted).grow(1.0).shrink().min_w(0.0).truncate());
    let mut fans = row().key("fans").w_full().gap(28.0);
    fans = fans.child(fan(0, "Processor fan", Value::CpuFan, Level::CpuFan));
    fans = fans.child(fan(1, "Graphics fan", Value::GpuFan, Level::GpuFan));
    if width > 780.0 {
        let degrees = s.prefs.degrees.unit();
        let temps = col()
            .key("temps")
            .w(220.0)
            .gap(8.0)
            .justify_center()
            .child(numbered(s, look, "Keyboard deck", Value::DeckTemp, degrees))
            .child(numbered(s, look, "Air inside", Value::AirTemp, degrees))
            .child(numbered(s, look, "SSD", Value::SsdTemp, degrees));
        fans = fans.child(temps);
    }
    card(k).key("now").w_full().px(20.0).pt(20.0).pb(16.0).gap(18.0).child(fans).child(rule(0.5, k.c.border_base)).child(state)
}

/// Why the fans run as they do: a sign, its colour, and words for it.
fn why(s: &App, look: &Look) -> (&'static Icon, rune::Color, &'static str, String) {
    let k = look.k;
    let asked = s.status.fan_target.map_or(String::new(), |t| {
        if t[0] == t[1] { format!("Asking for {} rpm.", t[0]) } else { format!("Asking for {} and {} rpm.", t[0], t[1]) }
    });
    let calm = k.c.icon_muted;
    match s.status.fan_state {
        None | Some(FanState::Firmware) => (&icons::SHIELD, calm, "Automatic", "The laptop's firmware decides.".into()),
        Some(FanState::Curve) => (&icons::CURVE, calm, "Following the curve", asked),
        Some(FanState::Manual) => (&icons::HAND, calm, "Holding your speeds", asked),
        Some(FanState::Max) => (&icons::FAN, calm, "Full speed", "As you asked.".into()),
        Some(FanState::HeatFloor) => {
            let from = s.prefs.degrees.show(HEAT_FLOOR.0.into());
            let why = format!("At {from} and above the fans never run slower than {} rpm.", floor(s));
            (&icons::THERMOMETER, k.c.warning.fg, "Faster than asked", why)
        }
        Some(FanState::Guard) => {
            (&icons::THERMOMETER, look.omen, "Cooling down", "Full speed until the chips are out of danger.".into())
        }
        Some(FanState::Fallback) => {
            let why = "A sensor or a fan stopped answering, so the firmware took over.";
            (&ic::WARNING, k.c.warning.fg, "Back to automatic", why.into())
        }
    }
}

fn curves(s: &App, look: &'static Look, profile: Profile) -> El {
    let k = look.k;
    let fan = SegmentedControl::new(&["Processor", "Graphics"], Some(s.editor.fan))
        .key("whose")
        .label("Whose temperature")
        .icons(&[Some(&icons::CHIP), Some(&icons::GRAPHICS)])
        .fit()
        .on_pick(|s: &mut App, i, _| s.editor.fan = i)
        .build(k);
    let reset = Button::new("Reset")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .disabled(curve::is_builtin(s, profile) || !can(s, s.status.caps.fans))
        .on_press(|s: &mut App| curve::reset(s))
        .build(k);
    let head = row().gap(8.0).center_y().child(reset).child(fan);
    let hint = "Drag a point, or move it with the arrow keys. Double-click to add one, press Delete to take one out. \
                The fans run at the faster of the two curves.";
    card(k)
        .key("curves")
        .w_full()
        .px(20.0)
        .pt(16.0)
        .pb(16.0)
        .gap(14.0)
        .child(card_head(k, None, "Fan speed by temperature, rpm", Some(head)))
        .child(curve::view(s, look))
        .child(about_text(k, hint))
}

fn speeds(s: &App, look: &Look, profile: Profile) -> El {
    let k = look.k;
    let manual = s.settings.tuning(profile).manual;
    let [least, most] = s.fan_range();
    let slider = |i: usize, name: &'static str| {
        let slider = Slider::new(format!("speed-{i}"), manual[i].into())
            .range(f32::from(least)..=f32::from(most))
            .step(100.0)
            .keyboard_step(100.0)
            .label(name)
            .hide_label()
            .value_text(format!("{} rpm", manual[i]))
            .fill()
            .disabled(!can(s, s.status.caps.fans))
            .on_change(move |s: &mut App, rpm, done| {
                s.edit(|settings| settings.tuning_mut(profile).manual[i] = rpm.round() as u16);
                if done {
                    s.commit();
                }
            })
            .build(k);
        row()
            .key(name)
            .w_full()
            .h(36.0)
            .gap(16.0)
            .center_y()
            .child(text(name).font(CARD_TITLE).color(k.c.text_base).w(108.0))
            .child(col().grow(1.0).child(slider))
            .child(text(format!("{} rpm", manual[i])).font(NUMBER_MEDIUM).color(k.c.text_base).w(68.0).align(Align::End))
    };
    let from = s.prefs.degrees.show(HEAT_FLOOR.0.into());
    let about = format!("From {from} on the fans run at {} rpm or more, whatever is set here.", floor(s));
    card(k)
        .key("speeds")
        .w_full()
        .px(20.0)
        .py(16.0)
        .gap(8.0)
        .child(slider(0, "Processor fan"))
        .child(slider(1, "Graphics fan"))
        .child(about_text(k, &about).mt(4.0))
}
