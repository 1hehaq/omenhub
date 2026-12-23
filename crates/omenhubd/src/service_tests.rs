use std::path::PathBuf;

use omen_core::{Curve, Effect, FanMode, FanState, GpuBoost, Lighting, Profile, Rgb, Settings};
use omen_hw::Controls;
use omen_hw::fixture::Fixture;

use super::*;

const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
const FANS: &str = "/sys/devices/platform/omenhub/fan_control";
const CHARGE: &str = "/sys/devices/platform/omenhub/charge_mode";
const LED: &str = "/sys/class/leds/omenhub::kbd_backlight/brightness";
const CPU_TEMP: &str = "/sys/class/hwmon/hwmon5/temp1_input";
const FAN_SPEED: &str = "/sys/devices/platform/omenhub/fan_speed";
const CAPACITY: &str = "/sys/class/power_supply/BAT1/capacity";
const CHARGER: &str = "/sys/class/power_supply/ACAD/online";
const PWM_ENABLE: &str = "/sys/class/hwmon/hwmon6/pwm1_enable";
const UNTESTED: &str = "/sys/devices/platform/omenhub/untested";
const FAN_RANGE: &str = "/sys/devices/platform/omenhub/fan_range";
const CPU_RANGE: &str = "/sys/devices/platform/omenhub/cpu_power_range";

/// The service on a captured laptop, with a clock that jumps from one thing to do to the next.
struct Sim {
    f: Fixture,
    service: Service,
    now: Duration,
    watched: bool,
    wakeups: u32,
}

impl Sim {
    fn new(settings: &Settings) -> Sim {
        Sim::on(Fixture::new(), settings)
    }

    fn on(f: Fixture, settings: &Settings) -> Sim {
        f.set(PROFILE, "balanced");
        f.set(CPU_TEMP, "50000");
        f.set("/state/settings", &settings.to_text());
        let now = Duration::from_secs(1000);
        let mut service = Service::new(f.root(), state(&f));
        service.start(now);
        Sim { f, service, now, watched: false, wakeups: 0 }
    }

    fn run(&mut self, seconds: u64) -> &mut Sim {
        let end = self.now + Duration::from_secs(seconds);
        loop {
            let wait = self.service.idle_for(self.now, self.watched);
            if self.now + wait > end {
                self.now = end;
                return self;
            }
            // Threads never wake up early, and never exactly on time either.
            self.now += wait + Duration::from_micros(100);
            self.wakeups += 1;
            assert!(self.wakeups < 1_000_000, "the service spins");
            self.service.run(self.now, self.watched);
        }
    }

    fn apply(&mut self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = self.service.settings().clone();
        change(&mut settings);
        self.service.apply(self.now, settings)
    }

    /// What was written since the last time this was asked.
    fn writes(&self) -> Vec<String> {
        let writes = self.f.writes();
        self.f.clear_writes();
        writes
    }

    fn change(&mut self, change: Change) {
        self.service.changed(self.now, change);
    }
}

fn state(f: &Fixture) -> PathBuf {
    f.root().path("/state")
}

fn with(change: impl FnOnce(&mut Settings)) -> Settings {
    let mut s = Settings::default();
    change(&mut s);
    s
}

fn manual(s: &mut Settings, profile: Profile, rpm: u16) {
    let t = s.tuning_mut(profile);
    t.fan_mode = FanMode::Manual;
    t.manual = [rpm, rpm];
}

fn light(effect: Effect) -> Lighting {
    Lighting { control: true, effect, colors: [Rgb::new(10, 20, 30); 4], brightness: 80, ..Lighting::default() }
}

// ---- doing nothing ------------------------------------------------------------------------------

#[test]
fn with_everything_automatic_nothing_is_ever_written() {
    let mut sim = Sim::new(&Settings::default());
    sim.f.set(CPU_TEMP, "97000");
    sim.run(3600);
    assert_eq!(sim.writes(), Vec::<String>::new());
    assert_eq!(sim.service.status().alert, None);
    assert_eq!(sim.service.status().fan_state, Some(FanState::Firmware));
    assert!(sim.wakeups <= 150, "{} wake-ups in an hour of nothing", sim.wakeups);
}

#[test]
fn what_interrupts_every_core_is_asked_once() {
    let mut sim = Sim::new(&Settings::default());
    assert_eq!(sim.service.status().charge_held, Some(false));
    sim.f.set(CHARGE, "inhibit");
    sim.f.set("/sys/devices/platform/hp-wmi/gpu_mux_mode", "1");
    sim.watched = true;
    sim.run(60);
    let s = sim.service.status();
    assert_eq!((s.charge_held, s.mux_next), (Some(false), Some(Mux::Hybrid)), "it was asked again");
}

#[test]
fn someone_watching_gets_fresh_values_every_second() {
    let mut sim = Sim::new(&Settings::default());
    assert_eq!(sim.service.status().fan_rpm, None);
    sim.watched = true;
    assert!(sim.service.idle_for(sim.now, true) <= TICK);
    sim.run(2);
    assert_eq!(sim.service.status().fan_rpm, Some([2600, 2900]));
    assert_eq!(sim.service.status().chassis, Some([34, 39]));
    sim.f.set(FAN_SPEED, "3100 3200");
    sim.run(2);
    assert_eq!(sim.service.status().fan_rpm, Some([3100, 3200]));
}

// ---- fans ---------------------------------------------------------------------------------------

#[test]
fn speeds_are_repeated_before_the_firmware_forgets_them() {
    let mut sim = Sim::new(&with(|s| manual(s, Profile::Balanced, 3000)));
    assert_eq!(sim.writes(), ["fan_control=software balanced", "fan_control=3000 3000"]);
    sim.run(300);
    let writes = sim.writes();
    assert!((9..=11).contains(&writes.len()), "{writes:?}");
    assert!(writes.iter().all(|w| w == "fan_control=3000 3000"), "{writes:?}");
}

#[test]
fn a_dragged_speed_is_followed_at_once_in_both_directions() {
    let mut sim = Sim::new(&with(|s| manual(s, Profile::Balanced, 5000)));
    sim.run(5);
    sim.writes();
    for rpm in [4000, 2500, 6200] {
        sim.apply(|s| manual(s, Profile::Balanced, rpm)).expect("applied");
        assert_eq!(sim.writes(), [format!("fan_control={rpm} {rpm}")]);
    }
}

