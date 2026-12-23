//! The latest reading as the pages show it: words for people and levels for meters.

use omen_core::{FAN_RANGE, Gpu, GpuSample};
use omen_hw::{Battery, Charge, Sample};
use rune::{El, Live, LiveText, TextStyle, text};

use crate::history::{Row, Series};
use crate::theme::Heat;

/// What stands where a number is not known.
pub const UNKNOWN: &str = "–";

/// Where a temperature starts to matter, in °C: warm, then hot. The processor's own limit is 100,
/// the GPU slows itself down from 87.
pub const CPU_HEAT: (f32, f32) = (80.0, 92.0);
pub const GPU_HEAT: (f32, f32) = (75.0, 84.0);

/// The latest from the sensors and the service.
#[derive(Clone, Debug, Default)]
pub struct Now {
    pub sample: Sample,
    pub fan_rpm: Option<[u16; 2]>,
    /// How fast the fans can turn.
    pub fan_top: Option<u16>,
    pub gpu: Gpu,
    pub chassis: Option<[u16; 2]>,
    /// The connection in use, and how long the router takes to answer, in ms. Only known while the
    /// page about them is open.
    pub link: Option<Link>,
    pub delay: Option<f32>,
}

/// What limits a connection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    /// The signal, from 0 to 1.
    Air(f32),
    /// How much a cable carries, in Mbit/s.
    Cable(u32),
}

impl Now {
    pub fn gpu_sample(&self) -> GpuSample {
        match self.gpu {
            Gpu::Awake(sample) => sample,
            _ => GpuSample::default(),
        }
    }

    pub fn cpu_heat(&self) -> Heat {
        Heat::of(self.sample.cpu_temp, CPU_HEAT.0, CPU_HEAT.1)
    }

    pub fn gpu_heat(&self) -> Heat {
        Heat::of(self.gpu_sample().temp.map(f32::from), GPU_HEAT.0, GPU_HEAT.1)
    }

    /// What the charts keep of this moment.
    pub fn row(&self, at: f64) -> Row {
        let s = &self.sample;
        let g = self.gpu_sample();
        let mut row = Row::new(at);
        row.set(Series::CpuTemp, s.cpu_temp);
        row.set(Series::GpuTemp, g.temp.map(f32::from));
        row.set(Series::CpuLoad, s.cpu_load);
        row.set(Series::GpuLoad, g.load.map(|l| f32::from(l) / 100.0));
        row.set(Series::CpuWatts, s.package_watts);
        row.set(Series::GpuWatts, g.watts);
        row.set(Series::CpuFan, self.fan_rpm.map(|f| f[0].into()));
        row.set(Series::GpuFan, self.fan_rpm.map(|f| f[1].into()));
        row.set(Series::Memory, Level::Memory.of(self));
        row.set(Series::DiskRead, s.disk.map(|r| r.input as f32));
        row.set(Series::DiskWrite, s.disk.map(|r| r.output as f32));
        row.set(Series::NetDown, s.net.map(|r| r.input as f32));
        row.set(Series::NetUp, s.net.map(|r| r.output as f32));
        row.set(Series::Delay, self.delay);
        let flow = s.battery.and_then(|b| b.watts.map(|w| if b.charge == Charge::Discharging { -w } else { w }));
        row.set(Series::BatteryWatts, flow);
        row
    }

    fn core_mhz(&self) -> Option<u16> {
        self.sample.cores.iter().filter_map(|c| c.mhz).max()
    }

    fn battery<T>(&self, f: impl FnOnce(&Battery) -> Option<T>) -> Option<T> {
        self.sample.battery.as_ref().and_then(f)
    }
}

/// How the user likes to read temperatures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Degrees {
    #[default]
    Celsius,
    Fahrenheit,
}

impl Degrees {
    pub const ALL: [Degrees; 2] = [Degrees::Celsius, Degrees::Fahrenheit];

    pub fn id(self) -> &'static str {
        match self {
            Degrees::Celsius => "celsius",
            Degrees::Fahrenheit => "fahrenheit",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Degrees::Celsius => "°C",
            Degrees::Fahrenheit => "°F",
        }
    }

    pub fn of(self, celsius: f32) -> f32 {
        match self {
            Degrees::Celsius => celsius,
            Degrees::Fahrenheit => celsius * 1.8 + 32.0,
        }
    }

    pub fn show(self, celsius: f32) -> String {
        format!("{:.0} {}", self.of(celsius), self.unit())
    }
}

