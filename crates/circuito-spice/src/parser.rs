// SPDX-License-Identifier: MIT OR Apache-2.0
//! The SPICE reader.
//!
//! Supported: the title line, comments (`*` at line start, `;` and ` $` inline), continuation lines
//! (`+`), case-insensitive input, SI suffixes, `.param` with `{expr}`, `.model`, `.subckt`/`.ends`
//! (parameters with `PARAMS: K=V`, no nested definitions), `.options`, `.temp`, `.op`, `.dc`, `.ac`, `.tran`, `.noise`, `.step`, `.meas`, `.tf`, `.four`, `.ic`, `.nodeset`,
//! `.end`, and elements R C L V I D E G F H K S Q M U X.
//!
//! `.print`, `.plot`, `.probe`, `.save` and `.width` are ignored
//! with a warning. `.include`, `.lib`, `.global` and other
//! unsupported commands are errors, never silently skipped. A netlist can never make this reader
//! open a file.

use crate::expr;
use circuito_core::behav::{self, BKind, Behavior, Expr, Op, VarRef};

use crate::poly;
use crate::res::{self, ResModel};
use circuito_core::netlist::{
    Analysis, Element, Model, ModelKind, MosGeometry, Netlist, NetlistError, Step, Subckt, Sweep,
    MAX_STEP_VALUES,
};
use circuito_core::source::Source;
use circuito_core::value::parse_value;
use std::collections::{BTreeMap, HashMap, HashSet};
use thiserror::Error;

/// Largest input accepted, in bytes.
pub const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
/// Longest logical line (after joining continuations), in bytes.
pub const MAX_LINE_BYTES: usize = 64 * 1024;
/// A `.step param` card: its line, the parameter's upper-case name and the values.
type ParamStep = (usize, String, Vec<f64>);

/// The most work a `.step param` may ask for: values times the netlist's size in bytes.
const MAX_STEP_PARAM_WORK: usize = 32 * 1024 * 1024;

/// Most `.param` definitions.
pub const MAX_PARAMS: usize = 10_000;

/// A reading error with the line it was found on.
#[derive(Debug, Clone, PartialEq, Error)]
#[error("{}", self.render())]
pub struct ParseError {
    /// 1-based line number; 0 when the error concerns the whole file.
    pub line: usize,
    /// What is wrong and, where possible, how to fix it.
    pub message: String,
}

impl ParseError {
    fn render(&self) -> String {
        if self.line == 0 {
            self.message.clone()
        } else {
            format!("line {}: {}", self.line, self.message)
        }
    }
}

/// Something worth telling the person that did not stop the reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// 1-based line number.
    pub line: usize,
    /// The message.
    pub message: String,
}

/// A successfully read netlist with the warnings produced on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    /// The netlist (validated).
    pub netlist: Netlist,
    /// Warnings in line order.
    pub warnings: Vec<Warning>,
}

fn err<T>(line: usize, message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        line,
        message: message.into(),
    })
}

#[derive(Clone)]
struct Logical {
    line: usize,
    text: String,
}

/// Join continuations, drop comments, keep line numbers.
fn logical_lines(text: &str) -> Result<(String, Vec<Logical>), ParseError> {
    let mut out: Vec<Logical> = Vec::new();
    let mut title = String::new();
    for (i, raw) in text.split('\n').enumerate() {
        let n = i + 1;
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if i == 0 {
            title = raw.trim().to_string();
            continue;
        }
        let trimmed = raw.trim_start();
        if trimmed.starts_with('*') || trimmed.is_empty() {
            continue;
        }
        // Inline comments: `;` anywhere, `$` at the start of a token (but `$?name` and `$&name`
        // are variables of a `.control` script).
        let mut cut = raw.len();
        let mut prev_ws = true;
        for (k, c) in raw.char_indices() {
            let variable = || {
                raw.get(k + 1..)
                    .is_some_and(|rest| rest.starts_with(['?', '&']))
            };
            if c == ';' || (c == '$' && prev_ws && !variable()) {
                cut = k;
                break;
            }
            prev_ws = c.is_whitespace();
        }
        let body = raw[..cut].trim();
        if body.is_empty() {
            continue;
        }
        if let Some(rest) = body.strip_prefix('+') {
            match out.last_mut() {
                Some(prev) => {
                    prev.text.push(' ');
                    prev.text.push_str(rest.trim());
                    if prev.text.len() > MAX_LINE_BYTES {
                        return err(prev.line, format!("the line (with its continuations) is longer than {MAX_LINE_BYTES} bytes"));
                    }
                }
                None => return err(n, "a continuation line `+` has nothing to continue"),
            }
            continue;
        }
        if body.len() > MAX_LINE_BYTES {
            return err(n, format!("the line is longer than {MAX_LINE_BYTES} bytes"));
        }
        out.push(Logical {
            line: n,
            text: body.to_string(),
        });
    }
    Ok((title, out))
}

/// Replace every `{expr}` by its value, using `params`.
/// ngspice writes an expression between single quotes (`'2*vcc'`); it means `{2*vcc}`. An odd
/// number of quotes is left alone.
fn quotes_to_braces(text: &str) -> std::borrow::Cow<'_, str> {
    let quotes = text.matches('\'').count();
    if quotes == 0 || !quotes.is_multiple_of(2) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut open = false;
    let out: String = text
        .chars()
        .map(|c| {
            if c == '\'' {
                open = !open;
                if open {
                    '{'
                } else {
                    '}'
                }
            } else {
                c
            }
        })
        .collect();
    std::borrow::Cow::Owned(out)
}

fn substitute(
    line: usize,
    text: &str,
    params: &BTreeMap<String, f64>,
    sites: &expr::Sites,
) -> Result<String, ParseError> {
    let text = &*quotes_to_braces(text);
    if !text.contains('{') && !text.contains('}') {
        return Ok(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut count = 0;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let mut depth = 1;
        let mut end = None;
        for (k, c) in after.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return err(line, "`{` has no matching `}`");
        };
        count += 1;
        if count > 1000 {
            return err(line, "more than 1000 {expressions} on one line");
        }
        let v = expr::evaluate(&after[..end], params, sites)
            .map_err(|m| ParseError { line, message: m })?;
        out.push_str(&format!("{v:e}"));
        rest = &after[end + 1..];
    }
    if rest.contains('}') {
        return err(line, "`}` has no matching `{`");
    }
    out.push_str(rest);
    Ok(out)
}

/// Split into tokens: `(`, `)` and `,` separate; `a = b` becomes `a=b`.
fn tokens(text: &str) -> Vec<String> {
    let spaced: String = text
        .chars()
        .map(|c| match c {
            '(' | ')' | ',' => ' ',
            _ => c,
        })
        .collect();
    let mut padded = String::with_capacity(spaced.len() + 8);
    for c in spaced.chars() {
        if c == '=' {
            padded.push_str(" = ");
        } else {
            padded.push(c);
        }
    }
    let raw: Vec<&str> = padded.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == "=" {
            // `a = b`, `a= b`, `a =b`: glue to the previous token and the next.
            let left = out.pop().unwrap_or_default();
            let right = raw.get(i + 1).copied().unwrap_or("");
            out.push(format!("{left}={right}"));
            i += 2;
        } else {
            out.push(raw[i].to_string());
            i += 1;
        }
    }
    out
}

fn split_kv(t: &str) -> Option<(String, &str)> {
    let (k, v) = t.split_once('=')?;
    if k.is_empty() {
        return None;
    }
    Some((k.to_uppercase(), v))
}

/// A `.subckt` that takes parameters: kept as text and read again, with the values of each
/// instance, when it is instantiated.
#[derive(Clone)]
struct SubcktDef {
    ports: Vec<String>,
    /// Parameter names (upper case) and their defaults, in the order given.
    defaults: Vec<(String, f64)>,
    body: Vec<Logical>,
    /// The line of the `.subckt` card.
    line: usize,
    used: bool,
}

/// Where the parameters of a `.subckt` header begin; its length when it has none.
fn params_start(toks: &[String]) -> usize {
    toks.iter()
        .skip(2)
        .position(|t| t.contains('=') || t.eq_ignore_ascii_case("params:"))
        .map_or(toks.len(), |i| i + 2)
}

fn first_word_is(text: &str, word: &str) -> bool {
    text.split_whitespace()
        .next()
        .is_some_and(|w| w.eq_ignore_ascii_case(word))
}

/// The names of the `.model` cards that are not inside a `.subckt`.
fn global_model_names(lines: &[Logical]) -> HashSet<String> {
    let mut inside = false;
    let mut names = HashSet::new();
    for l in lines {
        if first_word_is(&l.text, ".subckt") {
            inside = true;
        } else if first_word_is(&l.text, ".ends") {
            inside = false;
        } else if !inside && first_word_is(&l.text, ".model") {
            if let Some(name) = tokens(&l.text).get(1) {
                names.insert(name.to_uppercase());
            }
        }
    }
    names
}

/// The one temperature of the netlist in °C, for the predefined `VT`; `None` when it is swept
/// or written as an expression, and `VT` is then not defined.
fn fixed_temperature(lines: &[Logical]) -> Option<f64> {
    let mut t = Some(27.0);
    for l in lines {
        let toks = tokens(&l.text);
        let Some((card, args)) = toks.split_first() else {
            continue;
        };
        let card = card.to_ascii_lowercase();
        match card.as_str() {
            ".temp" if args.len() > 1 => return None,
            ".temp" => t = args.first().and_then(|x| parse_value(x).ok()),
            ".options" | ".option" | ".opt" => {
                if let Some((_, v)) = args
                    .iter()
                    .filter_map(|a| split_kv(a))
                    .find(|(k, _)| k == "TEMP")
                {
                    t = parse_value(v).ok();
                }
            }
            ".step" | ".dc" if args.iter().any(|a| a.eq_ignore_ascii_case("temp")) => return None,
            _ => {}
        }
    }
    t
}

/// The complete parametrised `.subckt`s of the text, the first of each name.
fn parametrised_definitions(lines: &[Logical]) -> HashMap<String, (usize, Vec<Logical>)> {
    let mut found = HashMap::new();
    let mut open: Option<(String, usize)> = None;
    for (i, l) in lines.iter().enumerate() {
        if first_word_is(&l.text, ".subckt") {
            let toks = tokens(&l.text);
            open = toks
                .get(1)
                .filter(|_| params_start(&toks) < toks.len())
                .map(|n| (n.to_uppercase(), i));
        } else if first_word_is(&l.text, ".ends") {
            if let Some((name, at)) = open.take() {
                let matches = l
                    .text
                    .split_whitespace()
                    .nth(1)
                    .is_none_or(|n| n.eq_ignore_ascii_case(&name));
                if let (true, Some(body)) = (matches, lines.get(at..i)) {
                    found.entry(name).or_insert((at, body.to_vec()));
                }
            }
        }
    }
    found
}

/// The name a subcircuit port called `GND` takes inside it.
const GND_PORT: &str = "GND_PORT";

/// A subcircuit port as it is named inside: `GND` there is that port, not ground.
fn port_name(port: &str) -> &str {
    if port.eq_ignore_ascii_case("gnd") {
        GND_PORT
    } else {
        port
    }
}

/// The `LEVEL`s the simulator has equations for: 1, and 3 for MOSFETs.
fn supported_level(kind: ModelKind, level: f64) -> bool {
    level == 1.0 || (level == 3.0 && matches!(kind, ModelKind::Nmos | ModelKind::Pmos))
}

fn unsupported_level(name: &str, kind: ModelKind, level: f64) -> String {
    let have = match kind {
        ModelKind::Nmos | ModelKind::Pmos => "levels 1 and 3",
        _ => "level 1",
    };
    format!(
        ".model {name}: only {have} of the {} model is supported (LEVEL={level})",
        kind.keyword()
    )
}

/// The older SPICE names of some model parameters, as PSpice still writes them.
fn canonical_param(kind: ModelKind, key: String) -> String {
    let new = match (kind, key.as_str()) {
        (ModelKind::Npn | ModelKind::Pnp, "VA") => "VAF",
        (ModelKind::Npn | ModelKind::Pnp, "VB") => "VAR",
        (ModelKind::Npn | ModelKind::Pnp, "PE") => "VJE",
        (ModelKind::Npn | ModelKind::Pnp, "ME") => "MJE",
        (ModelKind::Npn | ModelKind::Pnp, "PC") => "VJC",
        (ModelKind::Npn | ModelKind::Pnp, "MC") => "MJC",
        (ModelKind::Npn | ModelKind::Pnp, "IK") => "IKF",
        (ModelKind::Npn | ModelKind::Pnp, "NK") => "NKF",
        (ModelKind::D, "CJ0") => "CJO",
        _ => return key,
    };
    new.to_string()
}

