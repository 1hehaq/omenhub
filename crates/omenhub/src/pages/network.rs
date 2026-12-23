//! What the laptop is connected to, how well, and who uses it.

use std::net::IpAddr;

use omen_hw::{Adapter, Contact, Delay, Medium, Network, Rates, Wifi};
use rune::{El, Icon, col, icon, row, text};
use rune_kit::{CopyButton, SegmentedControl};

use super::overview::{FACE, RING, figure};
use super::{can, columns, copy_button, fact, history};
use crate::app::App;
use crate::icons;
use crate::now::{Level, Link, UNKNOWN, Value};
use crate::theme::{Heat, Look, NUMBER, NUMBER_MEDIUM};
use crate::ui::chart::{ChartId, brief};
use crate::ui::flows::Flow;
use crate::ui::gauge::ring;
use crate::ui::{about_text, card, card_head, list, section, setting};

/// The width from which the programs and the longest address have room side by side.
const TWO_FROM: f32 = 880.0;

pub fn view(s: &App, look: &'static Look, width: f32, parts: &mut Vec<El>) {
    // It takes a moment until somebody has looked.
    let Some(network) = &s.network else { return };
    let k = look.k;
    parts.push(match network.connected() {
        Some(adapter) => connection(s, look, network, adapter),
        None => offline(s, look, network),
    });
    parts.push(history(s, look, width, &[ChartId::Speed, ChartId::Delay]));
    if let Some(adapter) = network.connected() {
        let across = if width < TWO_FROM { 1 } else { 2 };
        parts.push(columns("details", across, vec![programs(s, look), addresses(s, look, network, adapter)]));
    }
    if let Some(saving) = network.adapters.iter().filter(|a| a.contact != Contact::Off).find_map(|a| a.saving) {
        parts.push(section(k, "Wi-Fi", None, list(k, "wifi", [power_saving(s, look, saving)])));
    }
    let (title, first) = if network.connected().is_some() { ("Other adapters", 1) } else { ("Adapters", 0) };
    let others: Vec<El> = network.adapters.iter().skip(first).map(|a| other(look, a)).collect();
    if !others.is_empty() {
        parts.push(section(k, title, None, list(k, "others", others)));
    }
}

/// What the ring of the page is about.
pub fn link(network: &Network) -> Option<Link> {
    let adapter = network.connected()?;
    match &adapter.wifi {
        Some(wifi) => wifi.strength().map(Link::Air),
        None => adapter.speed.map(Link::Cable),
    }
}

/// The programs that are named. The others are added up.
const NAMED: usize = 6;

/// Who moves how much, the busiest first and what is left at the end. Nothing before that is known.
pub fn flows(network: &Network) -> Vec<Flow> {
    let Some(rest) = network.rest else { return Vec::new() };
    let named = network.programs.iter().take(NAMED);
    let mut flows: Vec<Flow> = named.map(|p| (p.name.clone(), p.rates)).collect();
    let rest = network.programs.iter().skip(NAMED).fold(rest, |sum, p| Rates {
        input: sum.input + p.rates.input,
        output: sum.output + p.rates.output,
    });
    flows.push(("Everything else".to_owned(), rest));
    flows
}

fn glyph(medium: Medium) -> &'static Icon {
    match medium {
        Medium::Cable => &icons::CABLE,
        Medium::Wifi => &icons::WIFI,
        Medium::Mobile => &icons::MOBILE,
    }
}

fn value(words: impl Into<String>) -> El {
    text(words.into()).font(NUMBER_MEDIUM)
}

/// A name and its number, or a dash for one that is not known.
fn told(look: &Look, name: &str, number: Option<String>, unit: &str) -> El {
    let unit = if number.is_some() { unit } else { "" };
    fact(look, name, value(number.unwrap_or_else(|| UNKNOWN.to_owned())), unit)
}

/// The name on the box of an access point, which has a letter more for the newest band.
fn standard(wifi: &Wifi) -> String {
    match (wifi.generation, wifi.band()) {
        (Some(6), Some("6")) => "Wi-Fi 6E".to_owned(),
        (Some(generation), _) => format!("Wi-Fi {generation}"),
        (None, _) => UNKNOWN.to_owned(),
    }
}

/// What a connection could carry, from Mbit/s.
fn speed(look: &Look, name: &str, mbits: Option<f32>) -> El {
    match mbits {
        Some(m) if m >= 1000.0 => told(look, name, Some(brief(m / 1000.0).trim_end_matches(".0").to_owned()), "Gbit/s"),
        m => told(look, name, m.map(brief), "Mbit/s"),
    }
}

