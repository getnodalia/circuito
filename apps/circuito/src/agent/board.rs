// SPDX-License-Identifier: MIT OR Apache-2.0
//! Boards: one made from the circuit, its parts placed, its copper laid and checked.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use circuito_pcb::autoplace;
use circuito_pcb::autoroute::{autoroute, AutoOptions, AutoReport};
use circuito_pcb::board::{Board, Footprint, Id, NetClass, NetId, Outline, Thermal, Zone};
use circuito_pcb::drc::{Airwire, Severity, ViolationCode};
use circuito_pcb::edit::{self, Target};
use circuito_pcb::geom::point::Point;
use circuito_pcb::geom::region::Region;
use circuito_pcb::geom::Rect;
use circuito_pcb::layer::Layer;
use circuito_pcb::library;
use circuito_pcb::transform::pad_center;
use circuito_pcb::units::{Nm, MM};
use serde_json::{json, Value};

use super::circuit::{pins, PinOn};
use super::input::{
    add, at, entries, first, flag, list, maybe_number, maybe_point, maybe_size, maybe_text,
    maybe_word, mm, nm, point, text, words,
};
use crate::boardedit::fill_board;
use crate::document::{self, Circuit};
use crate::workspace::{Open, Workspace};

/// The room left between parts that are placed for the model.
const GAP: Nm = MM;
/// The distance from the edge of a board to the edge of its pours.
const INSET: Nm = MM / 2;
/// How long the router works before it gives what it has.
pub(super) const ROUTING: Duration = Duration::from_secs(80);
const PARTS: usize = 400;

fn why(e: circuito_pcb::PcbError) -> String {
    e.to_string()
}

fn board(doc: &Open) -> Result<&Arc<Board>, String> {
    doc.circuit.board.as_ref().ok_or_else(|| {
        "what is open is not a board: make one with make_board or show it with show_document"
            .to_owned()
    })
}

/// The pour outlines and the rest, without the copper that filling them makes, which the window
/// lays again by itself.
pub(super) fn drawn(board: &Board) -> Board {
    let mut board = board.clone();
    for zone in &mut board.zones {
        zone.filled.clear();
    }
    board
}

// --- What there is ----------------------------------------------------------------------------

fn layer_name(layer: Layer) -> String {
    match layer {
        Layer::FCu => "top".to_owned(),
        Layer::BCu => "bottom".to_owned(),
        other => other.name(),
    }
}

pub(super) fn layer(board: &Board, name: &str) -> Result<Layer, String> {
    let layer = match name.trim().to_lowercase().as_str() {
        "top" | "front" => Layer::FCu,
        "bottom" | "back" => Layer::BCu,
        _ => Layer::parse(name.trim()).map_err(why)?,
    };
    if board.copper_stack().contains(&layer) {
        return Ok(layer);
    }
    let there: Vec<String> = board.copper_stack().into_iter().map(layer_name).collect();
    Err(format!(
        "the board has no copper layer {name}; there are {}",
        there.join(", ")
    ))
}

fn part(board: &Board, fp: &Footprint) -> Value {
    let pads: serde_json::Map<String, Value> = fp
        .pads
        .iter()
        .map(|p| {
            let net = p.net.map(|n| board.net_name(Some(n)));
            (p.number.clone(), json!(net))
        })
        .collect();
    json!({
        "ref": fp.reference, "value": fp.value, "package": fp.package, "at": at(fp.position),
        "rotate": f64::from(fp.rotation) / 1000.0, "pads": pads,
    })
}

fn size(board: &Board) -> Option<Value> {
    let region = board.outline.as_ref()?.to_region(MM / 100).ok()?;
    let b = region.bbox();
    Some(json!({
        "width": mm(b.max.x - b.min.x), "height": mm(b.max.y - b.min.y), "corner": at(b.min),
    }))
}

