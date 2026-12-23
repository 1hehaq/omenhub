//! The arithmetic of a time chart: where a value lands, which rows are worth a point, and a line
//! through them that shows nothing the sensors did not say.

use rune::Path;

use crate::history::{GAP, History, Series};

/// A rectangle of time and value, and the points it is drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    /// The time at the right edge.
    pub now: f64,
    pub seconds: f64,
    pub lo: f32,
    pub hi: f32,
}

impl Frame {
    pub fn x(&self, at: f64) -> f32 {
        self.w * (1.0 - ((self.now - at) / self.seconds) as f32)
    }

    pub fn y(&self, value: f32) -> f32 {
        self.h * (1.0 - (value - self.lo) / (self.hi - self.lo))
    }

    /// The time under a horizontal position.
    pub fn at(&self, x: f32) -> f64 {
        self.now - self.seconds * f64::from(1.0 - x / self.w.max(1.0))
    }

    /// The lines to draw for a series, one for every stretch without a gap.
    ///
    /// Where rows are closer than two points apart, each slice of time keeps its lowest and its
    /// highest row, so that no peak is lost. Slices are fixed in time rather than on the screen:
    /// a line that moves left keeps its shape.
    pub fn runs(&self, history: &History, series: Series) -> Vec<Vec<[f32; 2]>> {
        let slice = (self.seconds * 4.0 / f64::from(self.w.max(1.0))).max(1e-3);
        let crowded = slice > 2.0;
        let mut runs: Vec<Vec<[f32; 2]>> = Vec::new();
        let mut run: Vec<(f64, f32)> = Vec::new();
        let mut last: Option<f64> = None;
        let mut finish = |run: &mut Vec<(f64, f32)>| {
            if !run.is_empty() {
                let kept = if crowded { thin(run, slice) } else { std::mem::take(run) };
                runs.push(kept.iter().map(|&(at, v)| [self.x(at), self.y(v)]).collect());
                run.clear();
            }
        };
        for row in history.last_seconds(self.seconds) {
            let value = row.get(series);
            if value.is_none() || last.is_some_and(|l| row.at - l > GAP) {
                finish(&mut run);
            }
            if let Some(v) = value {
                run.push((row.at, v));
            }
            last = Some(row.at);
        }
        finish(&mut run);
        runs
    }
}

/// The lowest and the highest row of every slice of time, in order, and the newest row.
fn thin(rows: &[(f64, f32)], slice: f64) -> Vec<(f64, f32)> {
    let mut kept = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let id = (rows[i].0 / slice).floor();
        let n = rows[i..].iter().take_while(|r| (r.0 / slice).floor() == id).count();
        let part = &rows[i..i + n];
        let by_value = |a: &&(f64, f32), b: &&(f64, f32)| a.1.total_cmp(&b.1);
        if let (Some(&low), Some(&high)) = (part.iter().min_by(by_value), part.iter().max_by(by_value)) {
            let (first, second) = if low.0 <= high.0 { (low, high) } else { (high, low) };
            kept.push(first);
            if second.0 > first.0 {
                kept.push(second);
            }
        }
        i += n;
    }
    if let (Some(&last), Some(&newest)) = (kept.last(), rows.last())
        && newest.0 > last.0
    {
        kept.push(newest);
    }
    kept
}

/// A curve through the points that never leaves the range of two neighbours, so it cannot show a
/// peak that was not measured (Fritsch and Carlson's monotone cubic).
pub fn smooth(points: &[[f32; 2]]) -> Path {
    let Some(&first) = points.first() else { return Path::new() };
    extend(Path::new().move_to(first), points)
}

/// The area between such a curve and a baseline.
pub fn wash(points: &[[f32; 2]], base: f32) -> Path {
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else { return Path::new() };
    extend(Path::new().move_to([first[0], base]).line_to(first), points).line_to([last[0], base]).close()
}

fn extend(mut path: Path, points: &[[f32; 2]]) -> Path {
    let n = points.len();
    if n < 2 {
        return path;
    }
    let slope = |i: usize| (points[i + 1][1] - points[i][1]) / (points[i + 1][0] - points[i][0]).max(1e-3);
    let mut tangents: Vec<f32> = (0..n)
        .map(|i| match i {
            0 => slope(0),
            i if i == n - 1 => slope(n - 2),
            i => {
                let (a, b) = (slope(i - 1), slope(i));
                if a * b <= 0.0 { 0.0 } else { (a + b) / 2.0 }
            }
        })
        .collect();
    for i in 0..n - 1 {
        let s = slope(i);
        if s == 0.0 {
            (tangents[i], tangents[i + 1]) = (0.0, 0.0);
            continue;
        }
        let (a, b) = (tangents[i] / s, tangents[i + 1] / s);
        let r = a.hypot(b);
        if r > 3.0 {
            tangents[i] = 3.0 / r * a * s;
            tangents[i + 1] = 3.0 / r * b * s;
        }
    }
    for i in 0..n - 1 {
        let ([x0, y0], [x1, y1]) = (points[i], points[i + 1]);
        let third = (x1 - x0) / 3.0;
        path = path.cubic_to([x0 + third, y0 + tangents[i] * third], [x1 - third, y1 - tangents[i + 1] * third], [x1, y1]);
    }
    path
}

