use std::fmt::Display;
use std::path::PathBuf;
use std::str::FromStr;

use omen_core::{CPU_RANGE, Caps, FAN_RANGE, Mux, Profile, Rgb};

use crate::chips::is_discrete;
use crate::key::omen_key;
use crate::sys::{Root, number, text};

/// What omenhub's own kernel module offers.
const MODULE: &str = "/sys/devices/platform/omenhub";
const BACKLIGHT: &str = "/sys/class/leds/omenhub::kbd_backlight/brightness";
const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
const CHOICES: &str = "/sys/firmware/acpi/platform_profile_choices";
const MUX: &str = "/sys/devices/platform/hp-wmi/gpu_mux_mode";

/// Something the fans can be told. The firmware forgets speeds and Max after two minutes, so
/// whoever wants them repeats them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanCommand {
    /// The firmware drives the fans and ignores speeds.
    Firmware(Profile),
    /// The firmware takes speeds. Needed once after [`FanCommand::Firmware`].
    Software(Profile),
    /// As fast as they go.
    Max,
    /// CPU fan and GPU fan, in rpm.
    Speeds([u16; 2]),
}

/// Reads and changes what the firmware controls. Writing needs root.
///
/// The firmware of every OMEN and Victus takes the same requests, but not every model was tried.
/// The module knows which were, and everything else stays locked here, at the one place all writes
/// go through, until [`Controls::allow_untested`].
#[derive(Clone, Debug)]
pub struct Controls {
    root: Root,
    /// Whether the user wants what nobody has tried on this model all the same.
    bold: bool,
}

impl Controls {
    pub fn new(root: Root) -> Controls {
        Controls { root, bold: false }
    }

    /// Opens or locks the controls nobody has tried on this model.
    pub fn allow_untested(&mut self, allow: bool) {
        self.bold = allow;
    }

    /// What the firmware offers but nobody is known to have tried on this model.
    pub fn untested(&self) -> Caps {
        text(&self.module("untested")).map_or(Caps::default(), |words| Caps::from_words(&words))
    }

    /// Whether the omenhub module is loaded and has bound to the firmware.
    pub fn has_module(&self) -> bool {
        self.root.path(MODULE).is_dir()
    }

    /// What can be controlled now.
    pub fn caps(&self) -> Caps {
        let locked = self.locked();
        let open = |attribute: &str, locked: bool| !locked && self.module(attribute).exists();
        Caps {
            profile: Profile::ALL.iter().any(|&p| self.name_of(p).is_some()),
            fans: open("fan_control", locked.fans),
            lighting: open("zone_colors", locked.lighting),
            cpu_limit: open("cpu_power_limit", locked.cpu_limit),
            gpu_boost: open("gpu_power", locked.gpu_boost),
            charge: open("charge_mode", locked.charge),
            mux: self.root.path(MUX).exists(),
            key: omen_key(&self.root).is_some(),
        }
    }

    fn locked(&self) -> Caps {
        if self.bold { Caps::default() } else { self.untested() }
    }

    pub fn profile(&self) -> Option<Profile> {
        Profile::from_platform(&text(&self.root.path(PROFILE))?)
    }

