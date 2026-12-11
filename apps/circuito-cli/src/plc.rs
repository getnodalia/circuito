// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `plc run` command: a Structured Text program in a simulated scan cycle.

use crate::args::Format;
use crate::{fail, load};
use circuito_plc::{parse, parse_duration_us, parse_inputs, run, Plc, Run, Value};
use std::io::{Read, Write};

pub(crate) struct Request<'a> {
    pub file: &'a str,
    pub cycle: Option<&'a str>,
    pub scans: Option<u64>,
    pub inputs: Option<&'a str>,
    pub format: Format,
    pub output: Option<&'a str>,
}

fn ms(us: i64) -> String {
    if us % 1000 == 0 {
        (us / 1000).to_string()
    } else {
        format!("{}", us as f64 / 1000.0)
    }
}

fn cell(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "1" } else { "0" }.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Real(r) => format!("{r}"),
        Value::Time(us) => ms(*us),
    }
}

fn render(r: &Run, format: Format, w: &mut dyn Write) -> std::io::Result<()> {
    match format {
        Format::Csv => {
            write!(w, "time_ms")?;
            for c in &r.columns {
                write!(w, ",{c}")?;
            }
            writeln!(w)?;
            for (t, vals) in &r.rows {
                write!(w, "{}", ms(*t))?;
                for v in vals {
                    write!(w, ",{}", cell(v))?;
                }
                writeln!(w)?;
            }
        }
        Format::Json => {
            let rows: Vec<serde_json::Value> = r
                .rows
                .iter()
                .map(|(t, vals)| {
                    let values: Vec<serde_json::Value> = vals
                        .iter()
                        .map(|v| match v {
                            Value::Bool(b) => serde_json::json!(b),
                            Value::Int(i) => serde_json::json!(i),
                            Value::Real(x) => serde_json::json!(x),
                            Value::Time(us) => serde_json::json!(*us as f64 / 1000.0),
                        })
                        .collect();
                    serde_json::json!({ "time_ms": *t as f64 / 1000.0, "values": values })
                })
                .collect();
            let doc = serde_json::json!({ "columns": r.columns, "time_unit": "ms", "rows": rows });
            writeln!(w, "{doc}")?;
        }
        Format::Table => {
            let mut heads = vec!["time_ms".to_string()];
            heads.extend(r.columns.iter().cloned());
            let body: Vec<Vec<String>> = r
                .rows
                .iter()
                .map(|(t, vals)| {
                    std::iter::once(ms(*t))
                        .chain(vals.iter().map(cell))
                        .collect()
                })
                .collect();
            let widths: Vec<usize> = (0..heads.len())
                .map(|i| {
                    body.iter()
                        .filter_map(|row| row.get(i))
                        .map(String::len)
                        .chain(heads.get(i).map(String::len))
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            let line = |cells: &[String], w: &mut dyn Write| -> std::io::Result<()> {
                for (i, c) in cells.iter().enumerate() {
                    write!(
                        w,
                        "{}{c:>width$}",
                        if i == 0 { "" } else { "  " },
                        width = widths.get(i).copied().unwrap_or(0)
                    )?;
                }
                writeln!(w)
            };
            line(&heads, w)?;
            for row in &body {
                line(row, w)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn cmd_run(
    req: &Request,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let text = match load::read_text(req.file, stdin) {
        Ok(t) => t,
        Err(e) => return fail(err, &e),
    };
    let mut plc = match parse(&text).and_then(Plc::new) {
        Ok(p) => p,
        Err(e) => return fail(err, &format!("{}: {e}", req.file)),
    };
    let cycle = match req.cycle {
        None => 10_000,
        Some(c) => match parse_duration_us(c) {
            Ok(us) if us > 0 => us,
            Ok(_) => return fail(err, "--cycle must be positive"),
            Err(e) => return fail(err, &format!("--cycle: {e}")),
        },
    };
    let rows = match req.inputs {
        None => Vec::new(),
        Some(path) => {
            let table = match std::fs::read_to_string(path) {
                Ok(t) => t,
                Err(e) => return fail(err, &format!("{path}: {e}")),
            };
            match parse_inputs(&table, &plc) {
                Ok(r) => r,
                Err(e) => return fail(err, &format!("{path}: {e}")),
            }
        }
    };
    let scans = match (req.scans, rows.len()) {
        (Some(n), _) => n,
        (None, 0) => {
            return fail(
                err,
                "give --scans <n> or --inputs <table.csv> (one row per scan)",
            )
        }
        (None, n) => n as u64,
    };
    let result = match run(&mut plc, cycle, scans, &rows) {
        Ok(r) => r,
        Err(e) => return fail(err, &format!("{}: {e}", req.file)),
    };
    let mut buf = Vec::new();
    if let Err(e) = render(&result, req.format, &mut buf) {
        return fail(err, &format!("could not format the result: {e}"));
    }
    match req.output {
        Some(p) => match std::fs::write(p, &buf) {
            Ok(()) => 0,
            Err(e) => fail(err, &format!("{p}: {e}")),
        },
        None => {
            let _ = out.write_all(&buf);
            0
        }
    }
}
