// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use circuito_plc::{parse, Plc, Value};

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

fn int(p: &Plc, n: &str) -> i64 {
    match p.get(n) {
        Some(Value::Int(i)) => i,
        v => panic!("{n} = {v:?}"),
    }
}

fn boolean(p: &Plc, n: &str) -> bool {
    matches!(p.get(n), Some(Value::Bool(true)))
}

#[test]
fn a_function_returns_a_value_and_keeps_nothing() {
    let mut p = plc("FUNCTION clamp : INT
          VAR_INPUT v : INT; lo : INT; hi : INT; END_VAR
          VAR calls : INT; END_VAR
          calls := calls + 1;
          IF v < lo THEN clamp := lo; RETURN; END_IF;
          IF v > hi THEN clamp := hi; RETURN; END_IF;
          clamp := v + calls - 1;
        END_FUNCTION
        PROGRAM p
          VAR_INPUT x : INT; END_VAR
          VAR_OUTPUT a : INT; b : INT; END_VAR
          a := clamp(x, 0, 10);
          b := clamp(x, 0, 10) + clamp(-5, 0, 10);
        END_PROGRAM");
    for (x, a, b) in [(4, 4, 4), (99, 10, 10), (-3, 0, 0)] {
        p.set_input("X", Value::Int(x)).unwrap();
        p.scan(10 * MS).unwrap();
        // `calls` starts at 0 on every call, so the sum never drifts between calls or scans.
        assert_eq!((int(&p, "A"), int(&p, "B")), (a, b), "x = {x}");
    }
}

#[test]
fn a_function_block_instance_keeps_its_own_state() {
    let mut p = plc("FUNCTION_BLOCK counter
          VAR_INPUT step : INT; reset : BOOL; END_VAR
          VAR_OUTPUT total : INT; big : BOOL; END_VAR
          IF reset THEN total := 0; ELSE total := total + step; END_IF;
          big := total >= 10;
        END_FUNCTION_BLOCK
        PROGRAM p
          VAR_INPUT rst : BOOL; END_VAR
          VAR a : counter; b : counter; END_VAR
          VAR_OUTPUT ta : INT; tb : INT; bigb : BOOL; END_VAR
          a(step := 1, reset := rst, total => ta);
          b(step := 4, reset := rst);
          tb := b.total;
          bigb := b.big;
        END_PROGRAM");
    for _ in 0..3 {
        p.scan(10 * MS).unwrap();
    }
    assert_eq!((int(&p, "TA"), int(&p, "TB")), (3, 12));
    assert!(boolean(&p, "BIGB"));
    // The outputs of an instance are readable from outside as `inst.name`.
    assert_eq!(int(&p, "B.TOTAL"), 12);
    assert!(p.signals().contains(&"B.TOTAL".to_string()));
    p.set_input("RST", Value::Bool(true)).unwrap();
    p.scan(10 * MS).unwrap();
    assert_eq!((int(&p, "TA"), int(&p, "TB")), (0, 0));
}

#[test]
fn blocks_nest_and_use_functions_and_standard_blocks() {
    // A debounced switch: a user block holding a TON and calling a user function.
    let mut p = plc("FUNCTION ms : TIME
          VAR_INPUT n : INT; END_VAR
          ms := T#1ms * n;
        END_FUNCTION
        FUNCTION_BLOCK debounce
          VAR_INPUT raw : BOOL; END_VAR
          VAR_OUTPUT clean : BOOL; END_VAR
          VAR t : TON; END_VAR
          t(IN := raw, PT := ms(30));
          clean := t.Q;
        END_FUNCTION_BLOCK
        FUNCTION_BLOCK pair
          VAR_INPUT a : BOOL; b : BOOL; END_VAR
          VAR_OUTPUT both : BOOL; END_VAR
          VAR da : debounce; db : debounce; END_VAR
          da(raw := a); db(raw := b);
          both := da.clean AND db.clean;
        END_FUNCTION_BLOCK
        PROGRAM p
          VAR_INPUT x : BOOL; y : BOOL; END_VAR
          VAR_OUTPUT q : BOOL; END_VAR
          VAR pr : pair; END_VAR
          pr(a := x, b := y, both => q);
        END_PROGRAM");
    p.set_input("X", Value::Bool(true)).unwrap();
    p.set_input("Y", Value::Bool(true)).unwrap();
    let mut rose = None;
    for k in 0..8 {
        p.scan(10 * MS).unwrap();
        if rose.is_none() && boolean(&p, "Q") {
            rose = Some(k);
        }
    }
    // The first scan is at 0 ms, so 30 ms have elapsed on the fourth scan.
    assert_eq!(rose, Some(3));
    p.set_input("Y", Value::Bool(false)).unwrap();
    p.scan(10 * MS).unwrap();
    assert!(!boolean(&p, "Q"));
}

#[test]
fn a_unit_may_be_used_before_it_is_defined() {
    let mut p = plc("PROGRAM p
          VAR_OUTPUT r : INT; END_VAR
          VAR g : gadget; END_VAR
          g(n := 3);
          r := twice(g.out);
        END_PROGRAM
        FUNCTION twice : INT VAR_INPUT n : INT; END_VAR twice := n * 2; END_FUNCTION
        FUNCTION_BLOCK gadget
          VAR_INPUT n : INT; END_VAR VAR_OUTPUT out : INT; END_VAR
          out := n + 1;
        END_FUNCTION_BLOCK");
    p.scan(MS).unwrap();
    assert_eq!(int(&p, "R"), 8);
}

#[test]
fn mistakes_in_units_are_reported_with_a_reason() {
    let fb = "FUNCTION_BLOCK f VAR_INPUT i : INT; END_VAR VAR_OUTPUT o : INT; END_VAR VAR h : INT; END_VAR o := i; END_FUNCTION_BLOCK";
    let cases = [
        (
            "FUNCTION f : INT f := f(1); END_FUNCTION PROGRAM p END_PROGRAM",
            "recursion is not allowed",
        ),
        (
            "FUNCTION a : INT a := b(); END_FUNCTION FUNCTION b : INT b := a(); END_FUNCTION PROGRAM p END_PROGRAM",
            "recursion is not allowed",
        ),
        (
            "FUNCTION_BLOCK x VAR i : x; END_VAR END_FUNCTION_BLOCK PROGRAM p END_PROGRAM",
            "recursion is not allowed",
        ),
        (
            "FUNCTION f : INT VAR t : TON; END_VAR END_FUNCTION PROGRAM p END_PROGRAM",
            "cannot hold a function block instance",
        ),
        (
            "FUNCTION f : INT VAR_OUTPUT o : INT; END_VAR END_FUNCTION PROGRAM p END_PROGRAM",
            "no VAR_OUTPUT",
        ),
        (
            "FUNCTION abs : INT END_FUNCTION PROGRAM p END_PROGRAM",
            "standard function or block",
        ),
        (
            "FUNCTION f : INT END_FUNCTION FUNCTION f : INT END_FUNCTION PROGRAM p END_PROGRAM",
            "defined twice",
        ),
        (
            "FUNCTION f : TON END_FUNCTION PROGRAM p END_PROGRAM",
            "elementary type",
        ),
        (
            "FUNCTION f : INT VAR_INPUT a : INT; END_VAR f := a; END_FUNCTION PROGRAM p VAR x : INT; END_VAR x := f(1, 2); END_PROGRAM",
            "takes 1 argument",
        ),
        (
            "FUNCTION f : INT VAR_INPUT a : INT; END_VAR a := 1; END_FUNCTION PROGRAM p END_PROGRAM",
            "VAR_INPUT",
        ),
        (
            "PROGRAM p END_PROGRAM PROGRAM q END_PROGRAM",
            "only one PROGRAM",
        ),
        ("PROGRAM p VAR x : nothing; END_VAR END_PROGRAM", "unknown type"),
    ];
    for (src, want) in cases {
        let got = err(src);
        assert!(got.contains(want), "{src:?}\n  got:  {got}\n  want: {want}");
    }
    // What a block hides stays hidden, and what it exposes is checked in both directions.
    for (body, want) in [
        ("x := i.h;", "no field `H`"),
        ("i.o := 1;", "output of the block"),
        ("i(h := 1);", "no input `H`"),
        ("i(i := 1, o => x, z => x);", "no output `Z`"),
        ("x := i;", "is a function block"),
        ("x := f(1);", "is a function block"),
    ] {
        let src = format!("{fb} PROGRAM p VAR x : INT; i : f; END_VAR {body} END_PROGRAM");
        let got = err(&src);
        assert!(
            got.contains(want),
            "{body:?}\n  got:  {got}\n  want: {want}"
        );
    }
}

#[test]
fn deep_and_wide_nesting_is_bounded() {
    // 40 blocks, each holding the next: deeper than the limit.
    let mut src = String::new();
    for k in 0..40 {
        src += &format!(
            "FUNCTION_BLOCK b{k} VAR n : b{}; END_VAR END_FUNCTION_BLOCK\n",
            k + 1
        );
    }
    src += "FUNCTION_BLOCK b40 END_FUNCTION_BLOCK PROGRAM p VAR x : b0; END_VAR END_PROGRAM";
    assert!(err(&src).contains("levels deep"));
    // 10 instances of a block holding 10 of a block holding 10 ... is a million slots: refused.
    let mut src = String::new();
    for k in 0..6 {
        src += &format!(
            "FUNCTION_BLOCK w{k} VAR {} END_VAR END_FUNCTION_BLOCK\n",
            (0..10)
                .map(|i| format!("m{i} : w{};", k + 1))
                .collect::<String>()
        );
    }
    src += "FUNCTION_BLOCK w6 VAR a : INT; END_VAR END_FUNCTION_BLOCK PROGRAM p VAR x : w0; END_VAR END_PROGRAM";
    assert!(err(&src).contains("allocates more than"));
}

#[test]
fn a_loop_calling_functions_is_still_stopped() {
    let mut p = plc(
        "FUNCTION f : INT VAR_INPUT a : INT; END_VAR f := a; END_FUNCTION
        PROGRAM p VAR x : INT; END_VAR
          WHILE TRUE DO x := f(1); END_WHILE;
        END_PROGRAM",
    );
    let e = p.scan(MS).unwrap_err().to_string();
    assert!(e.contains("does not end"), "{e}");
}