    /// What this laptop calls a profile, if it has it.
    fn name_of(&self, profile: Profile) -> Option<&'static str> {
        profile.platform(&text(&self.root.path(CHOICES))?)
    }

    pub fn set_profile(&self, profile: Profile) -> Result<(), String> {
        let name = self.name_of(profile).ok_or_else(|| format!("this laptop has no profile like {profile}"))?;
        self.write(PROFILE, name)
    }

    /// The slowest and the fastest speed the fans can be told, in rpm. The module has the fastest
    /// from the fan table in the BIOS.
    pub fn fan_range(&self) -> Option<[u16; 2]> {
        self.range("fan_control", "fan_range", FAN_RANGE)
    }

    /// The lowest and the highest limit the processor can be given, in watts.
    pub fn cpu_range(&self) -> Option<[u8; 2]> {
        self.range("cpu_power_limit", "cpu_power_range", CPU_RANGE)
    }

    /// Module 0.1.0 knew one model only, and did not tell.
    fn range<T: FromStr>(&self, control: &str, range: &str, usual: [T; 2]) -> Option<[T; 2]> {
        self.module(control).exists().then(|| text(&self.module(range)).and_then(|both| pair(&both)).unwrap_or(usual))
    }

    /// CPU fan and GPU fan. Waits about 25 ms on the embedded controller, twice that without the
    /// module.
    pub fn fan_rpm(&self) -> Option<[u16; 2]> {
        if let Some(both) = text(&self.module("fan_speed")) {
            return pair(&both);
        }
        let hp = self.root.hwmon("hp")?;
        Some([number(&hp.join("fan1_input"))?, number(&hp.join("fan2_input"))?])
    }

    pub fn fan(&self, command: FanCommand) -> Result<(), String> {
        // The module wants to know the profile even where the kernel has none.
        let name = |profile| self.name_of(profile).unwrap_or(if profile == Profile::Performance { "performance" } else { "balanced" });
        let word = match command {
            FanCommand::Firmware(profile) => format!("firmware {}", name(profile)),
            FanCommand::Software(profile) => format!("software {}", name(profile)),
            FanCommand::Max => "max".to_owned(),
            FanCommand::Speeds(speeds) => {
                let [low, high] = self.fan_range().unwrap_or(FAN_RANGE);
                if let Some(bad) = speeds.iter().find(|s| !(low..=high).contains(s)) {
                    return Err(format!("{bad} rpm is outside {low}–{high} rpm"));
                }
                format!("{} {}", speeds[0], speeds[1])
            }
        };
        self.write_module(self.locked().fans, "fan_control", word)
    }

    /// The in-tree driver can drive the fans too, and once told to it repeats itself for ever.
    /// This is its switch, if it is on now.
    fn hp_wmi_drives(&self) -> Option<PathBuf> {
        let enable = self.root.hwmon("hp")?.join("pwm1_enable");
        text(&enable).is_some_and(|mode| mode != "2").then_some(enable)
    }

    /// Whether somebody other than the firmware decides about the fans, perhaps a service that
    /// is gone now.
    pub fn fans_taken(&self) -> bool {
        text(&self.module("fan_control")).is_some_and(|state| !state.starts_with("firmware"))
            || self.hp_wmi_drives().is_some()
    }

    /// Stops the in-tree driver from driving the fans and says whether it did. Its automatic mode
    /// asks for level 0, so speeds must follow at once.
    pub fn quiet_hp_wmi(&self) -> Result<bool, String> {
        self.hp_wmi_drives().map_or(Ok(false), |enable| self.root.write(&enable, "2").map(|()| true))
    }

    /// One colour for each zone. Some keyboards have four of them, others a single one.
    pub fn zone_colors(&self) -> Option<Vec<Rgb>> {
        text(&self.module("zone_colors"))?.split(' ').map(|c| c.parse().ok()).collect()
    }

    pub fn set_zone_colors(&self, colors: &[Rgb]) -> Result<(), String> {
        let words: Vec<String> = colors.iter().map(Rgb::to_string).collect();
        self.write_module(self.locked().lighting, "zone_colors", words.join(" "))
    }

    /// Keyboard brightness, 0 to 100.
    pub fn backlight(&self) -> Option<u8> {
        number(&self.root.path(BACKLIGHT))
    }

    pub fn set_backlight(&self, percent: u8) -> Result<(), String> {
        if self.locked().lighting {
            return Err(not_tried("brightness"));
        }
        self.write(BACKLIGHT, percent.min(100))
    }

    /// `None` gives the decision back to the firmware.
    pub fn set_cpu_limit(&self, watts: Option<u8>) -> Result<(), String> {
        self.write_module(self.locked().cpu_limit, "cpu_power_limit", watts.unwrap_or(0))
    }

    /// The limit that was asked for last. The firmware does not tell its own.
    pub fn cpu_limit(&self) -> Option<u8> {
        number(&self.module("cpu_power_limit")).filter(|&watts| watts > 0)
    }

    /// The GPU's cTGP and Dynamic Boost switches.
    pub fn gpu_boost(&self) -> Option<(bool, bool)> {
        pair::<u8>(&text(&self.module("gpu_power"))?).map(|[ctgp, ppab]| (ctgp > 0, ppab > 0))
    }

    pub fn set_gpu_boost(&self, ctgp: bool, ppab: bool) -> Result<(), String> {
        self.write_module(self.locked().gpu_boost, "gpu_power", format_args!("{} {}", u8::from(ctgp), u8::from(ppab)))
    }

    /// Whether the battery is kept from charging. A firmware interrupt: every core stops for
    /// almost 3 ms, so do not ask often.
    pub fn charging_held(&self) -> Option<bool> {
        match text(&self.module("charge_mode"))?.as_str() {
            "auto" => Some(false),
            "inhibit" => Some(true),
            _ => None,
        }
    }

    pub fn hold_charging(&self, hold: bool) -> Result<(), String> {
        self.write_module(self.locked().charge, "charge_mode", if hold { "inhibit" } else { "auto" })
    }

    /// Temperatures of the keyboard deck and of the air inside, in °C.
    pub fn chassis_temps(&self) -> Option<[u16; 2]> {
        pair(&text(&self.module("temperatures"))?)
    }

    /// Which GPU drives the built-in panel now, seen from whose connector it hangs on.
    pub fn mux_now(&self) -> Option<Mux> {
        self.root.list("/sys/class/drm").into_iter().find_map(|connector| {
            let name = connector.file_name()?.to_str()?;
            let (card, port) = name.split_once('-')?;
            if !port.starts_with("eDP") || text(&connector.join("status")).as_deref() != Some("connected") {
                return None;
            }
            let device = self.root.path(&format!("/sys/class/drm/{card}/device"));
            Some(if is_discrete(&device) { Mux::Discrete } else { Mux::Hybrid })
        })
    }

    /// Which GPU will drive it after the next start. The same kind of interrupt as
    /// [`Controls::charging_held`].
    pub fn mux_next(&self) -> Option<Mux> {
        match text(&self.root.path(MUX))?.as_str() {
            "0" => Some(Mux::Hybrid),
            "1" => Some(Mux::Discrete),
            _ => None,
        }
    }

    /// Asks for another wiring from the next start on.
    pub fn set_mux(&self, mux: Mux) -> Result<(), String> {
        let written = self.write(MUX, if mux == Mux::Hybrid { "0" } else { "1" });
        // The firmware says "accepted, pending a restart" with a code the driver takes for an
        // error, so what counts is what it answers afterwards.
        if self.mux_next() == Some(mux) { Ok(()) } else { written.and(Err("the firmware did not accept it".into())) }
    }

    fn module(&self, attribute: &str) -> PathBuf {
        self.root.path(&format!("{MODULE}/{attribute}"))
    }

    /// The only way to the firmware, and closed as long as it is locked.
    fn write_module(&self, locked: bool, attribute: &str, value: impl Display) -> Result<(), String> {
        if locked { Err(not_tried(attribute)) } else { self.root.write(&self.module(attribute), value) }
    }

    fn write(&self, path: &str, value: impl Display) -> Result<(), String> {
        self.root.write(&self.root.path(path), value)
    }
}

