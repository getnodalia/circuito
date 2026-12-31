// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the instruments read off a result: the amplitude, mean and frequency of a trace, the gain
//! and phase from one trace to another, the band a gain keeps, and the scale of an oscilloscope.
//! Every reading is made from the samples; what cannot be told is `None`, never a guess.

use std::f64::consts::{PI, TAU};

/// How far from its mean period a period may be for a trace to be called periodic.
const PERIOD_SLACK: f64 = 0.05;
/// How far past its middle a trace has to go before the next crossing counts, as a part of its
/// peak-to-peak value: ripple around the middle is not a period.
const HYSTERESIS: f64 = 0.1;
/// A swing under this part of the trace's level is numerical noise, not a signal.
const FLAT: f64 = 1e-6;

/// What a trace is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// Half the peak-to-peak value: over the last whole period of a periodic trace, and over all
    /// of it when it does not repeat.
    pub peak: f64,
    /// The mean over the same stretch.
    pub mean: f64,
    pub min: f64,
    pub max: f64,
    /// `None` when the trace does not repeat at least twice.
    pub frequency: Option<f64>,
    /// The stretch the readings above are of, in seconds.
    pub span: (f64, f64),
}

/// Above zero, which NaN is not.
fn positive(v: f64) -> bool {
    v > 0.0
}

/// The samples of `y` over `t`, checked: as many of one as of the other, finite, in order.
fn valid(t: &[f64], y: &[f64]) -> bool {
    t.len() == y.len()
        && t.len() >= 2
        && t.iter().chain(y).all(|v| v.is_finite())
        && t.windows(2).all(|w| matches!(w, [a, b] if b >= a))
}

fn extent(y: &[f64]) -> (f64, f64) {
    y.iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        })
}

/// When `y` goes up through its middle.
fn rising(t: &[f64], y: &[f64]) -> Vec<f64> {
    let (lo, hi) = extent(y);
    let (middle, slack) = ((lo + hi) / 2.0, (hi - lo) * HYSTERESIS);
    if !positive(slack) || (hi - lo) <= FLAT * hi.abs().max(lo.abs()) {
        return Vec::new();
    }
    let mut out: Vec<f64> = Vec::new();
    // A crossing counts once the trace has gone under the middle and then clearly over it.
    let mut armed = false;
    let mut crossed = None;
    for (ts, ys) in t.windows(2).zip(y.windows(2)) {
        let ([t0, t1], [a, b]) = (ts, ys) else {
            continue;
        };
        if *a < middle - slack {
            armed = true;
            crossed = None;
        }
        if armed && *a <= middle && *b > middle {
            crossed = Some(t0 + (t1 - t0) * (middle - a) / (b - a));
        }
        if *b > middle + slack {
            if let (true, Some(at)) = (armed, crossed) {
                out.push(at);
            }
            armed = false;
            crossed = None;
        }
    }
    out
}

/// The integral of `f(t) · y(t)` from `from` to `to`, by the trapezoid rule on the samples and the
/// two ends.
fn integral(
    t: &[f64],
    y: &[f64],
    (from, to): (f64, f64),
    f: impl Fn(f64) -> (f64, f64),
) -> (f64, f64) {
    let mut sum = (0.0, 0.0);
    for (ts, ys) in t.windows(2).zip(y.windows(2)) {
        let ([t0, t1], [a, b]) = (ts, ys) else {
            continue;
        };
        let (s, e) = (t0.max(from), t1.min(to));
        if e <= s || t1 <= t0 {
            continue;
        }
        let at = |x: f64| a + (b - a) * (x - t0) / (t1 - t0);
        let (ws, we) = (f(s), f(e));
        let half = (e - s) / 2.0;
        sum.0 += half * (ws.0 * at(s) + we.0 * at(e));
        sum.1 += half * (ws.1 * at(s) + we.1 * at(e));
    }
    sum
}

