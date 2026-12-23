//! A fan that turns at the pace of the real one, slowed down until an eye can follow.

use std::f32::consts::TAU;

use rune::{El, Icon, LineCap, LoopSpec, Path, Shape, canvas, el, icon};

use crate::theme::Look;

/// Turns of the fan for each turn on the screen. 6000 rpm would be a blur on any display.
const GEARING: f64 = 150.0;
/// Pictures a second, and fewer on battery or while another window is in use.
pub const FPS: f32 = 30.0;
pub const FPS_ASIDE: f32 = 15.0;
/// Shown any faster, the blades would seem to turn backwards.
const FASTEST: u16 = 6600;

/// Nine blades, swept backwards like those of a laptop blower. A picture that turns costs a
/// fraction of a shape that is drawn again at every angle.
static BLADES: Icon = Icon {
    name: "omenhub-blades",
    view: 100.0,
    body: r#"<path fill="currentColor" d="M48.75 38.07C46.48 27.78 51.19 16.02 65.77 8.92Q70.66 9.46 72.15 13.14C58.54 18.12 53.13 27.72 53.31 38.46ZM56.71 40.05C61.59 30.71 72.75 24.73 88.48 28.67Q91.88 32.22 90.66 36C77.03 31.07 66.72 34.94 59.95 43.29ZM61.54 46.69C71.27 42.67 83.67 45.27 93.19 58.4Q93.51 63.3 90.14 65.41C82.87 52.88 72.49 49.21 61.93 51.25ZM60.96 54.88C71.01 58.06 78.83 68.02 77.69 84.19Q74.78 88.16 70.85 87.61C73.33 73.33 67.73 63.85 58.34 58.63ZM55.26 60.79C60.91 69.68 60.51 82.34 49.23 93.99Q44.45 95.16 41.8 92.21C52.88 82.87 54.68 72.01 50.84 61.97ZM47.1 61.64C45.71 72.09 37.26 81.52 21.13 83.21Q16.72 81.03 16.58 77.06C31.07 77.03 39.44 69.87 42.95 59.71ZM40.29 57.05C32.51 64.16 19.98 65.96 6.54 56.88Q4.56 52.38 7.01 49.25C18.12 58.54 29.14 58.43 38.36 52.9ZM38.03 49.16C27.5 49.61 16.74 42.93 12.28 27.34Q13.66 22.62 17.55 21.79C20.09 36.05 28.6 43.05 39.21 44.74ZM41.37 41.66C33.02 35.24 29.07 23.21 35.68 8.4Q39.76 5.67 43.27 7.53C36.05 20.09 38.08 30.92 45.12 39.04Z"/>"#,
};

/// The speed shown, in rpm. Zero stands still.
#[derive(Debug, Default)]
pub struct Rotor(u16);

impl Rotor {
    /// Follows the fan. True if the view has to be built again for it, which a wavering of one
    /// step of the fan controller is not worth.
    pub fn follow(&mut self, rpm: u16) -> bool {
        let changed = self.0.abs_diff(rpm) > 100 || (self.0 == 0) != (rpm == 0);
        if changed {
            self.0 = rpm;
        }
        changed
    }

    /// Seconds for a turn on the screen.
    fn period(&self) -> Option<f64> {
        (self.0 > 0).then(|| 60.0 * GEARING / f64::from(self.0.min(FASTEST)))
    }

    pub fn view(&self, look: &Look, size: f32, on_battery: bool) -> El {
        let k = look.k;
        let r = size / 2.0;
        let ring = |radius: f32| Path::arc([r, r], radius, 0.0, TAU);
        let housing = Shape::new()
            .fill_path(&ring(r - 0.5), k.c.layer_02)
            .stroke_path(&ring(r - 0.5), 1.0, LineCap::Butt, k.c.border_strong);
        let hub = Shape::new()
            .fill_path(&ring(r * 0.26), k.c.layer_02)
            .fill_path(&ring(r * 0.2), k.c.icon_muted)
            .fill_path(&ring(r * 0.07), k.c.layer_02);
        let whole = |e: El| e.absolute(0.0, 0.0).size(size, size);
        let mut blades = icon(&BLADES, size).absolute(0.0, 0.0).color(k.c.icon_muted).key("blades");
        if let Some(period) = self.period() {
            blades = blades.looping(LoopSpec::rotation(period).fps(if on_battery { FPS_ASIDE } else { FPS }));
        }
        el().size(size, size)
            .a11y_hidden()
            .child(whole(canvas(housing)).key("housing"))
            .child(blades)
            .child(whole(canvas(hub)).key("hub"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_turns_with_the_fan() {
        let mut r = Rotor::default();
        assert_eq!(r.period(), None, "it stands still until something is known");
        assert!(r.follow(3600));
        assert_eq!(r.period(), Some(2.5));
        assert!(!r.follow(3700), "one step is no news");
        assert!(r.follow(6200));
        assert!(r.follow(0) && r.period().is_none());
        assert!(r.follow(100), "starting is always news");
    }

    #[test]
    fn it_never_seems_to_turn_backwards() {
        let mut r = Rotor::default();
        r.follow(omen_core::RPM_LIMIT);
        let turns = 1.0 / r.period().expect("it turns");
        // Half the distance to the next of the nine blades looks the same in both directions.
        for fps in [FPS, FPS_ASIDE] {
            let step = turns / f64::from(fps) * 9.0;
            assert!(step < 0.45, "at {fps} a second a blade moves {step:.2} of the way to the next");
        }
    }
}
