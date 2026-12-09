// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Monte Carlo and corner runs (`mc`, `gauss`, `wc` with `.step param run`): the spread of the
//! results is checked against the analytic propagation of the tolerances, with the statistical
//! bound of each comparison stated.

mod common;
use common::*;

use circuito_sim::{
    measure, measure_statistics, point_statistics, simulate_steps, AnalysisResult, Control,
    Statistics,
};

fn runs(text: &str) -> (Vec<(f64, AnalysisResult)>, circuito_core::netlist::Netlist) {
    let n = parse(text);
    let a = n.analyses.first().cloned().expect("an analysis card");
    let all = simulate_steps(&n, &a, &Control::new()).expect("a .step to run");
    let ok = all
        .into_iter()
        .map(|r| (r.value, r.result.expect("every run should work")))
        .collect();
    (ok, n)
}

fn stats_of(text: &str, name: &str) -> Statistics {
    let (r, _) = runs(text);
    let refs: Vec<&AnalysisResult> = r.iter().map(|(_, x)| x).collect();
    point_statistics(&refs)
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no statistics for {name}"))
}

#[test]
fn a_divider_of_two_five_percent_resistors_spreads_as_the_linearised_formula_says() {
    // V = 10 R2 / (R1 + R2) with each R uniform in 1k * (1 +- 0.05): dV = 2.5e-3 (dR2 - dR1) per
    // ohm, var(dR) = 50^2 / 3, so sigma_V = 2.5e-3 * sqrt(2 * 50^2 / 3) = 0.10206 V and the mean
    // is 5 V. With N = 1000 (the most a `.step` runs) the sample sigma is within 7 % (about 3.7
    // standard errors: the kurtosis of a difference of two uniforms gives 1.9 %) and the mean
    // within 0.016 V (5 standard errors of 0.0032 V); the extremes cannot leave the corner values
    // 4.75 V and 5.25 V.
    let text = "mc\n.param run=0\nV1 in 0 10\nR1 in out {mc(1k,0.05)}\nR2 out 0 {mc(1k,0.05)}\n.step param run 1 1000 1\n.op\n";
    let s = stats_of(text, "V(out)");
    assert_eq!((s.count, s.failed), (1000, 0));
    let sigma = 2.5e-3 * (2.0f64 * 50.0 * 50.0 / 3.0).sqrt();
    assert!((s.mean - 5.0).abs() < 0.016, "mean {}", s.mean);
    assert!(
        (s.std_dev / sigma - 1.0).abs() < 0.07,
        "sigma {} vs {sigma}",
        s.std_dev
    );
    assert!(s.min >= 4.75 && s.max <= 5.25, "{} {}", s.min, s.max);
    assert!(s.max - s.min > 0.3, "the runs should fill most of the band");
}

#[test]
fn run_zero_is_the_nominal_circuit() {
    let text =
        "mc\n.param run=0\nV1 in 0 10\nR1 in out {mc(1k,0.05)}\nR2 out 0 {mc(1k,0.05)}\n.op\n";
    let r = run(text);
    assert_close(op(&r.table, "V(out)"), 5.0, 1e-12, 0.0, "V(out)");
}

#[test]
fn a_gaussian_resistor_spreads_as_its_sigma_times_the_divider_slope() {
    // R2 = 1k + gauss(10) ohm: dV/dR2 = 10 R1 / (R1 + R2)^2 = 2.5e-3 V/ohm, so sigma_V = 0.025 V.
    // N = 1000: the sample sigma is within 8 % (2.2 % standard error) and the mean within 0.004 V
    // (5 standard errors of 0.0008 V).
    let text = "g\n.param run=0 seed=7\nV1 in 0 10\nR1 in out 1k\nR2 out 0 {1k+gauss(10)}\n.step param run 1 1000 1\n.op\n";
    let s = stats_of(text, "V(out)");
    assert!((s.mean - 5.0).abs() < 0.004, "mean {}", s.mean);
    assert!(
        (s.std_dev / 0.025 - 1.0).abs() < 0.08,
        "sigma {}",
        s.std_dev
    );
}

#[test]
fn the_same_netlist_and_seed_draw_the_same_circuits_and_another_seed_does_not() {
    let make = |seed: u32| {
        format!("r\n.param run=0 seed={seed}\nV1 in 0 1\nR1 in 0 {{mc(1k,0.1)}}\n.step param run 1 5 1\n.op\n")
    };
    let a = circuito_spice::parse(&make(1)).unwrap().netlist;
    let b = circuito_spice::parse(&make(1)).unwrap().netlist;
    let c = circuito_spice::parse(&make(2)).unwrap().netlist;
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn corner_runs_visit_the_extremes_of_both_tolerances() {
    // Two wc(1k, 0.05): runs 1..4 are the four corners. Divider outputs: both low 5, R1 high and
    // R2 low 4.75 (950/2000 * 10), R1 low and R2 high 5.25, both high 5.
    let text = "wc\n.param run=0\nV1 in 0 10\nR1 in out {wc(1k,0.05)}\nR2 out 0 {wc(1k,0.05)}\n.step param run 1 4 1\n.op\n";
    let (r, _) = runs(text);
    let v: Vec<f64> = r.iter().map(|(_, x)| op(&x.table, "V(out)")).collect();
    for (got, want) in v.iter().zip([5.0, 4.75, 5.25, 5.0]) {
        assert!((got - want).abs() < 1e-9, "{v:?}");
    }
    let s = stats_of(text, "V(out)");
    assert!((s.min - 4.75).abs() < 1e-9 && (s.max - 5.25).abs() < 1e-9);
}

#[test]
fn the_time_constant_of_an_rc_with_a_ten_percent_resistor_spreads_as_rc_times_tolerance() {
    // tau = R C with R = 1k * (1 + 0.1 u), u uniform in [-1, 1]: mean 1 ms, sigma 1 ms * 0.1 /
    // sqrt(3) = 57.7 us. The `.meas` reads the 63.2 % crossing. N = 300: the mean is within 2 % of
    // tau (3 standard errors of 3.3 us are 10 us) and the sigma within 15 % (about 4 standard
    // errors, plus the sample density's interpolation error on a 1 ms time constant).
    let text = "rc\n.param run=0\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out {mc(1k,0.1)}\nC1 out 0 1u\n.tran 5u 5m 0 5u\n.meas tran t63 when v(out)=0.6321205588285577 rise=1\n.step param run 1 300 1\n";
    let (r, n) = runs(text);
    let per_run: Vec<_> = r.iter().map(|(_, x)| measure(&n, x)).collect();
    let s = &measure_statistics(&per_run)[0];
    assert_eq!((s.count, s.failed), (300, 0), "{s:?}");
    assert!((s.mean / 1e-3 - 1.0).abs() < 0.02, "mean {}", s.mean);
    let sigma = 1e-3 * 0.1 / 3.0f64.sqrt();
    assert!(
        (s.std_dev / sigma - 1.0).abs() < 0.15,
        "sigma {} vs {sigma}",
        s.std_dev
    );
}

#[test]
fn a_random_value_without_a_run_parameter_is_refused_with_the_fix() {
    let e = circuito_spice::parse("x\nV1 in 0 1\nR1 in 0 {mc(1k,0.05)}\n.op\n")
        .expect_err("no run parameter");
    assert!(e.message.contains(".param run=0"), "{e}");
    assert_eq!(e.line, 3);
}