#[test]
fn a_burst_of_changes_does_not_make_one_reading_count_as_many() {
    let mut sim = Sim::new(&with(|s| manual(s, Profile::Balanced, 2000)));
    sim.run(5);
    sim.f.set(CPU_TEMP, "91000");
    sim.run(1);
    sim.writes();
    for rpm in [2100, 2200, 2300] {
        sim.apply(|s| manual(s, Profile::Balanced, rpm)).expect("applied");
    }
    assert_eq!(sim.service.status().fan_target, Some([2300, 2300]), "one wild reading must not count");
}

#[test]
fn going_back_to_automatic_restores_the_limits_the_firmware_dropped() {
    let mut sim = Sim::new(&with(|s| {
        manual(s, Profile::Balanced, 3000);
        s.tuning_mut(Profile::Balanced).cpu_limit = Some(50);
        s.tuning_mut(Profile::Balanced).gpu_boost = GpuBoost::Max;
    }));
    assert_eq!(
        sim.writes(),
        ["fan_control=software balanced", "fan_control=3000 3000", "cpu_power_limit=50", "gpu_power=1 1"]
    );
    sim.apply(|s| s.tuning_mut(Profile::Balanced).fan_mode = FanMode::Auto).expect("applied");
    assert_eq!(sim.writes(), ["fan_control=firmware balanced", "cpu_power_limit=50", "gpu_power=1 1"]);
}

#[test]
fn fans_that_stand_still_after_the_firmware_took_over_are_noticed() {
    let mut sim = Sim::new(&with(|s| manual(s, Profile::Balanced, 3000)));
    sim.run(5);
    sim.apply(|s| s.tuning_mut(Profile::Balanced).fan_mode = FanMode::Auto).expect("applied");
    sim.writes();
    sim.f.set(FAN_SPEED, "0 0");
    sim.f.set(CPU_TEMP, "78000");
    sim.run(20);
    assert_eq!(sim.writes().last().map(String::as_str), Some("fan_control=max"));
    assert!(sim.service.status().alert.as_ref().is_some_and(|a| a.contains("stopped")));
}

#[test]
fn a_fixed_speed_left_behind_in_the_other_driver_is_ended() {
    let f = Fixture::new();
    f.set(PWM_ENABLE, "1");
    let sim = Sim::on(f, &Settings::default());
    let writes = sim.writes();
    assert_eq!(writes[0], "pwm1_enable=2");
    assert_eq!(writes[1], "fan_control=software balanced");
    let [cpu, gpu] = writes[2].strip_prefix("fan_control=").expect("speeds").split_once(' ').map(|(a, b)| [a, b]).expect("two");
    assert!(cpu.parse::<u16>().expect("rpm") >= 3000 && gpu.parse::<u16>().expect("rpm") >= 3000, "{writes:?}");
    assert_eq!(writes[3..], ["fan_control=firmware balanced"]);
}

#[test]
fn fans_a_dead_service_left_behind_are_given_back() {
    let f = Fixture::new();
    f.set(FANS, "2000 2000");
    let sim = Sim::on(f, &Settings::default());
    assert_eq!(sim.writes(), ["fan_control=firmware balanced"]);
}

#[test]
fn a_release_that_failed_is_tried_again() {
    let mut sim = Sim::new(&with(|s| manual(s, Profile::Balanced, 3000)));
    sim.f.remove(FANS);
    sim.f.set(&format!("{FANS}/file"), "");
    sim.apply(|s| s.tuning_mut(Profile::Balanced).fan_mode = FanMode::Auto).expect_err("refused");
    sim.f.remove(FANS);
    sim.f.set(FANS, "3000 3000");
    sim.writes();
    sim.run(2);
    assert_eq!(sim.writes(), ["fan_control=firmware balanced"]);
}

#[test]
fn the_same_speed_in_another_profile_still_needs_that_profiles_mode() {
    let mut sim = Sim::new(&with(|s| {
        manual(s, Profile::Balanced, 3000);
        manual(s, Profile::Performance, 3000);
    }));
    sim.writes();
    sim.f.set(PROFILE, "performance");
    sim.change(Change::Profile);
    assert_eq!(sim.writes(), ["fan_control=software performance", "fan_control=3000 3000"]);
}

#[test]
fn a_curve_follows_the_temperature() {
    let mut sim = Sim::new(&with(|s| {
        let t = s.tuning_mut(Profile::Balanced);
        t.fan_mode = FanMode::Curve;
        t.cpu_curve = "40:2000 60:3000 80:5000".parse::<Curve>().expect("curve");
    }));
    sim.run(5);
    assert_eq!(sim.service.status().fan_target, Some([2500, 2500]));
    sim.f.set(CPU_TEMP, "80000");
    sim.run(5);
    assert_eq!(sim.service.status().fan_target, Some([5000, 5000]));
    assert_eq!(sim.writes().last().map(String::as_str), Some("fan_control=5000 5000"));
}

#[test]
fn the_speed_reported_is_the_speed_sent() {
    let mut sim = Sim::new(&with(|s| {
        let t = s.tuning_mut(Profile::Balanced);
        t.fan_mode = FanMode::Curve;
        t.cpu_curve = "40:2000 60:3000 80:5000".parse::<Curve>().expect("curve");
    }));
    sim.f.set(CPU_TEMP, "56700");
    sim.run(5);
    assert_eq!(sim.writes().last().map(String::as_str), Some("fan_control=2900 2900"));
    assert_eq!(sim.service.status().fan_target, Some([2900, 2900]));
}

#[test]
fn the_graphics_chip_is_watched_while_the_fans_are_driven_from_here() {
    let modes = [(FanMode::Auto, false), (FanMode::Max, false), (FanMode::Curve, true), (FanMode::Manual, true)];
    for (mode, looks) in modes {
        let mut sim = Sim::new(&with(|s| s.tuning_mut(Profile::Balanced).fan_mode = mode));
        sim.run(5);
        assert_eq!(sim.service.status().gpu == Gpu::Asleep, looks, "in {mode}");
    }
}