/// Where the brace that opens `text` closes, if `text` opens with one.
fn closing_brace(text: &str) -> Option<usize> {
    if !text.starts_with('{') {
        return None;
    }
    let mut depth = 0usize;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The variable for `v`, adding it if the expression does not read it yet.
fn signal(vars: &mut Vec<VarRef>, v: VarRef) -> Result<Expr, String> {
    if let Some(i) = vars.iter().position(|x| *x == v) {
        return Ok(Expr::Var(i));
    }
    if vars.len() >= behav::MAX_VARS {
        return Err(format!(
            "a polynomial may read at most {} different signals",
            behav::MAX_VARS
        ));
    }
    vars.push(v);
    Ok(Expr::Var(vars.len() - 1))
}

/// Most parameters one `.subckt` may take, and most circuits made from parametrised ones.
const MAX_SUBCKT_PARAMS: usize = 64;
/// How many times `.param`s that use later ones are tried again.
const PARAM_PASSES: usize = 8;
/// Boltzmann's constant over the elementary charge (both exact in the SI), in V/K.
const K_OVER_Q: f64 = 1.380_649e-23 / 1.602_176_634e-19;
/// The deepest that parametrised instances may sit inside each other.
const MAX_SUBCKT_NESTING: usize = 32;
const MAX_SPECIALISED: usize = 1024;

struct Reader {
    nl: Netlist,
    /// Subcircuits with parameters, by upper-case name.
    defs: HashMap<String, SubcktDef>,
    /// The parametrised `.subckt` being collected, up to its `.ends`.
    capture: Option<(String, SubcktDef)>,
    /// Parametrised `.subckt`s of the text by name, for instances above them: the index of the
    /// header line, and the header with its body.
    later: HashMap<String, (usize, Vec<Logical>)>,
    /// Header lines of definitions already read that way.
    early: HashSet<usize>,
    /// How many parametrised instances are being expanded inside each other.
    depth: usize,
    /// Which random call of the text is being evaluated (see `expr`).
    sites: expr::Sites,
    /// Circuits already made from a definition: name and parameter values to the new name.
    specialised: HashMap<String, String>,
    warnings: Vec<Warning>,
    params: BTreeMap<String, f64>,
    /// User functions from `.func`: upper-case name to (argument names, body text).
    funcs: BTreeMap<String, (Vec<String>, String)>,
    models: HashMap<String, ModelKind>,
    element_lines: HashMap<String, usize>,
    /// PSpice resistor models, by upper-case name. Read before anything else, because vendors
    /// use them above their `.model` card.
    res_models: HashMap<String, ResModel>,
    /// The resistors whose model changes with temperature or sets their own: line, name, model.
    res_temperature: Vec<(usize, String, ResModel)>,
    current: Option<(Subckt, usize)>,
    /// The `.model` cards of the open `.subckt`, named when it closes.
    local_models: Vec<(usize, Model)>,
    /// The names of the `.model` cards outside every `.subckt`, wherever they are.
    global_models: HashSet<String>,
    /// Whether the open `.subckt` has a port called `GND`, which inside it is that port and not
    /// ground, as PSpice has it.
    gnd_port: bool,
    /// The parameters as they were before the first `.param` of the open `.subckt`: those
    /// definitions are local to it and are put back at `.ends`.
    scope_saved: Option<BTreeMap<String, f64>>,
    ended: bool,
    /// Values that replace the definitions of these parameters (a `.step param` run).
    overrides: BTreeMap<String, f64>,
    /// Reading one circuit of a `.step param`: the card itself is skipped.
    variant_mode: bool,
    /// The line and parameter name of a `.step param` card.
    param_step: Option<ParamStep>,
    /// Inside an ngspice `.control` block: the line it opened on and the commands that were not
    /// run.
    control: Option<Control>,
}

/// What is known about the `.control` block being read.
struct Control {
    line: usize,
    ignored: Vec<String>,
    /// Inside `if $?batchmode`.
    batch_if: Option<BatchIf>,
}

/// Where an `if $?batchmode ... else ... end` stands.
enum BatchIf {
    /// The branch that runs in batch mode, which is how a netlist is read here.
    Then,
    /// The branch for interactive runs, with the number of blocks open inside it.
    Else(usize),
}

/// Commands of an ngspice `.control` script that only show, save or set up output: dropping them
/// changes nothing about what is simulated.
const CONTROL_IGNORED: [&str; 24] = [
    "plot", "print", "wrdata", "write", "echo", "quit", "exit", "display", "hardcopy", "gnuplot",
    "save", "destroy", "remcirc", "rusage", "listing", "setplot", "settype", "unset", "set", "let",
    "status", "version", "edit", "strcmp",
];

/// Analysis commands of a `.control` script that mean the same as the card of that name.
const CONTROL_ANALYSES: [&str; 7] = ["op", "dc", "ac", "tran", "noise", "tf", "pz"];

/// What the expression reader sees of the netlist being read.
struct RScope<'a> {
    r: &'a mut Reader,
    line: usize,
}

impl behav::Scope for RScope<'_> {
    fn node(&mut self, name: &str) -> Result<circuito_core::netlist::NodeId, String> {
        self.r.node(self.line, name).map_err(|e| e.message)
    }
    fn param(&self, name: &str) -> Option<f64> {
        self.r.params.get(name).copied()
    }
    fn function(&self, name: &str) -> Option<(Vec<String>, String)> {
        self.r.funcs.get(name).cloned()
    }
}

impl Reader {
    fn warn(&mut self, line: usize, message: impl Into<String>) {
        self.warnings.push(Warning {
            line,
            message: message.into(),
        });
    }

    fn value(&self, line: usize, who: &str, what: &str, tok: &str) -> Result<f64, ParseError> {
        parse_value(tok).map_err(|e| ParseError {
            line,
            message: format!("{who}: {what}: {e}"),
        })
    }

    fn node(
        &mut self,
        line: usize,
        tok: &str,
    ) -> Result<circuito_core::netlist::NodeId, ParseError> {
        let tok = if self.current.is_some() && self.gnd_port && tok.eq_ignore_ascii_case("gnd") {
            GND_PORT
        } else {
            tok
        };
        let r = match &mut self.current {
            Some((s, _)) => s.nodes.intern(tok),
            None => self.nl.node(tok),
        };
        r.map_err(|e| ParseError {
            line,
            message: e.to_string(),
        })
    }

    /// Start collecting the body of a subcircuit.
    fn open_subckt(&mut self, line: usize, name: &str, ports: &[&str]) -> Result<(), ParseError> {
        self.gnd_port = ports.iter().any(|p| p.eq_ignore_ascii_case("gnd"));
        let ports: Vec<&str> = ports.iter().map(|p| port_name(p)).collect();
        let s = Subckt::new(name, &ports).map_err(|e| ParseError {
            line,
            message: e.to_string(),
        })?;
        self.current = Some((s, line));
        Ok(())
    }

    /// Add a collected subcircuit with its models. A model is visible to the whole netlist by
    /// its own name; when that name already means something else, the subcircuit's takes
    /// `NAME__SUBCKT` and its elements follow.
    fn close_subckt(&mut self, mut s: Subckt, line: usize) -> Result<(), ParseError> {
        self.gnd_port = false;
        for (at, mut m) in std::mem::take(&mut self.local_models) {
            let old = self.nl.models.get(&m.name);
            match old {
                Some(old) if *old == m => continue,
                _ if old.is_some() || self.global_models.contains(&m.name) => {
                    let name = format!("{}__{}", m.name, s.name);
                    for e in &mut s.elements {
                        match e {
                            Element::Diode { model, .. }
                            | Element::Bjt { model, .. }
                            | Element::Mosfet { model, .. }
                            | Element::Switch { model, .. }
                            | Element::OpAmp { model, .. }
                                if model.eq_ignore_ascii_case(&m.name) =>
                            {
                                model.clone_from(&name);
                            }
                            _ => {}
                        }
                    }
                    m.name = name;
                }
                _ => {}
            }
            // The same subcircuit read again for other parameters brings the same models.
            if self.nl.models.get(&m.name) == Some(&m) {
                continue;
            }
            self.nl.add_model(m).map_err(|e| ParseError {
                line: at,
                message: e.to_string(),
            })?;
        }
        self.nl.add_subckt(s).map_err(|e| ParseError {
            line,
            message: e.to_string(),
        })
    }

    /// The model called `name` as seen from here.
    fn find_model(&self, name: &str) -> Option<&Model> {
        self.local_models
            .iter()
            .map(|(_, m)| m)
            .find(|m| m.name == name)
            .or_else(|| self.nl.models.get(name))
    }

    /// Resistor models are only exact at 27 degrees: refuse a temperature coefficient anywhere
    /// else, and say what else is not simulated.
    fn resistor_temperatures(&mut self) -> Result<(), ParseError> {
        let elsewhere = self.nl.options.get("TEMP").is_some_and(|t| *t != 27.0)
            || self
                .nl
                .step
                .as_ref()
                .is_some_and(|s| s.target == "TEMP" && s.values.iter().any(|t| *t != 27.0));
        for (line, name, m) in std::mem::take(&mut self.res_temperature) {
            if m.varies && elsewhere {
                return err(
                    line,
                    format!("{name}: its model has a temperature coefficient, which is only simulated at 27 degrees"),
                );
            }
            if m.varies {
                self.warn(
                    line,
                    format!("{name}: the temperature coefficient of its model is not applied; the value is the one at 27 degrees"),
                );
            }
            if m.own_temperature {
                self.warn(
                    line,
                    format!("{name}: its model gives it a temperature of its own; noise analysis uses the circuit's"),
                );
            }
        }
        Ok(())
    }

    fn add(&mut self, line: usize, e: Element) -> Result<(), ParseError> {
        let name = e.name().to_uppercase();
        let r = match &mut self.current {
            Some((s, _)) => s.add(e),
            None => self.nl.add(e),
        };
        r.map_err(|er| ParseError {
            line,
            message: er.to_string(),
        })?;
        if self.current.is_none() {
            self.element_lines.insert(name, line);
        }
        Ok(())
    }

    /// `.subckt NAME ports... [params:] K=V ...`: start collecting the body as text.
    fn subckt_with_params(
        &mut self,
        line: usize,
        toks: &[String],
        split: usize,
    ) -> Result<(), ParseError> {
        let name = toks[1].to_uppercase();
        if self.nl.subckts.contains_key(&name) || self.defs.contains_key(&name) {
            return err(line, format!(".subckt {name} is defined twice"));
        }
        let mut defaults: Vec<(String, f64)> = Vec::new();
        for t in &toks[split..] {
            if t.eq_ignore_ascii_case("params:") {
                continue;
            }
            let Some((k, v)) = split_kv(t) else {
                return err(
                    line,
                    format!(".subckt {name}: expected `NAME=value` after the ports, found `{t}`"),
                );
            };
            if !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || k.chars().next().is_some_and(|c| c.is_ascii_digit())
            {
                return err(line, format!(".subckt {name}: `{k}` is not a valid parameter name (letters, digits and _, not starting with a digit)"));
            }
            if defaults.iter().any(|(n, _)| *n == k) {
                return err(
                    line,
                    format!(".subckt {name}: parameter {k} is given twice"),
                );
            }
            if defaults.len() >= MAX_SUBCKT_PARAMS {
                return err(
                    line,
                    format!(".subckt {name}: more than {MAX_SUBCKT_PARAMS} parameters"),
                );
            }
            let x = self.value(line, ".subckt", &k, v)?;
            defaults.push((k, x));
        }
        let ports: Vec<String> = toks[2..split].to_vec();
        // Check the ports now, as an ordinary definition would.
        let refs: Vec<&str> = ports.iter().map(|p| port_name(p)).collect();
        Subckt::new(&name, &refs).map_err(|e| ParseError {
            line,
            message: e.to_string(),
        })?;
        self.capture = Some((
            name,
            SubcktDef {
                ports,
                defaults,
                body: Vec::new(),
                line,
                used: false,
            },
        ));
        Ok(())
    }

