// SPDX-License-Identifier: MIT OR Apache-2.0
//! Evaluates the `.meas` cards of a netlist on the result of an analysis.
//!
//! Every signal is treated as piecewise linear between its samples, so a measurement is exact for
//! the interpolated curve and as accurate as the sample density for the circuit: a crossing, a
//! value at a position and the edges of a window are linear interpolations, and the integrals are
//! exact for the piecewise linear curve (the square for RMS is integrated exactly too, not
//! approximated by the trapezoid rule). A measurement that cannot be taken says why instead of
//! returning a number.

use circuito_core::measure::{Crossing, Edge, Expr, Func, Measure, MeasureOn, Spec, View};
use circuito_core::netlist::Netlist;

use crate::result::{AnalysisResult, Kind, Table};

/// One measurement and what came of it.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasureOutcome {
    /// The measurement's name.
    pub name: String,
    /// The card, as written back.
    pub card: String,
    /// The number, or why there is none.
    pub value: Result<f64, String>,
}

/// Evaluate the `.meas` cards of `netlist` that read this kind of result.
///
/// A card with no analysis word reads every `.dc`, `.ac` and `.tran` result; `.op` and `.noise`
/// results have no axis to measure along, so none is evaluated for them.
#[must_use]
pub fn measure(netlist: &Netlist, result: &AnalysisResult) -> Vec<MeasureOutcome> {
    netlist
        .measures
        .iter()
        .filter(|m| applies(m.on, result.kind))
        .map(|m| MeasureOutcome {
            name: m.name.clone(),
            card: m.to_string(),
            value: take(m, &result.table),
        })
        .collect()
}

fn applies(on: Option<MeasureOn>, kind: Kind) -> bool {
    matches!(
        (on, kind),
        (Some(MeasureOn::Dc) | None, Kind::Dc)
            | (Some(MeasureOn::Ac) | None, Kind::Ac)
            | (Some(MeasureOn::Tran) | None, Kind::Tran)
    )
}

/// Take one measurement from a table.
fn take(m: &Measure, table: &Table) -> Result<f64, String> {
    let x = &table.axis;
    if x.len() < 2 {
        return Err("the result has fewer than two points".into());
    }
    let ascending = match (x.first(), x.last()) {
        (Some(a), Some(b)) if b > a => true,
        (Some(a), Some(b)) if b < a => false,
        _ => return Err("the axis does not move".into()),
    };
    // A descending sweep (`.dc V1 10 0 1`) is measured along its reversed axis.
    let axis: Vec<f64> = if ascending {
        x.clone()
    } else {
        x.iter().rev().copied().collect()
    };
    if axis.windows(2).any(|w| w[1] < w[0] || !w[0].is_finite()) {
        return Err("the axis is not monotonic".into());
    }
    let series = |e: &Expr| -> Result<Vec<f64>, String> {
        let mut y = signal_series(table, e)?;
        if !ascending {
            y.reverse();
        }
        Ok(y)
    };
    match &m.spec {
        Spec::Stat {
            func,
            expr,
            from,
            to,
        } => stat(*func, &axis, &series(expr)?, *from, *to),
        Spec::FindAt { expr, at } => at_position(&axis, &series(expr)?, *at),
        Spec::FindWhen { expr, when } => {
            let at = crossing(&axis, &series(&when.expr)?, when)?;
            at_position(&axis, &series(expr)?, at)
        }
        Spec::When(when) => crossing(&axis, &series(&when.expr)?, when),
        Spec::TrigTarg { trig, targ } => {
            let a =
                crossing(&axis, &series(&trig.expr)?, trig).map_err(|e| format!("TRIG: {e}"))?;
            let b =
                crossing(&axis, &series(&targ.expr)?, targ).map_err(|e| format!("TARG: {e}"))?;
            Ok(b - a)
        }
    }
}

/// The samples of `e` along the axis, as real numbers.
pub(crate) fn signal_series(table: &Table, e: &Expr) -> Result<Vec<f64>, String> {
    let Some(sig) = table.signal(&e.signal) else {
        let names: Vec<&str> = table.signals.iter().map(|s| s.name.as_str()).collect();
        let shown = names.iter().take(8).copied().collect::<Vec<_>>().join(", ");
        return Err(format!(
            "there is no signal {} in the result (it has {}{})",
            e.signal,
            shown,
            if names.len() > 8 { ", ..." } else { "" }
        ));
    };
    let mut out = Vec::with_capacity(sig.len());
    for i in 0..sig.len() {
        let Some(c) = sig.at(i) else {
            return Err(format!("{} has a missing sample", e.signal));
        };
        let y = match e.view {
            View::Plain => {
                if matches!(sig.values, crate::result::Values::Real(_)) {
                    c.re
                } else {
                    c.norm()
                }
            }
            View::Re => c.re,
            View::Im => c.im,
            View::Mag => c.norm(),
            View::Db => 20.0 * c.norm().log10(),
            View::Ph => c.arg().to_degrees(),
        };
        if !y.is_finite() {
            return Err(format!(
                "{e} is not finite at sample {i} (a decibel value of exactly zero?)"
            ));
        }
        out.push(y);
    }
    if out.len() != table.axis.len() {
        return Err(format!("{} does not match the axis", e.signal));
    }
    Ok(out)
}

