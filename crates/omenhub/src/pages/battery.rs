//! The battery: how it is, how full it may get, and what changes with the charger.

use omen_core::{CHARGE_LIMIT, Profile};
use omen_hw::Charge;
use rune::{Align, El, col, row, text};
use rune_kit::{Slider, Switch};

use super::overview::{FACE, RING, figure};
use super::{PROFILES, can, fact, has, has_profiles, history, menu, metered, numbered, profile_name, worded};
use crate::app::App;
use crate::icons;
use crate::now::{Level, UNKNOWN, Value};
use crate::theme::{Heat, Look, NUMBER_MEDIUM};
use crate::ui::chart::ChartId;
use crate::ui::gauge::ring;
use crate::ui::{card, card_head, list, section, setting};

pub fn view(s: &App, look: &'static Look, width: f32, parts: &mut Vec<El>, overlays: &mut Vec<El>) {
    let k = look.k;
    parts.push(now(s, look));
    if has(s, |c| c.charge) {
        parts.push(section(k, "Charging", None, charging(s, look)));
    }
    if has_profiles(s) {
        parts.push(section(k, "Profile by power source", None, automation(s, look, overlays)));
    }
    parts.push(history(s, look, width, &[ChartId::Battery]));
}

/// What the battery is doing, in a word or two.
pub fn state(s: &App) -> &'static str {
    match s.now.sample.battery.unwrap_or_default().charge {
        Charge::Charging => "Charging",
        Charge::Discharging => "On battery",
        Charge::Full => "Full",
        Charge::Idle if s.status.charge_held == Some(true) => "Held at limit",
        Charge::Idle => "Plugged in",
        Charge::Unknown => "Unknown",
    }
}

fn hours(hours: Option<f32>) -> String {
    let Some(minutes) = hours.map(|h| (h * 60.0).round() as u32) else { return UNKNOWN.to_owned() };
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02} min", minutes / 60, minutes % 60) }
}

fn now(s: &App, look: &Look) -> El {
    let k = look.k;
    let b = s.now.sample.battery.unwrap_or_default();
    let limit = s.settings.battery.limit.unwrap_or(100);
    let ink = if s.battery_is_low() { look.omen } else { k.c.icon_base };
    let heat = if s.battery_is_low() { Heat::Hot } else { Heat::Calm };
    let marks = [(f32::from(limit) / 100.0 - 0.006, f32::from(limit) / 100.0 + 0.006, k.c.icon_base)];
    let middle = figure(s, look, Value::BatteryPercent, heat, "%");
    let marks = if limit < 100 { &marks[..] } else { &[] };
    let face = row().h(FACE).items_start().child(ring(k, RING, s.readouts.arc(Level::Battery), ink, marks, middle));
    let left_name = if b.charge == Charge::Charging { "Until charged" } else { "Time left" };
    let wh = |v: Option<f32>| text(v.map_or(UNKNOWN.to_owned(), |v| format!("{v:.1}"))).font(NUMBER_MEDIUM);
    let left = col()
        .key("left")
        .grow(1.0)
        .w(0.0)
        .gap(10.0)
        .child(worded(look, "State", state(s)))
        .child(worded(look, left_name, &hours(b.hours_left(limit))))
        .child(numbered(s, look, "Power", Value::BatteryWatts, "W"))
        .child(numbered(s, look, "Voltage", Value::BatteryVolts, "V"));
    let right = col()
        .key("right")
        .grow(1.0)
        .w(0.0)
        .gap(10.0)
        .child(metered(s, look, "Health", Value::BatteryHealth, "%", Level::BatteryHealth, k.c.icon_base))
        .child(fact(look, "Holds when full", wh(b.energy_full), "Wh"))
        .child(fact(look, "Held when new", wh(b.energy_design), "Wh"));
    let cycles = b.cycles.map(|c| text(format!("{c} cycles")).font(k.ty.small).color(k.c.text_muted));
    card(k)
        .key("now")
        .w_full()
        .px(20.0)
        .py(16.0)
        .gap(16.0)
        .child(card_head(k, Some(&icons::BATTERY), "Battery", cycles))
        .child(row().key("numbers").w_full().gap(32.0).center_y().child(face).child(left).child(right))
}

fn charging(s: &App, look: &Look) -> El {
    let k = look.k;
    let limit = s.settings.battery.limit;
    let able = can(s, s.status.caps.charge);
    let switch = Switch::new(limit.is_some())
        .key("limited")
        .label("Stop charging early")
        .hide_label()
        .disabled(!able)
        .on_toggle(|s: &mut App| {
            s.change(|settings| settings.battery.limit = if settings.battery.limit.is_some() { None } else { Some(80) });
        })
        .build(k);
    let about = match limit {
        None => "A battery that is always full ages faster. Stopping at 80 % keeps it healthy for longer.",
        Some(_) => "The laptop runs on the charger from there on and leaves the battery alone.",
    };
    let mut rows = vec![setting(k, "limit", "Stop charging early", about, switch)];
    if let Some(percent) = limit {
        let (least, most) = (*CHARGE_LIMIT.start(), *CHARGE_LIMIT.end());
        let slider = Slider::new("charge-limit", percent.into())
            .range(f32::from(least)..=f32::from(most))
            .step(5.0)
            .keyboard_step(5.0)
            .label("Charge limit")
            .hide_label()
            .value_text(format!("{percent} percent"))
            .fill()
            .disabled(!able)
            .on_change(|s: &mut App, v, done| {
                s.edit(|settings| settings.battery.limit = Some(v.round() as u8));
                if done {
                    s.commit();
                }
            })
            .build(k);
        rows.push(
            row()
                .key("charge-limit-row")
                .w_full()
                .h(52.0)
                .gap(16.0)
                .center_y()
                .child(text(format!("{least} %")).font(k.ty.small).color(k.c.text_faint))
                .child(col().grow(1.0).child(slider))
                .child(text(format!("{most} %")).font(k.ty.small).color(k.c.text_faint))
                .child(text(format!("{percent} %")).font(NUMBER_MEDIUM).color(k.c.text_base).w(44.0).align(Align::End)),
        );
    }
    list(k, "charging", rows)
}

fn automation(s: &App, look: &Look, overlays: &mut Vec<El>) -> El {
    const LEAVE: &str = "Leave as it is";
    let k = look.k;
    let options = [LEAVE, "Eco", "Balanced", "Performance"];
    let able = can(s, s.status.caps.profile);
    let mut choice = |key: &str, name: &str, now: Option<Profile>, set: fn(&mut App, Option<Profile>)| {
        menu(s, key, &options)
            .label(name)
            .current(Some(now.map_or(LEAVE, profile_name)))
            .disabled(!able)
            .on_choose(move |s: &mut App, picked: &str, _| {
                set(s, PROFILES.iter().find(|p| p.1 == picked).map(|p| p.0));
            })
            .build(k, overlays)
    };
    let auto = s.settings.automation;
    let plugged = choice("on-ac", "Profile on the charger", auto.on_ac, |s, p| s.change(|x| x.automation.on_ac = p));
    let unplugged = choice("on-battery", "Profile on battery", auto.on_battery, |s, p| s.change(|x| x.automation.on_battery = p));
    list(k, "automation", [
        setting(k, "plugged", "On the charger", "The profile to change to when the charger is plugged in.", plugged),
        setting(k, "unplugged", "On battery", "The profile to change to when it is pulled out.", unplugged),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_told_in_hours_and_minutes() {
        assert_eq!([None, Some(0.42), Some(1.0), Some(3.27)].map(hours), ["–", "25 min", "1 h 00 min", "3 h 16 min"]);
    }
}