// ---- profiles -----------------------------------------------------------------------------------

#[test]
fn a_profile_chosen_elsewhere_is_adopted_and_not_written_back() {
    let mut sim = Sim::new(&with(|s| {
        manual(s, Profile::Performance, 5000);
        s.tuning_mut(Profile::Performance).cpu_limit = Some(55);
    }));
    assert_eq!(sim.writes(), Vec::<String>::new());
    sim.f.set(PROFILE, "performance");
    sim.change(Change::Profile);
    assert_eq!(sim.service.status().profile, Some(Profile::Performance));
    assert_eq!(sim.writes(), ["fan_control=software performance", "fan_control=5000 5000", "cpu_power_limit=55"]);

    // Its limit does not follow into a profile without one.
    sim.f.set(PROFILE, "balanced");
    sim.change(Change::Profile);
    let writes = sim.writes();
    assert!(writes.contains(&"cpu_power_limit=0".to_owned()), "{writes:?}");
    assert!(writes.contains(&"fan_control=firmware balanced".to_owned()), "{writes:?}");
    assert!(!writes.iter().any(|w| w.starts_with("platform_profile")), "{writes:?}");
}

#[test]
fn choosing_the_same_profile_again_restores_what_that_resets() {
    let mut sim = Sim::new(&with(|s| {
        s.tuning_mut(Profile::Balanced).gpu_boost = GpuBoost::Base;
        s.tuning_mut(Profile::Balanced).cpu_limit = Some(45);
    }));
    assert_eq!(sim.writes(), ["cpu_power_limit=45", "gpu_power=0 0"]);
    sim.change(Change::Profile);
    assert_eq!(sim.writes(), ["cpu_power_limit=45", "gpu_power=0 0"]);
}

#[test]
fn a_boost_that_is_no_longer_wanted_goes_back_to_the_profiles_own() {
    let mut sim = Sim::new(&with(|s| s.tuning_mut(Profile::Balanced).gpu_boost = GpuBoost::Max));
    assert_eq!(sim.writes(), ["gpu_power=1 1"]);
    sim.apply(|s| s.tuning_mut(Profile::Balanced).gpu_boost = GpuBoost::Profile).expect("applied");
    assert_eq!(sim.writes(), ["gpu_power=0 1"]);
}

#[test]
fn a_profile_can_be_chosen() {
    let mut sim = Sim::new(&Settings::default());
    sim.service.choose_profile(sim.now, Profile::Eco).expect("chosen");
    assert_eq!(sim.writes(), ["platform_profile=low-power"]);
    assert_eq!(sim.service.status().profile, Some(Profile::Eco));
}

// ---- charger and battery ------------------------------------------------------------------------

#[test]
fn the_charger_switches_profiles_only_when_asked_to() {
    let mut sim = Sim::new(&Settings::default());
    sim.f.set(CHARGER, "0");
    sim.change(Change::Power);
    assert_eq!(sim.writes(), Vec::<String>::new());

    let mut sim = Sim::new(&with(|s| {
        s.automation.on_battery = Some(Profile::Eco);
        s.automation.on_ac = Some(Profile::Performance);
    }));
    assert_eq!(sim.writes(), Vec::<String>::new(), "starting is not plugging in");
    sim.f.set(CHARGER, "0");
    sim.change(Change::Power);
    sim.change(Change::Power);
    sim.f.set(CHARGER, "1");
    sim.change(Change::Power);
    assert_eq!(sim.writes(), ["platform_profile=low-power", "platform_profile=performance"]);
}

#[test]
fn the_profile_of_a_power_source_outlasts_the_desktops_own_choice() {
    // Some desktops remember a profile for each power source as well, and set it about a second later.
    let desktop = |sim: &mut Sim, profile: &str| {
        sim.f.set(PROFILE, profile);
        sim.change(Change::Profile);
    };
    let mut sim = Sim::new(&with(|s| s.automation.on_ac = Some(Profile::Balanced)));
    sim.f.set(CHARGER, "0");
    sim.change(Change::Power);
    sim.run(1);
    desktop(&mut sim, "low-power");
    assert_eq!(sim.writes(), Vec::<String>::new(), "nothing was asked for on battery");
    assert_eq!(sim.service.status().profile, Some(Profile::Eco));

    sim.run(60);
    sim.f.set(CHARGER, "1");
    sim.change(Change::Power);
    // The kernel reports omenhub's own choice too.
    sim.change(Change::Profile);
    sim.run(1);
    desktop(&mut sim, "performance");
    assert_eq!(sim.writes(), ["platform_profile=balanced", "platform_profile=balanced"]);
    assert_eq!(sim.service.status().profile, Some(Profile::Balanced));

    // Once is enough: what insists has its way, or the two would go on forever.
    desktop(&mut sim, "performance");
    assert_eq!(sim.writes(), Vec::<String>::new());

    // Whoever chooses in omenhub itself is not overruled.
    sim.f.set(CHARGER, "0");
    sim.change(Change::Power);
    sim.f.set(CHARGER, "1");
    sim.change(Change::Power);
    sim.writes();
    sim.service.choose_profile(sim.now, Profile::Eco).expect("chosen");
    sim.change(Change::Profile);
    assert_eq!(sim.writes(), ["platform_profile=low-power"]);

    // Long after the charger came, it is a person who chooses.
    sim.f.set(CHARGER, "0");
    sim.change(Change::Power);
    sim.f.set(CHARGER, "1");
    sim.change(Change::Power);
    sim.run(20);
    sim.writes();
    desktop(&mut sim, "performance");
    assert_eq!(sim.writes(), Vec::<String>::new());
    assert_eq!(sim.service.status().profile, Some(Profile::Performance));
}

#[test]
fn finding_out_about_the_charger_is_not_plugging_it_in() {
    let f = Fixture::new();
    f.remove(CHARGER);
    let mut sim = Sim::on(f, &with(|s| s.automation.on_battery = Some(Profile::Eco)));
    sim.f.set(CHARGER, "0");
    sim.change(Change::Power);
    assert_eq!(sim.writes(), Vec::<String>::new());
}

