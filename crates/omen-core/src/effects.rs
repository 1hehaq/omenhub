use std::f64::consts::TAU;

use crate::{Effect, Lighting, Rgb};

/// Where each [`Zone`](crate::Zone) sits across the keyboard, 0 at its left edge and 1 at its
/// right, so a wave passes them in the order the eye does.
pub const ZONE_POSITION: [f32; 4] = [0.85, 0.5, 0.0, 0.2];

/// Whether the effect needs a frame rate. The others change only when their inputs do.
pub fn is_animated(effect: Effect) -> bool {
    matches!(effect, Effect::Breathing | Effect::Cycle | Effect::Wave)
}

/// The four zone colours `seconds` into the effect, at full brightness.
pub fn frame(light: &Lighting, seconds: f64, cpu_temp: f32) -> [Rgb; 4] {
    let turn = seconds / period(light.speed);
    match light.effect {
        Effect::Static => light.colors,
        Effect::Breathing => {
            let level = 0.5 + 0.5 * (turn * TAU).cos();
            // Squared, because the eye sees the bottom of a linear fade as switched off.
            light.colors.map(|c| c.scale((level * level) as f32))
        }
        Effect::Cycle => [hue(turn, 0.0); 4],
        Effect::Wave => {
            let direction = if light.reverse { 1.0 } else { -1.0 };
            ZONE_POSITION.map(|x| hue(turn, direction * x * 0.5))
        }
        Effect::Temperature => [heat(cpu_temp); 4],
    }
}

/// Seconds for one full turn of the effect: 12 at speed 1 down to 1.5 at speed 10.
fn period(speed: u8) -> f64 {
    12.0 * 0.125_f64.powf((f64::from(speed.clamp(1, 10)) - 1.0) / 9.0)
}

fn hue(turn: f64, offset: f32) -> Rgb {
    // Taken modulo one turn first: after days of running, degrees in f32 would lose their steps.
    Rgb::from_hsv((turn.rem_euclid(1.0) as f32 + offset) * 360.0, 1.0, 1.0)
}

/// Blue when cool, through green and amber, to red from 90 °C.
fn heat(temp: f32) -> Rgb {
    const STOPS: [(f32, Rgb); 4] = [
        (40.0, Rgb::new(0x00, 0x50, 0xFF)),
        (58.0, Rgb::new(0x00, 0xE0, 0x90)),
        (74.0, Rgb::new(0xFF, 0xA0, 0x00)),
        (90.0, Rgb::new(0xFF, 0x08, 0x08)),
    ];
    let mut color = STOPS[0].1;
    for pair in STOPS.windows(2) {
        let ((from, a), (to, b)) = (pair[0], pair[1]);
        if temp > from {
            color = a.mix(b, (temp - from) / (to - from));
        }
    }
    color
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Zone;

    fn light(effect: Effect) -> Lighting {
        Lighting { effect, colors: [Rgb::new(200, 100, 50); 4], ..Lighting::default() }
    }

    #[test]
    fn static_ignores_time_and_temperature() {
        let l = light(Effect::Static);
        assert_eq!(frame(&l, 0.0, 40.0), l.colors);
        assert_eq!(frame(&l, 1234.5, 99.0), l.colors);
        assert!(!is_animated(Effect::Static));
    }

    #[test]
    fn breathing_starts_full_and_goes_dark_halfway() {
        let l = light(Effect::Breathing);
        assert_eq!(frame(&l, 0.0, 0.0), l.colors);
        assert_eq!(frame(&l, period(l.speed) / 2.0, 0.0), [Rgb::BLACK; 4]);
        assert_eq!(frame(&l, period(l.speed), 0.0), l.colors);
    }

    #[test]
    fn faster_settings_have_shorter_periods() {
        assert_eq!(period(1), 12.0);
        assert!((period(10) - 1.5).abs() < 1e-9);
        assert!((1..10).all(|s| period(s) > period(s + 1)));
        assert_eq!((period(0), period(99)), (period(1), period(10)));
    }

    #[test]
    fn the_wave_moves_left_to_right() {
        let l = light(Effect::Wave);
        let of = |f: [Rgb; 4], z: Zone| f[z as usize].to_hsv().0;
        let start = frame(&l, 0.0, 0.0);
        // What the left edge shows now, the zones to its right show later, in order.
        let left = of(start, Zone::Left);
        let arrives = |z: Zone| {
            (0..1000).map(|i| f64::from(i) * period(l.speed) / 1000.0).find(|&t| {
                let d = (of(frame(&l, t, 0.0), z) - left).rem_euclid(360.0);
                d.min(360.0 - d) < 1.0
            })
        };
        let times = [Zone::Left, Zone::Wasd, Zone::Centre, Zone::Right].map(|z| arrives(z).expect("arrives"));
        assert!(times.windows(2).all(|w| w[0] < w[1]), "arrival times {times:?}");

        let mirrored = Lighting { reverse: true, ..l };
        assert_ne!(frame(&mirrored, 1.0, 0.0), frame(&l, 1.0, 0.0));
    }

    #[test]
    fn heat_runs_from_blue_to_red() {
        let l = light(Effect::Temperature);
        let cool = frame(&l, 0.0, 35.0)[0];
        let hot = frame(&l, 0.0, 95.0)[0];
        assert!(cool.b > 200 && cool.r < 20, "cool is {cool}");
        assert!(hot.r > 200 && hot.b < 20, "hot is {hot}");
        assert_eq!(frame(&l, 0.0, f32::NAN)[0], cool, "no reading must not look like an alarm");
    }

    #[test]
    fn a_week_of_running_still_moves_every_frame() {
        let l = light(Effect::Cycle);
        let week = 7.0 * 86400.0;
        let hue = |t: f64| frame(&l, t, 0.0)[0];
        assert_ne!(hue(week), hue(week + 0.1));
    }
}