    /// The circuit of a parametrised `.subckt` for one set of values: the body is read again with
    /// the parameters in scope (so `{expr}` inside it can use them) and added as an ordinary
    /// subcircuit. Instances with the same values share it.
    fn specialise(
        &mut self,
        line: usize,
        inst: &str,
        sub: &str,
        given: &[(String, &str)],
    ) -> Result<String, ParseError> {
        let up = sub.to_uppercase();
        if self.depth >= MAX_SUBCKT_NESTING {
            return err(
                line,
                format!("{inst}: subcircuits are nested more than {MAX_SUBCKT_NESTING} deep (does `{sub}` contain itself?)"),
            );
        }
        let Some(def) = self.defs.get(&up).cloned() else {
            return err(line, format!("{inst}: unknown subcircuit `{sub}`"));
        };
        let mut values = def.defaults.clone();
        for (k, v) in given {
            let x = self.value(line, inst, k, v)?;
            match values.iter_mut().find(|(n, _)| n == k) {
                Some(slot) => slot.1 = x,
                None => {
                    let known: Vec<&str> = def.defaults.iter().map(|(n, _)| n.as_str()).collect();
                    return err(
                        line,
                        format!(
                            "{inst}: `{sub}` has no parameter {k} (it has: {})",
                            known.join(", ")
                        ),
                    );
                }
            }
        }
        let mut key = up.clone();
        for (_, v) in &values {
            key.push_str(&format!(":{:016x}", v.to_bits()));
        }
        if let Some(name) = self.specialised.get(&key) {
            return Ok(name.clone());
        }
        if self.specialised.len() >= MAX_SPECIALISED {
            return err(
                line,
                format!("more than {MAX_SPECIALISED} different parameter sets of subcircuits; use fewer"),
            );
        }
        let mut n = self.specialised.len() + 1;
        let name = loop {
            let candidate = format!("{up}_{n}");
            if !self.nl.subckts.contains_key(&candidate) && !self.defs.contains_key(&candidate) {
                break candidate;
            }
            n += 1;
        };
        // Instances may sit inside another `.subckt`: put that one aside while this is read.
        let outer = self.params.clone();
        let parent = self.current.take();
        let parent_models = std::mem::take(&mut self.local_models);
        let parent_gnd = self.gnd_port;
        let parent_saved = self.scope_saved.take();
        let mut scope = parent_saved.clone().unwrap_or_else(|| outer.clone());
        for (k, v) in &values {
            scope.insert(k.clone(), *v);
        }
        self.depth += 1;
        self.expand(line, inst, &name, &up, &def, scope)?;
        self.depth -= 1;
        self.params = outer;
        self.current = parent;
        self.local_models = parent_models;
        self.gnd_port = parent_gnd;
        self.scope_saved = parent_saved;
        self.specialised.insert(key, name.clone());
        Ok(name)
    }

    /// Read the body of a parametrised definition into a subcircuit called `name`, with `scope`
    /// as its parameters.
    fn expand(
        &mut self,
        line: usize,
        inst: &str,
        name: &str,
        up: &str,
        def: &SubcktDef,
        scope: BTreeMap<String, f64>,
    ) -> Result<(), ParseError> {
        let ports: Vec<&str> = def.ports.iter().map(String::as_str).collect();
        self.open_subckt(line, name, &ports)?;
        self.scope_saved = Some(scope.clone());
        self.params = scope;
        if let Some(d) = self.defs.get_mut(up) {
            d.used = true;
        }
        // A body's `.param`s may use later ones of the same body.
        let local: Vec<&Logical> = def
            .body
            .iter()
            .filter(|l| first_word_is(&l.text, ".param") || first_word_is(&l.text, ".params"))
            .collect();
        self.seed(local);
        for l in &def.body {
            if self.signal_card(l.line, &l.text)? {
                continue;
            }
            let is_param = l
                .text
                .get(..6)
                .is_some_and(|p| p.eq_ignore_ascii_case(".param"));
            let text = if is_param {
                l.text.clone()
            } else {
                substitute(l.line, &l.text, &self.params, &self.sites)?
            };
            let toks = tokens(&text);
            let Some(first) = toks.first() else { continue };
            if first.starts_with('.') {
                self.dot(l.line, &text, &toks)?;
            } else {
                self.element(l.line, &toks)?;
            }
        }
        let Some((s, _)) = self.current.take() else {
            return err(
                line,
                format!("{inst}: the body of `{up}` closed the subcircuit early"),
            );
        };
        self.close_subckt(s, line)
    }

    /// Read a definition that an instance names before the main pass has reached it.
    fn define_ahead(&mut self, up: &str) -> Result<(), ParseError> {
        if self.defs.contains_key(up) {
            return Ok(());
        }
        let Some((at, lines)) = self.later.remove(up) else {
            return Ok(());
        };
        let Some((head, body)) = lines.split_first() else {
            return Ok(());
        };
        let globals = self.scope_saved.as_ref().unwrap_or(&self.params);
        let text = substitute(head.line, &head.text, globals, &self.sites)?;
        let toks = tokens(&text);
        self.subckt_with_params(head.line, &toks, params_start(&toks))?;
        if let Some((name, mut def)) = self.capture.take() {
            def.body = body.to_vec();
            self.defs.insert(name, def);
        }
        self.early.insert(at);
        Ok(())
    }

    /// Cards whose expressions read signals (`V(node)`, `I(source)`): `B` sources, `E`/`G` with
    /// `VALUE=` or `TABLE`, and `.func`. They are read from the raw text, because a `{...}`
    /// holding a signal is not a number that can be worked out before the circuit is known.
    /// Returns whether the line was one of them.
    fn signal_card(&mut self, line: usize, text: &str) -> Result<bool, ParseError> {
        let t = text.trim_start();
        let lower = t.to_ascii_lowercase();
        if lower.starts_with(".func")
            && lower
                .get(5..)
                .is_some_and(|r| r.starts_with(char::is_whitespace))
        {
            self.func_card(line, t.get(5..).unwrap_or(""))?;
            return Ok(true);
        }
        let first = lower.chars().next().unwrap_or(' ');
        let words: Vec<&str> = t.split_whitespace().collect();
        let is_signal = match first {
            'b' => true,
            'e'..='h' => words.get(3).is_some_and(|w| {
                let w = w.to_ascii_lowercase();
                ["value", "vol", "cur", "table"]
                    .iter()
                    .any(|k| w.starts_with(k))
            }),
            _ => false,
        };
        if !is_signal {
            return Ok(false);
        }
        self.behavioral(line, t, first)?;
        Ok(true)
    }

    /// `.func name(a, b) {expression}`.
    fn func_card(&mut self, line: usize, rest: &str) -> Result<(), ParseError> {
        let rest = rest.trim();
        let Some(open) = rest.find('(') else {
            return err(line, ".func needs `name(arguments) body`");
        };
        let name = rest.get(..open).unwrap_or("").trim().to_uppercase();
        let Some(close) = rest.find(')') else {
            return err(line, ".func: `(` has no matching `)`");
        };
        let valid = |s: &str| {
            !s.is_empty()
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !s.starts_with(|c: char| c.is_ascii_digit())
        };
        if !valid(&name) {
            return err(
                line,
                format!(".func: `{name}` is not a valid function name"),
            );
        }
        let args: Vec<String> = rest
            .get(open + 1..close)
            .unwrap_or("")
            .split(',')
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect();
        if let Some(bad) = args.iter().find(|a| !valid(a)) {
            return err(
                line,
                format!(".func {name}: `{bad}` is not a valid argument name"),
            );
        }
        let body = rest.get(close + 1..).unwrap_or("").trim();
        let body = body.strip_prefix('=').unwrap_or(body).trim();
        if body.is_empty() {
            return err(line, format!(".func {name} has no body"));
        }
        if self.funcs.len() >= 1000 {
            return err(line, "more than 1000 .func definitions");
        }
        // Read the body once now, with its arguments as plain numbers, so a mistake is reported
        // on this line and not where the function is first used.
        let probe: BTreeMap<String, f64> = args.iter().map(|a| (a.to_uppercase(), 1.0)).collect();
        let lower_body = body.to_ascii_lowercase();
        let reads_signals = lower_body.contains("v(") || lower_body.contains("i(");
        let mut with_args = self.params.clone();
        with_args.extend(probe);
        let saved = std::mem::replace(&mut self.params, with_args);
        // A body that reads signals would create nodes while being tried: it is read at use.
        let checked = if reads_signals {
            Ok((behav::Expr::Num(0.0), Vec::new()))
        } else {
            let mut scope = RScope { r: self, line };
            behav::parse(body, &mut scope)
        };
        self.params = saved;
        if let Err(m) = checked {
            if !m.contains("unknown name") {
                return err(line, format!(".func {name}: {m}"));
            }
        }
        self.funcs.insert(name, (args, body.to_string()));
        Ok(())
    }

    /// `Bname n+ n- V=expr`, `Bname n+ n- I=expr`, `Ename n+ n- VALUE=expr`,
    /// `Gname n+ n- VALUE=expr` and `E`/`G` with `TABLE expr = (x,y) ...`.
    fn behavioral(&mut self, line: usize, text: &str, letter: char) -> Result<(), ParseError> {
        let mut rest = text.trim_start();
        let mut head = [""; 3];
        for slot in head.iter_mut() {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            *slot = rest.get(..end).unwrap_or("");
            rest = rest.get(end..).unwrap_or("").trim_start();
        }
        let [name, na, nb] = head;
        let name = name.to_string();
        if nb.is_empty() {
            return err(
                line,
                format!("{name}: too few fields; expected `{name} n+ n- V=expression`"),
            );
        }
        let (p, n) = (self.node(line, na)?, self.node(line, nb)?);
        let lower = rest.to_ascii_lowercase();
        let (kind, body, table) = match letter {
            'b' => {
                let k = match lower.chars().next() {
                    Some('v') => BKind::Voltage,
                    Some('i') => BKind::Current,
                    _ => {
                        return err(
                            line,
                            format!("{name}: expected `V=expression` or `I=expression`"),
                        )
                    }
                };
                let after = rest.get(1..).unwrap_or("").trim_start();
                let Some(expr) = after.strip_prefix('=') else {
                    return err(
                        line,
                        format!(
                            "{name}: expected `=` after `{}`",
                            rest.get(..1).unwrap_or("")
                        ),
                    );
                };
                (k, expr.trim().to_string(), false)
            }
            _ => {
                // `F` and `H` only come here as the writer prints a polynomial one.
                let kind = if letter == 'e' || letter == 'h' {
                    BKind::Voltage
                } else {
                    BKind::Current
                };
                if lower.starts_with("table") {
                    (kind, rest.get(5..).unwrap_or("").trim().to_string(), true)
                } else {
                    let word_end = lower
                        .find(|c: char| c == '=' || c.is_whitespace())
                        .unwrap_or(lower.len());
                    let after = rest.get(word_end..).unwrap_or("").trim_start();
                    // PSpice also writes `VALUE {expression}`, with no `=`.
                    let Some(expr) = after
                        .strip_prefix('=')
                        .or_else(|| after.starts_with('{').then_some(after))
                    else {
                        return err(line, format!("{name}: expected `VALUE=expression`"));
                    };
                    (kind, expr.trim().to_string(), false)
                }
            }
        };
        let (body, tc) = if table { (body, None) } else { split_tc(&body) };
        let body = match tc {
            // ngspice scales a behavioural source by 1 + tc1*dT + tc2*dT^2 from 27 degrees C.
            Some((t1, t2)) => format!("({body})*(1+({t1})*(temper-27)+({t2})*(temper-27)**2)"),
            None => body,
        };
        if body.is_empty() {
            return err(line, format!("{name}: the expression is empty"));
        }
        let parsed = if table {
            self.table_card(&body)
        } else {
            let mut scope = RScope { r: self, line };
            behav::parse(&body, &mut scope)
        }
        .map_err(|m| ParseError {
            line,
            message: format!("{name}: {m}"),
        })?;
        let (expr, vars) = parsed;
        self.add(
            line,
            Element::Behavioral {
                name,
                p,
                n,
                behavior: Behavior { kind, expr, vars },
            },
        )
    }

    /// `expr = (x1, y1) (x2, y2) ...` after `TABLE`; PSpice also writes `{expr} ((x1, y1) ...)`
    /// with no `=`.
    fn table_card(&mut self, body: &str) -> Result<(behav::Expr, Vec<behav::VarRef>), String> {
        let (head, points) = match closing_brace(body) {
            Some(end) => {
                let points = body.get(end + 1..).unwrap_or("").trim_start();
                (
                    body.get(..=end).unwrap_or(""),
                    points.strip_prefix('=').unwrap_or(points),
                )
            }
            None => {
                let Some(eq) = body.rfind('=') else {
                    return Err("TABLE needs `expression = (x1, y1) (x2, y2) ...`".to_string());
                };
                let (head, points) = body.split_at(eq);
                (head, points.get(1..).unwrap_or(""))
            }
        };
        let mut nums = Vec::new();
        for w in points
            .split(|c: char| c == '(' || c == ')' || c == ',' || c.is_whitespace())
            .filter(|w| !w.is_empty())
        {
            nums.push(parse_value(w).map_err(|e| format!("TABLE point `{w}`: {e}"))?);
        }
        if nums.is_empty() || nums.len() % 2 != 0 {
            return Err("TABLE needs pairs `(x, y)`".to_string());
        }
        let pts: Vec<(f64, f64)> = nums
            .chunks(2)
            .map(|c| (c[0], *c.get(1).unwrap_or(&0.0)))
            .collect();
        let mut scope = RScope { r: self, line: 0 };
        let (x, vars) = behav::parse(head, &mut scope)?;
        Ok((behav::table(x, pts)?, vars))
    }

