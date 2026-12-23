//! Tells systemd how the service is doing.

use std::ffi::OsString;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::time::Duration;

/// The way to systemd, if it started this process.
#[derive(Debug)]
pub struct Notifier {
    socket: Option<(UnixDatagram, SocketAddr)>,
    watchdog: Option<Duration>,
}

impl Notifier {
    pub fn from_env() -> Notifier {
        let watchdog = std::env::var("WATCHDOG_USEC").ok().and_then(|v| v.parse().ok()).map(Duration::from_micros);
        Notifier::new(std::env::var_os("NOTIFY_SOCKET"), watchdog)
    }

    fn new(address: Option<OsString>, watchdog: Option<Duration>) -> Notifier {
        let socket = address.and_then(|address| {
            let address = match address.as_bytes() {
                [b'@', name @ ..] => SocketAddr::from_abstract_name(name),
                _ => SocketAddr::from_pathname(&address),
            };
            Some((UnixDatagram::unbound().ok()?, address.ok()?))
        });
        Notifier { socket, watchdog }
    }

    /// How often to say [`Notifier::alive`]: twice as often as systemd expects it.
    pub fn interval(&self) -> Option<Duration> {
        self.watchdog.map(|w| w / 2)
    }

    pub fn ready(&self) {
        self.say("READY=1");
    }

    pub fn alive(&self) {
        self.say("WATCHDOG=1");
    }

    pub fn stopping(&self) {
        self.say("STOPPING=1");
    }

    fn say(&self, what: &str) {
        if let Some((socket, address)) = &self.socket {
            // systemd not listening is systemd's business.
            let _ = socket.send_to_addr(what.as_bytes(), address);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemd_hears_it() {
        let path = std::env::temp_dir().join(format!("omenhub-notify-{}", std::process::id()));
        let systemd = UnixDatagram::bind(&path).expect("bind");
        let notifier = Notifier::new(Some(path.clone().into()), Some(Duration::from_secs(60)));
        notifier.ready();
        notifier.alive();
        let mut buffer = [0; 64];
        let mut hear = || {
            let n = systemd.recv(&mut buffer).expect("receive");
            String::from_utf8_lossy(&buffer[..n]).into_owned()
        };
        assert_eq!([hear(), hear()], ["READY=1", "WATCHDOG=1"]);
        assert_eq!(notifier.interval(), Some(Duration::from_secs(30)));
        std::fs::remove_file(path).expect("remove");
    }

    #[test]
    fn without_systemd_nothing_happens() {
        let notifier = Notifier::new(None, None);
        notifier.ready();
        assert_eq!(notifier.interval(), None);
    }
}
