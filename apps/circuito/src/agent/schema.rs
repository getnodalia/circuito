// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the model is told: how to work in Circuito, and the shape of every tool.

use nodalia_assistant::ToolSpec;
use serde_json::{json, Value};

/// How to work here. The model reads it once, before the conversation.
pub(super) const GUIDE: &str = r#"You work inside Circuito, an application for electronics with engines of its own: schematics, circuit simulation, printed circuit boards and controller (PLC) programs. The person sees what you make on screen while you make it.

HOW TO WORK
- Take a whole project to its end: choose the circuit, size its parts, draw it, simulate it, compare the numbers with what was asked, correct it, and make its board when there is to be one. Do not stop at a plan and do not ask for what you can assume: choose sensible values, use standard series (E12, E24) and say what you assumed.
- Never state a number you did not get from a tool or work out in front of the person. Check a simulation against a hand calculation and say how far apart they are.
- Leave no error in the rules check (check). Explain each warning you leave.
- Say what the model leaves out: tolerances, temperature, ideal op-amps, parasitics. Do not call anything certified or safe to build, and warn of mains voltage, high current and stored charge.
- Look at your work with view after you draw a circuit, simulate it or route a board, and correct what looks wrong before you finish.
- You cannot save, open or export files: tell the person to do it when the work is worth keeping.

CIRCUIT CODE (draw_circuit, edit_circuit)
One line per part: NAME[:KIND] [VALUE] NET NET ... with one net per pin in the order of the pins, or pin=net. Comments start with #. Everything is placed and wired by itself.
  title Common emitter stage
  V1 12 vcc gnd                              source: + then -
  V2 "SIN(0 10m 1k) AC 1" in gnd             values with spaces go in quotes; also PULSE(v1 v2 delay rise fall width period), PWL(t v ...), DC 5 AC 1
  R1 47k vcc base
  C1 10u in base
  Q1:NPN c=out b=base e=emi model=QFAST      kinds: call library for all of them and their pins
  U1:OPAMP +=a -=b out=y
  model QFAST npn bf=200 is=1e-14            kinds: D NPN PNP NMOS PMOS SW OPAMP
  op
  tran 10u 5m                                step, end, [start], [longest step], [uic]
  ac dec 20 10 100k                          dec|oct|lin, points, from, to; needs a source with AC 1
  dc V1 0 10 0.5                             source, from, to, step
The first letters give the kind when none is written: R C L V I D LED Z Q (NPN) M (NMOS) U (op-amp) S (switch) T (transformer) F (fuse) RV (potentiometer). Suffixes: p n u m k M (or meg) G. gnd or 0 is ground, and every circuit needs it; vcc, +5v, -12v and the like are drawn as supplies; _ marks a pin left open on purpose. Give the nets you will read a name (in, out).
Fields go after the nets: ic= (capacitor, inductor), ratio= and k= (transformer), wiper= (potentiometer), model=. A position @x,y with r90, r180, r270 or mirror is optional: leave it out unless the drawing has to be tidied.
draw_circuit opens a new circuit; with "replace": true it makes the open one match, keeping where parts are. edit_circuit changes values, adds lines and removes parts.
For a circuit that has to be a real SPICE deck (subcircuits, behavioural sources), use open_deck.

SIMULATION (simulation)
It runs what has not run and gives each signal measured: minimum, maximum, mean, rms, frequency, and in ac the gain in dB and the -3 dB points. Name the signals you want (V(out), I(R1), V(a,b)) and read values at given times or frequencies with "at". In a transient make the step at most a fiftieth of the fastest period and leave time for it to settle: measure from "from".

BOARDS (make_board, edit_board, route_board)
Units are millimetres, the origin is the lower left corner and y goes up. make_board takes the open circuit: each part becomes a footprint with its nets, placed without overlaps, as a new document. Supplies and signal sources (V, I) become connectors. Give "parts" to choose packages, places and pinouts, to skip a part, or to add ones that are not in the circuit (connectors, decoupling capacitors, mounting parts). The pinouts it assumes are the usual ones: check them against the datasheet of the real part and tell the person which part they are for.
Then: connectors at the edges, decoupling capacitors beside the supply pins, a ground pour on the bottom layer, wider tracks for power through "classes" (about 1 mm per 2 A at 35 µm), and route_board. If something is left to route, move parts, give more room or use four layers, and route again with "again": true. A board is done when check has no error and nothing is unrouted.

CONTROLLERS (run_plc)
A PROGRAM in IEC 61131-3 Structured Text, or a LADDER as text, run scan by scan in simulated time with the inputs you set: check every state, the start, the stop and the faults. It is a simulation: nothing here is connected to equipment, and a safety function needs its own certified hardware.
A ladder: LADDER name, the VAR blocks, then rungs such as RUNG [ start_pb | run ] /stop_pb BOX TON delay ( PT := T#3s ) -> ( run ) ( S started ) END_RUNG, and END_LADDER."#;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object", "properties": properties, "required": required,
        "additionalProperties": false,
    })
}

