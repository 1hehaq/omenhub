//! A fan that turns at the pace of the real one, slowed down until an eye can follow.

use std::f32::consts::TAU;

use rune::{Curve, Easing, El, LineCap, Live, Path, Shape, canvas, el};

use crate::theme::Look;

/// Turns on the screen for each turn of the fan. 6000 rpm would be a blur on any display.
const GEARING: f32 = 1.0 / 60.0;
const BLADES: usize = 9;
/// Past this the angle starts again, before it loses precision.
const WRAP: f32 = 200.0 * TAU;

#[derive(Debug)]
pub struct Rotor {
    angle: Live<f32>,
    target: f32,
}

impl Default for Rotor {
    fn default() -> Rotor {
        Rotor { angle: Live::new(0.0), target: 0.0 }
    }
}

impl Rotor {
    /// Moves on by one second at this speed. Called with every reading, so the fan on the screen
    /// stands still whenever nobody measures the one in the laptop.
    pub fn turn(&mut self, rpm: u16) {
        if self.target > WRAP {
            self.target %= TAU;
            self.angle.snap(self.target);
        }
        self.target += f32::from(rpm) / 60.0 * GEARING * TAU;
        self.angle.set(self.target);
    }

    pub fn view(&self, look: &Look, size: f32) -> El {
        let k = look.k;
        let r = size / 2.0;
        let c = [r, r];
        let ring = |radius: f32| Path::arc(c, radius, 0.0, TAU);
        let housing = Shape::new()
            .fill_path(&ring(r - 0.5), k.c.layer_02)
            .stroke_path(&ring(r - 0.5), 1.0, LineCap::Butt, k.c.border_strong);
        let mut blades = Shape::new();
        for i in 0..BLADES {
            blades = blades.fill_path(&blade(c, r).rotated(TAU * i as f32 / BLADES as f32, c), k.c.icon_muted);
        }
        let hub = Shape::new()
            .fill_path(&ring(r * 0.26), k.c.layer_02)
            .fill_path(&ring(r * 0.2), k.c.icon_muted)
            .fill_path(&ring(r * 0.07), k.c.layer_02);
        let whole = |e: El| e.absolute(0.0, 0.0).size(size, size);
        // A little longer than the time between readings, so that a late one does not stop it.
        let steady = Curve::tween(1.08, Easing::LINEAR);
        el().size(size, size)
            .a11y_hidden()
            .child(whole(canvas(housing)).key("housing"))
            .child(whole(canvas(blades)).key("blades").live_rotation(self.angle.smooth_with(steady)))
            .child(whole(canvas(hub)).key("hub"))
    }
}

/// One blade, swept backwards like those of a laptop blower.
fn blade([x, y]: [f32; 2], r: f32) -> Path {
    let at = |radius: f32, degrees: f32| {
        let a = degrees.to_radians();
        [x + r * radius * a.sin(), y - r * radius * a.cos()]
    };
    Path::new()
        .move_to(at(0.24, -6.0))
        .cubic_to(at(0.45, -9.0), at(0.68, 2.0), at(0.88, 21.0))
        .quad_to(at(0.91, 27.0), at(0.86, 31.0))
        .cubic_to(at(0.66, 15.0), at(0.45, 8.0), at(0.24, 16.0))
        .close()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_turns_with_the_fan_and_keeps_its_precision() {
        let mut r = Rotor::default();
        r.turn(0);
        assert_eq!(r.angle.get(), 0.0);
        r.turn(3600);
        assert!((r.angle.get() - TAU).abs() < 1e-4, "one turn a second at 3600 rpm");
        for _ in 0..10_000 {
            r.turn(6200);
        }
        assert!(r.angle.get() <= WRAP + 2.0 * TAU);
    }
}
