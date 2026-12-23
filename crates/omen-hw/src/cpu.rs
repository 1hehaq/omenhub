use crate::sys::{Root, number, text};

/// One hardware thread over the last sampling interval.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Core {
    /// The physical core it belongs to.
    pub core: u16,
    /// Share of the interval it was busy, 0 to 1.
    pub load: f32,
    pub mhz: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Ticks {
    busy: u64,
    total: u64,
}

impl Ticks {
    /// From the counters after `cpu` or `cpuN` in `/proc/stat`.
    fn parse(line: &str) -> Option<Ticks> {
        let mut total = 0;
        let mut idle = 0;
        // The first eight are user, nice, system, idle, iowait, irq, softirq and steal. Guest
        // time follows and is already part of user time.
        for (i, word) in line.split_ascii_whitespace().skip(1).take(8).enumerate() {
            let ticks: u64 = word.parse().ok()?;
            total += ticks;
            if i == 3 || i == 4 {
                idle += ticks;
            }
        }
        Some(Ticks { busy: total - idle, total })
    }

    /// The busy share since `before`. Counters can step back a tick when a core sleeps.
    fn load_since(self, before: Ticks) -> f32 {
        let total = self.total.saturating_sub(before.total);
        if total == 0 { 0.0 } else { (self.busy.saturating_sub(before.busy) as f32 / total as f32).min(1.0) }
    }
}

/// Turns the kernel's running totals into loads.
#[derive(Debug, Default)]
pub(crate) struct CpuMeter {
    all: Option<Ticks>,
    threads: Vec<Ticks>,
    core_ids: Vec<u16>,
}

impl CpuMeter {
    /// The load of the whole processor and of each thread since the last call. The first call has
    /// nothing to compare with and gives `None`.
    pub fn sample(&mut self, root: &Root) -> Option<(f32, Vec<Core>)> {
        let stat = text(&root.path("/proc/stat"))?;
        let mut lines = stat.lines().take_while(|l| l.starts_with("cpu"));
        let all = Ticks::parse(lines.next()?)?;
        let threads: Vec<Ticks> = lines.filter_map(Ticks::parse).collect();

        if threads.len() != self.core_ids.len() {
            let id = |i| number(&root.path(&format!("/sys/devices/system/cpu/cpu{i}/topology/core_id")));
            self.core_ids = (0..threads.len()).map(|i| id(i).unwrap_or(i as u16)).collect();
        }

        let loads = match self.all {
            // A thread going on- or offline shifts every later one, so start over.
            Some(before) if self.threads.len() == threads.len() => {
                let mhz = |i| {
                    let khz: Option<u32> =
                        number(&root.path(&format!("/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq")));
                    khz.map(|k| (k / 1000) as u16)
                };
                let cores = threads.iter().zip(&self.threads).enumerate();
                let cores = cores.map(|(i, (now, before))| Core {
                    core: self.core_ids[i],
                    load: now.load_since(*before),
                    mhz: mhz(i),
                });
                Some((all.load_since(before), cores.collect()))
            }
            _ => None,
        };
        self.all = Some(all);
        self.threads = threads;
        loads
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn loads_come_from_the_difference_between_two_reads() {
        let f = Fixture::new();
        let mut meter = CpuMeter::default();
        f.set("/proc/stat", "cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0 0 0\nintr 5\n");
        assert_eq!(meter.sample(&f.root()), None);
        f.set("/proc/stat", "cpu  150 0 100 850 100 0 0 0 0 0\ncpu0 100 0 50 400 50 0 0 0 0 0\ncpu1 50 0 50 450 50 0 0 0 0 0\nintr 5\n");
        let (all, cores) = meter.sample(&f.root()).expect("second sample");
        assert_eq!(all, 0.25, "waiting for the disk is not load");
        assert_eq!(cores.iter().map(|c| c.load).collect::<Vec<_>>(), [0.5, 0.0]);
    }

    #[test]
    fn the_laptop_has_eight_cores_with_two_threads() {
        let f = Fixture::new();
        let mut meter = CpuMeter::default();
        meter.sample(&f.root());
        let (all, cores) = meter.sample(&f.root()).expect("second sample");
        assert_eq!(all, 0.0, "no time has passed");
        assert_eq!(cores.len(), 16);
        let mut ids: Vec<u16> = cores.iter().map(|c| c.core).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 8);
        assert!(cores.iter().all(|c| c.mhz.is_some_and(|m| (400..=5200).contains(&m))));
    }

    #[test]
    fn a_thread_going_offline_restarts_the_count() {
        let f = Fixture::new();
        let mut meter = CpuMeter::default();
        f.set("/proc/stat", "cpu  1 0 0 9 0 0 0 0\ncpu0 1 0 0 9 0 0 0 0\ncpu1 0 0 0 9 0 0 0 0\n");
        meter.sample(&f.root());
        f.set("/proc/stat", "cpu  2 0 0 18 0 0 0 0\ncpu0 2 0 0 18 0 0 0 0\n");
        assert_eq!(meter.sample(&f.root()), None);
        assert!(meter.sample(&f.root()).is_some());
    }
}