/// The board as the model works on it.
pub(super) fn summary(doc: &Open) -> Result<Value, String> {
    let b = board(doc)?;
    let pours: Vec<Value> = b
        .zones
        .iter()
        .map(|z| {
            json!({"net": b.net_name(z.net), "layer": layer_name(z.layer),
                   "filled": !z.filled.is_empty()})
        })
        .collect();
    let mut out = json!({
        "name": doc.circuit.name(), "kind": "board", "copper_layers": b.copper_layers,
        "size_mm": size(b),
        "parts": first(b.footprints.iter().map(|f| part(b, f)), PARTS),
        "nets": first(b.nets.iter().map(|n| n.name.clone()), 400),
        "tracks": b.tracks.len(), "vias": b.vias.len(), "pours": pours,
    });
    let rules = b.design_rules();
    add(
        &mut out,
        "rules_mm",
        json!({
            "clearance": mm(rules.clearance.track_track),
            "smallest_track": mm(rules.min_track_width),
            "copper_to_edge": mm(rules.copper_to_edge),
            "usual_track": mm(edit::track_width_for(b, None)),
        }),
    );
    add(&mut out, "checks", check(doc, 20));
    Ok(out)
}

/// The pad nearest to a point, as `R1.2`.
fn pad_at(board: &Board, p: Point) -> Option<String> {
    let far = |c: Point| (c.x - p.x).unsigned_abs() + (c.y - p.y).unsigned_abs();
    board
        .footprints
        .iter()
        .flat_map(|f| f.pads.iter().map(move |pad| (f, pad)))
        .filter_map(|(f, pad)| Some((far(pad_center(f, pad).ok()?), f, pad)))
        .min_by_key(|(d, _, _)| *d)
        .filter(|(d, _, _)| *d < MM as u64)
        .map(|(_, f, pad)| format!("{}.{}", f.reference, pad.number))
}

fn missing(board: &Board, wires: &[Airwire], most: usize) -> Value {
    first(
        wires.iter().map(|w| {
            let end = |p: Point| pad_at(board, p).unwrap_or_else(|| at(p).to_string());
            format!(
                "{} from {} to {}",
                board.net_name(Some(w.net)),
                end(w.from),
                end(w.to)
            )
        }),
        most,
    )
}

/// What the design rules check says of the board as it is now.
pub(super) fn check(doc: &Open, most: usize) -> Value {
    let Some(b) = &doc.circuit.board else {
        return Value::Null;
    };
    let report = if doc.drc_rev == doc.rev {
        doc.circuit.drc.clone()
    } else {
        document::check_board(b).0.map(Arc::new)
    };
    let Some(report) = report else {
        return json!("the board could not be checked");
    };
    // What is not connected yet is listed on its own: on a board that is not routed it is most of
    // what there is to say, and would bury the rest.
    let own = || {
        report
            .violations
            .iter()
            .filter(|v| v.code != ViolationCode::Unconnected)
    };
    let count = |s: Severity| own().filter(|v| v.severity == s).count();
    let found = own().map(|v| {
        let level = match v.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let place = v.locations.first().map_or(Value::Null, |p| at(*p));
        json!(format!("{level}: {} at {place}", v.message))
    });
    json!({
        "errors": count(Severity::Error), "warnings": count(Severity::Warning),
        "findings": first(found, most),
        "unrouted": doc.airwires.len(), "missing": missing(b, &doc.airwires, most),
    })
}

// --- Making one -------------------------------------------------------------------------------

/// The footprint a part of a circuit goes with unless the call says another.
fn usual_package(kind: &str, pins: usize) -> &'static str {
    match kind {
        "C" => "C_0603",
        "C_POL" => "C_0805",
        "D" | "LED" | "ZENER" => "R_0805",
        "L" | "FUSE" => "R_1206",
        "NPN" | "PNP" | "NMOS" | "PMOS" => "SOT-23",
        "OPAMP" | "OPAMP_PWR" => "SOIC-8",
        "JUMPER" => "SolderJumper_2_Bridged",
        "NETTIE" => "NetTie_2",
        "V" | "I" | "SWITCH" if pins <= 4 => "PinHeader_1x02",
        "R" => "R_0603",
        _ if pins <= 2 => "PinHeader_1x02",
        _ if pins <= 4 => "PinHeader_1x04",
        _ => "SOIC-8",
    }
}

