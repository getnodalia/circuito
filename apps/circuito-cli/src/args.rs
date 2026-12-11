// SPDX-License-Identifier: MIT OR Apache-2.0
//! Command-line parsing. Hand-written: the grammar is tiny and a parser dependency is not worth it.

/// How `sim` prints its results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Aligned columns for people.
    Table,
    /// Comma-separated values.
    Csv,
    /// One JSON document.
    Json,
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// `--help`, `-h` or no arguments.
    Help,
    /// `--version`.
    Version,
    /// `sim`.
    Sim {
        file: String,
        format: Format,
        output: Option<String>,
        analysis: Option<usize>,
        /// Print only the statistics of a Monte Carlo run (`.step param run ...`).
        summary: bool,
        /// A folder (and its sub-folders) `.include` and `.lib` may read from, instead of only
        /// the folder of the netlist.
        include_root: Option<String>,
        /// The design variant of a schematic to simulate.
        variant: Option<String>,
    },
    /// `plc run`.
    PlcRun {
        file: String,
        cycle: Option<String>,
        scans: Option<u64>,
        inputs: Option<String>,
        format: Format,
        output: Option<String>,
    },
    /// `erc`.
    Erc {
        file: String,
        json: bool,
        deny_warnings: bool,
        variant: Option<String>,
    },
    /// `netlist`.
    Netlist {
        file: String,
        output: Option<String>,
        variant: Option<String>,
    },
    /// `drc`.
    Drc {
        file: String,
        profile: Option<String>,
        json: bool,
        deny_warnings: bool,
    },
    /// `fill`.
    Fill {
        file: String,
        output: String,
        profile: Option<String>,
        keep_islands: bool,
    },
    /// `fix`.
    Fix {
        file: String,
        output: String,
        code: Option<String>,
        relax: bool,
    },
    /// `route`.
    Route {
        file: String,
        output: String,
        net: Option<String>,
        layer: String,
        from: String,
        to: String,
        width: Option<String>,
        profile: Option<String>,
        any_angle: bool,
        shove: bool,
    },
    /// `gerber`.
    Gerber {
        file: String,
        out_dir: String,
        /// The schematic whose variants say which parts are populated.
        schematic: Option<String>,
        variant: Option<String>,
    },
    /// `bom`.
    Bom {
        file: String,
        output: Option<String>,
        schematic: Option<String>,
        variant: Option<String>,
    },
    /// `import-kicad`.
    ImportKicad { file: String, output: String },
    /// `export-kicad`.
    ExportKicad { file: String, output: String },
}

/// What was wrong with the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

fn usage<T>(msg: impl Into<String>) -> Result<T, UsageError> {
    Err(UsageError(msg.into()))
}

/// Parse `args` (without the program name).
///
/// # Errors
/// An unknown command or option, a missing value or file, or a repeated option.
pub fn parse(args: &[String]) -> Result<Command, UsageError> {
    let Some(first) = args.first() else {
        return Ok(Command::Help);
    };
    let rest = args.get(1..).unwrap_or(&[]);
    match first.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" => Ok(Command::Version),
        "sim" => parse_sim(rest),
        "erc" => parse_erc(rest),
        "netlist" => parse_netlist(rest),
        "drc" => parse_drc(rest),
        "plc" => parse_plc(rest),
        "fill" => parse_fill(rest),
        "fix" => parse_fix(rest),
        "route" => parse_route(rest),
        "gerber" => parse_gerber(rest),
        "bom" => parse_bom(rest),
        "import-kicad" => parse_import_kicad(rest),
        "export-kicad" => parse_export_kicad(rest),
        other => usage(format!(
            "unknown command `{other}` (commands: sim, plc, erc, netlist, drc, fill, route, gerber, bom, import-kicad, export-kicad; try `circuito --help`)"
        )),
    }
}

/// Split `--name=value` into its parts.
fn split_eq(a: &str) -> (&str, Option<&str>) {
    match a.split_once('=') {
        Some((n, v)) if a.starts_with("--") => (n, Some(v)),
        _ => (a, None),
    }
}

struct Cursor<'a> {
    args: &'a [String],
    i: usize,
}

