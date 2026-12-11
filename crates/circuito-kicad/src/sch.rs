// SPDX-License-Identifier: MIT OR Apache-2.0
//! Import of a `.kicad_sch` schematic (KiCad 6 to 9 syntax) into Circuito's schematic model.
//!
//! A KiCad schematic carries the symbols it uses in its `lib_symbols` section, so the import is
//! self-contained: every placed symbol becomes a part whose symbol is stored in
//! [`Schematic::symbols`] with its pins (number, name, electrical type, position) and an outline.
//! Wires, junctions, labels and no-connect flags keep their places, so connectivity is rebuilt by
//! Circuito's own net resolver from the same geometry KiCad uses.
//!
//! * KiCad coordinates are millimetres; Circuito's grid unit is 1.27 mm (50 mil). Points that are
//!   not on that grid are moved to the nearest grid point and counted in a warning.
//! * Symbols are drawn y-up in KiCad's library and y-down in the schematic; pins are converted to
//!   Circuito's y-down frame, and the placement's rotation and mirror are mapped so every pin lands
//!   exactly where KiCad puts it.
//! * Symbols of KiCad's `Device` library that are plain resistors, capacitors, inductors, diodes,
//!   LEDs, zeners, bipolar transistors and MOSFETs are given the matching simulation behaviour, with
//!   their pins ordered as the netlist extractor expects. Every other symbol is a generic part: it
//!   takes part in connectivity and the rules check and is left out of the netlist.
//! * Power symbols become power ports; labels become local or global labels; the sheets of a
//!   hierarchy become sheets whose sheet pins and hierarchical labels are joined by a global label
//!   named `<sheet path>/<pin>`. Sub-sheet files are read through the caller's loader.
//!
//! Not imported, and reported in [`Import::warnings`] rather than dropped silently: buses and bus
//! entries, symbol outlines beyond rectangles, polylines, circles, arcs and Bézier curves (snapped
//! to the grid), text, images and graphics, simulation settings and derived symbols whose parent is
//! missing.

use std::collections::{BTreeMap, HashMap, HashSet};

use circuito_core::library::{Device, PartDef, PinDef, Shape};
use circuito_core::netlist::{Analysis, Model, ModelKind};
use circuito_core::schematic::{
    Junction, Label, LabelScope, NoConnect, Part, PinType, Point, PowerPort, PowerStyle, Rotation,
    Schematic, Sheet, Wire, MAX_COORD, MAX_SHEETS, MAX_SYMBOLS, MAX_TEXT, MAX_WIRE_VERTICES,
};

use crate::error::{Error, Result};
use crate::sexpr::{self, Node};
use crate::sim;

/// What an import produced.
#[derive(Debug)]
pub struct Import {
    /// The schematic, already checked against the model's limits.
    pub schematic: Schematic,
    /// Things in the file that were not imported exactly, one line each (at most
    /// [`MAX_WARNINGS`]).
    pub warnings: Vec<String>,
    /// The root file's `(version N)`, when it has one.
    pub file_version: Option<u64>,
}

/// Most warnings kept; the rest are counted in a final line.
pub const MAX_WARNINGS: usize = 200;
/// Deepest nesting of sub-sheets read.
pub const MAX_SHEET_DEPTH: usize = 16;
/// How a sub-sheet file is read: given its path relative to the root file's folder, return its
/// text or a reason it could not be read.
pub type Loader<'a> = dyn FnMut(&str) -> std::result::Result<String, String> + 'a;

/// Millimetres per Circuito grid unit.
const MM: f64 = 1.27;
/// Largest distance from the grid, in millimetres, still taken to be on it.
const GRID_TOLERANCE: f64 = 0.01;

/// Import a schematic that has no sub-sheets to read (sheet symbols are reported and their pins
/// become labels). `name` titles the schematic when the file has no title block.
///
/// # Errors
/// [`Error`] when the text is not a KiCad schematic or a value is out of range.
pub fn import(text: &str, name: &str) -> Result<Import> {
    import_with(text, name, None)
}

/// Import a schematic, reading the files of its sub-sheets through `loader`.
///
/// # Errors
/// [`Error`] when the text is not a KiCad schematic or a value is out of range. A sub-sheet that
/// cannot be read is a warning, not an error.
pub fn import_with<'a>(
    text: &str,
    name: &str,
    loader: Option<&'a mut Loader<'a>>,
) -> Result<Import> {
    let root = sexpr::parse(text)?;
    let mut cx = Ctx {
        warnings: Vec::new(),
        dropped: 0,
        off_grid: 0,
        sheets: Vec::new(),
        symbols: Vec::new(),
        symbol_ids: HashSet::new(),
        skipped: BTreeMap::new(),
        unannotated: 0,
        models: Vec::new(),
        analyses: Vec::new(),
        libs: HashMap::new(),
        sim_warned: HashSet::new(),
        sim_failed: None,
        loader,
    };
    let mut stack = vec![String::new()];
    import_sheet(&mut cx, &root, "Sheet1", "", "", &mut stack)?;
    let title = root
        .child("title_block")
        .and_then(|t| t.arg_text("title"))
        .filter(|t| !t.trim().is_empty())
        .map_or_else(|| name.to_string(), str::to_string);
    cx.report();
    let mut schematic = Schematic::new(&clip(&title));
    schematic.sheets = cx.sheets;
    schematic.symbols = cx.symbols;
    schematic.models = cx.models;
    schematic.analyses = cx.analyses;
    if let Some(first) = schematic.sheets.first_mut() {
        if first.name == "Sheet1" && !name.is_empty() {
            first.name = clip(name);
        }
    }
    schematic.check_limits().map_err(|e| Error::Invalid {
        context: "the imported schematic".into(),
        detail: e.to_string(),
    })?;
    let mut warnings = cx.warnings;
    if cx.dropped > 0 {
        warnings.push(format!("{} more warning(s) not shown", cx.dropped));
    }
    Ok(Import {
        schematic,
        warnings,
        file_version: root.arg_f64("version").map(|v| v as u64),
    })
}

struct Ctx<'a> {
    warnings: Vec<String>,
    dropped: usize,
    off_grid: usize,
    sheets: Vec<Sheet>,
    symbols: Vec<PartDef>,
    symbol_ids: HashSet<String>,
    skipped: BTreeMap<&'static str, usize>,
    unannotated: usize,
    /// The `.model` cards of the libraries the parts name, each once.
    models: Vec<Model>,
    /// The analysis cards written as text on the sheets (`.tran 1u 10m`).
    analyses: Vec<Analysis>,
    /// Model libraries already read, by file name (`None`: could not be read).
    libs: HashMap<String, Option<BTreeMap<String, Model>>>,
    /// Simulation warnings already given, so a part used fifty times says it once.
    sim_warned: HashSet<String>,
    /// Why the symbol being placed has simulation properties that are not simulated.
    sim_failed: Option<String>,
    loader: Option<&'a mut Loader<'a>>,
}

