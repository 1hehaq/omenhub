//! What connects this laptop to others: its adapters and what they are connected to, the way to the
//! internet, and the programs that use it. All of it comes from the kernel. The only thing that is
//! sent is an echo request to the router, once with every look.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::chips;
use crate::netlink::{Desk, Netlink, find, u32_at};
use crate::ping::{self, Delay};
use crate::rates::{RateMeter, Rates, net_totals};
use crate::sys::{Root, number, text};
use crate::traffic::{Program, Traffic};
use crate::wifi::{Air, Wifi, saving_of};

/// What an adapter connects through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Medium {
    #[default]
    Cable,
    Wifi,
    Mobile,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Contact {
    /// Somebody switched it off: a key, or the settings of the desktop.
    Off,
    /// No cable, or no network that was joined.
    #[default]
    None,
    Connected,
}

/// A network adapter in or on the laptop. What programs make up, such as tunnels and bridges, is none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    /// What Linux calls it: `wlan0`.
    pub name: String,
    pub medium: Medium,
    /// What its maker calls it.
    pub model: Option<String>,
    pub driver: Option<String>,
    pub contact: Contact,
    pub wifi: Option<Wifi>,
    /// Whether it sleeps between packets, if it is one that can.
    pub saving: Option<bool>,
    /// Of the cable, in Mbit/s.
    pub speed: Option<u32>,
    /// The number it was built with, or one that was made up to keep that private.
    pub hardware: Option<String>,
    /// The one people use first.
    pub addresses: Vec<IpAddr>,
    pub router: Option<IpAddr>,
    /// In bytes, since it was switched on.
    pub received: u64,
    pub sent: u64,
}

/// The network at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    /// The one in use comes first.
    pub adapters: Vec<Adapter>,
    /// The tunnel that everything goes through, if there is one.
    pub tunnel: Option<String>,
    pub name_servers: Vec<IpAddr>,
    /// The router's answer. `None` without a router, or where nobody may ask it.
    pub delay: Option<Delay>,
    /// Empty at the first look, which has nothing to compare with.
    pub programs: Vec<Program>,
    /// What went through the adapters and is none of theirs. `None` at the first look.
    pub rest: Option<Rates>,
}

impl Network {
    /// The adapter in use.
    pub fn connected(&self) -> Option<&Adapter> {
        self.adapters.first().filter(|a| a.contact == Contact::Connected)
    }
}

/// After so long the next look is a first one again: what went on in between is no speed.
const STALE: Duration = Duration::from_secs(10);

/// Looks at the network again and again.
#[derive(Debug)]
pub struct NetworkWatch {
    root: Root,
    /// Only the real machine is asked over sockets, not a pretended one.
    kernel: Option<Netlink>,
    air: Air,
    traffic: Traffic,
    total: RateMeter,
    last: Option<Instant>,
    asked: u16,
    /// The names of adapters do not change, and take a long list to look up.
    models: BTreeMap<String, Option<String>>,
    /// The best generation that a network has shown. While nothing is sent, the packets in between
    /// are of an older kind.
    generation: Option<(String, u8)>,
}

impl NetworkWatch {
    pub fn new(root: Root) -> NetworkWatch {
        NetworkWatch {
            kernel: root.is_real().then(|| Netlink::open(Desk::Route).ok()).flatten(),
            root,
            air: Air::default(),
            traffic: Traffic::default(),
            total: RateMeter::default(),
            last: None,
            asked: 0,
            models: BTreeMap::new(),
            generation: None,
        }
    }

    /// The first look is quick, and only from the next one on the router is asked. That takes up to a
    /// second if it does not answer.
    pub fn look(&mut self, now: Instant) -> Network {
        let addresses = self.kernel.as_mut().map(addresses).unwrap_or_default();
        let routers = routers(&self.root);
        let mut found = self.root.list("/sys/class/net");
        found.retain(|dir| dir.join("device").exists());
        let mut adapters: Vec<Adapter> = found.iter().map(|dir| self.adapter(dir, &addresses, &routers)).collect();
        // The one with the way out, then the others that are connected.
        adapters.sort_by_key(|a| (a.contact != Contact::Connected, routers.iter().position(|r| r.0 == a.name).unwrap_or(usize::MAX)));

        let elapsed = self.last.replace(now).map(|last| now.saturating_duration_since(last)).filter(|&e| e < STALE);
        let total = self.total.sample(net_totals(&self.root), elapsed);
        let programs = if self.root.is_real() { self.traffic.look(&self.root, elapsed) } else { Vec::new() };
        let theirs = |of: fn(&Rates) -> f64| programs.iter().map(|p| of(&p.rates)).sum::<f64>();
        let rest = total.map(|t| Rates {
            input: (t.input - theirs(|r| r.input)).max(0.0),
            output: (t.output - theirs(|r| r.output)).max(0.0),
        });
        let mut network = Network {
            tunnel: self.tunnel(&addresses),
            name_servers: name_servers(&self.root),
            delay: None,
            programs,
            rest,
            adapters,
        };
        if let Some((router, index)) = network.connected().and_then(|a| Some((a.router?, index(&self.root, &a.name)?)))
            && elapsed.is_some()
            && self.root.is_real()
        {
            self.asked = self.asked.wrapping_add(1);
            network.delay = ping::ask(router, index, self.asked).ok();
        }
        network
    }