/// How much that is altogether.
fn amount(bytes: u64) -> (String, &'static str) {
    let (value, unit) = match bytes as f32 {
        b if b < 1e6 => (b / 1e3, "kB"),
        b if b < 1e9 => (b / 1e6, "MB"),
        b if b < 1e12 => (b / 1e9, "GB"),
        b => (b / 1e12, "TB"),
    };
    (if value < 99.95 { format!("{value:.1}") } else { format!("{value:.0}") }, unit)
}

/// The adapter in use, and what it is connected to.
fn connection(s: &App, look: &Look, network: &Network, adapter: &Adapter) -> El {
    let k = look.k;
    let delay = match network.delay {
        Some(Delay::Ms(ms)) => fact(look, "Delay", value(brief(ms)), "ms"),
        Some(Delay::Lost) => fact(look, "Delay", value("No answer"), ""),
        None => told(look, "Delay", None, ""),
    };
    let so_far = [("Received so far", adapter.received), ("Sent so far", adapter.sent)].map(|(name, bytes)| {
        let (number, unit) = amount(bytes);
        fact(look, name, value(number), unit)
    });
    let (title, unit, left, mut right) = match (&adapter.wifi, adapter.medium) {
        (Some(wifi), _) => {
            let title = if wifi.network.is_empty() { "Hidden network" } else { &wifi.network };
            let left = vec![
                fact(look, "Standard", value(standard(wifi)), ""),
                told(look, "Band", wifi.band().map(str::to_owned), "GHz"),
                told(look, "Channel", wifi.channel().map(|c| c.to_string()), ""),
                told(look, "Width", wifi.width.map(|w| w.to_string()), "MHz"),
                told(look, "Signal", wifi.signal.map(|dbm| format!("−{}", dbm.unsigned_abs())), "dBm"),
            ];
            let right = vec![speed(look, "Receives up to", wifi.receives), speed(look, "Sends up to", wifi.sends), delay];
            (title, "% signal", left, right)
        }
        (None, medium) => {
            let title = match medium {
                Medium::Cable => "Cable",
                Medium::Wifi => "Wi-Fi",
                Medium::Mobile => "Mobile network",
            };
            (title, "% in use", vec![speed(look, "Carries up to", adapter.speed.map(|s| s as f32)), delay], vec![])
        }
    };
    right.extend(so_far);
    // A weak signal is as bad as a hot chip.
    let heat = match s.now.link {
        Some(Link::Air(strength)) => Heat::of(Some(1.0 - strength), 0.6, 0.8),
        _ => Heat::Calm,
    };
    let ink = if heat == Heat::Calm { k.c.icon_base } else { look.heat(heat) };
    let middle = match s.now.link {
        Some(_) => figure(s, look, Value::LinkPercent, heat, unit),
        None => resting(look, glyph(adapter.medium), "Connected"),
    };
    let tunnel = network.tunnel.as_ref().map(|name| {
        let words = text(format!("Through the VPN {name}")).font(k.ty.small).color(k.c.text_muted);
        row().key("tunnel").center_y().gap(6.0).child(icon(&icons::SHIELD, 16.0).color(k.c.icon_muted)).child(words)
    });
    let facts = |key: &'static str, facts: Vec<El>| col().key(key).grow(1.0).w(0.0).gap(10.0).children(facts);
    head(s, look, glyph(adapter.medium), title, tunnel, ink, middle, vec![facts("left", left), facts("right", right)])
}

#[allow(clippy::too_many_arguments)]
fn head(s: &App, look: &Look, glyph: &'static Icon, title: &str, end: Option<El>, ink: rune::Color, middle: El, beside: Vec<El>) -> El {
    let k = look.k;
    let face = row().h(FACE).items_start().child(ring(k, RING, s.readouts.arc(Level::Link), ink, &[], middle));
    card(k)
        .key("connection")
        .w_full()
        .px(20.0)
        .py(16.0)
        .gap(16.0)
        .child(card_head(k, Some(glyph), title, end))
        .child(row().key("numbers").w_full().gap(32.0).center_y().child(face).children(beside))
}

fn resting(look: &Look, glyph: &'static Icon, word: &str) -> El {
    let k = look.k;
    let sign = icon(glyph, 20.0).color(k.c.icon_muted);
    col().key("resting").items_center().gap(6.0).child(sign).child(text(word).font(NUMBER_MEDIUM).color(k.c.text_muted))
}

