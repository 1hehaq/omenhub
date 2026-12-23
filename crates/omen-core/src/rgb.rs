use std::fmt;
use std::str::FromStr;

/// A keyboard colour, as the firmware takes it: eight bits a channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    /// `hue` in degrees (any value, it wraps), `saturation` and `value` from 0 to 1.
    pub fn from_hsv(hue: f32, saturation: f32, value: f32) -> Rgb {
        let (s, v) = (saturation.clamp(0.0, 1.0), value.clamp(0.0, 1.0));
        let h = hue.rem_euclid(360.0) / 60.0;
        let chroma = v * s;
        let x = chroma * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u8 {
            0 => (chroma, x, 0.0),
            1 => (x, chroma, 0.0),
            2 => (0.0, chroma, x),
            3 => (0.0, x, chroma),
            4 => (x, 0.0, chroma),
            _ => (chroma, 0.0, x),
        };
        let low = v - chroma;
        Rgb::new(channel(r + low), channel(g + low), channel(b + low))
    }

    /// Hue in degrees, saturation and value from 0 to 1. Greys report hue 0.
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let [r, g, b] = [self.r, self.g, self.b].map(|c| f32::from(c) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        let hue = if chroma == 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / chroma).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / chroma + 2.0)
        } else {
            60.0 * ((r - g) / chroma + 4.0)
        };
        (hue, if max == 0.0 { 0.0 } else { chroma / max }, max)
    }

    /// Dims towards black. `factor` is clamped to 0–1.
    pub fn scale(self, factor: f32) -> Rgb {
        Rgb::BLACK.mix(self, factor)
    }

    /// `self` at 0, `other` at 1.
    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let one = |a: u8, b: u8| channel((f32::from(a) + (f32::from(b) - f32::from(a)) * t) / 255.0);
        Rgb::new(one(self.r, other.r), one(self.g, other.g), one(self.b, other.b))
    }
}

fn channel(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

impl FromStr for Rgb {
    type Err = String;

    /// Six hex digits, with or without a leading `#`.
    fn from_str(s: &str) -> Result<Rgb, String> {
        let hex = s.strip_prefix('#').unwrap_or(s);
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("\"{s}\" is not a colour like FF4400"));
        }
        let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string());
        Ok(Rgb::new(part(0)?, part(2)?, part(4)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_round_trips() {
        for s in ["000000", "FF4400", "0A0B0C", "FFFFFF"] {
            assert_eq!(s.parse::<Rgb>().expect(s).to_string(), s);
        }
        assert_eq!("#f38d70".parse(), Ok(Rgb::new(0xF3, 0x8D, 0x70)));
    }

    #[test]
    fn rgb_refuses_what_is_not_a_colour() {
        for s in ["", "FFF", "GG0000", "FF00000", "+F0000", "ÿÿÿ"] {
            assert!(s.parse::<Rgb>().is_err(), "{s:?} was accepted");
        }
    }

    #[test]
    fn hsv_hits_the_primaries_and_wraps() {
        assert_eq!(Rgb::from_hsv(0.0, 1.0, 1.0), Rgb::new(255, 0, 0));
        assert_eq!(Rgb::from_hsv(120.0, 1.0, 1.0), Rgb::new(0, 255, 0));
        assert_eq!(Rgb::from_hsv(-120.0, 1.0, 1.0), Rgb::new(0, 0, 255));
        assert_eq!(Rgb::from_hsv(360.0, 1.0, 1.0), Rgb::new(255, 0, 0));
        assert_eq!(Rgb::from_hsv(200.0, 0.0, 1.0), Rgb::WHITE);
    }

    #[test]
    fn hsv_round_trips_within_one_step() {
        for c in [Rgb::new(243, 141, 112), Rgb::new(12, 200, 90), Rgb::new(1, 2, 250), Rgb::new(90, 90, 90)] {
            let (h, s, v) = c.to_hsv();
            let back = Rgb::from_hsv(h, s, v);
            for (a, b) in [(c.r, back.r), (c.g, back.g), (c.b, back.b)] {
                assert!(a.abs_diff(b) <= 1, "{c} came back as {back}");
            }
        }
    }

    #[test]
    fn scale_and_mix_stay_in_range() {
        assert_eq!(Rgb::WHITE.scale(0.5), Rgb::new(128, 128, 128));
        assert_eq!(Rgb::WHITE.scale(7.0), Rgb::WHITE);
        assert_eq!(Rgb::WHITE.scale(-1.0), Rgb::BLACK);
        assert_eq!(Rgb::BLACK.mix(Rgb::new(200, 100, 50), 0.5), Rgb::new(100, 50, 25));
    }
}