impl Ctx<'_> {
    fn warn(&mut self, msg: String) {
        if self.warnings.len() < MAX_WARNINGS {
            self.warnings.push(msg);
        } else {
            self.dropped += 1;
        }
    }

    fn skip(&mut self, what: &'static str) {
        *self.skipped.entry(what).or_insert(0) += 1;
    }

    /// Summaries of what was seen many times, added once at the end.
    fn report(&mut self) {
        if self.off_grid > 0 {
            self.warn(format!(
                "{} point(s) were not on the 1.27 mm grid and were moved to the nearest grid point; \
                 check the wiring of those places",
                self.off_grid
            ));
        }
        if self.unannotated > 0 {
            self.warn(format!(
                "{} part(s) have no reference yet (shown as `?`)",
                self.unannotated
            ));
        }
        let skipped = std::mem::take(&mut self.skipped);
        for (what, n) in skipped {
            self.warn(format!("{n} {what} not imported"));
        }
    }

    /// Millimetres to grid units, counting a point that is off the grid.
    fn grid(&mut self, mm: f64) -> Result<i32> {
        let g = mm / MM;
        if !g.is_finite() || g.abs() > f64::from(MAX_COORD) {
            return Err(invalid("a coordinate", format!("{mm} mm is out of range")));
        }
        let r = g.round();
        if (g - r).abs() * MM > GRID_TOLERANCE {
            self.off_grid += 1;
        }
        Ok(r as i32)
    }

    /// Like [`Ctx::grid`] for drawing only: no warning, nothing depends on the exact place.
    fn drawn(mm: f64) -> i32 {
        let g = (mm / MM).round();
        if g.is_finite() {
            g.clamp(-f64::from(MAX_COORD), f64::from(MAX_COORD)) as i32
        } else {
            0
        }
    }
}

fn invalid(context: &str, detail: impl Into<String>) -> Error {
    Error::Invalid {
        context: context.to_string(),
        detail: detail.into(),
    }
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_TEXT).collect()
}

fn num(n: Option<&Node>) -> Option<f64> {
    n?.text()?.parse().ok().filter(|v: &f64| v.is_finite())
}

/// The two numbers after the head of `(name x y ...)`.
fn pair(node: &Node) -> Option<(f64, f64)> {
    Some((num(node.args().first())?, num(node.args().get(1))?))
}

/// `(at x y angle)` of an item.
fn at(node: &Node) -> Option<(f64, f64, f64)> {
    let a = node.child("at")?;
    let (x, y) = pair(a)?;
    Some((x, y, num(a.args().get(2)).unwrap_or(0.0)))
}

