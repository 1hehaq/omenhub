use std::ops::RangeInclusive;
use std::str::FromStr;

use crate::text::{Writer, pairs, parse_yes_no, yes_no};
use crate::{Curve, FAN_RANGE, RPM_FLOOR, RPM_LIMIT, Rgb, Status};

/// Limits that make sense for some laptop's processor, in watts. Those of the one at hand are in
/// [`Status::cpu_range`].
const CPU_LIMIT_WATTS: RangeInclusive<u8> = 5..=250;

/// Where charging may be told to stop, in percent.
pub const CHARGE_LIMIT: RangeInclusive<u8> = 50..=95;

/// Gives a plain enum its text form, its list of values and the reverse lookup.
macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $id:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($(#[$vdoc])* $variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The word used in files, on the socket and on the command line.
            pub const fn id(self) -> &'static str {
                match self { $($name::$variant => $id),+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.id())
            }
        }

        impl FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<$name, String> {
                $name::ALL.iter().copied().find(|v| v.id() == s).ok_or_else(|| {
                    let known: Vec<&str> = $name::ALL.iter().map(|v| v.id()).collect();
                    format!("\"{s}\" is not one of {}", known.join(", "))
                })
            }
        }
    };
}
pub(crate) use choices;

choices! {
    /// The firmware's thermal profiles, by the names OMEN Gaming Hub gives them.
    Profile {
        Eco = "eco",
        Balanced = "balanced",
        Performance = "performance",
    }
}

impl Profile {
    /// The kernel's names for it. Every laptop has one of them, and the first it has fits best.
    const fn names(self) -> &'static [&'static str] {
        match self {
            Profile::Eco => &["low-power", "quiet", "cool"],
            Profile::Balanced => &["balanced"],
            Profile::Performance => &["performance"],
        }
    }

    /// The name on this laptop, out of those in `/sys/firmware/acpi/platform_profile_choices`.
    pub fn platform(self, choices: &str) -> Option<&'static str> {
        self.names().iter().copied().find(|name| choices.split_whitespace().any(|c| c == *name))
    }

    /// The GPU switches, cTGP and PPAB, that the `hp-wmi` driver sets along with this profile.
    pub const fn gpu_levels(self) -> (bool, bool) {
        match self {
            Profile::Eco => (false, false),
            Profile::Balanced => (false, true),
            Profile::Performance => (true, true),
        }
    }

    pub fn from_platform(s: &str) -> Option<Profile> {
        Profile::ALL.iter().copied().find(|p| p.names().contains(&s))
    }
}

choices! {
    /// Who decides how fast the fans turn.
    FanMode {
        /// The firmware.
        Auto = "auto",
        /// The service, from temperature curves.
        Curve = "curve",
        /// The user: fixed speeds.
        Manual = "manual",
        /// Everything the fans have.
        Max = "max",
    }
}

choices! {
    /// Extra power for the NVIDIA GPU, on top of its base limit.
    GpuBoost {
        /// Whatever the performance profile sets.
        Profile = "profile",
        /// None.
        Base = "base",
        /// Dynamic Boost: spare CPU budget moves to the GPU (PPAB).
        Dynamic = "dynamic",
        /// Dynamic Boost and the raised configurable limit (cTGP).
        Max = "max",
    }
}

impl GpuBoost {
    /// `(cTGP, PPAB)` for the firmware, or `None` to leave the profile's own choice.
    pub const fn levels(self) -> Option<(bool, bool)> {
        match self {
            GpuBoost::Profile => None,
            GpuBoost::Base => Some((false, false)),
            GpuBoost::Dynamic => Some((false, true)),
            GpuBoost::Max => Some((true, true)),
        }
    }
}

choices! {
    /// What the keyboard backlight does over time.
    Effect {
        Static = "static",
        Breathing = "breathing",
        Cycle = "cycle",
        Wave = "wave",
        /// Follows the CPU temperature from blue to red.
        Temperature = "temperature",
    }
}

choices! {
    /// The keyboard's lighting zones, in the order the firmware stores them.
    Zone {
        Right = "right",
        Centre = "centre",
        Left = "left",
        Wasd = "wasd",
    }
}

