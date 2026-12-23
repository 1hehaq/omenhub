//! How much power the chips may use.

use omen_core::{CPU_LIMIT_WATTS, GpuBoost, Profile};
use rune::{Align, El, col, row, text};
use rune_kit::{SegmentedControl, Slider, Switch};

use super::{PROFILES, can, choose, columns, history, profile_name};
use crate::app::App;
use crate::theme::{Look, NUMBER_MEDIUM};
use crate::ui::chart::ChartId;
use crate::ui::{Choice, card, card_head, list, section, setting};

fn about(profile: Profile) -> &'static str {
    match profile {
        Profile::Eco => "Quiet and cool. The graphics chip stays at its base power.",
        Profile::Balanced => "Power the processor does not need goes to the graphics chip.",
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
    parts.push(modes.role("radiogroup").label("Performance profile").focus_group());

    let title = format!("Power limits in {}", profile_name(profile));
    parts.push(section(k, &title, None, limits(s, look, profile)));

    let clocks = text("GHz").font(k.ty.small).color(k.c.text_faint);
    let cores = card(k).key("cores").w_full().px(18.0).pt(16.0).pb(14.0).gap(14.0);
    parts.push(cores.child(card_head(k, None, "Processor cores", Some(clocks))).child(s.cores.view(look)));

    parts.push(history(s, look, width, &[ChartId::Load, ChartId::Power]));
}

fn limits(s: &App, look: &Look, profile: Profile) -> El {
    let k = look.k;
    let tuning = s.settings.tuning(profile);
    let caps = s.status.caps;
    let (least, most) = (*CPU_LIMIT_WATTS.start(), *CPU_LIMIT_WATTS.end());

    let limited = Switch::new(tuning.cpu_limit.is_some())
        .key("limited")
        .label("Set the processor's limit")
        .hide_label()
        .disabled(!can(s, caps.cpu_limit))
        .on_toggle(move |s: &mut App| {
            s.change(|settings| {
                let limit = &mut settings.tuning_mut(profile).cpu_limit;
                *limit = if limit.is_some() { None } else { Some(45) };
            });
        })
        .build(k);
    let about = match tuning.cpu_limit {
        None => "The laptop's firmware decides how much the processor may draw, about 45 W.",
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
            .disabled(!can(s, caps.cpu_limit))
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

    let boosts = [
        (GpuBoost::Profile, "Automatic"),
        (GpuBoost::Base, "Off"),
        (GpuBoost::Dynamic, "Dynamic"),
        (GpuBoost::Max, "Maximum"),
    ];
    let about = match tuning.gpu_boost {
        GpuBoost::Profile => match profile {
            Profile::Eco => "As the profile sets it: no more than base power.",
            Profile::Balanced => "As the profile sets it: it gets what the processor leaves over.",
            Profile::Performance => "As the profile sets it: a raised limit, and what the processor leaves over.",
        },
        GpuBoost::Base => "No more than base power, whatever the profile.",
        GpuBoost::Dynamic => "It gets what the processor leaves over.",
        GpuBoost::Max => "A raised limit, and what the processor leaves over.",
    };
    let boost = SegmentedControl::new(&boosts.map(|b| b.1), boosts.iter().position(|b| b.0 == tuning.gpu_boost))
        .key("boost")
        .label("Extra power for the graphics chip")
        .fit()
        .aria_disabled(!can(s, caps.gpu_boost))
        .on_pick(move |s: &mut App, i, _| {
            if can(s, s.status.caps.gpu_boost) {
                s.change(|settings| settings.tuning_mut(profile).gpu_boost = boosts[i].0);
            }
        })
        .build(k);
    rows.push(setting(k, "boost", "Extra power for the graphics chip", about, boost));
    list(k, "limits", rows)
}
