//! What a Wi-Fi adapter is connected to and how well, and whether it sleeps between packets, as the
//! kernel's `nl80211` has it.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::netlink::{Answers, Desk, Netlink, attributes, command, family, find, put, u16_at, u32_at};
use crate::sys::{Root, number};

/// The connection of a Wi-Fi adapter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    /// What the network calls itself.
    pub network: String,
    /// In dBm: -30 next to the access point, -90 where it can hardly be heard.
    pub signal: Option<i8>,
    /// In MHz: of the channel, and how much of the air around it is used.
    pub frequency: Option<u32>,
    pub width: Option<u16>,
    /// The number in "Wi-Fi 6".
    pub generation: Option<u8>,
    /// What both sides agreed on last, in Mbit/s.
    pub receives: Option<f32>,
    pub sends: Option<f32>,
}

impl Wifi {
    /// How good the signal is, from 0 to 1: full from -50 dBm, where more does not help any more.
    pub fn strength(&self) -> Option<f32> {
        self.signal.map(|dbm| ((f32::from(dbm) + 100.0) / 50.0).clamp(0.0, 1.0))
    }

    pub fn channel(&self) -> Option<u32> {
        Some(match self.frequency? {
            2484 => 14,
            f @ 2412..2484 => (f - 2407) / 5,
            5935 => 2,
            f @ 5955..=7115 => (f - 5950) / 5,
            f @ 5000..5935 => (f - 5000) / 5,
            _ => return None,
        })
    }

    /// The band in GHz, as it is printed on access points.
    pub fn band(&self) -> Option<&'static str> {
        Some(match self.frequency? {
            2400..2500 => "2.4",
            4900..5925 => "5",
            5925..7200 => "6",
            _ => return None,
        })
    }
}

const GET_INTERFACE: u8 = 5;
const GET_STATION: u8 = 17;
const SET_POWER_SAVE: u8 = 61;
const GET_POWER_SAVE: u8 = 62;

const IFINDEX: u16 = 3;
const IFTYPE: u16 = 5;
const STA_INFO: u16 = 21;
const WIPHY_FREQ: u16 = 38;
const SSID: u16 = 52;
const PS_STATE: u16 = 93;
const CHANNEL_WIDTH: u16 = 159;
const MLO_LINKS: u16 = 312;

/// Everybody who wants to know something of the Wi-Fi adapters goes through here.
#[derive(Debug, Default)]
pub(crate) struct Air {
    kernel: Option<(Netlink, u16)>,
}

impl Air {
    /// The connection of the adapter with this number, if it has one.
    pub fn connection(&mut self, index: u32) -> Option<Wifi> {
        let interface = self.ask(GET_INTERFACE, index, None).ok()?;
        let stations = self.list(GET_STATION, index).unwrap_or_default();
        connection(interface.first()?.get(4..)?, stations.first().and_then(|s| s.get(4..)))
    }

    /// Whether the adapter sleeps between packets.
    pub fn saving(&mut self, index: u32) -> Option<bool> {
        let answers = self.ask(GET_POWER_SAVE, index, None).ok()?;
        Some(u32_at(find(answers.first()?.get(4..)?, PS_STATE)?, 0)? == 1)
    }

    /// Only for the administrator.
    pub fn save(&mut self, index: u32, on: bool) -> io::Result<()> {
        self.ask(SET_POWER_SAVE, index, Some((PS_STATE, u32::from(on)))).map(|_| ())
    }

    fn ask(&mut self, what: u8, index: u32, extra: Option<(u16, u32)>) -> Answers {
        self.send(what, index, extra, Netlink::ask)
    }

    fn list(&mut self, what: u8, index: u32) -> Answers {
        self.send(what, index, None, Netlink::list)
    }

