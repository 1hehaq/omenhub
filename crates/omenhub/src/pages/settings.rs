//! How omenhub looks, what it is allowed to touch, and what it is.

use rune::{El, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, SegmentedControl, Switch};
use rune_theme_opencode::icons as ic;

use super::{fact, start_service};
use crate::app::{App, Service};
use crate::desktop::{self, Hook};
use crate::icons;
use crate::link::Absence;
use crate::now::Degrees;
use crate::prefs::Appearance;
use crate::theme::{CARD_TITLE, Look, NUMBER_MEDIUM};
use crate::ui::{about_text, card, list, section, setting};

pub fn view(s: &App, look: &Look, parts: &mut Vec<El>) {
    let k = look.k;
    parts.push(section(k, "Appearance", None, appearance(s, look)));
    parts.push(section(k, "Desktop", None, hooks(s, look)));
    parts.push(section(k, "Service", None, service(s, look)));
    parts.push(section(k, "About", None, about(s, look)));
}

fn appearance(s: &App, look: &Look) -> El {
    let k = look.k;
    let looks = [(Appearance::System, "System"), (Appearance::Light, "Light"), (Appearance::Dark, "Dark")];
    let theme = SegmentedControl::new(&looks.map(|l| l.1), looks.iter().position(|l| l.0 == s.prefs.appearance))
        .key("appearance")
        .label("Colour scheme")
        .fit()
        .on_pick(move |s: &mut App, i, _| s.change_prefs(|p| p.appearance = looks[i].0))
        .build(k);
    let units = [(Degrees::Celsius, "°C"), (Degrees::Fahrenheit, "°F")];
    let degrees = SegmentedControl::new(&units.map(|u| u.1), units.iter().position(|u| u.0 == s.prefs.degrees))
        .key("degrees")
        .label("Temperatures")
        .fit()
        .on_pick(move |s: &mut App, i, _| s.change_prefs(|p| p.degrees = units[i].0))
        .build(k);
    list(k, "appearance", [
        setting(k, "theme", "Colour scheme", "System follows the desktop.", theme),
        setting(k, "units", "Temperatures", "", degrees),
    ])
}

fn hooks(s: &App, look: &Look) -> El {
    let k = look.k;
    let hook = |hook: Hook, title: &str, about: &str, elsewhere: &str| {
        let state = s.hooks[hook as usize];
        let switch = Switch::new(state == Some(true))
            .key(title.to_owned())
            .label(title)
            .hide_label()
            .disabled(state.is_none())
            .on_toggle(move |s: &mut App| {
                let on = s.hooks[hook as usize] != Some(true);
                if let Err(why) = desktop::set(hook, on) {
                    s.trouble = Some(why);
                }
                s.hooks = desktop::hooks();
            })
            .build(k);
        setting(k, title, title, if state.is_none() { elsewhere } else { about }, switch)
    };
    list(k, "hooks", [
        hook(
            Hook::OmenKey,
            "OMEN key opens omenhub",
            "Adds one line to your Hyprland key bindings. Switching this off removes it.",
            "Needs Omarchy. Elsewhere, bind XF86Launch2 to the command omenhub.",
        ),
        hook(
            Hook::Theme,
            "Keyboard follows the desktop theme",
            "Colours the keyboard whenever you change the Omarchy theme. Switching this off removes the hook.",
            "Needs Omarchy.",
        ),
    ])
}