    fn adapter(&mut self, dir: &Path, addresses: &[(u32, IpAddr)], routers: &[(String, IpAddr)]) -> Adapter {
        let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let index = number::<u32>(&dir.join("ifindex"));
        let is_wifi = dir.join("phy80211").exists() || dir.join("wireless").exists();
        let medium = match text(&dir.join("uevent")) {
            _ if is_wifi => Medium::Wifi,
            Some(about) if about.lines().any(|l| l == "DEVTYPE=wwan") => Medium::Mobile,
            _ => Medium::Cable,
        };
        // Reading it fails while the adapter is off.
        let carrier = number::<u8>(&dir.join("carrier")) == Some(1);
        let contact = match is_off(dir) {
            true => Contact::Off,
            false if carrier => Contact::Connected,
            false => Contact::None,
        };
        let connected = contact == Contact::Connected;
        let mut wifi = index.filter(|_| is_wifi && connected && self.root.is_real()).and_then(|i| self.air.connection(i));
        if let Some(wifi) = &mut wifi {
            self.remember(wifi);
        }
        // An adapter can be part of a bridge, which then has the address and the router.
        let names = with_uppers(dir);
        let numbers: Vec<u32> = names.iter().filter_map(|n| self::index(&self.root, n)).collect();
        let model = self.models.entry(name.clone()).or_insert_with(|| model(&self.root, dir)).clone();
        let count = |file: &str| number(&dir.join("statistics").join(file)).unwrap_or(0);
        Adapter {
            medium,
            model,
            driver: std::fs::read_link(dir.join("device/driver")).ok().and_then(|d| Some(d.file_name()?.to_string_lossy().into_owned())),
            contact,
            wifi,
            saving: if is_wifi { saving_of(&self.root, &mut self.air, dir) } else { None },
            speed: number::<i64>(&dir.join("speed")).filter(|&s| s > 0 && medium == Medium::Cable && connected).map(|s| s as u32),
            hardware: text(&dir.join("address")).filter(|a| !a.is_empty()),
            addresses: addresses.iter().filter(|a| numbers.contains(&a.0)).map(|a| a.1).collect(),
            router: routers.iter().find(|r| names.contains(&r.0)).map(|r| r.1),
            received: count("rx_bytes"),
            sent: count("tx_bytes"),
            name,
        }
    }

    fn remember(&mut self, wifi: &mut Wifi) {
        let best = self.generation.take().filter(|(network, _)| *network == wifi.network).map(|g| g.1);
        wifi.generation = wifi.generation.max(best);
        self.generation = wifi.generation.map(|g| (wifi.network.clone(), g));
    }

    /// The tunnel that has the way out. Nothing is sent to find that out: the kernel picks the address
    /// to send from as soon as it knows where to. The two are in books only.
    fn tunnel(&self, addresses: &[(u32, IpAddr)]) -> Option<String> {
        if !self.root.is_real() {
            return None;
        }
        let from = |own: IpAddr, to: IpAddr| {
            let socket = UdpSocket::bind((own, 0)).ok()?;
            socket.connect((to, 9)).ok()?;
            Some(socket.local_addr().ok()?.ip())
        };
        let own = from(Ipv4Addr::UNSPECIFIED.into(), Ipv4Addr::new(192, 0, 2, 1).into())
            .or_else(|| from(Ipv6Addr::UNSPECIFIED.into(), Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into()))?;
        let index = addresses.iter().find(|a| a.1 == own)?.0;
        let dir = self.root.list("/sys/class/net").into_iter().find(|d| number(&d.join("ifindex")) == Some(index))?;
        is_tunnel(&dir).then(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))?
    }
}

