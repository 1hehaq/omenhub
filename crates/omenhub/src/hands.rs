//! The whole window without a screen, worked by hand: what can be pressed has to do what it says,
//! and what is written has to fit into its box.

use omen_core::{Effect, FanMode, FanState, Gpu, GpuBoost, GpuSample, Mux, Profile, Rgb, Zone};
use omen_hw::{Adapter, Charge, Contact, Delay, Machine, Medium, Memory, Network, Program, Rates, Wifi};
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, App, Ask, Page};
use crate::desktop::Init;
use crate::link::{Absence, News};
use crate::now::{Degrees, Now};
use crate::prefs::{Appearance, Prefs};
use crate::scenes::SCENES;
use crate::screens::Mode;
use crate::ui::chart::Range;

/// Something that happens to the app or the window, and what it is called when a test fails.
type Case<T> = (&'static str, fn(&mut T));

/// All of every page at once, so that nothing has to be scrolled for.
const TALL: (f32, f32) = (app::SIZE.0, 2600.0);

/// What a scene shows. It is staged, so whatever is pressed in it stays in it.
fn scene(name: &str) -> App {
    let mut s = App::new(Machine::default(), Prefs::default());
    let (_, set) = SCENES.iter().find(|x| x.0 == name).expect("a scene of that name");
    set(&mut s);
    assert!(s.staged);
    s
}

/// A window with the fonts it has on a screen.
fn window(s: App, size: (f32, f32)) -> Runtime<App> {
    let spec = app::spec();
    let mut rt = Runtime::new(s, spec.view, size, Env::new(true, 1.0));
    for font in spec.fonts {
        rt.add_static_font(font);
    }
    rt.set_font_families(spec.families.0, spec.families.1);
    rt.frame(0.0);
    rt
}

/// Shows what was changed behind its back, once everything that moves has arrived.
fn settle(rt: &mut Runtime<App>) {
    rt.invalidate();
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

fn key(rt: &mut Runtime<App>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

/// One test for each scene, so that they run side by side.
macro_rules! in_scenes {
    ($check:ident: $($name:ident $scene:literal,)+) => {
        mod $check {
            $(
                #[test]
                fn $name() {
                    super::$check($scene);
                }
            )+
        }
    };
}

/// What a person takes for a control.
fn controls(rt: &Runtime<App>) -> Vec<ElementInfo> {
    let roles = ["button", "radio", "switch", "slider", "combobox", "listitem", "textbox", "link"];
    rt.elements().into_iter().filter(|e| roles.contains(&e.role) && e.focusable && !e.inert).collect()
}

fn name(e: &ElementInfo) -> &str {
    e.accessible_name.as_deref().unwrap_or_default()
}

/// Presses a control. What is moved rather than pressed is moved with the arrow keys.
fn work(rt: &mut Runtime<App>, control: &ElementInfo, done: impl Fn(&App) -> bool) {
    rt.click(&control.path);
    if ["slider", "textbox"].contains(&control.role) {
        for arrow in [Key::Right, Key::Left, Key::Down, Key::Up] {
            if done(&rt.state) {
                break;
            }
            key(rt, arrow);
        }
    }
}

/// Everything that a control can change.
fn kept(s: &App) -> String {
    let laptop = (&s.settings, s.status.profile, &s.trouble, s.busy);
    let window = (s.page, s.prefs, s.sidebar, &s.menus, s.asking, s.zone, s.hsv, &s.typed, s.has_key, s.editor.fan);
    format!("{laptop:?} {window:?} {:?}", s.copies)
}

/// A scene, a control in it, and whether that did what it says.
type Does = (&'static str, &'static str, fn(&App) -> bool);

/// What the controls of a scene have to do. The others only have to do something.
const DOES: &[Does] = &[
    ("overview", "Eco", |s| s.status.profile == Some(Profile::Eco)),
    ("overview", "10 min", |s| s.prefs.range == Range::TenMinutes),
    ("overview", "1 hour", |s| s.prefs.range == Range::Hour),
    ("overview", "Hide sidebar", |s| !s.sidebar.is_open()),
    ("performance", "Balanced", |s| s.status.profile == Some(Profile::Balanced)),
    ("performance", "Set the processor's limit", |s| s.settings.tuning(Profile::Performance).cpu_limit.is_none()),
    ("performance", "Off", |s| s.settings.tuning(Profile::Performance).gpu_boost == GpuBoost::Base),
    ("performance", "Dynamic", |s| s.settings.tuning(Profile::Performance).gpu_boost == GpuBoost::Dynamic),
    ("performance", "Maximum", |s| s.settings.tuning(Profile::Performance).gpu_boost == GpuBoost::Max),
    ("cooling", "Automatic", |s| s.settings.tuning(Profile::Performance).fan_mode == FanMode::Auto),
    ("cooling", "Manual", |s| s.settings.tuning(Profile::Performance).fan_mode == FanMode::Manual),
    ("cooling", "Maximum", |s| s.settings.tuning(Profile::Performance).fan_mode == FanMode::Max),
    ("cooling", "Graphics", |s| s.editor.fan == 1),
    ("cooling-manual", "Curve", |s| s.settings.tuning(Profile::Performance).fan_mode == FanMode::Curve),
    ("lighting", "Light the keyboard", |s| !s.settings.lighting.on),
    ("lighting", "Breathing", |s| s.settings.lighting.effect == Effect::Breathing),
    ("lighting", "Cycle", |s| s.settings.lighting.effect == Effect::Cycle),
    ("lighting", "Wave", |s| s.settings.lighting.effect == Effect::Wave),
    ("lighting", "Heat", |s| s.settings.lighting.effect == Effect::Temperature),
    ("lighting", "Left", |s| s.zone == Some(Zone::Left)),
    ("lighting", "WASD", |s| s.zone == Some(Zone::Wasd)),
    ("lighting", "Centre", |s| s.zone == Some(Zone::Centre)),
    ("lighting", "Right", |s| s.zone == Some(Zone::Right)),
    ("lighting", "Colours: White", |s| s.settings.lighting.colors == [Rgb::new(255, 255, 255); 4]),
    ("lighting-wave", "Right to left", |s| s.settings.lighting.reverse),
    ("lighting-off", "Light the keyboard", |s| s.settings.lighting.on),
    ("lighting-untouched", "Light the keyboard", |s| s.settings.lighting.control && !s.settings.lighting.on),
    ("lighting-untouched", "Breathing", |s| s.settings.lighting.colors[0] == Rgb::WHITE),
    ("lighting-one-zone", "Cycle", |s| s.settings.lighting.effect == Effect::Cycle),
    ("graphics", "Discrete only", |s| s.asking == Some(Ask::Mux(Mux::Discrete))),
    ("graphics-asking", "Cancel", |s| s.asking.is_none()),
    ("graphics-asking", "Close", |s| s.asking.is_none()),
    ("graphics-asking", "Switch at the next start", |s| s.asking.is_none()),
    ("display", "75 Hz", |s| s.busy),
    ("battery", "Stop charging early", |s| s.settings.battery.limit.is_none()),
    ("network", "On", |s| s.settings.wifi_saving == Some(true)),
    ("network", "Off", |s| s.settings.wifi_saving == Some(false)),
    ("network", "Copy IPv4 address", |s| s.copies["address-0"].is_copied()),
    ("network", "Copy Router", |s| s.copies["router"].is_copied()),
    ("network-cable", "System", |s| s.settings.wifi_saving.is_none()),
    ("settings", "Light", |s| s.prefs.appearance == Appearance::Light),
    ("settings", "Dark", |s| s.prefs.appearance == Appearance::Dark),
    ("settings", "°F", |s| s.prefs.degrees == Degrees::Fahrenheit),
    ("settings", "OMEN key opens omenhub", |s| !s.has_key),
    ("settings", "Copy details", |s| s.copies["details"].is_copied()),
    ("settings", "Start with the laptop", |s| s.busy),
    ("cooling-untried", "Open Settings", |s| s.page == Page::Settings),
    ("battery-plain", "10 min", |s| s.prefs.range == Range::TenMinutes),
    ("settings-untried", "Use untried controls", |s| s.asking == Some(Ask::Untested) && !s.settings.untested),
    ("settings-asking", "Use them", |s| s.asking.is_none() && s.settings.untested),
    ("settings-asking", "Cancel", |s| s.asking.is_none() && !s.settings.untested),
    ("settings-allowed", "Use untried controls", |s| s.asking.is_none() && !s.settings.untested),
];

/// The page's own controls, or the window's too on the first page: they are the same on all.
fn every_control_does_something(scene_name: &str) {
    let mut rt = window(scene(scene_name), TALL);
    let mut met = 0;
    for control in controls(&rt) {
        let shared = control.path.contains("/toolbar/") || !control.path.contains("/body/") && control.role != "button";
        if shared && scene_name != "overview" {
            continue;
        }
        rt.state = scene(scene_name);
        settle(&mut rt);
        rt.take_copy_request();
        rt.take_url_requests();
        let before = kept(&rt.state);
        work(&mut rt, &control, |s| kept(s) != before);

        let (role, name) = (control.role, name(&control));
        let did = kept(&rt.state) != before || rt.take_copy_request().is_some() || !rt.take_url_requests().is_empty();
        // What is chosen already stays as it is.
        let should = !control.disabled && !control.item_selected;
        assert_eq!(did, should, "{scene_name}: {role} {name:?}");
        if role == "listitem" {
            assert_eq!(rt.state.page.title(), name);
        } else if let Some(does) = DOES.iter().find(|d| (d.0, d.1) == (scene_name, name)) {
            assert!(does.2(&rt.state), "{scene_name}: {role} {name:?} did something else");
            met += 1;
        }
    }
    assert_eq!(met, DOES.iter().filter(|d| d.0 == scene_name).count(), "{scene_name}: some were not there");
}

in_scenes! { every_control_does_something:
    overview "overview",
    performance "performance",
    cooling "cooling",
    cooling_by_hand "cooling-manual",
    lighting "lighting",
    a_moving_light "lighting-wave",
    no_light "lighting-off",
    graphics "graphics",
    the_question_about_the_wiring "graphics-asking",
    display "display",
    battery "battery",
    network "network",
    network_over_a_cable "network-cable",
    no_network "network-off",
    settings "settings",
    cooling_on_an_untried_laptop "cooling-untried",
    battery_on_a_plain_laptop "battery-plain",
    settings_on_an_untried_laptop "settings-untried",
    the_question_about_untried_controls "settings-asking",
    settings_with_untried_controls "settings-allowed",
}

const NO_SERVICE: Case<App> = ("no service", |s| {
    s.hear(News::Lost(Absence::Stopped));
});
const NO_CONTROLS: Case<App> = ("no controls", |s| s.status.caps = Default::default());

/// What cannot be set may not look as if it had been: nothing at all without the service, and on a
/// laptop without a control not that one.
fn nothing_pretends(scene_name: &str) {
    for case in [NO_SERVICE, NO_CONTROLS] {
        nothing_pretends_with(scene_name, case);
    }
}

fn nothing_pretends_with(scene_name: &str, (case, set): Case<App>) {
    let mut s = scene(scene_name);
    set(&mut s);
    let laptop = |s: &App| format!("{:?}", (&s.settings, s.status.profile, s.asking));
    let before = laptop(&s);
    let mut rt = window(s, TALL);
    let own: Vec<_> = controls(&rt).into_iter().filter(|c| c.path.contains("/main-pane/")).collect();
    assert_eq!(own.iter().any(|c| name(c) == "Start service"), case == NO_SERVICE.0, "the way out");
    for control in own {
        let (all, at) = (kept(&rt.state), format!("{case}, {scene_name}: {} {:?}", control.role, name(&control)));
        work(&mut rt, &control, |_| false);
        assert_eq!(laptop(&rt.state), before, "{at}");
        let idle = kept(&rt.state) == all && !control.item_selected;
        assert!(control.disabled || !idle, "{at} does nothing and does not say so");
        rt.state.busy = false;
        settle(&mut rt);
    }
}

/// The window has a button for systemd only. For the others it says what to type.
#[test]
fn without_systemd_it_says_how_to_start_the_service() {
    for (init, start, at_boot) in [
        (Init::OpenRc, "sudo rc-service omenhubd start", "sudo rc-update add omenhubd"),
        (Init::Runit, "sudo ln -s /etc/sv/omenhubd /var/service", "sudo ln -s /etc/sv/omenhubd /var/service"),
    ] {
        let mut s = scene("settings");
        (s.init, s.at_boot) = (Some(init), false);
        NO_SERVICE.1(&mut s);
        let mut rt = window(s, TALL);
        assert!(rt.find_all_by_role("button", "Start service").is_empty(), "{init:?}");
        let said = |rt: &Runtime<App>, words: &str| rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains(words)));
        assert!(said(&rt, start) && said(&rt, at_boot), "{init:?}");
        let switch = rt.find_all_by_role("switch", "Start with the laptop");
        assert!(switch.len() == 1 && switch[0].disabled, "{init:?}");
        rt.state.at_boot = true;
        settle(&mut rt);
        assert!(!said(&rt, "To switch it on"), "{init:?}: it is on");
    }
}

/// The adapter is not HP's, so what the laptop has of theirs is no matter here.
#[test]
fn the_wifi_adapter_needs_only_the_service() {
    nothing_pretends_with("network", NO_SERVICE);
    let mut s = scene("network");
    NO_CONTROLS.1(&mut s);
    let mut rt = window(s, TALL);
    rt.click_by_role("radio", "Off");
    assert_eq!(rt.state.settings.wifi_saving, Some(false));
}

#[test]
fn the_links_lead_to_the_project_and_nowhere_else() {
    let mut rt = window(scene("settings"), TALL);
    for (link, to) in [("Project page", ""), ("Report a problem", "/issues")] {
        rt.click_by_role("link", link);
        assert_eq!(rt.take_url_requests(), [format!("https://github.com/1hehaq/omenhub{to}")]);
    }
    assert_eq!(rt.elements().iter().filter(|e| e.role == "link").count(), 2);
}

#[test]
fn a_button_that_copied_says_so_for_a_moment() {
    let mut rt = window(scene("network"), TALL);
    rt.click_by_role("button", "Copy Router");
    assert_eq!(rt.take_copy_request().as_deref(), Some("192.168.1.1"));
    settle(&mut rt);
    assert_eq!(rt.find_all_by_role("button", "Copied").len(), 1);
    rt.state.open(Page::Battery);
    assert!(rt.state.copies.is_empty(), "nobody would wait for them on another page");
}

in_scenes! { nothing_pretends:
    performance "performance",
    cooling "cooling",
    cooling_by_hand "cooling-manual",
    lighting "lighting",
    a_moving_light "lighting-wave",
    graphics "graphics",
    battery "battery",
}

/// With the longest names that there are in shops, and all the addresses that an adapter can have.
fn wide_network(rates: Rates) -> Network {
    let ip = |s: &str| s.parse().expect("an address");
    let wifi = Wifi {
        network: "FRITZ!Box 7590 AX Gastzugang 5G".into(),
        signal: Some(-100),
        frequency: Some(7115),
        width: Some(320),
        generation: Some(6),
        receives: Some(5764.8),
        sends: Some(866.7),
    };
    let wide = Adapter {
        name: "wlp0s20f3u1u4i2".into(),
        medium: Medium::Wifi,
        model: Some("Killer Wi-Fi 6E AX1675i 160MHz".into()),
        driver: Some("brcmfmac_wcc_usb".into()),
        contact: Contact::Connected,
        wifi: Some(wifi),
        saving: Some(true),
        speed: None,
        hardware: Some("dd:dd:dd:dd:dd:dd".into()),
        addresses: vec![ip("192.168.188.188"), ip("2001:db8:dddd:dddd:dddd:dddd:dddd:dddd"), ip("fd88:8888:8888:8888:8888:8888:8888:8888")],
        router: Some(ip("fe80::dddd:dddd:dddd:dddd")),
        received: 888_800_000_000,
        sent: 99_940_000_000,
    };
    let other = |name: &str, medium, contact| Adapter { name: name.into(), medium, contact, wifi: None, saving: None, speed: Some(2500), ..wide.clone() };
    let program = |i| Program { name: format!("Isolated Web Co{i}"), rates };
    Network {
        adapters: vec![
            wide.clone(),
            other("enp0s20f0u1u4i2", Medium::Cable, Contact::Connected),
            other("wwp0s20f0u1u4i2", Medium::Mobile, Contact::None),
        ],
        tunnel: Some("tailscale-work0".into()),
        name_servers: vec![ip("2001:db8:dddd:dddd:dddd:dddd:dddd:dddd"); 3],
        delay: Some(Delay::Ms(998.6)),
        programs: (0..9).map(program).collect(),
        rest: Some(rates),
    }
}

/// Every number as long as it gets.
fn at_its_widest(s: &mut App) {
    let mut sample = s.now.sample.clone();
    sample.cpu_temp = Some(104.6);
    sample.cpu_load = Some(1.0);
    sample.package_watts = Some(140.0);
    sample.memory = Some(Memory { total: 32 << 30, used: (32 << 30) - 1, swap_total: 32 << 30, swap_used: (32 << 30) - 1 });
    let rates = Rates { input: 999_960_000.0, output: 999_960_000.0 };
    (sample.disk, sample.net) = (Some(rates), Some(rates));
    (sample.temperatures.ssd, sample.temperatures.wifi) = (Some(104.6), Some(104.6));
    sample.temperatures.memory = vec![104.6; 2];
    if let Some(b) = &mut sample.battery {
        (b.percent, b.watts, b.volts, b.charge, b.cycles) = (100, Some(-140.0), Some(17.6), Charge::Discharging, Some(1888));
    }
    let gpu = Gpu::Awake(GpuSample {
        temp: Some(104),
        load: Some(100),
        watts: Some(140.0),
        watt_limit: Some(140.0),
        clock_mhz: Some(2888),
        memory_used_mb: Some(6088),
        memory_total_mb: Some(6141),
    });
    s.now = Now { sample, gpu, fan_rpm: Some([8800, 8800]), fan_top: Some(6200), chassis: Some([104, 104]), ..Now::default() };
    s.meet(wide_network(rates));
    s.status.fan_target = Some([6200, 5800]);
    s.status.fan_state = Some(FanState::Curve);
    s.prefs.degrees = Degrees::Fahrenheit;
    let last = s.history.borrow().last().map_or(0.0, |r| r.at);
    for t in 1..=600 {
        let row = s.now.row(last + f64::from(t));
        s.history.borrow_mut().push(row);
    }
    s.refresh();
}

/// A laptop shows what it has, and nothing in the place of what it has not.
#[test]
fn pages_show_no_control_that_the_laptop_does_not_have() {
    let shown = |scene_name: &str| {
        let rt = window(scene(scene_name), TALL);
        controls(&rt).iter().map(|c| name(c).to_owned()).collect::<Vec<_>>()
    };
    for (scene_name, control) in [
        ("performance", "Eco"),
        ("performance", "Set the processor's limit"),
        ("performance", "Maximum"),
        ("battery", "Stop charging early"),
        ("battery", "Profile on battery"),
    ] {
        let has = |scene: &str| shown(scene).iter().any(|c| c == control);
        assert!(has(scene_name), "{control} on this laptop");
        assert!(!has(&format!("{scene_name}-plain")), "{control} on a plain one");
    }
}

/// Nothing to read anywhere.
fn at_its_emptiest(s: &mut App) {
    let bare = |a: &Adapter| Adapter {
        name: a.name.clone(),
        medium: a.medium,
        contact: a.contact,
        wifi: a.wifi.is_some().then(Wifi::default),
        ..Adapter::default()
    };
    let adapters = s.network.iter().flat_map(|n| n.adapters.iter().map(bare)).collect();
    s.now = Now { gpu: Gpu::Asleep, ..Now::default() };
    s.meet(Network { adapters, ..Network::default() });
    *s.history.borrow_mut() = Default::default();
    s.refresh();
}

/// Something went wrong, twice, and it takes many words.
fn in_trouble(s: &mut App) {
    let words = "The firmware refused the request with the code 0x05, which it does not explain, and nothing was changed. ".repeat(2);
    (s.trouble, s.status.alert) = (Some(words.clone()), Some(words));
}

/// As wide as two things lie over each other, and as tall.
fn overlap(a: &ElementInfo, b: &ElementInfo) -> [f32; 2] {
    let along = |i: usize| (a.visible[i] + a.visible[i + 2]).min(b.visible[i] + b.visible[i + 2]) - a.visible[i].max(b.visible[i]);
    [along(0), along(1)]
}

/// Whether all that is written has room, and a place of its own.
fn fits(rt: &Runtime<App>, at: &str) {
    let over: Vec<_> = rt.overflow_warnings().into_iter().map(|w| w.message).collect();
    assert!(over.is_empty(), "{at}: {over:#?}");
    let all = rt.elements();
    let written = |e: &&ElementInfo| e.text.as_ref().is_some_and(|t| !t.is_empty()) && e.opacity > 0.0;
    let words: Vec<_> = all.iter().filter(written).collect();
    for (i, a) in words.iter().enumerate() {
        assert!(!a.text_cut, "{at}: {:?} is cut off", a.text);
        // What floats above the page may cover it.
        let layer = |e: &ElementInfo| e.path.split('/').nth(1).map(str::to_owned);
        for b in words[i + 1..].iter().filter(|b| layer(a) == layer(b)) {
            let [x, y] = overlap(a, b);
            assert!(x < 1.0 || y < 2.0, "{at}: {:?} lies over {:?}", a.text, b.text);
        }
    }
}

/// In windows of all widths, for a page puts more side by side the more room it has.
fn everything_fits(scene_name: &str) {
    let times: [Case<App>; 4] =
        [("as usual", |_| ()), ("at its widest", at_its_widest), ("at its emptiest", at_its_emptiest), ("in trouble", in_trouble)];
    for (time, set) in times {
        let mut s = scene(scene_name);
        set(&mut s);
        let mut rt = window(s, app::MIN_SIZE);
        for across in (0..28).map(|i| app::MIN_SIZE.0 + 12.0 * i as f32).chain([1560.0, 1720.0]) {
            rt.set_viewport((across, TALL.1), 1.0);
            settle(&mut rt);
            fits(&rt, &format!("{scene_name} {time}, {across} wide"));
        }
    }
}

in_scenes! { everything_fits:
    overview "overview",
    overview_without_the_service "overview-alone",
    overview_without_the_module "overview-bare",
    performance "performance",
    cooling "cooling",
    cooling_by_hand "cooling-manual",
    lighting "lighting",
    a_moving_light "lighting-wave",
    graphics "graphics",
    the_question_about_the_wiring "graphics-asking",
    the_other_wiring "graphics-discrete",
    display "display",
    battery "battery",
    network "network",
    network_over_a_cable "network-cable",
    no_network "network-off",
    settings "settings",
    performance_on_a_plain_laptop "performance-plain",
    cooling_on_an_untried_laptop "cooling-untried",
    battery_on_a_plain_laptop "battery-plain",
    settings_on_an_untried_laptop "settings-untried",
    the_question_about_untried_controls "settings-asking",
    settings_with_untried_controls "settings-allowed",
}

#[test]
fn the_sidebar_fits_as_wide_as_it_is_dragged() {
    for time in [at_its_widest, in_trouble] {
        let mut s = scene("performance");
        time(&mut s);
        let mut rt = window(s, app::MIN_SIZE);
        for across in [app::MIN_SIZE.0, app::SIZE.0] {
            rt.set_viewport((across, TALL.1), 1.0);
            for bar in [app::SIDEBAR.1, app::SIDEBAR.2] {
                rt.state.sidebar = rt.state.sidebar.with_width(bar);
                settle(&mut rt);
                fits(&rt, &format!("a sidebar of {bar}, {across} wide"));
            }
        }
    }
}

/// These numbers change without a new layout, so that following the pointer costs nothing.
#[test]
fn the_numbers_at_the_pointer_stay_in_their_box_and_on_their_card() {
    for scene_name in ["overview", "performance", "cooling", "battery", "network"] {
        let mut s = scene(scene_name);
        s.prefs.range = Range::TenMinutes;
        at_its_widest(&mut s);
        let mut rt = window(s, TALL);
        for across in [app::MIN_SIZE.0, 1132.0, app::SIZE.0] {
            rt.set_viewport((across, TALL.1), 1.0);
            settle(&mut rt);
            let areas: Vec<_> = rt.elements().into_iter().filter(|e| e.path.ends_with("/plot/area")).collect();
            assert!(!areas.is_empty());
            for area in areas {
                for share in [0.01, 0.25, 0.49, 0.51, 0.75, 0.99] {
                    rt.pointer_move(area.rect[0] + area.rect[2] * share, area.rect[1] + 60.0);
                    rt.frame(1.0 / 60.0);
                    rt.frame(1.0 / 60.0);
                    let all = rt.elements();
                    let find = |path: &str| all.iter().find(|e| e.path == path).expect("a part of the chart");
                    let tip = find(&format!("{}/tip", area.path));
                    let card = find(area.path.trim_end_matches("/plot/area"));
                    let at = format!("{} at {share}, {across} wide", card.path);
                    assert_eq!(tip.opacity, 1.0, "{at}");
                    let inside = |a: &ElementInfo, b: &ElementInfo| a.rect[0] >= b.rect[0] && a.rect[0] + a.rect[2] <= b.rect[0] + b.rect[2];
                    assert!(inside(tip, card), "{at}: {:?} in {:?}", tip.rect, card.rect);
                    for e in all.iter().filter(|e| e.path.starts_with(&tip.path)) {
                        assert!(inside(e, tip), "{at}: {:?} {:?} in {:?}", e.text, e.rect, tip.rect);
                        let wide = e.text_size.map_or(0.0, |t| t[0]);
                        assert!(wide <= e.rect[2] && !e.text_cut, "{at}: {:?} needs {wide} of {}", e.text, e.rect[2]);
                    }
                }
            }
        }
    }
}

fn profile_of(menu: &str, s: &App) -> Option<Profile> {
    if menu == "on-ac" { s.settings.automation.on_ac } else { s.settings.automation.on_battery }
}

#[test]
fn the_profile_for_each_power_source_comes_from_a_menu() {
    let choices = [
        ("Performance", Some(Profile::Performance)),
        ("Eco", Some(Profile::Eco)),
        ("Balanced", Some(Profile::Balanced)),
        ("Leave as it is", None),
    ];
    // Both are near the lower edge of a window as it opens.
    let mut rt = window(scene("battery"), app::SIZE);
    for menu in ["on-ac", "on-battery"] {
        for (choice, profile) in choices {
            rt.click(&format!("{menu}-trigger"));
            rt.click_by_role("option", choice);
            assert_eq!(profile_of(menu, &rt.state), profile, "{menu}: {choice}");
            settle(&mut rt);
            assert!(rt.find_all_by_role("option", choice).is_empty(), "closed again");
        }
    }
}

#[test]
fn a_menu_closes_without_a_choice() {
    let open = |rt: &Runtime<App>| !rt.find_all_by_role("option", "Eco").is_empty();
    let mut rt = window(scene("battery"), app::SIZE);
    let before = format!("{:?}", rt.state.settings);
    let ways: [Case<Runtime<App>>; 3] = [
        ("Escape", |rt| key(rt, Key::Escape)),
        ("a press beside it", |rt| {
            rt.pointer_move(600.0, 300.0);
            rt.pointer_down(600.0, 300.0);
            rt.pointer_up(600.0, 300.0);
        }),
        ("another page and back", |rt| {
            rt.state.open(Page::Overview);
            settle(rt);
            rt.state.open(Page::Battery);
        }),
    ];
    for (way, close) in ways {
        rt.click("on-ac-trigger");
        assert!(open(&rt), "before {way}");
        close(&mut rt);
        settle(&mut rt);
        assert!(!open(&rt), "{way}");
    }
    assert_eq!(format!("{:?}", rt.state.settings), before);
}

/// Some screens have a dozen refresh rates, which no card has room for side by side.
#[test]
fn many_refresh_rates_come_as_a_menu() {
    let mut s = scene("display");
    let rates = [240.0, 200.0, 180.0, 165.0, 144.0, 120.0, 100.0, 85.0, 75.0, 60.0, 50.0, 30.0];
    let screens = s.displays.as_mut().and_then(|d| d.screens.as_mut()).expect("screens");
    let screen = &mut screens.monitors[1];
    screen.modes = rates.map(|rate| Mode { rate, ..screen.mode }).into();
    let mut rt = window(s, app::MIN_SIZE);
    for across in [app::MIN_SIZE.0, 1056.0, app::SIZE.0] {
        rt.set_viewport((across, app::SIZE.1), 1.0);
        settle(&mut rt);
        assert!(rt.overflow_warnings().is_empty(), "{across}: {:?}", rt.overflow_warnings());
    }
    rt.click("DP-1-rates-trigger");
    // The list opens at the 85 Hz that the screen runs at.
    rt.click_by_role("option", "100 Hz");
    assert!(rt.state.busy, "it is on its way");
}

#[test]
fn a_press_on_a_drawn_key_picks_its_zone() {
    let mut rt = window(scene("lighting"), TALL);
    for (legend, zone) in [("TAB", Zone::Left), ("W", Zone::Wasd), ("H", Zone::Centre), ("ENTER", Zone::Right)] {
        let all = rt.elements();
        let cap = all.iter().find(|e| e.path.contains("/keyboard/") && e.text.as_deref() == Some(legend));
        let [x, y, w, h] = cap.unwrap_or_else(|| panic!("no key {legend}")).rect;
        let at = (x + w / 2.0, y + h / 2.0);
        rt.pointer_move(at.0, at.1);
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.zone, Some(zone), "{legend}");
    }
}

