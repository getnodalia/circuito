// SPDX-License-Identifier: MIT OR Apache-2.0
//! Running a controller program in the simulated scan cycle. It touches no equipment.

use circuito_plc::{parse, parse_duration_us, parse_inputs, Plc, Value as Plain};
use serde_json::{json, Value};

use super::input::{add, entries, list, maybe_text, six, text, words};

/// The most scans of a run and the most lines of its answer.
const SCANS: i64 = 200_000;
const LINES: usize = 200;
/// The moments at which the values that never rest are given.
const SAMPLES: i64 = 40;

fn shown(v: Plain) -> Value {
    match v {
        Plain::Bool(b) => json!(b),
        Plain::Int(i) => json!(i),
        Plain::Real(r) => six(r),
        Plain::Time(us) => json!(format!("{} ms", us as f64 / 1000.0)),
    }
}

/// What the inputs become at one moment.
struct Moment {
    at: i64,
    set: Vec<(String, Plain)>,
}

fn duration(input: &Value, key: &str, usual: &str) -> Result<i64, String> {
    let text = maybe_text(input, key)?.unwrap_or(usual);
    parse_duration_us(text)
        .map_err(|e| format!("\"{key}\": {}", e.message))
        .and_then(|us| match us {
            1.. => Ok(us),
            _ => Err(format!("\"{key}\" must be above zero")),
        })
}

/// Runs the program and says when each of its values changed.
pub(super) fn run(input: &Value) -> Result<Value, String> {
    let program = parse(text(input, "program")?).map_err(|e| e.to_string())?;
    let mut plc = Plc::new(program).map_err(|e| e.to_string())?;
    let cycle = duration(input, "cycle", "10ms")?;
    let long = duration(input, "duration", "10s")?;
    let scans = long / cycle + 1;
    if scans > SCANS {
        return Err(format!(
            "that is {scans} scans and a run takes {SCANS}: a shorter \"duration\" or a longer \
             \"cycle\""
        ));
    }
    let mut moments = Vec::new();
    for step in list(input, "inputs")? {
        let at = match maybe_text(step, "at")? {
            None | Some("0") => 0,
            Some(t) => parse_duration_us(t).map_err(|e| format!("\"at\": {}", e.message))?,
        };
        let mut names = Vec::new();
        let mut cells = Vec::new();
        for (name, value) in entries(step, "set")? {
            names.push(name.as_str());
            cells.push(match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            });
        }
        let csv = format!("{}\n{}\n", names.join(","), cells.join(","));
        let set = if names.is_empty() {
            Vec::new()
        } else {
            parse_inputs(&csv, &plc)
                .map_err(|e| format!("\"inputs\": {}", e.message))?
                .into_iter()
                .next()
                .unwrap_or_default()
        };
        moments.push(Moment { at, set });
    }
    moments.sort_by_key(|m| m.at);

    let signals = plc.signals();
    let asked = words(input, "watch")?;
    if let Some(no) = asked
        .iter()
        .find(|w| !signals.iter().any(|s| s.eq_ignore_ascii_case(w)))
    {
        return Err(format!(
            "there is no value \"{no}\"; there are {}",
            signals.join(", ")
        ));
    }
    let watch = if asked.is_empty() { signals } else { asked };

    let mut last: Vec<Option<Plain>> = vec![None; watch.len()];
    let mut changes: Vec<Value> = Vec::new();
    let mut samples: Vec<Value> = Vec::new();
    let every = (scans / SAMPLES).max(1);
    let mut cut = false;
    let mut next = moments.into_iter().peekable();
    for k in 0..scans {
        let now = k.saturating_mul(cycle);
        while let Some(m) = next.next_if(|m| m.at <= now) {
            for (name, value) in m.set {
                plc.set_input(&name, value).map_err(|e| e.to_string())?;
            }
        }
        plc.scan(cycle)
            .map_err(|e| format!("at {} ms, {e}", now / 1000))?;
        let mut line = json!({});
        let mut any = false;
        for (name, old) in watch.iter().zip(&mut last) {
            let Some(value) = plc.get(name) else {
                continue;
            };
            // What moves all the time (a measure, the time of a timer) is said with the rest,
            // not on its own.
            let steady = matches!(value, Plain::Real(_) | Plain::Time(_));
            if *old != Some(value) && (!steady || old.is_none()) {
                add(&mut line, name, shown(value));
                *old = Some(value);
                any = true;
            } else if *old != Some(value) {
                add(&mut line, name, shown(value));
            }
        }
        if k % every == 0 {
            let mut row = json!({"ms": now as f64 / 1000.0});
            for name in &watch {
                if let Some(value @ Plain::Real(_)) = plc.get(name) {
                    add(&mut row, name, shown(value));
                }
            }
            if row.as_object().is_some_and(|r| r.len() > 1) {
                samples.push(row);
            }
        }
        if any {
            if changes.len() < LINES {
                add(&mut line, "ms", json!(now as f64 / 1000.0));
                changes.push(line);
            } else {
                cut = true;
            }
        }
    }
    let mut end = json!({});
    for name in &watch {
        if let Some(value) = plc.get(name) {
            add(&mut end, name, shown(value));
        }
    }
    let mut out = json!({
        "scans": scans, "cycle_ms": cycle as f64 / 1000.0, "changes": changes, "at_the_end": end,
    });
    if !samples.is_empty() {
        add(&mut out, "measures", json!(samples));
    }
    if cut {
        add(
            &mut out,
            "note",
            json!(format!(
                "only the first {LINES} changes: watch fewer values"
            )),
        );
    }
    Ok(out)
}
