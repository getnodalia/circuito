// SPDX-License-Identifier: MIT OR Apache-2.0
//! Drawing circuits: the whole of one from its code, and changes to the one on screen.

use std::collections::BTreeSet;

use circuito_core::library::Library;
use circuito_core::schematic::Schematic;
use circuito_erc::Severity;
use circuito_script::{apply, design_of, parse, print, Design, PrintOptions};
use serde_json::{json, Value};

use super::input::{add, entries, first, flag, head, maybe_text, maybe_word, text, words};
use crate::document::{Circuit, Kind};
use crate::workspace::{Open, Workspace};

/// The findings given at once.
const FINDINGS: usize = 60;
/// The longest text of a circuit or a deck taken from a call.
const LONGEST: usize = 400_000;

/// The parts there are to draw with and the footprints there are to put on a board.
pub(super) fn library() -> Value {
    let parts: Vec<Value> = Library::builtin()
        .parts()
        .iter()
        .map(|p| {
            let pins: Vec<String> = p
                .pins
                .iter()
                .map(|pin| match pin.name.as_ref() {
                    "~" => pin.number.to_string(),
                    name if name == pin.number.as_ref() => name.to_owned(),
                    name => format!("{} ({name})", pin.number),
                })
                .collect();
            let mut out = json!({"kind": p.id, "is": p.description, "pins_in_order": pins});
            if !p.default_value.is_empty() {
                add(&mut out, "usual_value", json!(p.default_value));
            }
            if let Some(model) = &p.default_model {
                add(&mut out, "usual_model", json!(model));
            }
            out
        })
        .collect();
    let packages: Vec<Value> = circuito_pcb::library::PACKAGES
        .iter()
        .map(|p| json!({"package": p.name, "is": p.label, "pads": p.pads}))
        .collect();
    json!({"parts": parts, "footprints": packages})
}

/// The circuit's code, when it has one.
fn code(s: &Schematic, layout: bool) -> Option<String> {
    (s.sheets.len() == 1 && s.symbols.is_empty())
        .then(|| print(&design_of(s), PrintOptions { layout }))
}

/// Everything about the open document: its code, or what stands for it.
pub(super) fn read(doc: &Open, input: &Value) -> Result<Value, String> {
    let layout = flag(input, "positions", false)?;
    if doc.is_board() {
        return super::board::summary(doc);
    }
    let Some(s) = &doc.circuit.schematic else {
        return Ok(json!({
            "name": doc.circuit.name(), "kind": "SPICE deck (read only here)",
            "deck": head(&doc.circuit.netlist_lines.join("\n"), 40_000),
        }));
    };
    let mut out = json!({"name": doc.circuit.name(), "kind": "schematic"});
    match code(s, layout) {
        Some(text) => add(&mut out, "code", json!(head(&text, 40_000))),
        None => {
            add(
                &mut out,
                "why_no_code",
                json!("it has several sheets or symbols of its own: change it with \"set\""),
            );
            add(&mut out, "sheets", sheets(doc, s));
        }
    }
    add(&mut out, "checks", findings(doc, 20));
    Ok(out)
}