/// Reads the trace `y` over the times `t`.
pub fn reading(t: &[f64], y: &[f64]) -> Option<Reading> {
    if !valid(t, y) {
        return None;
    }
    // Rising or falling, whichever the run holds more of: one that starts on a rise has a whole
    // period less between the others.
    let upside_down: Vec<f64> = y.iter().map(|v| -v).collect();
    let (rises, falls) = (rising(t, y), rising(t, &upside_down));
    let up = if falls.len() > rises.len() {
        falls
    } else {
        rises
    };
    let periods = up.len().saturating_sub(1);
    let mean_period = match (up.first(), up.last()) {
        (Some(a), Some(b)) if periods >= 2 => Some((b - a) / periods as f64),
        _ => None,
    };
    let period = mean_period.filter(|mean| {
        *mean > 0.0
            && up
                .windows(2)
                .all(|w| matches!(w, [a, b] if (b - a - mean).abs() <= PERIOD_SLACK * mean))
    });
    let whole = (*t.first()?, *t.last()?);
    let span = match (period, up.last()) {
        (Some(p), Some(end)) => ((end - p).max(whole.0), *end),
        _ => whole,
    };
    let inside: Vec<f64> = t
        .iter()
        .zip(y)
        .filter(|(at, _)| **at >= span.0 && **at <= span.1)
        .map(|(_, v)| *v)
        .collect();
    let (min, max) = extent(if inside.is_empty() { y } else { &inside });
    let length = span.1 - span.0;
    let mean = if length > 0.0 {
        integral(t, y, span, |_| (1.0, 0.0)).0 / length
    } else {
        *y.first()?
    };
    Some(Reading {
        peak: (max - min) / 2.0,
        mean,
        min,
        max,
        frequency: period.map(|p| 1.0 / p),
        span,
    })
}

/// The gain from `a` to `b` and by how many degrees `b` leads it, both at the frequency `a`
/// repeats at: the ratio of their fundamentals over the last whole periods.
pub fn transfer(t: &[f64], a: &[f64], b: &[f64]) -> Option<(f64, f64)> {
    if !valid(t, a) || !valid(t, b) {
        return None;
    }
    let read = reading(t, a)?;
    let f = read.frequency?;
    // As many whole periods as fit before the end of the last one, up to five.
    let start = *t.first()?;
    let n = ((read.span.1 - start) * f + 1e-6).floor().clamp(1.0, 5.0);
    let span = (read.span.1 - n / f, read.span.1);
    let turn = |x: f64| ((TAU * f * x).cos(), -(TAU * f * x).sin());
    let (ar, ai) = integral(t, a, span, turn);
    let (br, bi) = integral(t, b, span, turn);
    let (ma, mb) = (ar.hypot(ai), br.hypot(bi));
    if !positive(ma) || !mb.is_finite() {
        return None;
    }
    let mut phase = bi.atan2(br) - ai.atan2(ar);
    if phase > PI {
        phase -= TAU;
    } else if phase <= -PI {
        phase += TAU;
    }
    Some((mb / ma, if mb > 0.0 { phase.to_degrees() } else { 0.0 }))
}

/// The band a gain keeps: its highest value and where it has fallen 3 dB from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    /// The highest gain, in decibels.
    pub top: f64,
    /// The last frequency under the band where the gain is 3 dB down, if it is in the sweep.
    pub low: Option<f64>,
    /// The first one over it.
    pub high: Option<f64>,
}

/// Half the power: 10 log10 2.
pub const HALF_POWER_DB: f64 = 3.010_299_956_639_812;

/// Reads the band of `db` over the frequencies `f` (rising, over zero).
pub fn band(f: &[f64], db: &[f64]) -> Option<Band> {
    if !valid(f, db) || !positive(*f.first()?) {
        return None;
    }
    let (peak, top) = db
        .iter()
        .enumerate()
        .fold((0, f64::NEG_INFINITY), |(at, top), (i, v)| {
            if *v > top {
                (i, *v)
            } else {
                (at, top)
            }
        });
    let level = top - HALF_POWER_DB;
    // Between two samples the gain is a line over the logarithm of the frequency.
    let cross = |i: usize| -> Option<f64> {
        let (f0, f1) = (f.get(i)?.ln(), f.get(i + 1)?.ln());
        let (a, b) = (db.get(i)?, db.get(i + 1)?);
        ((a - level) * (b - level) <= 0.0 && a != b)
            .then(|| (f0 + (f1 - f0) * (level - a) / (b - a)).exp())
    };
    Some(Band {
        top,
        low: (0..peak).rev().find_map(cross),
        high: (peak..f.len().saturating_sub(1)).find_map(cross),
    })
}

/// The least step of 1, 2 or 5 times a power of ten with which `span` fits in `divisions`.
pub fn per_division(span: f64, divisions: f64) -> f64 {
    let raw = span / divisions;
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let decade = 10f64.powf(raw.log10().floor());
    let steps = [1.0, 2.0, 5.0, 10.0];
    steps
        .iter()
        .map(|s| s * decade)
        .find(|s| *s >= raw * (1.0 - 1e-9))
        .unwrap_or(decade * 10.0)
}

