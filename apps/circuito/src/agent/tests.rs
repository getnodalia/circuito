// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
use crate::document::{Circuit, Sample};
use crate::sim::Runner;

const DIVIDER: &str = "title Divider\nV1 10 in gnd\nR1 1k in out\nR2 1k out gnd\nop\ntran 10u 1m";

struct Bench {
    ws: Workspace,
    state: State,
}

impl Bench {
    fn new() -> Bench {
        Bench {
            ws: Workspace::new(Some(Runner::spawn(|| {}).unwrap())),
            state: State::default(),
        }
    }

    fn hands<R>(&mut self, f: impl FnOnce(&mut Hands) -> R) -> R {
        f(&mut Hands {
            ws: &mut self.ws,
            state: &mut self.state,
            wake: Arc::new(|| {}),
            now: 0.0,
        })
    }

    /// One call as the window makes it: asked until it is ready, then made.
    fn call(&mut self, tool: &str, input: Value) -> Result<Value, String> {
        let since = Instant::now();
        while !self.hands(|h| h.ready(tool, &input)) {
            assert!(
                since.elapsed() < Duration::from_secs(60),
                "{tool} never ends"
            );
            std::thread::sleep(Duration::from_millis(5));
            self.ws.poll();
        }
        self.hands(|h| h.call(tool, &input))
    }

    fn undo(&mut self, steps: usize) -> Result<(), String> {
        self.hands(|h| h.undo(steps))
    }
}

#[test]
fn a_circuit_is_drawn_simulated_and_changed() {
    let mut b = Bench::new();
    let drawn = b.call("draw_circuit", json!({"code": DIVIDER})).unwrap();
    assert_eq!(drawn["parts"], 3, "{drawn}");
    assert!(b.state.take_shown());
    let all = b.call("simulation", json!({})).unwrap();
    assert_eq!(all["results"].as_array().unwrap().len(), 2, "{all}");
    assert!(all.get("next").is_none(), "{all}");
    let changed = b
        .call(
            "edit_circuit",
            json!({"set": {"R2": "3k"}, "analyses": ["op"], "add": "C1 1u out gnd"}),
        )
        .unwrap();
    assert_eq!(changed["parts"], 4, "{changed}");
    let one = b
        .call("simulation", json!({"signals": ["V(out)"]}))
        .unwrap();
    let text = one.to_string();
    assert!(text.contains("7.5"), "{text}");
    // Both steps go back, one at a time, and the document with the last.
    assert_eq!(b.hands(|h| h.undo_depth()), 2);
    b.undo(1).unwrap();
    let code = b.call("read_circuit", json!({})).unwrap();
    let code = code["code"].as_str().unwrap();
    assert!(!code.contains("C1") && !code.contains("3k"), "{code}");
    b.undo(1).unwrap();
    assert!(b.ws.docs().is_empty());
}

#[test]
fn what_the_person_changed_since_is_not_taken_back() {
    let mut b = Bench::new();
    b.call("draw_circuit", json!({"code": DIVIDER})).unwrap();
    b.call("edit_circuit", json!({"set": {"R2": "3k"}}))
        .unwrap();
    let doc = b.ws.active_mut().unwrap();
    doc.select_all();
    doc.move_selection(2, 0);
    assert!(b.undo(1).is_err());
    assert_eq!(b.hands(|h| h.undo_depth()), 2);
    b.ws.active_mut().unwrap().undo();
    b.undo(1).unwrap();
}

