// SPDX-License-Identifier: MIT OR Apache-2.0
//! Statistics over the runs of a `.step`, for Monte Carlo and corner analyses: the mean, the
//! sample standard deviation and the extremes of every signal at an operating point, and of every
//! `.meas` result.
//!
//! The standard deviation is the sample one (divisor n - 1) and is zero with a single value. A run
//! that failed, and a measurement that could not be taken, are counted apart and never enter a
//! number.

use crate::measure::MeasureOutcome;
use crate::result::{AnalysisResult, Kind, Values};

/// The numbers one quantity took over the runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Statistics {
    /// The signal (`V(out)`) or measurement name.
    pub name: String,
    /// How many runs gave a number.
    pub count: usize,
    /// How many runs did not (a failed measurement), so `count + failed` is the runs asked.
    pub failed: usize,
    /// The mean.
    pub mean: f64,
    /// The sample standard deviation.
    pub std_dev: f64,
    /// The smallest value.
    pub min: f64,
    /// The largest value.
    pub max: f64,
}

/// Welford's running mean and variance: stable for the long runs of a Monte Carlo.
#[derive(Default)]
struct Running {
    n: usize,
    mean: f64,
    m2: f64,
    min: f64,
    max: f64,
}

impl Running {
    fn push(&mut self, x: f64) {
        self.n += 1;
        if self.n == 1 {
            self.min = x;
            self.max = x;
        } else {
            self.min = self.min.min(x);
            self.max = self.max.max(x);
        }
        let d = x - self.mean;
        self.mean += d / self.n as f64;
        self.m2 += d * (x - self.mean);
    }

    fn finish(&self, name: &str, failed: usize) -> Statistics {
        let std_dev = if self.n > 1 {
            (self.m2 / (self.n - 1) as f64).sqrt()
        } else {
            0.0
        };
        Statistics {
            name: name.to_string(),
            count: self.n,
            failed,
            mean: self.mean,
            std_dev,
            min: self.min,
            max: self.max,
        }
    }
}

/// The statistics of each `.meas` over the runs: `per_run` holds the outcomes of one run each, in
/// the order the cards were given. A name is listed once, in the order it first appears.
#[must_use]
pub fn measure_statistics(per_run: &[Vec<MeasureOutcome>]) -> Vec<Statistics> {
    let mut names: Vec<String> = Vec::new();
    for run in per_run {
        for o in run {
            if !names.contains(&o.name) {
                names.push(o.name.clone());
            }
        }
    }
    names
        .iter()
        .map(|name| {
            let mut r = Running::default();
            let mut failed = 0;
            for run in per_run {
                for o in run.iter().filter(|o| o.name == *name) {
                    match o.value {
                        Ok(v) if v.is_finite() => r.push(v),
                        _ => failed += 1,
                    }
                }
            }
            r.finish(name, failed)
        })
        .collect()
}

/// The statistics of every real signal of the `.op` and `.tf` results among `results` (one value
/// per run). Other kinds have an axis, and `.meas` is how they are reduced to numbers.
#[must_use]
pub fn point_statistics(results: &[&AnalysisResult]) -> Vec<Statistics> {
    let mut names: Vec<&str> = Vec::new();
    for r in results
        .iter()
        .filter(|r| matches!(r.kind, Kind::Op | Kind::Tf))
    {
        for s in &r.table.signals {
            if matches!(s.values, Values::Real(_)) && !names.contains(&s.name.as_str()) {
                names.push(&s.name);
            }
        }
    }
    names
        .iter()
        .map(|name| {
            let mut run = Running::default();
            let mut failed = 0;
            for r in results
                .iter()
                .filter(|r| matches!(r.kind, Kind::Op | Kind::Tf))
            {
                let v = r
                    .table
                    .signals
                    .iter()
                    .find(|s| s.name == *name)
                    .and_then(|s| match &s.values {
                        Values::Real(v) => v.first().copied(),
                        Values::Complex(_) => None,
                    });
                match v {
                    Some(x) if x.is_finite() => run.push(x),
                    _ => failed += 1,
                }
            }
            run.finish(name, failed)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(name: &str, v: Result<f64, String>) -> MeasureOutcome {
        MeasureOutcome {
            name: name.into(),
            card: String::new(),
            value: v,
        }
    }

    #[test]
    fn mean_and_sample_deviation_of_a_known_set() {
        // 2, 4, 4, 4, 5, 5, 7, 9: mean 5, sum of squares 32, sample variance 32/7.
        let runs: Vec<Vec<MeasureOutcome>> = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]
            .iter()
            .map(|v| vec![out("x", Ok(*v))])
            .collect();
        let s = &measure_statistics(&runs)[0];
        assert_eq!((s.count, s.failed, s.min, s.max), (8, 0, 2.0, 9.0));
        assert!((s.mean - 5.0).abs() < 1e-12);
        assert!((s.std_dev - (32.0f64 / 7.0).sqrt()).abs() < 1e-12);
    }

    #[test]
    fn failed_measurements_are_counted_and_never_averaged() {
        let runs = vec![
            vec![out("x", Ok(1.0))],
            vec![out("x", Err("no crossing".into()))],
            vec![out("x", Ok(3.0))],
        ];
        let s = &measure_statistics(&runs)[0];
        assert_eq!((s.count, s.failed), (2, 1));
        assert!((s.mean - 2.0).abs() < 1e-12);
    }

    #[test]
    fn one_value_has_no_spread_and_no_runs_no_statistics() {
        let s = &measure_statistics(&[vec![out("x", Ok(4.0))]])[0];
        assert_eq!((s.count, s.std_dev, s.mean), (1, 0.0, 4.0));
        assert!(measure_statistics(&[]).is_empty());
        assert!(point_statistics(&[]).is_empty());
    }
}
