// SPDX-License-Identifier: MIT OR Apache-2.0
//! Printing analysis results as aligned tables, CSV or JSON.

use circuito_sim::{AnalysisResult, FourierOutcome, MeasureOutcome, Signal, Values};
use serde_json::{json, Value};
use std::io::{self, Write};

fn num(v: f64) -> String {
    // `-0.0` prints as "-0.0e0", which only confuses a reader; zero has no sign here.
    let v = if v == 0.0 { 0.0 } else { v };
    format!("{v:.9e}")
}

/// One printable column: a header and its values.
struct Column {
    header: String,
    cells: Vec<String>,
}

fn real_cells(vals: &[f64]) -> Vec<String> {
    vals.iter().map(|v| num(*v)).collect()
}

fn columns(r: &AnalysisResult) -> Vec<Column> {
    let t = &r.table;
    let mut cols = vec![Column {
        header: t.axis_name.clone(),
        cells: real_cells(&t.axis),
    }];
    for s in &t.signals {
        match &s.values {
            Values::Real(v) => cols.push(Column {
                header: s.name.clone(),
                cells: real_cells(v),
            }),
            Values::Complex(_) => {
                let n = s.len();
                let get = |f: fn(&Signal, usize) -> Option<f64>| {
                    (0..n)
                        .map(|i| f(s, i).map_or_else(|| "nan".to_string(), num))
                        .collect::<Vec<_>>()
                };
                cols.push(Column {
                    header: format!("mag({})", s.name),
                    cells: get(Signal::magnitude),
                });
                cols.push(Column {
                    header: format!("db({})", s.name),
                    cells: get(Signal::db),
                });
                cols.push(Column {
                    header: format!("phase_deg({})", s.name),
                    cells: get(Signal::phase_deg),
                });
            }
        }
    }
    cols
}

fn heading(r: &AnalysisResult) -> String {
    let i = &r.info;
    let mut s = format!("{}  [{}; dc: {}", i.analysis, i.engine, i.dc_method);
    if let Some(m) = &i.integration {
        s.push_str(&format!("; {m}"));
    }
    s.push(']');
    s
}

/// Print `r` as an aligned table. `.op` is printed one signal per line.
pub fn table(w: &mut dyn Write, r: &AnalysisResult) -> io::Result<()> {
    writeln!(w, "* {}", heading(r))?;
    for warn in &r.info.warnings {
        writeln!(w, "* warning: {warn}")?;
    }
    let cols = columns(r);
    let rows = cols.first().map_or(0, |c| c.cells.len());
    if matches!(r.table.axis_name.as_str(), "op" | "tf" | "sens") {
        let width = r
            .table
            .signals
            .iter()
            .map(|s| s.name.len())
            .max()
            .unwrap_or(0);
        for c in cols.iter().skip(1) {
            let unit = r
                .table
                .signals
                .iter()
                .find(|s| s.name == c.header)
                .map_or("", |s| match s.unit {
                    circuito_sim::Unit::Volt => " V",
                    circuito_sim::Unit::Ampere => " A",
                    circuito_sim::Unit::VoltPerRootHz => " V/√Hz",
                    circuito_sim::Unit::AmpPerRootHz => " A/√Hz",
                    circuito_sim::Unit::Ratio => "",
                    circuito_sim::Unit::Ohm => " Ω",
                    circuito_sim::Unit::RadPerSecond => " rad/s",
                    circuito_sim::Unit::Hertz => " Hz",
                    circuito_sim::Unit::VoltPerOhm => " V/Ω",
                });
            writeln!(
                w,
                "{:<width$}  {}{unit}",
                c.header,
                c.cells.first().map_or("", String::as_str)
            )?;
        }
        return Ok(());
    }
    let widths: Vec<usize> = cols
        .iter()
        .map(|c| {
            c.cells
                .iter()
                .map(String::len)
                .chain([c.header.len()])
                .max()
                .unwrap_or(0)
        })
        .collect();
    let line = |w: &mut dyn Write, f: &dyn Fn(usize) -> String| -> io::Result<()> {
        let parts: Vec<String> = cols
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(k, (_, wd))| format!("{:<wd$}", f(k)))
            .collect();
        writeln!(w, "{}", parts.join("  ").trim_end())
    };
    line(w, &|k| {
        cols.get(k).map_or(String::new(), |c| c.header.clone())
    })?;
    for row in 0..rows {
        line(w, &|k| {
            cols.get(k)
                .and_then(|c| c.cells.get(row))
                .cloned()
                .unwrap_or_default()
        })?;
    }
    Ok(())
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Print `r` as CSV, with a leading `# ...` comment naming the analysis.
pub fn csv(w: &mut dyn Write, r: &AnalysisResult) -> io::Result<()> {
    writeln!(w, "# {}", heading(r))?;
    for warn in &r.info.warnings {
        writeln!(w, "# warning: {warn}")?;
    }
    let cols = columns(r);
    let rows = cols.first().map_or(0, |c| c.cells.len());
    let head: Vec<String> = cols.iter().map(|c| csv_field(&c.header)).collect();
    writeln!(w, "{}", head.join(","))?;
    for row in 0..rows {
        let cells: Vec<&str> = cols
            .iter()
            .map(|c| c.cells.get(row).map_or("", String::as_str))
            .collect();
        writeln!(w, "{}", cells.join(","))?;
    }
    Ok(())
}