#[test]
fn mistakes_are_told_and_change_nothing() {
    let mut b = Bench::new();
    for (tool, input) in [
        ("read_circuit", json!({})),
        ("check", json!({})),
        ("simulation", json!({})),
        ("edit_circuit", json!({"set": {"R1": "1k"}})),
        ("make_board", json!({})),
        ("edit_board", json!({})),
        ("route_board", json!({})),
        ("show_document", json!({"document": 3})),
        ("no_such_tool", json!({})),
        ("draw_circuit", json!({"code": "R1 1k in out more nets"})),
        ("run_plc", json!({"program": "PROGRAM"})),
    ] {
        assert!(b.call(tool, input).is_err(), "{tool}");
    }
    b.call("draw_circuit", json!({"code": DIVIDER})).unwrap();
    for (tool, input) in [
        ("edit_circuit", json!({"set": {"R9": "1k"}})),
        ("edit_circuit", json!({"set": {"R1": "abc"}})),
        ("edit_circuit", json!({"remove": ["R9"]})),
        ("edit_circuit", json!({})),
        ("simulation", json!({"analysis": "ac"})),
        ("simulation", json!({"signals": ["V(nowhere)"]})),
        (
            "make_board",
            json!({"parts": [{"ref": "R1", "package": "TO-3"}]}),
        ),
        ("make_board", json!({"parts": [{"ref": "J1"}]})),
        ("make_board", json!({"size": [4, 4]})),
        (
            "make_board",
            json!({"pours": [{"net": "nope", "layer": "top"}]}),
        ),
        ("show_document", json!({"near": "R9"})),
        ("show_document", json!({"signals": ["V(nowhere)"]})),
        ("show_document", json!({"layers": ["top"]})),
    ] {
        assert!(b.call(tool, input.clone()).is_err(), "{tool} {input}");
    }
    assert_eq!(b.hands(|h| h.undo_depth()), 1);
    assert_eq!(b.ws.docs().len(), 1);
}

#[test]
fn a_board_is_made_from_the_circuit_and_routed() {
    let mut b = Bench::new();
    b.call(
        "draw_circuit",
        json!({"code": "title Stage\nV1 12 vcc gnd\nR1 47k vcc base\nR2 10k base gnd\n\
                        R3 4.7k vcc c\nR4 1k e gnd\nQ1:NPN c=c b=base e=e\nC1 10u c out\n\
                        R5 100k out gnd\nop"}),
    )
    .unwrap();
    let made = b
        .call(
            "make_board",
            json!({"pours": [{"net": "0", "layer": "bottom"}],
                   "classes": [{"name": "Power", "nets": ["vcc"], "width": 0.6}],
                   "parts": [{"ref": "J2", "package": "PinHeader_1x02",
                              "nets": {"1": "out", "2": "0"}, "value": "OUT"}]}),
        )
        .unwrap();
    assert_eq!(made["parts"].as_array().unwrap().len(), 9, "{made}");
    assert_eq!(made["checks"]["errors"], 0, "{made}");
    // The emitter of the usual SOT-23 pinout is pad 2.
    let q1 = made["pinouts_to_verify"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["ref"] == "Q1")
        .unwrap();
    assert!(q1["pad_of_pin"].to_string().contains("\"2\""), "{q1}");
    let routed = b.call("route_board", json!({})).unwrap();
    assert_eq!(routed["checks"]["errors"], 0, "{routed}");
    assert_eq!(routed["checks"]["unrouted"], 0, "{routed}");
    assert!(b.hands(|h| h.review()).is_none());
    let laid = b.ws.active().unwrap().circuit.board.clone().unwrap();
    let vcc = laid
        .nets
        .iter()
        .find(|n| n.name.eq_ignore_ascii_case("vcc"))
        .unwrap();
    let wide = laid.tracks.iter().filter(|t| t.net == Some(vcc.id));
    assert!(wide.clone().count() > 0 && wide.clone().all(|t| t.width >= 600_000));

    // A part moved on its own leaves its tracks behind, which the check says.
    let moved = b
        .call(
            "edit_board",
            json!({"move": [{"ref": "J2", "rotate": 90}], "clear_tracks": true}),
        )
        .unwrap();
    assert!(moved["checks"]["unrouted"].as_u64().unwrap() > 0, "{moved}");
    assert!(b.hands(|h| h.review()).is_some());
    b.undo(1).unwrap();
    let back = b.ws.active().unwrap().circuit.board.clone().unwrap();
    assert_eq!(board::drawn(&back), board::drawn(&laid));
    b.undo(2).unwrap();
    assert_eq!(b.ws.docs().len(), 1);
    assert!(!b.ws.active().unwrap().is_board());
}