#[test]
fn a_new_power_source_gets_the_limits_again() {
    // hp-wmi puts the CPU limit back to the firmware's own whenever the charger comes or goes.
    let mut sim = Sim::new(&with(|s| s.tuning_mut(Profile::Balanced).cpu_limit = Some(50)));
    sim.run(5);
    sim.writes();
    sim.f.set(CHARGER, "0");
    sim.change(Change::Power);
    sim.run(5);
    assert_eq!(sim.writes(), ["cpu_power_limit=50"]);
}

#[test]
fn charging_stops_at_the_limit_and_the_switch_is_undone_without_one() {
    let f = Fixture::new();
    f.set(CAPACITY, "79");
    let mut sim = Sim::on(f, &with(|s| s.battery.limit = Some(80)));
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new());
    sim.f.set(CAPACITY, "80");
    sim.run(60);
    assert_eq!(sim.writes(), ["charge_mode=inhibit"]);
    assert_eq!(sim.service.status().charge_held, Some(true));
    sim.f.set(CAPACITY, "76");
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new());
    sim.apply(|s| s.battery.limit = None).expect("applied");
    assert_eq!(sim.writes(), ["charge_mode=auto"]);
    assert_eq!(sim.service.status().charge_held, Some(false));
}

#[test]
fn a_charge_switch_that_refuses_is_not_hammered() {
    let f = Fixture::new();
    f.set(CAPACITY, "90");
    let mut sim = Sim::on(f, &Settings::default());
    sim.watched = true;
    // It could be read at the start, but a directory cannot be written.
    sim.f.remove(CHARGE);
    sim.f.set(&format!("{CHARGE}/file"), "");
    assert!(sim.apply(|s| s.battery.limit = Some(80)).is_err());
    // Working again, it is still left alone for a while.
    sim.f.remove(CHARGE);
    sim.f.set(CHARGE, "auto");
    sim.run(50);
    assert_eq!(sim.writes(), Vec::<String>::new());
    assert!(sim.service.status().alert.is_some());
    sim.run(20);
    assert_eq!(sim.writes(), ["charge_mode=inhibit"]);
    assert_eq!(sim.service.status().alert, None);
}

// ---- keyboard -----------------------------------------------------------------------------------

#[test]
fn the_keyboard_is_left_alone_until_it_is_asked_for() {
    let mut sim = Sim::new(&Settings::default());
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new());
    sim.apply(|s| s.lighting = light(Effect::Static)).expect("applied");
    assert_eq!(sim.writes(), ["zone_colors=0A141E 0A141E 0A141E 0A141E", "brightness=80"]);
    sim.run(600);
    assert_eq!(sim.writes(), Vec::<String>::new(), "a still picture needs one write");
}

#[test]
fn an_animation_runs_and_stops_when_dark() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Cycle)));
    sim.writes();
    sim.run(10);
    let frames = sim.writes().len();
    assert!((100..=320).contains(&frames), "{frames} frames in ten seconds");
    sim.apply(|s| s.lighting.brightness = 0).expect("applied");
    sim.writes();
    sim.wakeups = 0;
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new());
    assert!(sim.wakeups < 10, "{} wake-ups for a dark keyboard", sim.wakeups);
}

#[test]
fn other_business_does_not_speed_up_an_animation() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Cycle)));
    sim.run(5);
    sim.writes();
    for _ in 0..100 {
        sim.now += Duration::from_millis(1);
        sim.apply(|_| ()).expect("applied");
    }
    assert!(sim.writes().len() <= 4, "a tenth of a second has three frames");
}

#[test]
fn a_keyboard_that_refuses_does_not_make_the_service_spin() {
    let f = Fixture::new();
    f.remove("/sys/devices/platform/omenhub/zone_colors");
    f.set("/sys/devices/platform/omenhub/zone_colors/file", "");
    let mut sim = Sim::on(f, &with(|s| s.lighting = light(Effect::Cycle)));
    sim.run(10);
    assert!(sim.wakeups < 400, "{} wake-ups in ten seconds", sim.wakeups);
    assert!(sim.service.status().alert.is_some());
}

#[test]
fn a_keyboard_that_refuses_during_an_animation_is_reported_until_it_accepts_again() {
    const COLORS: &str = "/sys/devices/platform/omenhub/zone_colors";
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Cycle)));
    sim.watched = true;
    sim.run(3);
    assert_eq!(sim.service.status().alert, None);

    sim.f.remove(COLORS);
    sim.f.set(&format!("{COLORS}/file"), "");
    sim.run(1);
    // Most looks at the machine fall between two frames.
    for _ in 0..5 {
        sim.run(1);
        assert!(sim.service.status().alert.is_some());
        sim.apply(|s| s.lighting.colors = [Rgb::WHITE; 4]).expect_err("refused");
    }

    sim.f.remove(COLORS);
    sim.f.set(COLORS, "");
    sim.run(2);
    assert_eq!(sim.service.status().alert, None);
    sim.apply(|s| s.lighting.colors = [Rgb::BLACK; 4]).expect("accepted");
}

#[test]
fn brightness_keys_change_the_setting() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Static)));
    sim.run(5);
    sim.writes();
    sim.f.set(LED, "30");
    sim.change(Change::Backlight);
    sim.run(2);
    assert_eq!(sim.service.settings().lighting.brightness, 30);
    assert_eq!(sim.writes(), Vec::<String>::new(), "it is what the keyboard already shows");
    let stored = Settings::parse(&sim.f.get("/state/settings")).expect("stored");
    assert_eq!(stored.lighting.brightness, 30);
}

#[test]
fn a_light_that_is_switched_off_is_dark_and_comes_back_as_it_was() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Static)));
    sim.run(5);
    sim.writes();
    sim.apply(|s| s.lighting.on = false).expect("applied");
    assert_eq!(sim.writes(), ["brightness=0"]);
    sim.run(600);
    assert_eq!(sim.writes(), Vec::<String>::new());
    assert_eq!(sim.service.status().lit, Some(false));
    sim.apply(|s| s.lighting.on = true).expect("applied");
    assert_eq!(sim.writes(), ["brightness=80"]);
}