/// The pad each pin goes to unless the call says another: the pinout most parts of the kind have.
fn usual_pad(kind: &str, package: &str, pin: &PinOn, index: usize) -> String {
    let known = match (kind, package, pin.number.as_str()) {
        ("NPN" | "PNP", "SOT-23", "B") | ("NMOS" | "PMOS", "SOT-23", "G") => "1",
        ("NPN" | "PNP", "SOT-23", "E") | ("NMOS" | "PMOS", "SOT-23", "S") => "2",
        ("NPN" | "PNP", "SOT-23", "C") | ("NMOS" | "PMOS", "SOT-23", "D") => "3",
        // The cathode is pad 1 of a diode.
        ("D" | "LED" | "ZENER", _, "K") => "1",
        ("D" | "LED" | "ZENER", _, "A") => "2",
        _ if pin.number.parse::<u8>().is_ok() => &pin.number,
        _ => return (index + 1).to_string(),
    };
    known.to_owned()
}

/// A part to put on a board.
struct Wanted {
    refdes: String,
    value: String,
    package: String,
    /// The net of each pad.
    nets: BTreeMap<String, String>,
    at: Option<Point>,
    rotate: i32,
    /// What the pads were taken to be, for the model to check.
    pinout: Option<Value>,
}

fn turn(input: &Value) -> Result<Option<i32>, String> {
    Ok(maybe_number(input, "rotate")?.map(|d| (d.rem_euclid(360.0) * 1000.0).round() as i32))
}

/// The part `refdes` of the call, with what the circuit says of it.
fn wanted(doc: Option<&Open>, refdes: &str, input: &Value) -> Result<Option<Wanted>, String> {
    if flag(input, "skip", false)? {
        return Ok(None);
    }
    let of = doc.and_then(|d| pins(d, refdes));
    let package = match (maybe_text(input, "package")?, &of) {
        (Some(p), _) => p.trim().to_owned(),
        (None, Some((kind, _, pins))) => usual_package(kind, pins.len()).to_owned(),
        (None, None) => {
            return Err(format!(
                "{refdes} is not in the circuit, so it needs a \"package\" and the \"nets\" of \
                 its pads"
            ))
        }
    };
    let known = library::package(&package).ok_or_else(|| {
        let all: Vec<&str> = library::PACKAGES.iter().map(|p| p.name).collect();
        format!(
            "there is no footprint {package}; there are {}",
            all.join(", ")
        )
    })?;
    let mut nets = BTreeMap::new();
    let mut pinout = None;
    let moved = entries(input, "pins")?;
    if let Some((kind, _, pins)) = &of {
        let mut said = json!({});
        for (i, pin) in pins.iter().enumerate() {
            let own = moved.iter().find(|(k, _)| {
                k.eq_ignore_ascii_case(&pin.number) || k.eq_ignore_ascii_case(&pin.name)
            });
            let pad = match own {
                Some((k, _)) => maybe_word(input.get("pins").unwrap_or(&Value::Null), k)?
                    .ok_or_else(|| format!("the pad of pin {k} of {refdes} is missing"))?,
                None => usual_pad(kind, &package, pin, i),
            };
            let there = pad
                .parse::<usize>()
                .is_ok_and(|n| n >= 1 && n <= known.pads);
            if !there && (own.is_some() || pin.net.is_some()) {
                return Err(format!(
                    "{package} has pads 1 to {}, and pin {} of {refdes} needs one: use another \
                     package or say the pads in \"pins\"",
                    known.pads, pin.number
                ));
            }
            let name = if pin.name == "~" {
                &pin.number
            } else {
                &pin.name
            };
            add(&mut said, name, json!(pad));
            if let Some(net) = &pin.net {
                nets.insert(pad, net.clone());
            }
        }
        for (k, _) in &moved {
            let there = pins
                .iter()
                .any(|p| k.eq_ignore_ascii_case(&p.number) || k.eq_ignore_ascii_case(&p.name));
            if !there {
                return Err(format!("{refdes} has no pin {k}"));
            }
        }
        if pins.len() > 2 || matches!(kind.as_str(), "D" | "LED" | "ZENER" | "C_POL" | "V" | "I") {
            pinout = Some(said);
        }
    }
    for (pad, net) in entries(input, "nets")? {
        if !pad
            .parse::<usize>()
            .is_ok_and(|n| n >= 1 && n <= known.pads)
        {
            return Err(format!(
                "{refdes} has no pad {pad}: {package} has 1 to {}",
                known.pads
            ));
        }
        match net {
            Value::Null => nets.remove(pad),
            Value::String(net) => nets.insert(pad.clone(), net.clone()),
            _ => return Err(format!("the net of pad {pad} of {refdes} must be a name")),
        };
    }
    let value = match maybe_word(input, "value")? {
        Some(v) => v,
        None => of.map(|(_, v, _)| v).unwrap_or_default(),
    };
    Ok(Some(Wanted {
        refdes: refdes.to_owned(),
        value,
        package,
        nets,
        at: maybe_point(input, "at")?,
        rotate: turn(input)?.unwrap_or(0),
        pinout,
    }))
}

