use std::fmt;
use std::str::FromStr;

use crate::{RPM_FLOOR, RPM_LIMIT};

pub const TEMP_MIN: u8 = 30;
pub const TEMP_MAX: u8 = 100;
pub const MIN_POINTS: usize = 2;
pub const MAX_POINTS: usize = 10;

/// At `temp` °C, run the fan at `rpm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub temp: u8,
    pub rpm: u16,
}

/// How fast one fan turns at each temperature, linear between its points and flat outside them.
///
/// A `Curve` that exists is safe to follow: temperatures rise from point to point, speeds never
/// fall as it gets hotter, and no point is under [`RPM_FLOOR`]. How fast the fans can go is up to
/// the laptop; [`Curve::within`] sees to that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Curve {
    points: Vec<Point>,
}

impl Curve {
    pub fn new(points: Vec<Point>) -> Result<Curve, String> {
        if !(MIN_POINTS..=MAX_POINTS).contains(&points.len()) {
            return Err(format!("a curve needs {MIN_POINTS} to {MAX_POINTS} points, not {}", points.len()));
        }
        for p in &points {
            if !(TEMP_MIN..=TEMP_MAX).contains(&p.temp) {
                return Err(format!("{} °C is outside {TEMP_MIN}–{TEMP_MAX} °C", p.temp));
            }
            if !(RPM_FLOOR..=RPM_LIMIT).contains(&p.rpm) {
                return Err(format!("{} rpm is outside {RPM_FLOOR}–{RPM_LIMIT} rpm", p.rpm));
            }
        }
        for pair in points.windows(2) {
            if pair[1].temp <= pair[0].temp {
                return Err(format!("temperatures must rise, but {} °C follows {} °C", pair[1].temp, pair[0].temp));
            }
            if pair[1].rpm < pair[0].rpm {
                return Err(format!("the fan would slow down between {} °C and {} °C", pair[0].temp, pair[1].temp));
            }
        }
        Ok(Curve { points })
    }

