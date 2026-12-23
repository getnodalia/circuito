// SPDX-License-Identifier: MIT OR Apache-2.0
//! Putting on screen what a call asks for: a document, a sheet, a plot, a part seen closely.

use std::collections::BTreeSet;

use serde_json::Value;

use super::input::{flag, list, maybe_number, maybe_text, maybe_word, point, words};
use super::{board, simulation};
use crate::document::Kind;
use crate::geometry::{self, Selection, View};
use crate::workspace::{Bottom, Open, Tab, Workspace};

/// How large a part looks when it is what is looked at: pixels per grid unit and per millimetre.
const SCHEMATIC_NEAR: f32 = 26.0;
const BOARD_NEAR: f32 = 42.0;

pub(super) fn kind(doc: &Open) -> &'static str {
    match doc.circuit.kind {
        Kind::Schematic => "schematic",
        Kind::Board => "board",
        Kind::Spice => "SPICE deck",
    }
}

/// The part the person has selected.
pub(super) fn picked(doc: &Open) -> Option<String> {
    if let Some(b) = &doc.circuit.board {
        let id = doc.picked_footprint()?;
        return b.footprint(id).map(|f| f.reference.clone());
    }
    doc.part_info().map(|p| p.refdes)
}

/// The document a call names, by its number or its name.
fn named(ws: &Workspace, which: &str) -> Result<usize, String> {
    let docs = ws.docs();
    let which = which.trim();
    let by_name = docs
        .iter()
        .position(|d| d.circuit.name().eq_ignore_ascii_case(which));
    let by_number = which
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|i| *i < docs.len());
    by_name.or(by_number).ok_or_else(|| {
        let there: Vec<String> = docs
            .iter()
            .enumerate()
            .map(|(i, d)| format!("{} {}", i + 1, d.circuit.name()))
            .collect();
        if there.is_empty() {
            "nothing is open".to_owned()
        } else {
            format!(
                "there is no document {which}; there are {}",
                there.join(", ")
            )
        }
    })
}

pub(super) fn show(ws: &mut Workspace, input: &Value) -> Result<(), String> {
    if let Some(which) = maybe_word(input, "document")? {
        let i = named(ws, &which)?;
        if ws.active_index() != Some(i) {
            ws.activate(i);
            ws.show_opened();
        }
    }
    let doc = ws.active_mut().ok_or("nothing is open")?;
    if let Some(n) = maybe_number(input, "sheet")? {
        let sheets = doc.circuit.schematic.as_ref().map_or(0, |s| s.sheets.len());
        let i = (0..sheets)
            .find(|i| (i + 1) as f64 == n)
            .ok_or_else(|| format!("there is no sheet {n}; there are {sheets}"))?;
        if doc.sheet != i {
            doc.sheet = i;
            doc.fit_pending = true;
        }
    }
    if input.get("layers").is_some_and(|l| !l.is_null()) {
        layers(doc, input)?;
    }
    if flag(input, "fit", false)? {
        doc.fit_pending = true;
    }
    if let Some(near) = input.get("near").filter(|n| !n.is_null()) {
        look_at(doc, near)?;
        if !doc.is_board() {
            ws.tab = Tab::Schematic;
        }
    }
    match maybe_text(input, "tab")? {
        None => {}
        Some("schematic") => ws.tab = Tab::Schematic,
        Some("netlist") => ws.tab = Tab::Netlist,
        Some(_) => return Err("\"tab\" is schematic or netlist".to_owned()),
    }
    match maybe_text(input, "panel")? {
        None => {}
        Some("simulation") => ws.bottom = Bottom::Simulation,
        Some("checks") => ws.bottom = Bottom::Rules,
        Some(_) => return Err("\"panel\" is simulation or checks".to_owned()),
    }
    let signals = !list(input, "signals")?.is_empty();
    if signals || input.get("analysis").is_some_and(|a| !a.is_null()) {
        plot(ws, input)?;
    }
    Ok(())
}