/// Puts a part on the board; where it goes is for later when the call does not say.
fn put(board: &mut Board, w: &Wanted) -> Result<Id, String> {
    if board
        .footprints
        .iter()
        .any(|f| f.reference.eq_ignore_ascii_case(&w.refdes))
    {
        return Err(format!("there is already a part {} on the board", w.refdes));
    }
    let id = edit::place_footprint(board, &w.package, w.at.unwrap_or(Point { x: 0, y: 0 }))
        .map_err(why)?;
    let value: String = w.value.chars().take(64).collect();
    edit::set_footprint_fields(board, id, &w.refdes, &value).map_err(why)?;
    edit::rotate_footprint(board, id, w.rotate).map_err(why)?;
    for (pad, net) in &w.nets {
        let net = edit::add_net(board, net).map_err(why)?;
        connect(board, id, pad, Some(net))?;
    }
    Ok(id)
}

fn connect(board: &mut Board, fp: Id, number: &str, net: Option<NetId>) -> Result<(), String> {
    let pads: Vec<Id> = board
        .footprint(fp)
        .into_iter()
        .flat_map(|f| &f.pads)
        .filter(|p| p.number.eq_ignore_ascii_case(number))
        .map(|p| p.id)
        .collect();
    if pads.is_empty() {
        return Err(format!("the part has no pad {number}"));
    }
    for pad in pads {
        edit::set_pad_net(board, fp, pad, net).map_err(why)?;
    }
    Ok(())
}

fn net(board: &Board, name: &str) -> Result<NetId, String> {
    board
        .nets
        .iter()
        .find(|n| n.name.eq_ignore_ascii_case(name.trim()))
        .map(|n| n.id)
        .ok_or_else(|| {
            let there: Vec<&str> = board.nets.iter().map(|n| n.name.as_str()).collect();
            format!(
                "the board has no net {name}; there are {}",
                super::input::head(&there.join(", "), 1500)
            )
        })
}

/// A pour over the whole board, or inside an outline.
fn pour(board: &mut Board, input: &Value) -> Result<(), String> {
    let of = net(board, text(input, "net")?)?;
    let on = layer(board, text(input, "layer")?)?;
    let corners = list(input, "outline")?;
    let outline = if corners.is_empty() {
        let edge = board
            .outline
            .as_ref()
            .ok_or("the board has no edge yet: give its \"size\" first")?
            .to_region(MM / 100)
            .map_err(why)?
            .bbox();
        let inset = INSET.max(board.design_rules().copper_to_edge);
        let (a, b) = (edge.min, edge.max);
        Region::polygon(vec![
            Point {
                x: a.x + inset,
                y: a.y + inset,
            },
            Point {
                x: b.x - inset,
                y: a.y + inset,
            },
            Point {
                x: b.x - inset,
                y: b.y - inset,
            },
            Point {
                x: a.x + inset,
                y: b.y - inset,
            },
        ])
    } else {
        let mut ring = corners
            .iter()
            .map(|c| point(c, "a corner of the pour"))
            .collect::<Result<Vec<_>, _>>()?;
        if circuito_pcb::geom::region::ring_area2(&ring) < 0 {
            ring.reverse();
        }
        Region::polygon(ring)
    }
    .map_err(why)?;
    let rules = board.design_rules();
    let id = board.next_id();
    board.zones.push(Zone {
        id,
        net: Some(of),
        layer: on,
        outline,
        clearance: maybe_size(input, "clearance")?
            .unwrap_or(rules.clearance.track_track.max(MM / 4)),
        min_width: rules.min_track_width.max(MM / 4),
        thermal: Thermal::default(),
        priority: 0,
        filled: Vec::new(),
    });
    Ok(())
}