/// How the machine runs in one performance profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tuning {
    pub fan_mode: FanMode,
    pub cpu_curve: Curve,
    pub gpu_curve: Curve,
    /// Fixed speeds for [`FanMode::Manual`]: CPU fan, GPU fan.
    pub manual: [u16; 2],
    /// Package limit in watts; `None` leaves the firmware's own.
    pub cpu_limit: Option<u8>,
    pub gpu_boost: GpuBoost,
}

impl Tuning {
    /// What a profile comes with, for fans that reach `top` rpm.
    pub fn builtin(profile: Profile, top: u16) -> Tuning {
        let (cpu_curve, gpu_curve, manual) = match profile {
            Profile::Eco => (
                Curve::builtin(&[(45, 2000), (60, 2500), (72, 3400), (82, 4600), (90, 5600), (95, 6200)]),
                Curve::builtin(&[(45, 2000), (55, 2500), (66, 3600), (76, 4800), (82, 5700), (87, 6200)]),
                2500,
            ),
            Profile::Balanced => (
                Curve::builtin(&[(45, 2200), (55, 2800), (65, 3600), (75, 4600), (85, 5600), (92, 6200)]),
                Curve::builtin(&[(45, 2200), (55, 2900), (65, 3900), (74, 4900), (81, 5800), (86, 6200)]),
                3500,
            ),
            Profile::Performance => (
                Curve::builtin(&[(40, 2600), (55, 3400), (65, 4300), (75, 5300), (85, 6200)]),
                Curve::builtin(&[(40, 2600), (55, 3600), (65, 4700), (74, 5700), (80, 6200)]),
                4500,
            ),
        };
        Tuning {
            fan_mode: FanMode::Auto,
            cpu_curve: cpu_curve.stretched(FAN_RANGE[1], top),
            gpu_curve: gpu_curve.stretched(FAN_RANGE[1], top),
            manual: [top.min(manual); 2],
            cpu_limit: None,
            gpu_boost: GpuBoost::Profile,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lighting {
    /// Whether the keyboard follows omenhub at all. Until someone changes the light here, the one
    /// the firmware remembers is left alone.
    pub control: bool,
    /// Whether it is lit. The rest is kept for when it is again.
    pub on: bool,
    pub effect: Effect,
    /// In [`Zone`] order.
    pub colors: [Rgb; 4],
    /// 0 to 100
    pub brightness: u8,
    /// 1 (slowest) to 10.
    pub speed: u8,
    /// Runs the wave from right to left.
    pub reverse: bool,
}

impl Default for Lighting {
    fn default() -> Lighting {
        Lighting {
            control: false,
            on: true,
            effect: Effect::Static,
            colors: [Rgb::new(0xFF, 0x14, 0x2D); 4],
            brightness: 100,
            speed: 5,
            reverse: false,
        }
    }
}

impl Lighting {
    /// How bright the keyboard is, 0 being dark.
    pub fn level(&self) -> u8 {
        if self.on { self.brightness } else { 0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    /// Stop charging here, in percent. `None` charges fully.
    pub limit: Option<u8>,
}

/// Profiles to switch to when the charger is plugged in or pulled out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Automation {
    pub on_ac: Option<Profile>,
    pub on_battery: Option<Profile>,
}

/// Everything omenhub remembers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// One per [`Profile`], in its order.
    pub profiles: [Tuning; 3],
    pub lighting: Lighting,
    pub battery: Battery,
    pub automation: Automation,
    /// Whether Wi-Fi adapters sleep between packets. `None` leaves that to the system.
    pub wifi_saving: Option<bool>,
    /// Whether to use the controls in [`Status::untested`] all the same.
    pub untested: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            profiles: [Profile::Eco, Profile::Balanced, Profile::Performance].map(|p| Tuning::builtin(p, FAN_RANGE[1])),
            lighting: Lighting::default(),
            battery: Battery::default(),
            automation: Automation::default(),
            wifi_saving: None,
            untested: false,
        }
    }
}

impl Settings {
    pub fn tuning(&self, profile: Profile) -> &Tuning {
        &self.profiles[profile as usize]
    }

    pub fn tuning_mut(&mut self, profile: Profile) -> &mut Tuning {
        &mut self.profiles[profile as usize]
    }

