// SPDX-License-Identifier: MIT OR Apache-2.0
//! Evaluates the `.four` cards of a netlist on a transient result.
//!
//! The last full period of the run, `[tstop - 1/f, tstop]`, is analysed. Each signal is the
//! piecewise linear curve through its accepted time points, and its Fourier integrals are taken
//! exactly on that curve (no resampling, no window, no FFT), so for a source that is itself
//! piecewise linear the components are exact and for any other signal the error is that of the
//! sample density. Phases are those of cosines, `y = dc + sum mag_n cos(2 pi n f t + phase_n)`,
//! with `t = 0` at the start of the analysed period.

use circuito_core::measure::Expr;
use circuito_core::netlist::Netlist;

use crate::measure::{signal_series, window};
use crate::result::{AnalysisResult, Kind};

/// One component.
#[derive(Debug, Clone, PartialEq)]
pub struct Harmonic {
    /// Its number: 1 is the fundamental.
    pub n: u32,
    /// Its frequency, hertz.
    pub frequency: f64,
    /// Its amplitude (a peak value, not an rms one).
    pub magnitude: f64,
    /// Its phase in degrees, in (-180, 180].
    pub phase_deg: f64,
    /// Its amplitude divided by the fundamental's.
    pub normalized_magnitude: f64,
    /// Its phase minus the fundamental's, in degrees, in (-180, 180].
    pub normalized_phase_deg: f64,
}

/// The components of one signal.
#[derive(Debug, Clone, PartialEq)]
pub struct FourierSeries {
    /// The signal.
    pub signal: String,
    /// The fundamental frequency, hertz.
    pub fundamental: f64,
    /// The mean over the period.
    pub dc: f64,
    /// The harmonics, the fundamental first.
    pub harmonics: Vec<Harmonic>,
    /// Total harmonic distortion in percent: the root of the sum of the squares of harmonics 2
    /// and up, over the fundamental. Only the harmonics the card asked for are in it.
    pub thd_percent: f64,
    /// Things worth knowing that did not stop the analysis.
    pub warnings: Vec<String>,
}

/// One signal of one card, and what came of it.
#[derive(Debug, Clone, PartialEq)]
pub struct FourierOutcome {
    /// The card, as written back.
    pub card: String,
    /// The signal.
    pub signal: String,
    /// The components, or why there are none.
    pub series: Result<FourierSeries, String>,
}

/// Evaluate the `.four` cards of `netlist` on a transient `result`; other results have none.
#[must_use]
pub fn fourier(netlist: &Netlist, result: &AnalysisResult) -> Vec<FourierOutcome> {
    if result.kind != Kind::Tran {
        return Vec::new();
    }
    let mut out = Vec::new();
    for card in &netlist.fours {
        for sig in &card.signals {
            let series = analyse(result, sig, card.frequency, card.harmonics);
            out.push(FourierOutcome {
                card: card.to_string(),
                signal: sig.clone(),
                series,
            });
        }
    }
    out
}

fn wrap_degrees(mut d: f64) -> f64 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    d
}

fn analyse(
    result: &AnalysisResult,
    signal: &str,
    frequency: f64,
    harmonics: u32,
) -> Result<FourierSeries, String> {
    let table = &result.table;
    let expr = Expr::parse(signal)?;
    let y = signal_series(table, &expr)?;
    let x = &table.axis;
    let period = 1.0 / frequency;
    let (Some(&first), Some(&last)) = (x.first(), x.last()) else {
        return Err("the result has no points".into());
    };
    let slack = 1e-9 * period;
    if last - first < period - slack {
        return Err(format!(
            "the run recorded {} s, less than one period ({} s) of {} Hz",
            circuito_core::format_value(last - first),
            circuito_core::format_value(period),
            circuito_core::format_value(frequency)
        ));
    }
    let lo = (last - period).max(first);
    let (wx, wy) = window(x, &y, Some(lo), Some(lo + period))
        .or_else(|_| window(x, &y, Some(lo), Some(last)))?;
    let tau: Vec<f64> = wx.iter().map(|t| t - lo).collect();
    let mut warnings = Vec::new();
    let samples = wx.len().saturating_sub(1);
    if samples < 20 * harmonics as usize {
        warnings.push(format!(
            "the analysed period holds only {samples} time steps for {harmonics} harmonics: the higher ones are not reliable (give .tran a smaller maximum step)"
        ));
    }
    let mut dc = 0.0;
    for (t, v) in tau.windows(2).zip(wy.windows(2)) {
        dc += 0.5 * (v[0] + v[1]) * (t[1] - t[0]);
    }
    dc /= period;
    let mut comps: Vec<(u32, f64, f64)> = Vec::with_capacity(harmonics as usize);
    for n in 1..=harmonics {
        let theta = std::f64::consts::TAU * f64::from(n) / period;
        let (mut c, mut s) = (0.0, 0.0);
        for (t, v) in tau.windows(2).zip(wy.windows(2)) {
            let dt = t[1] - t[0];
            if dt <= 0.0 {
                continue;
            }
            let slope = (v[1] - v[0]) / dt;
            let (s0, c0) = (theta * t[0]).sin_cos();
            let (s1, c1) = (theta * t[1]).sin_cos();
            c += (v[1] * s1 - v[0] * s0) / theta + slope * (c1 - c0) / (theta * theta);
            s += -(v[1] * c1 - v[0] * c0) / theta + slope * (s1 - s0) / (theta * theta);
        }
        let (a, b) = (2.0 * c / period, 2.0 * s / period);
        comps.push((n, a.hypot(b), -b.atan2(a).to_degrees()));
    }
    let Some(&(_, m1, p1)) = comps.first() else {
        return Err("no harmonics were asked for".into());
    };
    // Rounding leaves about 1e-15 of the signal's size in every component of a constant, which
    // must not be read as a fundamental.
    let scale = wy.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    if m1 <= 1e-9 * scale || m1 <= 1e-30 {
        return Err(
            "the fundamental component is zero, so the distortion and the normalised values are undefined"
                .into(),
        );
    }
    let list: Vec<Harmonic> = comps
        .iter()
        .map(|&(n, m, p)| Harmonic {
            n,
            frequency: f64::from(n) * frequency,
            magnitude: m,
            phase_deg: wrap_degrees(p),
            normalized_magnitude: m / m1,
            normalized_phase_deg: wrap_degrees(p - p1),
        })
        .collect();
    let thd = comps
        .iter()
        .skip(1)
        .map(|&(_, m, _)| m * m)
        .sum::<f64>()
        .sqrt()
        / m1
        * 100.0;
    if !(dc.is_finite() && thd.is_finite() && list.iter().all(|h| h.magnitude.is_finite())) {
        return Err("the result is not a finite number".into());
    }
    Ok(FourierSeries {
        signal: expr.signal,
        fundamental: frequency,
        dc,
        harmonics: list,
        thd_percent: thd,
        warnings,
    })
}
