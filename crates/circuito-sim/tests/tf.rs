// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.tf` against closed forms: dividers, a finite-gain inverting amplifier, a current source,
//! reactive parts at DC and a forward-biased diode, with each tolerance stated.

mod common;
use common::*;

use circuito_sim::{Kind, SimError};

fn tf(text: &str) -> (f64, f64, f64) {
    let r = run(text);
    assert_eq!(r.kind, Kind::Tf);
    let get = |prefix: &str| {
        r.table
            .signals
            .iter()
            .find(|s| s.name.starts_with(prefix))
            .and_then(|s| s.real(0))
            .unwrap_or_else(|| panic!("no signal {prefix}"))
    };
    (get("V("), get("Rin("), get("Rout("))
}

fn close(got: f64, want: f64, rel: f64, what: &str) {
    let err = (got - want).abs() / want.abs().max(1e-300);
    assert!(
        err <= rel,
        "{what}: got {got}, want {want}, relative error {err} > {rel}"
    );
}

#[test]
fn divider_gain_input_and_output_resistance() {
    let (g, rin, rout) = tf("div\nV1 in 0 10\nR1 in out 3k\nR2 out 0 1k\n.tf V(out) V1\n");
    close(g, 0.25, 1e-9, "gain");
    close(rin, 4e3, 1e-9, "input resistance R1 + R2");
    close(rout, 750.0, 1e-9, "output resistance R1 || R2");
}

#[test]
fn a_current_source_input_gives_transresistance() {
    // I1 pushes its current into `out`: V = I (R1 || R2), so the gain is that resistance too.
    let (g, rin, rout) = tf("i\nI1 0 out 1m\nR1 out 0 2k\nR2 out 0 2k\n.tf V(out) I1\n");
    close(g, 1e3, 1e-9, "transresistance");
    close(rin, 1e3, 1e-9, "resistance the current source sees");
    close(rout, 1e3, 1e-9, "output resistance");
}

#[test]
fn capacitors_are_open_and_inductors_short_at_dc() {
    let (g, rin, rout) =
        tf("rlc\nV1 in 0 5\nL1 in a 1m\nR1 a out 1k\nC1 out 0 1u\nR2 out 0 1k\n.tf V(out) V1\n");
    close(g, 0.5, 1e-9, "gain");
    close(rin, 2e3, 1e-9, "input resistance");
    close(rout, 500.0, 1e-9, "output resistance");
}

#[test]
fn finite_gain_inverting_amplifier_matches_the_feedback_formulas() {
    let a = 1e5;
    let (r1, rf) = (1e3, 1e4);
    let text =
        format!("inv\nV1 in 0 1\nR1 in m {r1}\nRF m out {rf}\nE1 out 0 0 m {a}\n.tf V(out) V1\n");
    let (g, rin, rout) = tf(&text);
    // Vout = -A Vm and Vm = (Vin Rf + Vout R1)/(R1 + Rf) give H = -(Rf/R1)/(1 + (1 + Rf/R1)/A).
    close(
        g,
        -(rf / r1) / (1.0 + (1.0 + rf / r1) / a),
        1e-9,
        "closed-loop gain",
    );
    // The summing node is a virtual ground through the amplifier: Rin = R1 + Rf/(1 + A).
    close(rin, r1 + rf / (1.0 + a), 1e-9, "input resistance");
    assert!(
        rout.abs() < 1e-6,
        "an ideal controlled source has no output resistance: {rout}"
    );
}

#[test]
fn forward_biased_diode_sees_its_dynamic_resistance() {
    let text = "d\nV1 in 0 5\nR1 in d 1k\nD1 d 0 DM\n.model DM D(IS=1e-14 N=1)\n.tf V(d) V1\n";
    let op = run("d\nV1 in 0 5\nR1 in d 1k\nD1 d 0 DM\n.model DM D(IS=1e-14 N=1)\n.op\n");
    let vd = op.table.signal("V(D)").unwrap().real(0).unwrap();
    let id = (5.0 - vd) / 1e3;
    let vt = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;
    let rd = vt / (id + 1e-14);
    let (g, rin, rout) = tf(text);
    // Tolerance 5e-3: the engine's gmin (1e-12 S) and thermal-voltage constants differ from ours.
    close(g, rd / (1e3 + rd), 5e-3, "gain across the diode");
    close(rin, 1e3 + rd, 5e-3, "input resistance R + rd");
    close(
        rout,
        1e3 * rd / (1e3 + rd),
        5e-3,
        "output resistance R || rd",
    );
}

#[test]
fn bad_requests_are_errors_that_name_the_problem() {
    let base = "x\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\n";
    for (card, expect) in [
        (".tf V(out) V9", "V9"),
        (".tf V(out) R1", "not a voltage or current source"),
        (".tf V(nowhere) V1", "no node"),
    ] {
        let text = format!("{base}{card}\n");
        let msg = match circuito_spice::parse(&text) {
            Err(e) => e.message,
            Ok(p) => match run_with(&text, &Default::default()) {
                Err(e) => e.to_string(),
                Ok(_) => panic!("{card} should fail, netlist: {:?}", p.netlist.analyses),
            },
        };
        assert!(msg.contains(expect), "`{card}`: {msg}");
    }
    let n = parse(&format!("{base}.tf V(0) V1\n"));
    let err = circuito_sim::simulate(
        &n,
        &n.analyses[0],
        &Default::default(),
        &circuito_sim::Control::new(),
    );
    assert!(matches!(err, Err(SimError::Invalid(_))), "{err:?}");
    for card in [
        ".tf",
        ".tf V(out)",
        ".tf I(R1) V1",
        ".tf V(a,b) V1",
        ".tf V(out) V1 V2",
    ] {
        assert!(
            circuito_spice::parse(&format!("{base}{card}\n")).is_err(),
            "{card}"
        );
    }
}

#[test]
fn the_card_round_trips() {
    let n = parse("x\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\n.tf V(out) v1\n");
    let again = parse(&n.to_string());
    assert_eq!(again.analyses, n.analyses);
}