    fn send(&mut self, what: u8, index: u32, extra: Option<(u16, u32)>, send: fn(&mut Netlink, u16, &[u8]) -> Answers) -> Answers {
        if self.kernel.is_none() {
            let mut netlink = Netlink::open(Desk::Generic)?;
            let id = family(&mut netlink, "nl80211")?;
            self.kernel = Some((netlink, id));
        }
        let Some((netlink, id)) = &mut self.kernel else { return Err(io::ErrorKind::NotFound.into()) };
        let mut body = command(what);
        put(&mut body, IFINDEX, &index.to_ne_bytes());
        if let Some((kind, value)) = extra {
            put(&mut body, kind, &value.to_ne_bytes());
        }
        send(netlink, *id, &body)
    }
}

/// Puts together what the kernel says of an adapter and of the access point it talks to.
fn connection(interface: &[u8], station: Option<&[u8]>) -> Option<Wifi> {
    /// A device that uses a network, as opposed to one that offers it.
    const STATION: u32 = 2;
    let number = |list, kind| u32_at(find(list, kind)?, 0);
    if number(interface, IFTYPE) != Some(STATION) {
        return None;
    }
    let network = String::from_utf8_lossy(find(interface, SSID)?).into_owned();
    // Wi-Fi 7 can use several channels at once, each with an entry of its own.
    let link = find(interface, MLO_LINKS).and_then(|links| attributes(links).map(|l| l.1).find(|l| find(l, WIPHY_FREQ).is_some()));
    let of_link = |kind| number(interface, kind).or_else(|| number(link?, kind));
    let mut wifi = Wifi {
        network,
        frequency: of_link(WIPHY_FREQ),
        width: of_link(CHANNEL_WIDTH).and_then(width),
        ..Wifi::default()
    };
    if let Some(info) = station.and_then(|s| find(s, STA_INFO)) {
        const SIGNAL: u16 = 7;
        const SIGNAL_AVERAGE: u16 = 13;
        const SENDS: u16 = 8;
        const RECEIVES: u16 = 14;
        let dbm = |kind| find(info, kind).and_then(|v| v.first()).map(|&v| v as i8).filter(|&dbm| dbm < 0);
        wifi.signal = dbm(SIGNAL_AVERAGE).or_else(|| dbm(SIGNAL));
        let [sends, receives] = [SENDS, RECEIVES].map(|kind| find(info, kind));
        (wifi.sends, wifi.receives) = (sends.and_then(speed), receives.and_then(speed));
        wifi.generation = [sends, receives].into_iter().flatten().filter_map(generation).max();
    }
    Some(wifi)
}

/// In MHz.
fn width(code: u32) -> Option<u16> {
    Some(match code {
        0 | 1 => 20,
        2 => 40,
        3 => 80,
        4 | 5 => 160,
        13 => 320,
        _ => return None,
    })
}

/// In Mbit/s, from tenths of it.
fn speed(rate: &[u8]) -> Option<f32> {
    const SHORT: u16 = 1;
    const LONG: u16 = 5;
    let tenths = find(rate, LONG).and_then(|v| u32_at(v, 0)).or_else(|| find(rate, SHORT).and_then(|v| u16_at(v, 0)).map(u32::from))?;
    Some(tenths as f32 / 10.0)
}

/// Every generation packs its data in a way of its own.
fn generation(rate: &[u8]) -> Option<u8> {
    const WAYS: [(u16, u8); 4] = [(19, 7), (13, 6), (6, 5), (2, 4)];
    WAYS.iter().find(|way| find(rate, way.0).is_some()).map(|way| way.1)
}

/// Decides whether the Wi-Fi adapters sleep between packets. That saves some power, and what comes in
/// meanwhile has to wait at the access point.
#[derive(Debug)]
pub struct WifiPower {
    root: Root,
    air: Air,
    /// What the adapters did before they were told otherwise here.
    before: BTreeMap<PathBuf, bool>,
}

impl WifiPower {
    pub fn new(root: Root) -> WifiPower {
        WifiPower { root, air: Air::default(), before: BTreeMap::new() }
    }