    /// For the built-in curves only, which the tests check.
    pub(crate) fn builtin(points: &[(u8, u16)]) -> Curve {
        Curve { points: points.iter().map(|&(temp, rpm)| Point { temp, rpm }).collect() }
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// The speed at `temp`. A temperature that is not a number counts as the hottest.
    pub fn rpm(&self, temp: f32) -> u16 {
        let last = self.points[self.points.len() - 1];
        if temp.is_nan() || temp >= f32::from(last.temp) {
            return last.rpm;
        }
        let Some(i) = self.points.iter().position(|p| temp < f32::from(p.temp)) else { return last.rpm };
        if i == 0 {
            return self.points[0].rpm;
        }
        let (a, b) = (self.points[i - 1], self.points[i]);
        let t = (temp - f32::from(a.temp)) / f32::from(b.temp - a.temp);
        (f32::from(a.rpm) + t * f32::from(b.rpm - a.rpm)).round() as u16
    }

    /// The same curve for fans that take nothing outside `range`.
    pub fn within(&self, [low, high]: [u16; 2]) -> Curve {
        let points = self.points.iter().map(|p| Point { rpm: p.rpm.max(low).min(high), ..*p }).collect();
        Curve { points }
    }

    /// The same curve for fans that reach `to` where the ones it was made for reach `from`.
    pub(crate) fn stretched(&self, from: u16, to: u16) -> Curve {
        let share = f32::from(to - RPM_FLOOR) / f32::from(from - RPM_FLOOR);
        let rpm = |rpm: u16| RPM_FLOOR + ((f32::from(rpm - RPM_FLOOR) * share / 100.0).round() * 100.0) as u16;
        Curve { points: self.points.iter().map(|p| Point { rpm: rpm(p.rpm).min(to), ..*p }).collect() }
    }

    /// Moves point `i` as close to `temp`, `rpm` as the curve's own rules allow: it stays between
    /// its neighbours on both axes, and none goes past `top`. This is what dragging a point does.
    pub fn with_point(&self, i: usize, temp: f32, rpm: f32, top: u16) -> Curve {
        let mut points = self.points.clone();
        let Some(&old) = points.get(i) else { return self.clone() };
        let (before, after) = (i.checked_sub(1).map(|j| points[j]), points.get(i + 1).copied());
        let temp_range = (before.map_or(TEMP_MIN, |p| p.temp + 1), after.map_or(TEMP_MAX, |p| p.temp - 1));
        let rpm_range = (before.map_or(RPM_FLOOR, |p| p.rpm), after.map_or(top.max(old.rpm), |p| p.rpm));
        let pick = |v: f32, old: f32| if v.is_finite() { v } else { old };
        points[i] = Point {
            temp: pick(temp, old.temp.into()).round().clamp(temp_range.0.into(), temp_range.1.into()) as u8,
            rpm: ((pick(rpm, old.rpm.into()) / 100.0).round() * 100.0).clamp(rpm_range.0.into(), rpm_range.1.into())
                as u16,
        };
        Curve { points }
    }

    /// Adds a point on the line at `temp`, if there is room for one.
    pub fn inserted(&self, temp: f32) -> Option<(Curve, usize)> {
        let temp = temp.round().clamp(TEMP_MIN.into(), TEMP_MAX.into()) as u8;
        if self.points.len() >= MAX_POINTS || self.points.iter().any(|p| p.temp == temp) {
            return None;
        }
        let i = self.points.iter().position(|p| p.temp > temp).unwrap_or(self.points.len());
        let mut points = self.points.clone();
        points.insert(i, Point { temp, rpm: self.rpm(temp.into()) });
        Some((Curve { points }, i))
    }

    /// Takes point `i` out, unless the curve would be left with too few.
    pub fn removed(&self, i: usize) -> Option<Curve> {
        if self.points.len() <= MIN_POINTS || i >= self.points.len() {
            return None;
        }
        let mut points = self.points.clone();
        points.remove(i);
        Some(Curve { points })
    }
}

impl fmt::Display for Curve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, p) in self.points.iter().enumerate() {
            let gap = if i == 0 { "" } else { " " };
            write!(f, "{gap}{}:{}", p.temp, p.rpm)?;
        }
        Ok(())
    }
}

impl FromStr for Curve {
    type Err = String;