#[test]
fn points_are_added_to_the_curve_and_taken_away() {
    let mut rt = window(scene("cooling"), TALL);
    let points = |rt: &Runtime<App>| rt.state.settings.tuning(Profile::Performance).cpu_curve.points().to_vec();
    let before = points(&rt);
    let all = rt.elements();
    let [x, y, w, h] = all.iter().find(|e| e.path.ends_with("/curve/#0/plot")).expect("the curve").rect;
    // Between the points at 40 and at 55 degrees.
    let at = (x + w * 0.25, y + h * 0.2);
    rt.pointer_move(at.0, at.1);
    for _ in 0..2 {
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
    }
    settle(&mut rt);
    assert_eq!(points(&rt).len(), before.len() + 1);
    rt.click("point-1");
    key(&mut rt, Key::Delete);
    assert_eq!(points(&rt), before);

    rt.click("point-1");
    key(&mut rt, Key::Up);
    assert_ne!(points(&rt), before);
    rt.click_by_role("button", "Reset");
    assert_eq!(points(&rt), before);
}

#[test]
fn a_notice_goes_when_it_is_closed() {
    let mut s = scene("overview");
    s.trouble = Some("It did not work.".into());
    let mut rt = window(s, app::SIZE);
    rt.click("trouble/close");
    assert_eq!(rt.state.trouble, None);
}
