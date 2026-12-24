// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reading what the simulator found: each signal measured, and its samples where asked.

use circuito_sim::{AnalysisResult, Kind, Signal, Unit};
use serde_json::{json, Value};

use super::input::{add, first, list, maybe_number, maybe_word, six, words};
use crate::workspace::{Open, RunState};

/// The signals measured when none is named.
const SIGNALS: usize = 40;
/// The most samples given of a signal.
const SAMPLES: usize = 200;

fn unit(u: Unit) -> &'static str {
    match u {
        Unit::Volt => "V",
        Unit::Ampere => "A",
        Unit::VoltPerRootHz => "V/√Hz",
        Unit::AmpPerRootHz => "A/√Hz",
        Unit::Ratio => "",
        Unit::Ohm => "Ω",
        Unit::RadPerSecond => "rad/s",
        Unit::Hertz => "Hz",
        Unit::VoltPerOhm => "V/Ω",
    }
}

/// The samples of a signal, or of the difference between two.
struct Wave {
    name: String,
    unit: &'static str,
    re: Vec<f64>,
    /// The imaginary parts, of a phasor.
    im: Option<Vec<f64>>,
}

impl Wave {
    fn of(s: &Signal, n: usize) -> Wave {
        let at: Vec<(f64, f64)> = (0..n)
            .map(|i| s.at(i).map_or((f64::NAN, 0.0), |c| (c.re, c.im)))
            .collect();
        let complex = matches!(s.values, circuito_sim::Values::Complex(_));
        Wave {
            name: s.name.clone(),
            unit: unit(s.unit),
            re: at.iter().map(|c| c.0).collect(),
            im: complex.then(|| at.iter().map(|c| c.1).collect()),
        }
    }

    fn less(mut self, other: &Wave, name: String) -> Wave {
        let take = |a: &mut [f64], b: &[f64]| a.iter_mut().zip(b).for_each(|(a, b)| *a -= b);
        take(&mut self.re, &other.re);
        if let (Some(a), Some(b)) = (&mut self.im, &other.im) {
            take(a, b);
        }
        self.name = name;
        self
    }

    fn at(&self, i: usize) -> (f64, f64) {
        let im = self.im.as_ref().and_then(|v| v.get(i)).copied();
        (
            self.re.get(i).copied().unwrap_or(f64::NAN),
            im.unwrap_or(0.0),
        )
    }

    fn size(&self, i: usize) -> f64 {
        let (re, im) = self.at(i);
        re.hypot(im)
    }
}

/// The signals a call names. `out` is the voltage of the net `out`, and `V(a,b)` a difference.
fn chosen(result: &AnalysisResult, names: &[String]) -> Result<Vec<Wave>, String> {
    let t = &result.table;
    let n = t.axis.len();
    let find = |name: &str| {
        let bare: String = name.chars().filter(|c| !c.is_whitespace()).collect();
        t.signals
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(&bare))
            .or_else(|| {
                let voltage = format!("V({bare})");
                t.signals
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&voltage))
            })
    };
    if names.is_empty() {
        let voltages = t.signals.iter().filter(|s| s.unit != Unit::Ampere);
        let currents = t.signals.iter().filter(|s| s.unit == Unit::Ampere);
        return Ok(voltages
            .chain(currents)
            .take(SIGNALS)
            .map(|s| Wave::of(s, n))
            .collect());
    }
    names
        .iter()
        .take(SIGNALS)
        .map(|name| {
            if let Some(s) = find(name) {
                return Ok(Wave::of(s, n));
            }
            let pair = name
                .trim()
                .strip_prefix(['V', 'v'])
                .and_then(|r| r.trim().strip_prefix('('))
                .and_then(|r| r.strip_suffix(')'))
                .and_then(|r| r.split_once(','));
            if let Some((a, b)) = pair {
                let node = |x: &str| {
                    let x = x.trim();
                    if circuito_script::is_ground(x) {
                        return Some(Wave {
                            name: String::new(),
                            unit: "V",
                            re: vec![0.0; n],
                            im: Some(vec![0.0; n]),
                        });
                    }
                    find(&format!("V({x})")).map(|s| Wave::of(s, n))
                };
                if let (Some(a), Some(b)) = (node(a), node(b)) {
                    return Ok(a.less(&b, name.trim().to_owned()));
                }
            }
            let there: Vec<&str> = t.signals.iter().map(|s| s.name.as_str()).collect();
            Err(format!(
                "there is no signal \"{name}\"; there are {}",
                super::input::head(&there.join(", "), 1500)
            ))
        })
        .collect()
}