fn tool(name: &str, description: &str, schema: Value) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        schema,
        read_only: false,
        visual: false,
    }
}

fn reads(name: &str, description: &str, schema: Value) -> ToolSpec {
    ToolSpec {
        read_only: true,
        ..tool(name, description, schema)
    }
}

fn word(what: &str) -> Value {
    json!({"type": "string", "description": what})
}

fn number(what: &str) -> Value {
    json!({"type": "number", "description": what})
}

fn yes(what: &str) -> Value {
    json!({"type": "boolean", "description": what})
}

fn names(what: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": what})
}

fn list(of: Value, what: &str) -> Value {
    json!({"type": "array", "items": of, "description": what})
}

/// Keys the model chooses, each with a value of one shape.
fn map(of: Value, what: &str) -> Value {
    json!({"type": "object", "additionalProperties": of, "description": what})
}

fn point(what: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2,
           "description": what})
}

/// A value, written as a number or as text.
fn value(what: &str) -> Value {
    json!({"type": ["string", "number"], "description": what})
}

fn part(circuit: bool) -> Value {
    let mut fields = json!({
        "ref": word("U1"),
        "package": word("a footprint of the library"),
        "value": value("what is written beside it"),
        "nets": map(json!({"type": ["string", "null"]}), "the net of each pad by its number"),
        "at": point("the centre, in mm; left out, it is placed"),
        "rotate": number("degrees, anticlockwise"),
    });
    if circuit {
        super::input::add(
            &mut fields,
            "pins",
            map(
                value("a pad number"),
                "the pad each pin of the circuit goes to, by the pin's name or number",
            ),
        );
        super::input::add(&mut fields, "skip", yes("leave it off the board"));
    }
    object(fields, &["ref"])
}

fn classes() -> Value {
    list(
        object(
            json!({
                "name": word("Power"),
                "nets": names("the nets in it"),
                "width": number("of its tracks, mm"),
                "clearance": number("mm"),
                "via": number("diameter, mm"),
                "drill": number("mm"),
            }),
            &["name", "nets"],
        ),
        "groups of nets with widths of their own",
    )
}

fn pours() -> Value {
    list(
        object(
            json!({
                "net": word("GND"),
                "layer": word("top, bottom, In1.Cu, In2.Cu"),
                "outline": list(point("x and y"), "its corners; left out, the whole board"),
                "clearance": number("mm"),
            }),
            &["net", "layer"],
        ),
        "areas filled with the copper of a net",
    )
}

/// What to put on screen, for `show_document` and `view`.
fn showing() -> Value {
    json!({
        "document": value("its number or name in context; left out, the one on screen"),
        "tab": {"type": "string", "enum": ["schematic", "netlist"]},
        "panel": {"type": "string", "enum": ["simulation", "checks"],
                  "description": "what the panel under the drawing shows"},
        "sheet": number("of a schematic, from 1"),
        "analysis": value("the one to plot: its number, or its card such as \"tran\""),
        "signals": names("the only ones to plot"),
        "near": json!({"anyOf": [{"type": "string"}, point("x and y in mm, on a board")],
                       "description": "a part to look at closely, or a point of a board"}),
        "layers": names("the only copper layers to show, on a board: top, bottom; [] shows all"),
        "fit": yes("show the whole drawing"),
    })
}