    /// The keyboard's light as it is, whoever lit it. A change to it starts from here.
    pub fn light_now(&self, status: &Status) -> Lighting {
        if self.lighting.control {
            return self.lighting;
        }
        let colors = status.colors.filter(|c| *c != [Rgb::BLACK; 4]).unwrap_or(self.lighting.colors);
        Lighting { on: status.lit.unwrap_or(true), colors, ..Lighting::default() }
    }

    /// Whether this laptop's fans and processor can do all of it. The error names what they cannot.
    pub fn check(&self, status: &Status) -> Result<(), String> {
        for &p in Profile::ALL {
            let t = self.tuning(p);
            let speeds = |c: &Curve| c.points().iter().map(|p| p.rpm).collect();
            let all: [(&str, Vec<u16>); 3] =
                [("cpu", speeds(&t.cpu_curve)), ("gpu", speeds(&t.gpu_curve)), ("manual", t.manual.to_vec())];
            for (key, speeds) in all {
                for rpm in speeds {
                    allowed(rpm, status.fan_range, " rpm").map_err(|e| format!("{p}.fan.{key}: {e}"))?;
                }
            }
            if let Some(watts) = t.cpu_limit {
                allowed(watts, status.cpu_range, " W").map_err(|e| format!("{p}.cpu.limit: {e}"))?;
            }
        }
        Ok(())
    }

    /// Brings settings from another laptop, or from before anything was known about this one, to
    /// what its fans and its processor can do.
    pub fn fit(&mut self, status: &Status) {
        for &p in Profile::ALL {
            let t = self.tuning_mut(p);
            if let Some(range) = status.fan_range {
                let (usual, own) = (Tuning::builtin(p, FAN_RANGE[1]), Tuning::builtin(p, range[1]));
                let fit = |c: &Curve, usual: &Curve, own: Curve| if c == usual { own } else { c.within(range) };
                t.cpu_curve = fit(&t.cpu_curve, &usual.cpu_curve, own.cpu_curve);
                t.gpu_curve = fit(&t.gpu_curve, &usual.gpu_curve, own.gpu_curve);
                t.manual = t.manual.map(|rpm| rpm.max(range[0]).min(range[1]));
            }
            if let Some([least, most]) = status.cpu_range {
                t.cpu_limit = t.cpu_limit.map(|watts| watts.max(least).min(most));
            }
        }
    }

    /// Reads a document. Keys it does not have keep their defaults and keys it does not know are
    /// skipped, so files survive version changes; a value out of range is an error naming its key.
    pub fn parse(text: &str) -> Result<Settings, String> {
        let mut s = Settings::default();
        for (key, value) in pairs(text) {
            let named = |e: String| format!("{key}: {e}");
            if let Some((profile, rest)) = key.split_once('.')
                && let Ok(profile) = profile.parse::<Profile>()
            {
                tuning_key(s.tuning_mut(profile), rest, value).map_err(named)?;
                continue;
            }
            match key {
                "light.control" => s.lighting.control = parse_yes_no(value).map_err(named)?,
                "light.on" => s.lighting.on = parse_yes_no(value).map_err(named)?,
                "light.effect" => s.lighting.effect = value.parse().map_err(named)?,
                "light.colors" => s.lighting.colors = four_colors(value).map_err(named)?,
                "light.brightness" => s.lighting.brightness = in_range(value, 0..=100, "%").map_err(named)?,
                "light.speed" => s.lighting.speed = in_range(value, 1..=10, "").map_err(named)?,
                "light.reverse" => s.lighting.reverse = parse_yes_no(value).map_err(named)?,
                "battery.limit" => s.battery.limit = optional(value, "off", |v| in_range(v, CHARGE_LIMIT, " %")).map_err(named)?,
                "auto.ac" => s.automation.on_ac = optional(value, "off", str::parse).map_err(named)?,
                "auto.battery" => s.automation.on_battery = optional(value, "off", str::parse).map_err(named)?,
                "wifi.saving" => s.wifi_saving = optional(value, "system", parse_yes_no).map_err(named)?,
                "untested.allow" => s.untested = parse_yes_no(value).map_err(named)?,
                _ => {}
            }
        }
        Ok(s)
    }