    /// `E|G name n+ n- POLY(n) nc+ nc- ... coefficients` and
    /// `F|H name n+ n- POLY(n) Vcontrol ... coefficients` (`toks` has lost the parentheses).
    fn polynomial(
        &mut self,
        line: usize,
        letter: char,
        name: &str,
        toks: &[String],
    ) -> Result<(), ParseError> {
        let fail = |message: String| ParseError {
            line,
            message: format!("{name}: {message}"),
        };
        let by_voltage = matches!(letter, 'E' | 'G');
        let dimensions = toks
            .get(4)
            .and_then(|t| t.parse::<usize>().ok())
            .filter(|d| (1..=poly::MAX_DIMENSIONS).contains(d))
            .ok_or_else(|| {
                fail(format!(
                    "POLY needs its number of controlling signals, 1 to {}",
                    poly::MAX_DIMENSIONS
                ))
            })?;
        let per_signal = if by_voltage { 2 } else { 1 };
        let first_coefficient = 5 + dimensions * per_signal;
        let controls = toks.get(5..first_coefficient).ok_or_else(|| {
            fail(format!(
                "POLY({dimensions}) needs {} {} before the coefficients",
                dimensions * per_signal,
                if by_voltage {
                    "control nodes"
                } else {
                    "controlling sources"
                }
            ))
        })?;
        let mut coefficients = Vec::new();
        for t in toks.get(first_coefficient..).unwrap_or(&[]) {
            if let Some((k, _)) = split_kv(t) {
                self.warn(line, format!("{name}: parameter {k} is ignored"));
                continue;
            }
            if coefficients.len() == poly::MAX_COEFFICIENTS {
                return Err(fail(format!(
                    "more than {} coefficients",
                    poly::MAX_COEFFICIENTS
                )));
            }
            let c = self.value(line, name, "coefficient", t)?;
            if !c.is_finite() {
                return Err(fail(format!("the coefficient `{t}` is not finite")));
            }
            coefficients.push(c);
        }
        if coefficients.is_empty() {
            return Err(fail("POLY needs at least one coefficient".to_string()));
        }
        // SPICE2: one dimension and one coefficient is a plain gain.
        if dimensions == 1 && coefficients.len() == 1 {
            self.warn(line, format!("{name}: the only coefficient of POLY(1) is read as the gain, as SPICE2 does; ngspice reads it as a constant"));
            coefficients.insert(0, 0.0);
        }

        let n = |i: usize| toks.get(i).map(String::as_str).unwrap_or("");
        let (p, q) = (self.node(line, n(1))?, self.node(line, n(2))?);
        let mut vars: Vec<VarRef> = Vec::new();
        let mut signals: Vec<Option<Expr>> = vec![None; dimensions];
        let mut terms = Vec::new();
        let constant = coefficients.first().copied().unwrap_or(0.0);
        if constant != 0.0 {
            terms.push(poly::number(constant));
        }
        let rest = coefficients.get(1..).unwrap_or(&[]);
        for (c, monomial) in rest.iter().zip(poly::monomials(dimensions, rest.len())) {
            if *c == 0.0 {
                continue;
            }
            let mut factors = Vec::with_capacity(monomial.len() + 1);
            if *c != 1.0 {
                factors.push(poly::number(*c));
            }
            // Signals are read on their first use, in the order they appear, which is the order
            // reading the written expression back meets them.
            for i in monomial {
                let known = signals.get(i).and_then(Clone::clone);
                let expr = match known {
                    Some(e) => e,
                    None => {
                        let e = if by_voltage {
                            let plus = controls.get(2 * i).map(String::as_str).unwrap_or("");
                            let minus = controls.get(2 * i + 1).map(String::as_str).unwrap_or("");
                            self.voltage_between(line, &mut vars, plus, minus)?
                        } else {
                            let source = controls
                                .get(i)
                                .map_or_else(String::new, |s| s.to_uppercase());
                            signal(&mut vars, VarRef::Current(source)).map_err(fail)?
                        };
                        if let Some(slot) = signals.get_mut(i) {
                            *slot = Some(e.clone());
                        }
                        e
                    }
                };
                factors.push(expr);
            }
            terms.push(poly::balanced(factors, Op::Mul));
        }
        let expr = poly::balanced(terms, Op::Add);
        let kind = if matches!(letter, 'E' | 'H') {
            BKind::Voltage
        } else {
            BKind::Current
        };
        // The line it is written back as must be one the expression reader takes.
        let text = expr.to_text(&|_| "V(a_node_name)".to_string());
        if text.len() > behav::MAX_LEN {
            return Err(fail("the polynomial is too long".to_string()));
        }
        self.add(
            line,
            Element::Behavioral {
                name: name.to_string(),
                p,
                n: q,
                behavior: Behavior { kind, expr, vars },
            },
        )
    }

    /// `V(plus) - V(minus)` as the expression reader builds it: a grounded node is zero.
    fn voltage_between(
        &mut self,
        line: usize,
        vars: &mut Vec<VarRef>,
        plus: &str,
        minus: &str,
    ) -> Result<Expr, ParseError> {
        let mut read = |me: &mut Reader, node: &str| -> Result<Expr, ParseError> {
            let id = me.node(line, node)?;
            if id.is_ground() {
                return Ok(Expr::Num(0.0));
            }
            signal(vars, VarRef::Node(id)).map_err(|message| ParseError { line, message })
        };
        let a = read(self, plus)?;
        let minus_is_ground = self.node(line, minus)?.is_ground();
        if minus_is_ground {
            return Ok(a);
        }
        let b = read(self, minus)?;
        Ok(Expr::Bin(Op::Sub, Box::new(a), Box::new(b)))
    }

    fn element(&mut self, line: usize, toks: &[String]) -> Result<(), ParseError> {
        let name = toks[0].clone();
        let letter = name
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or(' ');
        let need = |n: usize, usage: &str| -> Result<(), ParseError> {
            if toks.len() < n {
                err(line, format!("{name}: too few fields; expected `{usage}`"))
            } else {
                Ok(())
            }
        };
        // Split trailing key=value fields from positional ones.
        let positional: Vec<&String> = toks[1..].iter().filter(|t| !t.contains('=')).collect();
        let kvs: Vec<(String, &str)> = toks[1..].iter().filter_map(|t| split_kv(t)).collect();
        let kv_unknown = |me: &mut Reader, allowed: &[&str]| {
            for (k, _) in &kvs {
                if !allowed.contains(&k.as_str()) {
                    me.warn(line, format!("{name}: parameter {k} is ignored"));
                }
            }
        };
        match letter {
            'R' => {
                need(4, "Rname n1 n2 value")?;
                let (a, b) = (self.node(line, &toks[1])?, self.node(line, &toks[2])?);
                // `Rname n1 n2 MODEL value` takes its scale from a resistor model.
                let model = (toks.len() > 4)
                    .then(|| self.res_models.get(&toks[3].to_uppercase()).copied())
                    .flatten();
                let at = if model.is_some() { 4 } else { 3 };
                let mut value = self.value(line, &name, "resistance", &toks[at])?;
                if let Some(m) = model {
                    value *= m.r;
                    if m.varies || m.own_temperature {
                        self.res_temperature.push((line, name.clone(), m));
                    }
                }
                kv_unknown(self, &[]);
                self.add(line, Element::Resistor { name, a, b, value })
            }
            'C' | 'L' => {
                need(4, "name n1 n2 value [IC=x]")?;
                let (a, b) = (self.node(line, &toks[1])?, self.node(line, &toks[2])?);
                let what = if letter == 'C' { "capacitance" } else { "inductance" };
                let value = self.value(line, &name, what, &toks[3])?;
                let mut ic = None;
                for (k, v) in &kvs {
                    if k == "IC" {
                        ic = Some(self.value(line, &name, "IC", v)?);
                    }
                }
                kv_unknown(self, &["IC"]);
                if letter == 'C' {
                    self.add(line, Element::Capacitor { name, a, b, value, ic })
                } else {
                    self.add(line, Element::Inductor { name, a, b, value, ic })
                }
            }
            'V' | 'I' => {
                need(3, "name n+ n- value")?;
                let (p, n) = (self.node(line, &toks[1])?, self.node(line, &toks[2])?);
                if toks.len() < 4 {
                    return err(line, format!("{name}: a source needs a value, for example `{name} {} {} DC 5`", toks[1], toks[2]));
                }
                let spec = toks[3..].join(" ");
                let source = Source::parse(&spec).map_err(|e| ParseError { line, message: format!("{name}: {e}") })?;
                if source.wave.as_ref().is_some_and(circuito_core::source::Waveform::pulse_is_cut_by_period) {
                    self.warn(line, format!("{name}: the PULSE period is shorter than rise + width + fall; the pulse is cut off at the period and starts over"));
                }
                if letter == 'V' {
                    self.add(line, Element::VSource { name, p, n, source })
                } else {
                    self.add(line, Element::ISource { name, p, n, source })
                }
            }
            'D' => {
                need(4, "Dname anode cathode model [area]")?;
                let (an, ca) = (self.node(line, &toks[1])?, self.node(line, &toks[2])?);
                let model = toks[3].clone();
                let mut area = 1.0;
                if let Some(t) = positional.get(3) {
                    area = self.value(line, &name, "area", t)?;
                }
                for (k, v) in &kvs {
                    if k == "AREA" {
                        area = self.value(line, &name, "AREA", v)?;
                    }
                }
                kv_unknown(self, &["AREA"]);
                self.add(line, Element::Diode { name, anode: an, cathode: ca, model, area })
            }
            'E'..='H' if toks.get(3).is_some_and(|t| t.eq_ignore_ascii_case("POLY")) => {
                self.polynomial(line, letter, &name, toks)
            }
            'E' | 'G' => {
                need(6, "name n+ n- nc+ nc- value")?;
                let n = [self.node(line, &toks[1])?, self.node(line, &toks[2])?, self.node(line, &toks[3])?, self.node(line, &toks[4])?];
                let v = self.value(line, &name, "gain", &toks[5])?;
                if letter == 'E' {
                    self.add(line, Element::Vcvs { name, p: n[0], n: n[1], cp: n[2], cn: n[3], gain: v })
                } else {
                    self.add(line, Element::Vccs { name, p: n[0], n: n[1], cp: n[2], cn: n[3], gm: v })
                }
            }
            'F' | 'H' => {
                need(5, "name n+ n- Vcontrol value")?;
                let (p, n) = (self.node(line, &toks[1])?, self.node(line, &toks[2])?);
                let control = toks[3].to_uppercase();
                let v = self.value(line, &name, "gain", &toks[4])?;
                if letter == 'F' {
                    self.add(line, Element::Cccs { name, p, n, control, gain: v })
                } else {
                    self.add(line, Element::Ccvs { name, p, n, control, rm: v })
                }
            }
            'K' => {
                need(4, "Kname L1 L2 k")?;
                let k = self.value(line, &name, "coupling", &toks[3])?;
                self.add(line, Element::Mutual { name, l1: toks[1].to_uppercase(), l2: toks[2].to_uppercase(), k })
            }
            'S' => {
                need(6, "Sname n+ n- nc+ nc- model")?;
                let n = [self.node(line, &toks[1])?, self.node(line, &toks[2])?, self.node(line, &toks[3])?, self.node(line, &toks[4])?];
                if toks.len() > 6 {
                    self.warn(line, format!("{name}: the initial state `{}` is ignored; the switch starts from its control voltage", toks[6]));
                }
                self.add(line, Element::Switch { name, p: n[0], n: n[1], cp: n[2], cn: n[3], model: toks[5].clone() })
            }
            'Q' => {
                need(5, "Qname c b e model [area]")?;
                // `c b e model`, `c b e model area`, `c b e substrate model [area]`.
                let pos: Vec<&String> = positional;
                let model_idx = if pos.len() >= 4 && self.models.get(&pos[3].to_uppercase()).is_some_and(|k| matches!(k, ModelKind::Npn | ModelKind::Pnp)) {
                    3
                } else if pos.len() >= 5 {
                    self.warn(line, format!("{name}: the substrate node `{}` is ignored", pos[3]));
                    4
                } else {
                    3
                };
                let (c, b, e) = (self.node(line, pos[0])?, self.node(line, pos[1])?, self.node(line, pos[2])?);
                let model = pos.get(model_idx).map(|s| (*s).clone()).ok_or_else(|| ParseError { line, message: format!("{name}: missing model name") })?;
                let mut area = 1.0;
                if let Some(t) = pos.get(model_idx + 1) {
                    area = self.value(line, &name, "area", t)?;
                }
                for (k, v) in &kvs {
                    if k == "AREA" {
                        area = self.value(line, &name, "AREA", v)?;
                    }
                }
                kv_unknown(self, &["AREA"]);
                self.add(line, Element::Bjt { name, c, b, e, model, area })
            }
            'M' => {
                need(6, "Mname d g s b model [W=..] [L=..]")?;
                let n = [self.node(line, &toks[1])?, self.node(line, &toks[2])?, self.node(line, &toks[3])?, self.node(line, &toks[4])?];
                let model = toks[5].clone();
                let (mut w, mut l) = (None, None);
                let mut geometry = MosGeometry::default();
                for (k, v) in &kvs {
                    let field = match k.as_str() {
                        "W" => w.insert(0.0),
                        "L" => l.insert(0.0),
                        "M" => &mut geometry.m,
                        "AD" => &mut geometry.ad,
                        "AS" => &mut geometry.source_area,
                        "PD" => &mut geometry.pd,
                        "PS" => &mut geometry.ps,
                        "NRD" => &mut geometry.nrd,
                        "NRS" => &mut geometry.nrs,
                        _ => continue,
                    };
                    *field = self.value(line, &name, k, v)?;
                }
                kv_unknown(self, &["W", "L", "M", "AD", "AS", "PD", "PS", "NRD", "NRS"]);
                self.add(line, Element::Mosfet { name, d: n[0], g: n[1], s: n[2], bulk: n[3], model, w, l, geometry })
            }
            'U' => {
                need(5, "Uname in+ in- out model")?;
                let n = [self.node(line, &toks[1])?, self.node(line, &toks[2])?, self.node(line, &toks[3])?];
                self.add(line, Element::OpAmp { name, inp: n[0], inn: n[1], out: n[2], model: toks[4].clone() })
            }
            'X' => {
                // PSpice announces the parameters of an instance with `PARAMS:`.
                let positional: Vec<&String> = positional
                    .into_iter()
                    .filter(|t| !t.eq_ignore_ascii_case("params:"))
                    .collect();
                if positional.len() < 2 {
                    return err(line, format!("{name}: expected `Xname node... subcktname`"));
                }
                let mut sub = positional[positional.len() - 1].clone();
                self.define_ahead(&sub.to_uppercase())?;
                if self.defs.contains_key(&sub.to_uppercase()) {
                    sub = self.specialise(line, &name, &sub, &kvs)?;
                } else if let Some((k, _)) = kvs.first() {
                    return err(line, format!("{name}: `{sub}` has no parameters, so {k}= has nothing to set"));
                }
                let mut nodes = Vec::new();
                for t in &positional[..positional.len() - 1] {
                    nodes.push(self.node(line, t)?);
                }
                self.add(line, Element::Instance { name, nodes, subckt: sub })
            }
            _ => err(line, format!("`{name}`: unsupported element type `{letter}` (supported: R C L V I D E G F H K S Q M U X)")),
        }
    }

