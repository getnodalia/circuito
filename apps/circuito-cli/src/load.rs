// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reading input files: SPICE netlists and `.cir` schematics (told apart by content).

use circuito_core::netlist::Netlist;
use circuito_core::schematic::Schematic;
use std::io::Read;

/// Largest input read, in bytes. The parsers enforce their own, stricter limits too.
pub const MAX_INPUT: u64 = 512 * 1024 * 1024;

/// Read a file (or stdin for `-`) as UTF-8 text, never more than [`MAX_INPUT`] bytes.
///
/// # Errors
/// A message naming the file and the problem.
pub fn read_text(path: &str, stdin: &mut dyn Read) -> Result<String, String> {
    let mut buf = Vec::new();
    if path == "-" {
        stdin
            .take(MAX_INPUT + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read standard input: {e}"))?;
    } else {
        let f = std::fs::File::open(path).map_err(|e| format!("cannot open {path}: {e}"))?;
        f.take(MAX_INPUT + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read {path}: {e}"))?;
    }
    if buf.len() as u64 > MAX_INPUT {
        return Err(format!("{path} is larger than {MAX_INPUT} bytes"));
    }
    String::from_utf8(buf).map_err(|_| format!("{path} is not valid UTF-8 text"))
}

/// Is this a `.circ` circuit written as code?
fn is_script(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".circ")
}

/// Is this text a schematic (JSON, saved as `.cir` or the older `.circuito`, or `.circ` code)
/// rather than a SPICE deck?
fn is_schematic(path: &str, text: &str) -> bool {
    is_script(path) || path.ends_with(".circuito") || text.trim_start().starts_with('{')
}

/// Read a schematic written as JSON (`.cir`) or as code (`.circ`).
///
/// # Errors
/// A message naming the file and, for code, the line.
pub fn schematic_from_text(path: &str, text: &str) -> Result<Schematic, String> {
    if is_script(path) {
        circuito_script::compile(text).map_err(|e| format!("{path}: {e}"))
    } else {
        Schematic::from_json(text).map_err(|e| format!("{path}: {e}"))
    }
}

/// A netlist ready to simulate, with what was said while reading it.
pub struct Loaded {
    pub netlist: Netlist,
    /// Warnings from the reader, already formatted.
    pub warnings: Vec<String>,
}

/// Load `path` as a netlist: a SPICE deck is parsed, a schematic is extracted.
///
/// # Errors
/// Read errors, parse errors with their line, a schematic that cannot be extracted, or parts that
/// were skipped during extraction (simulating the rest would answer a different question).
pub fn load_netlist(
    path: &str,
    include_root: Option<&str>,
    variant: Option<&str>,
    stdin: &mut dyn Read,
) -> Result<Loaded, String> {
    let text = read_text(path, stdin)?;
    if is_schematic(path, &text) {
        let (extraction, schematic_warnings) = extract_text(path, &text, variant)?;
        if !extraction.issues.is_empty() {
            return Err(format_issues(path, &extraction.issues));
        }
        Ok(Loaded {
            netlist: extraction.netlist,
            warnings: schematic_warnings,
        })
    } else {
        if let Some(v) = variant {
            return Err(format!(
                "{path} is a SPICE netlist; --variant `{v}` applies to .cir and .circ schematics"
            ));
        }
        let parsed = circuito_spice::parse_with(&text, &mut include_loader(path, include_root))
            .map_err(|e| format!("{path}: {e}"))?;
        let warnings = parsed
            .warnings
            .iter()
            .map(|w| {
                if w.line == 0 {
                    w.message.clone()
                } else {
                    format!("line {}: {}", w.line, w.message)
                }
            })
            .collect();
        Ok(Loaded {
            netlist: parsed.netlist,
            warnings,
        })
    }
}

/// The loader for `.include` and `.lib`: files are read from the folder of the netlist (and its
/// sub-folders), or from the `--include-root` folder when one is given; never from elsewhere, and
/// never from standard input.
fn include_loader(
    netlist: &str,
    include_root: Option<&str>,
) -> impl FnMut(&str, Option<&str>) -> Result<String, String> {
    // Relative names are looked up beside the netlist; `--include-root` only widens what may be read.
    let netlist_dir = if netlist == "-" {
        None
    } else {
        std::path::Path::new(netlist)
            .parent()
            .map(|d| {
                if d.as_os_str().is_empty() {
                    std::path::Path::new(".")
                } else {
                    d
                }
            })
            .and_then(|d| d.canonicalize().ok())
    };
    let allowed = match include_root {
        Some(r) => std::path::Path::new(r).canonicalize().ok(),
        None => netlist_dir.clone(),
    };
    let include_root_given = include_root.is_some();
    let from_stdin = netlist == "-";
    move |name: &str, from: Option<&str>| {
        let (Some(dir0), Some(allowed)) = (netlist_dir.as_ref(), allowed.as_ref()) else {
            return Err(if from_stdin {
                "a netlist read from standard input cannot include files".to_string()
            } else {
                format!("cannot read the folder given for {name}")
            });
        };
        let base = from
            .and_then(|f| {
                std::path::Path::new(f)
                    .parent()
                    .map(std::path::Path::to_path_buf)
            })
            .map(|d| dir0.join(d));
        // The name is looked up beside the file that asked, then beside the netlist.
        let wanted = std::path::Path::new(name);
        for dir in base.into_iter().chain(std::iter::once(dir0.clone())) {
            let candidate = if wanted.is_absolute() {
                wanted.to_path_buf()
            } else {
                dir.join(wanted)
            };
            let Ok(real) = candidate.canonicalize() else {
                continue;
            };
            if !real.starts_with(allowed) {
                return Err(if include_root_given {
                    format!("{name} is outside the --include-root folder")
                } else {
                    format!("{name} is outside the folder of the netlist; copy it next to the netlist to include it, or allow a wider folder with --include-root")
                });
            }
            let text = read_text(&real.to_string_lossy(), &mut std::io::empty())?;
            return Ok(text);
        }
        Err(format!("cannot find {name} in the folder of the netlist"))
    }
}

/// Read a schematic and, when `variant` is given, build it as that variant. The warnings say which
/// changes of the variant matched nothing in the schematic.
///
/// # Errors
/// A message naming the file; for an unknown variant it lists the ones there are.
pub fn schematic_variant(
    path: &str,
    text: &str,
    variant: Option<&str>,
) -> Result<(Schematic, Vec<String>), String> {
    let schematic = schematic_from_text(path, text)?;
    match variant {
        None => Ok((schematic, Vec::new())),
        Some(name) => {
            let applied = schematic
                .with_variant(name)
                .map_err(|e| format!("{path}: {e}"))?;
            Ok((applied.schematic, applied.warnings))
        }
    }
}

/// Parse a schematic and extract its netlist.
///
/// # Errors
/// A message naming the file.
pub fn extract_text(
    path: &str,
    text: &str,
    variant: Option<&str>,
) -> Result<(circuito_erc::Extraction, Vec<String>), String> {
    let (schematic, warnings) = schematic_variant(path, text, variant)?;
    let extraction = circuito_erc::extract(&schematic).map_err(|e| format!("{path}: {e}"))?;
    Ok((extraction, warnings))
}

/// What a build populates, read from a schematic: the parts marked "do not populate" (by the
/// drawing or by the variant) and the values the variant changes, ready to apply to a board.
///
/// # Errors
/// A message naming the file; for an unknown variant it lists the ones there are.
pub fn fitting_from_schematic(
    path: &str,
    variant: Option<&str>,
    stdin: &mut dyn Read,
) -> Result<(circuito_pcb::fitting::Fitting, Vec<String>), String> {
    let text = read_text(path, stdin)?;
    let (resolved, warnings) = schematic_variant(path, &text, variant)?;
    let mut fitting = circuito_pcb::fitting::Fitting::default();
    for part in resolved.sheets.iter().flat_map(|s| &s.parts) {
        if !part.is_fitted() {
            fitting.not_fitted.insert(part.refdes.clone());
        }
    }
    if let Some(name) = variant {
        let original = schematic_from_text(path, &text)?;
        if let Some(v) = original.variant(name) {
            for (refdes, change) in &v.changes {
                if change.fitted == Some(true) {
                    fitting.fitted.insert(refdes.clone());
                }
                if let Some(value) = &change.value {
                    fitting.values.insert(refdes.clone(), value.clone());
                }
            }
        }
    }
    Ok((fitting, warnings))
}

/// One line per part that extraction skipped.
#[must_use]
pub fn format_issues(path: &str, issues: &[circuito_erc::ExtractIssue]) -> String {
    let mut s = format!(
        "{path}: {} part(s) could not be turned into circuit elements, so the netlist would be incomplete:",
        issues.len()
    );
    for i in issues {
        s.push_str(&format!("\n  {}: {}", i.refdes, i.message));
    }
    s
}
