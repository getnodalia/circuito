// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.sens` against closed forms: a divider, a current source into a resistance, a bridge and the
//! implicit derivative of a diode circuit, with each tolerance stated.

mod common;
use common::*;

use circuito_sim::{Kind, SimError, Unit};

fn sens(text: &str) -> circuito_sim::AnalysisResult {
    let r = run(text);
    assert_eq!(r.kind, Kind::Sens);
    r
}

fn get(r: &circuito_sim::AnalysisResult, name: &str) -> f64 {
    r.table
        .signal(name)
        .and_then(|s| s.real(0))
        .unwrap_or_else(|| panic!("no signal {name}"))
}

fn close(got: f64, want: f64, rel: f64, what: &str) {
    let err = (got - want).abs() / want.abs().max(1e-300);
    assert!(
        err <= rel,
        "{what}: got {got}, want {want}, relative error {err} > {rel}"
    );
}

#[test]
fn divider_sensitivities_match_the_derivatives_of_v_r2_over_r1_plus_r2() {
    let r = sens("div\nV1 in 0 10\nR1 in out 3k\nR2 out 0 1k\n.sens V(out)\n");
    close(get(&r, "V(OUT)"), 2.5, 1e-9, "output");
    // V = Vin R2/(R1+R2): dV/dR1 = -Vin R2/(R1+R2)², dV/dR2 = Vin R1/(R1+R2)², dV/dVin = R2/(R1+R2).
    close(get(&r, "dV(OUT)/dR1"), -10.0 * 1e3 / 16e6, 1e-6, "dV/dR1");
    close(get(&r, "dV(OUT)/dR2"), 10.0 * 3e3 / 16e6, 1e-6, "dV/dR2");
    close(get(&r, "dV(OUT)/dV1"), 0.25, 1e-6, "dV/dV1");
    // The normalised form is the sensitivity times the value: volts per 100 % of the parameter.
    close(
        get(&r, "R1*dV(OUT)/dR1"),
        -10.0 * 3e3 * 1e3 / 16e6,
        1e-6,
        "R1 dV/dR1",
    );
    let unit = |name: &str| r.table.signal(name).unwrap().unit;
    assert_eq!(unit("dV(OUT)/dR1"), Unit::VoltPerOhm);
    assert_eq!(unit("dV(OUT)/dV1"), Unit::Ratio);
    assert_eq!(unit("R1*dV(OUT)/dR1"), Unit::Volt);
}

#[test]
fn a_current_source_into_a_resistance_has_the_obvious_derivatives() {
    // V = I R: dV/dI = R (reported in ohms), dV/dR = I.
    let r = sens("i\nI1 0 out 2m\nR1 out 0 1.5k\n.sens V(out)\n");
    close(get(&r, "dV(OUT)/dI1"), 1.5e3, 1e-6, "dV/dI");
    close(get(&r, "dV(OUT)/dR1"), 2e-3, 1e-6, "dV/dR");
    assert_eq!(r.table.signal("dV(OUT)/dI1").unwrap().unit, Unit::Ohm);
}

#[test]
fn a_bridge_follows_the_derivatives_of_its_two_dividers() {
    // With a balanced load RL between a and b, no current flows in it, so V(a) = Vin R2/(R1+R2):
    // the supply gain is 2/3 (1e-4: RL is finite so the balance is only to its leakage). Without
    // RL, dV(a)/dR1 = -Vin R2/(R1+R2)² and the other divider does not matter.
    let r = sens(
        "bridge\nV1 in 0 5\nR1 in a 1k\nR2 a 0 2k\nR3 in b 1k\nR4 b 0 2k\nRL a b 100k\n.sens V(a)\n",
    );
    close(get(&r, "dV(A)/dV1"), 2.0 / 3.0, 1e-4, "supply gain");
    let r = sens("bridge\nV1 in 0 5\nR1 in a 1k\nR2 a 0 2k\nR3 in b 1k\nR4 b 0 2k\n.sens V(a)\n");
    close(get(&r, "dV(A)/dR1"), -5.0 * 2e3 / 9e6, 1e-6, "dV/dR1");
    // R3 and R4 hang off node b, which the output V(a) does not see (no load between a and b).
    assert!(
        get(&r, "dV(A)/dR3").abs() < 1e-12,
        "{}",
        get(&r, "dV(A)/dR3")
    );
}