    /// Makes all adapters sleep or stay awake. Programs that connect to a network set this, too, so it
    /// has to be looked at again and again. `None` gives back what they did before.
    pub fn set(&mut self, saving: Option<bool>) -> Result<(), String> {
        let mut result = Ok(());
        let Some(saving) = saving else {
            for (adapter, before) in std::mem::take(&mut self.before) {
                if adapter.exists() {
                    result = result.and(self.tell(&adapter, before));
                }
            }
            return result;
        };
        for adapter in adapters(&self.root) {
            let Some(now) = saving_of(&self.root, &mut self.air, &adapter).filter(|now| *now != saving) else { continue };
            result = result.and(self.tell(&adapter, saving));
            self.before.entry(adapter).or_insert(now);
        }
        result
    }

    fn tell(&mut self, adapter: &Path, saving: bool) -> Result<(), String> {
        if !self.root.is_real() {
            return self.root.write(&adapter.join(PRETENDED), u8::from(saving));
        }
        let index = number(&adapter.join("ifindex")).ok_or("the adapter is gone")?;
        match self.air.save(index, saving) {
            // It cannot, or not while it is an access point itself.
            Err(e) if e.raw_os_error() == Some(NOT_SUPPORTED) => Ok(()),
            result => result.map_err(|e| e.to_string()),
        }
    }
}

const NOT_SUPPORTED: i32 = 95;

/// Where a pretended machine keeps what the kernel only tells over a socket.
const PRETENDED: &str = "power_save";

/// The folders of all Wi-Fi adapters.
fn adapters(root: &Root) -> Vec<PathBuf> {
    let mut found = root.list("/sys/class/net");
    found.retain(|dir| dir.join("phy80211").exists());
    found
}

