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
mod plc;

use args::{Command, Format};
use circuito_core::value::format_value;
use circuito_erc::Severity;
use circuito_sim::{fourier, measure, simulate, simulate_steps, AnalysisResult, Control, Options};
use std::io::{self, Read, Write};

const USAGE: &str = "\
circuito: simulate circuits, check schematics and boards, export netlists and Gerber files

USAGE
  circuito sim <file> [--format table|csv|json] [-o <out>] [-a <n>] [--summary] [--variant <name>]
  circuito plc run <program.st> [--cycle <10ms>] [--scans <n>] [--inputs <table.csv>] [--format table|csv|json] [-o <out>]
  circuito erc <file.circuito|file.circ> [--json] [--deny-warnings] [--variant <name>]
  circuito netlist <file.circuito|file.circ> [-o <out>] [--variant <name>]
  circuito drc <board.circuito-pcb> [--profile <name>] [--json] [--deny-warnings]
  circuito fill <board.circuito-pcb> --out <board.circuito-pcb> [--profile <name>] [--keep-islands]
  circuito fix <board.circuito-pcb> --out <board.circuito-pcb> [--code <rule.code>] [--relax]
  circuito route <board.circuito-pcb> --out <board.circuito-pcb> --from <x,y> --to <x,y> [--net <name>] [--layer <name>] [--width <mm>] [--any-angle] [--shove] [--profile <name>]
  circuito gerber <board.circuito-pcb> --out <dir> [--schematic <file> [--variant <name>]]
  circuito bom <board.circuito-pcb> [-o <out>] [--schematic <file> [--variant <name>]]
  circuito import-kicad <board.kicad_pcb> --out <board.circuito-pcb>
  circuito import-kicad <schematic.kicad_sch> --out <schematic.circuito>
  circuito import-kicad <footprint.kicad_mod> --out <board.circuito-pcb>
  circuito export-kicad <board.circuito-pcb> --out <board.kicad_pcb>
  circuito --help | --version