/// `y` over `t` as at most two points for each of `columns` equal stretches of the time: the least
/// and the greatest of each, so a spike is never lost.
pub fn thin(t: &[f64], y: &[f64], columns: usize) -> Vec<(f64, f64)> {
    let pairs = || t.iter().copied().zip(y.iter().copied());
    let (Some(first), Some(last)) = (t.first(), t.last()) else {
        return Vec::new();
    };
    let width = (last - first) / columns.max(1) as f64;
    if t.len() <= columns.saturating_mul(2) || !positive(width) {
        return pairs().collect();
    }
    let mut out = Vec::with_capacity(columns * 2 + 2);
    let mut column = 0;
    let mut kept: Option<[(f64, f64); 2]> = None;
    let mut flush = |kept: &mut Option<[(f64, f64); 2]>| {
        if let Some([lo, hi]) = kept.take() {
            let (a, b) = if lo.0 <= hi.0 { (lo, hi) } else { (hi, lo) };
            out.push(a);
            if a != b {
                out.push(b);
            }
        }
    };
    for (at, v) in pairs() {
        let here = ((at - first) / width) as usize;
        if here != column {
            flush(&mut kept);
            column = here;
        }
        kept = Some(match kept {
            None => [(at, v); 2],
            Some([lo, hi]) => [
                if v < lo.1 { (at, v) } else { lo },
                if v > hi.1 { (at, v) } else { hi },
            ],
        });
    }
    flush(&mut kept);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` samples over `length` seconds, unevenly spaced as a solver's steps are.
    fn times(n: usize, length: f64) -> Vec<f64> {
        (0..n)
            .map(|i| {
                let x = i as f64 / (n - 1) as f64;
                length * (x + 0.002 * (TAU * 7.0 * x).sin())
            })
            .collect()
    }

    fn near(a: f64, b: f64, tolerance: f64) {
        assert!((a - b).abs() <= tolerance, "{a} is not {b} ± {tolerance}");
    }

    #[test]
    fn a_sine_reads_its_amplitude_its_offset_and_its_frequency() {
        let t = times(2001, 5e-3);
        let y: Vec<f64> = t
            .iter()
            .map(|t| 5.77 + 0.459 * (TAU * 1000.0 * t).sin())
            .collect();
        let r = reading(&t, &y).unwrap();
        // Samples 2.5 µs apart miss a crest by at most 1.25 µs: 3e-5 of the amplitude. The line
        // between two samples is off by the same order.
        near(r.peak, 0.459, 0.459 * 1e-4);
        near(r.mean, 5.77, 1e-4);
        near(r.frequency.unwrap(), 1000.0, 0.1);
    }

    #[test]
    fn three_periods_that_start_on_a_rise_are_enough() {
        let t = times(601, 3e-3);
        let y: Vec<f64> = t.iter().map(|t| (TAU * 1e3 * t).sin()).collect();
        let r = reading(&t, &y).unwrap();
        near(r.frequency.unwrap(), 1e3, 1.0);
        near(r.peak, 1.0, 1e-3);
    }

    #[test]
    fn what_does_not_repeat_has_no_frequency() {
        let t = times(500, 5e-3);
        let step: Vec<f64> = t.iter().map(|t| 1.0 - (-t / 1e-3).exp()).collect();
        let r = reading(&t, &step).unwrap();
        assert_eq!(r.frequency, None);
        near(r.max, 1.0 - (-5.0_f64).exp(), 1e-9);
        // A level with the noise of its last digits is not a wave.
        let flat: Vec<f64> = (0..500).map(|i| 12.0 + 1e-9 * f64::from(i % 2)).collect();
        assert_eq!(reading(&t, &flat).unwrap().frequency, None);
        // Nor is one bump, nor a trace that repeats at no fixed pace.
        let chirp: Vec<f64> = t.iter().map(|t| (TAU * 4e5 * t * t).sin()).collect();
        assert_eq!(reading(&t, &chirp).unwrap().frequency, None);
    }

    #[test]
    fn ripple_around_the_middle_is_not_a_period() {
        let t = times(8001, 4e-3);
        let y: Vec<f64> = t
            .iter()
            .map(|t| (TAU * 1000.0 * t).sin() + 0.05 * (TAU * 50_000.0 * t).sin())
            .collect();
        // The ripple moves each crossing by up to its size over the wave's slope: 8 µs in 1 ms.
        near(reading(&t, &y).unwrap().frequency.unwrap(), 1000.0, 10.0);
    }

    #[test]
    fn the_transfer_of_a_low_pass_is_the_analytic_one() {
        // The steady state of an RC low pass with its corner at 1 kHz, driven at 1 kHz: a gain of
        // 1/√2 and 45 degrees behind.
        let t = times(4001, 4e-3);
        let w = TAU * 1000.0;
        let a: Vec<f64> = t.iter().map(|t| (w * t).sin()).collect();
        let b: Vec<f64> = t
            .iter()
            .map(|t| 0.5_f64.sqrt() * (w * t - PI / 4.0).sin())
            .collect();
        let (gain, phase) = transfer(&t, &a, &b).unwrap();
        // Both fundamentals carry nearly the same trapezoid error (h²ω²/12 ≈ 3e-6).
        near(gain, 0.5_f64.sqrt(), 1e-5);
        near(phase, -45.0, 1e-2);
        // An offset on either side changes nothing.
        let raised: Vec<f64> = b.iter().map(|b| b + 5.0).collect();
        let (same, turned) = transfer(&t, &a, &raised).unwrap();
        near(same, gain, 1e-3);
        near(turned, phase, 0.1);
        assert_eq!(transfer(&t, &vec![1.0; t.len()], &b), None);
    }

    #[test]
    fn an_inverting_gain_is_half_a_turn() {
        let t = times(2001, 3e-3);
        let a: Vec<f64> = t.iter().map(|t| 0.1 * (TAU * 1e3 * t).sin()).collect();
        let b: Vec<f64> = a.iter().map(|v| -4.59 * v).collect();
        let (gain, phase) = transfer(&t, &a, &b).unwrap();
        near(gain, 4.59, 1e-9);
        near(phase.abs(), 180.0, 1e-6);
    }

    #[test]
    fn the_band_of_a_band_pass_ends_at_its_two_corners() {
        let f: Vec<f64> = (0..=140)
            .map(|i| 10f64.powf(f64::from(i) / 20.0 - 1.0))
            .collect();
        let gain = |f: f64, low: f64, high: f64| {
            let up = (f / low) / (1.0 + (f / low).powi(2)).sqrt();
            20.0 * (4.59 * up / (1.0 + (f / high).powi(2)).sqrt()).log10()
        };
        let db: Vec<f64> = f.iter().map(|f| gain(*f, 2.0, 50_000.0)).collect();
        let b = band(&f, &db).unwrap();
        // Corners four decades apart: the top is within 2e-4 dB of the ideal one, and the line
        // between samples a twentieth of a decade apart is off by under 0.3 %.
        near(b.top, 20.0 * 4.59_f64.log10(), 1e-3);
        near(b.low.unwrap(), 2.0, 0.006);
        near(b.high.unwrap(), 50_000.0, 150.0);
        // A low pass has no lower end, and a flat gain no end at all.
        let low: Vec<f64> = f.iter().map(|f| gain(*f, 1e-9, 159.15)).collect();
        assert_eq!(band(&f, &low).unwrap().low, None);
        assert_eq!(
            band(&f, &vec![3.0; f.len()]).unwrap(),
            Band {
                top: 3.0,
                low: None,
                high: None
            }
        );
    }

    #[test]
    fn the_scale_is_the_least_that_fits() {
        for (span, step) in [
            (0.918, 0.2),
            (10.0, 2.0),
            (6.0, 1.0),
            (6.1, 2.0),
            (1e-3, 2e-4),
        ] {
            near(per_division(span, 6.0), step, step * 1e-9);
        }
        for nothing in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(per_division(nothing, 6.0), 1.0);
        }
    }

    #[test]
    fn a_thinned_trace_keeps_its_spikes() {
        let t: Vec<f64> = (0..100_000).map(f64::from).collect();
        let mut y = vec![0.0; t.len()];
        y[54_321] = 7.0;
        y[70_001] = -3.0;
        let thin = thin(&t, &y, 300);
        assert!(thin.len() <= 602, "{}", thin.len());
        assert!(thin.contains(&(54_321.0, 7.0)) && thin.contains(&(70_001.0, -3.0)));
        assert!(thin.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    #[test]
    fn hostile_samples_read_nothing() {
        assert_eq!(reading(&[], &[]), None);
        assert_eq!(reading(&[0.0], &[1.0]), None);
        assert_eq!(reading(&[0.0, 1.0], &[1.0]), None);
        assert_eq!(reading(&[0.0, 1.0], &[1.0, f64::NAN]), None);
        assert_eq!(reading(&[1.0, 0.0], &[1.0, 2.0]), None);
        assert_eq!(band(&[0.0, 1.0], &[1.0, 2.0]), None);
        assert_eq!(transfer(&[0.0, 1.0], &[1.0, 2.0], &[1.0]), None);
        assert!(thin(&[], &[], 10).is_empty());
        // Two samples at one time: a source's step.
        assert!(reading(&[0.0, 1.0, 1.0, 2.0], &[0.0, 0.0, 5.0, 5.0]).is_some());
    }
}
