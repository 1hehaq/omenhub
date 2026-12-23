//! Which programs use the network. The kernel counts what every TCP connection has moved, and
//! `/proc` says whose connection it is.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use crate::netlink::{Desk, Netlink, find, u32_at, u64_at};
use crate::rates::Rates;
use crate::sys::{Root, text};

/// What a program moves over the network, in bytes a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    pub rates: Rates,
}

/// How much a program that has fallen silent still counts after each look, and when it is dropped.
const FADES: f64 = 0.7;
const FORGOTTEN: f64 = 40.0;

#[derive(Debug, Default)]
struct Recent {
    now: Rates,
    /// Orders the list, so that programs do not change places with every packet.
    weight: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Connection {
    /// No other gets the same number for as long as the machine runs.
    id: u64,
    /// The number of its socket, and the user who opened it.
    socket: u32,
    user: u32,
    sent: u64,
    received: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Traffic {
    kernel: Option<Netlink>,
    /// What every connection had received and sent at the last look.
    before: HashMap<u64, (u64, u64)>,
    owners: HashMap<u32, String>,
    recent: BTreeMap<String, Recent>,
}

impl Traffic {
    /// The programs that moved something lately, the busiest first. `elapsed` is the time since the
    /// last look, or `None` to start all over: then there is nothing to compare with, and nobody listed.
    pub fn look(&mut self, root: &Root, elapsed: Option<Duration>) -> Vec<Program> {
        let connections = self.connections().unwrap_or_default();
        self.see(root, elapsed, connections)
    }

    fn connections(&mut self) -> Option<Vec<Connection>> {
        const BY_FAMILY: u16 = 20;
        const TCP: u8 = 6;
        /// One bit for each state: established, and closed by the other side only.
        const STATES: u32 = 1 << 1 | 1 << 8;
        if self.kernel.is_none() {
            self.kernel = Netlink::open(Desk::Sockets).ok();
        }
        let kernel = self.kernel.as_mut()?;
        let mut all = Vec::new();
        for family in [2, 10] {
            let mut request = vec![family, TCP, 1 << (INFO - 1), 0];
            request.extend(STATES.to_ne_bytes());
            request.resize(56, 0);
            all.extend(kernel.list(BY_FAMILY, &request).ok()?.iter().filter_map(|m| connection(m)));
        }
        Some(all)
    }

    fn see(&mut self, root: &Root, elapsed: Option<Duration>, connections: Vec<Connection>) -> Vec<Program> {
        let totals = connections.iter().map(|c| (c.id, (c.received, c.sent))).collect();
        let before = std::mem::replace(&mut self.before, totals);
        let Some(elapsed) = elapsed else {
            self.recent.clear();
            return Vec::new();
        };
        let seconds = elapsed.max(Duration::from_millis(1)).as_secs_f64();
        for recent in self.recent.values_mut() {
            recent.now = Rates::default();
            recent.weight *= FADES;
        }
        // Only those that did something are worth the search.
        let busy: Vec<(&Connection, Rates)> = connections
            .iter()
            .filter_map(|c| {
                // One that is new has moved all of it since.
                let (received, sent) = before.get(&c.id).copied().unwrap_or_default();
                let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 / seconds;
                let rates = Rates { input: rate(c.received, received), output: rate(c.sent, sent) };
                (rates != Rates::default()).then_some((c, rates))
            })
            .collect();
        let me = fs::metadata(root.path("/proc/self")).map_or(0, |m| m.uid());
        if busy.iter().any(|(c, _)| c.user == me && !self.owners.contains_key(&c.socket)) {
            self.owners = owners(root, me);
        }
        for (c, rates) in busy {
            // Whose they are is only told to their own user. Some programs keep it even from that one,
            // and looking for those once is enough.
            let nobody = if c.user < FIRST_PERSON { "System services" } else { "Other programs" };
            let name = self.owners.entry(c.socket).or_insert_with(|| nobody.to_owned());
            let recent = self.recent.entry(name.to_owned()).or_default();
            recent.now.input += rates.input;
            recent.now.output += rates.output;
            recent.weight += rates.input + rates.output;
        }
        self.recent.retain(|_, r| r.weight >= FORGOTTEN);
        let mut programs: Vec<(f64, Program)> =
            self.recent.iter().map(|(name, r)| (r.weight, Program { name: name.clone(), rates: r.now })).collect();
        programs.sort_by(|a, b| b.0.total_cmp(&a.0));
        programs.into_iter().map(|p| p.1).collect()
    }
}

/// Where Linux begins to count people. The users before them belong to the system.
const FIRST_PERSON: u32 = 1000;

/// The attribute with a connection's counters.
const INFO: u16 = 2;

/// A connection to another machine, from the kernel's description of it.
fn connection(m: &[u8]) -> Option<Connection> {
    let (from, to) = (address(m, 8)?, address(m, 24)?);
    if to.is_loopback() || from == to {
        return None;
    }
    let info = find(m.get(72..)?, INFO)?;
    Some(Connection {
        id: u64_at(m, 44)?,
        user: u32_at(m, 64)?,
        socket: u32_at(m, 68)?,
        sent: u64_at(info, 120)?,
        received: u64_at(info, 128)?,
    })
}

fn address(m: &[u8], at: usize) -> Option<IpAddr> {
    const V4: u8 = 2;
    let bytes: [u8; 16] = m.get(at..at + 16)?.try_into().ok()?;
    Some(match (m[0], bytes) {
        (V4, [a, b, c, d, ..]) => Ipv4Addr::new(a, b, c, d).into(),
        _ => Ipv6Addr::from(bytes).to_canonical(),
    })
}

/// The names of this user's programs by the numbers of their sockets.
fn owners(root: &Root, me: u32) -> HashMap<u32, String> {
    let mut owners = HashMap::new();
    let is_number = |p: &Path| p.file_name().is_some_and(|n| n.as_encoded_bytes().iter().all(u8::is_ascii_digit));
    for process in root.list("/proc").into_iter().filter(|p| is_number(p)) {
        if !fs::metadata(&process).is_ok_and(|m| m.uid() == me) {
            continue;
        }
        let Ok(files) = fs::read_dir(process.join("fd")) else { continue };
        let mut name = None;
        for file in files.flatten() {
            let Ok(target) = fs::read_link(file.path()) else { continue };
            let socket = target.to_str().and_then(|t| t.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok());
            if let (Some(socket), Some(name)) = (socket, name.get_or_insert_with(|| name_of(&process))) {
                owners.entry(socket).or_insert_with(|| name.clone());
            }
        }
    }
    owners
}

/// What a program calls itself. The kernel keeps the first 15 letters of it, and some programs only say
/// which of their threads this is. Their file has the whole name.
fn name_of(process: &Path) -> Option<String> {
    let short = text(&process.join("comm"))?;
    let file = fs::read_link(process.join("exe")).ok();
    let file = file.as_ref().and_then(|f| f.file_name()?.to_str()).map(|f| f.trim_end_matches(" (deleted)"));
    let whole = file.filter(|f| short == "MainThread" || (short.len() == 15 && f.starts_with(&short)));
    Some(whole.map_or(short.clone(), str::to_owned))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::fixture::Fixture;
    use crate::netlink::put;

    const SECOND: Duration = Duration::from_secs(1);

    fn mine() -> u32 {
        fs::metadata("/proc/self").expect("a process").uid()
    }

    fn tcp(id: u64, socket: u32, received: u64, sent: u64) -> Connection {
        Connection { id, socket, user: mine(), sent, received }
    }

    fn with_programs() -> Fixture {
        let f = Fixture::new();
        for (process, name, socket) in [(4100, "browser", 71), (4200, "player", 72), (4201, "player", 73)] {
            f.set(&format!("/proc/{process}/comm"), name);
            let files = f.root().path(&format!("/proc/{process}/fd"));
            fs::create_dir_all(&files).expect("a folder");
            symlink("/dev/null", files.join("0")).expect("a link");
            symlink(format!("socket:[{socket}]"), files.join("5")).expect("a link");
        }
        fs::create_dir_all(f.root().path("/proc/self")).expect("a folder");
        f
    }

    #[test]
    fn programs_are_told_apart_by_their_connections() {
        let (f, mut traffic) = (with_programs(), Traffic::default());
        let first = vec![tcp(1, 71, 5_000_000, 90), tcp(2, 72, 0, 0)];
        assert_eq!(traffic.see(&f.root(), None, first), [], "nothing to compare with");
        let then = vec![tcp(1, 71, 5_002_000, 290), tcp(2, 72, 8_000, 0), tcp(3, 73, 2_000, 40)];
        let seen = traffic.see(&f.root(), Some(SECOND * 2), then.clone());
        let program = |name: &str, input, output| Program { name: name.into(), rates: Rates { input, output } };
        assert_eq!(seen, [program("player", 5_000.0, 20.0), program("browser", 1_000.0, 100.0)]);
        assert_eq!(traffic.see(&f.root(), None, then), [], "and it can start all over");
    }

    #[test]
    fn a_program_that_falls_silent_fades_out() {
        let (f, mut traffic) = (with_programs(), Traffic::default());
        let mut see = |elapsed, received| traffic.see(&f.root(), elapsed, vec![tcp(1, 71, received, 0)]);
        see(None, 0);
        assert_eq!(see(Some(SECOND), 1_000).len(), 1);
        let after = see(Some(SECOND), 1_000);
        assert_eq!((after.len(), after[0].rates), (1, Rates::default()), "still there, and still");
        assert!((0..20).map(|_| see(Some(SECOND), 1_000).len()).any(|n| n == 0));
    }

    #[test]
    fn what_belongs_to_others_has_no_name_of_its_own() {
        let (f, mut traffic) = (with_programs(), Traffic::default());
        let of = |user, id, received| Connection { user, ..tcp(id, 900 + id as u32, received, 0) };
        traffic.see(&f.root(), None, vec![]);
        let seen = traffic.see(&f.root(), Some(SECOND), vec![of(0, 1, 9_000), of(mine() + 1, 2, 500), of(mine() + 2, 3, 500)]);
        assert_eq!(seen.iter().map(|p| (p.name.as_str(), p.rates.input)).collect::<Vec<_>>(), [("System services", 9_000.0), ("Other programs", 1_000.0)]);
    }

    #[test]
    fn a_long_name_comes_from_the_file() {
        let f = Fixture::new();
        for (process, short, file, name) in [
            (51, "fifteen-letters", "fifteen-letters-and-more", "fifteen-letters-and-more"),
            (52, "fifteen-letters", "python3.14", "fifteen-letters"),
            (53, "MainThread", "node (deleted)", "node"),
            (54, "player", "player-bin", "player"),
        ] {
            f.set(&format!("/proc/{process}/comm"), short);
            let process = f.root().path(&format!("/proc/{process}"));
            symlink(format!("/usr/bin/{file}"), process.join("exe")).expect("a link");
            assert_eq!(name_of(&process).as_deref(), Some(name));
        }
    }

    #[test]
    fn a_connection_that_nobody_owns_up_to_is_looked_for_once() {
        let (f, mut traffic) = (with_programs(), Traffic::default());
        let mut see = |elapsed, received| {
            let seen = traffic.see(&f.root(), elapsed, vec![tcp(1, 88, received, 0)]);
            (seen.first().map(|p| p.name.clone()), traffic.owners.len())
        };
        assert_eq!(see(None, 0), (None, 0));
        assert_eq!(see(Some(SECOND), 500), (Some("Other programs".to_owned()), 4), "three that were found, and this one");
        f.remove("/proc/4100");
        assert_eq!(see(Some(SECOND), 900), (Some("Other programs".to_owned()), 4), "nobody looked again");
    }

    /// As the kernel lays it out.
    fn described(family: u8, from: [u8; 16], to: [u8; 16]) -> Vec<u8> {
        let mut m = vec![0; 72];
        m[0] = family;
        m[8..24].copy_from_slice(&from);
        m[24..40].copy_from_slice(&to);
        m[44..52].copy_from_slice(&99u64.to_ne_bytes());
        m[64..68].copy_from_slice(&1000u32.to_ne_bytes());
        m[68..72].copy_from_slice(&71u32.to_ne_bytes());
        let mut info = vec![0; 200];
        info[120..128].copy_from_slice(&11u64.to_ne_bytes());
        info[128..136].copy_from_slice(&22u64.to_ne_bytes());
        put(&mut m, INFO, &info);
        m
    }

    fn v4(bytes: [u8; 4]) -> [u8; 16] {
        let mut all = [0; 16];
        all[..4].copy_from_slice(&bytes);
        all
    }

    #[test]
    fn only_connections_to_other_machines_count() {
        let me = v4([192, 168, 1, 20]);
        let expected = Connection { id: 99, socket: 71, user: 1000, sent: 11, received: 22 };
        assert_eq!(connection(&described(2, me, v4([93, 184, 215, 14]))), Some(expected));
        assert_eq!(connection(&described(2, v4([127, 0, 0, 1]), v4([127, 0, 0, 1]))), None);
        assert_eq!(connection(&described(2, me, me)), None, "to itself by its own address");
        let mapped = |v4: Ipv4Addr| v4.to_ipv6_mapped().octets();
        assert_eq!(connection(&described(10, mapped(Ipv4Addr::LOCALHOST), mapped(Ipv4Addr::LOCALHOST))), None);
        assert_eq!(connection(&described(10, Ipv6Addr::LOCALHOST.octets(), [0x20; 16])), Some(expected));
        assert_eq!(connection(&described(2, me, v4([93, 184, 215, 14]))[..90]), None, "cut short");
    }

    #[test]
    fn the_kernel_lists_its_connections() {
        assert!(Traffic::default().connections().is_some());
    }
}