/// The widths and clearances of a group of nets.
fn class(board: &mut Board, input: &Value) -> Result<(), String> {
    let name = text(input, "name")?.trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 {
        return Err("the \"name\" of a class is 1 to 64 characters".to_owned());
    }
    let nets = words(input, "nets")?
        .iter()
        .map(|n| net(board, n))
        .collect::<Result<BTreeSet<_>, _>>()?;
    let mut class = match board.net_classes.iter().find(|c| c.name == name) {
        Some(c) => c.clone(),
        None => {
            serde_json::from_value::<NetClass>(json!({"name": name})).map_err(|e| e.to_string())?
        }
    };
    class.track_width = maybe_size(input, "width")?.or(class.track_width);
    class.clearance = maybe_size(input, "clearance")?.or(class.clearance);
    class.via_diameter = maybe_size(input, "via")?.or(class.via_diameter);
    class.via_drill = maybe_size(input, "drill")?.or(class.via_drill);
    if class
        .via_drill
        .zip(class.via_diameter)
        .is_some_and(|(d, v)| d >= v)
    {
        return Err("the \"drill\" of a via must be smaller than the \"via\"".to_owned());
    }
    board.net_classes.retain(|c| c.name != name);
    board.net_classes.push(class);
    for n in &mut board.nets {
        if nets.contains(&n.id) {
            n.class.clone_from(&name);
        }
    }
    Ok(())
}

/// The outline from the origin, of a size in millimetres.
fn edge(input: &Value) -> Result<Option<(Nm, Nm)>, String> {
    let Some(size) = maybe_point(input, "size")? else {
        return Ok(None);
    };
    if size.x < 3 * MM || size.y < 3 * MM || size.x > 600 * MM || size.y > 600 * MM {
        return Err("\"size\" is [width, height] in mm, from 3 to 600".to_owned());
    }
    Ok(Some((size.x, size.y)))
}