    /// `45:2300 60:3000 90:6200`
    fn from_str(s: &str) -> Result<Curve, String> {
        let point = |word: &str| {
            let (temp, rpm) = word.split_once(':')?;
            Some(Point { temp: temp.parse().ok()?, rpm: rpm.parse().ok()? })
        };
        let points: Option<Vec<Point>> = s.split_whitespace().map(point).collect();
        Curve::new(points.ok_or_else(|| format!("\"{s}\" is not a curve like 45:2300 90:6200"))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(s: &str) -> Curve {
        s.parse().expect("valid curve")
    }

    #[test]
    fn curve_interpolates_between_points() {
        let c = curve("40:2000 60:4000 90:6000");
        assert_eq!(c.rpm(40.0), 2000);
        assert_eq!(c.rpm(50.0), 3000);
        assert_eq!(c.rpm(60.0), 4000);
        assert_eq!(c.rpm(75.0), 5000);
    }

    #[test]
    fn curve_clamps_outside_its_ends() {
        let c = curve("40:2000 60:4000 90:6000");
        assert_eq!(c.rpm(-10.0), 2000);
        assert_eq!(c.rpm(39.9), 2000);
        assert_eq!(c.rpm(250.0), 6000);
        assert_eq!(c.rpm(f32::NAN), 6000, "an unreadable temperature must not mean quiet fans");
    }

    #[test]
    fn curve_rejects_falling_rpm() {
        assert!("40:3000 60:2500".parse::<Curve>().is_err());
        assert!("40:3000 60:3000".parse::<Curve>().is_ok(), "level stretches are fine");
    }

    #[test]
    fn curve_rejects_temperatures_that_do_not_rise() {
        assert!("60:3000 60:4000".parse::<Curve>().is_err());
        assert!("60:3000 50:4000".parse::<Curve>().is_err());
    }

    #[test]
    fn curve_rejects_rpm_below_the_floor() {
        assert!("40:0 60:3000".parse::<Curve>().is_err());
        assert!("40:1999 60:3000".parse::<Curve>().is_err());
        assert!("40:2000 60:10001".parse::<Curve>().is_err(), "no laptop has such fans");
    }

    #[test]
    fn curve_rejects_too_few_points_and_nonsense() {
        for s in ["", "50:3000", "50", "a:b c:d", "50:3000 60", "20:2000 60:3000", "40:2000 101:3000"] {
            assert!(s.parse::<Curve>().is_err(), "{s:?} was accepted");
        }
    }

    #[test]
    fn curve_text_round_trips() {
        let s = "45:2300 60:3000 90:6200";
        assert_eq!(curve(s).to_string(), s);
    }

    #[test]
    fn a_dragged_point_stays_between_its_neighbours() {
        let c = curve("40:2000 60:4000 90:6000");
        let to = |i, temp, rpm| c.with_point(i, temp, rpm, 6500);
        assert_eq!(to(1, 200.0, 9000.0).points()[1], Point { temp: 89, rpm: 6000 });
        assert_eq!(to(1, -5.0, 0.0).points()[1], Point { temp: 41, rpm: 2000 });
        assert_eq!(to(0, 0.0, 0.0).points()[0], Point { temp: TEMP_MIN, rpm: RPM_FLOOR });
        assert_eq!(to(2, 500.0, 1e9).points()[2], Point { temp: TEMP_MAX, rpm: 6500 });
        assert_eq!(to(1, 62.4, 4449.0).points()[1], Point { temp: 62, rpm: 4400 });
        assert_eq!(to(1, f32::NAN, f32::NAN), c);
        assert_eq!(to(9, 50.0, 3000.0), c);
    }

    #[test]
    fn every_drag_leaves_a_valid_curve() {
        let c = curve("30:2000 31:2000 32:6200 100:6200");
        for i in 0..4 {
            for temp in [-50.0, 30.0, 31.5, 99.0, 400.0] {
                for rpm in [-1.0, 1999.0, 3333.0, 99999.0] {
                    let moved = c.with_point(i, temp, rpm, 6200);
                    assert!(Curve::new(moved.points().to_vec()).is_ok(), "point {i} to {temp}, {rpm}: {moved}");
                }
            }
        }
    }

    #[test]
    fn a_curve_can_be_made_to_fit_slower_and_faster_fans() {
        let c = curve("40:2000 60:4100 90:6200");
        assert_eq!(c.within([2500, 5500]), curve("40:2500 60:4100 90:5500"));
        assert_eq!(c.within([2000, 6200]), c);
        assert_eq!(c.stretched(6200, 5800), curve("40:2000 60:3900 90:5800"));
        assert_eq!(c.stretched(6200, 7000), curve("40:2000 60:4500 90:7000"));
        assert_eq!(c.stretched(6200, 6200), c);
        // As coarse as the firmware counts, and never beyond what the fans do.
        assert_eq!(curve("40:2100 90:6200").stretched(6200, 5500), curve("40:2100 90:5500"));
    }

    #[test]
    fn points_can_be_added_on_the_line_and_removed() {
        let c = curve("40:2000 60:4000");
        let (more, i) = c.inserted(50.0).expect("room");
        assert_eq!((more.to_string().as_str(), i), ("40:2000 50:3000 60:4000", 1));
        assert_eq!(more.removed(1), Some(c.clone()));
        assert_eq!(c.removed(0), None, "two points are the least a curve can have");
        assert!(more.inserted(50.2).is_none(), "one point per degree");
    }
}
