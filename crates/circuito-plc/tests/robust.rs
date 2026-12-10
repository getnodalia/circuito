// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use circuito_plc::{parse, parse_inputs, run, Plc};
use proptest::prelude::*;

const BASE: &str = "PROGRAM p
  VAR_INPUT go : BOOL; x : INT; END_VAR
  VAR_OUTPUT q : BOOL; y : DINT; END_VAR
  VAR t : TON; i : INT; END_VAR
  t(IN := go, PT := T#20ms);
  FOR i := 1 TO 3 DO y := y + x * i; END_FOR;
  CASE x OF 1..3: q := t.Q; ELSE q := NOT t.Q; END_CASE;
END_PROGRAM";

const POUS: &str = "FUNCTION dbl : INT VAR_INPUT a : INT; END_VAR dbl := a * 2; END_FUNCTION
FUNCTION_BLOCK acc VAR_INPUT n : INT; END_VAR VAR_OUTPUT s : INT; END_VAR VAR k : TON; END_VAR
  k(IN := TRUE, PT := T#20ms); s := s + dbl(n); END_FUNCTION_BLOCK
PROGRAM p VAR_INPUT x : INT; END_VAR VAR_OUTPUT y : INT; END_VAR VAR a : acc; END_VAR
  a(n := x, s => y); END_PROGRAM";

const LADDER: &str =
    "LADDER l VAR_INPUT a : BOOL; b : BOOL; END_VAR VAR_OUTPUT y : BOOL; z : BOOL; END_VAR
  VAR t : TON; e : R_TRIG; END_VAR
  RUNG [ a | /b ] RISING a BOX TON t ( PT := T#30ms ) -> ( y ) ( S z ) END_RUNG
  RUNG { a AND b } BOX R_TRIG e -> ( R z ) END_RUNG END_LADDER";

fn drive(src: &str) {
    if let Ok(prog) = parse(src) {
        if let Ok(mut plc) = Plc::new(prog) {
            for _ in 0..5 {
                if plc.scan(10_000).is_err() {
                    break;
                }
            }
        }
    }
}

proptest! {
    #[test]
    fn any_text_is_an_error_or_a_program(s in "\\PC{0,300}") {
        drive(&s);
    }

    #[test]
    fn a_damaged_program_never_panics(cut in 0usize..BASE.len(), drop in 0usize..12, ch in "\\PC{0,3}") {
        let mut s = String::from(BASE);
        let end = (cut + drop).min(s.len());
        if s.is_char_boundary(cut) && s.is_char_boundary(end) {
            s.replace_range(cut..end, &ch);
        }
        drive(&s);
    }

    #[test]
    fn a_damaged_unit_program_never_panics(cut in 0usize..POUS.len(), drop in 0usize..12, ch in "\\PC{0,3}") {
        let mut s = String::from(POUS);
        let end = (cut + drop).min(s.len());
        if s.is_char_boundary(cut) && s.is_char_boundary(end) {
            s.replace_range(cut..end, &ch);
        }
        drive(&s);
    }

    #[test]
    fn a_damaged_ladder_never_panics(cut in 0usize..LADDER.len(), drop in 0usize..12, ch in "\\PC{0,3}") {
        let mut s = String::from(LADDER);
        let end = (cut + drop).min(s.len());
        if s.is_char_boundary(cut) && s.is_char_boundary(end) {
            s.replace_range(cut..end, &ch);
        }
        drive(&s);
    }

    #[test]
    fn any_input_table_is_an_error_or_a_run(t in "\\PC{0,200}") {
        let mut plc = Plc::new(parse(BASE).unwrap()).unwrap();
        if let Ok(rows) = parse_inputs(&t, &plc) {
            let _ = run(&mut plc, 10_000, 4, &rows);
        }
    }
}

#[test]
fn deep_nesting_is_refused_not_overflowed() {
    let deep = format!(
        "PROGRAM p VAR x : INT; END_VAR x := {}1{}; END_PROGRAM",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    assert!(parse(&deep).unwrap_err().message.contains("deeper"));
    let ifs = format!(
        "PROGRAM p VAR x : BOOL; END_VAR {} x := TRUE; {} END_PROGRAM",
        "IF x THEN ".repeat(2000),
        "END_IF;".repeat(2000)
    );
    assert!(parse(&ifs).unwrap_err().message.contains("deeper"));
    let negs = format!(
        "PROGRAM p VAR x : INT; END_VAR x := {}1; END_PROGRAM",
        "-".repeat(10000)
    );
    assert!(parse(&negs).is_err());
}

#[test]
fn a_run_reads_a_table_and_records_every_scan() {
    let mut plc = Plc::new(parse(BASE).unwrap()).unwrap();
    let rows = parse_inputs("go, x\n0, 1\n1, 1\n1, 1\n1, 1\n", &plc).unwrap();
    let r = run(&mut plc, 10_000, 5, &rows).unwrap();
    assert_eq!(r.rows.len(), 5);
    assert_eq!(r.rows.last().unwrap().0, 40_000);
    assert!(parse_inputs("nope\n1\n", &plc)
        .unwrap_err()
        .message
        .contains("not a VAR_INPUT"));
    assert!(parse_inputs("go\nmaybe\n", &plc)
        .unwrap_err()
        .message
        .contains("not a BOOL"));
    assert!(parse_inputs("go, x\n1\n", &plc)
        .unwrap_err()
        .message
        .contains("values"));
}

#[test]
fn a_very_long_expression_is_refused_not_overflowed() {
    let long = format!(
        "PROGRAM p VAR x : DINT; END_VAR x := 1{}; END_PROGRAM",
        "+1".repeat(100_000)
    );
    assert!(parse(&long).unwrap_err().message.contains("500 operators"));
    let ok = format!(
        "PROGRAM p VAR x : DINT; END_VAR x := 1{}; END_PROGRAM",
        "+1".repeat(450)
    );
    let mut plc = Plc::new(parse(&ok).unwrap()).unwrap();
    plc.scan(1000).unwrap();
}

#[test]
fn the_fuzz_bases_are_valid_programs() {
    for src in [BASE, POUS, LADDER] {
        let mut plc = Plc::new(parse(src).unwrap()).unwrap();
        plc.scan(10_000).unwrap();
    }
}