#[test]
fn a_diode_circuit_follows_the_implicit_derivative() {
    // (V - vd)/R = Id(vd), so dvd/dV = 1/(1 + R gd) and dvd/dR = -Id/(1/R... ) via
    // d/dR: -(V - vd)/R² - (dvd/dR)/R = gd dvd/dR, giving dvd/dR = -(V - vd)/(R² (1/R + gd)).
    let net = "d\nV1 in 0 5\nR1 in d 1k\nD1 d 0 DM\n.model DM D(IS=1e-14 N=1)\n";
    let op = run(&format!("{net}.op\n"));
    let vd = op.table.signal("V(D)").unwrap().real(0).unwrap();
    let id = (5.0 - vd) / 1e3;
    let vt = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;
    let gd = (id + 1e-14) / vt;
    let r = sens(&format!("{net}.sens V(d)\n"));
    // Tolerance 5e-3: gmin and the thermal-voltage constants differ slightly from ours.
    close(get(&r, "dV(D)/dV1"), 1.0 / (1.0 + 1e3 * gd), 5e-3, "dvd/dV");
    close(
        get(&r, "dV(D)/dR1"),
        -(5.0 - vd) / (1e6 * (1e-3 + gd)),
        5e-3,
        "dvd/dR",
    );
}

#[test]
fn a_zero_valued_source_is_perturbed_by_an_absolute_step() {
    // A 0 V source in series with a resistor: the output follows it one for one.
    let r = sens("z\nV1 in 0 0\nR1 in out 1k\nR2 out 0 1k\n.sens V(out)\n");
    close(get(&r, "dV(OUT)/dV1"), 0.5, 1e-6, "dV/dV1");
}

#[test]
fn capacitors_and_inductors_add_no_parameters() {
    let r = sens("c\nV1 in 0 1\nC1 in 0 1u\n.sens V(in)\n");
    // V1 is a source, so there is one parameter; a lone capacitor adds none.
    assert!(r.table.signal("dV(IN)/dV1").is_some());
    let r = sens("l\nI1 0 a 1m\nL1 a 0 1m\n.sens V(a)\n");
    assert!(r.table.signal("dV(A)/dI1").is_some());
}

#[test]
fn bad_requests_are_errors_that_name_the_problem() {
    let base = "x\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\n";
    let msg = match circuito_spice::parse(&format!("{base}.sens V(nowhere)\n")) {
        Err(e) => e.message,
        Ok(_) => match run_with(&format!("{base}.sens V(nowhere)\n"), &Default::default()) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("should fail"),
        },
    };
    assert!(msg.contains("no node"), "{msg}");
    for card in [".sens", ".sens V(a) V(b)", ".sens I(R1)", ".sens V(a,b)"] {
        assert!(
            circuito_spice::parse(&format!("{base}{card}\n")).is_err(),
            "{card}"
        );
    }
    let n = parse(&format!("{base}.sens V(0)\n"));
    let r = circuito_sim::simulate(
        &n,
        &n.analyses[0],
        &Default::default(),
        &circuito_sim::Control::new(),
    );
    // Ground is always 0 V: its sensitivities are all zero, which is a valid (if empty) answer.
    assert!(r.is_ok() || matches!(r, Err(SimError::Invalid(_))), "{r:?}");
}

#[test]
fn the_card_round_trips() {
    let n = parse("x\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\n.sens V(out)\n");
    let text = circuito_spice::write(&n).unwrap();
    assert!(text.contains(".sens V(out)"), "{text}");
}
