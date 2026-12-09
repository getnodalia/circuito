// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `circuito` command, as a library so the tests can run it in process.
//!
//! Exit codes: 0 success, 1 the input or the analysis failed (or the check found errors),
//! 2 the command line was wrong.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::unreachable
)]

pub mod args;
pub mod load;
pub mod output;
mod pcb;

use args::{Command, Format};
use circuito_core::value::format_value;
use circuito_erc::Severity;
use circuito_sim::{fourier, measure, simulate, simulate_steps, AnalysisResult, Control, Options};
use std::io::{self, Read, Write};

const USAGE: &str = "\
circuito: simulate circuits, check schematics and boards, export netlists and Gerber files

USAGE
  circuito sim <file> [--format table|csv|json] [-o <out>] [-a <n>]
  circuito erc <file.circuito|file.circ> [--json] [--deny-warnings]
  circuito netlist <file.circuito|file.circ> [-o <out>]
  circuito drc <board.circuito-pcb> [--profile <name>] [--json] [--deny-warnings]
  circuito gerber <board.circuito-pcb> --out <dir>
  circuito import-kicad <board.kicad_pcb> --out <board.circuito-pcb>
  circuito import-kicad <schematic.kicad_sch> --out <schematic.circuito>
  circuito import-kicad <footprint.kicad_mod> --out <board.circuito-pcb>
  circuito export-kicad <board.circuito-pcb> --out <board.kicad_pcb>
  circuito --help | --version

COMMANDS
  sim      Run the analysis cards (.op .dc .ac .tran .noise .tf) of a SPICE netlist or a .circuito
           schematic, then the .meas and .four cards on each result (exit 1 if one cannot be taken).
           --csv and --json are shorthands for --format. -a N runs only the N-th
           card (1-based). Without -o the results go to standard output.
  erc      Electrical rules check of a schematic. Exit 1 if it has errors (or warnings with
           --deny-warnings).
  netlist  Write the SPICE netlist extracted from a schematic. Exit 1 if some parts could not
           be extracted (they are listed on standard error; the rest is still written).
  drc      Design rules check of a board against a manufacturer profile (generic-2layer or
           generic-4layer; by default the one that fits the board's copper layers). Exit 1 if it
           has errors (or warnings with --deny-warnings).
  gerber   Write the manufacturing files of a board into <dir>: Gerber RS-274X/X2 for every
           layer, Excellon drills, pick-and-place and bill of materials CSV.

  import-kicad  Convert a KiCad board (.kicad_pcb, KiCad 7 and 8) into a .circuito-pcb board, or
           a KiCad schematic (.kicad_sch, KiCad 6 to 9) into a .circuito schematic, or a library
           footprint (.kicad_mod) into a board holding just that footprint; the kind is read
           from the file. A schematic's sub-sheets are read from the folder of the file.
           Whatever is not imported exactly is listed on standard error. The importers are
           experimental: they have not been checked against files made by KiCad itself.

  export-kicad  Write a .circuito-pcb board as a KiCad 8 .kicad_pcb file. What KiCad cannot hold
           (bottom-side footprints, net classes, filled zones with holes) is listed on standard
           error. The writer follows KiCad's published file format and has not been checked by
           opening its output in KiCad.

A file name of - reads standard input. Exit codes: 0 ok, 1 failed, 2 bad command line.
";

pub(crate) fn fail(err: &mut dyn Write, msg: &str) -> i32 {
    let _ = writeln!(err, "circuito: {msg}");
    1
}

/// Run the command line `args` (without the program name). Returns the exit code.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    run_with_stdin(args, &mut io::stdin().lock(), out, err)
}

/// [`run`] with an explicit standard input.
pub fn run_with_stdin(
    args: &[String],
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let cmd = match args::parse(args) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "circuito: {}", e.0);
            return 2;
        }
    };
    match cmd {
        Command::Help => {
            let _ = out.write_all(USAGE.as_bytes());
            0
        }
        Command::Version => {
            let _ = writeln!(out, "circuito {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Command::Sim {
            file,
            format,
            output,
            analysis,
        } => cmd_sim(&file, format, output.as_deref(), analysis, stdin, out, err),
        Command::Erc {
            file,
            json,
            deny_warnings,
        } => cmd_erc(&file, json, deny_warnings, stdin, out, err),
        Command::Netlist { file, output } => cmd_netlist(&file, output.as_deref(), stdin, out, err),
        Command::Drc {
            file,
            profile,
            json,
            deny_warnings,
        } => pcb::cmd_drc(
            &file,
            profile.as_deref(),
            json,
            deny_warnings,
            stdin,
            out,
            err,
        ),
        Command::Gerber { file, out_dir } => pcb::cmd_gerber(&file, &out_dir, stdin, out, err),
        Command::ImportKicad { file, output } => {
            pcb::cmd_import_kicad(&file, &output, stdin, out, err)
        }
        Command::ExportKicad { file, output } => {
            pcb::cmd_export_kicad(&file, &output, stdin, out, err)
        }
    }
}