/// Makes a board: from the circuit that is open, from a list of parts, or from both.
pub(super) fn make(ws: &mut Workspace, input: &Value) -> Result<Value, String> {
    let from = ws.active().filter(|d| d.circuit.schematic.is_some());
    let from = from.filter(|_| {
        !input
            .get("from_circuit")
            .is_some_and(|v| v == &json!(false))
    });
    let given = list(input, "parts")?;
    let mut parts: Vec<Wanted> = Vec::new();
    let mut seen = BTreeSet::new();
    for one in given {
        let refdes = text(one, "ref")?.trim().to_owned();
        if !seen.insert(refdes.to_uppercase()) {
            return Err(format!("{refdes} is twice in \"parts\""));
        }
        parts.extend(wanted(from, &refdes, one)?);
    }
    if let Some(s) = from.and_then(|d| d.circuit.schematic.as_ref()) {
        for p in s.sheets.iter().flat_map(|sh| &sh.parts) {
            if !seen.contains(&p.refdes.to_uppercase()) {
                parts.extend(wanted(from, &p.refdes, &json!({}))?);
            }
        }
    }
    if parts.is_empty() {
        return Err(
            "there is nothing to put on the board: draw the circuit first or give \"parts\""
                .to_owned(),
        );
    }
    if parts.len() > PARTS {
        return Err(format!("a board made here takes {PARTS} parts"));
    }
    let name = match maybe_text(input, "name")? {
        Some(n) => n.trim().to_owned(),
        None => from.map_or_else(|| "Board".to_owned(), |d| d.circuit.title.clone()),
    };
    let layers = maybe_number(input, "layers")?.unwrap_or(2.0);
    if layers != 2.0 && layers != 4.0 {
        return Err("\"layers\" is 2 or 4".to_owned());
    }
    let mut blank = Board::new(&name, layers as u8).map_err(why)?;
    let mut free = Vec::new();
    for w in &parts {
        let id = put(&mut blank, w)?;
        if w.at.is_none() {
            free.push(id);
        }
    }
    let fixed = edge(input)?;
    let (mut width, mut height) = match fixed {
        Some(size) => size,
        None => roomy(&blank)?,
    };
    // A board with no size given grows until its parts fit.
    let mut tries = 0;
    let mut made = loop {
        let mut b = blank.clone();
        b.outline = Some(Outline::rectangle(0, 0, width, height));
        match autoplace::place(&mut b, &free, GAP) {
            Ok(()) => break b,
            Err(e) if fixed.is_some() || tries >= 8 => return Err(why(e)),
            Err(_) => {
                tries += 1;
                width += width / 5;
                height += height / 5;
            }
        }
    };
    if fixed.is_none() && free.len() == parts.len() {
        trim(&mut made)?;
    }
    for c in list(input, "classes")? {
        class(&mut made, c)?;
    }
    for p in list(input, "pours")? {
        pour(&mut made, p)?;
    }
    made.validate().map_err(why)?;
    if !made.zones.is_empty() {
        made = fill_board(&made)?;
    }
    let pinouts: Vec<Value> = parts
        .iter()
        .filter_map(|w| {
            let pads = w.pinout.clone()?;
            Some(json!({"ref": w.refdes, "package": w.package, "pad_of_pin": pads}))
        })
        .collect();
    ws.open(Circuit::from_board(made));
    ws.show_opened();
    let mut out = ws.active().map_or(Err("no board".to_owned()), summary)?;
    if !pinouts.is_empty() {
        add(&mut out, "pinouts_to_verify", json!(pinouts));
    }
    add(
        &mut out,
        "next",
        json!("route_board lays the copper; compare the pinouts with the datasheet of each part"),
    );
    Ok(out)
}

/// Takes off the board the room its parts left over, but for a margin to run tracks in.
fn trim(board: &mut Board) -> Result<(), String> {
    let mut all: Option<Rect> = None;
    for f in &board.footprints {
        let b = autoplace::footprint_box(f).map_err(why)?;
        all = Some(all.map_or(b, |r| r.union(b)));
    }
    let Some(all) = all else {
        return Ok(());
    };
    let margin = 2 * GAP;
    let whole = |v: Nm| (v + MM - 1) / MM * MM;
    let (dx, dy) = (margin - all.min.x, margin - all.min.y);
    for f in &mut board.footprints {
        f.position = Point::new(f.position.x + dx, f.position.y + dy);
    }
    board.outline = Some(Outline::rectangle(
        0,
        0,
        whole(all.max.x + dx + margin),
        whole(all.max.y + dy + margin),
    ));
    Ok(())
}

/// A board of about three times the area of its parts, a little wider than high.
fn roomy(board: &Board) -> Result<(Nm, Nm), String> {
    let mut area = 0.0;
    let mut longest = 0;
    for f in &board.footprints {
        let b = autoplace::footprint_box(f).map_err(why)?;
        let (w, h) = (b.max.x - b.min.x + GAP, b.max.y - b.min.y + GAP);
        area += w as f64 * h as f64;
        longest = longest.max(w).max(h);
    }
    let height = (area * 3.0 / 1.4).sqrt();
    let tidy = |v: f64| {
        let step = 5 * MM;
        let v = (v as Nm).max(longest + 4 * MM);
        (v + step - 1) / step * step
    };
    let (w, h) = (tidy(height * 1.4), tidy(height));
    Ok((w.min(600 * MM), h.min(600 * MM)))
}

// --- Changing one -----------------------------------------------------------------------------