impl<'a> Cursor<'a> {
    fn next(&mut self) -> Option<&'a str> {
        let a = self.args.get(self.i)?;
        self.i += 1;
        Some(a.as_str())
    }

    fn value(&mut self, name: &str, inline: Option<&'a str>) -> Result<&'a str, UsageError> {
        match inline {
            Some(v) => Ok(v),
            None => self
                .next()
                .ok_or_else(|| UsageError(format!("{name} needs a value"))),
        }
    }
}

fn set_once<T>(slot: &mut Option<T>, name: &str, v: T) -> Result<(), UsageError> {
    if slot.is_some() {
        return usage(format!("{name} given twice"));
    }
    *slot = Some(v);
    Ok(())
}

fn parse_sim(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut format, mut output, mut analysis) = (None, None, None, None);
    let mut summary = false;
    let mut include_root = None;
    let mut variant = None;
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--summary" => summary = true,
            "--variant" => {
                let v = c.value(name, inline)?;
                set_once(&mut variant, "--variant", v.to_string())?;
            }
            "--include-root" => {
                let v = c.value(name, inline)?;
                set_once(&mut include_root, "--include-root", v.to_string())?;
            }
            "--format" | "-f" => {
                let v = c.value(name, inline)?;
                let f = match v {
                    "table" => Format::Table,
                    "csv" => Format::Csv,
                    "json" => Format::Json,
                    _ => return usage(format!("unknown format `{v}` (table, csv or json)")),
                };
                set_once(&mut format, "--format", f)?;
            }
            "--csv" => set_once(&mut format, "--format", Format::Csv)?,
            "--json" => set_once(&mut format, "--format", Format::Json)?,
            "--output" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--output", v.to_string())?;
            }
            "--analysis" | "-a" => {
                let v = c.value(name, inline)?;
                let n: usize =
                    v.parse().ok().filter(|n| *n >= 1).ok_or_else(|| {
                        UsageError(format!("--analysis wants 1, 2, 3...; got `{v}`"))
                    })?;
                set_once(&mut analysis, "--analysis", n)?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `sim`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file =
        file.ok_or_else(|| UsageError("`sim` needs an input file (or `-` for stdin)".into()))?;
    Ok(Command::Sim {
        file,
        format: format.unwrap_or(Format::Table),
        output,
        analysis,
        summary,
        include_root,
        variant,
    })
}

fn parse_erc(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut json, mut deny, mut variant) = (None, false, false, None);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--json" => json = true,
            "--deny-warnings" => deny = true,
            "--variant" => {
                let v = c.value(name, inline)?;
                set_once(&mut variant, "--variant", v.to_string())?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `erc`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file.ok_or_else(|| {
        UsageError("`erc` needs a .circuito or .circ file (or `-` for stdin)".into())
    })?;
    Ok(Command::Erc {
        file,
        json,
        deny_warnings: deny,
        variant,
    })
}

fn parse_netlist(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut output, mut variant) = (None, None, None);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--output" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--output", v.to_string())?;
            }
            "--variant" => {
                let v = c.value(name, inline)?;
                set_once(&mut variant, "--variant", v.to_string())?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `netlist`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file.ok_or_else(|| {
        UsageError("`netlist` needs a .circuito or .circ file (or `-` for stdin)".into())
    })?;
    Ok(Command::Netlist {
        file,
        output,
        variant,
    })
}

fn parse_drc(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut profile, mut json, mut deny) = (None, None, false, false);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--profile" | "-p" => {
                let v = c.value(name, inline)?;
                set_once(&mut profile, "--profile", v.to_string())?;
            }
            "--json" => json = true,
            "--deny-warnings" => deny = true,
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `drc`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file
        .ok_or_else(|| UsageError("`drc` needs a .circuito-pcb file (or `-` for stdin)".into()))?;
    Ok(Command::Drc {
        file,
        profile,
        json,
        deny_warnings: deny,
    })
}

