//! What the sensors said over the last hour.

use std::collections::VecDeque;

/// At one row a second, an hour.
const KEEP: usize = 3600;

/// Rows further apart than this have a gap between them: nobody was measuring.
pub const GAP: f64 = 3.5;

macro_rules! series {
    ($($name:ident),+ $(,)?) => {
        /// One thing that is plotted over time.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Series { $($name),+ }
        const SERIES: usize = [$(Series::$name),+].len();
    };
}

series! {
    CpuTemp, GpuTemp, CpuLoad, GpuLoad, CpuWatts, GpuWatts, CpuFan, GpuFan, BatteryWatts, Memory, DiskRead, DiskWrite,
    NetDown, NetUp, Delay,
}

/// One moment. What was not known then is not a number.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// Seconds on the app's own clock.
    pub at: f64,
    values: [f32; SERIES],
}

impl Row {
    pub fn new(at: f64) -> Row {
        Row { at, values: [f32::NAN; SERIES] }
    }

    pub fn set(&mut self, series: Series, value: Option<f32>) {
        self.values[series as usize] = value.unwrap_or(f32::NAN);
    }

    pub fn get(&self, series: Series) -> Option<f32> {
        Some(self.values[series as usize]).filter(|v| v.is_finite())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub min: f32,
    pub mean: f32,
    pub max: f32,
}

#[derive(Clone, Debug, Default)]
pub struct History {
    rows: VecDeque<Row>,
}

impl History {
    pub fn push(&mut self, row: Row) {
        if self.rows.len() == KEEP {
            self.rows.pop_front();
        }
        self.rows.push_back(row);
    }

    pub fn last(&self) -> Option<&Row> {
        self.rows.back()
    }

    /// The rows of the last `seconds`, oldest first, and the one before them so that a line can
    /// enter from the edge.
    pub fn last_seconds(&self, seconds: f64) -> impl Iterator<Item = &Row> {
        let from = self.last().map_or(0.0, |r| r.at - seconds);
        let first = self.rows.partition_point(|r| r.at < from);
        self.rows.range(first.saturating_sub(1)..)
    }

    pub fn summary(&self, series: Series, seconds: f64) -> Option<Summary> {
        let from = self.last()?.at - seconds;
        let (mut n, mut sum, mut min, mut max) = (0u32, 0.0f64, f32::INFINITY, f32::NEG_INFINITY);
        for v in self.last_seconds(seconds).filter(|r| r.at >= from).filter_map(|r| r.get(series)) {
            n += 1;
            sum += f64::from(v);
            min = min.min(v);
            max = max.max(v);
        }
        (n > 0).then(|| Summary { min, mean: (sum / f64::from(n)) as f32, max })
    }

    /// The row closest to `at`, unless nobody was measuring around then.
    pub fn nearest(&self, at: f64) -> Option<&Row> {
        let i = self.rows.partition_point(|r| r.at < at);
        let near = [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|i| self.rows.get(i));
        near.min_by(|a, b| (a.at - at).abs().total_cmp(&(b.at - at).abs())).filter(|r| (r.at - at).abs() <= GAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(n: usize) -> History {
        let mut h = History::default();
        for i in 0..n {
            let mut row = Row::new(i as f64);
            row.set(Series::CpuTemp, (i % 10 != 5).then_some(i as f32));
            h.push(row);
        }
        h
    }

    #[test]
    fn it_forgets_what_is_older_than_an_hour() {
        let h = filled(KEEP + 50);
        assert_eq!(h.last_seconds(1e9).count(), KEEP);
        assert_eq!(h.last().map(|r| r.at), Some((KEEP + 49) as f64));
    }

    #[test]
    fn a_window_starts_one_row_early() {
        let h = filled(100);
        let rows: Vec<f64> = h.last_seconds(3.0).map(|r| r.at).collect();
        assert_eq!(rows, [95.0, 96.0, 97.0, 98.0, 99.0]);
        assert_eq!(History::default().last_seconds(60.0).count(), 0);
    }

    #[test]
    fn a_summary_covers_the_window_and_skips_what_is_unknown() {
        let h = filled(100);
        let s = h.summary(Series::CpuTemp, 5.0).expect("known");
        // 94 to 99, without 95.
        assert_eq!((s.min, s.max), (94.0, 99.0));
        assert!((s.mean - 96.8).abs() < 1e-3);
        assert_eq!(h.summary(Series::GpuTemp, 5.0), None);
    }

    #[test]
    fn the_nearest_row_is_not_across_a_gap() {
        let mut h = filled(10);
        h.push(Row::new(100.0));
        assert_eq!(h.nearest(4.4).map(|r| r.at), Some(4.0));
        assert_eq!(h.nearest(-1.0).map(|r| r.at), Some(0.0));
        assert_eq!(h.nearest(50.0).map(|r| r.at), None);
        assert_eq!(h.nearest(101.0).map(|r| r.at), Some(100.0));
        assert_eq!(History::default().nearest(0.0).map(|r| r.at), None);
    }
}