COMMANDS
  sim      Run the analysis cards (.op .dc .ac .tran .noise .tf) of a SPICE netlist or a .circuito
           schematic, then the .meas and .four cards on each result (exit 1 if one cannot be taken).
           --csv and --json are shorthands for --format. -a N runs only the N-th
           card (1-based). Without -o the results go to standard output. A `.step param run`
           (Monte Carlo or corner runs) also prints the mean, standard deviation and extremes
           of every result over the runs; --summary prints only those.
  plc run  Run an IEC 61131-3 Structured Text program in a simulated scan cycle (default 10 ms
           per scan) and print every variable after each scan. --inputs takes a CSV whose header
           names VAR_INPUTs and whose rows give their values per scan (the last row holds on);
           without it the inputs stay at their initial values and --scans is required. Time is
           simulated, so a run is exactly reproducible. Nothing is connected to real hardware.
  erc      Electrical rules check of a schematic. Exit 1 if it has errors (or warnings with
           --deny-warnings).
  netlist  Write the SPICE netlist extracted from a schematic. Exit 1 if some parts could not
           be extracted (they are listed on standard error; the rest is still written).
  drc      Design rules check of a board against a manufacturer profile (generic-2layer or
           generic-4layer; by default the one that fits the board's copper layers). Exit 1 if it
           has errors (or warnings with --deny-warnings).
  route    Lay the shortest track between two points (in mm) that keeps the clearances of the
           profile from the copper of other nets and from the board edge, at 0, 45 and 90 degrees
           unless --any-angle is given, and write the board. With --shove, when no way is
           found, straight tracks of other nets in the way are laid again around the new one
           (the board's rules check decides; nothing else moves) and listed.
  fill     Fill the copper zones of a board (clearances, board edge, thermal relief, minimum width,
           islands) with the rules of a manufacturer profile and write the board with the fills.
           Zones that touch no copper of their net are dropped as islands unless --keep-islands.
  fix      Make the suggested fixes for the findings of the design rules check, one at a time, and
           write the board: widen a narrow track, grow a small via, delete a stub, lay a track
           again round the copper in its way. A fix that would leave more findings is skipped.
           --code limits it to one rule (for example track.width); --relax then also lowers the
           board's own rule to what it measures for the findings nothing else clears, and says so.
  gerber   Write the manufacturing files of a board into <dir>: Gerber RS-274X/X2 for every
           layer, Excellon drills, pick-and-place and bill of materials CSV. With --schematic
           the parts that file marks as not populated (by `dnp` or by --variant) are left out
           of the bill, the positions and the solder paste; copper and drills do not change.
           Parts the board itself marks as not populated are left out too, unless the
           variant fits them.
  bom      Print the bill of materials of a board (the same CSV), for a build when --schematic
           and --variant are given.

  Variants   A schematic can hold design variants: named builds that leave parts off, change
           values or models, and share everything else. --variant <name> on sim, erc and netlist
           works on that build of the schematic. A change that names a part the schematic does
           not have is reported as a warning.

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
            summary,
            include_root,
            variant,
        } => {
            let request = SimRequest {
                file: &file,
                format,
                output: output.as_deref(),
                which: analysis,
                summary,
                include_root: include_root.as_deref(),
                variant: variant.as_deref(),
            };
            cmd_sim(&request, stdin, out, err)
        }
        Command::Erc {
            file,
            json,
            deny_warnings,
            variant,
        } => cmd_erc(
            &file,
            json,
            deny_warnings,
            variant.as_deref(),
            stdin,
            out,
            err,
        ),
        Command::Netlist {
            file,
            output,
            variant,
        } => cmd_netlist(
            &file,
            output.as_deref(),
            variant.as_deref(),
            stdin,
            out,
            err,
        ),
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
        Command::PlcRun {
            file,
            cycle,
            scans,
            inputs,
            format,
            output,
        } => plc::cmd_run(
            &plc::Request {
                file: &file,
                cycle: cycle.as_deref(),
                scans,
                inputs: inputs.as_deref(),
                format,
                output: output.as_deref(),
            },
            stdin,
            out,
            err,
        ),
        Command::Fill {
            file,
            output,
            profile,
            keep_islands,
        } => pcb::cmd_fill(
            &file,
            &output,
            profile.as_deref(),
            keep_islands,
            stdin,
            out,
            err,
        ),
        Command::Fix {
            file,
            output,
            code,
            relax,
        } => pcb::cmd_fix(&file, &output, code.as_deref(), relax, stdin, out, err),
        Command::Route {
            file,
            output,
            net,
            layer,
            from,
            to,
            width,
            profile,
            any_angle,
            shove,
        } => pcb::cmd_route(
            &pcb::RouteArgs {
                file: &file,
                output: &output,
                net: net.as_deref(),
                layer: &layer,
                from: &from,
                to: &to,
                width: width.as_deref(),
                profile: profile.as_deref(),
                any_angle,
                shove,
            },
            stdin,
            out,
            err,
        ),
        Command::Gerber {
            file,
            out_dir,
            schematic,
            variant,
        } => pcb::cmd_gerber(
            &file,
            &out_dir,
            schematic.as_deref(),
            variant.as_deref(),
            stdin,
            out,
            err,
        ),
        Command::Bom {
            file,
            output,
            schematic,
            variant,
        } => pcb::cmd_bom(
            &file,
            output.as_deref(),
            schematic.as_deref(),
            variant.as_deref(),
            stdin,
            out,
            err,
        ),
        Command::ImportKicad { file, output } => {
            pcb::cmd_import_kicad(&file, &output, stdin, out, err)
        }
        Command::ExportKicad { file, output } => {
            pcb::cmd_export_kicad(&file, &output, stdin, out, err)
        }
    }
}