pub(super) fn tools() -> Vec<ToolSpec> {
    let picture = ToolSpec {
        visual: true,
        ..reads(
            "view",
            "A picture of the window as the person sees it, without the chat: the drawing or the \
             board, and the plots or the findings under it. Say what to show first.",
            object(showing(), &[]),
        )
    };
    vec![
        reads(
            "library",
            "Every kind of part with its pins in order, and every footprint.",
            object(json!({}), &[]),
        ),
        reads(
            "read_circuit",
            "What is open: the code of a circuit, or the parts, nets and state of a board.",
            object(
                json!({"positions": yes("with the place of each part in the code")}),
                &[],
            ),
        ),
        tool(
            "draw_circuit",
            "Draws a circuit from its code, as a new document or, with \"replace\", over the open \
             one.",
            object(
                json!({
                    "code": word("the circuit's code"),
                    "title": word("its name"),
                    "replace": yes("make the open circuit match the code"),
                }),
                &["code"],
            ),
        ),
        tool(
            "edit_circuit",
            "Changes the open circuit in one step.",
            object(
                json!({
                    "set": map(
                        json!({"anyOf": [value("the value"), object(json!({
                            "value": value("10k"),
                            "model": word("a model card"),
                            "ref": word("a new name"),
                            "fields": map(value("the value of the field"), "ic, ratio, k, wiper"),
                        }), &[])]}),
                        "by part: {\"R1\": \"4.7k\", \"C1\": {\"fields\": {\"ic\": 0}}}",
                    ),
                    "remove": names("parts to take out"),
                    "add": word("lines of code: new parts, models, or parts written again"),
                    "analyses": names("all the analyses from now on, such as \"ac dec 20 10 1meg\""),
                    "title": word("a new name"),
                }),
                &[],
            ),
        ),
        tool(
            "open_deck",
            "Opens a SPICE deck written here, to simulate it: a title line, then elements, .model, \
             .subckt and analyses.",
            object(json!({"deck": word("the text of the deck")}), &["deck"]),
        ),
        reads(
            "simulation",
            "Runs the analyses of the open circuit that have not run, waits, and gives the \
             signals measured.",
            object(
                json!({
                    "analysis": value("one of them: its number, or its card such as \"tran\""),
                    "signals": names("V(out), I(R1), V(a,b); left out, all"),
                    "from": number("measure from this time or frequency"),
                    "to": number("measure up to this one"),
                    "at": list(json!({"type": "number"}), "times or frequencies to read"),
                    "points": number("samples of each signal to give, up to 200"),
                }),
                &[],
            ),
        ),
        reads(
            "check",
            "The rules check of what is open: electrical rules, or design rules and connections \
             left to route on a board.",
            object(json!({}), &[]),
        ),
        tool(
            "make_board",
            "Makes a printed circuit board as a new document, from the open circuit and from \
             \"parts\".",
            object(
                json!({
                    "name": word("its name"),
                    "size": point("width and height in mm; left out, what the parts need"),
                    "layers": {"type": "integer", "enum": [2, 4]},
                    "parts": list(part(true), "what to change of the circuit's parts, and more parts"),
                    "from_circuit": yes("false makes it from \"parts\" alone"),
                    "pours": pours(),
                    "classes": classes(),
                }),
                &[],
            ),
        ),
        tool(
            "edit_board",
            "Changes the open board in one step. Moving a part leaves its tracks where they were: \
             route again after it.",
            object(
                json!({
                    "size": point("width and height in mm, from the origin"),
                    "move": list(object(json!({
                        "ref": word("U1"),
                        "at": point("the centre, in mm"),
                        "rotate": number("the angle it ends at, degrees"),
                    }), &["ref"]), "parts to move or turn"),
                    "place_again": names("parts to place by itself among the rest"),
                    "add": list(part(false), "parts to add"),
                    "remove": names("parts to take off"),
                    "connect": map(json!({"type": ["string", "null"]}),
                                   "the net of pads: {\"U1.3\": \"IN\", \"J1.2\": null}"),
                    "tracks": list(object(json!({
                        "net": word("its net"),
                        "layer": word("top or bottom"),
                        "width": number("mm"),
                        "points": list(point("x and y"), "from corner to corner"),
                    }), &["net", "points"]), "tracks to lay by hand"),
                    "vias": list(object(json!({"net": word("its net"), "at": point("mm")}),
                                        &["net", "at"]), "vias to add"),
                    "clear_tracks": {"anyOf": [yes("all"), names("those of these nets")],
                                     "description": "tracks and vias to take off first"},
                    "pours": pours(),
                    "clear_pours": yes("take every pour off first"),
                    "classes": classes(),
                    "clearance": number("the least distance between copper, mm"),
                }),
                &[],
            ),
        ),
        tool(
            "route_board",
            "Lays the tracks and vias that the open board is missing, by its rules, and checks it.",
            object(
                json!({
                    "nets": names("only these"),
                    "again": yes("take every track off first and start again"),
                }),
                &[],
            ),
        ),
        reads(
            "run_plc",
            "Runs a controller program in simulated scans and says when each value changed. \
             Connected to nothing.",
            object(
                json!({
                    "program": word("Structured Text or ladder as text"),
                    "cycle": word("the time of a scan, 10ms"),
                    "duration": word("the time to run, 10s"),
                    "inputs": list(object(json!({
                        "at": word("when: 0, 500ms, 2s"),
                        "set": map(json!({"type": ["boolean", "number", "string"]}),
                                   "inputs and their values"),
                    }), &["set"]), "what the inputs become, and when"),
                    "watch": names("the values to follow; left out, all"),
                }),
                &["program"],
            ),
        ),
        reads(
            "show_document",
            "Puts one of the open documents on screen, or a part, a sheet or a plot of it.",
            object(showing(), &[]),
        ),
        picture,
    ]
}
