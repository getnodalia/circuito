// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `drc` and `gerber` commands: the PCB engine on a `.circuito-pcb` board.

use crate::{fail, load};
use circuito_pcb::board::Board;
use circuito_pcb::drc::{self, CapabilityProfile, Severity, Violation};
use circuito_pcb::geom::Point;
use circuito_pcb::layer::Layer;
use circuito_pcb::shove::{apply as apply_shove, shove as shove_route};
use circuito_pcb::units::{format_mm, parse_mm};
use circuito_pcb::walkaround::{is_octilinear, walkaround, Angles, WalkOptions, WalkRequest};
use std::io::{self, Read, Write};
use std::path::Path;

fn load_board(file: &str, stdin: &mut dyn Read) -> Result<Board, String> {
    let text = load::read_text(file, stdin)?;
    Board::from_json(&text).map_err(|e| format!("{file}: {e}"))
}

/// The built-in profile named `name`: the full name (`generic-2layer-6-6`) or its short form
/// (`generic-2layer`).
fn find_profile(name: &str) -> Option<CapabilityProfile> {
    let short = format!("{name}-");
    CapabilityProfile::builtin()
        .into_iter()
        .find(|p| p.name == name || p.name.starts_with(&short))
}

fn profile_names() -> String {
    CapabilityProfile::builtin()
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A two-layer board is checked with the two-layer profile, anything bigger with the four-layer one.
fn default_profile(board: &Board) -> CapabilityProfile {
    if board.copper_layers <= 2 {
        CapabilityProfile::generic_2layer()
    } else {
        CapabilityProfile::generic_4layer()
    }
}

/// The rules a command checks against: the profile the person named, else the board's own rules,
/// else the generic profile for its layer count.
fn rules_of(
    board: &Board,
    profile: &CapabilityProfile,
    explicit: bool,
) -> circuito_pcb::drc::Rules {
    if explicit {
        profile.rules()
    } else {
        board.design_rules()
    }
}

fn severity_word(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

fn describe(v: &Violation) -> String {
    let mut place = String::new();
    if let Some(l) = v.layer {
        place.push_str(&format!(" {}", l.name()));
    }
    if let Some(p) = v.locations.first() {
        place.push_str(&format!(" at {},{} mm", format_mm(p.x), format_mm(p.y)));
    }
    format!(
        "{}[{}]{place}: {}",
        severity_word(v.severity),
        v.code.as_str(),
        v.message
    )
}

pub(crate) fn cmd_drc(
    file: &str,
    profile: Option<&str>,
    json: bool,
    deny_warnings: bool,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let board = match load_board(file, stdin) {
        Ok(b) => b,
        Err(e) => return fail(err, &e),
    };
    let explicit = profile.is_some();
    let profile = match profile {
        None => default_profile(&board),
        Some(n) => match find_profile(n) {
            Some(p) => p,
            None => {
                return fail(
                    err,
                    &format!("unknown profile `{n}` (built in: {})", profile_names()),
                )
            }
        },
    };
    let report = match drc::run_drc(&board, &rules_of(&board, &profile, explicit)) {
        Ok(r) => r,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let mut violations = report.violations.clone();
    match drc::check_profile(&board, &profile) {
        Ok(v) => violations.extend(v),
        Err(e) => return fail(err, &format!("{file}: {e}")),
    }
    let count = |s: Severity| violations.iter().filter(|v| v.severity == s).count();
    let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
    let printed = if json {
        let doc = serde_json::json!({
            "file": file,
            "profile": profile.name,
            "errors": errors,
            "warnings": warnings,
            "truncated": report.truncated,
            "stats": report.stats,
            "violations": violations,
        });
        serde_json::to_string_pretty(&doc)
            .map_err(io::Error::other)
            .and_then(|t| writeln!(out, "{t}"))
    } else {
        (|| {
            for v in &violations {
                writeln!(out, "{file}: {}", describe(v))?;
            }
            if report.truncated {
                writeln!(
                    out,
                    "{file}: the list was cut short; more findings were dropped"
                )?;
            }
            writeln!(
                out,
                "{file}: {errors} error(s), {warnings} warning(s) against {}",
                profile.name
            )
        })()
    };
    if let Err(e) = printed {
        return fail(err, &format!("cannot write the report: {e}"));
    }
    i32::from(errors > 0 || (deny_warnings && warnings > 0))
}

pub(crate) fn cmd_fill(
    file: &str,
    output: &str,
    profile: Option<&str>,
    keep_islands: bool,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let mut board = match load_board(file, stdin) {
        Ok(b) => b,
        Err(e) => return fail(err, &e),
    };
    let explicit = profile.is_some();
    let profile = match profile {
        None => default_profile(&board),
        Some(n) => match find_profile(n) {
            Some(p) => p,
            None => {
                return fail(
                    err,
                    &format!("unknown profile `{n}` (built in: {})", profile_names()),
                )
            }
        },
    };
    let opts = circuito_pcb::fill::FillOptions {
        remove_islands: !keep_islands,
        ..circuito_pcb::fill::FillOptions::default()
    };
    let rules = rules_of(&board, &profile, explicit);
    let reports = match circuito_pcb::fill::fill_zones(&mut board, &rules, &opts) {
        Ok(r) => r,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let json = match board.to_json() {
        Ok(j) => j,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let path = Path::new(output);
    let (dir, name) = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        (Some(d), Some(n)) => (
            if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            },
            n,
        ),
        _ => return fail(err, &format!("{output} is not a file name")),
    };
    if let Err(e) = write_file(dir, name, &json) {
        return fail(err, &e);
    }
    for r in &reports {
        let _ = writeln!(
            out,
            "{output}: zone {}: {} piece(s), {} island(s) removed, {:.3} mm2 of copper",
            r.zone.0,
            r.pieces,
            r.islands_removed,
            r.area as f64 / 1e12
        );
    }
    let _ = writeln!(
        out,
        "{output}: {} zone(s) filled with the rules of {}",
        reports.len(),
        profile.name
    );
    0
}

pub(crate) fn cmd_fix(
    file: &str,
    output: &str,
    code: Option<&str>,
    relax: bool,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    use circuito_pcb::drc::fix::{apply, suggest};
    let mut board = match load_board(file, stdin) {
        Ok(b) => b,
        Err(e) => return fail(err, &e),
    };
    let wanted = match code {
        None => None,
        Some(c) => match circuito_pcb::drc::ViolationCode::parse(c) {
            Some(v) => Some(v),
            None => {
                return fail(
                    err,
                    &format!("--code: `{c}` is not a rule code (for example track.width)"),
                )
            }
        },
    };
    let (mut done, mut weakened) = (0usize, 0usize);
    // Each pass fixes the first finding anything can fix; the findings are asked for again after
    // every fix, since one fix can clear or move others.
    let mut skipped: Vec<circuito_pcb::drc::Violation> = Vec::new();
    for _ in 0..10_000 {
        let report = match drc::run_drc(&board, &board.design_rules()) {
            Ok(r) => r,
            Err(e) => return fail(err, &format!("{file}: {e}")),
        };
        let candidates: Vec<circuito_pcb::drc::Violation> = report
            .violations
            .into_iter()
            .filter(|v| wanted.is_none_or(|c| v.code == c))
            .filter(|v| !skipped.contains(v))
            .collect();
        let mut fixed = false;
        for v in candidates {
            for f in suggest(&board, &v) {
                if f.weakens_rules() && !relax {
                    continue;
                }
                let mut trial = board.clone();
                if apply(&mut trial, &f).is_ok() {
                    let _ = writeln!(out, "{file}: {}: {}", v.code.as_str(), describe_fix(&f));
                    if f.weakens_rules() {
                        weakened += 1;
                    }
                    board = trial;
                    done += 1;
                    fixed = true;
                    break;
                }
            }
            if fixed {
                break;
            }
            skipped.push(v);
        }
        if !fixed {
            break;
        }
    }
    let json = match board.to_json() {
        Ok(j) => j,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let path = Path::new(output);
    let (dir, name) = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        (Some(d), Some(n)) => (
            if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            },
            n,
        ),
        _ => return fail(err, &format!("{output} is not a file name")),
    };
    if let Err(e) = write_file(dir, name, &json) {
        return fail(err, &e);
    }
    if weakened > 0 {
        let _ = writeln!(
            err,
            "circuito: {weakened} rule(s) of the board were lowered; the board is now checked against the lower values"
        );
    }
    let left = drc::run_drc(&board, &board.design_rules())
        .map(|r| r.violations.len())
        .unwrap_or(0);
    let _ = writeln!(out, "{output}: {done} fix(es) made, {left} finding(s) left");
    0
}

fn describe_fix(f: &circuito_pcb::drc::fix::Fix) -> String {
    use circuito_pcb::drc::fix::Fix;
    match f {
        Fix::WidenTrack { track, to } => {
            format!("track {} widened to {} mm", track.0, format_mm(*to))
        }
        Fix::GrowVia { via, to } => format!("via {} grown to {} mm", via.0, format_mm(*to)),
        Fix::DeleteTrack { track } => format!("track {} deleted", track.0),
        Fix::Reroute { track } => format!("track {} laid again round what was in its way", track.0),
        Fix::RelaxRule { code, to } => {
            format!("rule {} lowered to {} mm", code.as_str(), format_mm(*to))
        }
    }
}

/// What `route` was asked.
pub(crate) struct RouteArgs<'a> {
    pub file: &'a str,
    pub output: &'a str,
    pub net: Option<&'a str>,
    pub layer: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub width: Option<&'a str>,
    pub profile: Option<&'a str>,
    pub any_angle: bool,
    pub shove: bool,
}

/// `x,y` in millimetres.
fn parse_point(s: &str) -> Result<Point, String> {
    let (x, y) = s
        .split_once(',')
        .ok_or_else(|| format!("`{s}` is not a point (write x,y in mm)"))?;
    let one = |v: &str| parse_mm(v.trim()).map_err(|e| format!("`{s}`: {e}"));
    Ok(Point::new(one(x)?, one(y)?))
}

pub(crate) fn cmd_route(
    a: &RouteArgs,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let mut board = match load_board(a.file, stdin) {
        Ok(b) => b,
        Err(e) => return fail(err, &e),
    };
    let explicit = a.profile.is_some();
    let profile = match a.profile {
        None => default_profile(&board),
        Some(n) => match find_profile(n) {
            Some(p) => p,
            None => {
                return fail(
                    err,
                    &format!("unknown profile `{n}` (built in: {})", profile_names()),
                )
            }
        },
    };
    let net = match a.net {
        None => None,
        Some(name) => match board.nets.iter().find(|n| n.name == name) {
            Some(n) => Some(n.id),
            None => return fail(err, &format!("{}: no net called `{name}`", a.file)),
        },
    };
    let layer = match Layer::parse(a.layer) {
        Ok(l) => l,
        Err(e) => return fail(err, &format!("--layer: {e}")),
    };
    let (from, to) = match (parse_point(a.from), parse_point(a.to)) {
        (Ok(f), Ok(t)) => (f, t),
        (Err(e), _) | (_, Err(e)) => return fail(err, &e),
    };
    let width = match a.width {
        Some(w) => match parse_mm(w) {
            Ok(v) => v,
            Err(e) => return fail(err, &format!("--width: {e}")),
        },
        None => circuito_pcb::edit::track_width_for(&board, net),
    };
    let req = WalkRequest {
        net,
        layer,
        width,
        from,
        to,
    };
    let rules = rules_of(&board, &profile, explicit);
    let opts = WalkOptions {
        angles: if a.any_angle {
            Angles::Any
        } else {
            Angles::Octilinear
        },
        ..WalkOptions::default()
    };
    let (path, ids, moved) = if a.shove {
        let result = match shove_route(&board, &rules, &req, &opts) {
            Ok(r) => r,
            Err(e) => return fail(err, &format!("{}: {e}", a.file)),
        };
        let ids = match apply_shove(&mut board, &req, &result) {
            Ok(i) => i,
            Err(e) => return fail(err, &format!("{}: {e}", a.file)),
        };
        (result.path, ids, result.relaid.len())
    } else {
        let path = match walkaround(&board, &rules, &req, &opts) {
            Ok(p) => p,
            Err(e) => return fail(err, &format!("{}: {e}", a.file)),
        };
        let ids = match circuito_pcb::edit::add_route(&mut board, net, layer, width, &path) {
            Ok(i) => i,
            Err(e) => return fail(err, &format!("{}: {e}", a.file)),
        };
        (path, ids, 0)
    };
    let json = match board.to_json() {
        Ok(j) => j,
        Err(e) => return fail(err, &format!("{}: {e}", a.file)),
    };
    let path_out = Path::new(a.output);
    let (dir, name) = match (
        path_out.parent(),
        path_out.file_name().and_then(|n| n.to_str()),
    ) {
        (Some(d), Some(n)) => (
            if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            },
            n,
        ),
        _ => return fail(err, &format!("{} is not a file name", a.output)),
    };
    if let Err(e) = write_file(dir, name, &json) {
        return fail(err, &e);
    }
    let corners: Vec<String> = path
        .iter()
        .map(|p| format!("({}, {})", format_mm(p.x), format_mm(p.y)))
        .collect();
    if !a.any_angle && !is_octilinear(&path) {
        let _ = writeln!(
            err,
            "circuito: a leg of this track is not at 0, 45 or 90 degrees (the gap is too tight for an elbow)"
        );
    }
    if moved > 0 {
        let _ = writeln!(
            err,
            "circuito: {moved} track(s) of other nets were laid again to make room"
        );
    }
    let _ = writeln!(
        out,
        "{}: {} track(s) of {} mm on {} through {}",
        a.output,
        ids.len(),
        format_mm(width),
        a.layer,
        corners.join(" -> ")
    );
    0
}

