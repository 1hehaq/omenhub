//! The graphics chip inside the processor. Each maker's driver tells other things in other places.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::chips::is_discrete;
use crate::sampler::celsius;
use crate::sys::{Root, number, scaled};

/// Its driver reports the power of the whole processor package, so that is in
/// [`Sample::package_watts`](crate::Sample::package_watts).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Igpu {
    /// 0 to 1.
    pub load: Option<f32>,
    pub mhz: Option<u16>,
    pub temp: Option<f32>,
}

/// Where the numbers are.
#[derive(Clone, Debug)]
enum Source {
    /// The sensors of `amdgpu`.
    Amd(PathBuf),
    /// Files of `i915` or `xe`: the clock as it is, the clock as it is asked for, and for how many
    /// milliseconds the chip has been switched off so far.
    Intel { clocks: [PathBuf; 2], off: PathBuf },
}

#[derive(Debug)]
pub(crate) struct IgpuMeter {
    root: Root,
    source: Option<Source>,
    /// How long an Intel chip had been off at the last look.
    off: Option<(u64, Instant)>,
}

impl IgpuMeter {
    pub fn new(root: Root) -> IgpuMeter {
        IgpuMeter { root, source: None, off: None }
    }

    /// The chip, and what the whole processor draws if its driver tells.
    pub fn sample(&mut self, now: Instant) -> (Option<Igpu>, Option<f32>) {
        let nothing = (Igpu::default(), None);
        let mut read = self.read(now);
        if read == nothing {
            // A driver that was loaded again comes back under another number.
            self.source = find(&self.root);
            read = self.read(now);
        }
        ((read.0 != nothing.0).then_some(read.0), read.1)
    }

    fn read(&mut self, now: Instant) -> (Igpu, Option<f32>) {
        match self.source.clone() {
            None => (Igpu::default(), None),
            Some(Source::Amd(dir)) => {
                let busy = number::<f32>(&dir.join("device/gpu_busy_percent"));
                let igpu = Igpu {
                    load: busy.map(|percent| (percent / 100.0).clamp(0.0, 1.0)),
                    mhz: scaled(&dir.join("freq1_input"), 1e6).map(|mhz| mhz as u16),
                    temp: celsius(&dir.join("temp1_input")),
                };
                (igpu, ["power1_average", "power1_input"].iter().find_map(|file| scaled(&dir.join(file), 1e6)))
            }
            Some(Source::Intel { clocks, off }) => {
                // It stands still while the chip is off.
                let mhz = clocks.iter().find_map(|file| number::<u16>(file).filter(|&mhz| mhz > 0));
                (Igpu { load: self.busy(&off, now), mhz, temp: None }, None)
            }
        }
    }

    /// The share of the time since the last look that the chip was not off.
    fn busy(&mut self, off: &Path, now: Instant) -> Option<f32> {
        let off: u64 = number(off)?;
        let (before, at) = self.off.replace((off, now))?;
        let passed = now.saturating_duration_since(at).as_secs_f32() * 1000.0;
        (passed > 0.0).then(|| (1.0 - off.saturating_sub(before) as f32 / passed).clamp(0.0, 1.0))
    }
}

fn find(root: &Root) -> Option<Source> {
    // Another Radeon next to it would wake up for every look.
    let amd = root.hwmons("amdgpu").into_iter().find(|dir| dir.join("in1_label").exists());
    amd.map(Source::Amd).or_else(|| root.list("/sys/class/drm").iter().find_map(|card| intel(card)))
}

fn intel(card: &Path) -> Option<Source> {
    if is_discrete(&card.join("device")) {
        return None;
    }
    let source = |clocks: [&str; 2], off: &str| Source::Intel { clocks: clocks.map(|file| card.join(file)), off: card.join(off) };
    let i915 = source(["gt_act_freq_mhz", "gt_cur_freq_mhz"], "power/rc6_residency_ms");
    let gt = "device/tile0/gt0";
    let xe = source(
        [&format!("{gt}/freq0/act_freq"), &format!("{gt}/freq0/cur_freq")],
        &format!("{gt}/gtidle/idle_residency_ms"),
    );
    [i915, xe].into_iter().find(|source| matches!(source, Source::Intel { clocks, .. } if clocks[1].exists()))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn a_second_radeon_is_not_looked_at() {
        let f = Fixture::new();
        // It comes first, and has no memory controller next to it.
        f.set("/sys/class/hwmon/hwmon0/name", "amdgpu");
        f.set("/sys/class/hwmon/hwmon0/temp1_input", "91000");
        f.set("/sys/class/hwmon/hwmon0/freq1_input", "2400000000");
        f.set("/sys/class/hwmon/hwmon0/power1_average", "90000000");
        let (igpu, watts) = IgpuMeter::new(f.root()).sample(Instant::now());
        assert_eq!(igpu.expect("the other one").mhz, Some(800));
        assert!(watts.expect("power") < 60.0);
    }

    #[test]
    fn intel_tells_how_long_the_chip_was_off() {
        for (clock, wanted, off) in [
            ("card1/gt_act_freq_mhz", "card1/gt_cur_freq_mhz", "card1/power/rc6_residency_ms"),
            (
                "card0/device/tile0/gt0/freq0/act_freq",
                "card0/device/tile0/gt0/freq0/cur_freq",
                "card0/device/tile0/gt0/gtidle/idle_residency_ms",
            ),
        ] {
            let f = Fixture::new();
            f.remove("/sys/class/hwmon/hwmon4");
            f.remove("/sys/class/drm");
            let set = |file: &str, value: &str| f.set(&format!("/sys/class/drm/{file}"), value);
            set("card0/device/vendor", "0x8086");
            set("card1/device/vendor", "0x8086");
            set(clock, "0");
            set(wanted, "350");
            set(off, "10000");
            let mut meter = IgpuMeter::new(f.root());
            let start = Instant::now();
            let first = meter.sample(start);
            assert_eq!(first, (Some(Igpu { mhz: Some(350), ..Igpu::default() }), None), "nothing to compare with yet");
            set(clock, "1400");
            set(off, "10750");
            let (igpu, _) = meter.sample(start + Duration::from_secs(1));
            assert_eq!(igpu, Some(Igpu { load: Some(0.25), mhz: Some(1400), temp: None }));
            // It counts in steps, which can be longer than the time that has passed.
            set(off, "11800");
            let (igpu, _) = meter.sample(start + Duration::from_secs(2));
            assert_eq!(igpu.and_then(|i| i.load), Some(0.0));
        }
    }

    #[test]
    fn a_processor_without_graphics_has_none() {
        let f = Fixture::new();
        f.remove("/sys/class/hwmon/hwmon4");
        f.remove("/sys/class/drm");
        assert_eq!(IgpuMeter::new(f.root()).sample(Instant::now()), (None, None));
    }
}
