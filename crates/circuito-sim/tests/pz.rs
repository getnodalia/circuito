// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.pz` against closed forms: first- and second-order networks, a lead network with a finite
//! zero, a current-source input, a three-stage ladder (checked against the roots of its
//! polynomial) and a diode's small-signal pole, with each tolerance stated.

mod common;
use common::*;

use circuito_sim::{Kind, SimError};

/// `(re, im)` of the poles and of the zeros, each in the order the result lists them.
type Roots = Vec<(f64, f64)>;

fn pz(text: &str) -> (Roots, Roots) {
    let r = run(text);
    assert_eq!(r.kind, Kind::Pz);
    let col = |name: &str| -> Vec<f64> {
        let s = r.table.signal(name).unwrap();
        (0..r.table.axis.len())
            .map(|i| s.real(i).unwrap())
            .collect()
    };
    let (re, im, zero) = (col("Re(s)"), col("Im(s)"), col("zero"));
    let mut poles = Vec::new();
    let mut zeros = Vec::new();
    for i in 0..re.len() {
        let root = (re[i], im[i]);
        if zero[i] > 0.5 {
            zeros.push(root);
        } else {
            poles.push(root);
        }
    }
    (poles, zeros)
}

fn near(got: (f64, f64), want: (f64, f64), rel: f64, what: &str) {
    let scale = (want.0.hypot(want.1)).max(1e-300);
    let err = (got.0 - want.0).hypot(got.1 - want.1) / scale;
    assert!(
        err <= rel,
        "{what}: got {got:?}, want {want:?}, relative error {err} > {rel}"
    );
}

#[test]
fn rc_low_pass_has_one_pole_and_no_zero() {
    let (poles, zeros) = pz("rc\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1u\n.pz V(out) V1\n");
    assert_eq!(poles.len(), 1, "{poles:?}");
    assert!(zeros.is_empty(), "{zeros:?}");
    // s = -1/RC = -1000 rad/s; tolerance 1e-9 (dense eigenvalues of a 3 by 3 pencil).
    near(poles[0], (-1000.0, 0.0), 1e-9, "pole");
}

#[test]
fn rc_high_pass_has_a_zero_at_the_origin() {
    let (poles, zeros) = pz("hp\nV1 in 0 1\nC1 in out 1u\nR1 out 0 1k\n.pz V(out) V1\n");
    assert_eq!(poles.len(), 1, "{poles:?}");
    assert_eq!(zeros.len(), 1, "{zeros:?}");
    near(poles[0], (-1000.0, 0.0), 1e-9, "pole");
    assert!(
        zeros[0].0.abs() < 1e-6 && zeros[0].1.abs() < 1e-6,
        "{zeros:?}"
    );
}

#[test]
fn underdamped_series_rlc_has_a_complex_pair() {
    // H = 1/(1 + sRC + s²LC): s = -R/2L ± j sqrt(1/LC - (R/2L)²) = -5000 ± j 8660.254.
    let (poles, zeros) =
        pz("rlc\nV1 in 0 1\nR1 in a 100\nL1 a out 10m\nC1 out 0 1u\n.pz V(out) V1\n");
    assert!(zeros.is_empty(), "{zeros:?}");
    assert_eq!(poles.len(), 2, "{poles:?}");
    let w = (1.0e8_f64 - 25.0e6).sqrt();
    let (a, b) = (poles[0], poles[1]);
    let (lo, hi) = if a.1 < b.1 { (a, b) } else { (b, a) };
    near(lo, (-5000.0, -w), 1e-8, "lower pole");
    near(hi, (-5000.0, w), 1e-8, "upper pole");
}

#[test]
fn lead_network_has_a_finite_zero() {
    // R1 || C1 in series with R2: H = R2 (1 + s R1 C1)/(R1 + R2 + s R1 R2 C1).
    // Zero -1/(R1 C1) = -1000 rad/s; pole -(R1 + R2)/(R1 R2 C1) = -11000 rad/s.
    let (r1, r2, c1) = (10e3_f64, 1e3_f64, 100e-9_f64);
    let (poles, zeros) = pz(&format!(
        "lead\nV1 in 0 1\nR1 in out {r1}\nC1 in out {c1}\nR2 out 0 {r2}\n.pz V(out) V1\n"
    ));
    assert_eq!(poles.len(), 1, "{poles:?}");
    assert_eq!(zeros.len(), 1, "{zeros:?}");
    near(zeros[0], (-1.0 / (r1 * c1), 0.0), 1e-8, "zero");
    near(poles[0], (-(r1 + r2) / (r1 * r2 * c1), 0.0), 1e-8, "pole");
}