#[test]
fn a_board_that_changed_while_it_was_routed_is_left_alone() {
    let mut b = Bench::new();
    b.call("draw_circuit", json!({"code": DIVIDER})).unwrap();
    b.call("make_board", json!({})).unwrap();
    while !b.hands(|h| h.ready("route_board", &json!({}))) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let doc = b.ws.active_mut().unwrap();
    doc.edit_board("Move", None, |board| {
        let id = board.footprints[0].id;
        circuito_pcb::edit::rotate_footprint(board, id, 90_000)
    })
    .unwrap();
    let e = b.hands(|h| h.call("route_board", &json!({}))).unwrap_err();
    assert!(e.contains("changed"), "{e}");
    assert!(b
        .ws
        .active()
        .unwrap()
        .circuit
        .board
        .as_ref()
        .unwrap()
        .tracks
        .is_empty());
}

#[test]
fn a_controller_program_runs() {
    let mut b = Bench::new();
    let program = "PROGRAM motor VAR_INPUT start : BOOL; stop : BOOL; END_VAR \
                   VAR_OUTPUT run : BOOL; END_VAR run := (start OR run) AND NOT stop; END_PROGRAM";
    let out = b
        .call(
            "run_plc",
            json!({"program": program, "duration": "3s",
                   "inputs": [{"at": "1s", "set": {"start": true}},
                              {"at": "1200ms", "set": {"start": false}},
                              {"at": "2s", "set": {"stop": true}}],
                   "watch": ["run"]}),
        )
        .unwrap();
    let text = out.to_string();
    assert!(text.contains("1000.0") && text.contains("2000.0"), "{text}");
    assert_eq!(b.hands(|h| h.undo_depth()), 0);
}

#[test]
fn a_document_a_part_and_a_plot_are_shown() {
    let mut b = Bench::new();
    b.call("draw_circuit", json!({"code": DIVIDER})).unwrap();
    b.call("make_board", json!({"name": "Card"})).unwrap();
    b.call("show_document", json!({"near": "R1", "layers": ["bottom"]}))
        .unwrap();
    let doc = b.ws.active_mut().unwrap();
    assert!(!doc.fit_pending);
    assert!(doc.pcb.hidden.contains(&circuito_pcb::layer::Layer::FCu));
    b.call("show_document", json!({"document": "divider"}))
        .unwrap();
    b.call("simulation", json!({"analysis": "tran"})).unwrap();
    b.call(
        "show_document",
        json!({"analysis": "tran", "signals": ["v(out)"], "near": "R2"}),
    )
    .unwrap();
    let doc = b.ws.active().unwrap();
    assert_eq!(doc.analysis, 1);
    assert!(doc.hidden.contains("V(in)") && !doc.hidden.contains("V(out)"));
    let context = b.hands(|h| h.context()).unwrap();
    assert_eq!(context["documents"][0]["on_screen"], true, "{context}");
}

#[test]
fn every_tool_is_described_and_answers_nonsense_without_a_fall() {
    let junk = [
        json!(null),
        json!([]),
        json!({"code": 3, "set": [], "parts": [{}], "move": [{"ref": "R1", "at": [1e300, 0]}],
               "size": [-1, 5], "at": ["x"], "document": -1, "near": [1e40, null]}),
        json!({"size": [1e9, 1e9], "layers": 3, "tracks": [{"net": "in", "points": [[0, 0]]}],
               "vias": [{"net": "in", "at": [1e12, 0]}], "sheet": 1e30, "rotate": 1e300}),
        json!({"program": "PROGRAM p VAR x : INT; END_VAR x := x / 0; END_PROGRAM"}),
    ];
    let mut b = Bench::new();
    b.ws.open(Circuit::sample(Sample::ALL[0]));
    b.ws.open(Circuit::sample_board().unwrap());
    let tools = b.hands(|h| h.tools());
    for i in 0..2 {
        b.ws.activate(i);
        for tool in &tools {
            assert!(b.hands(|h| h.describe(&tool.name, &json!({}))).is_some());
            if tool.name == "view" {
                continue;
            }
            for input in &junk {
                let _ = b.call(&tool.name, input.clone());
            }
        }
    }
}
