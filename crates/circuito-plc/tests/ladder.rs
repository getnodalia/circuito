// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use circuito_plc::{parse, parse_inputs, run, Plc, Value};

const MS: i64 = 1000;

fn plc(src: &str) -> Plc {
    Plc::new(parse(src).unwrap()).unwrap()
}

fn err(src: &str) -> String {
    match parse(src).and_then(Plc::new) {
        Ok(_) => panic!("expected an error from {src:?}"),
        Err(e) => e.to_string(),
    }
}

fn b(p: &Plc, n: &str) -> bool {
    matches!(p.get(n), Some(Value::Bool(true)))
}

fn set(p: &mut Plc, n: &str, v: bool) {
    p.set_input(n, Value::Bool(v)).unwrap();
}

fn example(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../../examples/plc/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn series_parallel_and_negated_contacts_follow_boolean_logic() {
    let mut p = plc("LADDER l
          VAR_INPUT a : BOOL; b : BOOL; c : BOOL; d : BOOL; END_VAR
          VAR_OUTPUT y : BOOL; n : BOOL; END_VAR
          RUNG [ a | b /c ] d -> ( y ) ( /n )
          END_RUNG
        END_LADDER");
    // y = (a OR (b AND NOT c)) AND d
    for bits in 0..16u32 {
        let v: Vec<bool> = (0..4).map(|k| bits & (1 << k) != 0).collect();
        for (name, val) in ["A", "B", "C", "D"].iter().zip(&v) {
            set(&mut p, name, *val);
        }
        p.scan(MS).unwrap();
        let want = (v[0] || (v[1] && !v[2])) && v[3];
        assert_eq!(b(&p, "Y"), want, "{v:?}");
        assert_eq!(b(&p, "N"), !want, "{v:?}");
    }
}

#[test]
fn set_and_reset_coils_hold_and_a_wire_branch_bypasses() {
    let mut p = plc("LADDER l
          VAR_INPUT go : BOOL; stop : BOOL; skip : BOOL; x : BOOL; END_VAR
          VAR_OUTPUT latched : BOOL; z : BOOL; END_VAR
          RUNG go -> ( S latched ) END_RUNG
          RUNG stop -> ( R latched ) END_RUNG
          RUNG x [ skip | ] -> ( z ) END_RUNG
        END_LADDER");
    set(&mut p, "GO", true);
    p.scan(MS).unwrap();
    set(&mut p, "GO", false);
    p.scan(MS).unwrap();
    assert!(b(&p, "LATCHED"), "a set coil holds after the contact opens");
    set(&mut p, "STOP", true);
    p.scan(MS).unwrap();
    assert!(!b(&p, "LATCHED"));
    // An empty branch is a wire: with it, the rung conducts whenever `x` does.
    set(&mut p, "X", true);
    p.scan(MS).unwrap();
    assert!(b(&p, "Z"));
    set(&mut p, "X", false);
    p.scan(MS).unwrap();
    assert!(!b(&p, "Z"));
}

#[test]
fn edge_contacts_conduct_for_one_scan() {
    let mut p = plc("LADDER l
          VAR_INPUT x : BOOL; END_VAR
          VAR_OUTPUT up : BOOL; down : BOOL; n : INT; END_VAR
          VAR cnt : CTU; END_VAR
          RUNG RISING x -> ( up ) END_RUNG
          RUNG FALLING x -> ( down ) END_RUNG
          RUNG RISING x BOX CTU cnt ( R := FALSE, PV := 10 ) END_RUNG
        END_LADDER");
    let mut ups = 0;
    let mut downs = 0;
    for x in [false, true, true, true, false, false, true, false] {
        set(&mut p, "X", x);
        p.scan(MS).unwrap();
        ups += i32::from(b(&p, "UP"));
        downs += i32::from(b(&p, "DOWN"));
    }
    assert_eq!((ups, downs), (2, 2));
    assert_eq!(p.get("CNT.CV"), Some(Value::Int(2)));
}

#[test]
fn expression_contacts_and_boxes_with_outputs() {
    let mut p = plc("LADDER l
          VAR_INPUT level : REAL; run : BOOL; END_VAR
          VAR_OUTPUT high : BOOL; held : BOOL; END_VAR
          VAR t : TON; END_VAR
          RUNG { level > 80.0 } -> ( high ) END_RUNG
          RUNG run BOX TON t ( PT := T#50ms ) -> ( held ) END_RUNG
        END_LADDER");
    p.set_input("LEVEL", Value::Real(75.0)).unwrap();
    p.scan(10 * MS).unwrap();
    assert!(!b(&p, "HIGH"));
    p.set_input("LEVEL", Value::Real(80.5)).unwrap();
    set(&mut p, "RUN", true);
    for k in 0..7 {
        p.scan(10 * MS).unwrap();
        // 0 ms is the first scan with `run` true; the preset of 50 ms is reached on the sixth.
        assert_eq!(b(&p, "HELD"), k >= 5, "scan {k}");
    }
    assert!(b(&p, "HIGH"));
}

#[test]
fn a_contact_may_call_a_structured_text_function() {
    let mut p = plc("FUNCTION over : BOOL
          VAR_INPUT v : REAL; lim : REAL; END_VAR
          over := v > lim;
        END_FUNCTION
        LADDER l
          VAR_INPUT level : REAL; END_VAR VAR_OUTPUT alarm : BOOL; END_VAR
          RUNG { over(level, 90.0) } -> ( alarm ) END_RUNG
        END_LADDER");
    for (v, want) in [(50.0, false), (90.0, false), (90.5, true), (20.0, false)] {
        p.set_input("LEVEL", Value::Real(v)).unwrap();
        p.scan(MS).unwrap();
        assert_eq!(b(&p, "ALARM"), want, "{v}");
    }
}

#[test]
fn the_ladder_motor_behaves_exactly_like_the_structured_text_motor() {
    let mut st = plc(&example("motor-start-stop.st"));
    let mut ld = plc(&example("motor-start-stop.ld"));
    let csv = example("motor-start-stop.csv");
    let rows_st = parse_inputs(&csv, &st).unwrap();
    let rows_ld = parse_inputs(&csv, &ld).unwrap();
    let a = run(&mut st, 10 * MS, 1100, &rows_st).unwrap();
    let b = run(&mut ld, 10 * MS, 1100, &rows_ld).unwrap();
    for (name, other) in [
        ("CONTACTOR", "CONTACTOR"),
        ("READY", "READY"),
        ("COUNT.CV", "COUNT.CV"),
        ("DELAY.ET", "DELAY.ET"),
        ("RUN_LATCH.Q1", "RUN_LATCH.Q1"),
    ] {
        let i = a.columns.iter().position(|c| c == name).unwrap();
        let j = b.columns.iter().position(|c| c == other).unwrap();
        for (k, (ra, rb)) in a.rows.iter().zip(&b.rows).enumerate() {
            assert_eq!(ra.1.get(i), rb.1.get(j), "{name} differs at scan {k}");
        }
    }
    // and the run is not trivially flat
    let i = a.columns.iter().position(|c| c == "CONTACTOR").unwrap();
    assert!(a
        .rows
        .iter()
        .any(|r| r.1.get(i) == Some(&Value::Bool(true))));
    assert!(a
        .rows
        .iter()
        .any(|r| r.1.get(i) == Some(&Value::Bool(false))));
}

#[test]
fn mistakes_in_a_ladder_are_reported_with_the_line() {
    let head =
        "LADDER l VAR_INPUT a : BOOL; END_VAR VAR_OUTPUT y : BOOL; END_VAR VAR t : TON; END_VAR\n";
    let cases = [
        ("RUNG a -> y END_RUNG", "expected a coil"),
        ("RUNG a -> ( y ) ( END_RUNG", "expected a name"),
        ("RUNG a -> ( y END_RUNG", "expected `)`"),
        ("RUNG [ a | END_RUNG", "expected `]`"),
        ("RUNG a BOX FOO t END_RUNG", "BOX supports"),
        ("RUNG a BOX TON t ( IN := a ) END_RUNG", "do not set it"),
        (
            "RUNG a BOX TON ghost ( PT := T#1s ) END_RUNG",
            "`GHOST` is not declared",
        ),
        ("RUNG nope -> ( y ) END_RUNG", "`NOPE` is not declared"),
        ("RUNG a -> ( a ) END_RUNG", "VAR_INPUT"),
        ("RUNG a & b END_RUNG", "expected a contact"),
        ("RUNG a -> ( y ) ", "expected"),
    ];
    for (rung, want) in cases {
        let got = err(&format!("{head}{rung}\nEND_LADDER"));
        assert!(
            got.contains(want),
            "{rung:?}\n  got:  {got}\n  want: {want}"
        );
        assert!(got.starts_with("line "), "{got}");
    }
    assert!(err("LADDER l END_LADDER PROGRAM p END_PROGRAM").contains("only one"));
}

#[test]
fn long_and_deep_rungs_are_bounded() {
    let head = "LADDER l VAR_INPUT a : BOOL; END_VAR VAR_OUTPUT y : BOOL; END_VAR\nRUNG ";
    let long = format!("{head}{} -> ( y ) END_RUNG END_LADDER", "a ".repeat(600));
    assert!(err(&long).contains("more than 500 elements"));
    let ok = format!("{head}{} -> ( y ) END_RUNG END_LADDER", "a ".repeat(450));
    let mut p = plc(&ok);
    set(&mut p, "A", true);
    p.scan(MS).unwrap();
    assert!(b(&p, "Y"));
    let deep = format!(
        "{head}{}a{} -> ( y ) END_RUNG END_LADDER",
        "[ ".repeat(5000),
        " ]".repeat(5000)
    );
    assert!(err(&deep).contains("deeper"));
    // Many parallel groups in a row must stay linear (each is held in a named node).
    let groups = format!(
        "{head}{} -> ( y ) END_RUNG END_LADDER",
        "[ a | a ] ".repeat(100)
    );
    let mut p = plc(&groups);
    set(&mut p, "A", true);
    p.scan(MS).unwrap();
    assert!(b(&p, "Y"));
}