#[test]
fn a_current_source_input_gives_the_same_pole() {
    // I1 into R || C: H = R/(1 + sRC), pole -1/RC = -500 rad/s.
    let (poles, zeros) = pz("i\nI1 0 out 1m\nR1 out 0 2k\nC1 out 0 1u\n.pz V(out) I1\n");
    assert!(zeros.is_empty(), "{zeros:?}");
    assert_eq!(poles.len(), 1, "{poles:?}");
    near(poles[0], (-500.0, 0.0), 1e-9, "pole");
}

#[test]
fn three_stage_ladder_matches_the_roots_of_its_polynomial() {
    // Unloaded equal-section RC ladder: H = 1/(1 + 5x + 6x² + x³), x = sRC.
    let (r, c) = (1e3_f64, 1e-6_f64);
    let (poles, zeros) = pz(&format!(
        "ladder\nV1 in 0 1\nR1 in a {r}\nC1 a 0 {c}\nR2 a b {r}\nC2 b 0 {c}\nR3 b out {r}\nC3 out 0 {c}\n.pz V(out) V1\n"
    ));
    assert!(zeros.is_empty(), "{zeros:?}");
    assert_eq!(poles.len(), 3, "{poles:?}");
    // Ascending coefficients of x³ + 6x² + 5x + 1, solved by an independent routine.
    let x = nodalia_numerics::roots::poly_roots(&[1.0, 5.0, 6.0, 1.0]).unwrap();
    let mut want: Vec<f64> = x.iter().map(|z| z.re / (r * c)).collect();
    want.sort_by(f64::total_cmp);
    let mut got: Vec<f64> = poles.iter().map(|p| p.0).collect();
    got.sort_by(f64::total_cmp);
    for (g, w) in got.iter().zip(&want) {
        near((*g, 0.0), (*w, 0.0), 1e-7, "ladder pole");
    }
    assert!(poles.iter().all(|p| p.1.abs() < 1e-3), "{poles:?}");
}

#[test]
fn two_stage_high_pass_has_a_double_zero_at_the_origin() {
    // H = s²R1R2C1C2/(1 + s(R1C1 + R2C2 + R1C2) + s²R1R2C1C2).
    let (r1, r2, c1, c2) = (1e3_f64, 2e3_f64, 1e-6_f64, 0.5e-6_f64);
    let (poles, zeros) = pz(&format!(
        "hp2\nV1 in 0 1\nC1 in a {c1}\nR1 a 0 {r1}\nC2 a out {c2}\nR2 out 0 {r2}\n.pz V(out) V1\n"
    ));
    assert_eq!(poles.len(), 2, "{poles:?}");
    assert_eq!(zeros.len(), 2, "{zeros:?}");
    // Quadratic a s² + b s + 1 with a = R1R2C1C2 and b = R1C1 + R2C2 + R1C2.
    let a = r1 * r2 * c1 * c2;
    let b = r1 * c1 + r2 * c2 + r1 * c2;
    let disc = (b * b - 4.0 * a).sqrt();
    let mut want = [(-b + disc) / (2.0 * a), (-b - disc) / (2.0 * a)];
    want.sort_by(f64::total_cmp);
    let mut got: Vec<f64> = poles.iter().map(|p| p.0).collect();
    got.sort_by(f64::total_cmp);
    for (g, w) in got.iter().zip(&want) {
        near((*g, 0.0), (*w, 0.0), 1e-8, "pole");
    }
    // A double root is found to about the square root of the rounding error: 1e-6 of a pole.
    for z in &zeros {
        assert!(z.0.hypot(z.1) < 1e-6 * want[0].abs(), "{zeros:?}");
    }
}