fn offline(s: &App, look: &Look, network: &Network) -> El {
    let k = look.k;
    let words = why_offline(network);
    let middle = resting(look, &icons::WIFI_OFF, "Offline");
    let words = col().key("why").grow(1.0).w(0.0).child(about_text(k, words));
    head(s, look, &icons::NETWORK, "Not connected", None, k.c.icon_base, middle, vec![words])
}

fn why_offline(network: &Network) -> &'static str {
    let wifi = network.adapters.iter().find(|a| a.medium == Medium::Wifi).map(|a| a.contact);
    match wifi {
        _ if network.adapters.is_empty() => "Linux has found no network adapter in this laptop.",
        Some(Contact::Off) => "Wi-Fi is switched off and no cable is plugged in. Your desktop's own menu switches it on again.",
        Some(_) => "No network has been joined and no cable is plugged in. Your desktop's own menu shows the networks around you.",
        None => "No cable is plugged in.",
    }
}

fn programs(s: &App, look: &Look) -> El {
    let k = look.k;
    let body = if s.flows.is_empty() { about_text(k, "Counting…") } else { s.flows.view(look) };
    let note = "Linux counts TCP connections for each program. Calls, games and many websites use UDP, which is in Everything else.";
    half(look, "programs", &icons::NETWORK, "Programs").child(body).child(about_text(k, note))
}

/// A card beside another.
fn half(look: &Look, key: &'static str, glyph: &'static Icon, title: &str) -> El {
    let k = look.k;
    card(k).key(key).grow(1.0).w(0.0).min_w(0.0).px(20.0).py(16.0).gap(14.0).child(card_head(k, Some(glyph), title, None))
}

/// More than these say nothing new.
const ADDRESSES: usize = 4;
const NAME_SERVERS: usize = 3;

fn addresses(s: &App, look: &Look, network: &Network, adapter: &Adapter) -> El {
    let k = look.k;
    let mut rows = Vec::new();
    let mut line = |key: String, name: &str, words: Option<String>| {
        let Some(words) = words else { return };
        let button = copy_button(s, &key, CopyButton::new(words.clone())).label(format!("Copy {name}")).build(k);
        rows.push(
            row()
                .key(key)
                .w_full()
                .h(24.0)
                .center_y()
                .child(text(name).font(NUMBER).color(k.c.text_muted).pr(8.0))
                .child(row().grow(1.0).shrink().min_w(0.0).justify_end().child(value(words).color(k.c.text_base).truncate()))
                .child(button.ml(6.0)),
        );
    };
    let ip = |a: &IpAddr| Some(a.to_string());
    for (i, address) in adapter.addresses.iter().take(ADDRESSES).enumerate() {
        line(format!("address-{i}"), if address.is_ipv4() { "IPv4 address" } else { "IPv6 address" }, ip(address));
    }
    line("router".into(), "Router", adapter.router.as_ref().and_then(ip));
    for (i, server) in network.name_servers.iter().take(NAME_SERVERS).enumerate() {
        line(format!("dns-{i}"), "DNS server", ip(server));
    }
    line("hardware".into(), "Hardware address", adapter.hardware.clone());
    line("model".into(), "Adapter", adapter.model.clone());
    line("driver".into(), "Driver", adapter.driver.clone());
    line("name".into(), "Name in Linux", Some(adapter.name.clone()));
    // The sign on a button stands 6 points inside it, and in line with what is written elsewhere.
    let card = half(look, "addresses", glyph(adapter.medium), "Addresses").pr(14.0);
    card.child(col().key("list").w_full().gap(4.0).children(rows))
}

/// Whether the adapter sleeps between packets. `now` is what it does at the moment.
fn power_saving(s: &App, look: &Look, now: bool) -> El {
    const CHOICES: [(Option<bool>, &str); 3] = [(None, "System"), (Some(true), "On"), (Some(false), "Off")];
    let chosen = s.settings.wifi_saving;
    let about = match (chosen, now) {
        (None, true) => "The system has switched it on. The adapter sleeps between packets, so answers take a little longer.",
        (None, false) => "The system has switched it off. The adapter stays awake, so answers come without a wait.",
        (Some(true), _) => "The adapter sleeps between packets. The battery lasts a little longer, and so do answers.",
        (Some(false), _) => "The adapter stays awake. Answers come sooner and more evenly, for a little more power.",
    };
    let control = SegmentedControl::new(&CHOICES.map(|c| c.1), CHOICES.iter().position(|c| c.0 == chosen))
        .key("saving")
        .label("Wi-Fi power saving")
        .fit()
        .aria_disabled(!can(s, true))
        .on_pick(|s: &mut App, i, _| {
            if can(s, true) {
                s.change(|settings| settings.wifi_saving = CHOICES[i].0);
            }
        })
        .build(look.k);
    setting(look.k, "saving", "Power saving", about, control)
}