fn index(root: &Root, name: &str) -> Option<u32> {
    number(&root.path(&format!("/sys/class/net/{name}/ifindex")))
}

/// Whether somebody switched an adapter off. The laptop's key for that reaches it as a switch of its own.
fn is_off(dir: &Path) -> bool {
    const UP: u32 = 1;
    let flags = text(&dir.join("flags")).and_then(|f| u32::from_str_radix(f.trim_start_matches("0x"), 16).ok());
    let switches = std::fs::read_dir(dir.join("phy80211")).into_iter().flatten().flatten().map(|e| e.path());
    let mut switches = switches.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rfkill")));
    let is_set = |switch: PathBuf| ["soft", "hard"].iter().any(|kind| number(&switch.join(kind)) == Some(1u8));
    flags.is_some_and(|f| f & UP == 0) || switches.any(is_set)
}

/// Point-to-point connections that are made of software: WireGuard, OpenVPN and the like.
fn is_tunnel(dir: &Path) -> bool {
    const NOTHING_BELOW: u32 = 65534;
    const POINT_TO_POINT: u32 = 512;
    let kind = number::<u32>(&dir.join("type"));
    !dir.join("device").exists() && (matches!(kind, Some(NOTHING_BELOW | POINT_TO_POINT)) || dir.join("tun_flags").exists())
}

/// An adapter and what it is part of, by their names.
fn with_uppers(dir: &Path) -> Vec<String> {
    let mut names = vec![dir.file_name().unwrap_or_default().to_string_lossy().into_owned()];
    let mut i = 0;
    while let Some(name) = names.get(i) {
        let above = std::fs::read_dir(dir.with_file_name(name)).into_iter().flatten().flatten();
        let above: Vec<String> = above.filter_map(|e| e.file_name().to_str()?.strip_prefix("upper_").map(str::to_owned)).collect();
        above.into_iter().filter(|n| !is_tunnel(&dir.with_file_name(n))).for_each(|n| if !names.contains(&n) { names.push(n) });
        i += 1;
    }
    names
}

/// The name of an adapter without what everybody knows: "MT7922 802.11ax PCI Express Wireless Network
/// Adapter" is a "MT7922".
fn model(root: &Root, dir: &Path) -> Option<String> {
    let device = dir.join("device");
    // One on a USB port says its own name, in the folder above.
    let own = || text(&device.canonicalize().ok()?.parent()?.join("product"));
    let name = chips::listed(root, &device).or_else(own)?;
    let name = name.split(" [").next().unwrap_or(&name).replace("(802.11ax)", "");
    let ends = [" PCI Express", " PCIe", " 802.11", " Wireless", " Gigabit Ethernet", " Ethernet Controller", " Network Adapter"];
    let end = ends.iter().filter_map(|e| name.find(e)).min().unwrap_or(name.len());
    Some(name[..end].trim().to_owned()).filter(|n| !n.is_empty())
}

/// Every address of this machine with the number of its adapter, those people use first.
fn addresses(kernel: &mut Netlink) -> Vec<(u32, IpAddr)> {
    const GET_ADDRESS: u16 = 22;
    let list = kernel.list(GET_ADDRESS, &[0; 8]).unwrap_or_default();
    let mut found: Vec<(u32, IpAddr)> = list.iter().filter_map(|m| address(m)).collect();
    found.sort_by_key(|a| (a.0, a.1.is_ipv6()));
    found
}

/// One address out of the kernel's list, unless it is only for the network behind the next cable, or
/// of the kind that changes every day so that nobody is recognised by it.
fn address(m: &[u8]) -> Option<(u32, IpAddr)> {
    const ADDRESS: u16 = 1;
    const LOCAL: u16 = 2;
    const FLAGS: u16 = 8;
    /// Temporary, no longer to be used, not yet checked, and found to belong to somebody else.
    const PASSING: u32 = 0x01 | 0x20 | 0x40 | 0x08;
    const EVERYWHERE: u8 = 0;
    let (family, scope, index) = (*m.first()?, *m.get(3)?, u32_at(m, 4)?);
    let list = m.get(8..)?;
    let value = find(list, LOCAL).or_else(|| find(list, ADDRESS))?;
    let address = match (family, value.len()) {
        (2, 4) => IpAddr::from(<[u8; 4]>::try_from(value).ok()?),
        (10, 16) => IpAddr::from(<[u8; 16]>::try_from(value).ok()?),
        _ => return None,
    };
    let flags = find(list, FLAGS).and_then(|f| u32_at(f, 0)).unwrap_or_else(|| u32::from(m[2]));
    let is_for_people = address.is_ipv4() || (scope == EVERYWHERE && flags & PASSING == 0);
    is_for_people.then_some((index, address))
}