/// The end of a scale that starts at zero: a round number not below `value`, and the distance
/// between its lines.
pub fn round_scale(value: f32) -> (f32, f32) {
    let value = value.max(1e-3);
    let unit = 10f32.powf(value.log10().floor());
    for (top, step) in [(1.0, 0.25), (1.5, 0.5), (2.0, 0.5), (3.0, 1.0), (4.0, 1.0), (6.0, 2.0), (8.0, 2.0), (10.0, 2.5)] {
        if top * unit >= value * 0.999 {
            return (top * unit, step * unit);
        }
    }
    (10.0 * unit, 2.5 * unit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Row;

    fn history(values: impl IntoIterator<Item = (f64, Option<f32>)>) -> History {
        let mut h = History::default();
        for (at, v) in values {
            let mut row = Row::new(at);
            row.set(Series::CpuTemp, v);
            h.push(row);
        }
        h
    }

    fn frame(now: f64, seconds: f64) -> Frame {
        Frame { w: 600.0, h: 100.0, now, seconds, lo: 0.0, hi: 100.0 }
    }

    #[test]
    fn a_line_breaks_where_nothing_was_measured() {
        let h = history([(0.0, Some(1.0)), (1.0, Some(2.0)), (2.0, None), (3.0, Some(4.0)), (30.0, Some(5.0)), (31.0, Some(6.0))]);
        let runs = frame(31.0, 60.0).runs(&h, Series::CpuTemp);
        assert_eq!(runs.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1, 2]);
        assert_eq!(runs[2][1], [600.0, 94.0]);
    }

    #[test]
    fn an_hour_keeps_its_peaks_and_its_shape() {
        let peak = 1234;
        let rows = |n: i32| history((0..n).map(|i| (f64::from(i), Some(if i == peak { 99.0 } else { 50.0 + (i % 7) as f32 }))));
        let f = frame(3599.0, 3600.0);
        let runs = f.runs(&rows(3600), Series::CpuTemp);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].len() <= 320, "{} points", runs[0].len());
        assert!(runs[0].iter().any(|p| (p[1] - 1.0).abs() < 1e-3), "the peak is gone");
        assert_eq!(runs[0].last().map(|p| p[0]), Some(600.0));

        // A second later the same rows are drawn a second to the left.
        let later = frame(3600.0, 3600.0).runs(&rows(3601), Series::CpuTemp);
        let moved = 600.0 / 3600.0;
        let middle = &runs[0][100];
        assert!(later[0].iter().any(|p| (p[0] + moved - middle[0]).abs() < 1e-2 && p[1] == middle[1]));
    }

    #[test]
    fn the_curve_stays_between_its_points() {
        let points = [[0.0, 50.0], [10.0, 50.0], [20.0, 5.0], [30.0, 5.0], [40.0, 80.0], [50.0, 20.0]];
        let path = smooth(&points);
        for i in 0..=200 {
            let Some(s) = path.sample_at(path.length() * i as f32 / 200.0) else { continue };
            let k = points.iter().rposition(|p| p[0] <= s.point[0] + 1e-3).unwrap_or(0).min(points.len() - 2);
            let (a, b) = (points[k][1], points[k + 1][1]);
            assert!((a.min(b) - 0.2..=a.max(b) + 0.2).contains(&s.point[1]), "{:?} is outside {a}..{b}", s.point);
        }
        assert!(smooth(&[]).is_empty());
        assert!(!wash(&points, 100.0).is_empty());
    }

    #[test]
    fn scales_end_on_round_numbers() {
        for (value, top) in [(0.0, 0.001), (7.0, 8.0), (45.0, 60.0), (60.0, 60.0), (61.0, 80.0), (99.0, 100.0), (110.0, 150.0), (6200.0, 8000.0)] {
            let (hi, step) = round_scale(value);
            assert!((hi - top).abs() < top * 1e-3, "{value} gives {hi}");
            let lines = hi / step;
            assert!((lines - lines.round()).abs() < 1e-3 && (3.0..=4.1).contains(&lines), "{lines} lines for {value}");
        }
    }
}
