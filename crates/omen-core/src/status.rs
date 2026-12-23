use std::fmt::Display;
use std::str::FromStr;

use crate::settings::{choices, four_colors};
use crate::{Profile, Rgb};
use crate::text::{Writer, pairs, parse_yes_no, yes_no};

choices! {
    /// Which GPU the panel is wired to.
    Mux {
        /// The integrated GPU drives the panel; the NVIDIA GPU renders on demand and can sleep.
        Hybrid = "hybrid",
        /// The NVIDIA GPU drives the panel directly.
        Discrete = "discrete",
    }
}

choices! {
    /// What the fan engine is doing, and why.
    FanState {
        /// The firmware is in charge.
        Firmware = "firmware",
        /// Following the temperature curves.
        Curve = "curve",
        /// Holding the speeds the user set.
        Manual = "manual",
        /// Full speed, by choice.
        Max = "max",
        /// Running faster than asked because the chip is hot.
        HeatFloor = "heat-floor",
        /// Full speed, forced by the thermal guard.
        Guard = "guard",
        /// Handed back to the firmware because a sensor, a fan or a write failed.
        Fallback = "fallback",
    }
}

/// What this machine lets the service control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub profile: bool,
    pub fans: bool,
    pub lighting: bool,
    pub cpu_limit: bool,
    pub gpu_boost: bool,
    pub charge: bool,
    pub mux: bool,
    /// The OMEN key, which the service can listen to.
    pub key: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuSample {
    /// °C
    pub temp: Option<u8>,
    /// Percent of the last second any kernel or shader was running.
    pub load: Option<u8>,
    pub watts: Option<f32>,
    pub watt_limit: Option<f32>,
    pub clock_mhz: Option<u16>,
    pub memory_used_mb: Option<u32>,
    pub memory_total_mb: Option<u32>,
}

/// The NVIDIA GPU, as far as it can be known without waking it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gpu {
    /// There is none, or its driver is not loaded.
    #[default]
    Absent,
    /// Powered off by runtime power management.
    Asleep,
    /// On but doing nothing. It is not being asked for values, because that would keep it on.
    Idle,
    Awake(GpuSample),
}

/// One report from the service.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The service's version.
    pub version: String,
    pub board: String,
    /// Whether the omenhub kernel module is loaded and bound.
    pub module: bool,
    /// Why the module was not loaded, as far as its loader knows.
    pub module_note: Option<String>,
    /// What can be controlled now.
    pub caps: Caps,
    /// What the firmware offers, but nobody is known to have tried on this model. None of it is
    /// used before the user allows it, and only then it is in [`Status::caps`], too.
    pub untested: Caps,
    /// The slowest and the fastest speed the fans can be told, in rpm.
    pub fan_range: Option<[u16; 2]>,
    /// The lowest and the highest limit the processor can be given, in watts.
    pub cpu_range: Option<[u8; 2]>,
    /// What the processor draws, where only the service may ask.
    pub cpu_watts: Option<f32>,
    pub profile: Option<Profile>,
    pub fan_state: Option<FanState>,
    /// The speeds the service is asking for; `None` while the firmware decides.
    pub fan_target: Option<[u16; 2]>,
    /// The speeds the fans report: CPU, GPU.
    pub fan_rpm: Option<[u16; 2]>,
    /// °C of the keyboard deck and of the air inside.
    pub chassis: Option<[u16; 2]>,
    pub gpu: Gpu,
    /// The wiring now.
    pub mux: Option<Mux>,
    /// The wiring from the next start on.
    pub mux_next: Option<Mux>,
    /// Whether the firmware is holding the battery from charging.
    pub charge_held: Option<bool>,
    /// How many zones of its own colour the keyboard has: four or one.
    pub zones: Option<u8>,
    /// Whether the keyboard is lit.
    pub lit: Option<bool>,
    /// The colours of the keyboard while omenhub leaves it alone.
    pub colors: Option<[Rgb; 4]>,
    /// Something the user should know now.
    pub alert: Option<String>,
}

impl Status {
    /// The profile whose settings count: the current one, or Balanced where there are none.
    pub fn active_profile(&self) -> Profile {
        self.profile.unwrap_or(Profile::Balanced)
    }