fn parse_plc(args: &[String]) -> Result<Command, UsageError> {
    let Some((sub, rest)) = args.split_first() else {
        return usage("`plc` needs a subcommand: `plc run <program.st>`");
    };
    if sub != "run" {
        return usage(format!("unknown `plc` subcommand `{sub}` (available: run)"));
    }
    let mut c = Cursor { args: rest, i: 0 };
    let (mut file, mut cycle, mut scans, mut inputs, mut format, mut output) =
        (None, None, None, None, None, None);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--cycle" => {
                let v = c.value(name, inline)?;
                set_once(&mut cycle, "--cycle", v.to_string())?;
            }
            "--scans" | "-n" => {
                let v = c.value(name, inline)?;
                let n = v
                    .parse::<u64>()
                    .map_err(|_| UsageError(format!("--scans needs a whole number, not `{v}`")))?;
                set_once(&mut scans, "--scans", n)?;
            }
            "--inputs" | "-i" => {
                let v = c.value(name, inline)?;
                set_once(&mut inputs, "--inputs", v.to_string())?;
            }
            "--format" | "-f" => {
                let v = c.value(name, inline)?;
                let f = match v {
                    "table" => Format::Table,
                    "csv" => Format::Csv,
                    "json" => Format::Json,
                    _ => return usage(format!("unknown format `{v}` (table, csv or json)")),
                };
                set_once(&mut format, "--format", f)?;
            }
            "--csv" => set_once(&mut format, "--format", Format::Csv)?,
            "--json" => set_once(&mut format, "--format", Format::Json)?,
            "--out" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--out", v.to_string())?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `plc run`"));
            }
            _ => set_once(&mut file, "the program file", a.to_string())?,
        }
    }
    let file = file.ok_or_else(|| {
        UsageError("`plc run` needs a Structured Text file (or `-` for stdin)".into())
    })?;
    Ok(Command::PlcRun {
        file,
        cycle,
        scans,
        inputs,
        format: format.unwrap_or(Format::Table),
        output,
    })
}

fn parse_fill(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut output, mut profile, mut keep) = (None, None, None, false);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--out" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--out", v.to_string())?;
            }
            "--profile" | "-p" => {
                let v = c.value(name, inline)?;
                set_once(&mut profile, "--profile", v.to_string())?;
            }
            "--keep-islands" => keep = true,
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `fill`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file
        .ok_or_else(|| UsageError("`fill` needs a .circuito-pcb file (or `-` for stdin)".into()))?;
    let output = output
        .ok_or_else(|| UsageError("`fill` needs --out <file> for the filled board".into()))?;
    Ok(Command::Fill {
        file,
        output,
        profile,
        keep_islands: keep,
    })
}

fn parse_fix(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut output, mut code, mut relax) = (None, None, None, false);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--out" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--out", v.to_string())?;
            }
            "--code" => {
                let v = c.value(name, inline)?;
                set_once(&mut code, "--code", v.to_string())?;
            }
            "--relax" => relax = true,
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `fix`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file
        .ok_or_else(|| UsageError("`fix` needs a .circuito-pcb file (or `-` for stdin)".into()))?;
    let output = output
        .ok_or_else(|| UsageError("`fix` needs --out <file> for the corrected board".into()))?;
    Ok(Command::Fix {
        file,
        output,
        code,
        relax,
    })
}

fn parse_route(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut output, mut net, mut layer) = (None, None, None, None);
    let (mut from, mut to, mut width, mut profile) = (None, None, None, None);
    let mut any_angle = false;
    let mut shove = false;
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        let slot = match name {
            "--any-angle" => {
                any_angle = true;
                continue;
            }
            "--shove" => {
                shove = true;
                continue;
            }
            "--out" | "-o" => &mut output,
            "--net" => &mut net,
            "--layer" => &mut layer,
            "--from" => &mut from,
            "--to" => &mut to,
            "--width" => &mut width,
            "--profile" | "-p" => &mut profile,
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `route`"));
            }
            _ => {
                set_once(&mut file, "the input file", a.to_string())?;
                continue;
            }
        };
        let v = c.value(name, inline)?;
        set_once(slot, name, v.to_string())?;
    }
    let file = file.ok_or_else(|| {
        UsageError("`route` needs a .circuito-pcb file (or `-` for stdin)".into())
    })?;
    let need = |v: Option<String>, what: &str| {
        v.ok_or_else(|| UsageError(format!("`route` needs {what}")))
    };
    Ok(Command::Route {
        file,
        output: need(output, "--out <file> for the routed board")?,
        net,
        layer: layer.unwrap_or_else(|| "F.Cu".to_string()),
        from: need(from, "--from <x,y> in mm")?,
        to: need(to, "--to <x,y> in mm")?,
        width,
        profile,
        any_angle,
        shove,
    })
}

