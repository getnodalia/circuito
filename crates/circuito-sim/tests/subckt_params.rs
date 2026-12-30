// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.subckt NAME ports PARAMS: K=V` and `X... NAME K=V`: every instance is checked against the
//! closed form for its own values.

mod common;
use common::*;

use circuito_sim::{simulate_steps, Control};

const DIV: &str =
    ".subckt DIV in out bot PARAMS: RT=1k RB=1k\nR1 in out {RT}\nR2 out bot {2*RB}\n.ends DIV\n";

fn parse_err(text: &str) -> circuito_spice::ParseError {
    circuito_spice::parse(text).expect_err("the netlist should be refused")
}

fn v(text: &str, node: &str) -> f64 {
    let n = parse(text);
    let a = n.analyses.first().cloned().expect("an analysis card");
    let r = circuito_sim::simulate(
        &n,
        &a,
        &circuito_sim::Options::from_netlist(&n).unwrap(),
        &Control::new(),
    )
    .unwrap();
    op(&r.table, node)
}

#[test]
fn instances_of_one_definition_take_their_own_values_and_defaults() {
    // Bottom resistor is 2*RB: 3k gives 10 * 6k / 7k, the default 1k gives 10 * 2k / 3k.
    let net = format!(
        "x\nV1 a 0 10\n{DIV}X1 a o1 0 DIV RB=3k\nX2 a o2 0 DIV\nX3 a o3 0 DIV RT=2k RB=2k\n.op\n"
    );
    assert_close(v(&net, "V(o1)"), 10.0 * 6.0 / 7.0, 1e-9, 1e-12, "V(o1)");
    assert_close(v(&net, "V(o2)"), 10.0 * 2.0 / 3.0, 1e-9, 1e-12, "V(o2)");
    assert_close(v(&net, "V(o3)"), 10.0 * 4.0 / 6.0, 1e-9, 1e-12, "V(o3)");
}

#[test]
fn instances_with_the_same_values_share_one_circuit() {
    let p = circuito_spice::parse(&format!(
        "x\nV1 a 0 10\n{DIV}X1 a o1 0 DIV RB=3k\nX2 a o2 0 DIV RB=3k\nX3 a o3 0 DIV\n.op\n"
    ))
    .unwrap();
    assert_eq!(p.netlist.subckts.len(), 2, "{:?}", p.netlist.subckts.keys());
}

#[test]
fn an_instance_can_take_its_value_from_a_global_parameter() {
    let net = format!("x\n.param Rg=2k\nV1 a 0 10\n{DIV}X1 a o 0 DIV RB={{Rg}}\n.op\n");
    assert_close(v(&net, "V(o)"), 10.0 * 4.0 / 5.0, 1e-9, 1e-12, "V(o)");
}

#[test]
fn a_global_parameter_steps_through_the_instances_that_use_it() {
    let net = format!(
        "x\n.param Rg=1k\nV1 a 0 10\n{DIV}X1 a o 0 DIV RB={{Rg}}\n.step param Rg list 1k 3k\n.op\n"
    );
    let n = parse(&net);
    let a = n.analyses.first().cloned().unwrap();
    let runs = simulate_steps(&n, &a, &Control::new()).unwrap();
    assert_eq!(runs.len(), 2);
    for run in &runs {
        let rb = 2.0 * run.value;
        let want = 10.0 * rb / (1e3 + rb);
        let got = op(&run.result.as_ref().unwrap().table, "V(o)");
        assert_close(got, want, 1e-9, 1e-12, "V(o)");
    }
}

#[test]
fn the_written_netlist_reads_back_to_the_same_answer() {
    let net = format!("x\nV1 a 0 10\n{DIV}X1 a o1 0 DIV RB=3k\nX2 a o2 0 DIV\n.op\n");
    let p = circuito_spice::parse(&net).unwrap();
    let text = circuito_spice::write(&p.netlist).unwrap();
    assert_close(v(&text, "V(o1)"), v(&net, "V(o1)"), 1e-12, 0.0, "V(o1)");
    assert_close(v(&text, "V(o2)"), v(&net, "V(o2)"), 1e-12, 0.0, "V(o2)");
}

#[test]
fn bad_parameters_are_errors_with_the_line_that_names_them() {
    let e = parse_err(&format!("x\nV1 a 0 10\n{DIV}X1 a o 0 DIV RX=3k\n.op\n"));
    assert!(
        e.message.contains("no parameter RX") && e.message.contains("RT, RB"),
        "{e}"
    );
    assert_eq!(e.line, 7, "{e}");
    let e = parse_err("x\nV1 a 0 10\n.subckt P a b\nR1 a b 1k\n.ends\nX1 a 0 P W=1\n.op\n");
    assert!(e.message.contains("has no parameters"), "{e}");
    let e = parse_err("x\n.subckt P a b W=1k W=2k\nR1 a b {W}\n.ends\n.op\n");
    assert!(e.message.contains("given twice"), "{e}");
    let e = parse_err("x\n.subckt P a b W=1k\nR1 a b {W}\n.op\n");
    assert!(e.message.contains("never closed"), "{e}");
    let e = parse_err("x\n.subckt P a b W=1k\n.subckt Q a b\n.ends\n.ends\n.op\n");
    assert!(e.message.contains("nested"), "{e}");
    let e = parse_err("x\n.subckt P a b W=1k\nR1 a b {Z}\n.ends\nV1 a 0 1\nX1 a 0 P\n.op\n");
    assert_eq!(e.line, 3, "{e}");
}

#[test]
fn an_instance_of_a_parametrised_definition_inside_another_definition_takes_its_values() {
    // Bottom resistor is 2*RB = 2k under RT = 1k.
    let net = format!(
        "x\nV1 a 0 10\n{DIV}.subckt OUTER p q\nX9 p q 0 DIV RB=1k\n.ends\nX1 a o OUTER\n.op\n"
    );
    assert_close(v(&net, "V(o)"), 10.0 * 2.0 / 3.0, 1e-9, 1e-12, "V(o)");
}

#[test]
fn a_definition_nobody_uses_warns_that_its_body_was_not_checked() {
    let p = circuito_spice::parse(&format!("x\nV1 a 0 10\nR1 a 0 1k\n{DIV}.op\n")).unwrap();
    assert!(
        p.warnings
            .iter()
            .any(|w| w.message.contains("no instance uses it")),
        "{:?}",
        p.warnings
    );
}