    pub fn to_text(&self) -> String {
        let mut w = Writer::default();
        w.put("version", &self.version);
        w.put("board", &self.board);
        w.put("module", yes_no(self.module));
        w.put_some("module.note", self.module_note.as_ref());
        let mut caps = self.caps;
        for (name, on) in caps.named() {
            w.put(format_args!("can.{name}"), yes_no(*on));
        }
        w.put("untested", self.untested.words());
        w.put_some("fan.range", self.fan_range.map(|[low, high]| format!("{low} {high}")));
        w.put_some("cpu.range", self.cpu_range.map(|[low, high]| format!("{low} {high}")));
        w.put_some("cpu.watts", self.cpu_watts.map(|v| format!("{v:.1}")));
        w.put_some("profile", self.profile);
        w.put_some("fan.state", self.fan_state);
        w.put_some("fan.target", self.fan_target.map(|t| format!("{} {}", t[0], t[1])));
        w.put_some("fan.rpm", self.fan_rpm.map(|t| format!("{} {}", t[0], t[1])));
        w.put_some("chassis", self.chassis.map(|t| format!("{} {}", t[0], t[1])));
        match &self.gpu {
            Gpu::Absent => w.put("gpu", "absent"),
            Gpu::Asleep => w.put("gpu", "asleep"),
            Gpu::Idle => w.put("gpu", "idle"),
            Gpu::Awake(g) => {
                w.put("gpu", "awake");
                w.put_some("gpu.temp", g.temp);
                w.put_some("gpu.load", g.load);
                w.put_some("gpu.watts", g.watts.map(|v| format!("{v:.1}")));
                w.put_some("gpu.watt_limit", g.watt_limit.map(|v| format!("{v:.1}")));
                w.put_some("gpu.clock", g.clock_mhz);
                w.put_some("gpu.memory_used", g.memory_used_mb);
                w.put_some("gpu.memory_total", g.memory_total_mb);
            }
        }
        w.put_some("mux", self.mux);
        w.put_some("mux.next", self.mux_next);
        w.put_some("charge.held", self.charge_held.map(yes_no));
        w.put_some("light.zones", self.zones);
        w.put_some("light.lit", self.lit.map(yes_no));
        w.put_some("light.colors", self.colors.map(|all| all.map(|c| c.to_string()).join(" ")));
        w.put_some("alert", self.alert.as_ref());
        w.finish()
    }

    /// Reads a report. Unknown keys are skipped, so an app can talk to a newer service.
    pub fn parse(text: &str) -> Result<Status, String> {
        let mut s = Status::default();
        let mut gpu = GpuSample::default();
        let mut gpu_awake = false;
        for (key, value) in pairs(text) {
            match key {
                "version" => value.clone_into(&mut s.version),
                "board" => value.clone_into(&mut s.board),
                "module" => s.module = parse_yes_no(value)?,
                "module.note" => s.module_note = Some(value.to_owned()),
                "untested" => s.untested = Caps::from_words(value),
                "fan.range" => s.fan_range = Some(two(value)?),
                "cpu.range" => s.cpu_range = Some(two(value)?),
                "cpu.watts" => s.cpu_watts = Some(number(value)?),
                "profile" => s.profile = Some(value.parse()?),
                "fan.state" => s.fan_state = Some(value.parse()?),
                "fan.target" => s.fan_target = Some(two(value)?),
                "fan.rpm" => s.fan_rpm = Some(two(value)?),
                "chassis" => s.chassis = Some(two(value)?),
                "gpu" => match value {
                    "awake" => gpu_awake = true,
                    "asleep" => s.gpu = Gpu::Asleep,
                    "idle" => s.gpu = Gpu::Idle,
                    _ => s.gpu = Gpu::Absent,
                },
                "gpu.temp" => gpu.temp = Some(number(value)?),
                "gpu.load" => gpu.load = Some(number(value)?),
                "gpu.watts" => gpu.watts = Some(number(value)?),
                "gpu.watt_limit" => gpu.watt_limit = Some(number(value)?),
                "gpu.clock" => gpu.clock_mhz = Some(number(value)?),
                "gpu.memory_used" => gpu.memory_used_mb = Some(number(value)?),
                "gpu.memory_total" => gpu.memory_total_mb = Some(number(value)?),
                "mux" => s.mux = Some(value.parse()?),
                "mux.next" => s.mux_next = Some(value.parse()?),
                "charge.held" => s.charge_held = Some(parse_yes_no(value)?),
                "light.zones" => s.zones = Some(number(value)?),
                "light.lit" => s.lit = Some(parse_yes_no(value)?),
                "light.colors" => s.colors = Some(four_colors(value)?),
                "alert" => s.alert = Some(value.to_owned()),
                _ => {
                    let mut caps = s.caps.named().into_iter();
                    if let Some((_, on)) = key.strip_prefix("can.").and_then(|can| caps.find(|(name, _)| *name == can)) {
                        *on = parse_yes_no(value)?;
                    }
                }
            }
        }
        if gpu_awake {
            s.gpu = Gpu::Awake(gpu);
        }
        Ok(s)
    }
}