/// A file name that stays inside the output directory.
fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0']) && name != ".."
}

/// Write `content` to `dir/name` through a temporary sibling, so a failure never leaves half a file.
fn write_file(dir: &Path, name: &str, content: &str) -> Result<(), String> {
    if !safe_name(name) {
        return Err(format!("refusing to write a file called `{name}`"));
    }
    let path = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp-circuito"));
    let result = std::fs::write(&tmp, content).and_then(|()| std::fs::rename(&tmp, &path));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("cannot write {}: {e}", path.display()));
    }
    Ok(())
}

/// The board as the chosen build populates it. `schematic` is read from the file it names (never
/// from standard input, which the board may be using).
fn fitted_board(
    file: &str,
    board: Board,
    schematic: Option<&str>,
    variant: Option<&str>,
    err: &mut dyn Write,
) -> Result<Board, String> {
    let Some(schematic) = schematic else {
        return Ok(board);
    };
    if schematic == "-" {
        return Err("--schematic cannot be read from standard input".into());
    }
    let (fitting, warnings) =
        load::fitting_from_schematic(schematic, variant, &mut std::io::empty())?;
    for w in warnings {
        let _ = writeln!(err, "circuito: warning: {schematic}: {w}");
    }
    for r in fitting.unknown_references(&board) {
        let _ = writeln!(
            err,
            "circuito: warning: {file}: {schematic} names {r}, which is not on the board"
        );
    }
    Ok(fitting.apply(&board))
}