fn f(v: f64) -> Value {
    // Results are finite by construction (the simulator errors on a non-finite number); the
    // fallback keeps the output valid JSON regardless.
    serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
}

fn signal_json(s: &Signal) -> Value {
    let unit = match s.unit {
        circuito_sim::Unit::Volt => "V",
        circuito_sim::Unit::Ampere => "A",
        circuito_sim::Unit::VoltPerRootHz => "V/sqrt(Hz)",
        circuito_sim::Unit::AmpPerRootHz => "A/sqrt(Hz)",
        circuito_sim::Unit::Ratio => "",
        circuito_sim::Unit::Ohm => "ohm",
        circuito_sim::Unit::RadPerSecond => "rad/s",
        circuito_sim::Unit::Hertz => "Hz",
        circuito_sim::Unit::VoltPerOhm => "V/ohm",
    };
    match &s.values {
        Values::Real(v) => json!({
            "name": s.name, "unit": unit,
            "values": v.iter().map(|x| f(*x)).collect::<Vec<_>>(),
        }),
        Values::Complex(_) => {
            let n = s.len();
            let col = |g: fn(&Signal, usize) -> Option<f64>| -> Vec<Value> {
                (0..n).map(|i| g(s, i).map_or(Value::Null, f)).collect()
            };
            json!({
                "name": s.name, "unit": unit,
                "magnitude": col(Signal::magnitude),
                "db": col(Signal::db),
                "phase_deg": col(Signal::phase_deg),
            })
        }
    }
}

/// The JSON value for one analysis result.
#[must_use]
pub fn result_json(r: &AnalysisResult, step: Option<&(String, f64)>) -> Value {
    let i = &r.info;
    let mut v = json!({
        "analysis": i.analysis,
        "axis": { "name": r.table.axis_name, "values": r.table.axis.iter().map(|x| f(*x)).collect::<Vec<_>>() },
        "signals": r.table.signals.iter().map(signal_json).collect::<Vec<_>>(),
        "info": {
            "engine": i.engine,
            "dc_method": i.dc_method,
            "integration": i.integration,
            "reltol": f(i.reltol), "abstol": f(i.abstol), "vntol": f(i.vntol),
            "gmin": f(i.gmin), "temp": f(i.temp),
            "newton_iterations": i.newton_iterations,
            "factorizations": i.factorizations,
            "accepted_steps": i.accepted_steps,
            "rejected_steps": i.rejected_steps,
            "warnings": i.warnings,
        },
    });
    if let (Some((target, value)), Some(o)) = (step, v.as_object_mut()) {
        o.insert(
            "step".into(),
            json!({ "target": target, "value": f(*value) }),
        );
    }
    v
}

fn measure_value(v: f64) -> String {
    num(v)
}

/// Print the `.meas` outcomes after a table or a CSV block; `comment` is `*` or `#`.
pub fn measures(w: &mut dyn Write, comment: &str, list: &[MeasureOutcome]) -> io::Result<()> {
    for m in list {
        match &m.value {
            Ok(v) => writeln!(w, "{comment} meas {} = {}", m.name, measure_value(*v))?,
            Err(e) => writeln!(w, "{comment} meas {} FAILED: {e}", m.name)?,
        }
    }
    Ok(())
}