#[test]
fn a_light_omenhub_never_touched_can_be_switched_off() {
    let mut sim = Sim::new(&Settings::default());
    sim.run(30);
    let shown = sim.service.status();
    assert_eq!((shown.lit, shown.colors), (Some(true), Some([Rgb::new(255, 0, 0); 4])));
    let mut light = sim.service.settings().light_now(shown);
    assert!(light.on && !light.control);
    (light.control, light.on) = (true, false);
    sim.apply(|s| s.lighting = light).expect("applied");
    assert_eq!(sim.writes(), ["brightness=0"], "the colours are nobody's business in the dark");
    sim.apply(|s| s.lighting.on = true).expect("applied");
    assert_eq!(sim.writes(), ["zone_colors=FF0000 FF0000 FF0000 FF0000", "brightness=100"], "as it was before");
}

#[test]
fn a_light_that_is_off_stays_off_after_a_restart_and_after_sleep() {
    // The firmware lights the keyboard whenever the laptop starts or wakes up.
    let mut sim = Sim::new(&with(|s| s.lighting = Lighting { on: false, ..light(Effect::Wave) }));
    assert_eq!(sim.writes(), ["brightness=0"]);
    sim.wakeups = 0;
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new());
    assert!(sim.wakeups < 10, "{} wake-ups for a keyboard that is off", sim.wakeups);
    sim.f.set(LED, "100");
    sim.service.woke_up(sim.now, false);
    assert_eq!(sim.writes(), ["brightness=0"]);
    assert!(!sim.service.settings().lighting.on);
}

#[test]
fn the_light_key_on_the_keyboard_is_followed() {
    // The firmware obeys that key by itself and tells nobody.
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Cycle)));
    sim.run(5);
    sim.f.set(LED, "0");
    sim.run(30);
    sim.writes();
    assert!(!sim.service.settings().lighting.on);
    assert_eq!(sim.service.settings().lighting.brightness, 80, "for when it comes back");
    let stored = Settings::parse(&sim.f.get("/state/settings")).expect("stored");
    assert!(!stored.lighting.on);
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new(), "an effect rests in the dark");
    sim.f.set(LED, "80");
    sim.run(30);
    assert!(sim.service.settings().lighting.on);
    assert!(sim.writes().len() > 10, "and goes on in the light");
}

#[test]
fn the_light_key_brings_back_the_brightness_that_was_chosen() {
    // The module knows nothing about it yet: it was loaded with a full light and told to go dark.
    let mut sim = Sim::new(&with(|s| s.lighting = Lighting { on: false, ..light(Effect::Static) }));
    sim.run(5);
    sim.writes();
    sim.f.set(LED, "100");
    sim.run(30);
    let light = sim.service.settings().lighting;
    assert_eq!((light.on, light.brightness), (true, 80));
    assert_eq!(sim.writes(), ["zone_colors=0A141E 0A141E 0A141E 0A141E", "brightness=80"]);
}

#[test]
fn a_brightness_on_its_way_is_not_taken_for_somebody_elses() {
    // The LED core hands a brightness on a moment after it was written.
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Static)));
    sim.run(5);
    sim.watched = true;
    sim.apply(|s| s.lighting.brightness = 60).expect("applied");
    sim.f.set(LED, "80");
    sim.now += Duration::from_millis(100);
    sim.change(Change::Module);
    assert_eq!(sim.service.settings().lighting.brightness, 60);
}

#[test]
fn a_keyboard_with_one_zone_gets_one_colour() {
    let f = Fixture::new();
    f.set("/sys/devices/platform/omenhub/zone_colors", "123456");
    let mut sim = Sim::on(f, &Settings::default());
    let shown = sim.service.status();
    assert_eq!((shown.zones, shown.colors), (Some(1), Some([Rgb::new(0x12, 0x34, 0x56); 4])));
    sim.apply(|s| s.lighting = light(Effect::Static)).expect("applied");
    assert_eq!(sim.writes(), ["zone_colors=0A141E", "brightness=80"]);
    sim.apply(|s| s.lighting.effect = Effect::Wave).expect("applied");
    sim.run(5);
    assert!(sim.writes().iter().all(|w| w.len() == "zone_colors=0A141E".len()));
}

#[test]
fn a_change_of_something_else_does_not_touch_the_light() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Static)));
    sim.run(5);
    sim.writes();
    sim.apply(|s| s.automation.on_battery = Some(Profile::Eco)).expect("applied");
    assert_eq!(sim.writes(), Vec::<String>::new());
}

#[test]
fn a_light_that_is_let_go_stays_lit_and_is_taken_up_afresh() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Breathing)));
    sim.run(7);
    sim.writes();
    sim.apply(|s| s.lighting.control = false).expect("applied");
    assert_eq!(sim.writes(), ["zone_colors=0A141E 0A141E 0A141E 0A141E"], "it would stop at a dark frame");
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new());
    // Anybody may have changed it since, so what was written last says nothing.
    sim.apply(|s| s.lighting = light(Effect::Static)).expect("applied");
    assert_eq!(sim.writes(), ["zone_colors=0A141E 0A141E 0A141E 0A141E", "brightness=80"]);
}

#[test]
fn a_keyboard_that_refused_is_forgiven_when_it_is_let_go() {
    let f = Fixture::new();
    f.remove("/sys/devices/platform/omenhub/zone_colors");
    f.set("/sys/devices/platform/omenhub/zone_colors/file", "");
    let mut sim = Sim::on(f, &with(|s| s.lighting = light(Effect::Cycle)));
    sim.run(2);
    assert!(sim.service.status().alert.is_some());
    sim.apply(|s| s.lighting.control = false).expect("nothing is asked of it any more");
    sim.run(2);
    assert_eq!(sim.service.status().alert, None);
}

#[test]
fn the_heat_light_follows_the_temperature_smoothly() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Temperature)));
    sim.run(20);
    let cool = sim.f.get("/sys/devices/platform/omenhub/zone_colors");
    sim.writes();
    sim.f.set(CPU_TEMP, "90000");
    sim.run(2);
    let soon = sim.f.get("/sys/devices/platform/omenhub/zone_colors");
    sim.run(30);
    let later = sim.f.get("/sys/devices/platform/omenhub/zone_colors");
    assert!(cool != soon && soon != later, "{cool} / {soon} / {later}");
    let red: Rgb = later.split(' ').next().expect("zone").parse().expect("colour");
    assert!(red.r > 240 && red.g < 40, "{red}");
}