fn parse_import_kicad(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut output) = (None, None);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--out" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--out", v.to_string())?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `import-kicad`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file.ok_or_else(|| {
        UsageError("`import-kicad` needs a .kicad_pcb or .kicad_sch file (or `-` for stdin)".into())
    })?;
    let output = output.ok_or_else(|| {
        UsageError("`import-kicad` needs --out <file> for the converted board (.circuito-pcb) or schematic (.circuito)".into())
    })?;
    Ok(Command::ImportKicad { file, output })
}

fn parse_export_kicad(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut output) = (None, None);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        match name {
            "--out" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--out", v.to_string())?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `export-kicad`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file.ok_or_else(|| {
        UsageError("`export-kicad` needs a .circuito-pcb board (or `-` for stdin)".into())
    })?;
    let output =
        output.ok_or_else(|| UsageError("`export-kicad` needs --out <board.kicad_pcb>".into()))?;
    Ok(Command::ExportKicad { file, output })
}

/// The options `gerber` and `bom` share: which schematic and variant decide what is populated.
fn fitting_options<'a>(
    name: &str,
    inline: Option<&'a str>,
    c: &mut Cursor<'a>,
    schematic: &mut Option<String>,
    variant: &mut Option<String>,
) -> Result<bool, UsageError> {
    match name {
        "--schematic" => {
            let v = c.value(name, inline)?;
            set_once(schematic, "--schematic", v.to_string())?;
        }
        "--variant" => {
            let v = c.value(name, inline)?;
            set_once(variant, "--variant", v.to_string())?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn need_schematic_for_variant(
    cmd: &str,
    schematic: &Option<String>,
    variant: &Option<String>,
) -> Result<(), UsageError> {
    if variant.is_some() && schematic.is_none() {
        return usage(format!(
            "`{cmd}` needs --schematic <file> to find the variant `{}` in",
            variant.as_deref().unwrap_or("")
        ));
    }
    Ok(())
}

fn parse_gerber(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut out_dir, mut schematic, mut variant) = (None, None, None, None);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        if fitting_options(name, inline, &mut c, &mut schematic, &mut variant)? {
            continue;
        }
        match name {
            "--out" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut out_dir, "--out", v.to_string())?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `gerber`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file.ok_or_else(|| {
        UsageError("`gerber` needs a .circuito-pcb file (or `-` for stdin)".into())
    })?;
    let out_dir = out_dir
        .ok_or_else(|| UsageError("`gerber` needs --out <directory> for the files".into()))?;
    need_schematic_for_variant("gerber", &schematic, &variant)?;
    Ok(Command::Gerber {
        file,
        out_dir,
        schematic,
        variant,
    })
}

fn parse_bom(args: &[String]) -> Result<Command, UsageError> {
    let mut c = Cursor { args, i: 0 };
    let (mut file, mut output, mut schematic, mut variant) = (None, None, None, None);
    while let Some(a) = c.next() {
        let (name, inline) = split_eq(a);
        if fitting_options(name, inline, &mut c, &mut schematic, &mut variant)? {
            continue;
        }
        match name {
            "--output" | "-o" => {
                let v = c.value(name, inline)?;
                set_once(&mut output, "--output", v.to_string())?;
            }
            _ if name.starts_with('-') && name != "-" => {
                return usage(format!("unknown option `{name}` for `bom`"));
            }
            _ => set_once(&mut file, "the input file", a.to_string())?,
        }
    }
    let file = file
        .ok_or_else(|| UsageError("`bom` needs a .circuito-pcb file (or `-` for stdin)".into()))?;
    need_schematic_for_variant("bom", &schematic, &variant)?;
    Ok(Command::Bom {
        file,
        output,
        schematic,
        variant,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Command, UsageError> {
        let v: Vec<String> = s.split_whitespace().map(str::to_string).collect();
        parse(&v)
    }

    #[test]
    fn parses_the_three_commands() {
        assert_eq!(p("").unwrap(), Command::Help);
        assert_eq!(
            p("sim a.cir --csv -o out.csv -a 2").unwrap(),
            Command::Sim {
                file: "a.cir".into(),
                format: Format::Csv,
                output: Some("out.csv".into()),
                analysis: Some(2),
                summary: false,
                include_root: None,
                variant: None
            }
        );
        assert_eq!(
            p("erc --json --deny-warnings s.circuito").unwrap(),
            Command::Erc {
                file: "s.circuito".into(),
                json: true,
                deny_warnings: true,
                variant: None
            }
        );
        assert_eq!(
            p("netlist s.circuito --output=x.cir").unwrap(),
            Command::Netlist {
                file: "s.circuito".into(),
                output: Some("x.cir".into()),
                variant: None
            }
        );
    }

    #[test]
    fn parses_drc_and_gerber() {
        assert_eq!(
            p("drc b.json --profile generic-4layer --json --deny-warnings").unwrap(),
            Command::Drc {
                file: "b.json".into(),
                profile: Some("generic-4layer".into()),
                json: true,
                deny_warnings: true
            }
        );
        assert_eq!(
            p("gerber b.json --out=dir").unwrap(),
            Command::Gerber {
                file: "b.json".into(),
                out_dir: "dir".into(),
                schematic: None,
                variant: None
            }
        );
        assert_eq!(
            p("gerber b.json --out dir --schematic s.circuito --variant=Lean").unwrap(),
            Command::Gerber {
                file: "b.json".into(),
                out_dir: "dir".into(),
                schematic: Some("s.circuito".into()),
                variant: Some("Lean".into())
            }
        );
        assert_eq!(
            p("bom b.json -o x.csv --schematic s.circuito").unwrap(),
            Command::Bom {
                file: "b.json".into(),
                output: Some("x.csv".into()),
                schematic: Some("s.circuito".into()),
                variant: None
            }
        );
        // A variant is looked up in a schematic, so one has to be named.
        assert!(p("bom b.json --variant Lean").is_err());
        assert!(p("gerber b.json --out d --variant Lean").is_err());
    }

    #[test]
    fn parses_fill() {
        assert_eq!(
            p("fill b.json --out c.json --profile generic-4layer --keep-islands").unwrap(),
            Command::Fill {
                file: "b.json".into(),
                output: "c.json".into(),
                profile: Some("generic-4layer".into()),
                keep_islands: true
            }
        );
    }

    #[test]
    fn parses_route() {
        assert_eq!(
            p("route b.json -o c.json --net GND --from 1,2 --to 3.5,4 --width 0.25").unwrap(),
            Command::Route {
                file: "b.json".into(),
                output: "c.json".into(),
                net: Some("GND".into()),
                layer: "F.Cu".into(),
                from: "1,2".into(),
                to: "3.5,4".into(),
                width: Some("0.25".into()),
                profile: None,
                any_angle: false,
                shove: false
            }
        );
        assert!(matches!(
            p("route b.json -o c.json --from 1,2 --to 3,4 --any-angle").unwrap(),
            Command::Route {
                any_angle: true,
                shove: false,
                ..
            }
        ));
        assert!(p("route b.json -o c.json --from 1,2").is_err());
        assert!(p("route b.json --from 1,2 --to 3,4").is_err());
    }

    #[test]
    fn rejects_bad_command_lines_with_a_reason() {
        for bad in [
            "frobnicate",
            "sim",
            "sim a b",
            "sim a --bogus",
            "sim a --format xml",
            "sim a --analysis 0",
            "sim a --analysis x",
            "sim a --csv --json",
            "sim a -o",
            "erc",
            "erc a --nope",
            "netlist",
            "netlist a -o x -o y",
            "drc",
            "drc a --profile",
            "drc a --nope",
            "fill",
            "fill a",
            "fill a --out",
            "fill a -o b --nope",
            "fix",
            "fix a",
            "fix a -o b --nope",
            "fix a -o b --code",
            "route a -o b --from 1,2",
            "gerber a",
            "gerber --out d",
            "gerber a --out d --out e",
        ] {
            let e = p(bad).unwrap_err();
            assert!(!e.0.is_empty(), "{bad}");
        }
    }
}