pub(crate) fn cmd_bom(
    file: &str,
    output: Option<&str>,
    schematic: Option<&str>,
    variant: Option<&str>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let board = match load_board(file, stdin)
        .and_then(|b| fitted_board(file, b, schematic, variant, err))
    {
        Ok(b) => b,
        Err(e) => return fail(err, &e),
    };
    let csv = match circuito_pcb::assembly::bom_csv(&board) {
        Ok(c) => c,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    for w in circuito_pcb::assembly::reference_notes(&board) {
        let _ = writeln!(err, "circuito: warning: {file}: {w}");
    }
    match crate::with_output(output, out, &mut |w| w.write_all(csv.as_bytes())) {
        Ok(()) => 0,
        Err(e) => fail(err, &e),
    }
}

pub(crate) fn cmd_gerber(
    file: &str,
    out_dir: &str,
    schematic: Option<&str>,
    variant: Option<&str>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let board = match load_board(file, stdin)
        .and_then(|b| fitted_board(file, b, schematic, variant, err))
    {
        Ok(b) => b,
        Err(e) => return fail(err, &e),
    };
    // Build everything first: nothing is written when any output cannot be produced.
    let set = match circuito_pcb::package::manufacturing(&board) {
        Ok(s) => s,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let dir = Path::new(out_dir);
    if let Err(e) = std::fs::create_dir_all(dir) {
        return fail(err, &format!("cannot create {out_dir}: {e}"));
    }
    for w in &set.warnings {
        let _ = writeln!(err, "circuito: warning: {file}: {w}");
    }
    for f in &set.files {
        if let Err(e) = write_file(dir, &f.name, &f.content) {
            return fail(err, &e);
        }
        let _ = writeln!(out, "{}", dir.join(&f.name).display());
    }
    let _ = writeln!(out, "{} file(s) written to {out_dir}", set.files.len());
    0
}

pub(crate) fn cmd_import_kicad(
    file: &str,
    output: &str,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let text = match load::read_text(file, stdin) {
        Ok(t) => t,
        Err(e) => return fail(err, &e),
    };
    let name = Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| *s != "-")
        .unwrap_or("board");
    if text.trim_start().starts_with("(kicad_sch") {
        return import_kicad_schematic(file, &text, name, output, out, err);
    }
    let head = text.trim_start();
    if head.starts_with("(footprint") || head.starts_with("(module") {
        return import_kicad_footprint(file, &text, name, output, out, err);
    }
    let imported = match circuito_kicad::pcb::import(&text, name) {
        Ok(i) => i,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let json = match imported.board.to_json() {
        Ok(j) => j,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    for w in &imported.warnings {
        let _ = writeln!(err, "circuito: warning: {file}: {w}");
    }
    let path = Path::new(output);
    let (dir, name) = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        (Some(d), Some(n)) => (
            if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            },
            n,
        ),
        _ => return fail(err, &format!("{output} is not a file name")),
    };
    if let Err(e) = write_file(dir, name, &json) {
        return fail(err, &e);
    }
    let b = &imported.board;
    let _ = writeln!(
        out,
        "{output}: {} footprint(s), {} track(s), {} via(s), {} zone(s), {} net(s), {} warning(s)",
        b.footprints.len(),
        b.tracks.len(),
        b.vias.len(),
        b.zones.len(),
        b.nets.len(),
        imported.warnings.len()
    );
    0
}

pub(crate) fn cmd_export_kicad(
    file: &str,
    output: &str,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let board = match load_board(file, stdin) {
        Ok(b) => b,
        Err(e) => return fail(err, &e),
    };
    let exported = match circuito_kicad::write_pcb::export(&board) {
        Ok(x) => x,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    for w in &exported.warnings {
        let _ = writeln!(err, "circuito: warning: {file}: {w}");
    }
    let path = Path::new(output);
    let (dir, name) = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        (Some(d), Some(n)) => (
            if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            },
            n,
        ),
        _ => return fail(err, &format!("{output} is not a file name")),
    };
    if let Err(e) = write_file(dir, name, &exported.text) {
        return fail(err, &e);
    }
    let _ = writeln!(
        out,
        "{output}: {} footprint(s), {} track(s), {} via(s), {} zone(s), {} warning(s)",
        board.footprints.len(),
        board.tracks.len(),
        board.vias.len(),
        board.zones.len(),
        exported.warnings.len()
    );
    0
}