fn named(board: &Board, refdes: &str) -> Result<Id, String> {
    board
        .footprints
        .iter()
        .find(|f| f.reference.eq_ignore_ascii_case(refdes.trim()))
        .map(|f| f.id)
        .ok_or_else(|| format!("there is no part {refdes} on the board"))
}

/// Which tracks and vias go: all of them, or those of some nets.
fn clear(board: &mut Board, which: &Value) -> Result<(), String> {
    let of: Option<Vec<NetId>> = match which {
        Value::Bool(true) => None,
        Value::Array(names) => Some(
            names
                .iter()
                .map(|n| net(board, n.as_str().unwrap_or_default()))
                .collect::<Result<_, _>>()?,
        ),
        _ => return Err("\"clear_tracks\" is true or a list of nets".to_owned()),
    };
    let goes = |n: Option<NetId>| {
        of.as_ref()
            .is_none_or(|of| n.is_some_and(|n| of.contains(&n)))
    };
    board.tracks.retain(|t| !goes(t.net));
    board.vias.retain(|v| !goes(v.net));
    Ok(())
}

/// Everything a call changes, in the order it says.
fn change(b: &mut Board, input: &Value) -> Result<(), String> {
    if let Some((w, h)) = edge(input)? {
        b.outline = Some(Outline::rectangle(0, 0, w, h));
    }
    if let Some(which) = input
        .get("clear_tracks")
        .filter(|v| !v.is_null() && **v != false)
    {
        clear(b, which)?;
    }
    if flag(input, "clear_pours", false)? {
        b.zones.clear();
    }
    for refdes in words(input, "remove")? {
        let id = named(b, &refdes)?;
        edit::remove(b, Target::Footprint(id)).map_err(why)?;
    }
    let mut free = Vec::new();
    for one in list(input, "add")? {
        let refdes = text(one, "ref")?.trim().to_owned();
        let Some(w) = wanted(None, &refdes, one)? else {
            continue;
        };
        let id = put(b, &w)?;
        if w.at.is_none() {
            free.push(id);
        }
    }
    for one in list(input, "move")? {
        let refdes = text(one, "ref")?;
        let id = named(b, refdes)?;
        if let Some(to) = maybe_point(one, "at")? {
            edit::move_footprint(b, id, to).map_err(why)?;
        }
        if let Some(turned) = turn(one)? {
            let now = b.footprint(id).map_or(0, |f| f.rotation);
            edit::rotate_footprint(b, id, turned - now).map_err(why)?;
        }
    }
    for refdes in words(input, "place_again")? {
        free.push(named(b, &refdes)?);
    }
    if !free.is_empty() {
        autoplace::place(b, &free, GAP).map_err(why)?;
    }
    for (pad, to) in entries(input, "connect")? {
        let (refdes, number) = pad
            .split_once('.')
            .ok_or_else(|| format!("\"{pad}\" is not a pad: write it as U1.3"))?;
        let id = named(b, refdes)?;
        let to = match to {
            Value::Null => None,
            Value::String(name) => Some(edit::add_net(b, name).map_err(why)?),
            _ => return Err(format!("the net of {pad} must be a name or null")),
        };
        connect(b, id, number, to).map_err(|e| format!("{refdes}: {e}"))?;
    }
    for c in list(input, "classes")? {
        class(b, c)?;
    }
    for t in list(input, "tracks")? {
        let of = net(b, text(t, "net")?)?;
        let on = layer(b, maybe_text(t, "layer")?.unwrap_or("top"))?;
        let width = maybe_size(t, "width")?.unwrap_or_else(|| edit::track_width_for(b, Some(of)));
        let points = list(t, "points")?
            .iter()
            .map(|p| point(p, "a point of a track"))
            .collect::<Result<Vec<_>, _>>()?;
        edit::add_route(b, Some(of), on, width, &points).map_err(why)?;
    }
    for v in list(input, "vias")? {
        let of = net(b, text(v, "net")?)?;
        let to = maybe_point(v, "at")?.ok_or("a via needs \"at\"")?;
        let (pad, drill) = edit::via_size_for(b, Some(of));
        edit::add_via(b, Some(of), to, pad, drill).map_err(why)?;
    }
    for p in list(input, "pours")? {
        pour(b, p)?;
    }
    if let Some(v) = maybe_number(input, "clearance")? {
        let v = nm(v, "\"clearance\"")?;
        let mut rules = b.design_rules();
        rules.clearance = circuito_pcb::drc::ClearanceTable::uniform(v);
        rules.validate().map_err(why)?;
        b.rules = Some(rules);
    }
    Ok(())
}