// ---- sleep, stop, settings ----------------------------------------------------------------------

#[test]
fn after_sleep_everything_is_sent_again() {
    let mut sim = Sim::new(&with(|s| {
        manual(s, Profile::Balanced, 3000);
        s.tuning_mut(Profile::Balanced).cpu_limit = Some(50);
        s.lighting = light(Effect::Static);
    }));
    sim.run(5);
    sim.writes();
    // The module gave the fans back on its way to sleep.
    sim.f.set(FANS, "firmware");
    sim.service.woke_up(sim.now, false);
    let writes = sim.writes();
    for wanted in
        ["fan_control=software balanced", "fan_control=3000 3000", "cpu_power_limit=50", "brightness=80"]
    {
        assert!(writes.contains(&wanted.to_owned()), "{wanted} is missing in {writes:?}");
    }
}

#[test]
fn stopping_gives_everything_back() {
    let f = Fixture::new();
    f.set(CAPACITY, "90");
    let mut sim = Sim::on(
        f,
        &with(|s| {
            manual(s, Profile::Balanced, 3000);
            s.battery.limit = Some(80);
        }),
    );
    sim.run(5);
    sim.writes();
    sim.service.stop(false);
    assert_eq!(sim.writes(), ["fan_control=firmware balanced", "charge_mode=auto"]);
}

#[test]
fn stopping_leaves_the_profiles_own_limits_behind() {
    // Coming up, hp-wmi tells the profiles apart by the GPU's switches, and gives up on
    // profiles altogether when it finds a combination that belongs to none.
    let mut sim = Sim::new(&with(|s| {
        s.tuning_mut(Profile::Balanced).cpu_limit = Some(40);
        s.tuning_mut(Profile::Balanced).gpu_boost = GpuBoost::Max;
    }));
    assert_eq!(sim.writes(), ["cpu_power_limit=40", "gpu_power=1 1"]);
    sim.service.stop(true);
    assert_eq!(sim.writes(), ["cpu_power_limit=0", "gpu_power=0 1"]);
}

#[test]
fn an_animation_does_not_stop_in_the_dark() {
    let mut sim = Sim::new(&with(|s| s.lighting = light(Effect::Breathing)));
    sim.run(7);
    sim.writes();
    sim.service.stop(false);
    assert_eq!(sim.writes(), ["zone_colors=0A141E 0A141E 0A141E 0A141E"]);
}

#[test]
fn a_laptop_that_is_switched_off_keeps_its_charge_limit() {
    let f = Fixture::new();
    f.set(CAPACITY, "90");
    let mut sim = Sim::on(f, &with(|s| s.battery.limit = Some(80)));
    sim.run(5);
    sim.writes();
    sim.service.stop(true);
    assert_eq!(sim.writes(), Vec::<String>::new());
}

#[test]
fn a_service_that_died_is_cleaned_up_after() {
    let f = Fixture::new();
    f.set(PROFILE, "low-power");
    f.set(FANS, "2000 2000");
    f.set(CHARGE, "inhibit");
    f.set("/sys/devices/platform/omenhub/cpu_power_limit", "30");
    release(&Controls::new(f.root()), false);
    assert_eq!(
        f.writes(),
        ["fan_control=firmware low-power", "cpu_power_limit=0", "gpu_power=0 0", "charge_mode=auto"]
    );
    f.clear_writes();
    release(&Controls::new(f.root()), false);
    assert_eq!(f.writes(), Vec::<String>::new(), "nothing left to do");
}

#[test]
fn damaged_settings_are_set_aside_not_overwritten() {
    let f = Fixture::new();
    f.set("/state/settings", "eco.fan.manual = 0 0\n");
    let mut service = Service::new(f.root(), state(&f));
    service.start(Duration::from_secs(1));
    assert_eq!(service.settings(), &Settings::default());
    assert_eq!(f.get("/state/settings.bad"), "eco.fan.manual = 0 0");
    assert!(service.status().alert.as_ref().is_some_and(|a| a.contains("eco.fan.manual")));
}

#[test]
fn settings_are_stored_once_the_dragging_stops() {
    let mut sim = Sim::new(&Settings::default());
    let stored = sim.f.get("/state/settings");
    for brightness in 1..=50 {
        sim.apply(|s| s.lighting = Lighting { brightness, ..light(Effect::Static) }).expect("applied");
        sim.now += Duration::from_millis(16);
    }
    assert_eq!(sim.f.get("/state/settings"), stored, "written while still changing");
    sim.run(3);
    let after = Settings::parse(&sim.f.get("/state/settings")).expect("stored");
    assert_eq!(after.lighting.brightness, 50);

    sim.apply(|s| s.battery.limit = Some(70)).expect("applied");
    sim.service.stop(false);
    let after = Settings::parse(&sim.f.get("/state/settings")).expect("stored");
    assert_eq!(after.battery.limit, Some(70), "stopping must not lose the last change");
}

#[test]
fn one_failure_is_not_hidden_by_the_next_success() {
    let f = Fixture::new();
    f.remove("/sys/devices/platform/omenhub/cpu_power_limit");
    f.set("/sys/devices/platform/omenhub/cpu_power_limit/file", "");
    let mut sim = Sim::on(f, &Settings::default());
    let result = sim.apply(|s| {
        s.tuning_mut(Profile::Balanced).cpu_limit = Some(50);
        s.lighting = light(Effect::Static);
    });
    assert!(result.as_ref().is_err_and(|e| e.contains("cpu_power_limit")), "{result:?}");
    sim.run(60);
    assert!(sim.service.status().alert.is_some(), "still not in effect, so still worth saying");
    sim.apply(|s| s.tuning_mut(Profile::Balanced).cpu_limit = None).expect_err("cannot be undone either");
}