    fn model(&mut self, line: usize, toks: &[String]) -> Result<(), ParseError> {
        if toks.len() < 3 {
            return err(
                line,
                ".model needs a name and a type: `.model NAME TYPE(param=value ...)`",
            );
        }
        let name = toks[1].to_uppercase();
        // Read before the first pass; resistors carry what they take from it.
        if toks[2].eq_ignore_ascii_case("RES") {
            return Ok(());
        }
        // PSpice's `AKO:base` ("a kind of") starts from the parameters of another model.
        let (base, at) = match toks[2].split_once(':') {
            Some((word, rest)) if word.eq_ignore_ascii_case("ako") => {
                if rest.is_empty() {
                    (toks.get(3).map(String::as_str), 4)
                } else {
                    (Some(rest), 3)
                }
            }
            _ => (None, 2),
        };
        let base = match base {
            Some(b) => {
                let b = b.to_uppercase();
                let Some(found) = self.find_model(&b) else {
                    return err(
                        line,
                        format!(".model {name}: AKO:{b} is not defined above it"),
                    );
                };
                Some(found.clone())
            }
            None => None,
        };
        let Some(word) = toks.get(at) else {
            return err(line, format!(".model {name} needs a type after `AKO:`"));
        };
        let kind = ModelKind::from_keyword(word).ok_or_else(|| ParseError {
            line,
            message: format!(
                ".model {name}: unsupported type `{}` (supported: D NPN PNP NMOS PMOS SW VSWITCH OPAMP)",
                word
            ),
        })?;
        if base.as_ref().is_some_and(|b| b.kind != kind) {
            return err(
                line,
                format!(".model {name}: its AKO: base is a model of another kind"),
            );
        }
        let params = toks.get(at + 1..).unwrap_or_default();
        // A model of another level is refused for what it is, before its other parameters (a
        // BSIM `VERSION=4.3.0`, say) are read as numbers and fail for a worse reason.
        if matches!(
            kind,
            ModelKind::Nmos | ModelKind::Pmos | ModelKind::Npn | ModelKind::Pnp | ModelKind::D
        ) {
            for t in params {
                if let Some((k, v)) = split_kv(t) {
                    if k == "LEVEL" {
                        if let Ok(level) = parse_value(v) {
                            if !supported_level(kind, level) {
                                return err(line, unsupported_level(&name, kind, level));
                            }
                        }
                    }
                }
            }
        }
        let mut m = Model::new(&name, kind);
        let mut given = BTreeMap::new();
        for t in params {
            let Some((k, v)) = split_kv(t) else {
                return err(
                    line,
                    format!(".model {name}: expected `param=value`, found `{t}`"),
                );
            };
            let k = canonical_param(kind, k);
            let val = self.value(line, &format!(".model {name}"), &k, v)?;
            if given.insert(k.clone(), val).is_some() {
                return err(line, format!(".model {name}: parameter {k} is given twice"));
            }
        }
        if let Some(b) = base {
            m.params = b.params;
        }
        m.params.extend(given);
        // A model of another level (VBIC, HICUM, MEXTRAM, BSIM, ...) is a different set of
        // equations: simulating it with level 1 would give a plausible but wrong answer.
        if matches!(
            kind,
            ModelKind::Nmos | ModelKind::Pmos | ModelKind::Npn | ModelKind::Pnp | ModelKind::D
        ) {
            if let Some(level) = m.params.get("LEVEL") {
                if !supported_level(kind, *level) {
                    return err(line, unsupported_level(&name, kind, *level));
                }
            }
        }
        if matches!(kind, ModelKind::Nmos | ModelKind::Pmos) {
            if m.get("LEVEL", 1.0) == 3.0 && m.params.contains_key("LAMBDA") {
                self.warn(
                    line,
                    format!(".model {name}: level 3 does not use LAMBDA, as in SPICE"),
                );
            }
            if m.params.contains_key("TOX") {
                self.warn(
                    line,
                    format!(".model {name}: the gate oxide capacitance that TOX implies is not modelled; only the overlap and junction capacitances are"),
                );
            }
        }
        for k in m.unknown_params() {
            self.warn(
                line,
                format!(".model {name}: parameter {k} is not used by the simulator"),
            );
        }
        if self.current.is_some() {
            return match self.local_models.iter().find(|(_, o)| o.name == m.name) {
                Some((_, old)) if *old == m => Ok(()),
                Some(_) => err(
                    line,
                    format!(".model {name} is defined twice in one .subckt, differently"),
                ),
                None => {
                    self.local_models.push((line, m));
                    Ok(())
                }
            };
        }
        self.nl.add_model(m).map_err(|e| ParseError {
            line,
            message: e.to_string(),
        })
    }

    /// Read these `.param`s ahead of their place, trying again those that use a later one.
    /// Failures are left for the pass that reads them in place.
    fn seed(&mut self, mut todo: Vec<&Logical>) {
        // Random calls are numbered in reading order: leave the count to that pass.
        let sites = std::mem::take(&mut self.sites);
        for _ in 0..PARAM_PASSES {
            let before = todo.len();
            todo.retain(|l| self.param(l.line, &l.text).is_err());
            if todo.is_empty() || todo.len() == before {
                break;
            }
        }
        self.sites = sites;
    }

    /// Global parameters hold wherever they are written, as in ngspice and PSpice, so that a
    /// card may use one defined further down. This reads the top-level `.param`s ahead of the
    /// main pass, which then reads them again in their place and reports what is wrong.
    fn seed_parameters(&mut self, lines: &[Logical]) {
        let mut inside = false;
        let mut todo: Vec<&Logical> = Vec::new();
        for l in lines {
            if first_word_is(&l.text, ".subckt") {
                inside = true;
            } else if first_word_is(&l.text, ".ends") {
                inside = false;
            } else if !inside
                && (first_word_is(&l.text, ".param") || first_word_is(&l.text, ".params"))
            {
                todo.push(l);
            }
        }
        if let Some(t) = fixed_temperature(lines) {
            self.params.insert("VT".into(), K_OVER_Q * (t + 273.15));
        }
        self.seed(todo);
        self.nl.params.clear();
    }

    /// `.param name=value ...` where a value is `{expr}` or a run without spaces. Handled on the
    /// raw text so a later assignment can use an earlier one on the same line.
    fn param(&mut self, line: usize, raw: &str) -> Result<(), ParseError> {
        let raw = &*quotes_to_braces(raw);
        let body = raw.trim_start().get(".param".len()..).unwrap_or("");
        let body = body.strip_prefix(['s', 'S']).unwrap_or(body);
        let mut rest = body.trim_start();
        if rest.is_empty() {
            return err(line, ".param needs `name=value`");
        }
        while !rest.is_empty() {
            let Some(eq) = rest.find('=') else {
                return err(
                    line,
                    format!(
                        ".param: expected `name=value`, found `{}`",
                        rest.split_whitespace().next().unwrap_or("")
                    ),
                );
            };
            let k = rest[..eq].trim().to_uppercase();
            if k.is_empty()
                || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || k.chars().next().is_some_and(|c| c.is_ascii_digit())
            {
                return err(line, format!(".param: `{}` is not a valid parameter name (letters, digits and _, not starting with a digit)", rest[..eq].trim()));
            }
            let after = rest[eq + 1..].trim_start();
            let (expr_text, remaining) = if let Some(inner) = after.strip_prefix('{') {
                let mut depth = 1;
                let mut end = None;
                for (i, c) in inner.char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let Some(end) = end else {
                    return err(line, "`{` has no matching `}`");
                };
                (&inner[..end], &inner[end + 1..])
            } else {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            };
            if expr_text.is_empty() {
                return err(line, format!(".param {k}: missing value"));
            }
            let val = match parse_value(expr_text) {
                Ok(x) => x,
                Err(_) => expr::evaluate(expr_text, &self.params, &self.sites).map_err(|m| {
                    ParseError {
                        line,
                        message: format!(".param {k}: {m}"),
                    }
                })?,
            };
            if self.nl.params.len() >= MAX_PARAMS {
                return err(line, format!("more than {MAX_PARAMS} parameters"));
            }
            if self.current.is_some() {
                // Local to the `.subckt`: visible to the rest of its body, gone at `.ends`.
                if self.scope_saved.is_none() {
                    self.scope_saved = Some(self.params.clone());
                }
                self.params.insert(k, val);
                rest = remaining.trim_start();
                continue;
            }
            let val = self.overrides.get(&k).copied().unwrap_or(val);
            self.params.insert(k.clone(), val);
            self.nl.params.retain(|(n, _)| *n != k);
            self.nl.params.push((k, val));
            rest = remaining.trim_start();
        }
        Ok(())
    }

