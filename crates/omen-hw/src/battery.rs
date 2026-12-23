use std::path::Path;

use crate::sys::{Root, number, scaled, text};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Charge {
    Charging,
    Discharging,
    Full,
    /// On the charger, but not charging.
    Idle,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Battery {
    /// Percent of what it holds today.
    pub percent: u8,
    pub charge: Charge,
    /// Into or out of the battery, whichever way it is going.
    pub watts: Option<f32>,
    pub volts: Option<f32>,
    /// Watt-hours in it now, when full, and when full on the day it was made.
    pub energy: Option<f32>,
    pub energy_full: Option<f32>,
    pub energy_design: Option<f32>,
    /// `None` if the firmware does not count, which it reports as 0.
    pub cycles: Option<u16>,
}

impl Battery {
    /// What it still holds of its design capacity, 0 to 1.
    pub fn health(&self) -> Option<f32> {
        let (full, design) = (self.energy_full?, self.energy_design?);
        (design > 0.0).then(|| (full / design).clamp(0.0, 1.0))
    }

    /// Hours until empty when discharging, or until `limit` percent when charging.
    pub fn hours_left(&self, limit: u8) -> Option<f32> {
        let (watts, now) = (self.watts?, self.energy?);
        // Below this the estimate would be days, from noise.
        if watts < 1.0 {
            return None;
        }
        match self.charge {
            Charge::Discharging => Some(now / watts),
            Charge::Charging => {
                let left = self.energy_full? * f32::from(limit) / 100.0 - now;
                (left > 0.0).then(|| left / watts)
            }
            _ => None,
        }
    }
}

/// The laptop's battery and whether the charger is connected.
pub(crate) fn sample(root: &Root) -> (Option<Battery>, Option<bool>) {
    let mut battery = None;
    let mut on_ac = None;
    for dir in root.list("/sys/class/power_supply") {
        match text(&dir.join("type")).as_deref() {
            // The battery of a wireless mouse has a scope of "Device".
            Some("Battery") if text(&dir.join("scope")).as_deref() != Some("Device") => {
                battery = battery.or_else(|| read(&dir));
            }
            Some("Mains") => on_ac = number::<u8>(&dir.join("online")).map(|v| v == 1).or(on_ac),
            _ => {}
        }
    }
    (battery, on_ac)
}

fn read(dir: &Path) -> Option<Battery> {
    let micro = |name: &str| scaled(&dir.join(name), 1e6);
    if number::<u8>(&dir.join("present")) == Some(0) {
        return None;
    }
    Some(Battery {
        percent: number::<u8>(&dir.join("capacity"))?.min(100),
        charge: match text(&dir.join("status")).as_deref() {
            Some("Charging") => Charge::Charging,
            Some("Discharging") => Charge::Discharging,
            Some("Full") => Charge::Full,
            Some("Not charging") => Charge::Idle,
            _ => Charge::Unknown,
        },
        watts: micro("power_now").map(f32::abs),
        volts: micro("voltage_now"),
        energy: micro("energy_now"),
        energy_full: micro("energy_full"),
        energy_design: micro("energy_full_design"),
        cycles: number(&dir.join("cycle_count")).filter(|&c| c > 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    const BAT: &str = "/sys/class/power_supply/BAT1";

    #[test]
    fn the_laptops_battery() {
        let f = Fixture::new();
        let (battery, on_ac) = sample(&f.root());
        let b = battery.expect("a battery");
        assert_eq!((b.percent, b.charge, on_ac), (100, Charge::Full, Some(true)));
        assert_eq!((b.energy_full, b.energy_design), (Some(63.31), Some(83.0)));
        assert!((b.health().expect("health") - 0.7628).abs() < 1e-3);
        assert_eq!(b.cycles, None, "0 means the firmware does not count");
        assert_eq!(b.hours_left(100), None);
    }

    #[test]
    fn time_left_follows_the_direction() {
        let f = Fixture::new();
        f.set(&format!("{BAT}/energy_now"), "31655000");
        f.set(&format!("{BAT}/power_now"), "20000000");
        f.set(&format!("{BAT}/status"), "Discharging");
        let hours = |limit| sample(&f.root()).0.expect("battery").hours_left(limit);
        assert!((hours(100).expect("time") - 1.5828).abs() < 1e-3);
        f.set(&format!("{BAT}/status"), "Charging");
        assert!((hours(80).expect("time") - 0.9497).abs() < 1e-3, "charging stops at the limit");
        assert_eq!(hours(50), None, "already past it");
    }

    #[test]
    fn a_missing_battery_or_a_mouse_is_not_one() {
        let f = Fixture::new();
        f.set(&format!("{BAT}/present"), "0");
        f.set("/sys/class/power_supply/hidpp_battery_0/type", "Battery");
        f.set("/sys/class/power_supply/hidpp_battery_0/scope", "Device");
        f.set("/sys/class/power_supply/hidpp_battery_0/capacity", "40");
        assert_eq!(sample(&f.root()), (None, Some(true)));
    }
}
