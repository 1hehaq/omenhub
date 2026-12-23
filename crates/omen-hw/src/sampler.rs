use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::battery::{self, Battery};
use crate::cpu::{Core, CpuMeter};
use crate::rates::{RateMeter, Rates, disk_totals, net_totals};
use crate::sys::{Root, number, scaled, text};

/// How often the slow sensors are read. The SSD answers with an admin command that takes 27 ms
/// and ends its power saving, and the others sit on slow buses.
const SLOW: Duration = Duration::from_secs(15);

/// The integrated GPU. Its driver reports the power of the whole processor package, so that is in
/// [`Sample::package_watts`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Igpu {
    /// 0 to 1.
    pub load: Option<f32>,
    pub mhz: Option<u16>,
    pub temp: Option<f32>,
}

/// In bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What programs hold: everything that could not be freed for a new one.
    pub used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

/// °C of the parts that are read every few seconds only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Temperatures {
    pub ssd: Option<f32>,
    pub wifi: Option<f32>,
    /// One per memory module.
    pub memory: Vec<f32>,
}

/// The state of the machine at one moment. Everything that could not be read is absent rather
/// than zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// Busy share of the whole processor since the last sample, 0 to 1.
    pub cpu_load: Option<f32>,
    pub cores: Vec<Core>,
    /// °C
    pub cpu_temp: Option<f32>,
    /// CPU, integrated GPU and memory controller together.
    pub package_watts: Option<f32>,
    pub igpu: Option<Igpu>,
    pub memory: Option<Memory>,
    pub disk: Option<Rates>,
    pub net: Option<Rates>,
    pub battery: Option<Battery>,
    pub on_ac: Option<bool>,
    pub temperatures: Temperatures,
}

/// Reads the sensors that need no privileges and no firmware call. Fan speeds and the NVIDIA GPU
/// cost more and are not here; those come from the service.
#[derive(Debug)]
pub struct Sampler {
    root: Root,
    cpu: CpuMeter,
    disk: RateMeter,
    net: RateMeter,
    k10temp: Option<PathBuf>,
    amdgpu: Option<PathBuf>,
    card: Option<PathBuf>,
    last: Option<Instant>,
    slow: Temperatures,
    slow_at: Option<Instant>,
}

impl Sampler {
    pub fn new(root: Root) -> Sampler {
        Sampler {
            root,
            cpu: CpuMeter::default(),
            disk: RateMeter::default(),
            net: RateMeter::default(),
            k10temp: None,
            amdgpu: None,
            card: None,
            last: None,
            slow: Temperatures::default(),
            slow_at: None,
        }
    }

    /// The processor's temperature alone, for the fan engine.
    pub fn cpu_temp(&mut self) -> Option<f32> {
        found(&mut self.k10temp, || self.root.hwmon("k10temp"), |dir| celsius(&dir.join("temp1_input")))
    }

    pub fn sample(&mut self, now: Instant) -> Sample {
        let elapsed = self.last.replace(now).map(|last| now.saturating_duration_since(last));
        let (cpu_load, cores) = self.cpu.sample(&self.root).map_or((None, Vec::new()), |(all, c)| (Some(all), c));
        let (battery, on_ac) = battery::sample(&self.root);
        let (igpu, package_watts) = self.igpu();
        if self.slow_at.is_none_or(|at| now.saturating_duration_since(at) >= SLOW) {
            self.slow = temperatures(&self.root);
            self.slow_at = Some(now);
        }
        Sample {
            cpu_load,
            cores,
            cpu_temp: self.cpu_temp(),
            package_watts,
            igpu,
            memory: memory(&self.root),
            disk: self.disk.sample(disk_totals(&self.root), elapsed),
            net: self.net.sample(net_totals(&self.root), elapsed),
            battery,
            on_ac,
            temperatures: self.slow.clone(),
        }
    }

    fn igpu(&mut self) -> (Option<Igpu>, Option<f32>) {
        let find_card = || {
            let cards = self.root.list("/sys/class/drm");
            cards.into_iter().map(|c| c.join("device")).find(|d| d.join("gpu_busy_percent").exists())
        };
        let load = found(&mut self.card, find_card, |dir| number::<f32>(&dir.join("gpu_busy_percent")));
        let read = found(
            &mut self.amdgpu,
            || self.root.hwmon("amdgpu"),
            |dir| {
                let temp = celsius(&dir.join("temp1_input"));
                let mhz = scaled(&dir.join("freq1_input"), 1e6).map(|m| m as u16);
                let watts = ["power1_average", "power1_input"].iter().find_map(|f| scaled(&dir.join(f), 1e6));
                (temp.is_some() || mhz.is_some()).then_some((temp, mhz, watts))
            },
        );
        let (temp, mhz, watts) = read.unwrap_or_default();
        let igpu = Igpu { load: load.map(|l| (l / 100.0).clamp(0.0, 1.0)), mhz, temp };
        ((igpu != Igpu::default()).then_some(igpu), watts)
    }
}