    fn analysis(&mut self, line: usize, cmd: &str, toks: &[String]) -> Result<(), ParseError> {
        let val = |s: &Reader, what: &str, t: &str| s.value(line, cmd, what, t);
        let a = match cmd {
            ".op" => Analysis::Op,
            ".dc" => {
                if toks.len() == 9 {
                    // `.dc A a0 a1 da B b0 b1 db` sweeps A inside and B outside: the same
                    // family of curves as `.dc A ...` with `.step B ...`, which is how it runs.
                    if self.nl.step.is_some() || self.param_step.is_some() {
                        return err(
                            line,
                            ".dc: a two-source sweep runs the second source as a .step, and the netlist already has a .step card",
                        );
                    }
                    let start = val(self, "start", &toks[6])?;
                    let stop = val(self, "stop", &toks[7])?;
                    let inc = val(self, "step", &toks[8])?;
                    let (lo, hi) = if stop < start {
                        (stop, start)
                    } else {
                        (start, stop)
                    };
                    let mut values =
                        Step::sweep(Sweep::Lin, lo, hi, inc).map_err(|m| ParseError {
                            line,
                            message: format!(".dc {}: {m}", toks[5]),
                        })?;
                    if stop < start {
                        values.reverse();
                    }
                    self.element_lines.insert(".STEP".to_string(), line);
                    self.nl.step = Some(Step {
                        target: toks[5].to_uppercase(),
                        values,
                        variants: Vec::new(),
                    });
                } else if toks.len() != 5 {
                    return err(
                        line,
                        ".dc: expected `.dc source start stop step [source2 start2 stop2 step2]`",
                    );
                }
                Analysis::Dc {
                    source: toks[1].to_uppercase(),
                    start: val(self, "start", &toks[2])?,
                    stop: val(self, "stop", &toks[3])?,
                    step: val(self, "step", &toks[4])?,
                }
            }
            ".ac" => {
                if toks.len() != 5 {
                    return err(line, ".ac: expected `.ac dec|oct|lin points fstart fstop`");
                }
                let sweep = match toks[1].to_lowercase().as_str() {
                    "dec" => Sweep::Dec,
                    "oct" => Sweep::Oct,
                    "lin" => Sweep::Lin,
                    other => {
                        return err(
                            line,
                            format!(".ac: sweep type `{other}` is not dec, oct or lin"),
                        )
                    }
                };
                let p = val(self, "points", &toks[2])?;
                if p.fract() != 0.0 || !(1.0..=4.0e9).contains(&p) {
                    return err(line, format!(".ac: the number of points must be a whole number of at least 1 (got `{}`)", toks[2]));
                }
                Analysis::Ac {
                    sweep,
                    points: p as u32,
                    fstart: val(self, "fstart", &toks[3])?,
                    fstop: val(self, "fstop", &toks[4])?,
                }
            }
            ".noise" => {
                const USAGE: &str =
                    ".noise: expected `.noise V(out[,ref]) source dec|oct|lin points fstart fstop`";
                if !toks.get(1).is_some_and(|t| t.eq_ignore_ascii_case("v")) {
                    return err(line, USAGE);
                }
                // `V(out)` and `V(out,ref)` reach here as `V out` and `V out ref`.
                let nodes = match toks.len() {
                    8 => 1,
                    9 => 2,
                    _ => return err(line, USAGE),
                };
                let rest = &toks[2 + nodes..];
                let sweep = match rest[1].to_lowercase().as_str() {
                    "dec" => Sweep::Dec,
                    "oct" => Sweep::Oct,
                    "lin" => Sweep::Lin,
                    other => {
                        return err(
                            line,
                            format!(".noise: sweep type `{other}` is not dec, oct or lin"),
                        )
                    }
                };
                let p = val(self, "points", &rest[2])?;
                if p.fract() != 0.0 || !(1.0..=4.0e9).contains(&p) {
                    return err(line, format!(".noise: the number of points must be a whole number of at least 1 (got `{}`)", rest[2]));
                }
                Analysis::Noise {
                    output: toks[2].clone(),
                    reference: (nodes == 2).then(|| toks[3].clone()),
                    source: rest[0].to_uppercase(),
                    sweep,
                    points: p as u32,
                    fstart: val(self, "fstart", &rest[3])?,
                    fstop: val(self, "fstop", &rest[4])?,
                }
            }
            ".tf" | ".pz" => {
                let card = toks[0].to_ascii_lowercase();
                let usage = format!("{card}: expected `{card} V(node) source`");
                // `V(out)` reaches here as `V out`.
                if toks.len() != 4 || !toks[1].eq_ignore_ascii_case("v") {
                    return err(
                        line,
                        format!("{usage} (only a node voltage is supported as the output)"),
                    );
                }
                let (output, source) = (toks[2].clone(), toks[3].to_uppercase());
                if card == ".pz" {
                    Analysis::Pz { output, source }
                } else {
                    Analysis::Tf { output, source }
                }
            }
            ".sens" => {
                // `V(out)` reaches here as `V out`.
                if toks.len() != 3 || !toks[1].eq_ignore_ascii_case("v") {
                    return err(
                        line,
                        ".sens: expected `.sens V(node)` (only a node voltage is supported as the output)",
                    );
                }
                Analysis::Sens {
                    output: toks[2].clone(),
                }
            }
            ".tran" => {
                let mut pos: Vec<&String> = Vec::new();
                let mut uic = false;
                for t in &toks[1..] {
                    if t.eq_ignore_ascii_case("uic") {
                        uic = true;
                    } else {
                        pos.push(t);
                    }
                }
                if pos.len() < 2 || pos.len() > 4 {
                    return err(
                        line,
                        ".tran: expected `.tran tstep tstop [tstart [tmax]] [uic]`",
                    );
                }
                Analysis::Tran {
                    tstep: val(self, "tstep", pos[0])?,
                    tstop: val(self, "tstop", pos[1])?,
                    tstart: match pos.get(2) {
                        Some(t) => val(self, "tstart", t)?,
                        None => 0.0,
                    },
                    tmax: match pos.get(3) {
                        Some(t) => Some(val(self, "tmax", t)?),
                        None => None,
                    },
                    uic,
                }
            }
            _ => return err(line, format!("unknown analysis `{cmd}`")),
        };
        a.validate().map_err(|e| ParseError {
            line,
            message: e.to_string(),
        })?;
        self.nl.analyses.push(a);
        Ok(())
    }

    /// `.temp T` sets the temperature. `.temp T1 T2 ...` runs every analysis at each one, as
    /// PSpice and LTspice do: a step over `TEMP`.
    fn temp(&mut self, line: usize, toks: &[String]) -> Result<(), ParseError> {
        if toks.len() < 2 {
            return err(line, ".temp needs a temperature in degrees Celsius");
        }
        let mut values = Vec::new();
        for t in toks.iter().skip(1) {
            if values.len() == MAX_STEP_VALUES {
                return err(
                    line,
                    format!(".temp: more than {MAX_STEP_VALUES} temperatures"),
                );
            }
            values.push(self.value(line, ".temp", "temperature", t)?);
        }
        if let [one] = values[..] {
            self.nl.options.insert("TEMP".into(), one);
            return Ok(());
        }
        if self.current.is_some() {
            return err(
                line,
                ".temp with several temperatures is not allowed inside .subckt",
            );
        }
        if self.nl.step.is_some() || self.param_step.is_some() {
            return err(
                line,
                ".temp with several temperatures is a sweep of its own, and the netlist already has a .step card: only one is supported",
            );
        }
        self.element_lines.insert(".TEMP".to_string(), line);
        self.nl.step = Some(Step {
            target: "TEMP".to_string(),
            values,
            variants: Vec::new(),
        });
        Ok(())
    }

    /// `.step [lin|dec|oct] NAME start stop inc` and `.step NAME list v1 v2 ...`.
    fn step(&mut self, line: usize, toks: &[String]) -> Result<(), ParseError> {
        const USAGE: &str =
            ".step: expected `.step [lin|dec|oct] [param] NAME start stop inc` or `.step [param] NAME list v1 v2 ...`";
        if self.element_lines.contains_key(".TEMP") {
            return err(
                line,
                ".step: the netlist's `.temp` with several temperatures is already a sweep: only one is supported",
            );
        }
        if self.nl.step.is_some() || self.param_step.is_some() {
            return err(line, ".step: only one .step card is supported");
        }
        let mut rest: Vec<&String> = toks[1..].iter().collect();
        let sweep = match rest.first().map(|t| t.to_lowercase()).as_deref() {
            Some("lin") => Some(Sweep::Lin),
            Some("dec") => Some(Sweep::Dec),
            Some("oct") => Some(Sweep::Oct),
            _ => None,
        };
        if sweep.is_some() {
            rest.remove(0);
        }
        // `.step [lin|dec|oct] param NAME ...` steps a `.param`.
        let param = rest
            .first()
            .is_some_and(|t| t.eq_ignore_ascii_case("param"));
        if param {
            rest.remove(0);
        }
        let Some(target) = rest.first().map(|t| t.to_uppercase()) else {
            return err(line, USAGE);
        };
        let values: Vec<f64> = if rest.get(1).is_some_and(|t| t.eq_ignore_ascii_case("list")) {
            if sweep.is_some() || rest.len() < 3 {
                return err(line, USAGE);
            }
            let mut v = Vec::with_capacity(rest.len() - 2);
            for t in &rest[2..] {
                v.push(self.value(line, ".step", "value", t)?);
            }
            v
        } else {
            if rest.len() != 4 {
                return err(line, USAGE);
            }
            let start = self.value(line, ".step", "start", rest[1])?;
            let stop = self.value(line, ".step", "stop", rest[2])?;
            let inc = self.value(line, ".step", "increment", rest[3])?;
            Step::sweep(sweep.unwrap_or(Sweep::Lin), start, stop, inc).map_err(|m| ParseError {
                line,
                message: format!(".step {target}: {m}"),
            })?
        };
        self.element_lines.insert(".STEP".to_string(), line);
        if param {
            if self.variant_mode {
                // The variants are read with the value set; they carry no step of their own.
                return Ok(());
            }
            // Kept apart until the circuits are read: the card is not valid on its own.
            self.param_step = Some((line, target, values));
            return Ok(());
        }
        self.nl.step = Some(Step {
            target,
            values,
            variants: Vec::new(),
        });
        Ok(())
    }

    /// `.ic V(node)=value ...` and `.nodeset V(node)=value ...`.
    fn node_values(&mut self, line: usize, cmd: &str, toks: &[String]) -> Result<(), ParseError> {
        let mut i = 1;
        if toks.len() < 3 {
            return err(line, format!("{cmd}: expected `{cmd} V(node)=value ...`"));
        }
        while i < toks.len() {
            let kind = toks[i].as_str();
            let Some(pair) = toks.get(i + 1) else {
                return err(
                    line,
                    format!("{cmd}: `{kind}` needs a node and a value, like V(out)=2.5"),
                );
            };
            if !kind.eq_ignore_ascii_case("v") {
                return err(
                    line,
                    format!("{cmd}: only node voltages V(node)=value are supported, not `{kind}(...)`; set a branch current with the `ic=` field of the inductor"),
                );
            }
            let Some((node, val)) = pair.split_once('=') else {
                return err(
                    line,
                    format!("{cmd}: expected `V(node)=value`, found `V {pair}`"),
                );
            };
            let x = self.value(line, cmd, "value", val)?;
            let id = self.node(line, node)?;
            let list = if cmd == ".ic" {
                &mut self.nl.initial_conditions
            } else {
                &mut self.nl.nodesets
            };
            list.push((id, x));
            i += 2;
        }
        Ok(())
    }