/// The value of the piecewise linear curve through `(x, y)` at `at`.
fn interpolate(x: &[f64], y: &[f64], at: f64) -> Option<f64> {
    let first = *x.first()?;
    let last = *x.last()?;
    // A little slack for a position computed from the axis itself.
    let slack = 1e-12 * (last - first).abs();
    if at < first - slack || at > last + slack {
        return None;
    }
    let at = at.clamp(first, last);
    let after = x.partition_point(|&v| v <= at);
    if after == 0 {
        return y.first().copied();
    }
    let i = after - 1;
    if after >= x.len() {
        return y.get(i).copied();
    }
    let (x0, x1) = (*x.get(i)?, *x.get(after)?);
    let (y0, y1) = (*y.get(i)?, *y.get(after)?);
    // `after` is the first sample beyond `at`, so x1 > at >= x0.
    Some(y0 + (y1 - y0) * (at - x0) / (x1 - x0))
}

fn at_position(x: &[f64], y: &[f64], at: f64) -> Result<f64, String> {
    interpolate(x, y, at).ok_or_else(|| {
        format!(
            "{} is outside the swept range {} to {}",
            circuito_core::format_value(at),
            circuito_core::format_value(x.first().copied().unwrap_or(0.0)),
            circuito_core::format_value(x.last().copied().unwrap_or(0.0)),
        )
    })
}

/// The axis position of the `n`th crossing of the level.
fn crossing(x: &[f64], y: &[f64], c: &Crossing) -> Result<f64, String> {
    let level = c.level;
    let mut seen = 0u32;
    for (xs, ys) in x.windows(2).zip(y.windows(2)) {
        let (x0, x1, y0, y1) = (xs[0], xs[1], ys[0], ys[1]);
        let rise = y0 < level && y1 >= level;
        let fall = y0 > level && y1 <= level;
        let hit = match c.edge {
            Edge::Rise => rise,
            Edge::Fall => fall,
            Edge::Cross => rise || fall,
        };
        if hit {
            seen += 1;
            if seen == c.n {
                // y1 != y0 here: the segment passes through the level.
                return Ok(x0 + (level - y0) / (y1 - y0) * (x1 - x0));
            }
        }
    }
    let what = match c.edge {
        Edge::Rise => "rising ",
        Edge::Fall => "falling ",
        Edge::Cross => "",
    };
    Err(format!(
        "{} has only {seen} {what}crossing(s) of {}; number {} was asked for",
        c.expr,
        circuito_core::format_value(level),
        c.n
    ))
}

/// The curve clipped to `[from, to]`, with interpolated end points.
pub(crate) fn window(
    x: &[f64],
    y: &[f64],
    from: Option<f64>,
    to: Option<f64>,
) -> Result<(Vec<f64>, Vec<f64>), String> {
    let lo = from.unwrap_or_else(|| x.first().copied().unwrap_or(0.0));
    let hi = to.unwrap_or_else(|| x.last().copied().unwrap_or(0.0));
    if hi <= lo {
        return Err("the window has no width".into());
    }
    let (Some(ylo), Some(yhi)) = (interpolate(x, y, lo), interpolate(x, y, hi)) else {
        return Err(format!(
            "the window {} to {} is outside the swept range {} to {}",
            circuito_core::format_value(lo),
            circuito_core::format_value(hi),
            circuito_core::format_value(x.first().copied().unwrap_or(0.0)),
            circuito_core::format_value(x.last().copied().unwrap_or(0.0)),
        ));
    };
    let mut wx = vec![lo];
    let mut wy = vec![ylo];
    for (&xi, &yi) in x.iter().zip(y) {
        if xi > lo && xi < hi {
            wx.push(xi);
            wy.push(yi);
        }
    }
    wx.push(hi);
    wy.push(yhi);
    Ok((wx, wy))
}

fn stat(
    func: Func,
    x: &[f64],
    y: &[f64],
    from: Option<f64>,
    to: Option<f64>,
) -> Result<f64, String> {
    let (wx, wy) = window(x, y, from, to)?;
    let width = wx.last().copied().unwrap_or(0.0) - wx.first().copied().unwrap_or(0.0);
    let (mut hi, mut lo) = (f64::NEG_INFINITY, f64::INFINITY);
    for &v in &wy {
        hi = hi.max(v);
        lo = lo.min(v);
    }
    let mut integral = 0.0;
    let mut square = 0.0;
    for (xs, ys) in wx.windows(2).zip(wy.windows(2)) {
        let dx = xs[1] - xs[0];
        integral += 0.5 * (ys[0] + ys[1]) * dx;
        // The exact integral of the square of the line from y0 to y1.
        square += (ys[0] * ys[0] + ys[0] * ys[1] + ys[1] * ys[1]) / 3.0 * dx;
    }
    let value = match func {
        Func::Max => hi,
        Func::Min => lo,
        Func::Pp => hi - lo,
        Func::Avg => integral / width,
        Func::Rms => (square / width).sqrt(),
        Func::Integ => integral,
    };
    if value.is_finite() {
        Ok(value)
    } else {
        Err("the result is not a finite number".into())
    }
}