/// The routers that lead out, each with the name of the adapter that reaches it, the best way first.
fn routers(root: &Root) -> Vec<(String, IpAddr)> {
    let mut found: Vec<(bool, u32, String, IpAddr)> = Vec::new();
    // Interface, destination, gateway, flags, two counters, metric, mask: numbers as they lie in memory.
    for line in text(&root.path("/proc/net/route")).unwrap_or_default().lines().skip(1) {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        let hex = |i: usize| u32::from_str_radix(f.get(i)?, 16).ok();
        if let (Some(0), Some(0), Some(gateway @ 1..), Some(Ok(metric))) = (hex(1), hex(7), hex(2), f.get(6).map(|m| m.parse())) {
            found.push((false, metric, f[0].to_owned(), Ipv4Addr::from(gateway.to_ne_bytes()).into()));
        }
    }
    // Destination and its length, source and its length, next hop, metric, two counters, flags, interface.
    for line in text(&root.path("/proc/net/ipv6_route")).unwrap_or_default().lines() {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        let [to, "00", _, _, next, metric, _, _, _, name] = f[..] else { continue };
        let (Ok(0), Ok(next @ 1..), Ok(metric)) = (u128::from_str_radix(to, 16), u128::from_str_radix(next, 16), u32::from_str_radix(metric, 16)) else {
            continue;
        };
        found.push((true, metric, name.to_owned(), Ipv6Addr::from(next).into()));
    }
    found.sort();
    found.into_iter().map(|(_, _, name, router)| (name, router)).collect()
}

