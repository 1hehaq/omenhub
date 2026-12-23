//! What the processor draws, by its own count of the energy it has used. Only root may ask, because
//! the exact numbers can betray what a program is computing.

use std::time::Duration;

use crate::sys::{Root, number};

/// The whole processor. `intel` is the kernel's name for it on processors of either maker.
const COUNTER: &str = "/sys/class/powercap/intel-rapl:0";

/// The counter starts over every few minutes, so after a longer pause nobody knows how often.
const FRESH: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub struct PackageMeter {
    root: Root,
    /// Millionths of a joule, and when.
    last: Option<(u64, Duration)>,
}

impl PackageMeter {
    pub fn new(root: Root) -> PackageMeter {
        PackageMeter { root, last: None }
    }

    /// Watts since the last look. `now` is any clock that only moves forward.
    pub fn watts(&mut self, now: Duration) -> Option<f32> {
        let read = |file: &str| number::<u64>(&self.root.path(&format!("{COUNTER}/{file}")));
        let Some(energy) = read("energy_uj") else {
            self.last = None;
            return None;
        };
        let (before, at) = self.last.replace((energy, now))?;
        let passed = now.saturating_sub(at);
        if passed.is_zero() || passed > FRESH {
            return None;
        }
        let used = if energy >= before { energy - before } else { energy + read("max_energy_range_uj")?.checked_sub(before)? };
        Some((used as f64 / 1e6 / passed.as_secs_f64()) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn watts_are_the_energy_of_a_second() {
        let f = Fixture::new();
        let mut meter = PackageMeter::new(f.root());
        let at = Duration::from_secs;
        assert_eq!(meter.watts(at(1)), None, "not every processor counts");
        f.set(&format!("{COUNTER}/max_energy_range_uj"), "100000000");
        let mut look = |energy: u64, seconds| {
            f.set(&format!("{COUNTER}/energy_uj"), &energy.to_string());
            meter.watts(at(seconds))
        };
        assert_eq!(look(50_000_000, 2), None, "nothing to compare with yet");
        assert_eq!(look(73_000_000, 3), Some(23.0));
        assert_eq!(look(99_000_000, 5), Some(13.0));
        assert_eq!(look(9_000_000, 6), Some(10.0), "it started over");
        assert_eq!(look(9_500_000, 6), None, "no time has passed");
        assert_eq!(look(60_000_000, 600), None, "nobody knows how often it started over");
        assert_eq!(look(75_000_000, 601), Some(15.0));
    }
}