/// Print the `.four` components after a table or a CSV block; `comment` is `*` or `#`.
pub fn fourier(w: &mut dyn Write, comment: &str, list: &[FourierOutcome]) -> io::Result<()> {
    for o in list {
        match &o.series {
            Err(e) => writeln!(w, "{comment} four {} FAILED: {e}", o.signal)?,
            Ok(s) => {
                writeln!(
                    w,
                    "{comment} four {}: fundamental {} Hz, dc {}, thd {} %",
                    s.signal,
                    num(s.fundamental),
                    num(s.dc),
                    num(s.thd_percent)
                )?;
                for warn in &s.warnings {
                    writeln!(w, "{comment} four {}: warning: {warn}", s.signal)?;
                }
                writeln!(
                    w,
                    "{comment}   n  frequency  magnitude  phase_deg  norm_magnitude  norm_phase_deg"
                )?;
                for h in &s.harmonics {
                    writeln!(
                        w,
                        "{comment}   {}  {}  {}  {}  {}  {}",
                        h.n,
                        num(h.frequency),
                        num(h.magnitude),
                        num(h.phase_deg),
                        num(h.normalized_magnitude),
                        num(h.normalized_phase_deg)
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// The JSON for the `.four` outcomes of one result.
#[must_use]
pub fn fourier_json(list: &[FourierOutcome]) -> Value {
    Value::Array(
        list.iter()
            .map(|o| match &o.series {
                Err(e) => json!({ "signal": o.signal, "card": o.card, "error": e }),
                Ok(s) => json!({
                    "signal": s.signal,
                    "card": o.card,
                    "fundamental": f(s.fundamental),
                    "dc": f(s.dc),
                    "thd_percent": f(s.thd_percent),
                    "warnings": s.warnings,
                    "harmonics": s.harmonics.iter().map(|h| json!({
                        "n": h.n,
                        "frequency": f(h.frequency),
                        "magnitude": f(h.magnitude),
                        "phase_deg": f(h.phase_deg),
                        "normalized_magnitude": f(h.normalized_magnitude),
                        "normalized_phase_deg": f(h.normalized_phase_deg),
                    })).collect::<Vec<_>>(),
                }),
            })
            .collect(),
    )
}

/// The JSON for the `.meas` outcomes of one result.
#[must_use]
pub fn measures_json(list: &[MeasureOutcome]) -> Value {
    Value::Array(
        list.iter()
            .map(|m| match &m.value {
                Ok(v) => json!({ "name": m.name, "card": m.card, "value": f(*v) }),
                Err(e) => json!({ "name": m.name, "card": m.card, "value": null, "error": e }),
            })
            .collect(),
    )
}

/// The line that says which `.step` value the table after it was run at (nothing without one).
pub fn step_line(w: &mut dyn Write, comment: &str, step: Option<&(String, f64)>) -> io::Result<()> {
    match step {
        Some((target, value)) => writeln!(
            w,
            "{comment} step {target} = {}",
            circuito_core::value::format_value(*value)
        ),
        None => Ok(()),
    }
}

/// The statistics of one analysis card over the runs of a Monte Carlo or corner `.step`.
pub struct StatGroup {
    /// The analysis card, as written back.
    pub analysis: String,
    /// How many runs gave a result.
    pub runs: usize,
    /// How many runs the `.step` asked for.
    pub asked: usize,
    /// One entry per signal and per `.meas`.
    pub stats: Vec<circuito_sim::Statistics>,
}

/// Print the statistics blocks after the runs; `comment` is `*` or `#`.
pub fn statistics(w: &mut dyn Write, comment: &str, groups: &[StatGroup]) -> io::Result<()> {
    for g in groups {
        writeln!(
            w,
            "{comment} statistics of {} over {} of {} runs",
            g.analysis, g.runs, g.asked
        )?;
        for s in &g.stats {
            write!(
                w,
                "{comment} stat {}: n {}, mean {}, sigma {}, min {}, max {}",
                s.name,
                s.count,
                num(s.mean),
                num(s.std_dev),
                num(s.min),
                num(s.max)
            )?;
            if s.failed > 0 {
                write!(w, ", failed {}", s.failed)?;
            }
            writeln!(w)?;
        }
    }
    Ok(())
}

/// The statistics as JSON.
pub fn statistics_json(groups: &[StatGroup]) -> Value {
    Value::Array(
        groups
            .iter()
            .map(|g| {
                json!({
                    "analysis": g.analysis,
                    "runs": g.runs,
                    "asked": g.asked,
                    "quantities": g.stats.iter().map(|s| json!({
                        "name": s.name,
                        "count": s.count,
                        "failed": s.failed,
                        "mean": f(s.mean),
                        "std_dev": f(s.std_dev),
                        "min": f(s.min),
                        "max": f(s.max),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}
