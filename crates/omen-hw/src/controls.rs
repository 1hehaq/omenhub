use std::fmt::Display;
use std::path::PathBuf;

use omen_core::{Caps, Mux, Profile, RPM_FLOOR, RPM_TOP, Rgb};

use crate::key::omen_key;
use crate::sys::{Root, number, text};

/// What omenhub's own kernel module offers.
const MODULE: &str = "/sys/devices/platform/omenhub";
const BACKLIGHT: &str = "/sys/class/leds/omenhub::kbd_backlight/brightness";
const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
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
#[derive(Clone, Debug)]
pub struct Controls {
    root: Root,
}

impl Controls {
    pub fn new(root: Root) -> Controls {
        Controls { root }
    }

    /// Whether the omenhub module is loaded and has bound to the firmware.
    pub fn has_module(&self) -> bool {
        self.root.path(MODULE).is_dir()
    }

    pub fn caps(&self) -> Caps {
        let module = |attribute: &str| self.module(attribute).exists();
        Caps {
            profile: self.profile().is_some(),
            fans: module("fan_control"),
            lighting: module("zone_colors"),
            cpu_limit: module("cpu_power_limit"),
            gpu_boost: module("gpu_power"),
            charge: module("charge_mode"),
            mux: self.root.path(MUX).exists(),
            key: omen_key(&self.root).is_some(),
        }
    }

    pub fn profile(&self) -> Option<Profile> {
        Profile::from_platform(&text(&self.root.path(PROFILE))?)
    }

    pub fn set_profile(&self, profile: Profile) -> Result<(), String> {
        self.write(PROFILE, profile.platform())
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
        let word = match command {
            FanCommand::Firmware(profile) => format!("firmware {}", profile.platform()),
            FanCommand::Software(profile) => format!("software {}", profile.platform()),
            FanCommand::Max => "max".to_owned(),
            FanCommand::Speeds(speeds) => {
                if let Some(bad) = speeds.iter().find(|s| !(RPM_FLOOR..=RPM_TOP).contains(s)) {
                    return Err(format!("{bad} rpm is outside {RPM_FLOOR}–{RPM_TOP} rpm"));
                }
                format!("{} {}", speeds[0], speeds[1])
            }
        };
        self.write_module("fan_control", word)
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
        self.write_module("zone_colors", words.join(" "))
    }

    /// Keyboard brightness, 0 to 100.
    pub fn backlight(&self) -> Option<u8> {
        number(&self.root.path(BACKLIGHT))
    }

    pub fn set_backlight(&self, percent: u8) -> Result<(), String> {
        self.write(BACKLIGHT, percent.min(100))
    }

    /// `None` gives the decision back to the firmware.
    pub fn set_cpu_limit(&self, watts: Option<u8>) -> Result<(), String> {
        self.write_module("cpu_power_limit", watts.unwrap_or(0))
    }

    /// The limit that was asked for last. The firmware does not tell its own.
    pub fn cpu_limit(&self) -> Option<u8> {
        number(&self.module("cpu_power_limit")).filter(|&watts| watts > 0)
    }

    /// The GPU's cTGP and Dynamic Boost switches.
    pub fn gpu_boost(&self) -> Option<(bool, bool)> {
        pair(&text(&self.module("gpu_power"))?).map(|[ctgp, ppab]| (ctgp > 0, ppab > 0))
    }

    pub fn set_gpu_boost(&self, ctgp: bool, ppab: bool) -> Result<(), String> {
        self.write_module("gpu_power", format_args!("{} {}", u8::from(ctgp), u8::from(ppab)))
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
        self.write_module("charge_mode", if hold { "inhibit" } else { "auto" })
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
            let vendor = text(&self.root.path(&format!("/sys/class/drm/{card}/device/vendor")))?;
            Some(if vendor == "0x10de" { Mux::Discrete } else { Mux::Hybrid })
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

    fn write_module(&self, attribute: &str, value: impl Display) -> Result<(), String> {
        self.root.write(&self.module(attribute), value)
    }

    fn write(&self, path: &str, value: impl Display) -> Result<(), String> {
        self.root.write(&self.root.path(path), value)
    }
}

fn pair(s: &str) -> Option<[u16; 2]> {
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
        let all = Caps {
            profile: true,
            fans: true,
            lighting: true,
            cpu_limit: true,
            gpu_boost: true,
            charge: true,
            mux: true,
            key: false,
        };
        assert_eq!(c.caps(), all);
        assert_eq!(c.zone_colors(), Some(vec![Rgb::new(0xFF, 0, 0); 4]));
        assert_eq!(c.backlight(), Some(100));
        assert_eq!(c.chassis_temps(), Some([34, 39]));
        assert_eq!(c.charging_held(), Some(false));
        assert_eq!((c.cpu_limit(), c.gpu_boost()), (None, Some((false, true))));
        assert_eq!((c.mux_now(), c.mux_next()), (Some(Mux::Hybrid), Some(Mux::Hybrid)));
    }

    #[test]
    fn speeds_below_the_floor_are_refused() {
        let f = Fixture::new();
        let c = Controls::new(f.root());
        for speeds in [[0, 3000], [3000, 1999], [6300, 3000]] {
            assert!(c.fan(FanCommand::Speeds(speeds)).is_err(), "{speeds:?} was written");
        }
        assert_eq!(f.writes(), Vec::<String>::new());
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