/// The text of `(property "name" "value" ...)`.
fn properties(node: &Node) -> HashMap<String, String> {
    node.children("property")
        .filter_map(|p| {
            let key = p.args().first()?.text()?;
            let value = p.args().get(1)?.text()?;
            Some((key.to_string(), value.to_string()))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Library symbols

/// One unit of a library symbol, in Circuito's y-down frame.
#[derive(Default, Clone)]
struct Unit {
    pins: Vec<PinDef>,
    shapes: Vec<Shape>,
}

/// A symbol from the file's `lib_symbols`.
struct LibSym {
    /// The key placed symbols refer to: `Device:R`.
    key: String,
    power: bool,
    prefix: String,
    description: String,
    /// Unit 0 is common to every unit.
    units: BTreeMap<u32, Unit>,
}

fn pin_type(kind: &str) -> PinType {
    match kind {
        "input" => PinType::Input,
        "output" => PinType::Output,
        "bidirectional" | "tri_state" => PinType::Bidirectional,
        "power_in" => PinType::PowerIn,
        "power_out" => PinType::PowerOut,
        "open_collector" | "open_emitter" => PinType::OpenCollector,
        "free" => PinType::Unconnected,
        "no_connect" => PinType::Nc,
        _ => PinType::Passive,
    }
}

fn read_pin(cx: &mut Ctx<'_>, pin: &Node, owner: &str) -> Result<PinDef> {
    let kind = pin.args().first().and_then(Node::text).unwrap_or("passive");
    let (x, y, _) = at(pin).ok_or_else(|| invalid(owner, "a pin has no position"))?;
    let text = |name: &str| {
        pin.child(name)
            .and_then(|c| c.args().first())
            .and_then(Node::text)
            .map(clip)
            .unwrap_or_default()
    };
    Ok(PinDef {
        number: text("number").into(),
        name: text("name").into(),
        position: Point::new(cx.grid(x)?, cx.grid(-y)?),
        pin_type: pin_type(kind),
    })
}

fn fills(node: &Node) -> bool {
    node.child("fill")
        .and_then(|f| f.arg_text("type"))
        .is_some_and(|t| !matches!(t, "none" | "background"))
}

/// Centre, radius and the start and end angles (degrees, counter-clockwise, y up) of the arc
/// through three points. `None` when they are on one line.
fn arc_through(s: (f64, f64), m: (f64, f64), e: (f64, f64)) -> Option<((f64, f64), f64, f64, f64)> {
    let d = 2.0 * (s.0 * (m.1 - e.1) + m.0 * (e.1 - s.1) + e.0 * (s.1 - m.1));
    if d.abs() < 1e-9 {
        return None;
    }
    let sq = |p: (f64, f64)| p.0 * p.0 + p.1 * p.1;
    let ux = (sq(s) * (m.1 - e.1) + sq(m) * (e.1 - s.1) + sq(e) * (s.1 - m.1)) / d;
    let uy = (sq(s) * (e.0 - m.0) + sq(m) * (s.0 - e.0) + sq(e) * (m.0 - s.0)) / d;
    let angle = |p: (f64, f64)| (p.1 - uy).atan2(p.0 - ux).to_degrees();
    let (a_s, a_m, a_e) = (angle(s), angle(m), angle(e));
    let ccw = |from: f64, to: f64| (to - from).rem_euclid(360.0);
    let radius = ((s.0 - ux).powi(2) + (s.1 - uy).powi(2)).sqrt();
    if !radius.is_finite() {
        return None;
    }
    if ccw(a_s, a_m) <= ccw(a_s, a_e) {
        Some(((ux, uy), radius, a_s, a_e))
    } else {
        Some(((ux, uy), radius, a_e, a_s))
    }
}

fn read_shapes(unit: &mut Unit, node: &Node) {
    let p = |x: f64, y: f64| Point::new(Ctx::drawn(x), Ctx::drawn(-y));
    for g in node.items().iter().skip(1) {
        match g.head() {
            Some("rectangle") => {
                if let (Some(a), Some(b)) = (
                    g.child("start").and_then(pair),
                    g.child("end").and_then(pair),
                ) {
                    let (a, b) = (p(a.0, a.1), p(b.0, b.1));
                    unit.shapes.push(Shape::Rect {
                        min: Point::new(a.x.min(b.x), a.y.min(b.y)),
                        max: Point::new(a.x.max(b.x), a.y.max(b.y)),
                    });
                }
            }
            Some("polyline") => {
                let points: Vec<Point> = g
                    .child("pts")
                    .map(|c| {
                        c.children("xy")
                            .filter_map(pair)
                            .map(|(x, y)| p(x, y))
                            .collect()
                    })
                    .unwrap_or_default();
                if points.len() >= 2 {
                    let closed = points.len() > 2 && points.first() == points.last();
                    let mut points = points;
                    if closed {
                        points.pop();
                    }
                    unit.shapes.push(Shape::Polyline {
                        points,
                        closed,
                        filled: fills(g),
                    });
                }
            }
            Some("bezier") => {
                let pts: Vec<(f64, f64)> = g
                    .child("pts")
                    .map(|c| c.children("xy").filter_map(pair).collect())
                    .unwrap_or_default();
                if let (Some(a), Some(b)) = (pts.first(), pts.last()) {
                    unit.shapes.push(Shape::Polyline {
                        points: vec![p(a.0, a.1), p(b.0, b.1)],
                        closed: false,
                        filled: false,
                    });
                }
            }
            Some("circle") => {
                if let (Some(c), Some(r)) = (g.child("center").and_then(pair), g.arg_f64("radius"))
                {
                    let radius = Ctx::drawn(r).abs();
                    if radius > 0 {
                        unit.shapes.push(Shape::Circle {
                            center: p(c.0, c.1),
                            radius,
                        });
                    }
                }
            }
            Some("arc") => {
                let pt = |name: &str| g.child(name).and_then(pair);
                if let (Some(s), Some(m), Some(e)) = (pt("start"), pt("mid"), pt("end")) {
                    match arc_through(s, m, e) {
                        Some((c, r, a, b)) if Ctx::drawn(r) > 0 => unit.shapes.push(Shape::Arc {
                            center: p(c.0, c.1),
                            radius: Ctx::drawn(r),
                            start_deg: a.round() as i32,
                            end_deg: b.round() as i32,
                        }),
                        _ => unit.shapes.push(Shape::Polyline {
                            points: vec![p(s.0, s.1), p(m.0, m.1), p(e.0, e.1)],
                            closed: false,
                            filled: false,
                        }),
                    }
                }
            }
            _ => {}
        }
    }
}

/// `R_1_1` is unit 1, style 1 of `R`; a name that does not end that way is unit 0.
fn unit_and_style(name: &str) -> (u32, u32) {
    let mut parts = name.rsplit('_');
    let style = parts.next().and_then(|s| s.parse::<u32>().ok());
    let unit = parts.next().and_then(|s| s.parse::<u32>().ok());
    match (unit, style) {
        (Some(u), Some(s)) => (u, s),
        _ => (0, 0),
    }
}

fn read_lib_symbols(cx: &mut Ctx<'_>, root: &Node) -> Result<HashMap<String, LibSym>> {
    let mut libs: HashMap<String, LibSym> = HashMap::new();
    let Some(section) = root.child("lib_symbols") else {
        return Ok(libs);
    };
    let mut extends: Vec<(String, String)> = Vec::new();
    for sym in section.children("symbol") {
        let Some(key) = sym.args().first().and_then(Node::text).map(str::to_string) else {
            continue;
        };
        let props = properties(sym);
        let mut ls = LibSym {
            key: key.clone(),
            power: sym.child("power").is_some(),
            prefix: props
                .get("Reference")
                .map(|r| clip(r.trim_end_matches('?')))
                .unwrap_or_default(),
            description: props
                .get("Description")
                .map(|d| clip(d))
                .unwrap_or_default(),
            units: BTreeMap::new(),
        };
        if let Some(parent) = sym.arg_text("extends") {
            extends.push((key.clone(), parent.to_string()));
        }
        for sub in sym.children("symbol") {
            let name = sub.args().first().and_then(Node::text).unwrap_or_default();
            let (unit, style) = unit_and_style(name);
            // Style 2 is the alternate (De Morgan) drawing; the normal one is used.
            if style > 1 {
                continue;
            }
            let u = ls.units.entry(unit).or_default();
            for pin in sub.children("pin") {
                u.pins.push(read_pin(cx, pin, &key)?);
            }
            read_shapes(u, sub);
        }
        libs.insert(key, ls);
    }
    // A derived symbol has the pins and drawing of its parent.
    for (child, parent) in extends {
        let library = child.split_once(':').map_or("", |(l, _)| l);
        let parent_units = [format!("{library}:{parent}"), parent.clone()]
            .iter()
            .find_map(|k| libs.get(k))
            .map(|p| p.units.clone());
        match (parent_units, libs.get_mut(&child)) {
            (Some(units), Some(c)) if c.units.values().all(|u| u.pins.is_empty()) => {
                c.units = units
            }
            (None, Some(c)) if c.units.values().all(|u| u.pins.is_empty()) => {
                cx.warn(format!(
                    "symbol `{child}` extends `{parent}`, which the file does not define; it has no pins"
                ));
            }
            _ => {}
        }
    }
    Ok(libs)
}

// ---------------------------------------------------------------------------------------------
// Simulation behaviour of KiCad's own passive and semiconductor symbols

struct Behaviour {
    device: Device,
    pins: Vec<PinDef>,
    model: Option<&'static str>,
}

/// The pins numbered `order`, in that order, when the symbol has exactly those pins.
fn ordered(pins: &[PinDef], order: &[&str]) -> Option<Vec<PinDef>> {
    if pins.len() != order.len() {
        return None;
    }
    order
        .iter()
        .map(|n| pins.iter().find(|p| p.number == *n).cloned())
        .collect()
}

/// What a symbol of KiCad's `Device` library does in a simulation, when it is one of the plain
/// two- and three-terminal ones.
fn behaviour(key: &str, pins: &[PinDef]) -> Option<Behaviour> {
    // The names of KiCad's `Device` library mean the same in a project's own library.
    let (_, base) = key.split_once(':')?;
    let two = |device, order: &[&str], model| {
        ordered(pins, order).map(|pins| Behaviour {
            device,
            pins,
            model,
        })
    };
    match base {
        "R" | "R_Small" | "R_US" | "R_Small_US" => two(Device::Resistor, &["1", "2"], None),
        "C"
        | "C_Small"
        | "C_Polarized"
        | "C_Polarized_Small"
        | "C_Polarized_US"
        | "C_Polarized_Small_US"
        | "CP"
        | "CP_Small" => two(Device::Capacitor, &["1", "2"], None),
        "L" | "L_Small" | "L_US" | "L_Small_US" => two(Device::Inductor, &["1", "2"], None),
        // KiCad numbers the cathode 1 and the anode 2.
        "D" | "D_Small" | "D_Schottky" | "D_Schottky_Small" => {
            two(Device::Diode, &["2", "1"], Some("D"))
        }
        "LED" | "LED_Small" => two(Device::Diode, &["2", "1"], Some("LED")),
        "D_Zener" | "D_Zener_Small" => two(Device::Diode, &["2", "1"], Some("DZ")),
        _ => transistor(base, pins),
    }
}

/// `Q_NPN_BCE`, `Q_PMOS_GSD`: three letters name the pins 1, 2 and 3.
fn transistor(base: &str, pins: &[PinDef]) -> Option<Behaviour> {
    let mut parts = base.split('_');
    if parts.next()? != "Q" {
        return None;
    }
    let kind = parts.next()?;
    let letters: Vec<char> = parts.next()?.chars().collect();
    if parts.next().is_some() || letters.len() != 3 {
        return None;
    }
    let (device, model, want) = match kind {
        "NPN" => (Device::Npn, "NPN", ['C', 'B', 'E']),
        "PNP" => (Device::Pnp, "PNP", ['C', 'B', 'E']),
        "NMOS" => (Device::Nmos, "NMOS", ['D', 'G', 'S']),
        "PMOS" => (Device::Pmos, "PMOS", ['D', 'G', 'S']),
        _ => return None,
    };
    let numbers: Vec<String> = want
        .iter()
        .map(|w| {
            letters
                .iter()
                .position(|l| l == w)
                .map(|i| (i + 1).to_string())
        })
        .collect::<Option<_>>()?;
    let order: Vec<&str> = numbers.iter().map(String::as_str).collect();
    ordered(pins, &order).map(|pins| Behaviour {
        device,
        pins,
        model: Some(model),
    })
}

/// What KiCad's `Sim.*` properties say a placed symbol is in a simulation.
struct Sim {
    device: Device,
    /// The symbol's pin numbers in the order the device wants its pins.
    order: Vec<String>,
    /// The value to simulate with, when the properties give one.
    value: Option<String>,
    /// The `.model` the part uses, when the properties name one.
    model: Option<String>,
    /// Whether the symbol behaves differently from what its name already says (a plain `R` with
    /// its pins in order does not), so it needs a symbol of its own.
    variant: bool,
}

impl Sim {
    /// The symbol's pins with the device's own first, in its order; the others follow so they
    /// stay connected.
    fn arrange(&self, pins: &[PinDef]) -> Vec<PinDef> {
        let mut out: Vec<PinDef> = self
            .order
            .iter()
            .filter_map(|n| pins.iter().find(|p| p.number == n.as_str()).cloned())
            .collect();
        out.extend(
            pins.iter()
                .filter(|p| !self.order.iter().any(|n| p.number == n.as_str()))
                .cloned(),
        );
        out
    }

    /// The built-in model a transistor or diode falls back to when no model is named.
    fn default_model(&self) -> Option<&'static str> {
        match self.device {
            Device::Diode => Some("D"),
            Device::Npn => Some("NPN"),
            Device::Pnp => Some("PNP"),
            Device::Nmos => Some("NMOS"),
            Device::Pmos => Some("PMOS"),
            _ => None,
        }
    }
}

/// The names the pins of a device are called in `Sim.Pins`, in the order Circuito wants them.
fn device_pins(device: Device) -> &'static [&'static str] {
    match device {
        Device::VSource | Device::ISource => &["+", "-"],
        Device::Diode => &["A", "K"],
        Device::Npn | Device::Pnp => &["C", "B", "E"],
        Device::Nmos | Device::Pmos => &["D", "G", "S"],
        _ => &[],
    }
}

/// The symbol pin numbers in the order a device wants them. By name when `Sim.Pins` uses the
/// device's own pin names; otherwise the model's pins are taken to be in SPICE's order and
/// numbered, as KiCad reads `1=1 2=2` or `2=1 1=2`; with no `Sim.Pins` at all, the symbol's own pin
/// numbers in order.
fn device_order(device: Device, map: &[(String, String)], pins: &[PinDef]) -> Option<Vec<String>> {
    let want = device_pins(device);
    if map.is_empty() {
        let mut numbers: Vec<&PinDef> = pins.iter().collect();
        numbers.sort_by_key(|p| p.number.parse::<u32>().unwrap_or(u32::MAX));
        return (numbers.len() >= want.len()).then(|| {
            numbers
                .iter()
                .take(want.len())
                .map(|p| p.number.to_string())
                .collect()
        });
    }
    let named: Option<Vec<String>> = want
        .iter()
        .map(|w| {
            map.iter()
                .find(|(_, name)| name.eq_ignore_ascii_case(w))
                .map(|(n, _)| n.clone())
        })
        .collect();
    if named.is_some() {
        return named;
    }
    let mut numbered: Vec<(u32, &String)> = map
        .iter()
        .map(|(n, name)| name.parse::<u32>().ok().map(|k| (k, n)))
        .collect::<Option<_>>()?;
    numbered.sort();
    (numbered.len() >= want.len()).then(|| {
        numbered
            .iter()
            .take(want.len())
            .map(|(_, n)| (*n).clone())
            .collect()
    })
}

/// Whether the symbol is switched off for simulation (`Sim.Enable` 0 or `exclude_from_sim`).
fn excluded_from_sim(props: &HashMap<String, String>, item: &Node) -> bool {
    sim::prop(props, "Enable") == Some("0") || item.arg_text("exclude_from_sim") == Some("yes")
}

/// Say that a part's simulation properties cannot be run, and remember why for the part.
fn sim_skip(cx: &mut Ctx<'_>, msg: String) {
    cx.sim_failed = Some(msg.clone());
    sim_warn(cx, msg);
}

/// Say a simulation problem once per distinct text.
fn sim_warn(cx: &mut Ctx<'_>, msg: String) {
    if cx.sim_warned.insert(msg.clone()) {
        cx.warn(msg);
    }
}

/// The behaviour KiCad's `Sim.*` properties give a placed symbol, or `None` when it has none or
/// one Circuito cannot run (a sub-circuit, a raw SPICE line, a digital driver): that part then
/// takes part in the wiring only, and the reason is a warning.
fn read_sim(
    cx: &mut Ctx<'_>,
    props: &HashMap<String, String>,
    what: &str,
    lib: &LibSym,
    unit: u32,
) -> Option<Sim> {
    let letter = what.chars().next().map(|c| c.to_ascii_uppercase());
    let pins: Vec<PinDef> = [0, unit]
        .iter()
        .filter_map(|u| lib.units.get(u))
        .flat_map(|u| u.pins.iter().cloned())
        .collect();
    let raw_params = sim::prop(props, "Params").unwrap_or_default();
    let mut params = sim::parse_params(raw_params);
    let mut device_name = sim::prop(props, "Device").map(str::to_uppercase);
    // A raw SPICE line of a plain passive (`type="C" model="100n"`) is that passive.
    if device_name.as_deref() == Some("SPICE") {
        if let Some(t) = sim::param(&params, "type").map(str::to_uppercase) {
            if matches!(t.as_str(), "R" | "C" | "L") {
                if let Some(v) = sim::param(&params, "model").map(str::to_string) {
                    params = vec![(t.to_lowercase(), v)];
                    device_name = Some(t);
                }
            }
        }
    }
    // Plain R, C and L need no property: KiCad itself reads them from the reference.
    let device_name = device_name.or_else(|| match letter {
        Some('R') => Some("R".into()),
        Some('C') => Some("C".into()),
        Some('L') => Some("L".into()),
        _ => None,
    })?;
    let device = match device_name.as_str() {
        "R" => Device::Resistor,
        "C" => Device::Capacitor,
        "L" => Device::Inductor,
        "V" => Device::VSource,
        "I" => Device::ISource,
        "D" => Device::Diode,
        "NPN" => Device::Npn,
        "PNP" => Device::Pnp,
        "NMOS" => Device::Nmos,
        "PMOS" => Device::Pmos,
        other => {
            let name = sim::prop(props, "Name").unwrap_or_default();
            sim_skip(cx, format!(
                "{what}: the simulation model type `{other}` {name} is not simulated here; the part is kept for the wiring only"
            ));
            return None;
        }
    };
    let map = sim::prop(props, "Pins")
        .map(sim::pin_map)
        .unwrap_or_default();
    let order: Vec<String> = match device {
        Device::Resistor | Device::Capacitor | Device::Inductor => {
            let numbers: Vec<String> = if map.is_empty() {
                pins.iter().map(|p| p.number.to_string()).collect()
            } else {
                map.iter().map(|(n, _)| n.clone()).collect()
            };
            if numbers.len() != 2 {
                sim_skip(
                    cx,
                    format!(
                        "{what}: a two-terminal part with {} pins is not simulated",
                        numbers.len()
                    ),
                );
                return None;
            }
            numbers
        }
        _ => match device_order(device, &map, &pins) {
            Some(order) => order,
            None => {
                sim_skip(
                    cx,
                    format!(
                        "{what}: `Sim.Pins` does not say which pins are {}; the part is kept for the wiring only",
                        device_pins(device).join(", ")
                    ),
                );
                return None;
            }
        },
    };
    if order
        .iter()
        .any(|n| !pins.iter().any(|p| p.number == n.as_str()))
    {
        sim_skip(
            cx,
            format!("{what}: `Sim.Pins` names a pin the symbol does not have; not simulated"),
        );
        return None;
    }
    let mut sim = Sim {
        device,
        order,
        value: None,
        model: None,
        variant: true,
    };
    match device {
        Device::Resistor | Device::Capacitor | Device::Inductor => {
            let key = match device {
                Device::Resistor => "r",
                Device::Capacitor => "c",
                _ => "l",
            };
            sim.value = sim::param(&params, key).map(clip);
        }
        Device::VSource | Device::ISource => {
            match sim::source_text(
                sim::prop(props, "Type"),
                &params,
                props.get("Value").map(String::as_str),
            ) {
                Ok(text) => sim.value = Some(clip(&text)),
                Err(why) => {
                    sim_skip(
                        cx,
                        format!("{what}: {why}; the part is kept for the wiring only"),
                    );
                    return None;
                }
            }
        }
        _ => read_model(cx, props, what, &mut sim),
    }
    sim.variant = match behaviour(&lib.key, &pins) {
        Some(b) => !(b.device == sim.device && sim.arrange(&pins) == b.pins),
        None => true,
    };
    Some(sim)
}

/// The `.model` a diode or transistor names in `Sim.Library` and `Sim.Name`, read through the
/// loader. Without one the part uses the built-in model of its kind, which is said.
fn read_model(cx: &mut Ctx<'_>, props: &HashMap<String, String>, what: &str, sim: &mut Sim) {
    let (Some(file), Some(name)) = (sim::prop(props, "Library"), sim::prop(props, "Name")) else {
        sim_skip(
            cx,
            format!("{what}: no model library named; the built-in generic model is used"),
        );
        return;
    };
    let file = file
        .strip_prefix("${KIPRJMOD}/")
        .unwrap_or(file)
        .to_string();
    if !cx.libs.contains_key(&file) {
        let parsed = read_library(cx, &file);
        cx.libs.insert(file.clone(), parsed);
    }
    let found = cx
        .libs
        .get(&file)
        .and_then(Option::as_ref)
        .and_then(|m| m.get(&name.to_uppercase()))
        .cloned();
    let Some(model) = found else {
        sim_warn(cx, format!(
            "{what}: model `{name}` is not a plain .model card in `{file}` (a sub-circuit or an unsupported kind?); the built-in generic model is used"
        ));
        return;
    };
    let fits = matches!(
        (sim.device, model.kind),
        (Device::Diode, ModelKind::D)
            | (Device::Npn, ModelKind::Npn)
            | (Device::Pnp, ModelKind::Pnp)
            | (Device::Nmos, ModelKind::Nmos)
            | (Device::Pmos, ModelKind::Pmos)
    );
    if !fits {
        sim_warn(cx, format!(
            "{what}: model `{name}` in `{file}` is a {} model, which does not fit this part; the built-in generic model is used",
            model.kind
        ));
        return;
    }
    sim.model = Some(model.name.clone());
    if !cx.models.iter().any(|m| m.name == model.name) {
        cx.models.push(model);
    }
}

/// The `.model` cards of a library file, by upper-case name.
fn read_library(cx: &mut Ctx<'_>, file: &str) -> Option<BTreeMap<String, Model>> {
    if !safe_relative(file) {
        sim_warn(
            cx,
            format!("model library `{file}` cannot be read from here"),
        );
        return None;
    }
    let Some(loader) = cx.loader.as_mut() else {
        sim_warn(cx, format!("model library `{file}`: files are not read here; the built-in generic models are used"));
        return None;
    };
    let text = match loader(file) {
        Ok(t) => t,
        Err(why) => {
            sim_warn(cx, format!("model library `{file}` was not read: {why}"));
            return None;
        }
    };
    // A library has no title line of its own, so one is put first.
    match circuito_spice::parse(&format!("library\n{text}\n.end\n")) {
        Ok(p) => Some(p.netlist.models),
        Err(e) => {
            sim_warn(
                cx,
                format!("model library `{file}` was not understood: {e}"),
            );
            None
        }
    }
}

/// The symbol of one unit of a library symbol, added to the schematic once.
fn symbol_for(cx: &mut Ctx<'_>, lib: &LibSym, unit: u32, sim: Option<&Sim>) -> Result<String> {
    let multi = lib.units.keys().filter(|&&u| u > 0).count() > 1;
    let mut id = if multi {
        clip(&format!("{}#{unit}", lib.key))
    } else {
        clip(&lib.key)
    };
    // The same drawing behaves differently with a different `Sim.Device` or pin order, so each
    // behaviour is its own symbol.
    if let Some(s) = sim {
        id = clip(&format!("{id}~{:?}~{}", s.device, s.order.join(",")));
    }
    if cx.symbol_ids.contains(&id) {
        return Ok(id);
    }
    if cx.symbols.len() >= MAX_SYMBOLS {
        return Err(invalid(
            "the symbols",
            format!("more than {MAX_SYMBOLS} different symbols"),
        ));
    }
    let mut pins: Vec<PinDef> = Vec::new();
    let mut shapes: Vec<Shape> = Vec::new();
    for u in [0, unit] {
        if let Some(part) = lib.units.get(&u) {
            pins.extend(part.pins.iter().cloned());
            shapes.extend(part.shapes.iter().cloned());
        }
        if unit == 0 {
            break;
        }
    }
    let name = lib.key.split_once(':').map_or(lib.key.as_str(), |(_, n)| n);
    let (device, pins, model) = match (sim, behaviour(&lib.key, &pins)) {
        (Some(s), _) => (s.device, s.arrange(&pins), s.default_model()),
        (None, Some(b)) => (b.device, b.pins, b.model),
        (None, None) => (Device::Generic, pins, None),
    };
    cx.symbols.push(PartDef {
        id: id.clone().into(),
        name: clip(name).into(),
        prefix: if lib.prefix.is_empty() {
            "U".into()
        } else {
            lib.prefix.clone().into()
        },
        description: lib.description.clone().into(),
        device,
        pins,
        shapes,
        default_value: String::new().into(),
        default_model: model.map(Into::into),
        joined: Vec::new(),
    });
    cx.symbol_ids.insert(id.clone());
    Ok(id)
}

// ---------------------------------------------------------------------------------------------
// Sheets

fn rotation_of(angle: f64, what: &str, cx: &mut Ctx<'_>) -> Rotation {
    let steps = (angle / 90.0).round();
    if (angle - steps * 90.0).abs() > 0.01 {
        cx.warn(format!(
            "{what}: rotation {angle} degrees is not a multiple of 90; the nearest one is used"
        ));
    }
    rotate_by(steps as i64)
}

fn rotate_by(quarter_turns: i64) -> Rotation {
    match quarter_turns.rem_euclid(4) {
        1 => Rotation::R90,
        2 => Rotation::R180,
        3 => Rotation::R270,
        _ => Rotation::R0,
    }
}

/// KiCad's `(mirror x)` flips the symbol upside down and `(mirror y)` left to right, both before
/// the rotation. Circuito mirrors left to right before rotating, so `x` is that mirror plus a half
/// turn.
fn orientation(angle: f64, mirror: Option<&str>, what: &str, cx: &mut Ctx<'_>) -> (Rotation, bool) {
    let steps = (angle / 90.0).round() as i64;
    let rot = rotation_of(angle, what, cx);
    match mirror {
        Some("y") => (rot, true),
        Some("x") => (rotate_by(steps + 2), true),
        _ => (rot, false),
    }
}

fn is_ground(name: &str) -> bool {
    let n = name.to_lowercase();
    n == "0"
        || n.starts_with("gnd")
        || n.starts_with("vss")
        || n.starts_with("earth")
        || n.contains("gnd")
}

/// A label's name, or `None` for a bus label (not imported).
fn net_name(cx: &mut Ctx<'_>, node: &Node) -> Option<String> {
    let name = node.args().first().and_then(Node::text)?;
    if (name.contains('[') && name.contains("..")) || name.contains('{') {
        cx.skip("bus label(s)");
        return None;
    }
    Some(clip(name))
}

fn import_sheet(
    cx: &mut Ctx<'_>,
    root: &Node,
    name: &str,
    hier: &str,
    dir: &str,
    stack: &mut Vec<String>,
) -> Result<()> {
    if root.head() != Some("kicad_sch") {
        return Err(Error::WrongKind {
            expected: "KiCad schematic (.kicad_sch)",
            detail: format!(
                "the file starts with `{}`",
                root.head().unwrap_or("something that is not a list")
            ),
        });
    }
    if cx.sheets.len() >= MAX_SHEETS {
        return Err(invalid(
            "the sheets",
            format!("more than {MAX_SHEETS} sheets"),
        ));
    }
    let index = cx.sheets.len();
    cx.sheets.push(Sheet {
        name: clip(name),
        ..Sheet::default()
    });
    let libs = read_lib_symbols(cx, root)?;
    let mut sheet = Sheet {
        name: clip(name),
        ..Sheet::default()
    };
    for item in root.items().iter().skip(1) {
        match item.head() {
            Some("wire") => read_wire(cx, &mut sheet, item)?,
            Some("junction") => {
                if let Some((x, y, _)) = at(item) {
                    sheet.junctions.push(Junction {
                        position: Point::new(cx.grid(x)?, cx.grid(y)?),
                    });
                }
            }
            Some("no_connect") => {
                if let Some((x, y, _)) = at(item) {
                    sheet.no_connects.push(NoConnect {
                        position: Point::new(cx.grid(x)?, cx.grid(y)?),
                    });
                }
            }
            Some(kind @ ("label" | "global_label" | "hierarchical_label")) => {
                read_label(cx, &mut sheet, item, kind, hier)?;
            }
            Some("bus") => cx.skip("bus(es)"),
            Some("bus_entry") => cx.skip("bus entrie(s)"),
            Some("symbol") => place_symbol(cx, &mut sheet, item, &libs)?,
            Some("sheet") => place_sheet(cx, &mut sheet, item, hier, dir, stack)?,
            Some("text") => read_text(cx, item),
            _ => {}
        }
    }
    if let Some(slot) = cx.sheets.get_mut(index) {
        *slot = sheet;
    }
    Ok(())
}

/// SPICE directives written as text on a sheet: the analysis cards are kept; any other directive
/// (`.options`, `.param`, `.control` blocks) is said to be left out. A line that starts with `*`
/// is a comment, which is how KiCad users switch a card off.
fn read_text(cx: &mut Ctx<'_>, item: &Node) {
    let Some(text) = item.args().first().and_then(Node::text) else {
        return;
    };
    for line in text.lines().map(str::trim) {
        let word = line.split_whitespace().next().unwrap_or("").to_lowercase();
        if !word.starts_with('.') {
            continue;
        }
        if !matches!(
            word.as_str(),
            ".op" | ".dc" | ".ac" | ".tran" | ".noise" | ".tf"
        ) {
            if matches!(word.as_str(), ".end" | ".endc") {
                continue;
            }
            let msg = format!("the SPICE directive `{word}` on a sheet is not imported");
            sim_warn(cx, msg);
            continue;
        }
        let card: String = line.chars().take(MAX_TEXT).collect();
        match circuito_spice::parse(&format!("t\n{card}\n.end\n")) {
            Ok(p) => {
                for a in p.netlist.analyses {
                    if cx.analyses.len() < 1000 && !cx.analyses.contains(&a) {
                        cx.analyses.push(a);
                    }
                }
            }
            Err(e) => sim_warn(cx, format!("the card `{card}` was not understood: {e}")),
        }
    }
}

fn read_wire(cx: &mut Ctx<'_>, sheet: &mut Sheet, item: &Node) -> Result<()> {
    let mut points: Vec<Point> = Vec::new();
    if let Some(pts) = item.child("pts") {
        for (x, y) in pts.children("xy").filter_map(pair) {
            let p = Point::new(cx.grid(x)?, cx.grid(y)?);
            if points.last() != Some(&p) {
                points.push(p);
            }
        }
    }
    if points.len() > MAX_WIRE_VERTICES {
        return Err(invalid(
            "a wire",
            format!("more than {MAX_WIRE_VERTICES} vertices"),
        ));
    }
    if points.len() >= 2 {
        sheet.wires.push(Wire { points });
    }
    Ok(())
}

fn read_label(
    cx: &mut Ctx<'_>,
    sheet: &mut Sheet,
    item: &Node,
    kind: &str,
    hier: &str,
) -> Result<()> {
    let (Some(name), Some((x, y, _))) = (net_name(cx, item), at(item)) else {
        return Ok(());
    };
    let position = Point::new(cx.grid(x)?, cx.grid(y)?);
    let (name, scope) = match kind {
        "global_label" => (name, LabelScope::Global),
        "hierarchical_label" if !hier.is_empty() => {
            (clip(&format!("{hier}{name}")), LabelScope::Global)
        }
        "hierarchical_label" => {
            cx.warn(format!(
                "hierarchical label `{name}` on the top sheet has nothing to connect to; kept as a local label"
            ));
            (name, LabelScope::Local)
        }
        _ => (name, LabelScope::Local),
    };
    sheet.labels.push(Label {
        name,
        position,
        scope,
    });
    Ok(())
}

fn place_symbol(
    cx: &mut Ctx<'_>,
    sheet: &mut Sheet,
    item: &Node,
    libs: &HashMap<String, LibSym>,
) -> Result<()> {
    let lib_id = item.arg_text("lib_id").unwrap_or_default();
    let key = item.arg_text("lib_name").unwrap_or(lib_id);
    let props = properties(item);
    let reference = props.get("Reference").map_or("", String::as_str);
    let Some(lib) = libs.get(key).or_else(|| libs.get(lib_id)) else {
        cx.warn(format!(
            "symbol `{lib_id}` ({reference}) is not defined in the file's symbol library; skipped"
        ));
        return Ok(());
    };
    let Some((x, y, angle)) = at(item) else {
        return Ok(());
    };
    let unit = item.arg_f64("unit").map_or(1, |u| u.max(0.0) as u32);
    let mirror = item.arg_text("mirror");
    let what = if reference.is_empty() {
        lib_id
    } else {
        reference
    };
    let (rotation, mirrored) = orientation(angle, mirror, what, cx);

    // A power symbol is a net name on one pin. `PWR_FLAG` is the exception: it stays a part, so
    // the rules check still sees the power output it stands for.
    if lib.power && !lib_id.ends_with(":PWR_FLAG") {
        let pin = lib
            .units
            .values()
            .flat_map(|u| u.pins.iter())
            .next()
            .map(|p| p.position);
        let net = props
            .get("Value")
            .filter(|v| !v.trim().is_empty())
            .map_or_else(
                || lib.key.rsplit(':').next().unwrap_or(&lib.key),
                String::as_str,
            );
        let at_pin = pin.map_or(Point::new(0, 0), |p| {
            circuito_core::library::transform(p, rotation, mirrored)
        });
        sheet.power_ports.push(PowerPort {
            name: clip(net),
            position: Point::new(
                cx.grid(x)?.saturating_add(at_pin.x),
                cx.grid(y)?.saturating_add(at_pin.y),
            ),
            style: if is_ground(net) {
                PowerStyle::Ground
            } else {
                PowerStyle::Supply
            },
        });
        return Ok(());
    }

    cx.sim_failed = None;
    let sim = read_sim(cx, &props, what, lib, unit);
    let lib_id_for_part = symbol_for(cx, lib, unit, sim.as_ref().filter(|s| s.variant))?;
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    if lib.units.keys().filter(|&&u| u > 0).count() > 1 {
        fields.insert("unit".into(), unit.to_string());
    }
    if item.arg_text("dnp") == Some("yes") {
        fields.insert("dnp".into(), "yes".into());
    }
    let mut custom = props
        .iter()
        .filter(|(k, v)| {
            !matches!(k.as_str(), "Reference" | "Value") && !v.is_empty() && v.as_str() != "~"
        })
        .collect::<Vec<_>>();
    custom.sort();
    for (k, v) in custom.into_iter().take(48) {
        if v.chars().count() > MAX_TEXT || k.chars().count() > MAX_TEXT {
            continue;
        }
        let field = match k.as_str() {
            "Footprint" => "footprint".to_string(),
            "Datasheet" => "datasheet".to_string(),
            other => format!("kicad:{other}"),
        };
        fields.insert(field, v.clone());
    }
    if sim.is_none() && !excluded_from_sim(&props, item) {
        if let Some(why) = cx.sim_failed.take() {
            fields.insert("sim_unsupported".into(), clip(&why));
        }
    }
    if let Some(v) = props.get("Value").filter(|v| v.contains(';')) {
        fields.insert("kicad:Value".into(), clip(v));
    }
    let refdes = if reference.is_empty() { "?" } else { reference };
    if refdes.ends_with('?') {
        cx.unannotated += 1;
    }
    sheet.parts.push(Part {
        refdes: clip(refdes),
        lib_id: lib_id_for_part,
        value: sim
            .as_ref()
            .and_then(|s| s.value.clone())
            .or_else(|| {
                props
                    .get("Value")
                    .map(|v| clip(v.split(';').next().unwrap_or(v).trim()))
            })
            .unwrap_or_default(),
        position: Point::new(cx.grid(x)?, cx.grid(y)?),
        rotation,
        mirror: mirrored,
        model: sim.as_ref().and_then(|s| s.model.clone()),
        fields,
    });
    Ok(())
}

/// A relative file name that stays inside the folder it is read from.
fn safe_relative(file: &str) -> bool {
    !file.is_empty()
        && !file.starts_with('/')
        && !file.starts_with('\\')
        && !file.contains(':')
        && !file.split(['/', '\\']).any(|c| c == "..")
}

fn place_sheet(
    cx: &mut Ctx<'_>,
    sheet: &mut Sheet,
    item: &Node,
    hier: &str,
    dir: &str,
    stack: &mut Vec<String>,
) -> Result<()> {
    let props = properties(item);
    let find = |a: &str, b: &str| props.get(a).or_else(|| props.get(b)).cloned();
    let name = find("Sheetname", "Sheet name").unwrap_or_else(|| "Sheet".into());
    let file = find("Sheetfile", "Sheet file").unwrap_or_default();
    let path = format!("{hier}{name}");
    // The sheet's pins are the joints with its inside: one global label per pin, named so the
    // sub-sheet's hierarchical label of the same name joins it.
    for pin in item.children("pin") {
        let (Some(pin_name), Some((x, y, _))) = (pin.args().first().and_then(Node::text), at(pin))
        else {
            continue;
        };
        sheet.labels.push(Label {
            name: clip(&format!("{path}/{pin_name}")),
            position: Point::new(cx.grid(x)?, cx.grid(y)?),
            scope: LabelScope::Global,
        });
    }
    if !safe_relative(&file) {
        cx.warn(format!(
            "sheet `{path}` has the file name `{file}`, which cannot be read from here; its inside is not imported"
        ));
        return Ok(());
    }
    let joined = if dir.is_empty() {
        file.clone()
    } else {
        format!("{dir}/{file}")
    };
    if stack.contains(&joined) {
        cx.warn(format!(
            "sheet `{path}` includes `{joined}`, which includes it again; the inner one is skipped"
        ));
        return Ok(());
    }
    if stack.len() > MAX_SHEET_DEPTH {
        cx.warn(format!(
            "sheet `{path}` is nested deeper than {MAX_SHEET_DEPTH} levels; its inside is not imported"
        ));
        return Ok(());
    }
    let Some(loader) = cx.loader.as_mut() else {
        cx.warn(format!(
            "sheet `{path}` ({file}): sub-sheet files are not read here; its inside is not imported"
        ));
        return Ok(());
    };
    let text = match loader(&joined) {
        Ok(t) => t,
        Err(e) => {
            cx.warn(format!(
                "sheet `{path}`: {joined}: {e}; its inside is not imported"
            ));
            return Ok(());
        }
    };
    let child = match sexpr::parse(&text) {
        Ok(c) => c,
        Err(e) => {
            cx.warn(format!(
                "sheet `{path}`: {joined}: {e}; its inside is not imported"
            ));
            return Ok(());
        }
    };
    let child_dir = joined.rsplit_once('/').map_or("", |(d, _)| d).to_string();
    stack.push(joined.clone());
    let result = import_sheet(cx, &child, &path, &format!("{path}/"), &child_dir, stack);
    stack.pop();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_and_styles_are_read_from_sub_symbol_names() {
        assert_eq!(unit_and_style("R_1_1"), (1, 1));
        assert_eq!(unit_and_style("TL074_5_0"), (5, 0));
        assert_eq!(unit_and_style("R"), (0, 0));
    }

    #[test]
    fn an_arc_through_three_points_has_its_centre_and_direction() {
        // A quarter circle of radius 1 about the origin, drawn counter-clockwise from +x to +y.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let (c, r, a, b) = arc_through((1.0, 0.0), (s, s), (0.0, 1.0)).unwrap_or_default();
        assert!(c.0.abs() < 1e-9 && c.1.abs() < 1e-9 && (r - 1.0).abs() < 1e-9);
        assert!((a - 0.0).abs() < 1e-6 && (b - 90.0).abs() < 1e-6);
        // The same arc given the other way round has the same sweep.
        let (_, _, a2, b2) = arc_through((0.0, 1.0), (s, s), (1.0, 0.0)).unwrap_or_default();
        assert!((a2 - 0.0).abs() < 1e-6 && (b2 - 90.0).abs() < 1e-6);
        assert!(arc_through((0.0, 0.0), (1.0, 1.0), (2.0, 2.0)).is_none());
    }

    #[test]
    fn paths_that_leave_the_folder_are_refused() {
        assert!(safe_relative("power.kicad_sch"));
        assert!(safe_relative("sub/power.kicad_sch"));
        assert!(!safe_relative("../x.kicad_sch"));
        assert!(!safe_relative("/etc/passwd"));
        assert!(!safe_relative("C:\\x"));
        assert!(!safe_relative(""));
    }

    #[test]
    fn mirrors_become_a_mirror_and_a_half_turn() {
        let mut cx = Ctx {
            warnings: Vec::new(),
            dropped: 0,
            off_grid: 0,
            sheets: Vec::new(),
            symbols: Vec::new(),
            symbol_ids: HashSet::new(),
            skipped: BTreeMap::new(),
            unannotated: 0,
            models: Vec::new(),
            analyses: Vec::new(),
            libs: HashMap::new(),
            sim_warned: HashSet::new(),
            sim_failed: None,
            loader: None,
        };
        assert_eq!(
            orientation(90.0, None, "x", &mut cx),
            (Rotation::R90, false)
        );
        assert_eq!(
            orientation(90.0, Some("y"), "x", &mut cx),
            (Rotation::R90, true)
        );
        assert_eq!(
            orientation(90.0, Some("x"), "x", &mut cx),
            (Rotation::R270, true)
        );
        assert_eq!(
            orientation(270.0, Some("x"), "x", &mut cx),
            (Rotation::R90, true)
        );
        assert!(cx.warnings.is_empty());
    }
}
