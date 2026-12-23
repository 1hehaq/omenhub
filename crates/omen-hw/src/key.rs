//! The OMEN key. The kernel's `hp-wmi` hears it from the firmware and passes it on as one of the
//! laptop's special keys.

use std::path::PathBuf;

use crate::sys::{Root, text};

/// What `hp-wmi` calls its input device.
const NAME: &str = "HP WMI hotkeys";

const EV_KEY: u16 = 1;
/// Desktops know it as `XF86Launch2`.
const KEY_PROG2: u16 = 149;
const PRESSED: i32 = 1;

/// The size of the kernel's `input_event` on 64-bit machines: two words of time, then what.
const EVENT: usize = 24;

/// Where to read the presses from.
pub fn omen_key(root: &Root) -> Option<PathBuf> {
    let events = root.list("/sys/class/input").into_iter();
    let ours = events.filter(|dir| text(&dir.join("device/name")).as_deref() == Some(NAME));
    let name = ours.filter_map(|dir| Some(dir.file_name()?.to_str()?.to_owned())).find(|name| name.starts_with("event"))?;
    Some(root.path("/dev/input").join(name))
}

/// Whether the OMEN key was pressed in what was read from there.
pub fn is_pressed(events: &[u8]) -> bool {
    events.as_chunks::<EVENT>().0.iter().any(|e| {
        let kind = u16::from_ne_bytes([e[16], e[17]]);
        let code = u16::from_ne_bytes([e[18], e[19]]);
        let value = i32::from_ne_bytes([e[20], e[21], e[22], e[23]]);
        (kind, code, value) == (EV_KEY, KEY_PROG2, PRESSED)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn the_device_is_found_by_its_name() {
        let f = Fixture::new();
        assert_eq!(omen_key(&f.root()), None);
        f.set("/sys/class/input/event17/device/name", "ELAN07C7:00 04F3:3298 Touchpad");
        f.set("/sys/class/input/input19/device/name", NAME);
        f.set("/sys/class/input/event18/device/name", NAME);
        assert_eq!(omen_key(&f.root()), Some(f.root().path("/dev/input/event18")));
    }

    #[test]
    fn only_the_press_of_the_right_key_counts() {
        let event = |kind: u16, code: u16, value: i32| {
            let mut e = vec![0x55; 16];
            e.extend(kind.to_ne_bytes());
            e.extend(code.to_ne_bytes());
            e.extend(value.to_ne_bytes());
            e
        };
        let scan = event(4, 4, 0x21a5);
        let end = event(0, 0, 0);
        let press = [scan.clone(), event(EV_KEY, KEY_PROG2, 1), end.clone()].concat();
        assert!(is_pressed(&press));
        assert!(!is_pressed(&[scan, event(EV_KEY, KEY_PROG2, 0), end].concat()), "let go");
        assert!(!is_pressed(&event(EV_KEY, 148, 1)), "another key");
        assert!(!is_pressed(&press[..40]) && !is_pressed(&[]));
    }
}