/// `import-kicad` on a `.kicad_mod` footprint: written as a board holding that one footprint, which
/// the app opens and draws.
fn import_kicad_footprint(
    file: &str,
    text: &str,
    name: &str,
    output: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let imported = match circuito_kicad::pcb::import_footprint(text, name) {
        Ok(i) => i,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let mut board = match Board::new(name, 2) {
        Ok(b) => b,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    board.footprints.push(imported.footprint);
    let json = match board.to_json() {
        Ok(j) => j,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    for w in &imported.warnings {
        let _ = writeln!(err, "circuito: warning: {file}: {w}");
    }
    let path = Path::new(output);
    let (dir, fname) = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        (Some(d), Some(n)) => (
            if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            },
            n,
        ),
        _ => return fail(err, &format!("{output} is not a file name")),
    };
    if let Err(e) = write_file(dir, fname, &json) {
        return fail(err, &e);
    }
    let pads = board.footprints.first().map_or(0, |f| f.pads.len());
    let _ = writeln!(
        out,
        "{output}: 1 footprint(s), {pads} pad(s), {} warning(s)",
        imported.warnings.len()
    );
    0
}

/// `import-kicad` on a schematic: sub-sheets are read from the folder of the input file.
fn import_kicad_schematic(
    file: &str,
    text: &str,
    name: &str,
    output: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let folder = (file != "-").then(|| Path::new(file).parent().map(Path::to_path_buf));
    let mut no_stdin = io::empty();
    let mut loader = |relative: &str| -> Result<String, String> {
        let Some(Some(dir)) = folder.as_ref() else {
            return Err("sub-sheets cannot be read from standard input".into());
        };
        let path = dir.join(relative);
        load::read_text(&path.to_string_lossy(), &mut no_stdin)
    };
    let imported = match circuito_kicad::sch::import_with(text, name, Some(&mut loader)) {
        Ok(i) => i,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    let json = match imported.schematic.to_json() {
        Ok(j) => j,
        Err(e) => return fail(err, &format!("{file}: {e}")),
    };
    for w in &imported.warnings {
        let _ = writeln!(err, "circuito: warning: {file}: {w}");
    }
    let path = Path::new(output);
    let (dir, leaf) = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        (Some(d), Some(n)) => (
            if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            },
            n,
        ),
        _ => return fail(err, &format!("{output} is not a file name")),
    };
    if let Err(e) = write_file(dir, leaf, &json) {
        return fail(err, &e);
    }
    let s = &imported.schematic;
    let count =
        |f: fn(&circuito_core::schematic::Sheet) -> usize| s.sheets.iter().map(f).sum::<usize>();
    let _ = writeln!(
        out,
        "{output}: {} sheet(s), {} part(s), {} wire(s), {} label(s), {} symbol(s), {} warning(s)",
        s.sheets.len(),
        count(|x| x.parts.len()),
        count(|x| x.wires.len()),
        count(|x| x.labels.len() + x.power_ports.len()),
        s.symbols.len(),
        imported.warnings.len()
    );
    0
}
