// SPDX-License-Identifier: MIT OR Apache-2.0
//! Running a program over a table of input values, one row per scan.

use crate::exec::Plc;
use crate::lex::duration;
use crate::value::{Ty, Value};
use crate::Error;

/// A problem found while reading an input table or running it.
pub type TraceError = Error;

/// The most values a run records (scans times signals).
pub const MAX_CELLS: usize = 20_000_000;

/// The result of a run: the signal names and, per scan, the simulated time and the values.
#[derive(Debug, Clone)]
pub struct Run {
    pub columns: Vec<String>,
    pub rows: Vec<(i64, Vec<Value>)>,
}

/// A duration as `T#250ms`, `1.5s` or a bare number of milliseconds, in microseconds.
pub fn parse_duration_us(s: &str) -> Result<i64, Error> {
    match time_text(s, 0)? {
        Value::Time(us) => Ok(us),
        _ => Err(Error::new(0, "not a duration")),
    }
}

fn time_text(s: &str, line: usize) -> Result<Value, Error> {
    let t = s.trim();
    let body = t
        .strip_prefix("T#")
        .or_else(|| t.strip_prefix("t#"))
        .or_else(|| t.strip_prefix("TIME#"))
        .or_else(|| t.strip_prefix("time#"));
    if let Some(b) = body {
        let chars: Vec<char> = b.chars().collect();
        let (us, used) = duration(&chars, 0, line)?;
        if used != chars.len() {
            return Err(Error::new(line, format!("`{t}` is not a duration")));
        }
        return Ok(Value::Time(us));
    }
    if t.chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '-')
        && t.chars()
            .any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E')
    {
        let chars: Vec<char> = t.chars().collect();
        let (us, used) = duration(&chars, 0, line)?;
        if used == chars.len() {
            return Ok(Value::Time(us));
        }
    }
    // A bare number is milliseconds.
    let ms: f64 = t.parse().map_err(|_| {
        Error::new(
            line,
            format!("`{t}` is not a duration (use T#1s or a number of milliseconds)"),
        )
    })?;
    if !ms.is_finite() || ms.abs() > 9.0e15 {
        return Err(Error::new(line, format!("`{t}` is out of range")));
    }
    Ok(Value::Time((ms * 1000.0).round() as i64))
}

/// Read a CSV table of inputs: a header of VAR_INPUT names, then one row per scan. Returns, per
/// scan, the values to apply before it. Rows after the last scan are ignored and the last row
/// holds for any scan beyond it.
pub fn parse_inputs(text: &str, plc: &Plc) -> Result<Vec<Vec<(String, Value)>>, TraceError> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'));
    let Some((_, head)) = lines.next() else {
        return Err(Error::new(
            1,
            "the input table is empty; the first line lists the input names",
        ));
    };
    let names: Vec<String> = head.split(',').map(|s| s.trim().to_string()).collect();
    let mut types = Vec::new();
    for n in &names {
        types.push(plc.input_type(n).ok_or_else(|| {
            Error::new(
                1,
                format!("`{n}` in the header is not a VAR_INPUT of the program"),
            )
        })?);
    }
    let mut rows = Vec::new();
    for (i, l) in lines {
        let line = i + 1;
        let cells: Vec<&str> = l.split(',').map(str::trim).collect();
        if cells.len() != names.len() {
            return Err(Error::new(
                line,
                format!(
                    "{} values but the header has {} names",
                    cells.len(),
                    names.len()
                ),
            ));
        }
        let mut row = Vec::new();
        for ((name, ty), cell) in names.iter().zip(&types).zip(cells) {
            let v = match ty {
                Ty::Bool => match cell.to_ascii_lowercase().as_str() {
                    "1" | "true" => Value::Bool(true),
                    "0" | "false" => Value::Bool(false),
                    _ => {
                        return Err(Error::new(
                            line,
                            format!(
                                "`{cell}` is not a BOOL for `{name}` (use 0, 1, true or false)"
                            ),
                        ))
                    }
                },
                Ty::Real => Value::Real(cell.parse().map_err(|_| {
                    Error::new(line, format!("`{cell}` is not a number for `{name}`"))
                })?),
                Ty::Time => time_text(cell, line)?,
                _ => Value::Int(cell.parse().map_err(|_| {
                    Error::new(line, format!("`{cell}` is not an integer for `{name}`"))
                })?),
            };
            row.push((name.clone(), v));
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Run `scans` scans of `plc`, `cycle_us` apart, applying one input row before each scan.
pub fn run(
    plc: &mut Plc,
    cycle_us: i64,
    scans: u64,
    inputs: &[Vec<(String, Value)>],
) -> Result<Run, TraceError> {
    let columns = plc.signals();
    let cells = usize::try_from(scans)
        .unwrap_or(usize::MAX)
        .saturating_mul(columns.len().max(1));
    if cells > MAX_CELLS {
        return Err(Error::new(
            0,
            format!(
                "{scans} scans of {} signals is more than {MAX_CELLS} values; run fewer scans",
                columns.len()
            ),
        ));
    }
    let mut rows = Vec::new();
    for k in 0..scans {
        let idx = usize::try_from(k)
            .unwrap_or(usize::MAX)
            .min(inputs.len().saturating_sub(1));
        if let Some(row) = inputs.get(idx) {
            for (n, v) in row {
                plc.set_input(n, *v)?;
            }
        }
        plc.scan(cycle_us).map_err(|e| {
            Error::new(
                e.line,
                format!("scan {k} (t = {} ms): {}", plc.time_us() / 1000, e.message),
            )
        })?;
        let vals = columns
            .iter()
            .map(|c| plc.get(c).unwrap_or(Value::Bool(false)))
            .collect();
        rows.push((plc.time_us(), vals));
    }
    Ok(Run { columns, rows })
}
