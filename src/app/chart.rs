//! Lines over session time. Breaks in a line are menus or loading.

use std::fmt::Write;

use super::sessions::Points;
use super::text::clock;

/// Seconds without a sample that break a line.
const GAP: f64 = 60.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: &'static str,
    /// In pink instead of blue.
    pub accent: bool,
    /// Filled down to zero.
    pub solid: bool,
    pub points: Points,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chart {
    pub unit: &'static str,
    /// What to say without any samples.
    pub empty: &'static str,
    pub series: Vec<Series>,
    span: (f64, f64),
    step: u32,
    top: u32,
}

impl Chart {
    /// Series without points are left out. The span is that of the samples unless it is given.
    pub fn new(
        unit: &'static str,
        empty: &'static str,
        mut series: Vec<Series>,
        span: Option<(f64, f64)>,
    ) -> Self {
        series.retain(|series| !series.points.is_empty());
        let mut values: Vec<_> = series
            .iter()
            .flat_map(|series| &series.points)
            .map(|&(_, value)| value)
            .collect();
        values.sort_by(f64::total_cmp);
        let Some(&highest) = values.last() else {
            return Self {
                unit,
                empty,
                ..Self::default()
            };
        };
        let times = || {
            series
                .iter()
                .flat_map(|series| &series.points)
                .map(|&(time, _)| time)
        };
        let all = || {
            (
                times().fold(f64::INFINITY, f64::min),
                times().fold(f64::NEG_INFINITY, f64::max),
            )
        };
        let span = span.unwrap_or_else(all);
        // Brief spikes run off the top instead of flattening everything else.
        let usual = values[(0.98 * (values.len() - 1) as f64) as usize];
        let high = highest.min(1.25 * usual);
        let steps = [5, 10, 20, 25, 50, 100, 200, 500, 1000, 10_000];
        let step = steps
            .into_iter()
            .find(|&step| high / f64::from(step) <= 4.0)
            .unwrap_or(100_000);
        let top = step * ((high / f64::from(step)) as u32 + 1);
        Self {
            unit,
            empty,
            series,
            span,
            step,
            top,
        }
    }

    /// Labels of the horizontal lines, and how far up they are.
    pub fn ticks(&self) -> Vec<(u32, f32)> {
        let values = (0..=self.top).step_by(self.step.max(1) as usize);
        values
            .filter(|_| self.step > 0)
            .map(|value| (value, value as f32 / self.top as f32))
            .collect()
    }

    fn seconds(&self) -> f64 {
        (self.span.1 - self.span.0).max(1.0)
    }

    pub fn length(&self) -> String {
        clock(self.seconds())
    }

    /// Where a point goes, as fractions of the width and of the height from the top.
    fn place(&self, (time, value): (f64, f64)) -> (f64, f64) {
        (
            (time - self.span.0) / self.seconds(),
            1.0 - value / f64::from(self.top.max(1)),
        )
    }

    /// The commands that draw a series in an area of this size. A filled one is closed at zero.
    pub fn path(&self, index: usize, fill: bool, width: f32, height: f32) -> String {
        let mut path = String::new();
        let Some(series) = self.series.get(index) else {
            return path;
        };
        let close = |path: &mut String, start: f64, end: f64| {
            if fill {
                let _ = write!(path, "L{end:.1} {height:.1}L{start:.1} {height:.1}Z");
            }
        };
        let (mut before, mut start, mut end) = (f64::NEG_INFINITY, 0.0, 0.0);
        for &point in &series.points {
            let (x, y) = self.place(point);
            let (x, y) = (x * f64::from(width), y * f64::from(height));
            let command = if point.0 - before > GAP { 'M' } else { 'L' };
            if command == 'M' {
                if !path.is_empty() {
                    close(&mut path, start, end);
                }
                start = x;
            }
            let _ = write!(path, "{command}{x:.1} {y:.1}");
            (before, end) = (point.0, x);
        }
        close(&mut path, start, end);
        path
    }

    /// The values nearest to a place along the chart, skipping series with no sample there.
    pub fn reading(&self, ratio: f32) -> Option<(String, Vec<Spot>)> {
        let time = self.span.0 + f64::from(ratio.clamp(0.0, 1.0)) * self.seconds();
        let mut text = clock((time - self.span.0).max(0.0));
        let mut spots = Vec::new();
        for series in &self.series {
            let nearest = series
                .points
                .iter()
                .min_by(|a, b| (a.0 - time).abs().total_cmp(&(b.0 - time).abs()));
            if let Some(&point) = nearest.filter(|point| (point.0 - time).abs() <= GAP) {
                let (x, y) = self.place(point);
                spots.push(Spot {
                    x: x as f32,
                    y: y.max(0.0) as f32,
                    accent: series.accent,
                });
                let _ = write!(text, "   {} {:.0}{}", series.name, point.1, self.unit);
            }
        }
        (!spots.is_empty()).then_some((text, spots))
    }
}

/// A marked value, placed like the points of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub accent: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(points: Points) -> Chart {
        let series = Series {
            name: "Base",
            accent: true,
            solid: true,
            points,
        };
        let empty = Series {
            name: "Shown",
            accent: false,
            solid: false,
            points: Vec::new(),
        };
        Chart::new(" FPS", "Nothing", vec![empty, series], Some((0.0, 200.0)))
    }

    #[test]
    fn lines_break_at_gaps() {
        let chart = chart(vec![(0.0, 30.0), (10.0, 40.0), (100.0, 20.0), (110.0, 20.0)]);
        assert_eq!(chart.series.len(), 1);
        assert_eq!(
            chart.ticks(),
            [(0, 0.0), (10, 0.25), (20, 0.5), (30, 0.75), (40, 1.0)]
        );
        assert_eq!(
            chart.path(0, false, 200.0, 50.0),
            "M0.0 12.5L10.0 0.0M100.0 25.0L110.0 25.0"
        );
        let filled = chart.path(0, true, 200.0, 50.0);
        assert!(
            filled.starts_with("M0.0 12.5L10.0 0.0L10.0 50.0L0.0 50.0ZM100.0"),
            "{filled}"
        );
        assert_eq!(filled.matches('Z').count(), 2);
        assert_eq!(chart.length(), "3 min");
    }

    #[test]
    fn readings_skip_gaps() {
        let chart = chart(vec![(0.0, 30.0), (10.0, 40.0), (190.0, 20.0)]);
        let (text, spots) = chart.reading(0.05).unwrap();
        assert_eq!((text.as_str(), spots.len()), ("10 s   Base 40 FPS", 1));
        assert_eq!(chart.reading(0.5), None);
    }

    #[test]
    fn spikes_do_not_flatten_the_rest() {
        let mut points: Points = (0..100).map(|time| (f64::from(time), 40.0)).collect();
        points[50].1 = 900.0;
        assert_eq!(chart(points).ticks().last().unwrap().0, 60);
        assert_eq!(chart(Vec::new()).ticks(), []);
    }
}