fn not_tried(attribute: &str) -> String {
    format!("{attribute}: this has not been tried on this model yet, and is not allowed in the settings")
}

fn pair<T: FromStr>(s: &str) -> Option<[T; 2]> {
    let (a, b) = s.split_once(' ')?;
    Some([a.parse().ok()?, b.parse().ok()?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn without_the_module_the_machine_can_still_be_read() {
        let f = Fixture::new();
        f.remove(MODULE);
        let c = Controls::new(f.root());
        assert!(!c.has_module());
        assert_eq!(c.caps(), Caps { profile: true, mux: true, ..Caps::default() });
        assert_eq!(c.fan_rpm(), Some([2600, 2900]));
        assert!(c.fan(FanCommand::Max).is_err());
    }

    #[test]
    fn with_the_module_everything_is_there() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        assert_eq!((c.caps(), c.untested()), (Fixture::all(), Caps::default()));
        assert_eq!((c.fan_range(), c.cpu_range()), (Some([2000, 6200]), Some([30, 60])));
        assert_eq!(c.zone_colors(), Some(vec![Rgb::new(0xFF, 0, 0); 4]));
        assert_eq!(c.backlight(), Some(100));
        assert_eq!(c.chassis_temps(), Some([34, 39]));
        assert_eq!(c.charging_held(), Some(false));
        assert_eq!((c.cpu_limit(), c.gpu_boost()), (None, Some((false, true))));
        assert_eq!((c.mux_now(), c.mux_next()), (Some(Mux::Hybrid), Some(Mux::Hybrid)));
    }

    #[test]
    fn speeds_these_fans_do_not_have_are_refused() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        let refused = |speeds| c.fan(FanCommand::Speeds(speeds)).is_err();
        assert!(refused([0, 3000]) && refused([3000, 1999]) && refused([6300, 3000]));
        f.set(&format!("{MODULE}/fan_range"), "2000 5500");
        assert_eq!(c.fan_range(), Some([2000, 5500]));
        assert!(refused([5600, 3000]) && !refused([5500, 3000]));
        assert_eq!(f.writes(), ["fan_control=5500 3000"]);
    }

    #[test]
    fn an_older_module_does_not_tell_how_far_its_controls_go() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        for file in ["fan_range", "cpu_power_range", "untested"] {
            f.remove(&format!("{MODULE}/{file}"));
        }
        assert_eq!((c.fan_range(), c.cpu_range()), (Some(FAN_RANGE), Some(CPU_RANGE)));
        assert_eq!(c.untested(), Caps::default());
        f.remove(&format!("{MODULE}/fan_control"));
        f.remove(&format!("{MODULE}/cpu_power_limit"));
        assert_eq!((c.fan_range(), c.cpu_range()), (None, None), "what is not there has no range");
    }

    /// On a model nobody has tried, not a single byte goes to the firmware before the user says so.
    #[test]
    fn what_nobody_has_tried_is_locked_until_it_is_allowed() {
        let f = Fixture::new();
        f.set(&format!("{MODULE}/untested"), "fans lighting cpu_limit gpu_boost charge");
        let mut c = Controls::new(f.root());
        let everything = |c: &Controls| {
            [
                c.fan(FanCommand::Max),
                c.fan(FanCommand::Firmware(Profile::Balanced)),
                c.set_zone_colors(&[Rgb::WHITE]),
                c.set_backlight(50),
                c.set_cpu_limit(Some(45)),
                c.set_gpu_boost(true, true),
                c.hold_charging(true),
            ]
        };
        assert_eq!(c.caps(), Caps { profile: true, mux: true, ..Caps::default() });
        for refused in everything(&c) {
            assert!(refused.expect_err("nobody has tried it").contains("not been tried"));
        }
        assert_eq!(f.writes(), Vec::<String>::new());
        assert_eq!(c.fan_rpm(), Some([2600, 2900]), "looking is fine");
        assert_eq!(c.untested(), Caps { profile: false, mux: false, key: false, ..Fixture::all() });

        c.allow_untested(true);
        assert_eq!(c.caps(), Fixture::all());
        assert!(everything(&c).iter().all(Result::is_ok));
        assert_eq!(f.writes().len(), 7);
    }

    #[test]
    fn one_untried_control_does_not_lock_the_others() {
        let f = Fixture::new();
        f.set(&format!("{MODULE}/untested"), "charge");
        let c = Controls::new(f.root());
        assert_eq!(c.caps(), Caps { charge: false, ..Fixture::all() });
        assert!(c.fan(FanCommand::Max).is_ok() && c.hold_charging(true).is_err());
    }

    #[test]
    fn a_profile_is_set_by_the_name_this_laptop_has_for_it() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        for (choices, eco) in [("quiet balanced performance", "quiet"), ("cool balanced performance", "cool")] {
            f.set(CHOICES, choices);
            c.set_profile(Profile::Eco).expect("a profile");
            c.fan(FanCommand::Software(Profile::Eco)).expect("software");
            assert_eq!(f.writes(), [format!("platform_profile={eco}"), format!("fan_control=software {eco}")]);
            assert_eq!(c.profile(), Some(Profile::Eco));
            f.clear_writes();
        }
        // Two drivers that disagree. Choosing one ends that.
        f.set(PROFILE, "custom");
        assert_eq!((c.profile(), c.caps().profile), (None, true));
        f.set(CHOICES, "balanced performance");
        assert_eq!(c.set_profile(Profile::Eco), Err("this laptop has no profile like eco".into()));
        f.remove(CHOICES);
        assert!(!c.caps().profile);
        c.fan(FanCommand::Software(Profile::Eco)).expect("the fans do not need them");
    }

    #[test]
    fn commands_are_spelled_the_way_the_module_reads_them() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        c.fan(FanCommand::Software(Profile::Eco)).expect("software");
        c.fan(FanCommand::Speeds([2000, 6200])).expect("speeds");
        c.fan(FanCommand::Max).expect("max");
        c.fan(FanCommand::Firmware(Profile::Performance)).expect("firmware");
        c.set_zone_colors(&[Rgb::BLACK, Rgb::WHITE, Rgb::new(1, 2, 3), Rgb::new(0xAB, 0, 0)]).expect("colours");
        c.set_backlight(200).expect("backlight");
        c.set_cpu_limit(Some(55)).expect("limit");
        c.set_cpu_limit(None).expect("no limit");
        c.set_gpu_boost(false, true).expect("boost");
        c.hold_charging(true).expect("hold");
        c.set_profile(Profile::Eco).expect("profile");
        c.set_mux(Mux::Discrete).expect("mux");
        assert_eq!(
            f.writes(),
            [
                "fan_control=software low-power",
                "fan_control=2000 6200",
                "fan_control=max",
                "fan_control=firmware performance",
                "zone_colors=000000 FFFFFF 010203 AB0000",
                "brightness=100",
                "cpu_power_limit=55",
                "cpu_power_limit=0",
                "gpu_power=0 1",
                "charge_mode=inhibit",
                "platform_profile=low-power",
                "gpu_mux_mode=1",
            ]
        );
        assert_eq!((c.profile(), c.charging_held()), (Some(Profile::Eco), Some(true)));
    }

    #[test]
    fn the_wiring_now_is_seen_on_the_connectors() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        c.set_mux(Mux::Discrete).expect("mux");
        assert_eq!((c.mux_now(), c.mux_next()), (Some(Mux::Hybrid), Some(Mux::Discrete)));
        f.set("/sys/class/drm/card2-eDP-1/status", "disconnected");
        f.set("/sys/class/drm/card1-eDP-2/status", "connected");
        assert_eq!(c.mux_now(), Some(Mux::Discrete));
    }

    #[test]
    fn hp_wmis_own_fan_control_is_switched_off_once() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        assert_eq!(c.quiet_hp_wmi(), Ok(false), "automatic already, nothing to do");
        assert!(!c.fans_taken());
        f.set("/sys/class/hwmon/hwmon6/pwm1_enable", "1");
        assert!(c.fans_taken());
        assert_eq!(c.quiet_hp_wmi(), Ok(true));
        assert_eq!(c.quiet_hp_wmi(), Ok(false));
        assert!(!c.fans_taken());
        assert_eq!(f.writes(), ["pwm1_enable=2"]);
    }

    #[test]
    fn fan_speeds_survive_renumbering() {
        let f = Fixture::new();
        f.remove(MODULE);
        let c = Controls::new(f.root());
        f.rename("/sys/class/hwmon/hwmon6", "/sys/class/hwmon/hwmon20");
        assert_eq!(c.fan_rpm(), Some([2600, 2900]));
    }

    #[test]
    fn a_failed_write_names_the_file() {
        let f = Fixture::new();
        f.remove("/sys/devices/platform/omenhub/charge_mode");
        let e = Controls::new(f.root()).hold_charging(true).expect_err("no such file");
        assert!(e.starts_with("charge_mode: "), "{e}");
    }
}