#[test]
fn the_module_can_come_and_go() {
    let f = Fixture::new();
    f.rename("/sys/devices/platform/omenhub", "/sys/devices/platform/away");
    let mut sim = Sim::on(f, &with(|s| manual(s, Profile::Balanced, 3000)));
    sim.run(60);
    assert_eq!(sim.writes(), Vec::<String>::new());
    assert!(!sim.service.status().module && !sim.service.status().caps.fans);
    sim.f.rename("/sys/devices/platform/away", "/sys/devices/platform/omenhub");
    sim.run(60);
    assert!(sim.service.status().module);
    assert_eq!(sim.writes()[..2], ["fan_control=software balanced", "fan_control=3000 3000"]);
}

#[test]
fn a_module_that_was_left_out_is_explained_until_it_is_there() {
    let f = Fixture::new();
    f.rename("/sys/devices/platform/omenhub", "/sys/devices/platform/away");
    f.set("/run/omenhub-module/note", "The headers of the kernel 7.3 are not installed.\n");
    let mut sim = Sim::on(f, &Settings::default());
    let note = |sim: &Sim| sim.service.status().module_note.clone();
    assert_eq!(note(&sim).as_deref(), Some("The headers of the kernel 7.3 are not installed."));
    sim.f.remove("/run/omenhub-module/note");
    sim.f.rename("/sys/devices/platform/away", "/sys/devices/platform/omenhub");
    sim.run(60);
    assert_eq!(note(&sim), None);
}

#[test]
fn a_module_that_is_met_while_it_starts_is_looked_at_again() {
    // The driver core creates the device first and its attributes after the driver is ready.
    let f = Fixture::new();
    f.rename("/sys/devices/platform/omenhub", "/sys/devices/platform/away");
    f.set("/sys/devices/platform/omenhub/uevent", "");
    let mut sim = Sim::on(f, &with(|s| manual(s, Profile::Balanced, 3000)));
    sim.change(Change::Module);
    assert!(!sim.service.status().caps.fans);
    sim.f.remove("/sys/devices/platform/omenhub");
    sim.f.rename("/sys/devices/platform/away", "/sys/devices/platform/omenhub");
    sim.run(60);
    assert!(sim.service.status().caps.fans);
    assert_eq!(sim.writes()[..2], ["fan_control=software balanced", "fan_control=3000 3000"]);
}

// ---- other models -------------------------------------------------------------------------------

/// A laptop on which nobody has tried the fans, the power limits or the charge switch.
fn untried() -> Fixture {
    let f = Fixture::new();
    f.set(UNTESTED, "fans cpu_limit gpu_boost charge");
    f
}

/// Settings that use everything there is.
fn busy(s: &mut Settings) {
    manual(s, Profile::Balanced, 4000);
    let t = s.tuning_mut(Profile::Balanced);
    (t.cpu_limit, t.gpu_boost) = (Some(55), GpuBoost::Max);
    s.battery.limit = Some(80);
}

#[test]
fn nothing_untried_is_used_before_it_is_allowed() {
    let f = untried();
    // Left behind by HP's own software, for example.
    f.set(CHARGE, "inhibit");
    let mut sim = Sim::on(f, &with(busy));
    sim.f.set(CPU_TEMP, "97000");
    sim.watched = true;
    sim.run(600);
    sim.change(Change::Profile);
    sim.change(Change::Power);
    sim.service.woke_up(sim.now, true);
    sim.service.stop(false);
    assert_eq!(sim.writes(), Vec::<String>::new());
    let s = sim.service.status();
    assert_eq!((s.caps.fans, s.untested.fans, s.fan_state, &s.alert), (false, true, None, &None));
    assert_eq!(s.fan_rpm, Some([2600, 2900]), "looking is fine");
    release(&Controls::new(sim.f.root()), false);
    assert_eq!(sim.writes(), Vec::<String>::new(), "nor after a crash");
}

#[test]
fn a_permission_is_used_at_once_and_everything_is_undone_when_it_is_taken_back() {
    let mut sim = Sim::on(untried(), &with(busy));
    sim.f.set(CAPACITY, "90");
    assert_eq!(sim.apply(|s| s.untested = true), Ok(()));
    let on = ["fan_control=software balanced", "fan_control=4000 4000", "cpu_power_limit=55", "gpu_power=1 1", "charge_mode=inhibit"];
    assert_eq!(sim.writes(), on);
    assert!(sim.service.status().caps.fans && sim.service.status().untested.fans);
    sim.run(20);
    sim.writes();

    assert_eq!(sim.apply(|s| s.untested = false), Ok(()));
    let off = ["fan_control=firmware balanced", "cpu_power_limit=0", "gpu_power=0 1", "charge_mode=auto"];
    assert_eq!(sim.writes(), off);
    assert_eq!((sim.service.status().caps.fans, sim.service.status().fan_target), (false, None));
    sim.run(600);
    assert_eq!(sim.writes(), Vec::<String>::new());
}

#[test]
fn a_permission_outlasts_the_service() {
    let sim = Sim::on(untried(), &with(|s| (busy(s), s.untested = true).0));
    assert!(sim.writes().contains(&"fan_control=4000 4000".to_owned()));
}

#[test]
fn settings_are_brought_to_what_this_laptop_can_do() {
    let f = Fixture::new();
    f.set(FAN_RANGE, "2000 5500");
    f.set(CPU_RANGE, "15 45");
    let mut sim = Sim::on(f, &with(|s| {
        busy(s);
        manual(s, Profile::Balanced, 6000);
    }));
    assert_eq!(sim.service.status().fan_range, Some([2000, 5500]));
    assert_eq!(sim.service.status().cpu_range, Some([15, 45]));
    let writes = sim.writes();
    assert!(writes.contains(&"fan_control=5500 5500".to_owned()) && writes.contains(&"cpu_power_limit=45".to_owned()), "{writes:?}");
    let t = sim.service.settings().tuning(Profile::Balanced);
    assert_eq!((t.manual, t.cpu_curve.points().last().map(|p| p.rpm)), ([5500, 5500], Some(5500)));

    let before = sim.service.settings().clone();
    let refused = sim.apply(|s| s.tuning_mut(Profile::Eco).manual = [5600, 3000]);
    assert_eq!(refused, Err("eco.fan.manual: 5600 rpm is outside 2000–5500 rpm".into()));
    assert_eq!(sim.service.settings(), &before, "a bad request changes nothing");
}

