// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.step param`: every run reads the circuit again with its own parameter value and is checked
//! against the closed form for that value.

mod common;
use common::*;

use circuito_sim::{simulate_steps, Control, StepRun};
use nodalia_numerics::Complex64;

const TAU: f64 = std::f64::consts::TAU;

fn steps(text: &str) -> Vec<StepRun> {
    let n = parse(text);
    let a = n.analyses.first().cloned().expect("an analysis card");
    simulate_steps(&n, &a, &Control::new()).expect("a .step to run")
}

fn table(run: &StepRun) -> &circuito_sim::Table {
    match &run.result {
        Ok(r) => &r.table,
        Err(e) => panic!("run {} = {}: {e}", run.target, run.value),
    }
}

fn parse_err(text: &str) -> circuito_spice::ParseError {
    circuito_spice::parse(text).expect_err("the netlist should be refused")
}

#[test]
fn a_divider_stepped_over_a_parameter_follows_the_divider_formula() {
    let runs = steps(
        "divider\n.param RL=1k\nV1 in 0 10\nR1 in out 1k\nR2 out 0 {RL}\n.step param RL list 500 1k 2k 9k\n.op\n",
    );
    assert_eq!(runs.len(), 4);
    for run in &runs {
        assert_eq!(run.target, "RL");
        let want = 10.0 * run.value / (1e3 + run.value);
        assert_close(op(table(run), "V(out)"), want, 1e-9, 1e-12, "V(out)");
    }
}

#[test]
fn a_parameter_used_in_an_expression_and_in_a_source_is_substituted_everywhere() {
    // R1 = W, R2 = 2 W: the divider ratio does not move with W, the source does.
    let runs = steps(
        "x\n.param W=1k VS=1\nV1 in 0 {VS}\nR1 in out {W}\nR2 out 0 {2*W}\n.step lin param VS 1 4 1\n.op\n",
    );
    assert_eq!(runs.len(), 4);
    for run in &runs {
        assert_close(
            op(table(run), "V(out)"),
            run.value * 2.0 / 3.0,
            1e-9,
            1e-12,
            "V(out)",
        );
    }
    let runs = steps(
        "x\n.param W=1k\nV1 in 0 6\nR1 in out {W}\nR2 out 0 {2*W}\n.step param W list 100 1k 47k\n.op\n",
    );
    for run in &runs {
        assert_close(op(table(run), "V(out)"), 4.0, 1e-9, 1e-12, "V(out)");
    }
}

#[test]
fn an_ac_sweep_stepped_over_a_capacitor_parameter_follows_h_of_jw() {
    let r = 1_000.0;
    let runs = steps(&format!(
        "rc\n.param CC=1n\nV1 in 0 DC 0 AC 1\nR1 in out {r}\nC1 out 0 {{CC}}\n.step dec param CC 1n 100n 1\n.ac lin 1 1k 1k\n"
    ));
    assert_eq!(runs.len(), 3);
    for run in &runs {
        let jw = Complex64::new(0.0, TAU * 1e3 * r * run.value);
        let want = Complex64::new(1.0, 0.0) / (Complex64::new(1.0, 0.0) + jw);
        let got = table(run).signal("V(out)").unwrap().at(0).unwrap();
        assert!(
            (got - want).norm() <= 1e-9,
            "CC = {:e}: {got} vs {want}",
            run.value
        );
    }
}

#[test]
fn the_name_is_case_insensitive_and_the_circuit_is_the_netlists_own() {
    let p = circuito_spice::parse(
        "d\n.param rl=1k\nV1 in 0 10\nR1 in out 1k\nR2 out 0 {RL}\n.step param Rl list 1k 3k\n.op\n",
    )
    .unwrap();
    let step = p.netlist.step.as_ref().unwrap();
    assert_eq!(step.target, "RL");
    assert_eq!(step.variants.len(), 2);
    // The netlist itself holds the circuit with the parameter's own value.
    assert_eq!(p.netlist.params, vec![("RL".to_string(), 1e3)]);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    p.netlist.validate().unwrap();
}

#[test]
fn a_parameter_that_does_not_exist_is_an_error_with_its_line() {
    let e = parse_err("d\nV1 in 0 10\nR1 in 0 1k\n.step param NOPE list 1 2\n.op\n");
    assert_eq!(e.line, 4, "{e}");
    assert!(e.message.contains("NOPE"), "{e}");
}

#[test]
fn a_parameter_nothing_depends_on_warns_that_every_run_is_the_same() {
    let p = circuito_spice::parse(
        "d\n.param UNUSED=1\nV1 in 0 10\nR1 in 0 1k\n.step param UNUSED list 1 2 3\n.op\n",
    )
    .unwrap();
    assert!(
        p.warnings
            .iter()
            .any(|w| w.message.contains("depends on it")),
        "{:?}",
        p.warnings
    );
}

#[test]
fn a_value_that_makes_the_circuit_invalid_is_refused_naming_the_value() {
    let e = parse_err(
        "d\n.param RL=1k\nV1 in 0 10\nR1 in out 1k\nR2 out 0 {RL}\n.step param RL list 1k 0 3k\n.op\n",
    );
    assert!(e.message.contains(".step param RL = 0"), "{e}");
}

#[test]
fn only_one_step_card_and_a_bounded_amount_of_work() {
    let e = parse_err(
        "d\n.param A=1k\nV1 in 0 1\nR1 in 0 {A}\n.step param A list 1k 2k\n.step R1 list 1k 2k\n.op\n",
    );
    assert!(e.message.contains("only one"), "{e}");
    // 1000 values of a large netlist would read it a thousand times.
    let mut text = String::from("big\n.param A=1k\nV1 n0 0 1\nR0 n0 n1 {A}\n");
    for i in 1..5_000 {
        text.push_str(&format!("R{i} n{i} n{} 1k\n", i + 1));
    }
    text.push_str("R99999 n5000 0 1k\n.step lin param A 1k 1000k 1k\n.op\n");
    let e = parse_err(&text);
    assert!(e.message.contains("too much to read"), "{e}");
}

#[test]
fn the_written_netlist_says_the_sweep_is_not_written_and_still_reads_back() {
    let p = circuito_spice::parse(
        "d\n.param RL=1k\nV1 in 0 10\nR1 in out 1k\nR2 out 0 {RL}\n.step param RL list 1k 3k\n.op\n",
    )
    .unwrap();
    let text = circuito_spice::write(&p.netlist).unwrap();
    assert!(text.contains("* .step param RL list"), "{text}");
    let back = circuito_spice::parse(&text).unwrap();
    assert!(back.netlist.step.is_none());
}