    pub fn to_text(&self) -> String {
        let mut w = Writer::default();
        w.comment("omenhub settings, written by omenhubd");
        for &p in Profile::ALL {
            let t = self.tuning(p);
            w.put(format_args!("{p}.fan.mode"), t.fan_mode);
            w.put(format_args!("{p}.fan.cpu"), &t.cpu_curve);
            w.put(format_args!("{p}.fan.gpu"), &t.gpu_curve);
            w.put(format_args!("{p}.fan.manual"), format_args!("{} {}", t.manual[0], t.manual[1]));
            w.put(format_args!("{p}.cpu.limit"), or_word(t.cpu_limit, "default"));
            w.put(format_args!("{p}.gpu.boost"), t.gpu_boost);
        }
        let l = &self.lighting;
        w.put("light.control", yes_no(l.control));
        w.put("light.on", yes_no(l.on));
        w.put("light.effect", l.effect);
        w.put("light.colors", l.colors.map(|c| c.to_string()).join(" "));
        w.put("light.brightness", l.brightness);
        w.put("light.speed", l.speed);
        w.put("light.reverse", yes_no(l.reverse));
        w.put("battery.limit", or_word(self.battery.limit, "off"));
        w.put("auto.ac", or_word(self.automation.on_ac, "off"));
        w.put("auto.battery", or_word(self.automation.on_battery, "off"));
        w.put("wifi.saving", or_word(self.wifi_saving.map(yes_no), "system"));
        w.put("untested.allow", yes_no(self.untested));
        w.finish()
    }
}

fn tuning_key(t: &mut Tuning, key: &str, value: &str) -> Result<(), String> {
    match key {
        "fan.mode" => t.fan_mode = value.parse()?,
        "fan.cpu" => t.cpu_curve = value.parse()?,
        "fan.gpu" => t.gpu_curve = value.parse()?,
        "fan.manual" => {
            let speeds: Result<Vec<u16>, String> =
                value.split_whitespace().map(|v| in_range(v, RPM_FLOOR..=RPM_LIMIT, " rpm")).collect();
            t.manual = speeds?.try_into().map_err(|_| format!("\"{value}\" is not two speeds"))?;
        }
        "cpu.limit" => t.cpu_limit = optional(value, "default", |v| in_range(v, CPU_LIMIT_WATTS, " W"))?,
        "gpu.boost" => t.gpu_boost = value.parse()?,
        _ => {}
    }
    Ok(())
}

pub(crate) fn four_colors(value: &str) -> Result<[Rgb; 4], String> {
    let colors: Result<Vec<Rgb>, String> = value.split_whitespace().map(str::parse).collect();
    colors?.try_into().map_err(|c: Vec<Rgb>| format!("{} colours for four zones", c.len()))
}

fn in_range<T>(value: &str, range: RangeInclusive<T>, unit: &str) -> Result<T, String>
where
    T: FromStr + PartialOrd + std::fmt::Display,
{
    let v: T = value.parse().map_err(|_| format!("\"{value}\" is not a number"))?;
    if range.contains(&v) { Ok(v) } else { Err(format!("{v}{unit} is outside {}–{}{unit}", range.start(), range.end())) }
}

/// Whether a value is in the range this laptop has, if that is known.
fn allowed<T: PartialOrd + std::fmt::Display>(v: T, range: Option<[T; 2]>, unit: &str) -> Result<(), String> {
    match range {
        Some([low, high]) if v < low || v > high => Err(format!("{v}{unit} is outside {low}–{high}{unit}")),
        _ => Ok(()),
    }
}

fn optional<T>(value: &str, none: &str, parse: impl Fn(&str) -> Result<T, String>) -> Result<Option<T>, String> {
    if value == none { Ok(None) } else { parse(value).map(Some) }
}

fn or_word(value: Option<impl ToString>, none: &str) -> String {
    value.map_or_else(|| none.to_owned(), |v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed() -> Settings {
        let mut s = Settings::default();
        let t = s.tuning_mut(Profile::Performance);
        t.fan_mode = FanMode::Curve;
        t.cpu_curve = "40:2500 90:6200".parse().expect("curve");
        t.manual = [2100, 6200];
        t.cpu_limit = Some(55);
        t.gpu_boost = GpuBoost::Max;
        s.lighting = Lighting {
            control: true,
            on: false,
            effect: Effect::Wave,
            colors: [Rgb::new(1, 2, 3), Rgb::WHITE, Rgb::BLACK, Rgb::new(9, 8, 7)],
            brightness: 40,
            speed: 9,
            reverse: true,
        };
        s.battery.limit = Some(80);
        s.automation.on_battery = Some(Profile::Eco);
        s.wifi_saving = Some(false);
        s.untested = true;
        s
    }

    #[test]
    fn settings_round_trip() {
        let mut released = changed();
        released.lighting.control = false;
        for s in [Settings::default(), changed(), released] {
            assert_eq!(Settings::parse(&s.to_text()), Ok(s));
        }
    }

    #[test]
    fn missing_keys_take_defaults() {
        assert_eq!(Settings::parse(""), Ok(Settings::default()));
        let s = Settings::parse("battery.limit = 70").expect("valid");
        assert_eq!(s.battery.limit, Some(70));
        assert_eq!(s.profiles, Settings::default().profiles);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let text = "eco.fan.colour = blue\nfuture.thing = 9\nturbo.fan.mode = max\n";
        assert_eq!(Settings::parse(text), Ok(Settings::default()));
    }

    #[test]
    fn a_senseless_cpu_limit_is_refused() {
        for (value, good) in [("4", false), ("5", true), ("250", true), ("251", false), ("0", false), ("-1", false)] {
            let parsed = Settings::parse(&format!("eco.cpu.limit = {value}"));
            assert_eq!(parsed.is_ok(), good, "{value} W gave {parsed:?}");
        }
        assert_eq!(Settings::parse("eco.cpu.limit = default"), Ok(Settings::default()));
        assert_eq!(
            Settings::parse("eco.cpu.limit = 251").expect_err("too high"),
            "eco.cpu.limit: 251 W is outside 5–250 W"
        );
    }

    #[test]
    fn what_this_laptop_cannot_do_is_refused_by_name() {
        let small = Status { fan_range: Some([2000, 5500]), cpu_range: Some([15, 45]), ..Status::default() };
        assert!(Settings::default().check(&small).is_err(), "the usual curves are too fast for these fans");
        let mut fitting = Settings::default();
        fitting.fit(&small);
        for (line, why) in [
            ("eco.fan.cpu = 40:2000 90:5500", None),
            ("eco.fan.manual = 2000 5500", None),
            ("eco.cpu.limit = 45", None),
            ("eco.fan.cpu = 40:2000 90:5600", Some("eco.fan.cpu: 5600 rpm is outside 2000–5500 rpm")),
            ("balanced.fan.gpu = 40:2000 90:9000", Some("balanced.fan.gpu: 9000 rpm is outside 2000–5500 rpm")),
            ("performance.fan.manual = 3000 5501", Some("performance.fan.manual: 5501 rpm is outside 2000–5500 rpm")),
            ("eco.cpu.limit = 46", Some("eco.cpu.limit: 46 W is outside 15–45 W")),
        ] {
            let changed = Settings::parse(&(fitting.to_text() + line)).expect(line);
            assert_eq!(changed.check(&small).err().as_deref(), why, "{line}");
        }
        // Without its module nothing is known about a laptop, and its settings still are its own.
        let far = Settings::parse("eco.fan.manual = 9000 9000\neco.cpu.limit = 200").expect("valid");
        assert_eq!(far.check(&Status::default()), Ok(()));
    }

    #[test]
    fn settings_are_made_to_fit_the_laptop() {
        let small = Status { fan_range: Some([2000, 5500]), cpu_range: Some([15, 45]), ..Status::default() };
        let mut s = changed();
        s.fit(&small);
        assert_eq!(s.check(&small), Ok(()));
        let t = s.tuning(Profile::Performance);
        assert_eq!((t.cpu_curve.to_string().as_str(), t.manual, t.cpu_limit), ("40:2500 90:5500", [2100, 5500], Some(45)));
        // A curve nobody changed is the one for these fans, and not the usual one cut off.
        assert_eq!(t.gpu_curve, Tuning::builtin(Profile::Performance, 5500).gpu_curve);
        assert_eq!(s.tuning(Profile::Eco), &Tuning::builtin(Profile::Eco, 5500));

        let big = Status { fan_range: Some([2000, 7000]), cpu_range: Some([30, 120]), ..Status::default() };
        let mut s = changed();
        s.fit(&big);
        assert_eq!(s.tuning(Profile::Eco).cpu_curve, Tuning::builtin(Profile::Eco, 7000).cpu_curve);
        assert_eq!(s.tuning(Profile::Performance).cpu_curve, changed().tuning(Profile::Performance).cpu_curve);

        let mut s = changed();
        s.fit(&Status::default());
        assert_eq!(s, changed(), "nothing is known, so nothing changes");
    }

    #[test]
    fn unsafe_or_broken_values_are_refused() {
        for text in [
            "eco.fan.manual = 0 3000",
            "eco.fan.manual = 3000",
            "eco.fan.manual = 3000 3000 3000",
            "balanced.fan.cpu = 40:0 90:6200",
            "performance.fan.mode = off",
            "battery.limit = 49",
            "battery.limit = 100",
            "light.colors = FF0000",
            "light.speed = 0",
            "light.brightness = 101",
            "auto.ac = turbo",
            "wifi.saving = maybe",
        ] {
            assert!(Settings::parse(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn wifi_sleeps_as_the_system_likes_until_somebody_decides() {
        for (value, saving) in [("system", None), ("yes", Some(true)), ("no", Some(false))] {
            assert_eq!(Settings::parse(&format!("wifi.saving = {value}")).map(|s| s.wifi_saving), Ok(saving));
        }
        assert_eq!(Settings::default().wifi_saving, None);
    }

    #[test]
    fn built_in_tunings_obey_their_own_rules_whatever_the_fans_reach() {
        for (&p, top) in Profile::ALL.iter().flat_map(|p| [3000, 4500, 5500, 6200, 6300, 7000].map(|top| (p, top))) {
            let t = Tuning::builtin(p, top);
            for c in [t.cpu_curve, t.gpu_curve] {
                assert_eq!(c.points().last().map(|p| p.rpm), Some(top), "all the fans have, once it is hot");
                assert_eq!(Curve::new(c.points().to_vec()), Ok(c));
            }
            assert!(t.manual.iter().all(|m| (RPM_FLOOR..=top).contains(m)));
        }
        assert_eq!(Settings::default().profiles[1].cpu_curve.to_string(), "45:2200 55:2800 65:3600 75:4600 85:5600 92:6200");
    }

    #[test]
    fn the_keyboard_is_left_alone_until_asked() {
        let s = Settings::parse("light.effect = wave").expect("valid");
        assert!(!s.lighting.control, "only light.control = yes hands the keyboard over");
        assert!(s.lighting.on, "files from before there was a switch");
    }

    #[test]
    fn the_light_is_what_the_keyboard_shows_until_omenhub_has_it() {
        let red = [Rgb::new(255, 0, 0); 4];
        let shown = Status { lit: Some(false), colors: Some(red), ..Status::default() };
        let mut s = changed();
        assert_eq!(s.light_now(&shown), s.lighting);
        s.lighting.control = false;
        let light = s.light_now(&shown);
        assert_eq!((light.on, light.colors, light.effect), (false, red, Effect::Static));
        assert_eq!(light.level(), 0);
        // A keyboard whose colours are all black is off for good, and looks broken when it is switched on.
        let black = Status { lit: Some(true), colors: Some([Rgb::BLACK; 4]), ..Status::default() };
        assert_eq!(s.light_now(&black).colors, s.lighting.colors);
    }

    #[test]
    fn each_laptop_has_its_own_names_for_the_profiles() {
        // As `hp-wmi` offers them on newer OMENs, on Victus, on older OMENs and on other laptops.
        for (choices, eco) in [
            ("low-power balanced performance", "low-power"),
            ("quiet balanced performance", "quiet"),
            ("cool balanced performance", "cool"),
            ("cool quiet balanced performance", "quiet"),
        ] {
            assert_eq!(Profile::Eco.platform(choices), Some(eco), "{choices}");
            for &p in Profile::ALL {
                assert_eq!(p.platform(choices).and_then(Profile::from_platform), Some(p), "{choices}");
            }
        }
        assert_eq!(Profile::Eco.platform("balanced performance"), None);
        assert_eq!(Profile::from_platform("cool"), Some(Profile::Eco));
        assert_eq!(Profile::from_platform("custom"), None, "drivers that disagree");
    }
}