/// Changes the open board, as one step to undo.
pub(super) fn edit(ws: &mut Workspace, input: &Value) -> Result<Value, String> {
    let doc = ws.active_mut().ok_or("no board is open")?;
    let mut next = (**board(doc)?).clone();
    change(&mut next, input)?;
    next.validate().map_err(why)?;
    if drawn(&next) == drawn(board(doc)?) {
        return Err("nothing to change: that is how the board is already".to_owned());
    }
    if !next.zones.is_empty() {
        next = fill_board(&next)?;
    }
    install(doc, next)?;
    summary(doc)
}

/// Makes the board `next` and checks it, as one step to undo.
fn install(doc: &mut Open, next: Board) -> Result<(), String> {
    let edge = |b: &Board| b.outline.clone();
    let grown = doc.circuit.board.as_deref().map(edge) != Some(edge(&next));
    doc.edit_board("Edit with the assistant", None, |b| {
        *b = next;
        Ok(())
    })?;
    // The pours are filled already.
    doc.fill_rev = doc.rev;
    if grown {
        doc.fit_pending = true;
    }
    if let Some((b, rev)) = doc.drc_wanted() {
        doc.drc_done(rev, document::check_board(&b).0);
    }
    Ok(())
}

// --- Routing ----------------------------------------------------------------------------------

/// A board routed off the window's thread, from the board it was then.
pub(super) struct Routed {
    pub from: Board,
    pub board: Board,
    pub report: AutoReport,
}

/// The work of `route_board` on the board that is open.
pub(super) fn routing(
    doc: &Open,
    input: &Value,
) -> Result<impl FnOnce() -> Result<Routed, String> + Send + 'static, String> {
    let from = (**board(doc)?).clone();
    let mut start = from.clone();
    if flag(input, "again", false)? {
        start.tracks.clear();
        start.vias.clear();
    }
    let names = words(input, "nets")?;
    let nets = if names.is_empty() {
        None
    } else {
        let nets = names.iter().map(|n| net(&from, n));
        Some(nets.collect::<Result<Vec<_>, _>>()?)
    };
    Ok(move || {
        let since = Instant::now();
        let mut board = start;
        let rules = board.design_rules();
        let options = AutoOptions {
            nets,
            keep_going: &|| since.elapsed() < ROUTING,
        };
        let report = autoroute(&mut board, &rules, &options).map_err(why)?;
        Ok(Routed {
            from: drawn(&from),
            board,
            report,
        })
    })
}

/// Puts the routed board in the document.
pub(super) fn routed(ws: &mut Workspace, done: Routed) -> Result<Value, String> {
    let doc = ws.active_mut().ok_or("no board is open")?;
    if drawn(board(doc)?) != done.from {
        return Err(
            "the board changed while it was being routed, so it was left alone: call route_board \
             again"
                .to_owned(),
        );
    }
    let left = missing(&done.board, &done.report.left, 40);
    let mut out = json!({
        "connections_laid": done.report.laid, "vias_added": done.report.vias,
        "still_missing": left,
    });
    if done.report.stopped {
        add(
            &mut out,
            "note",
            json!("it ran out of time: call route_board again to go on"),
        );
    } else if !done.report.left.is_empty() {
        add(
            &mut out,
            "note",
            json!(
                "give the board more room or four layers, move the parts in the way with \
                   edit_board, and call route_board with \"again\": true"
            ),
        );
    }
    if drawn(&done.board) != done.from {
        install(doc, done.board)?;
    }
    add(&mut out, "checks", check(doc, 20));
    Ok(out)
}
