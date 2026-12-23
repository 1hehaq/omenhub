//! How omenhub looks, what it is allowed to touch, and what it is.

use omen_core::Caps;
use rune::{El, col, icon, row, text};
use rune_kit::{ControlSize, CopyButton, Link, SegmentedControl, Switch};
use rune_theme_opencode::icons as ic;

use super::{Question, copy_button, fact, start_service};
use crate::app::{App, Ask, Service};
use crate::desktop::{self, Init};
use crate::icons;
use crate::link::Absence;
use crate::now::Degrees;
use crate::prefs::Appearance;
use crate::theme::{CARD_TITLE, Look, NUMBER_MEDIUM};
use crate::ui::{about_text, card, list, section, setting};

pub fn view(s: &App, look: &Look, parts: &mut Vec<El>, overlays: &mut Vec<El>) {
    let k = look.k;
    parts.push(section(k, "Appearance", None, appearance(s, look)));
    parts.push(section(k, "Desktop", None, desktop(s, look)));
    parts.push(section(k, "Service", None, service(s, look)));
    parts.push(section(k, "About", None, about(s, look)));

    let words = format!(
        "Nobody has reported yet how these work on board {}: {}. The laptop's firmware goes on protecting it from heat. \
         If anything behaves oddly, switch this off again, and the firmware takes everything back at once.",
        s.machine.board,
        s.status.untested.names().join(", "),
    );
    let open = s.asking == Some(Ask::Untested);
    let question = Question { key: "untried", open, title: "Use untried controls?", words: &words, yes: "Use them" };
    question.build(k, overlays, |s| s.change(|settings| settings.untested = true));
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

fn desktop(s: &App, look: &Look) -> El {
    let k = look.k;
    let title = "OMEN key opens omenhub";
    let about = if s.service != Service::Here {
        "Needs the omenhub service, which listens to the key."
    } else if s.status.caps.key {
        "A small helper waits for it. Your desktop starts the helper at every login."
    } else {
        "This laptop does not report an OMEN key."
    };
    let switch = Switch::new(s.has_key)
        .key("omen-key")
        .label(title)
        .hide_label()
        .disabled(s.busy || !s.has_key && !s.status.caps.key)
        .on_toggle(|s: &mut App| s.set_key(!s.has_key))
        .build(k);
    list(k, "desktop", [setting(k, "omen-key", title, about, switch)])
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
        Service::Absent(Absence::Stopped) => row().gap(12.0).center_y().child(state(false, "Stopped")).children(start_service(s, look)),
    };
    let module = match (s.service, s.status.module) {
        (Service::Here, true) => state(true, "Loaded"),
        (Service::Here, false) => state(false, "Not loaded"),
        _ => text("Unknown").font(NUMBER_MEDIUM).color(k.c.text_muted),
    };
    let untried = s.status.untested.names().join(", ");
    let (known, board) = match (s.service, s.status.module, untried.is_empty()) {
        (Service::Here, true, true) => (Some(true), "Everything that omenhub offers here works on this model.".to_owned()),
        (Service::Here, true, false) => (Some(false), format!("Not tried on this model yet: {untried}.")),
        _ => (None, "What omenhub can do on this model shows once the service and its kernel module run.".to_owned()),
    };
    let name = if s.machine.board.is_empty() { "Unknown" } else { &s.machine.board };
    let sign = match known {
        Some(good) => state(good, name),
        None => text(name).font(NUMBER_MEDIUM).color(k.c.text_muted),
    };
    let at_boot = Switch::new(s.at_boot)
        .key("at-boot")
        .label("Start with the laptop")
        .hide_label()
        .disabled(s.init != Some(Init::Systemd) || s.busy)
        .on_toggle(|s: &mut App| {
            let verb = if s.at_boot { "disable" } else { "enable" };
            // Without the reload it asks for the password once, not twice.
            s.run(move || desktop::command("systemctl", &["--no-reload", verb, desktop::SERVICE]));
        })
        .build(k);
    let mut about_boot = "While this is off, any restart gives you the laptop as it was without omenhub.".to_owned();
    if let Some([_, command]) = s.init.and_then(Init::by_hand)
        && !s.at_boot
    {
        about_boot += &format!(" To switch it on: {command}");
    }
    let mut rows = vec![
        setting(k, "running", "omenhub service", "Drives the fans, the light and the limits, also while this window is closed.", running),
        setting(k, "at-boot", "Start with the laptop", &about_boot, at_boot),
        setting(k, "module", "Kernel module", "Talks to the laptop's firmware. Without it only the profile and the graphics switch can be set.", module),
        setting(k, "board", "Mainboard", &board, sign),
    ];
    if s.settings.untested || s.status.untested != Caps::default() {
        rows.push(untested(s, look));
    }
    list(k, "service", rows)
}