/// The value of `v` between the samples of `axis` at `x`.
fn between(axis: &[f64], v: &dyn Fn(usize) -> f64, x: f64) -> Option<f64> {
    let rising = axis.last() >= axis.first();
    let after = axis
        .iter()
        .position(|a| if rising { *a >= x } else { *a <= x })?;
    let b = *axis.get(after)?;
    if after == 0 {
        return (b == x).then(|| v(0));
    }
    let a = *axis.get(after - 1)?;
    if a == b {
        return Some(v(after));
    }
    let f = (x - a) / (b - a);
    Some(v(after - 1) * (1.0 - f) + v(after) * f)
}

/// The samples from `from` to `to`.
fn window(axis: &[f64], from: Option<f64>, to: Option<f64>) -> Vec<usize> {
    let (lo, hi) = (
        from.unwrap_or(f64::NEG_INFINITY),
        to.unwrap_or(f64::INFINITY),
    );
    (0..axis.len())
        .filter(|i| axis.get(*i).is_some_and(|a| (lo..=hi).contains(a)))
        .collect()
}

/// `most` of the samples, evenly spread over their list, with both ends.
fn spread(all: &[usize], most: usize) -> Vec<usize> {
    if all.len() <= most {
        return all.to_vec();
    }
    (0..most)
        .filter_map(|k| all.get(k * (all.len() - 1) / (most - 1).max(1)).copied())
        .collect()
}

/// The measures of a real signal over the samples `at`.
fn measures(axis: &[f64], w: &Wave, at: &[usize], time: bool) -> Value {
    let value = |i: &usize| w.at(*i).0;
    let x = |i: &usize| axis.get(*i).copied().unwrap_or(f64::NAN);
    let (Some(start), Some(end)) = (at.first(), at.last()) else {
        return json!({"signal": w.name, "unit": w.unit, "samples": 0});
    };
    let least = at.iter().min_by(|a, b| value(a).total_cmp(&value(b)));
    let most = at.iter().max_by(|a, b| value(a).total_cmp(&value(b)));
    let (least, most) = (least.unwrap_or(start), most.unwrap_or(end));
    let mut out = json!({
        "signal": w.name, "unit": w.unit,
        "start": six(value(start)), "end": six(value(end)),
        "min": {"value": six(value(least)), "at": six(x(least))},
        "max": {"value": six(value(most)), "at": six(x(most))},
    });
    let long = x(end) - x(start);
    if !time || long <= 0.0 {
        return out;
    }
    // Trapezoids: the steps of a transient are not even.
    let (mut sum, mut squares) = (0.0, 0.0);
    for (a, b) in at.iter().zip(at.iter().skip(1)) {
        let (dt, p, q) = (x(b) - x(a), value(a), value(b));
        sum += dt * (p + q) / 2.0;
        squares += dt * (p * p + p * q + q * q) / 3.0;
    }
    let swing = value(most) - value(least);
    add(&mut out, "mean", six(sum / long));
    add(&mut out, "rms", six((squares / long).max(0.0).sqrt()));
    add(&mut out, "peak_to_peak", six(swing));
    if let Some(f) = frequency(axis, w, at, (value(most) + value(least)) / 2.0, swing) {
        add(&mut out, "frequency_hz", six(f));
    }
    out
}