/// Run `f` on the output file (written atomically through a temporary sibling) or on `out`.
fn with_output(
    path: Option<&str>,
    out: &mut dyn Write,
    f: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
) -> Result<(), String> {
    match path {
        None => f(out).map_err(|e| format!("cannot write the output: {e}")),
        Some(p) => {
            let tmp = format!("{p}.tmp-circuito");
            let result = (|| {
                let file = std::fs::File::create(&tmp)?;
                let mut w = io::BufWriter::new(file);
                f(&mut w)?;
                w.flush()?;
                drop(w);
                std::fs::rename(&tmp, p)
            })();
            if let Err(e) = result {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("cannot write {p}: {e}"));
            }
            Ok(())
        }
    }
}

fn cmd_sim(
    file: &str,
    format: Format,
    output: Option<&str>,
    which: Option<usize>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let loaded = match load::load_netlist(file, stdin) {
        Ok(l) => l,
        Err(e) => return fail(err, &e),
    };
    for w in &loaded.warnings {
        let _ = writeln!(err, "circuito: warning: {w}");
    }
    let netlist = &loaded.netlist;
    let total = netlist.analyses.len();
    if total == 0 {
        return fail(
            err,
            &format!("{file} has no analysis card; add .op, .dc, .ac or .tran"),
        );
    }
    let selected: Vec<_> = match which {
        None => netlist.analyses.iter().collect(),
        Some(n) => match n.checked_sub(1).and_then(|i| netlist.analyses.get(i)) {
            Some(a) => vec![a],
            None => {
                return fail(
                    err,
                    &format!("--analysis {n}: the file has {total} analysis card(s)"),
                )
            }
        },
    };
    let opts = match Options::from_netlist(netlist) {
        Ok(o) => o,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let control = Control::new();
    // Each result with the `.step` value it ran at, when the file has a `.step`.
    let mut results: Vec<(Option<(String, f64)>, AnalysisResult)> = Vec::new();
    let mut failed = false;
    for a in selected {
        if netlist.step.is_some() {
            match simulate_steps(netlist, a, &control) {
                Ok(runs) => {
                    for run in runs {
                        match run.result {
                            Ok(r) => results.push((Some((run.target.clone(), run.value)), r)),
                            Err(e) => {
                                failed = true;
                                let _ = writeln!(
                                    err,
                                    "circuito: {a} [{} = {}]: {e}",
                                    run.target,
                                    format_value(run.value)
                                );
                            }
                        }
                    }
                }
                Err(e) => {
                    failed = true;
                    let _ = writeln!(err, "circuito: {a}: {e}");
                }
            }
            continue;
        }
        match simulate(netlist, a, &opts, &control) {
            Ok(r) => results.push((None, r)),
            Err(e) => {
                failed = true;
                let _ = writeln!(err, "circuito: {a}: {e}");
            }
        }
    }
    if failed && results.is_empty() {
        return 1;
    }
    // The `.meas` cards, evaluated on each result; one that cannot be taken fails the run.
    let measured: Vec<Vec<circuito_sim::MeasureOutcome>> =
        results.iter().map(|(_, r)| measure(netlist, r)).collect();
    for (m, (step, r)) in measured.iter().zip(&results) {
        for o in m {
            if let Err(e) = &o.value {
                failed = true;
                let at = step.as_ref().map_or(String::new(), |(t, v)| {
                    format!(" [{t} = {}]", format_value(*v))
                });
                let _ = writeln!(
                    err,
                    "circuito: {}{at}: .meas {}: {e}",
                    r.info.analysis, o.name
                );
            }
        }
    }
    let analysed: Vec<Vec<circuito_sim::FourierOutcome>> =
        results.iter().map(|(_, r)| fourier(netlist, r)).collect();
    for (m, (step, r)) in analysed.iter().zip(&results) {
        for o in m {
            if let Err(e) = &o.series {
                failed = true;
                let at = step.as_ref().map_or(String::new(), |(t, v)| {
                    format!(" [{t} = {}]", format_value(*v))
                });
                let _ = writeln!(
                    err,
                    "circuito: {}{at}: .four {}: {e}",
                    r.info.analysis, o.signal
                );
            }
        }
    }
    let written = with_output(output, out, &mut |w| match format {
        Format::Table => {
            for (i, (step, r)) in results.iter().enumerate() {
                if i > 0 {
                    writeln!(w)?;
                }
                output::step_line(w, "*", step.as_ref())?;
                output::table(w, r)?;
                if let Some(m) = measured.get(i) {
                    output::measures(w, "*", m)?;
                }
                if let Some(m) = analysed.get(i) {
                    output::fourier(w, "*", m)?;
                }
            }
            Ok(())
        }
        Format::Csv => {
            for (i, (step, r)) in results.iter().enumerate() {
                if i > 0 {
                    writeln!(w)?;
                }
                output::step_line(w, "#", step.as_ref())?;
                output::csv(w, r)?;
                if let Some(m) = measured.get(i) {
                    output::measures(w, "#", m)?;
                }
                if let Some(m) = analysed.get(i) {
                    output::fourier(w, "#", m)?;
                }
            }
            Ok(())
        }
        Format::Json => {
            let doc = serde_json::json!({
                "title": netlist.title,
                "results": results
                    .iter()
                    .zip(measured.iter().zip(&analysed))
                    .map(|((step, r), (m, four))| {
                        let mut v = output::result_json(r, step.as_ref());
                        if let Some(o) = v.as_object_mut() {
                            o.insert("measures".into(), output::measures_json(m));
                            o.insert("fourier".into(), output::fourier_json(four));
                        }
                        v
                    })
                    .collect::<Vec<_>>(),
            });
            let text = serde_json::to_string_pretty(&doc).map_err(io::Error::other)?;
            writeln!(w, "{text}")
        }
    });
    if let Err(e) = written {
        return fail(err, &e);
    }
    i32::from(failed)
}

fn cmd_erc(
    file: &str,
    json: bool,
    deny_warnings: bool,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let text = match load::read_text(file, stdin) {
        Ok(t) => t,
        Err(e) => return fail(err, &e),
    };
    let schematic = match load::schematic_from_text(file, &text) {
        Ok(s) => s,
        Err(e) => return fail(err, &e),
    };
    let report = circuito_erc::check(&schematic);
    let (errors, warnings) = (
        report.count(Severity::Error),
        report.count(Severity::Warning),
    );
    let printed = if json {
        writeln!(out, "{}", report.to_json())
    } else {
        print_report(out, file, &report, errors, warnings)
    };
    if let Err(e) = printed {
        return fail(err, &format!("cannot write the report: {e}"));
    }
    i32::from(errors > 0 || (deny_warnings && warnings > 0))
}

fn print_report(
    out: &mut dyn Write,
    file: &str,
    report: &circuito_erc::ErcReport,
    errors: usize,
    warnings: usize,
) -> io::Result<()> {
    for v in &report.violations {
        let sev = match v.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        };
        let place = match (&v.sheet_name, v.position) {
            (Some(s), Some(p)) => format!(" [{s} at {},{}]", p.x, p.y),
            (Some(s), None) => format!(" [{s}]"),
            _ => String::new(),
        };
        writeln!(out, "{file}: {sev}[{}]{place}: {}", v.code, v.message)?;
    }
    writeln!(
        out,
        "{file}: {errors} error(s), {warnings} warning(s), {} note(s)",
        report.count(Severity::Info)
    )
}

fn cmd_netlist(
    file: &str,
    output: Option<&str>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let text = match load::read_text(file, stdin) {
        Ok(t) => t,
        Err(e) => return fail(err, &e),
    };
    let (extraction, _) = match load::extract_text(file, &text) {
        Ok(x) => x,
        Err(e) => return fail(err, &e),
    };
    let spice = match circuito_spice::write(&extraction.netlist) {
        Ok(s) => s,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    if let Err(e) = with_output(output, out, &mut |w| w.write_all(spice.as_bytes())) {
        return fail(err, &e);
    }
    if extraction.issues.is_empty() {
        0
    } else {
        let _ = writeln!(
            err,
            "circuito: {}",
            load::format_issues(file, &extraction.issues)
        );
        1
    }
}