macro_rules! listed {
    ($(#[$doc:meta])* $name:ident, $count:ident: $($item:ident),+ $(,)?) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($item),+ }
        impl $name { const ALL: &'static [$name] = &[$($name::$item),+]; }
        const $count: usize = $name::ALL.len();
    };
}

listed! {
    /// Something shown as text that changes with every reading.
    Value, VALUES:
    CpuTemp, CpuLoad, CpuClock, CpuWatts,
    GpuTemp, GpuLoad, GpuClock, GpuWatts, GpuMemory, GpuWattLimit,
    IgpuTemp, IgpuLoad, IgpuClock,
    CpuFan, GpuFan, FanPercent,
    MemoryUsed, MemoryPercent, SwapUsed,
    DiskRead, DiskWrite, NetDown, NetUp,
    SsdTemp, WifiTemp, MemoryTemp, DeckTemp, AirTemp,
    BatteryPercent, BatteryWatts, BatteryVolts, BatteryEnergy, BatteryHealth,
    LinkPercent,
}

listed! {
    /// Something shown as a part of a whole, from 0 to 1.
    Level, LEVELS:
    CpuTemp, CpuLoad, GpuTemp, GpuLoad, GpuMemory, IgpuLoad, CpuFan, GpuFan, Fans, Memory, Battery, BatteryHealth, Link,
}

const GB: f32 = 1024.0 * 1024.0 * 1024.0;

fn or_unknown(value: Option<String>) -> String {
    value.unwrap_or_else(|| UNKNOWN.to_owned())
}

fn whole(value: Option<impl Into<f32>>) -> Option<String> {
    value.map(|v| format!("{:.0}", v.into()))
}

fn percent(value: Option<f32>) -> Option<String> {
    whole(value.map(|v| v * 100.0))
}

fn gigahertz(mhz: Option<u16>) -> Option<String> {
    mhz.map(|m| format!("{:.1}", f32::from(m) / 1000.0))
}

/// Watts to one decimal while that says something.
pub fn watts(value: Option<f32>) -> Option<String> {
    value.map(|w| if w.abs() < 9.95 { format!("{w:.1}") } else { format!("{w:.0}") })
}

/// "1.4 MB/s", with as many digits as can be read at a glance.
pub fn rate(bytes: f32) -> String {
    let (value, unit) = match bytes {
        b if b < 1e3 => return format!("{b:.0} B/s"),
        b if b < 1e6 => (b / 1e3, "kB/s"),
        b if b < 1e9 => (b / 1e6, "MB/s"),
        b => (b / 1e9, "GB/s"),
    };
    if value < 9.95 { format!("{value:.1} {unit}") } else { format!("{value:.0} {unit}") }
}

impl Value {
    fn show(self, now: &Now, degrees: Degrees) -> String {
        let s = &now.sample;
        let g = now.gpu_sample();
        let igpu = s.igpu.unwrap_or_default();
        let temp = |t: Option<f32>| whole(t.map(|t| degrees.of(t)));
        let chassis = |i: usize| temp(now.chassis.map(|c| f32::from(c[i])));
        or_unknown(match self {
            Value::CpuTemp => temp(s.cpu_temp),
            Value::CpuLoad => percent(s.cpu_load),
            Value::CpuClock => gigahertz(now.core_mhz()),
            Value::CpuWatts => watts(s.package_watts),
            Value::GpuTemp => temp(g.temp.map(f32::from)),
            Value::GpuLoad => whole(g.load),
            Value::GpuClock => gigahertz(g.clock_mhz),
            Value::GpuWatts => watts(g.watts),
            Value::GpuWattLimit => watts(g.watt_limit),
            Value::GpuMemory => g.memory_used_mb.map(|m| format!("{:.1}", m as f32 / 1024.0)),
            Value::IgpuTemp => temp(igpu.temp),
            Value::IgpuLoad => percent(igpu.load),
            Value::IgpuClock => gigahertz(igpu.mhz),
            Value::CpuFan => now.fan_rpm.map(|f| f[0].to_string()),
            Value::GpuFan => now.fan_rpm.map(|f| f[1].to_string()),
            Value::FanPercent => percent(Level::Fans.of(now)),
            Value::MemoryUsed => s.memory.map(|m| format!("{:.1}", m.used as f32 / GB)),
            Value::MemoryPercent => percent(Level::Memory.of(now)),
            Value::SwapUsed => s.memory.map(|m| format!("{:.1}", m.swap_used as f32 / GB)),
            Value::DiskRead => s.disk.map(|r| rate(r.input as f32)),
            Value::DiskWrite => s.disk.map(|r| rate(r.output as f32)),
            Value::NetDown => s.net.map(|r| rate(r.input as f32)),
            Value::NetUp => s.net.map(|r| rate(r.output as f32)),
            Value::SsdTemp => temp(s.temperatures.ssd),
            Value::WifiTemp => temp(s.temperatures.wifi),
            Value::MemoryTemp => temp(s.temperatures.memory.iter().copied().reduce(f32::max)),
            Value::DeckTemp => chassis(0),
            Value::AirTemp => chassis(1),
            Value::BatteryPercent => now.battery(|b| Some(b.percent.to_string())),
            Value::BatteryWatts => watts(now.battery(|b| b.watts)),
            Value::BatteryVolts => now.battery(|b| b.volts).map(|v| format!("{v:.1}")),
            Value::BatteryHealth => percent(Level::BatteryHealth.of(now)),
            Value::BatteryEnergy => now.battery(|b| b.energy).map(|e| format!("{e:.1}")),
            Value::LinkPercent => percent(Level::Link.of(now)),
        })
    }
}

impl Level {
    fn of(self, now: &Now) -> Option<f32> {
        let s = &now.sample;
        let g = now.gpu_sample();
        let top = f32::from(now.fan_top.unwrap_or(FAN_RANGE[1]));
        let fan = |i: usize| now.fan_rpm.map(|f| f32::from(f[i]) / top);
        match self {
            Level::CpuTemp => s.cpu_temp.map(|t| t / 100.0),
            Level::CpuLoad => s.cpu_load,
            Level::GpuTemp => g.temp.map(|t| f32::from(t) / 100.0),
            Level::GpuLoad => g.load.map(|l| f32::from(l) / 100.0),
            Level::GpuMemory => {
                Some(g.memory_used_mb? as f32 / g.memory_total_mb.filter(|&t| t > 0)? as f32)
            }
            Level::IgpuLoad => s.igpu.and_then(|i| i.load),
            Level::CpuFan => fan(0),
            Level::GpuFan => fan(1),
            Level::Fans => Some((fan(0)? + fan(1)?) / 2.0),
            Level::Memory => s.memory.filter(|m| m.total > 0).map(|m| m.used as f32 / m.total as f32),
            Level::BatteryHealth => now.battery(|b| b.health()),
            Level::Battery => s.battery.map(|b| f32::from(b.percent) / 100.0),
            // A signal is as good as it is; a cable is as full as its busier direction.
            Level::Link => match now.link? {
                Link::Air(strength) => Some(strength),
                Link::Cable(mbits) => {
                    s.net.filter(|_| mbits > 0).map(|r| (r.input.max(r.output) * 8.0 / (f64::from(mbits) * 1e6)) as f32)
                }
            },
        }
    }
}

/// Handles that the pages' texts and meters hang on. Setting one redraws just what shows it,
/// without building the page again, and setting it to what it is does nothing.
pub struct Readouts {
    texts: [LiveText; VALUES],
    levels: [Live<f32>; LEVELS],
    /// The same as stretches of a ring, from its start.
    arcs: [Live<[f32; 2]>; LEVELS],
}

impl Default for Readouts {
    fn default() -> Readouts {
        Readouts {
            texts: std::array::from_fn(|_| LiveText::new(UNKNOWN)),
            levels: std::array::from_fn(|_| Live::new(0.0)),
            arcs: std::array::from_fn(|_| Live::new([0.0; 2])),
        }
    }
}

impl Readouts {
    pub fn refresh(&self, now: &Now, degrees: Degrees) {
        for &value in Value::ALL {
            self.texts[value as usize].set(value.show(now, degrees));
        }
        for &level in Level::ALL {
            let part = level.of(now).unwrap_or(0.0).clamp(0.0, 1.0);
            self.levels[level as usize].set(part);
            self.arcs[level as usize].set([0.0, part]);
        }
    }

    pub fn text(&self, value: Value, style: TextStyle) -> El {
        let live = &self.texts[value as usize];
        text(live.get().to_string()).live_text_reflow(live).font(style)
    }

    pub fn level(&self, level: Level) -> &Live<f32> {
        &self.levels[level as usize]
    }

    pub fn arc(&self, level: Level) -> &Live<[f32; 2]> {
        &self.arcs[level as usize]
    }
}

#[cfg(test)]
mod tests {
    use omen_hw::{Memory, Rates};

    use super::*;

    fn show(value: Value, now: &Now) -> String {
        value.show(now, Degrees::Celsius)
    }

    #[test]
    fn nothing_known_is_a_dash_and_an_empty_meter() {
        let now = Now::default();
        for &v in Value::ALL {
            assert_eq!(show(v, &now), UNKNOWN, "{v:?}");
        }
        assert!(Level::ALL.iter().all(|l| l.of(&now).is_none()));
    }

    #[test]
    fn numbers_have_the_digits_a_person_reads() {
        let mut now = Now { gpu: Gpu::Awake(GpuSample { watts: Some(9.97), ..GpuSample::default() }), ..Now::default() };
        now.sample.cpu_temp = Some(61.6);
        now.sample.cpu_load = Some(0.074);
        now.sample.package_watts = Some(7.24);
        now.sample.memory = Some(Memory { total: 16 << 30, used: 6 << 30, ..Memory::default() });
        assert_eq!(show(Value::CpuTemp, &now), "62");
        assert_eq!(Value::CpuTemp.show(&now, Degrees::Fahrenheit), "143");
        assert_eq!(show(Value::CpuLoad, &now), "7");
        assert_eq!(show(Value::CpuWatts, &now), "7.2");
        assert_eq!(show(Value::GpuWatts, &now), "10");
        assert_eq!(show(Value::MemoryUsed, &now), "6.0");
        assert_eq!(Level::Memory.of(&now), Some(0.375));
    }

    #[test]
    fn rates_change_their_unit() {
        let cases = [(0.0, "0 B/s"), (999.4, "999 B/s"), (1_400.0, "1.4 kB/s"), (52_300_000.0, "52 MB/s"), (2.5e9, "2.5 GB/s")];
        for (bytes, text) in cases {
            assert_eq!(rate(bytes), text);
        }
        let mut now = Now::default();
        now.sample.net = Some(Rates { input: 1e6, output: 12.0 });
        assert_eq!((show(Value::NetDown, &now), show(Value::NetUp, &now)), ("1.0 MB/s".into(), "12 B/s".into()));
    }

    #[test]
    fn fans_fill_their_meters_at_their_own_top_speed() {
        let now = Now { fan_rpm: Some([5500, 2750]), fan_top: Some(5500), ..Now::default() };
        assert_eq!([Level::CpuFan, Level::GpuFan, Level::Fans].map(|l| l.of(&now)), [Some(1.0), Some(0.5), Some(0.75)]);
    }

    #[test]
    fn a_connection_is_as_good_as_its_signal_or_as_full_as_its_cable() {
        let mut now = Now { link: Some(Link::Air(0.64)), ..Now::default() };
        assert_eq!(show(Value::LinkPercent, &now), "64");
        now.link = Some(Link::Cable(1000));
        assert_eq!(show(Value::LinkPercent, &now), UNKNOWN);
        now.sample.net = Some(Rates { input: 31.25e6, output: 1e6 });
        assert_eq!((Level::Link.of(&now), show(Value::LinkPercent, &now)), (Some(0.25), "25".into()));
    }

    #[test]
    fn a_sleeping_gpu_has_no_temperature() {
        let now = Now { gpu: Gpu::Asleep, ..Now::default() };
        assert_eq!(show(Value::GpuTemp, &now), UNKNOWN);
        assert_eq!(now.gpu_heat(), Heat::Calm);
    }
}