/// Who is asked for the addresses of names. Where a service of this machine takes the questions, the
/// ones it passes them on to.
fn name_servers(root: &Root) -> Vec<IpAddr> {
    let list = |path: &str| -> Vec<IpAddr> {
        let lines = text(&root.path(path)).unwrap_or_default();
        let servers = lines.lines().filter_map(|l| l.strip_prefix("nameserver")?.trim().split('%').next()?.parse().ok());
        servers.collect()
    };
    let mut servers = list("/etc/resolv.conf");
    if servers.iter().all(IpAddr::is_loopback) {
        let behind = list("/run/systemd/resolve/resolv.conf");
        if !behind.is_empty() {
            servers = behind;
        }
    }
    let mut seen = Vec::new();
    servers.retain(|s| !seen.contains(s) && { seen.push(*s); true });
    servers
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::time::Duration;

    use super::*;
    use crate::fixture::Fixture;
    use crate::netlink::put;

    /// A laptop with a socket for a cable and a Wi-Fi adapter, on the latter.
    fn laptop() -> Fixture {
        let f = Fixture::new();
        f.remove("/sys/class/net");
        for (name, index, carrier) in [("eno1", 2, None), ("wlan0", 3, Some("1"))] {
            let dir = format!("/sys/class/net/{name}");
            f.set(&format!("{dir}/ifindex"), &index.to_string());
            f.set(&format!("{dir}/flags"), "0x1003");
            f.set(&format!("{dir}/type"), "1");
            f.set(&format!("{dir}/address"), "02:00:00:00:00:01");
            f.set(&format!("{dir}/device/uevent"), "");
            f.set(&format!("{dir}/statistics/rx_bytes"), "1000");
            f.set(&format!("{dir}/statistics/tx_bytes"), "200");
            if let Some(carrier) = carrier {
                f.set(&format!("{dir}/carrier"), carrier);
            }
        }
        f.set("/sys/class/net/wlan0/phy80211/rfkill0/soft", "0");
        f.set("/sys/class/net/wlan0/phy80211/rfkill0/hard", "0");
        f.set("/sys/class/net/docker0/type", "1");
        f.set(
            "/proc/net/route",
            "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
             wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
             wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n",
        );
        f
    }

    fn look(f: &Fixture) -> Network {
        NetworkWatch::new(f.root()).look(Instant::now())
    }

    #[test]
    fn the_adapter_in_use_comes_first() {
        let n = look(&laptop());
        assert_eq!(n.adapters.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["wlan0", "eno1"], "and docker0 is none");
        let wlan = n.connected().expect("connected");
        assert_eq!((wlan.medium, wlan.contact, wlan.router), (Medium::Wifi, Contact::Connected, Some("192.168.1.1".parse().expect("v4"))));
        assert_eq!((wlan.received, wlan.sent), (1000, 200));
        assert_eq!((n.adapters[1].medium, n.adapters[1].contact), (Medium::Cable, Contact::None));
        assert_eq!((n.delay, n.tunnel, n.rest), (None, None, None), "a pretended machine is asked nothing");
    }

    #[test]
    fn a_cable_is_as_fast_as_it_says() {
        let f = laptop();
        f.set("/sys/class/net/eno1/carrier", "1");
        f.set("/sys/class/net/eno1/speed", "2500");
        f.set(
            "/proc/net/route",
            "Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT\n\
             wlan0 00000000 0101A8C0 0003 0 0 600 00000000 0 0 0\neno1 00000000 0100000A 0003 0 0 100 00000000 0 0 0\n",
        );
        let n = look(&f);
        let first = n.connected().expect("connected");
        assert_eq!((first.name.as_str(), first.speed, first.router), ("eno1", Some(2500), Some("10.0.0.1".parse().expect("v4"))));
        assert_eq!(n.adapters[1].contact, Contact::Connected);
    }

    #[test]
    fn an_adapter_can_be_switched_off() {
        let f = laptop();
        f.set("/sys/class/net/wlan0/phy80211/rfkill0/hard", "1");
        f.set("/sys/class/net/eno1/flags", "0x1002");
        let n = look(&f);
        assert_eq!((n.connected(), n.adapters.iter().all(|a| a.contact == Contact::Off)), (None, true));
    }

    #[test]
    fn a_bridge_has_the_address_and_the_router_of_its_adapter() {
        let f = laptop();
        f.set("/sys/class/net/br0/ifindex", "9");
        f.set("/sys/class/net/eno1/upper_br0/x", "");
        f.set("/sys/class/net/eno1/carrier", "1");
        f.set("/proc/net/route", "head\nbr0 00000000 0100000A 0003 0 0 100 00000000 0 0 0\n");
        let dir = f.root().path("/sys/class/net/eno1");
        assert_eq!(with_uppers(&dir), ["eno1", "br0"]);
        let addresses = [(9, "10.0.0.7".parse().expect("v4")), (3, "192.168.1.2".parse().expect("v4"))];
        let eno = NetworkWatch::new(f.root()).adapter(&dir, &addresses, &routers(&f.root()));
        assert_eq!((eno.addresses, eno.router), (vec![addresses[0].1], Some("10.0.0.1".parse().expect("v4"))));
    }

    #[test]
    fn a_tunnel_is_told_from_a_bridge() {
        let f = laptop();
        f.set("/sys/class/net/wg0/type", "65534");
        f.set("/sys/class/net/tap0/type", "1");
        f.set("/sys/class/net/tap0/tun_flags", "0x1002");
        let is = |name: &str| is_tunnel(&f.root().path(&format!("/sys/class/net/{name}")));
        assert_eq!(["wg0", "tap0", "docker0", "wlan0"].map(is), [true, true, false, false]);
    }

    #[test]
    fn routers_come_in_the_order_they_are_used() {
        let f = laptop();
        f.set(
            "/proc/net/ipv6_route",
            "00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000258 00000001 00000000 00000003    wlan0\n\
             fe800000000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000400 00000001 00000000 00000001    wlan0\n",
        );
        let ip = |s: &str| s.parse::<IpAddr>().expect("an address");
        assert_eq!(routers(&f.root()), [("wlan0".to_owned(), ip("192.168.1.1")), ("wlan0".to_owned(), ip("fe80::1"))]);
        f.set("/proc/net/route", "head only");
        assert_eq!(look(&f).connected().and_then(|a| a.router), Some(ip("fe80::1")), "without the older protocol");
    }

    #[test]
    fn the_servers_behind_a_service_of_this_machine_are_shown() {
        let f = laptop();
        let ip = |s: &str| s.parse::<IpAddr>().expect("an address");
        f.set("/etc/resolv.conf", "# made by somebody\nnameserver 192.168.1.1\nnameserver 192.168.1.1\nnameserver fe80::1%wlan0\nsearch lan\n");
        f.set("/run/systemd/resolve/resolv.conf", "nameserver 9.9.9.9\n");
        assert_eq!(name_servers(&f.root()), [ip("192.168.1.1"), ip("fe80::1")]);
        f.set("/etc/resolv.conf", "nameserver 127.0.0.53\noptions edns0\n");
        assert_eq!(name_servers(&f.root()), [ip("9.9.9.9")]);
        f.remove("/run/systemd/resolve/resolv.conf");
        assert_eq!(name_servers(&f.root()), [ip("127.0.0.53")], "all that is known");
    }

    #[test]
    fn adapters_go_by_their_short_names() {
        let f = laptop();
        let device = "/sys/class/net/wlan0/device";
        for (listed, short) in [
            ("MT7922 802.11ax PCI Express Wireless Network Adapter", "MT7922"),
            ("RTL8111/8168/8211/8411 PCI Express Gigabit Ethernet Controller", "RTL8111/8168/8211/8411"),
            ("Wi-Fi 6E(802.11ax) AX210/AX1675* 2x2 [Typhoon Peak]", "Wi-Fi 6E AX210/AX1675* 2x2"),
            ("Ethernet Controller I225-V", "Ethernet Controller I225-V"),
        ] {
            f.set(&format!("{device}/vendor"), "0x14c3");
            f.set(&format!("{device}/device"), "0x0616");
            f.set("/usr/share/hwdata/pci.ids", &format!("14c3  A maker\n\t0616  {listed}\n"));
            assert_eq!(model(&f.root(), &f.root().path("/sys/class/net/wlan0")).as_deref(), Some(short));
        }
    }

    #[test]
    fn an_adapter_on_a_port_says_its_own_name() {
        let f = laptop();
        f.remove("/sys/class/net/eno1/device");
        f.set("/sys/devices/usb1/1-4/product", "USB 10/100/1000 LAN");
        f.set("/sys/devices/usb1/1-4/1-4:1.0/uevent", "");
        let dir = f.root().path("/sys/class/net/eno1");
        symlink(f.root().path("/sys/devices/usb1/1-4/1-4:1.0"), dir.join("device")).expect("a link");
        assert_eq!(model(&f.root(), &dir).as_deref(), Some("USB 10/100/1000 LAN"));
        fs::remove_file(dir.join("device")).expect("unplugged");
        assert_eq!(model(&f.root(), &dir), None);
    }

    #[test]
    fn a_network_keeps_the_best_generation_it_has_shown() {
        let mut watch = NetworkWatch::new(laptop().root());
        let mut see = |network: &str, generation| {
            let mut wifi = Wifi { network: network.into(), generation, ..Wifi::default() };
            watch.remember(&mut wifi);
            wifi.generation
        };
        assert_eq!([see("a", None), see("a", Some(6)), see("a", None), see("a", Some(4))], [None, Some(6), Some(6), Some(6)]);
        assert_eq!([see("b", None), see("a", Some(5))], [None, Some(5)], "another network");
    }

    #[test]
    fn passing_addresses_are_left_out() {
        let described = |family: u8, flags: u32, scope: u8, address: &[u8]| {
            let mut m = vec![family, 24, 0, scope, 3, 0, 0, 0];
            put(&mut m, 1, address);
            put(&mut m, 8, &flags.to_ne_bytes());
            m
        };
        let v6 = [0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5];
        assert_eq!(address(&described(2, 0x80, 0, &[192, 168, 1, 2])), Some((3, "192.168.1.2".parse().expect("v4"))));
        assert_eq!(address(&described(10, 0x80, 0, &v6)), Some((3, "2001:db8::5".parse().expect("v6"))));
        assert_eq!(address(&described(10, 0x01, 0, &v6)), None, "temporary");
        assert_eq!(address(&described(10, 0x80, 253, &v6)), None, "for this cable only");
        assert_eq!(address(&[10, 64]), None);
    }

    /// Whatever this machine has, looking does no harm, and a second look follows the first.
    #[test]
    fn a_real_machine_can_be_looked_at() {
        let (mut watch, start) = (NetworkWatch::new(Root::default()), Instant::now());
        let first = watch.look(start);
        assert_eq!((first.delay, first.rest, first.programs), (None, None, vec![]), "quick, and nothing to compare with");
        let n = watch.look(start + Duration::from_secs(1));
        assert!(n.adapters.is_empty() || n.rest.is_some());
        assert!(n.connected().is_none_or(|a| !a.name.is_empty()));
        assert_eq!(watch.look(start + STALE * 2).rest, None, "nobody was looking for a while");
    }
}