    /// `.four FREQ [HARMONICS] V(node) ...`.
    fn four(&mut self, line: usize, raw: &str) -> Result<(), ParseError> {
        use circuito_core::fourier::{Four, DEFAULT_HARMONICS, MAX_FOURS};
        let usage = ".four: expected `.four frequency [harmonics] V(node) [I(element) ...]`";
        if self.nl.fours.len() >= MAX_FOURS {
            return err(
                line,
                format!(".four: at most {MAX_FOURS} cards are supported"),
            );
        }
        let words = measure_words(raw);
        let Some(first) = words.first() else {
            return err(line, usage);
        };
        let frequency = self.value(line, ".four", "frequency", first)?;
        let mut rest = &words[1..];
        let mut harmonics = DEFAULT_HARMONICS;
        if let Some(w) = rest.first() {
            if w.starts_with(|c: char| c.is_ascii_digit()) {
                let x = self.value(line, ".four", "harmonics", w)?;
                if x.fract() != 0.0
                    || !(1.0..=f64::from(circuito_core::fourier::MAX_HARMONICS)).contains(&x)
                {
                    return err(
                        line,
                        format!(
                            ".four: the number of harmonics must be a whole number from 1 to {}",
                            circuito_core::fourier::MAX_HARMONICS
                        ),
                    );
                }
                // Bounded by the check above.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    harmonics = x as u32;
                }
                rest = &rest[1..];
            }
        }
        let mut signals = Vec::new();
        for w in rest {
            let e = circuito_core::measure::Expr::parse(w).map_err(|m| ParseError {
                line,
                message: format!(".four: {m}"),
            })?;
            if e.view != circuito_core::measure::View::Plain {
                return err(
                    line,
                    format!(".four: `{w}` must be a plain V(node) or I(element)"),
                );
            }
            signals.push(e.signal);
        }
        let four = Four {
            frequency,
            harmonics,
            signals,
        };
        four.validate().map_err(|message| ParseError {
            line,
            message: format!(".four: {message}"),
        })?;
        self.nl.fours.push(four);
        Ok(())
    }

    /// `.meas [tran|ac|dc] NAME ...`; see `circuito_core::measure` for the grammar.
    fn measure(&mut self, line: usize, cmd: &str, raw: &str) -> Result<(), ParseError> {
        if self.nl.measures.len() >= circuito_core::measure::MAX_MEASURES {
            return err(
                line,
                format!(
                    "{cmd}: at most {} measurements are supported",
                    circuito_core::measure::MAX_MEASURES
                ),
            );
        }
        let words = measure_words(raw);
        let m =
            parse_measure(&words, |what, t| self.value(line, cmd, what, t)).map_err(|message| {
                ParseError {
                    line,
                    message: format!("{cmd}: {message}"),
                }
            })?;
        if self
            .nl
            .measures
            .iter()
            .any(|o| o.name.eq_ignore_ascii_case(&m.name))
        {
            return err(line, format!("{cmd}: `{}` is defined twice", m.name));
        }
        m.validate().map_err(|message| ParseError {
            line,
            message: format!("{cmd}: {message}"),
        })?;
        self.nl.measures.push(m);
        Ok(())
    }

    fn options(&mut self, line: usize, toks: &[String]) -> Result<(), ParseError> {
        for t in &toks[1..] {
            match split_kv(t) {
                Some((k, v)) if k == "METHOD" && v.eq_ignore_ascii_case("gear") => {
                    self.nl.options.insert(k, 2.0);
                }
                Some((k, v)) if k == "METHOD" && v.to_ascii_lowercase().starts_with("trap") => {
                    self.nl.options.insert(k, 0.0);
                }
                Some((k, v)) => {
                    let x = self.value(line, ".options", &k, v)?;
                    self.nl.options.insert(k, x);
                }
                None => self.warn(line, format!(".options: the flag `{t}` is ignored")),
            }
        }
        Ok(())
    }

    /// One line of an ngspice `.control` script. Only what has the meaning of a card is taken
    /// (the analyses and `meas`); commands that show or save results are dropped and named in one
    /// warning; anything that could change the circuit or run it again with other values is an
    /// error, because dropping it would simulate something other than what the script runs.
    fn control_line(&mut self, line: usize, text: &str) -> Result<(), ParseError> {
        let toks = tokens(text);
        let Some(first) = toks.first() else {
            return Ok(());
        };
        let word = first.to_lowercase();
        if word != ".endc" {
            if let Some(c) = self.control.as_mut() {
                match c.batch_if.as_mut() {
                    // The interactive branch is skipped up to the `end` of the `if`.
                    Some(BatchIf::Else(depth)) => {
                        if ["if", "while", "dowhile", "repeat", "foreach"].contains(&word.as_str())
                        {
                            *depth += 1;
                        } else if word == "end" {
                            match depth.checked_sub(1) {
                                Some(d) => *depth = d,
                                None => c.batch_if = None,
                            }
                        }
                        return Ok(());
                    }
                    Some(BatchIf::Then) if word == "else" => {
                        c.batch_if = Some(BatchIf::Else(0));
                        return Ok(());
                    }
                    Some(BatchIf::Then) if word == "end" => {
                        c.batch_if = None;
                        return Ok(());
                    }
                    None if word == "if"
                        && toks.len() == 2
                        && toks
                            .get(1)
                            .is_some_and(|t| t.eq_ignore_ascii_case("$?batchmode")) =>
                    {
                        c.batch_if = Some(BatchIf::Then);
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
        if word == ".endc" {
            if let Some(c) = self.control.take() {
                if c.batch_if.is_some() {
                    return err(line, "`if $?batchmode` is never closed with `end`");
                }
                if !c.ignored.is_empty() {
                    let mut names = c.ignored;
                    names.sort();
                    names.dedup();
                    names.truncate(10);
                    self.warn(
                        c.line,
                        format!(
                            ".control script: only its analyses and .meas were taken; these commands were not run: {}",
                            names.join(", ")
                        ),
                    );
                }
            }
            return Ok(());
        }
        if CONTROL_ANALYSES.contains(&word.as_str()) {
            let card = format!(".{text}");
            let ctoks = tokens(&card);
            return self.dot(line, &card, &ctoks);
        }
        if word == "run" {
            return Ok(());
        }
        if word == "meas" || word == "measure" {
            let card = format!(".{text}");
            let ctoks = tokens(&card);
            return self.dot(line, &card, &ctoks);
        }
        // ngspice's choice of matrix solver (`sparse`, `klu`): no effect on what is solved.
        let picks_solver = word == "option"
            && toks.len() > 1
            && toks
                .iter()
                .skip(1)
                .all(|t| t.eq_ignore_ascii_case("sparse") || t.eq_ignore_ascii_case("klu"));
        if picks_solver || CONTROL_IGNORED.contains(&word.as_str()) {
            if let Some(c) = self.control.as_mut() {
                c.ignored.push(word);
            }
            return Ok(());
        }
        err(
            line,
            format!(
                ".control command `{first}` is not supported: a script that changes the circuit, loops or runs it again with other values is not run, so it is refused rather than simulated as something else"
            ),
        )
    }

    fn dot(&mut self, line: usize, raw: &str, toks: &[String]) -> Result<(), ParseError> {
        let cmd = toks[0].to_lowercase();
        match cmd.as_str() {
            ".end" => {
                self.ended = true;
                Ok(())
            }
            ".model" => self.model(line, toks),
            ".param" | ".params" => self.param(line, raw),
            ".options" | ".option" | ".opt" => self.options(line, toks),
            ".temp" => self.temp(line, toks),
            ".op" | ".dc" | ".ac" | ".tran" | ".noise" | ".tf" | ".pz" | ".sens" => {
                if self.current.is_some() {
                    return err(line, format!("{cmd} is not allowed inside .subckt"));
                }
                self.analysis(line, &cmd, toks)
            }
            ".subckt" => {
                if self.current.is_some() {
                    return err(line, "nested .subckt definitions are not supported");
                }
                if toks.len() < 2 {
                    return err(line, ".subckt needs a name and its ports: `.subckt NAME port1 port2 ...`");
                }
                let split = params_start(toks);
                if split < toks.len() {
                    return self.subckt_with_params(line, toks, split);
                }
                let ports: Vec<&str> = toks[2..].iter().map(String::as_str).collect();
                self.open_subckt(line, &toks[1], &ports)
            }
            ".ends" => match self.current.take() {
                Some((s, start)) => {
                    if let Some(saved) = self.scope_saved.take() {
                        self.params = saved;
                    }
                    if let Some(n) = toks.get(1) {
                        if !n.eq_ignore_ascii_case(&s.name) {
                            return err(line, format!(".ends {n} does not match the open .subckt {}", s.name));
                        }
                    }
                    self.close_subckt(s, start)
                }
                None => err(line, ".ends without a matching .subckt"),
            },
            ".meas" | ".measure" => {
                if self.current.is_some() {
                    return err(line, format!("{cmd} is not allowed inside .subckt"));
                }
                self.measure(line, &cmd, raw)
            }
            ".four" => {
                if self.current.is_some() {
                    return err(line, ".four is not allowed inside .subckt");
                }
                self.four(line, raw)
            }
            ".print" | ".plot" | ".probe" | ".save" | ".width" | ".title" => {
                self.warn(line, format!("{cmd} is ignored: every node voltage and branch current is always returned"));
                Ok(())
            }
            ".ic" | ".nodeset" => {
                if self.current.is_some() {
                    return err(line, format!("{cmd} is not allowed inside .subckt"));
                }
                self.node_values(line, &cmd, toks)
            }
            ".include" | ".inc" | ".lib" | ".library" => err(
                line,
                format!("{cmd} is not supported: a netlist never reads other files. Paste the contents into this file"),
            ),
            ".step" => {
                if self.current.is_some() {
                    return err(line, ".step is not allowed inside .subckt");
                }
                self.step(line, toks)
            }
            ".control" => {
                if self.current.is_some() {
                    return err(line, ".control is not allowed inside .subckt");
                }
                self.control = Some(Control {
                    batch_if: None,
                    line,
                    ignored: Vec::new(),
                });
                Ok(())
            }
            ".endc" => err(line, ".endc without a matching .control"),
            ".csparam" => {
                self.warn(line, ".csparam is ignored: it defines a value for ngspice's control scripts, which are not run");
                Ok(())
            }
            ".global" => {
                if self.current.is_some() {
                    return err(line, ".global is not allowed inside .subckt");
                }
                if toks.len() < 2 {
                    return err(line, ".global needs node names: `.global vdd vss`");
                }
                for n in &toks[1..] {
                    if !self.nl.globals.iter().any(|g| g.eq_ignore_ascii_case(n)) {
                        self.nl.globals.push(n.clone());
                    }
                }
                Ok(())
            }
            ".disto" | ".if" => err(
                line,
                format!("{cmd} is not supported by this version"),
            ),
            _ => err(line, format!("unknown command `{}`", toks[0])),
        }
    }
}

/// The words of a `.meas` line after the card name. Unlike the other cards, parentheses stay
/// (`db(v(out))` is one word), spaces inside them are dropped, and `a = b` becomes `a=b`.
fn measure_words(raw: &str) -> Vec<String> {
    let body = raw.trim_start();
    let body = body
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest);
    let mut text = String::with_capacity(body.len());
    let mut depth = 0usize;
    for c in body.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c.is_whitespace() && depth > 0 {
            continue;
        }
        text.push(c);
    }
    let mut spaced = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if c == '=' {
            spaced.push('=');
            spaced.push('\u{1}');
        } else {
            spaced.push(c);
        }
    }
    // `a = b`: drop the white space on both sides of the equals sign.
    let mut out = String::with_capacity(spaced.len());
    let mut chars = spaced.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1}' {
            while chars.peek().is_some_and(|n| n.is_whitespace()) {
                chars.next();
            }
        } else if c.is_whitespace() && chars.peek() == Some(&'=') {
            continue;
        } else {
            out.push(c);
        }
    }
    out.replace('\u{1}', "")
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// `key=value` with the key compared ignoring case; `None` when `t` is not that key.
fn key_value<'a>(t: &'a str, key: &str) -> Option<&'a str> {
    let (k, v) = t.split_once('=')?;
    k.eq_ignore_ascii_case(key).then_some(v)
}

/// Read the words of a `.meas` card after the card name.
fn parse_measure(
    words: &[String],
    value: impl Fn(&str, &str) -> Result<f64, ParseError>,
) -> Result<circuito_core::measure::Measure, String> {
    use circuito_core::measure::{Crossing, Expr, Func, Measure, MeasureOn, Spec};
    let num = |what: &str, t: &str| value(what, t).map_err(|e| e.message);
    let mut i = 0;
    let on = match words.first().map(|w| w.to_ascii_lowercase()).as_deref() {
        Some("tran") => Some(MeasureOn::Tran),
        Some("ac") => Some(MeasureOn::Ac),
        Some("dc") => Some(MeasureOn::Dc),
        Some("op" | "noise") => {
            return Err("measurements read .dc, .ac and .tran results".into());
        }
        _ => None,
    };
    if on.is_some() {
        i += 1;
    }
    let usage = "expected `.meas [tran|ac|dc] NAME MAX|MIN|PP|AVG|RMS|INTEG expr [FROM= TO=]`, `FIND expr AT=x`, `FIND expr WHEN expr=level [RISE|FALL|CROSS=n]`, `WHEN expr=level [RISE|FALL|CROSS=n]` or `TRIG expr VAL=a ... TARG expr VAL=b ...`";
    let Some(name) = words.get(i) else {
        return Err(usage.into());
    };
    let name = name.clone();
    i += 1;
    let Some(kind) = words.get(i).map(|w| w.to_ascii_lowercase()) else {
        return Err(usage.into());
    };
    i += 1;
    let rest = &words[i..];
    // `expr=level` (WHEN) and the optional edge words that follow it.
    let crossing = |rest: &[String], first: &str| -> Result<(Crossing, usize), String> {
        let (lhs, level) = first
            .split_once('=')
            .ok_or_else(|| format!("`{first}`: expected `signal=level`"))?;
        let expr = Expr::parse(lhs)?;
        let level = num("level", level)?;
        let (edge, n, used) = edge_words(rest, num)?;
        Ok((
            Crossing {
                expr,
                level,
                edge,
                n,
            },
            used,
        ))
    };
    let spec = match kind.as_str() {
        "max" | "min" | "pp" | "avg" | "rms" | "integ" => {
            let func = match kind.as_str() {
                "max" => Func::Max,
                "min" => Func::Min,
                "pp" => Func::Pp,
                "avg" => Func::Avg,
                "rms" => Func::Rms,
                _ => Func::Integ,
            };
            let Some(e) = rest.first() else {
                return Err(format!("{kind} needs a signal: {usage}"));
            };
            let expr = Expr::parse(e)?;
            let (mut from, mut to) = (None, None);
            for t in &rest[1..] {
                if let Some(v) = key_value(t, "from") {
                    from = Some(num("FROM", v)?);
                } else if let Some(v) = key_value(t, "to") {
                    to = Some(num("TO", v)?);
                } else {
                    return Err(format!(
                        "`{t}` is not understood after the signal: use FROM= and TO="
                    ));
                }
            }
            Spec::Stat {
                func,
                expr,
                from,
                to,
            }
        }
        "find" => {
            let Some(e) = rest.first() else {
                return Err(format!("find needs a signal: {usage}"));
            };
            let expr = Expr::parse(e)?;
            match rest.get(1) {
                Some(t) if key_value(t, "at").is_some() => {
                    if rest.len() != 2 {
                        return Err(format!("`{}` follows AT= but nothing can", rest[2]));
                    }
                    Spec::FindAt {
                        expr,
                        at: num("AT", key_value(t, "at").unwrap_or(""))?,
                    }
                }
                Some(t) if t.eq_ignore_ascii_case("when") => {
                    let Some(first) = rest.get(2) else {
                        return Err("WHEN needs `signal=level`".into());
                    };
                    let (when, used) = crossing(&rest[3..], first)?;
                    if 3 + used != rest.len() {
                        return Err(format!("`{}` is not understood after WHEN", rest[3 + used]));
                    }
                    Spec::FindWhen { expr, when }
                }
                _ => return Err(format!("find needs AT= or WHEN: {usage}")),
            }
        }
        "when" => {
            let Some(first) = rest.first() else {
                return Err("WHEN needs `signal=level`".into());
            };
            let (when, used) = crossing(&rest[1..], first)?;
            if 1 + used != rest.len() {
                return Err(format!("`{}` is not understood after WHEN", rest[1 + used]));
            }
            Spec::When(when)
        }
        "trig" => {
            // TRIG expr VAL=a [edge]  TARG expr VAL=b [edge]
            let read = |at: usize, word: &str| -> Result<(Crossing, usize), String> {
                let e = rest
                    .get(at)
                    .ok_or_else(|| format!("{word} needs a signal"))?;
                let expr = Expr::parse(e)?;
                let v = rest
                    .get(at + 1)
                    .and_then(|t| key_value(t, "val"))
                    .ok_or_else(|| format!("{word} {e} needs VAL=level"))?;
                let level = num("VAL", v)?;
                let (edge, n, used) = edge_words(rest.get(at + 2..).unwrap_or(&[]), num)?;
                Ok((
                    Crossing {
                        expr,
                        level,
                        edge,
                        n,
                    },
                    at + 2 + used,
                ))
            };
            let (trig, next) = read(0, "TRIG")?;
            if !rest
                .get(next)
                .is_some_and(|t| t.eq_ignore_ascii_case("targ"))
            {
                return Err("TRIG must be followed by TARG".into());
            }
            let (targ, end) = read(next + 1, "TARG")?;
            if end != rest.len() {
                return Err(format!("`{}` is not understood after TARG", rest[end]));
            }
            Spec::TrigTarg { trig, targ }
        }
        other => return Err(format!("`{other}` is not a measurement: {usage}")),
    };
    Ok(Measure { name, on, spec })
}

