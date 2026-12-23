//! Listens to the machine and passes on what the service wants to know.

use std::fs::File;
use std::io;
use std::sync::mpsc::SyncSender;

use omen_hw::{Root, is_pressed, omen_key};

use crate::server::Event;
use crate::service::Change;
use crate::sys::{self, Source};

const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
const BACKLIGHT: &str = "/sys/class/leds/omenhub::kbd_backlight/brightness";

/// What each source stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Topic {
    Stop,
    Profile,
    Devices,
    Clock,
    Backlight,
    Key,
}

/// Passes events on until the process is asked to stop. `stop` is the descriptor from
/// [`sys::stop_signals`]. Anything else that cannot be listened to is only less prompt.
pub fn listen(root: &Root, stop: File, events: &SyncSender<Event>) -> io::Result<()> {
    let mut topics = vec![Topic::Stop];
    let mut sources = vec![Source::Readable(stop)];
    let mut add = |topic, source: io::Result<Source>| {
        if let Ok(source) = source {
            topics.push(topic);
            sources.push(source);
        }
    };
    let backlight = || sys::writes_to(&root.path(BACKLIGHT)).map(Source::Readable);
    let key = || {
        let path = omen_key(root).ok_or(io::ErrorKind::NotFound)?;
        File::open(path).map(Source::Readable)
    };
    add(Topic::Profile, Source::attribute(&root.path(PROFILE)));
    add(Topic::Devices, sys::device_events().map(Source::Readable));
    add(Topic::Clock, sys::clock_changes().map(Source::Readable));
    add(Topic::Backlight, backlight());
    add(Topic::Key, key());

    let mut buffer = vec![0; 8 * 1024];
    loop {
        let (i, news) = sys::wait(&sources, &mut buffer)?;
        let news = match news {
            Ok(news) => news,
            // The key went with its driver. The others do not go.
            Err(_) if topics[i] == Topic::Key => {
                topics.remove(i);
                sources.remove(i);
                continue;
            }
            Err(e) => return Err(e),
        };
        if topics[i] == Topic::Devices && is_new_input(news) && !topics.contains(&Topic::Key) && let Ok(source) = key() {
            topics.push(Topic::Key);
            sources.push(source);
        }
        let event = match topics[i] {
            Topic::Stop => Some(Event::Stop),
            Topic::Profile => Some(Event::Changed(Change::Profile)),
            Topic::Clock => Some(Event::ClockSet),
            Topic::Backlight => Some(Event::Changed(Change::Backlight)),
            Topic::Devices => device_change(news).map(Event::Changed),
            Topic::Key => is_pressed(news).then_some(Event::Key),
        };
        if event.as_ref().is_some_and(|e| matches!(e, Event::Changed(Change::Module))) {
            // The old file is gone with the module, and so is the watch on it.
            if let Some(old) = topics.iter().position(|t| *t == Topic::Backlight) {
                topics.remove(old);
                sources.remove(old);
            }
            if let Ok(source) = backlight() {
                topics.push(Topic::Backlight);
                sources.push(source);
            }
        }
        let Some(event) = event else { continue };
        let stopping = matches!(event, Event::Stop);
        if events.send(event).is_err() || stopping {
            return Ok(());
        }
    }
}

/// Whether a new input device was announced, which may be the one with the OMEN key.
fn is_new_input(message: &[u8]) -> bool {
    message.starts_with(b"add@") && message.split(|&b| b == 0).any(|f| f == b"SUBSYSTEM=input")
}

/// What a kernel announcement means here: `ACTION@DEVPATH`, then `KEY=VALUE` pairs, each ended by
/// a zero byte.
fn device_change(message: &[u8]) -> Option<Change> {
    let mut fields = message.split(|&b| b == 0);
    let headline = fields.next()?;
    let subsystem = fields.find_map(|f| f.strip_prefix(b"SUBSYSTEM="))?;
    match (subsystem, headline) {
        (b"power_supply", _) => Some(Change::Power),
        // "bind" comes when the driver is ready with all its attributes, "add" before.
        (b"platform", b"bind@/devices/platform/omenhub" | b"unbind@/devices/platform/omenhub") => {
            Some(Change::Module)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_announcements_that_matter_are_passed_on() {
        let charger = b"change@/devices/pci0000:00/ACPI0003:00/power_supply/ACAD\0ACTION=change\0SUBSYSTEM=power_supply\0POWER_SUPPLY_ONLINE=0\0";
        let ready = b"bind@/devices/platform/omenhub\0ACTION=bind\0DEVPATH=/devices/platform/omenhub\0SUBSYSTEM=platform\0";
        let gone = b"unbind@/devices/platform/omenhub\0ACTION=unbind\0SUBSYSTEM=platform\0";
        let not_yet = b"add@/devices/platform/omenhub\0ACTION=add\0SUBSYSTEM=platform\0";
        let other = b"bind@/devices/platform/hp-wmi\0ACTION=bind\0SUBSYSTEM=platform\0";
        let usb = b"add@/devices/pci0000:00/usb1/1-2\0ACTION=add\0SUBSYSTEM=usb\0";
        assert_eq!(device_change(charger), Some(Change::Power));
        assert_eq!(device_change(ready), Some(Change::Module));
        assert_eq!(device_change(gone), Some(Change::Module));
        for other in [&not_yet[..], other, usb, b"", b"garbage", b"\0\0\0"] {
            assert_eq!(device_change(other), None);
        }
        assert!(is_new_input(b"add@/devices/virtual/input/input31/event18\0ACTION=add\0SUBSYSTEM=input\0"));
        assert!(!is_new_input(b"remove@/devices/virtual/input/input31\0ACTION=remove\0SUBSYSTEM=input\0"));
        assert!(!is_new_input(usb));
    }
}