/// Whether an adapter sleeps between packets, if it can.
pub(crate) fn saving_of(root: &Root, air: &mut Air, adapter: &Path) -> Option<bool> {
    match root.is_real() {
        true => air.saving(number(&adapter.join("ifindex"))?),
        false => number::<u8>(&adapter.join(PRETENDED)).map(|v| v == 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    fn list(of: &[(u16, &[u8])]) -> Vec<u8> {
        let mut list = Vec::new();
        of.iter().for_each(|(kind, value)| put(&mut list, *kind, value));
        list
    }

    fn word(value: u32) -> [u8; 4] {
        value.to_ne_bytes()
    }

    #[test]
    fn a_connection_is_put_together_from_what_the_kernel_says() {
        let interface = list(&[(IFINDEX, &word(3)), (IFTYPE, &word(2)), (SSID, "Café 5G".as_bytes()), (WIPHY_FREQ, &word(5180)), (CHANNEL_WIDTH, &word(3))]);
        let sends = list(&[(1, &9608u16.to_ne_bytes()), (5, &word(9608)), (13, &[9]), (14, &[2])]);
        let receives = list(&[(1, &60u16.to_ne_bytes()), (5, &word(60))]);
        let info = list(&[(7, &[(-61i8) as u8]), (13, &[(-58i8) as u8]), (8, &sends), (14, &receives)]);
        let station = list(&[(STA_INFO, &info)]);
        let wifi = connection(&interface, Some(&station)).expect("connected");
        let expected = Wifi {
            network: "Café 5G".into(),
            signal: Some(-58),
            frequency: Some(5180),
            width: Some(80),
            generation: Some(6),
            receives: Some(6.0),
            sends: Some(960.8),
        };
        assert_eq!(wifi, expected);
        assert_eq!((wifi.channel(), wifi.band()), (Some(36), Some("5")));
        assert!((wifi.strength().expect("a signal") - 0.84).abs() < 1e-3);
    }

    #[test]
    fn a_connection_over_several_channels_is_shown_by_its_first() {
        let first = list(&[(WIPHY_FREQ, &word(5955)), (CHANNEL_WIDTH, &word(13))]);
        let links = list(&[(0, &list(&[(313, &[0])])), (1, &first)]);
        let wifi = connection(&list(&[(IFTYPE, &word(2)), (SSID, b"seven"), (MLO_LINKS, &links)]), None).expect("connected");
        assert_eq!((wifi.band(), wifi.channel(), wifi.width), (Some("6"), Some(1), Some(320)));
        assert_eq!((wifi.signal, wifi.generation, wifi.strength()), (None, None, None));
    }

    #[test]
    fn an_adapter_without_a_network_has_no_connection() {
        assert_eq!(connection(&list(&[(IFTYPE, &word(2))]), None), None);
        assert_eq!(connection(&list(&[(IFTYPE, &word(3)), (SSID, b"mine")]), None), None, "it offers one");
        assert_eq!(connection(&[], None), None);
    }

    #[test]
    fn channels_and_bands_as_on_the_access_point() {
        let at = |frequency| Wifi { frequency: Some(frequency), ..Wifi::default() };
        for (frequency, channel, band) in
            [(2412, 1, "2.4"), (2472, 13, "2.4"), (2484, 14, "2.4"), (5180, 36, "5"), (5825, 165, "5"), (5885, 177, "5"), (5935, 2, "6"), (5955, 1, "6"), (7115, 233, "6")]
        {
            assert_eq!((at(frequency).channel(), at(frequency).band()), (Some(channel), Some(band)), "{frequency}");
        }
        assert_eq!((at(60_480).channel(), at(60_480).band()), (None, None));
    }

    #[test]
    fn the_signal_is_full_long_before_it_is_perfect() {
        let at = |signal| Wifi { signal: Some(signal), ..Wifi::default() }.strength();
        assert_eq!([at(-30), at(-50), at(-75), at(-100), at(-110)], [Some(1.0), Some(1.0), Some(0.5), Some(0.0), Some(0.0)]);
    }

    #[test]
    fn an_adapter_gets_its_habit_back() {
        const SAVES: &str = "/sys/class/net/wlan7/power_save";
        let f = Fixture::new();
        f.set("/sys/class/net/wlan7/phy80211/index", "0");
        f.set("/sys/class/net/eno7/type", "1");
        f.set(SAVES, "1");
        let mut power = WifiPower::new(f.root());
        assert_eq!((power.set(None), power.set(Some(true)), f.writes().len()), (Ok(()), Ok(()), 0), "nothing to do");
        assert_eq!((power.set(Some(false)), f.get(SAVES)), (Ok(()), "0".into()));
        assert_eq!((power.set(Some(false)), f.writes().len()), (Ok(()), 1), "only once");
        f.set(SAVES, "1");
        assert_eq!((power.set(Some(false)), f.get(SAVES)), (Ok(()), "0".into()), "again, after somebody connected");
        assert_eq!((power.set(None), f.get(SAVES)), (Ok(()), "1".into()));
        f.set(SAVES, "0");
        assert_eq!((power.set(None), f.get(SAVES)), (Ok(()), "0".into()), "from now on it is not ours");
    }

    #[test]
    fn an_adapter_that_was_pulled_out_is_no_trouble() {
        let f = Fixture::new();
        f.set("/sys/class/net/wlan7/phy80211/index", "0");
        assert_eq!(WifiPower::new(f.root()).set(Some(false)), Ok(()), "one that cannot is left alone");
        f.set("/sys/class/net/wlan7/power_save", "1");
        let mut power = WifiPower::new(f.root());
        assert_eq!(power.set(Some(false)), Ok(()));
        f.remove("/sys/class/net/wlan7");
        assert_eq!((power.set(Some(false)), power.set(None)), (Ok(()), Ok(())));
    }

    /// Whatever this machine has, asking does no harm.
    #[test]
    fn an_adapter_that_is_not_there_is_not_connected() {
        let mut air = Air::default();
        assert_eq!((air.connection(u32::MAX), air.saving(u32::MAX)), (None, None));
    }
}