/// The parts of each sheet with the net of each pin.
fn sheets(doc: &Open, s: &Schematic) -> Value {
    let lib = s.library();
    let mut left = 600usize;
    let all: Vec<Value> = s
        .sheets
        .iter()
        .enumerate()
        .map(|(i, sheet)| {
            let parts: Vec<Value> = sheet
                .parts
                .iter()
                .enumerate()
                .take_while(|_| {
                    left = left.saturating_sub(1);
                    left > 0
                })
                .map(|(j, part)| {
                    let pins: serde_json::Map<String, Value> = lib
                        .get(&part.lib_id)
                        .map(|d| {
                            d.pins
                                .iter()
                                .enumerate()
                                .map(|(k, pin)| {
                                    let net = doc.circuit.net_of_pin(i, j, k);
                                    (pin.number.to_string(), json!(net))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    json!({"ref": part.refdes, "kind": part.lib_id, "value": part.value,
                           "pins": pins})
                })
                .collect();
            json!({"sheet": i + 1, "name": sheet.name, "of": sheet.parts.len(), "parts": parts})
        })
        .collect();
    json!(all)
}

/// What the electrical rules check found, worst first.
pub(super) fn findings(doc: &Open, most: usize) -> Value {
    let Some(report) = &doc.circuit.report else {
        return json!([]);
    };
    let found = report.violations.iter().map(|v| {
        let level = match v.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "note",
        };
        json!(format!("{level} {}: {}", v.code, v.message))
    });
    first(found, most)
}

/// The full report of the rules check.
pub(super) fn check(doc: &Open) -> Value {
    if doc.is_board() {
        return super::board::check(doc, FINDINGS);
    }
    let (errors, warnings, notes) = doc.counts();
    let mut out = json!({
        "errors": errors, "warnings": warnings, "notes": notes,
        "findings": findings(doc, FINDINGS),
    });
    if let Some(why) = &doc.circuit.blocked {
        add(&mut out, "cannot_be_simulated", json!(why));
    }
    out
}

/// What the model needs to know after a change to a drawing.
fn after(doc: &Open) -> Value {
    let parts: usize = doc
        .circuit
        .schematic
        .as_ref()
        .map_or(0, |s| s.sheets.iter().map(|sh| sh.parts.len()).sum());
    let nets: Vec<String> = doc
        .circuit
        .extraction
        .as_deref()
        .map(|x| x.net_names.clone())
        .unwrap_or_default();
    let mut out = json!({
        "circuit": doc.circuit.name(), "parts": parts, "nets": first(nets, 200),
        "analyses": doc.analysis_lines(), "checks": findings(doc, 20),
    });
    if let Some(why) = &doc.circuit.blocked {
        add(&mut out, "cannot_be_simulated", json!(why));
    }
    out
}

/// The design a code describes, or all that is wrong with it by line.
fn design(code: &str) -> Result<Design, String> {
    if code.len() > LONGEST {
        return Err("the code is too long".to_owned());
    }
    let parsed = parse(code);
    if parsed.is_clean() {
        return Ok(parsed.design);
    }
    let wrong: Vec<String> = parsed
        .problems
        .iter()
        .take(20)
        .map(|d| format!("line {}: {}", d.line, d.problem))
        .collect();
    Err(format!(
        "nothing was drawn, the code has mistakes:\n{}",
        wrong.join("\n")
    ))
}

/// Draws a whole circuit from its code: a new one, or the open one made to match.
pub(super) fn draw(ws: &mut Workspace, input: &Value) -> Result<Value, String> {
    let mut wanted = design(text(input, "code")?)?;
    if let Some(title) = maybe_text(input, "title")? {
        wanted.title = title.trim().to_owned();
    }
    if wanted.parts.is_empty() {
        return Err("the code has no parts".to_owned());
    }
    if flag(input, "replace", false)? {
        let doc = drawing(ws)?;
        let current = whole(doc)?;
        let next = apply(current, &wanted).map_err(|e| e.to_string())?;
        put(doc, next, "Edit with the assistant");
        return Ok(after(doc));
    }
    let schematic = circuito_script::build(&wanted, None).map_err(|e| e.to_string())?;
    ws.open(Circuit::from_schematic(schematic));
    ws.show_opened();
    ws.active()
        .map(after)
        .ok_or_else(|| "no circuit".to_owned())
}

/// The open drawing, with what is typed in its code pane taken in.
fn drawing(ws: &mut Workspace) -> Result<&mut Open, String> {
    let doc = ws
        .active_mut()
        .ok_or("no circuit is open: draw one with draw_circuit")?;
    if doc.circuit.kind != Kind::Schematic || !doc.editable() {
        return Err(
            "what is open is not a drawing that can be changed: show the schematic with \
             show_document or draw a new one"
                .to_owned(),
        );
    }
    if !doc.script.is_clean() {
        return Err(
            "the person has code with mistakes in the code pane, which this would throw away: \
             tell them, or draw a new circuit"
                .to_owned(),
        );
    }
    Ok(doc)
}

/// The drawing, when it can be put as code.
fn whole(doc: &Open) -> Result<&Schematic, String> {
    doc.circuit
        .schematic
        .as_ref()
        .filter(|s| s.sheets.len() == 1 && s.symbols.is_empty())
        .ok_or_else(|| {
            "this drawing has several sheets or symbols of its own, so parts are not added or \
             removed here: only \"set\" works on it"
                .to_owned()
        })
}

/// Makes the drawing `next`, as one step to undo.
fn put(doc: &mut Open, next: Schematic, label: &str) {
    let count = |s: &Schematic| s.sheets.iter().map(|sh| sh.parts.len()).sum::<usize>();
    let grown = doc
        .circuit
        .schematic
        .as_ref()
        .is_none_or(|s| count(s) != count(&next));
    doc.edit(label, None, |s, _, items| {
        *s = next;
        items.clear();
    });
    if grown {
        doc.fit_pending = true;
    }
    doc.refresh();
}

/// Changes to the open drawing: values, parts out, lines of code in, analyses, title.
pub(super) fn edit(ws: &mut Workspace, input: &Value) -> Result<Value, String> {
    let doc = drawing(ws)?;
    let mut next = doc
        .circuit
        .schematic
        .clone()
        .ok_or("what is open has no drawing")?;
    for (refdes, change) in entries(input, "set")? {
        set(&mut next, refdes, change)?;
    }
    if let Some(title) = maybe_text(input, "title")? {
        next.title = title.trim().to_owned();
    }
    let gone: BTreeSet<String> = words(input, "remove")?
        .into_iter()
        .map(|w| w.to_uppercase())
        .collect();
    let more = maybe_text(input, "add")?.unwrap_or_default();
    let analyses = input.get("analyses").filter(|v| !v.is_null());
    if analyses.is_some() {
        let cards = design(&words(input, "analyses")?.join("\n"))?;
        if !cards.parts.is_empty() || !cards.models.is_empty() {
            return Err("\"analyses\" takes only lines such as \"tran 10u 5m\"".to_owned());
        }
        next.analyses = cards.analyses;
    }
    if !gone.is_empty() || !more.trim().is_empty() {
        whole(doc)?;
        let mut wanted = design_of(&next);
        for name in &gone {
            let before = wanted.parts.len();
            wanted.parts.retain(|p| p.refdes.to_uppercase() != *name);
            if wanted.parts.len() == before {
                return Err(format!("there is no part {name}"));
            }
        }
        let new = design(more)?;
        for part in new.parts {
            // A part written again is changed: same place, new nets or value.
            match wanted
                .parts
                .iter_mut()
                .find(|p| p.refdes.eq_ignore_ascii_case(&part.refdes))
            {
                Some(old) => {
                    let place = part.place.or(old.place);
                    *old = part;
                    old.place = place;
                }
                None => wanted.parts.push(part),
            }
        }
        for model in new.models {
            wanted
                .models
                .retain(|m| !m.name.eq_ignore_ascii_case(&model.name));
            wanted.models.push(model);
        }
        wanted.analyses.extend(new.analyses);
        next = apply(&next, &wanted).map_err(|e| e.to_string())?;
    }
    if doc.circuit.schematic.as_ref() == Some(&next) {
        return Err("nothing to change: that is how the circuit is already".to_owned());
    }
    put(doc, next, "Edit with the assistant");
    Ok(after(doc))
}

fn set(s: &mut Schematic, refdes: &str, change: &Value) -> Result<(), String> {
    let known = ["value", "model", "fields", "ref"];
    // `{"R1": "10k"}` is the value, which is what is changed most.
    let short;
    let change = if change.is_object() {
        change
    } else {
        short = json!({"value": change});
        &short
    };
    if let Some((key, _)) = change
        .as_object()
        .into_iter()
        .flatten()
        .find(|(k, _)| !known.contains(&k.as_str()))
    {
        return Err(format!(
            "\"{key}\" is not something to set; there are {}",
            known.join(", ")
        ));
    }
    let name = maybe_text(change, "ref")?.map(str::trim);
    if let Some(name) = name {
        let taken =
            s.sheets.iter().flat_map(|sh| &sh.parts).any(|p| {
                p.refdes.eq_ignore_ascii_case(name) && !p.refdes.eq_ignore_ascii_case(refdes)
            });
        let good = name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.chars().count() <= 32
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if taken || !good {
            return Err(format!("{refdes} cannot be called \"{name}\""));
        }
    }
    let lib = s.library();
    let part = s
        .sheets
        .iter_mut()
        .flat_map(|sh| &mut sh.parts)
        .find(|p| p.refdes.eq_ignore_ascii_case(refdes))
        .ok_or_else(|| format!("there is no part {refdes}"))?;
    if let Some(value) = maybe_word(change, "value")? {
        // The code's own reader says whether a value is one.
        if let Some(def) = lib.get(&part.lib_id).filter(|_| !value.is_empty()) {
            let nets: Vec<String> = (1..=def.pins.len()).map(|n| format!("x{n}")).collect();
            let line = format!("{}1:{} \"{value}\" {}", def.prefix, def.id, nets.join(" "));
            if Library::builtin().get(&part.lib_id).is_some() {
                design(&line).map_err(|_| {
                    format!("\"{value}\" is not a value for {refdes}, a {}", def.name)
                })?;
            }
        }
        part.value = value;
    }
    if let Some(model) = maybe_text(change, "model")? {
        part.model = Some(model.trim().to_uppercase()).filter(|m| !m.is_empty());
    }
    for (key, _) in entries(change, "fields")? {
        match change
            .get("fields")
            .map_or(Ok(None), |f| maybe_word(f, key))?
        {
            Some(v) if !v.is_empty() => part.fields.insert(key.clone(), v),
            _ => part.fields.remove(key),
        };
    }
    if let Some(name) = name {
        part.refdes = name.to_owned();
    }
    Ok(())
}

/// Opens a SPICE deck written in the call.
pub(super) fn deck(ws: &mut Workspace, input: &Value) -> Result<Value, String> {
    let deck = text(input, "deck")?;
    if deck.len() > LONGEST {
        return Err("the deck is too long".to_owned());
    }
    if deck.trim_start().starts_with('{') {
        return Err("a deck is SPICE text: a title line, then one element per line".to_owned());
    }
    let circuit = Circuit::from_text(None, deck)?;
    let mut out = json!({
        "deck": circuit.name(),
        "elements": circuit.netlist.as_ref().map_or(0, |n| n.elements.len()),
        "analyses": circuit.analyses().iter().map(ToString::to_string).collect::<Vec<_>>(),
    });
    if !circuit.warnings.is_empty() {
        add(&mut out, "warnings", first(circuit.warnings.clone(), 20));
    }
    ws.open(circuit);
    ws.show_opened();
    Ok(out)
}

/// The nets of a part by pin: number, name and net.
pub(super) fn pins(doc: &Open, refdes: &str) -> Option<(String, String, Vec<PinOn>)> {
    let s = doc.circuit.schematic.as_ref()?;
    let lib = s.library();
    s.sheets.iter().enumerate().find_map(|(i, sheet)| {
        let (j, part) = sheet
            .parts
            .iter()
            .enumerate()
            .find(|(_, p)| p.refdes.eq_ignore_ascii_case(refdes))?;
        let pins = lib
            .get(&part.lib_id)?
            .pins
            .iter()
            .enumerate()
            .map(|(k, pin)| PinOn {
                number: pin.number.to_string(),
                name: pin.name.to_string(),
                net: doc.circuit.net_of_pin(i, j, k).map(str::to_owned),
            })
            .collect();
        Some((part.lib_id.clone(), part.value.clone(), pins))
    })
}

/// A pin of a part and the net it is on.
pub(super) struct PinOn {
    pub number: String,
    pub name: String,
    pub net: Option<String>,
}
