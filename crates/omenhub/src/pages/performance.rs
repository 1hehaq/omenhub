//! How much power the chips may use.

use omen_core::{GpuBoost, Profile};
use rune::{Align, El, col, row, text};
use rune_kit::{SegmentedControl, Slider, Switch};

use super::{PROFILES, can, choose, columns, has, has_profiles, history, profile_name};
use crate::app::App;
use crate::theme::{Look, NUMBER_MEDIUM};
use crate::ui::chart::ChartId;
use crate::ui::{Choice, card, card_head, list, section, setting};

fn about(profile: Profile) -> &'static str {
    match profile {
        Profile::Eco => "Quiet and cool, with lower limits for both chips.",
        Profile::Balanced => "The middle way, for everyday use.",
        Profile::Performance => "The highest limits for both chips, with fans to match.",
    }
}

pub fn view(s: &App, look: &'static Look, width: f32, parts: &mut Vec<El>) {
    let k = look.k;
    let profile = s.profile();
    let modes = PROFILES.map(|(p, name, glyph)| {
        let choice = Choice {
            key: name,
            glyph,
            title: name,
            about: about(p),
            chosen: s.status.profile == Some(p),
            enabled: can(s, s.status.caps.profile),
            ink: if p == Profile::Performance { look.omen } else { k.c.icon_base },
        };
        choice.build(k, move |s| choose(s, p))
    });
    let modes = columns("modes", if width < 600.0 { 1 } else { 3 }, modes.into());
    if has_profiles(s) {
        parts.push(modes.role("radiogroup").label("Performance profile").focus_group());
    }
    if has(s, |c| c.cpu_limit || c.gpu_boost) {
        let title = if has_profiles(s) { format!("Power limits in {}", profile_name(profile)) } else { "Power limits".to_owned() };
        parts.push(section(k, &title, None, limits(s, look, profile)));
    }

    let clocks = text("GHz").font(k.ty.small).color(k.c.text_faint);
    let cores = card(k).key("cores").w_full().px(18.0).pt(16.0).pb(14.0).gap(14.0);
    parts.push(cores.child(card_head(k, None, "Processor cores", Some(clocks))).child(s.cores.view(look)));

    parts.push(history(s, look, width, &[ChartId::Load, ChartId::Power]));
}

fn limits(s: &App, look: &Look, profile: Profile) -> El {
    let mut rows = if has(s, |c| c.cpu_limit) { processor(s, look, profile) } else { Vec::new() };
    if has(s, |c| c.gpu_boost) {
        rows.push(boost(s, look, profile));
    }
    list(look.k, "limits", rows)
}

fn processor(s: &App, look: &Look, profile: Profile) -> Vec<El> {
    let k = look.k;
    let tuning = s.settings.tuning(profile);
    let able = can(s, s.status.caps.cpu_limit);
    let [least, most] = s.cpu_range();

    let limited = Switch::new(tuning.cpu_limit.is_some())
        .key("limited")
        .label("Set the processor's limit")
        .hide_label()
        .disabled(!able)
        .on_toggle(move |s: &mut App| {
            s.change(|settings| {
                let limit = &mut settings.tuning_mut(profile).cpu_limit;
                *limit = if limit.is_some() { None } else { Some(least.midpoint(most)) };
            });
        })
        .build(k);
    let about = match tuning.cpu_limit {
        None => "The laptop's firmware decides how much the processor may draw.",
        Some(_) => "What the processor may draw for as long as it likes. More heat and noise, and higher clocks.",
    };
    let mut rows = vec![setting(k, "limit", "Set the processor's limit", about, limited)];
    if let Some(watts) = tuning.cpu_limit {
        let slider = Slider::new("cpu-limit", watts.into())
            .range(f32::from(least)..=f32::from(most))
            .step(1.0)
            .keyboard_step(1.0)
            .label("Processor limit")
            .hide_label()
            .value_text(format!("{watts} watts"))
            .fill()
            .disabled(!able)
            .on_change(move |s: &mut App, watts, done| {
                s.edit(|settings| settings.tuning_mut(profile).cpu_limit = Some(watts.round() as u8));
                if done {
                    s.commit();
                }
            })
            .build(k);
        rows.push(
            row()
                .key("cpu-limit-row")
                .w_full()
                .h(52.0)
                .gap(16.0)
                .center_y()
                .child(text(format!("{least} W")).font(k.ty.small).color(k.c.text_faint))
                .child(col().grow(1.0).child(slider))
                .child(text(format!("{most} W")).font(k.ty.small).color(k.c.text_faint))
                .child(text(format!("{watts} W")).font(NUMBER_MEDIUM).color(k.c.text_base).w(44.0).align(Align::End)),
        );
    }
    rows
}

fn boost(s: &App, look: &Look, profile: Profile) -> El {
    let k = look.k;
    let boost = s.settings.tuning(profile).gpu_boost;
    let able = can(s, s.status.caps.gpu_boost);
    let boosts = [
        (GpuBoost::Profile, "Automatic"),
        (GpuBoost::Base, "Off"),
        (GpuBoost::Dynamic, "Dynamic"),
        (GpuBoost::Max, "Maximum"),
    ];
    let about = match boost {
        GpuBoost::Profile if has_profiles(s) => "As much as the performance profile allows.",
        GpuBoost::Profile => "The laptop's firmware decides.",
        GpuBoost::Base => "No more than base power, whatever the profile.",
        GpuBoost::Dynamic => "It gets what the processor leaves over.",
        GpuBoost::Max => "A raised limit, and what the processor leaves over.",
    };
    let control = SegmentedControl::new(&boosts.map(|b| b.1), boosts.iter().position(|b| b.0 == boost))
        .key("boost")
        .label("Extra power for the graphics chip")
        .fit()
        .aria_disabled(!able)
        .on_pick(move |s: &mut App, i, _| {
            if can(s, s.status.caps.gpu_boost) {
                s.change(|settings| settings.tuning_mut(profile).gpu_boost = boosts[i].0);
            }
        })
        .build(k);
    setting(k, "boost", "Extra power for the graphics chip", about, control)
}