/// An adapter that is not in use.
fn other(look: &Look, adapter: &Adapter) -> El {
    let k = look.k;
    let state = match (adapter.contact, adapter.medium) {
        (Contact::Connected, _) => "Connected",
        (Contact::Off, _) => "Switched off",
        (Contact::None, Medium::Cable) => "No cable",
        (Contact::None, _) => "Not connected",
    };
    let glyph = if (adapter.medium, adapter.contact) == (Medium::Wifi, Contact::Off) { &icons::WIFI_OFF } else { glyph(adapter.medium) };
    let state = row()
        .center_y()
        .gap(8.0)
        .child(icon(glyph, 16.0).color(k.c.icon_muted))
        .child(value(state).color(k.c.text_muted));
    let (title, about) = match &adapter.model {
        Some(model) => (model.as_str(), adapter.name.as_str()),
        None => (adapter.name.as_str(), ""),
    };
    setting(k, &adapter.name, title, about, state)
}

#[cfg(test)]
mod tests {
    use omen_hw::Program;

    use super::*;

    #[test]
    fn what_is_not_named_is_added_up() {
        let rates = |v: f64| Rates { input: v, output: v / 10.0 };
        let program = |i: usize| Program { name: format!("program-{i}"), rates: rates(100.0) };
        let mut network = Network { programs: (0..8).map(program).collect(), ..Network::default() };
        assert_eq!(flows(&network), [], "nobody has counted yet");
        network.rest = Some(rates(50.0));
        let flows = flows(&network);
        assert_eq!(flows.len(), NAMED + 1);
        assert_eq!(flows.last(), Some(&("Everything else".to_owned(), rates(250.0))));
    }

    #[test]
    fn a_connection_is_called_as_on_its_box() {
        let of = |generation, frequency| standard(&Wifi { generation, frequency, ..Wifi::default() });
        assert_eq!([of(Some(6), Some(5220)), of(Some(6), Some(6115)), of(Some(7), Some(6115)), of(None, None)], ["Wi-Fi 6", "Wi-Fi 6E", "Wi-Fi 7", UNKNOWN]);
    }

    #[test]
    fn amounts_have_the_digits_a_person_reads() {
        let told = [0, 740_000, 48_300_000, 12_440_000_000, 3_100_000_000_000].map(amount);
        assert_eq!(told.map(|(n, unit)| format!("{n} {unit}")), ["0.0 kB", "740 kB", "48.3 MB", "12.4 GB", "3.1 TB"]);
    }

    #[test]
    fn the_ring_shows_the_signal_or_how_full_the_cable_is() {
        let connected = |a: Adapter| Network { adapters: vec![Adapter { contact: Contact::Connected, ..a }], ..Network::default() };
        let wifi = Wifi { signal: Some(-68), ..Wifi::default() };
        assert_eq!(link(&connected(Adapter { medium: Medium::Wifi, wifi: Some(wifi), ..Adapter::default() })), Some(Link::Air(0.64)));
        assert_eq!(link(&connected(Adapter { speed: Some(2500), ..Adapter::default() })), Some(Link::Cable(2500)));
        assert_eq!(link(&connected(Adapter::default())), None);
        assert_eq!(link(&Network { adapters: vec![Adapter::default()], ..Network::default() }), None, "not in use");
    }

    #[test]
    fn who_is_offline_learns_why() {
        let with = |adapters: &[(Medium, Contact)]| Network {
            adapters: adapters.iter().map(|&(medium, contact)| Adapter { medium, contact, ..Adapter::default() }).collect(),
            ..Network::default()
        };
        assert!(why_offline(&with(&[])).contains("no network adapter"));
        assert!(why_offline(&with(&[(Medium::Cable, Contact::None)])).starts_with("No cable"));
        assert!(why_offline(&with(&[(Medium::Cable, Contact::None), (Medium::Wifi, Contact::Off)])).starts_with("Wi-Fi is switched off"));
        assert!(why_offline(&with(&[(Medium::Wifi, Contact::None)])).starts_with("No network"));
    }
}