fn service(s: &App, look: &Look) -> El {
    let k = look.k;
    let state = |good: bool, words: &str| {
        let (glyph, ink) = if good { (&ic::CIRCLE_CHECK, k.c.success.fg) } else { (&ic::WARNING, k.c.warning.fg) };
        row()
            .gap(6.0)
            .center_y()
            .child(icon(glyph, 16.0).color(ink))
            .child(text(words).font(NUMBER_MEDIUM).color(k.c.text_base))
    };
    let running = match s.service {
        Service::Here => state(true, &format!("Running, {}", s.status.version)),
        Service::Calling => text("Looking for it").font(NUMBER_MEDIUM).color(k.c.text_muted),
        Service::Absent(Absence::Missing) => state(false, "Not installed"),
        Service::Absent(Absence::Forbidden) => state(false, "Not for this account"),
        Service::Absent(Absence::Stopped) => row().gap(12.0).center_y().child(state(false, "Stopped")).child(start_service(s, look)),
    };
    let module = match (s.service, s.status.module) {
        (Service::Here, true) => state(true, "Loaded"),
        (Service::Here, false) => state(false, "Not loaded"),
        _ => text("Unknown").font(NUMBER_MEDIUM).color(k.c.text_muted),
    };
    let board = if s.machine.is_supported() {
        state(true, &s.machine.board)
    } else {
        state(false, &format!("{} is not supported", s.machine.board))
    };
    let at_boot = Switch::new(s.at_boot == Some(true))
        .key("at-boot")
        .label("Start with the laptop")
        .hide_label()
        .disabled(s.at_boot.is_none() || s.busy)
        .on_toggle(|s: &mut App| {
            let verb = if s.at_boot == Some(true) { "disable" } else { "enable" };
            // Without the reload it asks for the password once, not twice.
            s.run(move || desktop::command("systemctl", &["--no-reload", verb, desktop::SERVICE]));
        })
        .build(k);
    list(k, "service", [
        setting(k, "running", "omenhub service", "Drives the fans, the light and the limits, also while this window is closed.", running),
        setting(k, "at-boot", "Start with the laptop", "While this is off, any restart gives you the laptop as it was without omenhub.", at_boot),
        setting(k, "module", "Kernel module", "Talks to the laptop's firmware. Without it only the profile and the graphics switch can be set.", module),
        setting(k, "board", "Mainboard", "Fans and power are only touched on boards omenhub knows.", board),
    ])
}

fn about(s: &App, look: &Look) -> El {
    let k = look.k;
    let m = &s.machine;
    let value = |words: &str| text(words).font(NUMBER_MEDIUM).truncate();
    let head = row()
        .key("head")
        .w_full()
        .gap(14.0)
        .center_y()
        .child(icon(&icons::OMEN, 40.0))
        .child(
            col()
                .grow(1.0)
                .gap(3.0)
                .child(text(format!("omenhub {}", env!("CARGO_PKG_VERSION"))).font(CARD_TITLE).color(k.c.text_base))
                .child(about_text(k, "A control panel for the HP OMEN 16 on Linux. Free software under the MIT licence.")),
        )
        .child(
            Button::new("Copy details")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut App, tx: &mut rune::Tx| {
                    tx.copy(details(s));
                    tx.announce("Copied", rune::LiveRegion::Polite);
                })
                .build(k),
        );
    let facts = col()
        .key("facts")
        .w_full()
        .gap(10.0)
        .child(fact(look, "Laptop", value(&m.product), ""))
        .child(fact(look, "BIOS", value(&format!("{}, {}", m.bios, m.bios_date)), ""))
        .child(fact(look, "Processor", value(&m.cpu), ""))
        .child(fact(look, "Graphics", value(m.gpu.as_deref().unwrap_or("None")), ""))
        .child(fact(look, "System", value(&format!("{}, Linux {}", m.os, m.kernel)), ""));
    let mark = "OMEN and the OMEN logo are trademarks of HP. omenhub is not made or endorsed by HP. \
                Built with Rune, in the design language of OpenCode Desktop.";
    card(k).key("about").w_full().px(20.0).py(20.0).gap(18.0).child(head).child(facts).child(about_text(k, mark))
}

/// For a bug report. Nothing in it names the person or the single machine.
fn details(s: &App) -> String {
    let m = &s.machine;
    format!(
        "omenhub {}\nservice {}\nmodule {}\nlaptop {}\nboard {}, BIOS {} ({})\nCPU {}, GPU {}\n{}, Linux {}",
        env!("CARGO_PKG_VERSION"),
        if s.service == Service::Here { s.status.version.as_str() } else { "absent" },
        if s.status.module { "loaded" } else { "not loaded" },
        m.product,
        m.board,
        m.bios,
        m.bios_date,
        m.cpu,
        m.gpu.as_deref().unwrap_or("none"),
        m.os,
        m.kernel,
    )
}