/// The frequency of a signal that crosses its middle at even times, three times or more.
fn frequency(axis: &[f64], w: &Wave, at: &[usize], middle: f64, swing: f64) -> Option<f64> {
    if swing <= 1e-9 * middle.abs().max(1e-6) {
        return None;
    }
    // A crossing counts once the signal has been well under the middle, so noise on it does not.
    let low = middle - swing * 0.1;
    let mut under = false;
    let mut rises: Vec<f64> = Vec::new();
    for (a, b) in at.iter().zip(at.iter().skip(1)) {
        let (p, q) = (w.at(*a).0, w.at(*b).0);
        under |= p < low;
        if under && p < middle && q >= middle {
            let (s, t) = (axis.get(*a)?, axis.get(*b)?);
            rises.push(s + (t - s) * (middle - p) / (q - p));
            under = false;
        }
    }
    let periods: Vec<f64> = rises
        .iter()
        .zip(rises.iter().skip(1))
        .map(|(a, b)| b - a)
        .collect();
    let mean = periods.iter().sum::<f64>() / periods.len() as f64;
    let even = periods.iter().all(|p| (p - mean).abs() < 0.05 * mean);
    (periods.len() >= 2 && even && mean > 0.0).then_some(1.0 / mean)
}

/// The measures of a phasor over a frequency sweep.
fn response(axis: &[f64], w: &Wave, at: &[usize]) -> Value {
    let db = |i: usize| 20.0 * w.size(i).log10();
    let phase = |i: usize| {
        let (re, im) = w.at(i);
        im.atan2(re).to_degrees()
    };
    let x = |i: usize| axis.get(i).copied().unwrap_or(f64::NAN);
    let (Some(&start), Some(&end)) = (at.first(), at.last()) else {
        return json!({"signal": w.name, "samples": 0});
    };
    let top = at
        .iter()
        .copied()
        .max_by(|a, b| w.size(*a).total_cmp(&w.size(*b)))
        .unwrap_or(start);
    let point = |i: usize| json!({"hz": six(x(i)), "db": six(db(i)), "phase_deg": six(phase(i))});
    let mut out = json!({
        "signal": w.name, "unit": w.unit,
        "first": point(start), "last": point(end), "max": point(top),
    });
    let limit = db(top) - 20.0 * 2.0f64.sqrt().log10();
    // Where the response falls 3 dB under its largest value, on each side of it.
    let crossing = |a: usize, b: usize| {
        let (da, db_) = (db(a), db(b));
        let f = (limit - da) / (db_ - da);
        let (la, lb) = (x(a).ln(), x(b).ln());
        six((la + (lb - la) * f).exp())
    };
    let pairs = || at.iter().copied().zip(at.iter().copied().skip(1));
    if let Some((a, b)) = pairs().find(|(a, b)| *a >= top && db(*b) < limit) {
        add(&mut out, "minus_3db_above_hz", crossing(a, b));
    }
    if let Some((a, b)) = pairs().rfind(|(a, b)| *b <= top && db(*a) < limit) {
        add(&mut out, "minus_3db_below_hz", crossing(b, a));
    }
    out
}