fn layers(doc: &mut Open, input: &Value) -> Result<(), String> {
    let board = doc
        .circuit
        .board
        .clone()
        .ok_or("\"layers\" are of a board, and what is open is not one")?;
    let wanted = words(input, "layers")?
        .iter()
        .map(|l| board::layer(&board, l))
        .collect::<Result<BTreeSet<_>, _>>()?;
    for layer in board.copper_stack() {
        let hide = !wanted.is_empty() && !wanted.contains(&layer);
        if hide != doc.pcb.hidden.contains(&layer) {
            doc.pcb.toggle_layer(layer);
        }
    }
    Ok(())
}

/// Brings a part, or a point of a board, to the middle of the drawing.
fn look_at(doc: &mut Open, near: &Value) -> Result<(), String> {
    if let Some(b) = doc.circuit.board.clone() {
        let to = match near.as_str() {
            Some(refdes) => b
                .footprints
                .iter()
                .find(|f| f.reference.eq_ignore_ascii_case(refdes.trim()))
                .map(|f| f.position)
                .ok_or_else(|| format!("there is no part {refdes} on the board"))?,
            None => point(near, "\"near\"")?,
        };
        doc.view = View {
            // The board is drawn in millimetres with y down.
            centre: ((to.x as f64 / 1e6) as f32, (-to.y as f64 / 1e6) as f32),
            zoom: BOARD_NEAR,
        };
        doc.fit_pending = false;
        return Ok(());
    }
    let refdes = near
        .as_str()
        .ok_or("on a schematic \"near\" is the name of a part")?;
    let schematic = doc
        .circuit
        .schematic
        .as_ref()
        .ok_or("what is open has no drawing")?;
    let selection = schematic
        .sheets
        .iter()
        .enumerate()
        .find_map(|(sheet, s)| {
            let part = s
                .parts
                .iter()
                .position(|p| p.refdes.eq_ignore_ascii_case(refdes.trim()))?;
            Some(Selection::Part { sheet, part })
        })
        .ok_or_else(|| format!("there is no part {refdes}"))?;
    let centre = geometry::centre_of(schematic, selection).ok_or("the part has no place")?;
    doc.sheet = selection.sheet();
    doc.view = View {
        centre,
        zoom: SCHEMATIC_NEAR,
    };
    doc.fit_pending = false;
    Ok(())
}

/// Shows the plot of an analysis, with only the signals asked for.
fn plot(ws: &mut Workspace, input: &Value) -> Result<(), String> {
    let doc = ws.active().ok_or("nothing is open")?;
    if doc.is_board() {
        return Err("a board has no plots".to_owned());
    }
    let one = input.get("analysis").is_some_and(|a| !a.is_null());
    let index = if one {
        simulation::picked(doc, input)?
            .first()
            .copied()
            .unwrap_or(0)
    } else {
        doc.analysis
    };
    ws.choose_analysis(index);
    ws.bottom = Bottom::Simulation;
    let wanted = words(input, "signals")?;
    if wanted.is_empty() {
        return Ok(());
    }
    let doc = ws.active_mut().ok_or("nothing is open")?;
    let result = doc
        .result()
        .ok_or("that analysis has not run: call simulation first")?
        .clone();
    let names: Vec<String> = result
        .table
        .signals
        .iter()
        .map(|s| s.name.clone())
        .collect();
    let squeeze = |s: &str| s.replace(' ', "").to_lowercase();
    if let Some(no) = wanted
        .iter()
        .find(|w| !names.iter().any(|n| squeeze(n) == squeeze(w)))
    {
        return Err(format!(
            "there is no signal {no}; there are {}",
            names.join(", ")
        ));
    }
    doc.hidden = names
        .into_iter()
        .filter(|n| !wanted.iter().any(|w| squeeze(n) == squeeze(w)))
        .collect();
    doc.invalidate_plot();
    Ok(())
}