/// Whether what nobody has tried on this model is used all the same.
fn untested(s: &App, look: &Look) -> El {
    let on = s.settings.untested;
    let about = if on {
        "If anything behaves oddly, switch this off. The laptop's firmware then takes everything back at once."
    } else {
        "They work on other OMEN and Victus laptops. On this model nobody has checked them."
    };
    let switch = Switch::new(on)
        .key("untested")
        .label("Use untried controls")
        .hide_label()
        .disabled(s.service != Service::Here)
        .on_toggle(|s: &mut App| {
            if s.settings.untested {
                s.change(|settings| settings.untested = false);
            } else {
                s.asking = Some(Ask::Untested);
            }
        })
        .build(look.k);
    setting(look.k, "untested", "Use untried controls", about, switch)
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
                .child(about_text(k, "The control panel for HP OMEN and Victus laptops on Linux, by haq (@1hehaq). MIT licence.")),
        )
        .child(copy_button(s, "details", CopyButton::lazy(|s: &mut App| Some(details(s)))).label("Copy details").show_label(true).build(k));
    let facts = col()
        .key("facts")
        .w_full()
        .gap(10.0)
        .child(fact(look, "Laptop", value(&m.product), ""))
        .child(fact(look, "BIOS", value(&format!("{}, {}", m.bios, m.bios_date)), ""))
        .child(fact(look, "Processor", value(&m.cpu), ""))
        .child(fact(look, "Graphics", value(m.gpu.as_deref().unwrap_or("None")), ""))
        .child(fact(look, "System", value(&format!("{}, Linux {}", m.os, m.kernel)), ""));
    let project = env!("CARGO_PKG_REPOSITORY");
    let link = |words: &str, to: String| Link::new(words).control_size(ControlSize::Small).href(to).build(k).key(words.to_owned());
    let links = row()
        .key("links")
        .gap(18.0)
        .child(link("Project page", project.to_owned()))
        .child(link("Report a problem", format!("{project}/issues")));
    let mark = "OMEN and the OMEN logo are trademarks of HP. omenhub is not made or endorsed by HP. \
                Built with Rune, in the design language of OpenCode Desktop.";
    card(k).key("about").w_full().px(20.0).py(20.0).gap(18.0).child(head).child(facts).child(about_text(k, mark)).child(links)
}

/// For a bug report. Nothing in it names the person or the single machine.
fn details(s: &App) -> String {
    let m = &s.machine;
    let named = |caps: Caps| if caps == Caps::default() { "none".to_owned() } else { caps.names().join(", ") };
    format!(
        "omenhub {}\nservice {}\nmodule {}\ncontrols {}\nnot tried {}{}\nfans {}\nlaptop {}\nboard {}, BIOS {} ({})\nCPU {}, GPU {}\n{}, Linux {}",
        env!("CARGO_PKG_VERSION"),
        if s.service == Service::Here { s.status.version.as_str() } else { "absent" },
        if s.status.module { "loaded" } else { "not loaded" },
        named(s.status.caps),
        named(s.status.untested),
        if s.settings.untested { " (used all the same)" } else { "" },
        s.status.fan_range.map_or("unknown".to_owned(), |[least, most]| format!("{least} to {most} rpm")),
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