impl Caps {
    /// The ones it has, by the names the kernel module knows them by.
    pub fn words(mut self) -> String {
        self.named().into_iter().filter(|(_, on)| **on).map(|(name, _)| name).collect::<Vec<_>>().join(" ")
    }

    /// The same by names for people.
    pub fn names(self) -> Vec<&'static str> {
        [
            (self.profile, "performance profile"),
            (self.fans, "fans"),
            (self.lighting, "keyboard light"),
            (self.cpu_limit, "processor limit"),
            (self.gpu_boost, "graphics power"),
            (self.charge, "charge limit"),
            (self.mux, "graphics switch"),
            (self.key, "OMEN key"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }

    /// Words nobody here knows are skipped.
    pub fn from_words(words: &str) -> Caps {
        let mut caps = Caps::default();
        for (name, on) in caps.named() {
            *on = words.split_whitespace().any(|word| word == name);
        }
        caps
    }

    /// What each is called in the text form.
    fn named(&mut self) -> [(&'static str, &mut bool); 8] {
        [
            ("profile", &mut self.profile),
            ("fans", &mut self.fans),
            ("lighting", &mut self.lighting),
            ("cpu_limit", &mut self.cpu_limit),
            ("gpu_boost", &mut self.gpu_boost),
            ("charge", &mut self.charge),
            ("mux", &mut self.mux),
            ("key", &mut self.key),
        ]
    }
}

fn number<T: FromStr>(value: &str) -> Result<T, String>
where
    T::Err: Display,
{
    value.parse().map_err(|e| format!("\"{value}\": {e}"))
}

fn two<T: FromStr>(value: &str) -> Result<[T; 2], String>
where
    T::Err: Display,
{
    let v: Result<Vec<T>, String> = value.split_whitespace().map(number).collect();
    v?.try_into().map_err(|_| format!("\"{value}\" is not two numbers"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips() {
        let full = Status {
            version: "0.1.0".into(),
            board: "8BCD".into(),
            module: true,
            module_note: Some("The kernel refused it.".into()),
            // Every one, so that none can be forgotten on the way.
            caps: Caps {
                profile: true,
                fans: true,
                lighting: true,
                cpu_limit: true,
                gpu_boost: true,
                charge: true,
                mux: true,
                key: true,
            },
            untested: Caps { fans: true, charge: true, ..Caps::default() },
            fan_range: Some([2000, 6200]),
            cpu_range: Some([30, 60]),
            cpu_watts: Some(23.4),
            profile: Some(Profile::Performance),
            fan_state: Some(FanState::HeatFloor),
            fan_target: Some([4500, 3700]),
            fan_rpm: Some([4400, 3700]),
            chassis: Some([34, 39]),
            gpu: Gpu::Awake(GpuSample { temp: Some(61), load: Some(97), watts: Some(78.2), ..GpuSample::default() }),
            mux: Some(Mux::Hybrid),
            mux_next: Some(Mux::Discrete),
            charge_held: Some(false),
            zones: Some(4),
            lit: Some(true),
            colors: Some([Rgb::new(255, 0, 0), Rgb::BLACK, Rgb::WHITE, Rgb::new(1, 2, 3)]),
            alert: Some("The CPU fan stopped".into()),
        };
        let gpu = |gpu| Status { gpu, ..Status::default() };
        for s in [Status::default(), gpu(Gpu::Asleep), gpu(Gpu::Idle), full] {
            assert_eq!(Status::parse(&s.to_text()), Ok(s));
        }
    }

    #[test]
    fn abilities_are_a_list_of_words() {
        let some = Caps { fans: true, gpu_boost: true, ..Caps::default() };
        assert_eq!(some.words(), "fans gpu_boost");
        assert_eq!(Caps::from_words("gpu_boost sensors  fans\n"), some, "words of a newer module are skipped");
        assert_eq!(Caps::from_words(""), Caps::default());
    }

    #[test]
    fn abilities_have_names_for_people() {
        let some = Caps { fans: true, gpu_boost: true, charge: true, ..Caps::default() };
        assert_eq!(some.names(), ["fans", "graphics power", "charge limit"]);
    }

    #[test]
    fn a_laptop_without_profiles_runs_like_balanced() {
        let with = |profile| Status { profile, ..Status::default() }.active_profile();
        assert_eq!((with(None), with(Some(Profile::Eco))), (Profile::Balanced, Profile::Eco));
    }

    #[test]
    fn a_newer_service_can_say_more() {
        let s = Status::parse("can.teleport = yes\nwarp = 9\ncan.fans = yes\n").expect("valid");
        assert_eq!(s.caps, Caps { fans: true, ..Caps::default() });
    }
}