/// Run `f` on the output file (written atomically through a temporary sibling) or on `out`.
pub(crate) fn with_output(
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

/// What `circuito sim` was asked for.
struct SimRequest<'a> {
    file: &'a str,
    format: Format,
    output: Option<&'a str>,
    which: Option<usize>,
    summary: bool,
    include_root: Option<&'a str>,
    variant: Option<&'a str>,
}

fn cmd_sim(
    request: &SimRequest<'_>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let SimRequest {
        file,
        format,
        output,
        which,
        summary,
        include_root,
        variant,
    } = *request;
    let loaded = match load::load_netlist(file, include_root, variant, stdin) {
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
    // Monte Carlo and corner runs: `.step param run ...` also reduces the runs to statistics.
    let monte_carlo = netlist
        .step
        .as_ref()
        .filter(|s| s.target.eq_ignore_ascii_case("RUN") && !s.variants.is_empty());
    if summary && monte_carlo.is_none() {
        return fail(
            err,
            "--summary needs a `.step param run ...` card (Monte Carlo or corner runs)",
        );
    }
    let groups = monte_carlo.map_or_else(Vec::new, |step| {
        let mut names: Vec<&str> = Vec::new();
        for (_, r) in &results {
            if !names.contains(&r.info.analysis.as_str()) {
                names.push(&r.info.analysis);
            }
        }
        names
            .iter()
            .map(|name| {
                let idx: Vec<usize> = (0..results.len())
                    .filter(|i| {
                        results
                            .get(*i)
                            .is_some_and(|(_, r)| r.info.analysis == *name)
                    })
                    .collect();
                let refs: Vec<&AnalysisResult> = idx
                    .iter()
                    .filter_map(|i| results.get(*i).map(|(_, r)| r))
                    .collect();
                let meas: Vec<Vec<circuito_sim::MeasureOutcome>> = idx
                    .iter()
                    .filter_map(|i| measured.get(*i).cloned())
                    .collect();
                let mut stats = circuito_sim::point_statistics(&refs);
                stats.extend(circuito_sim::measure_statistics(&meas));
                output::StatGroup {
                    analysis: (*name).to_string(),
                    runs: idx.len(),
                    asked: step.values.len(),
                    stats,
                }
            })
            .collect::<Vec<_>>()
    });
    let shown = if summary { &results[..0] } else { &results[..] };
    let written = with_output(output, out, &mut |w| match format {
        Format::Table => {
            for (i, (step, r)) in shown.iter().enumerate() {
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
            if !groups.is_empty() {
                if !shown.is_empty() {
                    writeln!(w)?;
                }
                output::statistics(w, "*", &groups)?;
            }
            Ok(())
        }
        Format::Csv => {
            for (i, (step, r)) in shown.iter().enumerate() {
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
            if !groups.is_empty() {
                if !shown.is_empty() {
                    writeln!(w)?;
                }
                output::statistics(w, "#", &groups)?;
            }
            Ok(())
        }
        Format::Json => {
            let doc = serde_json::json!({
                "title": netlist.title,
                "results": shown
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
                "statistics": output::statistics_json(&groups),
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
    variant: Option<&str>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let text = match load::read_text(file, stdin) {
        Ok(t) => t,
        Err(e) => return fail(err, &e),
    };
    let schematic = match load::schematic_variant(file, &text, variant) {
        Ok((s, warnings)) => {
            for w in warnings {
                let _ = writeln!(err, "circuito: warning: {file}: {w}");
            }
            s
        }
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
    variant: Option<&str>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let text = match load::read_text(file, stdin) {
        Ok(t) => t,
        Err(e) => return fail(err, &e),
    };
    let (extraction, warnings) = match load::extract_text(file, &text, variant) {
        Ok(x) => x,
        Err(e) => return fail(err, &e),
    };
    for w in &warnings {
        let _ = writeln!(err, "circuito: warning: {file}: {w}");
    }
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