/// One analysis as its signals, measured.
fn measured(result: &AnalysisResult, input: &Value) -> Result<Value, String> {
    let t = &result.table;
    let waves = chosen(result, &words(input, "signals")?)?;
    let total = t.signals.len();
    let mut out = json!({"analysis": result.info.analysis});
    if waves.len() == SIGNALS && total > SIGNALS {
        add(
            &mut out,
            "note",
            json!(format!(
                "{SIGNALS} of {total} signals: name the ones you need"
            )),
        );
    }
    if !result.info.warnings.is_empty() {
        add(
            &mut out,
            "warnings",
            first(result.info.warnings.clone(), 10),
        );
    }
    let sweep =
        matches!(result.kind, Kind::Ac | Kind::Noise | Kind::Dc | Kind::Tran) && t.axis.len() > 1;
    if !sweep {
        let one = |w: &Wave, i: usize| match &w.im {
            None => six(w.at(i).0),
            Some(_) => json!([six(w.at(i).0), six(w.at(i).1)]),
        };
        let values: Vec<Value> = waves
            .iter()
            .map(|w| {
                let v = if t.axis.len() <= 1 {
                    one(w, 0)
                } else {
                    json!((0..t.axis.len().min(SAMPLES))
                        .map(|i| one(w, i))
                        .collect::<Vec<_>>())
                };
                json!({"signal": w.name, "value": v, "unit": w.unit})
            })
            .collect();
        add(&mut out, "values", json!(values));
        return Ok(out);
    }
    let window = window(
        &t.axis,
        maybe_number(input, "from")?,
        maybe_number(input, "to")?,
    );
    if window.is_empty() {
        return Err(format!(
            "there are no samples from \"from\" to \"to\"; {} goes from {} to {}",
            t.axis_name,
            t.axis.first().copied().unwrap_or_default(),
            t.axis.last().copied().unwrap_or_default()
        ));
    }
    let phasors = result.kind == Kind::Ac;
    let all: Vec<Value> = waves
        .iter()
        .map(|w| {
            if phasors {
                response(&t.axis, w, &window)
            } else {
                measures(&t.axis, w, &window, result.kind == Kind::Tran)
            }
        })
        .collect();
    add(&mut out, "axis", json!(t.axis_name));
    add(&mut out, "signals", json!(all));
    let wanted = list(input, "at")?;
    if !wanted.is_empty() {
        add(&mut out, "at", readings(&t.axis, &waves, wanted, phasors)?);
    }
    let points = maybe_number(input, "points")?.unwrap_or(0.0);
    let points = points.clamp(0.0, SAMPLES as f64) as usize;
    if points >= 2 {
        let at = spread(&window, points);
        let column =
            |f: &dyn Fn(usize) -> f64| json!(at.iter().map(|i| six(f(*i))).collect::<Vec<_>>());
        let mut samples = json!({});
        add(
            &mut samples,
            &t.axis_name,
            column(&|i| t.axis.get(i).copied().unwrap_or(f64::NAN)),
        );
        for w in waves.iter().take(12) {
            if phasors {
                let db = column(&|i| 20.0 * w.size(i).log10());
                add(&mut samples, &format!("{} dB", w.name), db);
                let deg = column(&|i| w.at(i).1.atan2(w.at(i).0).to_degrees());
                add(&mut samples, &format!("{} deg", w.name), deg);
            } else {
                add(&mut samples, &w.name, column(&|i| w.at(i).0));
            }
        }
        add(&mut out, "samples", samples);
    }
    Ok(out)
}

/// The signals at the places of the axis a call asks for.
fn readings(
    axis: &[f64],
    waves: &[Wave],
    wanted: &[Value],
    phasors: bool,
) -> Result<Value, String> {
    let mut rows = Vec::new();
    for x in wanted.iter().take(SAMPLES) {
        let x = x
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or("\"at\" must be a list of numbers")?;
        let mut row = json!({"axis": six(x)});
        for w in waves {
            let value = if phasors {
                let re = between(axis, &|i| w.at(i).0, x);
                let im = between(axis, &|i| w.at(i).1, x);
                re.zip(im).map(|(re, im)| {
                    json!({"db": six(20.0 * re.hypot(im).log10()),
                           "phase_deg": six(im.atan2(re).to_degrees())})
                })
            } else {
                between(axis, &|i| w.at(i).0, x).map(six)
            };
            add(&mut row, &w.name, value.unwrap_or(Value::Null));
        }
        rows.push(row);
    }
    Ok(json!(rows))
}

/// The analyses a call means: all of them, one by its number or those of a kind.
pub(super) fn picked(doc: &Open, input: &Value) -> Result<Vec<usize>, String> {
    let cards: Vec<String> = doc
        .circuit
        .analyses()
        .iter()
        .map(ToString::to_string)
        .collect();
    if cards.is_empty() {
        return Err("the circuit asks for no analysis: add one, for example \
             edit_circuit {\"analyses\": [\"op\", \"tran 10u 5m\"]}"
            .to_owned());
    }
    let Some(which) = maybe_word(input, "analysis")? else {
        return Ok((0..cards.len()).collect());
    };
    let bare = |s: &str| s.trim().trim_start_matches('.').to_lowercase();
    let which = bare(&which);
    let picked: Vec<usize> = match which.parse::<usize>() {
        Ok(n) => (0..cards.len()).filter(|i| i + 1 == n).collect(),
        Err(_) => cards
            .iter()
            .enumerate()
            .filter(|(_, c)| !which.is_empty() && bare(c).starts_with(&which))
            .map(|(i, _)| i)
            .collect(),
    };
    if picked.is_empty() {
        return Err(format!(
            "there is no such analysis; there are {}",
            cards.join(", ")
        ));
    }
    Ok(picked)
}