/// `RISE=n`, `FALL=n` or `CROSS=n` at the start of `words`: the edge, the number and how many
/// words were used. Nothing there means the first crossing of either edge.
fn edge_words(
    words: &[String],
    num: impl Fn(&str, &str) -> Result<f64, String>,
) -> Result<(circuito_core::measure::Edge, u32, usize), String> {
    use circuito_core::measure::Edge;
    let Some(w) = words.first() else {
        return Ok((Edge::Cross, 1, 0));
    };
    for (key, edge) in [
        ("rise", Edge::Rise),
        ("fall", Edge::Fall),
        ("cross", Edge::Cross),
    ] {
        if let Some(v) = key_value(w, key) {
            let x = num(key, v)?;
            if x < 1.0 || x.fract() != 0.0 || x > f64::from(circuito_core::measure::MAX_CROSSING) {
                return Err(format!(
                    "{key} must be a whole number from 1 to {}",
                    circuito_core::measure::MAX_CROSSING
                ));
            }
            // The check above bounds `x` to 1..=MAX_CROSSING, so the cast cannot lose anything.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            return Ok((edge, x as u32, 1));
        }
    }
    Ok((Edge::Cross, 1, 0))
}

/// Read a SPICE netlist.
///
/// # Errors
/// A [`ParseError`] with the line number and a message that says what to change.
pub fn parse(text: &str) -> Result<Parsed, ParseError> {
    let (mut parsed, param_step) = read(text, &BTreeMap::new(), false)?;
    let Some((line, name, values)) = param_step else {
        return Ok(parsed);
    };
    // A `.step param` card: read the whole circuit again for each value, because a parameter is
    // substituted into the cards that use it as they are read.
    if !parsed.netlist.params.iter().any(|(n, _)| *n == name) {
        return err(
            line,
            format!(".step param {name}: there is no `.param {name}=...` to step"),
        );
    }
    if values.len().saturating_mul(text.len()) > MAX_STEP_PARAM_WORK {
        return err(
            line,
            format!(
                ".step param {name}: {} values of a netlist this size is too much to read; use fewer values",
                values.len()
            ),
        );
    }
    let mut variants = Vec::with_capacity(values.len());
    for &v in &values {
        let mut overrides = BTreeMap::new();
        overrides.insert(name.clone(), v);
        let (p, _) = read(text, &overrides, true).map_err(|e| ParseError {
            line: e.line,
            message: format!(".step param {name} = {v}: {}", e.message),
        })?;
        variants.push(p.netlist);
    }
    // A parameter nothing depends on would run the same circuit over and over: say so.
    let essence = |n: &Netlist| {
        let mut n = n.clone();
        n.params.clear();
        n
    };
    if let Some(first) = variants.first().map(essence) {
        if variants.iter().all(|n| essence(n) == first) {
            parsed.warnings.push(Warning {
                line,
                message: format!(
                    ".step param {name}: no element, model or card depends on it; every run is the same circuit"
                ),
            });
        }
    }
    parsed.netlist.step = Some(Step {
        target: name,
        values,
        variants,
    });
    parsed.netlist.validate().map_err(|e| ParseError {
        line,
        message: e.to_string(),
    })?;
    Ok(parsed)
}

/// Read a netlist. `overrides` replace the value of the `.param`s they name, and `variant_mode`
/// skips a `.step param` card (the circuits of that step are read this way).
fn read(
    text: &str,
    overrides: &BTreeMap<String, f64>,
    variant_mode: bool,
) -> Result<(Parsed, Option<ParamStep>), ParseError> {
    if text.len() > MAX_INPUT_BYTES {
        return err(
            0,
            format!(
                "the input is {} bytes; the limit is {MAX_INPUT_BYTES}",
                text.len()
            ),
        );
    }
    if text.contains('\0') {
        return err(0, "the input contains a NUL byte; it is not a text netlist");
    }
    let (title, lines) = logical_lines(text)?;
    let mut r = Reader {
        nl: Netlist::new(&title),
        defs: HashMap::new(),
        capture: None,
        later: parametrised_definitions(&lines),
        early: HashSet::new(),
        depth: 0,
        sites: expr::Sites::default(),
        specialised: HashMap::new(),
        warnings: Vec::new(),
        params: BTreeMap::new(),
        funcs: BTreeMap::new(),
        models: HashMap::new(),
        element_lines: HashMap::new(),
        res_models: HashMap::new(),
        res_temperature: Vec::new(),
        current: None,
        local_models: Vec::new(),
        global_models: global_model_names(&lines),
        gnd_port: false,
        scope_saved: None,
        ended: false,
        overrides: overrides.clone(),
        variant_mode,
        param_step: None,
        control: None,
    };
    // Pre-scan: model kinds (for the optional substrate field of Q cards) and resistor models.
    for l in &lines {
        let card = tokens(&l.text);
        if card.len() >= 3
            && card[0].eq_ignore_ascii_case(".model")
            && card[2].eq_ignore_ascii_case("RES")
        {
            let name = card[1].to_uppercase();
            let (m, unused) = res::read(&card[3..]).map_err(|e| ParseError {
                line: l.line,
                message: format!(".model {name}: {e}"),
            })?;
            for k in unused {
                r.warn(
                    l.line,
                    format!(".model {name}: parameter {k} is not used by the simulator"),
                );
            }
            if r.res_models.insert(name.clone(), m).is_some_and(|o| o != m) {
                return err(
                    l.line,
                    format!(".model {name} is defined twice, differently"),
                );
            }
        }
        let t: Vec<&str> = l.text.split_whitespace().collect();
        if t.len() >= 3 && t[0].eq_ignore_ascii_case(".model") {
            // `.model X AKO:base TYPE(..)`: the type follows the base.
            let at = match t[2].split_once(':') {
                Some((word, rest)) if word.eq_ignore_ascii_case("ako") => {
                    if rest.is_empty() {
                        4
                    } else {
                        3
                    }
                }
                _ => 2,
            };
            let ty: String = t
                .get(at)
                .copied()
                .unwrap_or("")
                .chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            if let Some(k) = ModelKind::from_keyword(&ty) {
                r.models.insert(t[1].to_uppercase(), k);
            }
        }
    }
    r.seed_parameters(&lines);
    let mut skipping = false;
    for (i, l) in lines.iter().enumerate() {
        if r.ended {
            break;
        }
        if skipping {
            skipping = !first_word_is(&l.text, ".ends");
            continue;
        }
        if r.early.contains(&i) {
            skipping = true;
            continue;
        }
        if let Some((name, def)) = r.capture.as_mut() {
            let mut words = l.text.split_whitespace();
            let first = words.next().unwrap_or("").to_lowercase();
            if first == ".ends" {
                if let Some(n) = words.next() {
                    if !n.eq_ignore_ascii_case(name) {
                        return err(
                            l.line,
                            format!(".ends {n} does not match the open .subckt {name}"),
                        );
                    }
                }
                if let Some((name, def)) = r.capture.take() {
                    r.defs.insert(name, def);
                }
            } else if first == ".subckt" {
                return err(l.line, "nested .subckt definitions are not supported");
            } else {
                def.body.push(l.clone());
            }
            continue;
        }
        if r.control.is_some() {
            r.control_line(l.line, &l.text)?;
            continue;
        }
        if r.signal_card(l.line, &l.text)? {
            continue;
        }
        let is_param = l
            .text
            .get(..6)
            .is_some_and(|p| p.eq_ignore_ascii_case(".param"));
        // `.param` lines evaluate their own braces, in order; everything else is substituted first.
        let text = if is_param {
            l.text.clone()
        } else {
            substitute(l.line, &l.text, &r.params, &r.sites)?
        };
        let toks = tokens(&text);
        let Some(first) = toks.first() else { continue };
        if first.starts_with('.') {
            r.dot(l.line, &text, &toks)?;
        } else {
            r.element(l.line, &toks)?;
        }
    }
    if let Some((name, def)) = r.capture.take() {
        return err(
            def.line,
            format!(".subckt {name} is never closed with .ends"),
        );
    }
    if let Some(c) = r.control.take() {
        return err(c.line, ".control is never closed with .endc");
    }
    let mut unused: Vec<(usize, String)> = r
        .defs
        .iter()
        .filter(|(_, d)| !d.used)
        .map(|(n, d)| (d.line, n.clone()))
        .collect();
    unused.sort();
    for (line, name) in unused {
        r.warn(line, format!(".subckt {name} takes parameters and no instance uses it, so its body was not checked"));
    }
    if let Some((s, start)) = r.current {
        return err(
            start,
            format!(".subckt {} is never closed with .ends", s.name),
        );
    }
    r.resistor_temperatures()?;
    if let Err(e) = r.nl.validate() {
        let line = element_of(&e)
            .and_then(|n| r.element_lines.get(&n.to_uppercase()))
            .copied()
            .unwrap_or(0);
        return Err(ParseError {
            line,
            message: e.to_string(),
        });
    }
    let param_step = r.param_step.take();
    Ok((
        Parsed {
            netlist: r.nl,
            warnings: r.warnings,
        },
        param_step,
    ))
}

fn element_of(e: &NetlistError) -> Option<&str> {
    match e {
        NetlistError::UnknownModel { element, .. }
        | NetlistError::ModelKind { element, .. }
        | NetlistError::UnknownControl { element, .. }
        | NetlistError::WrongControlKind { element, .. }
        | NetlistError::UnknownSubckt { element, .. }
        | NetlistError::SubcktPorts { element, .. }
        | NetlistError::BadValue { element, .. } => Some(element),
        NetlistError::DuplicateElement(n) => Some(n),
        _ => None,
    }
}

/// Splits trailing `tc1=x tc2=y` instance parameters off a behavioural expression.
fn split_tc(body: &str) -> (String, Option<(String, String)>) {
    let lower = body.to_ascii_lowercase();
    let mut cut = body.len();
    let mut vals = [String::from("0"), String::from("0")];
    let mut found = false;
    for (i, key) in ["tc1", "tc2"].iter().enumerate() {
        let mut from = 0;
        while let Some(pos) = lower.get(from..).and_then(|l| l.find(key)) {
            let at = from + pos;
            from = at + key.len();
            let before_ok = at > 0
                && lower
                    .as_bytes()
                    .get(at - 1)
                    .is_some_and(|b| b.is_ascii_whitespace());
            let after = lower.get(at + key.len()..).unwrap_or("").trim_start();
            if !before_ok || !after.starts_with('=') {
                continue;
            }
            let value_start = body.len() - after.len() + 1;
            let tail = body.get(value_start..).unwrap_or("").trim_start();
            let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
            let value = tail.get(..end).unwrap_or("");
            if value.is_empty() || value.contains(['(', ')', '{']) {
                continue;
            }
            vals[i] = value.to_string();
            found = true;
            cut = cut.min(at);
            break;
        }
    }
    if !found {
        return (body.to_string(), None);
    }
    let [a, b] = vals;
    (
        body.get(..cut).unwrap_or(body).trim_end().to_string(),
        Some((a, b)),
    )
}