/// Reads through a remembered path, and looks for it again when that fails: a reloaded driver
/// comes back under another number.
fn found<T>(
    path: &mut Option<PathBuf>,
    find: impl Fn() -> Option<PathBuf>,
    read: impl Fn(&PathBuf) -> Option<T>,
) -> Option<T> {
    if let Some(value) = path.as_ref().and_then(&read) {
        return Some(value);
    }
    *path = find();
    path.as_ref().and_then(read)
}

/// A temperature in thousandths of a degree. Sensors that are not wired up report absolute zero.
fn celsius(path: &std::path::Path) -> Option<f32> {
    scaled(path, 1000.0).filter(|t| (-40.0..=150.0).contains(t))
}

fn temperatures(root: &Root) -> Temperatures {
    let first = |name: &str| root.hwmon(name).and_then(|dir| celsius(&dir.join("temp1_input")));
    let wifi = root.list("/sys/class/hwmon").into_iter().find(|dir| {
        text(&dir.join("name")).is_some_and(|n| n.contains("_phy") || n.starts_with("iwlwifi"))
    });
    Temperatures {
        ssd: first("nvme"),
        wifi: wifi.and_then(|dir| celsius(&dir.join("temp1_input"))),
        memory: root.hwmons("spd5118").iter().filter_map(|dir| celsius(&dir.join("temp1_input"))).collect(),
    }
}

fn memory(root: &Root) -> Option<Memory> {
    let info = text(&root.path("/proc/meminfo"))?;
    let field = |key: &str| {
        let line = info.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?;
        line.trim().trim_end_matches(" kB").parse::<u64>().ok().map(|kb| kb * 1024)
    };
    let (total, swap_total) = (field("MemTotal")?, field("SwapTotal").unwrap_or(0));
    Some(Memory {
        total,
        used: total.saturating_sub(field("MemAvailable")?),
        swap_total,
        swap_used: swap_total.saturating_sub(field("SwapFree").unwrap_or(swap_total)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn the_laptop_at_rest() {
        let f = Fixture::new();
        let mut sampler = Sampler::new(f.root());
        let start = Instant::now();
        sampler.sample(start);
        let s = sampler.sample(start + Duration::from_secs(1));
        assert_eq!(s.cpu_temp, Some(f.get("/sys/class/hwmon/hwmon5/temp1_input").parse::<f32>().expect("mC") / 1000.0));
        let igpu = s.igpu.expect("an integrated GPU");
        assert!(igpu.temp.is_some() && igpu.mhz == Some(800) && igpu.load.is_some_and(|l| l <= 1.0));
        assert!(s.package_watts.is_some_and(|w| (1.0..60.0).contains(&w)));
        let m = s.memory.expect("memory");
        assert!(m.total > 14 << 30 && m.used < m.total && m.swap_used <= m.swap_total);
        assert_eq!((s.disk, s.net), (Some(Rates::default()), Some(Rates::default())));
        assert_eq!(s.temperatures.memory.len(), 2);
        assert!(s.temperatures.ssd.is_some() && s.temperatures.wifi.is_some());
        assert_eq!(s.cores.len(), 16);
    }

    #[test]
    fn a_missing_sensor_is_absent_and_not_zero() {
        let f = Fixture::new();
        f.remove("/sys/class/hwmon");
        f.remove("/sys/class/power_supply");
        f.remove("/proc/meminfo");
        f.remove("/sys/class/drm");
        let s = Sampler::new(f.root()).sample(Instant::now());
        assert_eq!(s, Sample::default());
    }

    #[test]
    fn an_unconnected_sensor_is_not_a_temperature() {
        let f = Fixture::new();
        f.set("/sys/class/hwmon/hwmon5/temp1_input", "-273200");
        assert_eq!(Sampler::new(f.root()).cpu_temp(), None);
    }

    #[test]
    fn sensors_are_found_again_under_another_number() {
        let f = Fixture::new();
        let mut sampler = Sampler::new(f.root());
        let before = sampler.cpu_temp();
        assert!(before.is_some());
        f.rename("/sys/class/hwmon/hwmon5", "/sys/class/hwmon/hwmon12");
        assert_eq!(sampler.cpu_temp(), before);
    }

    #[test]
    fn slow_sensors_are_left_alone_between_reads() {
        let f = Fixture::new();
        let mut sampler = Sampler::new(f.root());
        let start = Instant::now();
        let first = sampler.sample(start).temperatures;
        f.set("/sys/class/hwmon/hwmon3/temp1_input", "71000");
        assert_eq!(sampler.sample(start + Duration::from_secs(14)).temperatures, first);
        assert_eq!(sampler.sample(start + Duration::from_secs(15)).temperatures.ssd, Some(71.0));
    }
}