/// The results of the open circuit.
pub(super) fn read(doc: &Open, input: &Value) -> Result<Value, String> {
    if doc.is_board() {
        return Err("a board is not simulated: show the circuit with show_document".to_owned());
    }
    if let Some(why) = &doc.circuit.blocked {
        return Err(format!("the circuit cannot be simulated: {why}"));
    }
    let picked = picked(doc, input)?;
    let mut all = Vec::new();
    let mut going = false;
    for i in &picked {
        let Some(state) = doc.runs.get(*i) else {
            continue;
        };
        let card = doc.circuit.analyses().get(*i).map(ToString::to_string);
        all.push(match state {
            RunState::Done { result, .. } => {
                let mut out = measured(result, input)?;
                add(&mut out, "number", json!(i + 1));
                out
            }
            RunState::Failed(why) => {
                json!({"number": i + 1, "analysis": card, "failed": why})
            }
            RunState::Cancelled => {
                json!({"number": i + 1, "analysis": card, "state": "stopped by the person"})
            }
            RunState::Idle | RunState::Queued(_) | RunState::Running(_) => {
                going = true;
                json!({"number": i + 1, "analysis": card, "state": "still running"})
            }
        });
    }
    let mut out = json!({"results": all});
    if going {
        add(
            &mut out,
            "next",
            json!("call simulation again to go on waiting"),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_is_measured_over_uneven_steps() {
        let axis: Vec<f64> = (0..=4000)
            .map(|i| (i as f64 / 4000.0).powf(1.2) * 5e-3)
            .collect();
        let w = Wave {
            name: "V(a)".into(),
            unit: "V",
            re: axis
                .iter()
                .map(|t| 1.0 + 2.0 * (2.0 * std::f64::consts::PI * 1e3 * t).sin())
                .collect(),
            im: None,
        };
        let all = window(&axis, None, None);
        let m = measures(&axis, &w, &all, true);
        let near = |key: &str, want: f64| {
            let got = m[key].as_f64().unwrap();
            assert!((got - want).abs() < 2e-3 * want.abs(), "{key}: {got}");
        };
        near("mean", 1.0);
        near("rms", 3f64.sqrt());
        near("frequency_hz", 1e3);
        near("peak_to_peak", 4.0);
        assert_eq!(spread(&all, 3), [0, 2000, 4000]);
    }

    #[test]
    fn a_low_pass_gives_its_corner() {
        let axis: Vec<f64> = (0..=60)
            .map(|i| 10f64.powf(1.0 + i as f64 / 12.0))
            .collect();
        let gain = |f: &f64| {
            let r = f / 1591.55;
            let d = 1.0 + r * r;
            (1.0 / d, -r / d)
        };
        let w = Wave {
            name: "V(out)".into(),
            unit: "V",
            re: axis.iter().map(|f| gain(f).0).collect(),
            im: Some(axis.iter().map(|f| gain(f).1).collect()),
        };
        let r = response(&axis, &w, &window(&axis, None, None));
        let corner = r["minus_3db_above_hz"].as_f64().unwrap();
        assert!((corner - 1591.55).abs() < 16.0, "{corner}");
        assert!(r.get("minus_3db_below_hz").is_none());
        let at = readings(&axis, &[w], &[json!(1591.55), json!(1e9)], true).unwrap();
        assert!((at[0]["V(out)"]["phase_deg"].as_f64().unwrap() + 45.0).abs() < 0.5);
        assert!(
            at[1]["V(out)"].is_null(),
            "outside the sweep there is nothing"
        );
    }
}