#[test]
fn without_its_module_a_laptop_keeps_the_settings_for_its_own_fans() {
    let f = Fixture::new();
    f.set(FAN_RANGE, "2000 7000");
    let mut sim = Sim::on(f, &with(|s| manual(s, Profile::Balanced, 7000)));
    sim.f.remove("/sys/devices/platform/omenhub");
    sim.change(Change::Module);
    assert_eq!((sim.service.status().fan_range, sim.service.status().module), (None, false));
    assert_eq!(sim.apply(|s| s.automation.on_ac = Some(Profile::Performance)), Ok(()));
    assert_eq!(sim.service.settings().tuning(Profile::Balanced).manual, [7000, 7000]);
}

#[test]
fn hot_fans_run_as_fast_as_they_can_where_that_is_slower() {
    let f = Fixture::new();
    f.set(FAN_RANGE, "2000 4000");
    let mut sim = Sim::on(f, &with(|s| manual(s, Profile::Balanced, 2000)));
    sim.f.set(CPU_TEMP, "88000");
    sim.run(10);
    assert_eq!(sim.service.status().fan_target, Some([4000, 4000]));
    assert_eq!(sim.service.status().alert, None);
}

#[test]
fn a_laptop_without_profiles_still_has_fans() {
    let f = Fixture::new();
    f.remove("/sys/firmware/acpi/platform_profile_choices");
    f.remove(PROFILE);
    f.set("/state/settings", &with(busy).to_text());
    let now = Duration::from_secs(1000);
    let mut service = Service::new(f.root(), state(&f));
    service.start(now);
    assert_eq!(service.status().profile, None);
    let on = ["fan_control=software balanced", "fan_control=4000 4000", "cpu_power_limit=55", "gpu_power=1 1"];
    assert_eq!(f.writes()[..4], on);
    assert!(service.choose_profile(now, Profile::Eco).is_err());
}

#[test]
fn profiles_go_by_this_laptops_names() {
    let f = Fixture::new();
    f.set("/sys/firmware/acpi/platform_profile_choices", "quiet balanced performance");
    let mut sim = Sim::on(f, &with(|s| manual(s, Profile::Eco, 2500)));
    assert_eq!(sim.service.choose_profile(sim.now, Profile::Eco), Ok(()));
    assert_eq!(sim.writes(), ["platform_profile=quiet", "fan_control=software quiet", "fan_control=2500 2500"]);
    assert_eq!(sim.service.status().profile, Some(Profile::Eco));
}

#[test]
fn resting_fans_are_no_trouble_where_somebody_else_drives_them() {
    let f = untried();
    f.set(FAN_SPEED, "0 0");
    let mut sim = Sim::on(f, &Settings::default());
    sim.watched = true;
    sim.f.set(CPU_TEMP, "78000");
    sim.run(60);
    assert_eq!(sim.service.status().alert, None);
}

#[test]
fn the_processors_power_is_read_while_someone_watches() {
    const ENERGY: &str = "/sys/class/powercap/intel-rapl:0/energy_uj";
    let mut sim = Sim::new(&Settings::default());
    sim.f.set(ENERGY, "1000000");
    sim.run(5);
    assert_eq!(sim.service.status().cpu_watts, None);
    sim.watched = true;
    sim.run(3);
    assert_eq!(sim.service.status().cpu_watts, Some(0.0));
    sim.watched = false;
    sim.run(60);
    assert_eq!(sim.service.status().cpu_watts, None, "an old number is no number");
}

// ---- Wi-Fi --------------------------------------------------------------------------------------

const WIFI: &str = "/sys/class/net/wlan0/power_save";

/// A laptop whose Wi-Fi adapter sleeps between packets.
fn with_wifi() -> Fixture {
    let f = Fixture::new();
    f.set("/sys/class/net/wlan0/phy80211/name", "phy0");
    f.set(WIFI, "1");
    f
}

#[test]
fn wifi_is_left_to_the_system_until_somebody_decides() {
    let mut sim = Sim::on(with_wifi(), &Settings::default());
    sim.run(100);
    sim.f.set(WIFI, "0");
    sim.run(100);
    assert_eq!((sim.f.get(WIFI).as_str(), sim.writes()), ("0", vec![]));
}

#[test]
fn wifi_stays_awake_whatever_the_next_connection_sets() {
    let mut sim = Sim::on(with_wifi(), &Settings::default());
    sim.apply(|s| s.wifi_saving = Some(false)).expect("accepted");
    assert_eq!(sim.f.get(WIFI), "0", "at once");
    sim.run(60);
    assert_eq!(sim.writes(), ["power_save=0"], "once is enough");
    sim.f.set(WIFI, "1");
    sim.run(30);
    assert_eq!(sim.f.get(WIFI), "0", "another program had set it for a new connection");

    sim.apply(|s| s.wifi_saving = None).expect("accepted");
    assert_eq!(sim.f.get(WIFI), "1", "as it was before");
    sim.writes();
    sim.run(100);
    assert_eq!(sim.writes(), Vec::<String>::new());
}

#[test]
fn wifi_is_given_back_when_the_service_stops() {
    for switching_off in [false, true] {
        let mut sim = Sim::on(with_wifi(), &with(|s| s.wifi_saving = Some(false)));
        assert_eq!(sim.f.get(WIFI), "0", "from the start");
        sim.service.stop(switching_off);
        assert_eq!(sim.f.get(WIFI), "1");
    }
}

#[test]
fn a_wifi_adapter_that_refuses_is_not_taken_for_the_firmware() {
    let f = with_wifi();
    let mut sim = Sim::on(f, &Settings::default());
    sim.service.note(Part::Wifi, Err("no".into()));
    sim.service.act(sim.now);
    assert_eq!(sim.service.status().alert, None, "nothing is asked of it any more");
    assert_eq!(refusal(Part::Wifi, "no"), "The Wi-Fi adapter refused a change (no).");
    assert_eq!(refusal(Part::Fans, "no"), "The firmware refused a change (no).");
}