#[test]
fn a_buffered_lead_and_low_pass_has_a_finite_zero_at_relative_degree_one() {
    // Lead network (zero -1000, pole -11000) into a unity buffer and an RC low-pass (pole -2000).
    let (poles, zeros) = pz(
        "chain\nV1 in 0 1\nR1 in a 10k\nC1 in a 100n\nR2 a 0 1k\nE1 b 0 a 0 1\nR3 b out 1k\nC2 out 0 500n\n.pz V(out) V1\n",
    );
    assert_eq!(zeros.len(), 1, "{zeros:?}");
    assert_eq!(poles.len(), 2, "{poles:?}");
    near(zeros[0], (-1000.0, 0.0), 1e-8, "zero");
    let mut got: Vec<f64> = poles.iter().map(|p| p.0).collect();
    got.sort_by(f64::total_cmp);
    // Two capacitors, two states; the buffer isolates the stages, so the poles are each stage's.
    near((got[0], 0.0), (-11000.0, 0.0), 1e-8, "lead pole");
    near((got[1], 0.0), (-2000.0, 0.0), 1e-8, "low-pass pole");
}

#[test]
fn a_diode_shunt_moves_the_pole_by_its_dynamic_conductance() {
    let net = "d\nV1 in 0 5\nR1 in d 1k\nD1 d 0 DM\nC1 d 0 1u\n.model DM D(IS=1e-14 N=1)\n";
    let op = run(&format!("{net}.op\n"));
    let vd = op.table.signal("V(D)").unwrap().real(0).unwrap();
    let id = (5.0 - vd) / 1e3;
    let vt = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;
    let gd = (id + 1e-14) / vt;
    let (poles, _) = pz(&format!("{net}.pz V(d) V1\n"));
    assert_eq!(poles.len(), 1, "{poles:?}");
    // -(1/R + gd)/C. Tolerance 5e-3: gmin and the thermal-voltage constants differ slightly.
    near(poles[0], (-(1e-3 + gd) / 1e-6, 0.0), 5e-3, "pole");
}

#[test]
fn a_purely_resistive_circuit_has_nothing_to_report_and_says_so() {
    let r = run("div\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\n.pz V(out) V1\n");
    assert_eq!(r.table.axis.len(), 0);
    assert!(
        r.info.warnings.iter().any(|w| w.contains("no reactive")),
        "{:?}",
        r.info.warnings
    );
}

#[test]
fn bad_requests_are_errors_that_name_the_problem() {
    let base = "x\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1u\n";
    for (card, expect) in [
        (".pz V(out) V9", "V9"),
        (".pz V(out) R1", "not a voltage or current source"),
        (".pz V(nowhere) V1", "no node"),
    ] {
        let text = format!("{base}{card}\n");
        let msg = match circuito_spice::parse(&text) {
            Err(e) => e.message,
            Ok(_) => match run_with(&text, &Default::default()) {
                Err(e) => e.to_string(),
                Ok(_) => panic!("{card} should fail"),
            },
        };
        assert!(msg.contains(expect), "`{card}`: {msg}");
    }
    let n = parse(&format!("{base}.pz V(0) V1\n"));
    let err = circuito_sim::simulate(
        &n,
        &n.analyses[0],
        &Default::default(),
        &circuito_sim::Control::new(),
    );
    assert!(matches!(err, Err(SimError::Invalid(_))), "{err:?}");
    for card in [
        ".pz",
        ".pz V(out)",
        ".pz I(R1) V1",
        ".pz V(a,b) V1",
        ".pz V(out) V1 V2",
    ] {
        assert!(
            circuito_spice::parse(&format!("{base}{card}\n")).is_err(),
            "{card}"
        );
    }
}

#[test]
fn the_card_round_trips() {
    let n = parse("x\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1u\n.pz V(out) V1\n");
    let text = circuito_spice::write(&n).unwrap();
    assert!(text.contains(".pz V(out) V1"), "{text}");
}

#[test]
fn a_capacitor_across_a_voltage_source_is_an_error_not_a_wrong_answer() {
    // The capacitor is forced by the source: an impulsive response, with no finite poles to name.
    let n = parse("loop\nV1 in 0 1\nC1 in 0 1u\nR1 in out 1k\nR2 out 0 1k\n.pz V(out) V1\n");
    let r = circuito_sim::simulate(
        &n,
        &n.analyses[0],
        &Default::default(),
        &circuito_sim::Control::new(),
    );
    match r {
        Err(SimError::Invalid(m)) => assert!(m.contains("singular") || m.contains("impuls"), "{m}"),
        // The solver may also remove the dead capacitor; then the divider has no dynamics.
        Ok(r) => assert_eq!(r.table.axis.len(), 0, "{:?}", r.table),
        Err(e) => panic!("{e}"),
    }
}
