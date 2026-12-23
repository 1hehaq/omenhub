use std::time::Duration;

use crate::sys::{Root, text};

/// Bytes a second, in and out: read and written, or received and sent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Totals {
    input: u64,
    output: u64,
}

/// Turns running totals into rates.
#[derive(Debug, Default)]
pub(crate) struct RateMeter(Option<Totals>);

impl RateMeter {
    pub fn sample(&mut self, now: Option<Totals>, elapsed: Option<Duration>) -> Option<Rates> {
        let before = std::mem::replace(&mut self.0, now)?;
        let (now, seconds) = (now?, elapsed?.as_secs_f64());
        // A device that went away takes its total with it; that is not traffic.
        let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 / seconds;
        (seconds > 0.0)
            .then(|| Rates { input: rate(now.input, before.input), output: rate(now.output, before.output) })
    }
}

/// Bytes moved by every whole disk. Partitions and compressed memory would count twice.
pub(crate) fn disk_totals(root: &Root) -> Option<Totals> {
    const SECTOR: u64 = 512;
    let stats = text(&root.path("/proc/diskstats"))?;
    let mut sum = Totals { input: 0, output: 0 };
    for line in stats.lines() {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        if f.len() < 10 || !is_whole_disk(f[2]) {
            continue;
        }
        sum.input += f[5].parse::<u64>().ok()? * SECTOR;
        sum.output += f[9].parse::<u64>().ok()? * SECTOR;
    }
    Some(sum)
}

fn is_whole_disk(name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = name.strip_prefix("nvme") {
        rest.split_once('n').is_some_and(|(a, b)| digits(a) && digits(b))
    } else {
        name.strip_prefix("sd").is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase()))
    }
}

/// Bytes moved by every real network adapter. Traffic of a tunnel already passed through one.
pub(crate) fn net_totals(root: &Root) -> Option<Totals> {
    let stats = text(&root.path("/proc/net/dev"))?;
    let mut sum = Totals { input: 0, output: 0 };
    for line in stats.lines().skip(2) {
        let Some((name, counters)) = line.split_once(':') else { continue };
        if !root.path(&format!("/sys/class/net/{}/device", name.trim())).exists() {
            continue;
        }
        let mut f = counters.split_ascii_whitespace();
        sum.input += f.next()?.parse::<u64>().ok()?;
        sum.output += f.nth(7)?.parse::<u64>().ok()?;
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn whole_disks_only() {
        for (name, whole) in
            [("nvme0n1", true), ("nvme0n1p6", false), ("sda", true), ("sda1", false), ("zram0", false), ("loop0", false)]
        {
            assert_eq!(is_whole_disk(name), whole, "{name}");
        }
    }

    #[test]
    fn totals_from_the_laptop() {
        let f = Fixture::new();
        // Read and written sectors of nvme0n1 as captured, without its partitions.
        let line = text(&f.root().path("/proc/diskstats")).expect("diskstats");
        let nvme: Vec<u64> = line.lines().next().expect("a disk").split_ascii_whitespace().skip(3).filter_map(|w| w.parse().ok()).collect();
        assert_eq!(disk_totals(&f.root()), Some(Totals { input: nvme[2] * 512, output: nvme[6] * 512 }));

        f.set(
            "/proc/net/dev",
            "Inter-| Receive | Transmit\n face |bytes\n  eth0: 100 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\n  eth1:30 1 0 0 0 0 0 0 3 1 0 0 0 0 0 0\n    lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\n",
        );
        assert_eq!(net_totals(&f.root()), Some(Totals { input: 130, output: 10 }), "loopback is not traffic");
    }

    #[test]
    fn rates_need_two_samples_and_time() {
        let t = |input, output| Some(Totals { input, output });
        let second = Some(Duration::from_secs(2));
        let mut m = RateMeter::default();
        assert_eq!(m.sample(t(100, 100), None), None);
        assert_eq!(m.sample(t(300, 100), second), Some(Rates { input: 100.0, output: 0.0 }));
        assert_eq!(m.sample(t(300, 100), Some(Duration::ZERO)), None);
        assert_eq!(m.sample(t(50, 100), second), Some(Rates::default()), "an adapter was unplugged");
        assert_eq!(m.sample(None, second), None);
        assert_eq!(m.sample(t(9, 9), second), None);
    }
}
