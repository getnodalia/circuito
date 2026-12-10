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

fn b(p: &Plc, n: &str) -> bool {
    matches!(p.get(n), Some(Value::Bool(true)))
}

fn int(p: &Plc, n: &str) -> i64 {
    match p.get(n) {
        Some(Value::Int(i)) => i,
        v => panic!("{n} = {v:?}"),
    }
}

fn real(p: &Plc, n: &str) -> f64 {
    match p.get(n) {
        Some(Value::Real(r)) => r,
        v => panic!("{n} = {v:?}"),
    }
}

fn time(p: &Plc, n: &str) -> i64 {
    match p.get(n) {
        Some(Value::Time(t)) => t,
        v => panic!("{n} = {v:?}"),
    }
}

#[test]
fn an_if_chain_a_case_and_loops() {
    let mut p = plc("PROGRAM p
        VAR_INPUT x : INT; END_VAR
        VAR_OUTPUT band : INT; sum : INT; fact : DINT; n : INT; END_VAR
        VAR i : INT; END_VAR
        IF x < 0 THEN band := -1; ELSIF x = 0 THEN band := 0; ELSE band := 1; END_IF;
        sum := 0;
        FOR i := 1 TO x BY 2 DO sum := sum + i; END_FOR;
        fact := 1; n := x;
        WHILE n > 1 DO fact := fact * n; n := n - 1; END_WHILE;
        END_PROGRAM");
    p.set_input("X", Value::Int(5)).unwrap();
    p.scan(10 * MS).unwrap();
    assert_eq!(int(&p, "BAND"), 1);
    assert_eq!(int(&p, "SUM"), 9); // 1 + 3 + 5
    assert_eq!(int(&p, "FACT"), 120);
    p.set_input("x", Value::Int(-4)).unwrap();
    p.scan(10 * MS).unwrap();
    assert_eq!(int(&p, "band"), -1);
    assert_eq!(int(&p, "sum"), 0);
}

#[test]
fn case_with_lists_ranges_and_else_and_a_decreasing_for() {
    let mut p = plc("PROGRAM p
        VAR_INPUT m : INT; END_VAR
        VAR_OUTPUT r : INT; down : INT; END_VAR
        VAR k : INT; END_VAR
        CASE m OF
          1, 2: r := 10;
          3..5: r := 20; r := r + 1;
          -1: r := 99;
        ELSE r := 0;
        END_CASE;
        down := 0;
        FOR k := 5 TO 1 BY -2 DO down := down * 10 + k; END_FOR;
        END_PROGRAM");
    for (m, want) in [(1, 10), (2, 10), (4, 21), (-1, 99), (7, 0)] {
        p.set_input("m", Value::Int(m)).unwrap();
        p.scan(MS).unwrap();
        assert_eq!(int(&p, "r"), want, "m = {m}");
    }
    assert_eq!(int(&p, "down"), 531);
}

#[test]
fn repeat_until_and_exit() {
    let mut p = plc("PROGRAM p
        VAR_OUTPUT a : INT; b : INT; END_VAR
        VAR i : INT; END_VAR
        REPEAT a := a + 1; UNTIL a >= 3 END_REPEAT;
        FOR i := 1 TO 100 DO b := i; IF i = 7 THEN EXIT; END_IF; END_FOR;
        END_PROGRAM");
    p.scan(MS).unwrap();
    assert_eq!((int(&p, "a"), int(&p, "b")), (3, 7));
}

#[test]
fn ton_follows_the_standard_timing_diagram() {
    // IN rises at t = 20 ms with PT = 100 ms: ET counts from 0 and Q rises at 120 ms;
    // IN falls at 150 ms: Q falls and ET resets in the same scan.
    let mut p = plc("PROGRAM p
        VAR_INPUT go : BOOL; END_VAR
        VAR_OUTPUT q : BOOL; et : TIME; END_VAR
        VAR t : TON; END_VAR
        t(IN := go, PT := T#100ms);
        q := t.Q; et := t.ET;
        END_PROGRAM");
    let mut log = Vec::new();
    for k in 0..20 {
        let ms = k * 10;
        p.set_input("go", Value::Bool((20..150).contains(&ms)))
            .unwrap();
        p.scan(10 * MS).unwrap();
        log.push((ms, b(&p, "q"), time(&p, "et") / MS));
    }
    assert!(
        log.iter().all(|&(ms, q, _)| q == (120..150).contains(&ms)),
        "{log:?}"
    );
    assert_eq!(log.iter().find(|x| x.0 == 70).unwrap().2, 50);
    assert_eq!(
        log.iter().find(|x| x.0 == 140).unwrap().2,
        100,
        "ET stops at PT"
    );
    assert_eq!(log.iter().find(|x| x.0 == 150).unwrap().2, 0);
}

#[test]
fn ton_that_is_released_early_never_fires() {
    let mut p = plc(
        "PROGRAM p VAR_INPUT go : BOOL; END_VAR VAR_OUTPUT q : BOOL; END_VAR VAR t : TON; END_VAR
        t(IN := go, PT := T#50ms); q := t.Q; END_PROGRAM",
    );
    for k in 0..30 {
        p.set_input("go", Value::Bool(k % 4 != 3)).unwrap(); // high for 30 ms, low for 10 ms
        p.scan(10 * MS).unwrap();
        assert!(!b(&p, "q"), "scan {k}");
    }
}

#[test]
fn tof_holds_q_for_pt_after_the_fall_and_tp_pulses_once() {
    let mut p = plc("PROGRAM p
        VAR_INPUT go : BOOL; END_VAR
        VAR_OUTPUT off : BOOL; pulse : BOOL; END_VAR
        VAR a : TOF; c : TP; END_VAR
        a(IN := go, PT := T#30ms);
        c(IN := go, PT := T#30ms);
        off := a.Q; pulse := c.Q;
        END_PROGRAM");
    let mut offs = Vec::new();
    let mut pulses = Vec::new();
    for k in 0..12 {
        let ms = k * 10;
        p.set_input("go", Value::Bool((10..50).contains(&ms)))
            .unwrap();
        p.scan(10 * MS).unwrap();
        offs.push(b(&p, "off"));
        pulses.push(b(&p, "pulse"));
    }
    // TOF: false, then true from the rise (10 ms) until 30 ms after the fall (50 + 30 = 80 ms).
    let want_off: Vec<bool> = (0..12).map(|k| (1..8).contains(&k)).collect();
    assert_eq!(offs, want_off);
    // TP: exactly one 30 ms pulse from the rising edge, even though IN stays high longer.
    let want_pulse: Vec<bool> = (0..12).map(|k| (1..4).contains(&k)).collect();
    assert_eq!(pulses, want_pulse);
}

#[test]
fn edges_counters_and_bistables() {
    let mut p = plc("PROGRAM p
        VAR_INPUT clk : BOOL; down : BOOL; rst : BOOL; s : BOOL; r : BOOL; END_VAR
        VAR_OUTPUT up_q : BOOL; cnt : INT; dn : INT; ud : INT; rq : BOOL; fq : BOOL; sr_q : BOOL; rs_q : BOOL; END_VAR
        VAR rt : R_TRIG; ft : F_TRIG; cu : CTU; cd : CTD; cud : CTUD; a : SR; c : RS; END_VAR
        rt(CLK := clk); ft(CLK := clk); rq := rt.Q; fq := ft.Q;
        cu(CU := clk, R := rst, PV := 3); cnt := cu.CV; up_q := cu.Q;
        cd(CD := down, LD := rst, PV := 2); dn := cd.CV;
        cud(CU := clk, CD := down, R := FALSE, LD := FALSE, PV := 5); ud := cud.CV;
        a(S1 := s, R := r); sr_q := a.Q1;
        c(S := s, R1 := r); rs_q := c.Q1;
        END_PROGRAM");
    let step = |p: &mut Plc, clk: bool, down: bool, rst: bool, s: bool, r: bool| {
        for (n, v) in [
            ("clk", clk),
            ("down", down),
            ("rst", rst),
            ("s", s),
            ("r", r),
        ] {
            p.set_input(n, Value::Bool(v)).unwrap();
        }
        p.scan(MS).unwrap();
    };
    step(&mut p, false, false, true, false, false); // load CTD with 2, reset CTU
    assert_eq!((int(&p, "cnt"), int(&p, "dn")), (0, 2));
    step(&mut p, true, false, false, false, false);
    assert!(b(&p, "rq") && !b(&p, "fq"));
    step(&mut p, true, false, false, false, false);
    assert!(!b(&p, "rq"), "R_TRIG pulses for one scan");
    step(&mut p, false, false, false, false, false);
    assert!(b(&p, "fq"));
    for _ in 0..2 {
        step(&mut p, true, false, false, false, false);
        step(&mut p, false, false, false, false, false);
    }
    assert_eq!(int(&p, "cnt"), 3);
    assert!(b(&p, "up_q"), "CTU: Q when CV >= PV");
    assert_eq!(int(&p, "ud"), 3);
    step(&mut p, false, true, false, false, false);
    assert_eq!(int(&p, "ud"), 2);
    assert_eq!(int(&p, "dn"), 1);
    // Set and reset when both are given: SR keeps the set, RS keeps the reset.
    step(&mut p, false, false, false, true, true);
    assert!(b(&p, "sr_q") && !b(&p, "rs_q"));
}

#[test]
fn integers_are_range_checked_and_never_wrap() {
    let src =
        "PROGRAM p VAR_INPUT x : INT; END_VAR VAR_OUTPUT y : INT; END_VAR y := x * 2; END_PROGRAM";
    let mut p = plc(src);
    p.set_input("x", Value::Int(16000)).unwrap();
    p.scan(MS).unwrap();
    assert_eq!(int(&p, "y"), 32000);
    p.set_input("x", Value::Int(17000)).unwrap();
    let e = p.scan(MS).unwrap_err();
    assert!(
        e.message.contains("outside the range of INT") && e.line == 1,
        "{e}"
    );
    assert!(plc(src).set_input("x", Value::Int(40000)).is_err());
}

#[test]
fn division_modulo_reals_and_conversions() {
    let mut p = plc("PROGRAM p
        VAR_INPUT d : INT; END_VAR
        VAR_OUTPUT q : INT; m : INT; mz : INT; r : REAL; n : INT; tr : INT; neg : INT; pw : REAL; lim : REAL; END_VAR
        q := -7 / 2; m := -7 MOD 3; mz := 5 MOD d;
        r := 7 / 2.0 + 1;
        n := REAL_TO_INT(2.5) + REAL_TO_INT(-2.5);
        tr := TRUNC(-2.9);
        neg := -(-5);
        pw := 2 ** 3 ** 2;
        lim := LIMIT(0.0, 7.5, 5.0);
        END_PROGRAM");
    p.scan(MS).unwrap();
    assert_eq!(int(&p, "q"), -3, "integer division truncates toward zero");
    assert_eq!(int(&p, "m"), -1);
    assert_eq!(int(&p, "mz"), 0, "MOD by zero is zero in the standard");
    assert_eq!(real(&p, "r"), 4.5);
    assert_eq!(int(&p, "n"), 0, "half away from zero: 3 + -3");
    assert_eq!(int(&p, "tr"), -2);
    assert_eq!(int(&p, "neg"), 5);
    assert_eq!(real(&p, "pw"), 512.0, "** is right associative");
    assert_eq!(real(&p, "lim"), 5.0);
}

#[test]
fn division_by_zero_and_bad_domains_are_errors_with_a_line() {
    let mut p = plc(
        "PROGRAM p VAR_INPUT d : INT; x : REAL; END_VAR VAR_OUTPUT q : INT; r : REAL; END_VAR
        q := 10 / d;
        r := SQRT(x);
        END_PROGRAM",
    );
    let e = p.scan(MS).unwrap_err();
    assert_eq!((e.line, e.message.as_str()), (2, "division by zero"));
    p.set_input("d", Value::Int(2)).unwrap();
    p.set_input("x", Value::Real(-1.0)).unwrap();
    let e = p.scan(MS).unwrap_err();
    assert!(e.line == 3 && e.message.contains("domain"), "{e}");
}

#[test]
fn time_arithmetic_and_literals() {
    let mut p = plc(
        "PROGRAM p VAR_OUTPUT a : TIME; b : TIME; c : BOOL; d : TIME; END_VAR
        a := T#1h2m3s4ms; b := T#1s500ms * 2; c := T#1s > T#999ms; d := TIME#2.5s - T#500ms;
        END_PROGRAM",
    );
    p.scan(MS).unwrap();
    assert_eq!(time(&p, "a") / MS, ((3600 + 120 + 3) * 1000) + 4);
    assert_eq!(time(&p, "b") / MS, 3000);
    assert!(b(&p, "c"));
    assert_eq!(time(&p, "d") / MS, 2000);
}

#[test]
fn a_loop_that_never_ends_is_stopped() {
    let mut p = plc("PROGRAM p VAR n : DINT; END_VAR WHILE TRUE DO n := n + 1; IF n > 1000000 THEN n := 0; END_IF; END_WHILE; END_PROGRAM");
    let e = p.scan(MS).unwrap_err();
    assert!(e.message.contains("does not end"), "{e}");
}

#[test]
fn mistakes_are_found_before_running_and_name_the_line() {
    let cases = [
        (
            "PROGRAM p VAR x : INT; END_VAR x := y; END_PROGRAM",
            "line 1: `Y` is not declared",
        ),
        (
            "PROGRAM p VAR_INPUT x : INT; END_VAR x := 1; END_PROGRAM",
            "VAR_INPUT",
        ),
        (
            "PROGRAM p VAR CONSTANT k : INT := 5; END_VAR k := 1; END_PROGRAM",
            "`K` is CONSTANT",
        ),
        (
            "PROGRAM p VAR t : TON; END_VAR t.Q := TRUE; END_PROGRAM",
            "output of the block",
        ),
        (
            "PROGRAM p VAR t : TON; END_VAR t(NOPE := 1); END_PROGRAM",
            "no input `NOPE`",
        ),
        (
            "PROGRAM p VAR x : INT; END_VAR IF x THEN x := 1; END_IF; x := FOO(1); END_PROGRAM",
            "unknown function `FOO`",
        ),
        (
            "PROGRAM p VAR x : INT; END_VAR EXIT; END_PROGRAM",
            "only allowed inside a loop",
        ),
        (
            "PROGRAM p VAR x : INT; x : INT; END_VAR END_PROGRAM",
            "declared twice",
        ),
        (
            "PROGRAM p VAR s : STRING; END_VAR END_PROGRAM",
            "STRING variables are not supported",
        ),
        (
            "PROGRAM p VAR x AT %IX0.0 : BOOL; END_VAR END_PROGRAM",
            "AT %",
        ),
        ("FUNCTION_BLOCK f END_FUNCTION_BLOCK", "not supported yet"),
        (
            "PROGRAM p VAR x : INT; END_VAR x := 1 END_PROGRAM",
            "expected `;`",
        ),
        ("PROGRAM p (* never closed", "never closed"),
        (
            "PROGRAM p VAR x : INT; END_VAR x := 99999; END_PROGRAM",
            "outside the range of INT",
        ),
    ];
    for (src, want) in cases {
        let got = err(src);
        assert!(got.contains(want), "{src:?}\n  got:  {got}\n  want: {want}");
    }
}

#[test]
fn type_mismatches_are_reported_not_converted() {
    let mut p = plc("PROGRAM p VAR_INPUT x : REAL; b : BOOL; END_VAR VAR_OUTPUT n : INT; END_VAR n := x; END_PROGRAM");
    p.set_input("x", Value::Real(2.0)).unwrap();
    let e = p.scan(MS).unwrap_err();
    assert!(e.message.contains("cannot store REAL in a INT"), "{e}");
    let mut p = plc(
        "PROGRAM p VAR_INPUT b : BOOL; END_VAR VAR_OUTPUT n : INT; END_VAR n := b + 1; END_PROGRAM",
    );
    assert!(p.scan(MS).unwrap_err().message.contains("cannot combine"));
}

#[test]
fn the_first_scan_is_at_time_zero_and_runs_are_reproducible() {
    let src = "PROGRAM p VAR_OUTPUT n : DINT; END_VAR VAR t : TON; END_VAR t(IN := TRUE, PT := T#50ms); IF t.Q THEN n := n + 1; END_IF; END_PROGRAM";
    let go = || {
        let mut p = plc(src);
        let mut v = Vec::new();
        for _ in 0..20 {
            p.scan(10 * MS).unwrap();
            v.push(int(&p, "n"));
        }
        (v, p.time_us())
    };
    let (a, ta) = go();
    assert_eq!(a, go().0);
    assert_eq!(ta, 190 * MS);
    assert_eq!(a[4], 0);
    assert_eq!(a[5], 1, "Q rises at t = 50 ms, the sixth scan");
}

#[test]
fn comments_case_insensitivity_and_number_forms() {
    let mut p = plc("(* header *) program Demo // trailing
        var_output a : dint; b : dint; c : real; d : dint; end_var
        a := 16#FF + 2#101 + 8#17 + 1_000; b := a mod 7; c := 1.5e2 + 0.5E0 * 0;
        d := 0;
        end_program");
    p.scan(MS).unwrap();
    assert_eq!(int(&p, "a"), 255 + 5 + 15 + 1000);
    assert_eq!(real(&p, "c"), 150.0);
    assert_eq!(int(&p, "b"), 1275 % 7);
}
