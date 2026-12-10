// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.step` validation: every run of a sweep against the closed form for its own value.

mod common;
use common::*;

use circuito_sim::{simulate_steps, Control, SimError, StepRun};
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

#[test]
fn a_divider_stepped_over_its_lower_resistor_follows_the_divider_formula() {
    let runs =
        steps("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.step R2 list 500 1k 2k 9k\n.op\n");
    let r1 = 1e3;
    assert_eq!(runs.len(), 4);
    for run in &runs {
        let want = 10.0 * run.value / (r1 + run.value);
        assert_close(op(table(run), "V(out)"), want, 1e-9, 1e-12, "V(out)");
    }
    assert_eq!(
        runs.iter().map(|r| r.value).collect::<Vec<_>>(),
        [500.0, 1e3, 2e3, 9e3]
    );
}

#[test]
fn a_dc_source_can_be_the_stepped_value() {
    let runs = steps("v\nV1 in 0 0\nR1 in out 1k\nR2 out 0 3k\n.step lin V1 1 4 1\n.op\n");
    assert_eq!(runs.len(), 4);
    for run in &runs {
        assert_close(
            op(table(run), "V(out)"),
            0.75 * run.value,
            1e-9,
            1e-12,
            "V(out)",
        );
    }
}

#[test]
fn an_ac_sweep_stepped_over_the_capacitor_moves_the_corner_as_h_of_jw_says() {
    let r = 1_000.0;
    let runs = steps(&format!(
        "rc\nV1 in 0 DC 0 AC 1\nR1 in out {r}\nC1 out 0 1n\n.step dec C1 1n 100n 1\n.ac lin 1 1k 1k\n"
    ));
    // 1 point per decade from 1 nF to 100 nF: 1 nF, 10 nF, 100 nF.
    assert_eq!(runs.len(), 3);
    for run in &runs {
        let c = run.value;
        let jw = Complex64::new(0.0, TAU * 1e3 * r * c);
        let want = Complex64::new(1.0, 0.0) / (Complex64::new(1.0, 0.0) + jw);
        let got = table(run).signal("V(out)").unwrap().at(0).unwrap();
        assert!((got - want).norm() <= 1e-9, "C = {c:e}: {got} vs {want}");
    }
}

#[test]
fn a_transient_stepped_over_the_resistor_has_the_time_constant_of_each_value() {
    let c = 1e-6;
    let runs = steps(&format!(
        "rc\nV1 in 0 PULSE(0 1 0 1p 1p 1 2)\nR1 in out 1k\nC1 out 0 {c}\n.step R1 list 500 1k 2k\n.tran 10u 5m\n"
    ));
    assert_eq!(runs.len(), 3);
    for run in &runs {
        let tau = run.value * c;
        let got = at_time(table(run), "V(out)", tau);
        // One time constant in, the response is 1 - 1/e; 0.5% covers the default tolerances.
        assert_close(got, 1.0 - (-1.0f64).exp(), 5e-3, 0.0, "V(out) at tau");
    }
}

#[test]
fn stepping_the_temperature_moves_a_forward_biased_diode_the_way_silicon_does() {
    let runs =
        steps("d\nI1 0 a DC 1m\nD1 a 0 DM\n.model DM D(IS=1e-14)\n.step temp list 0 27 100\n.op\n");
    let v: Vec<f64> = runs.iter().map(|r| op(table(r), "V(a)")).collect();
    assert!(
        v[0] > v[1] && v[1] > v[2],
        "Vd must fall as it warms: {v:?}"
    );
    // Silicon's forward drop moves by about -2 mV per kelvin.
    let slope = (v[2] - v[0]) / 100.0;
    assert!((-3.0e-3..=-1.0e-3).contains(&slope), "slope {slope:e} V/K");
}

#[test]
fn a_value_the_circuit_cannot_use_fails_its_own_run_and_the_others_still_go_ahead() {
    let runs =
        steps("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.step R2 list 1k 0 2k\n.op\n");
    assert_eq!(runs.len(), 3);
    assert!(runs[0].result.is_ok());
    assert!(
        runs[1].result.is_err(),
        "a zero resistor is not a valid value"
    );
    assert!(runs[2].result.is_ok());
}

#[test]
fn a_netlist_without_step_is_refused_with_a_message() {
    let n = parse("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.op\n");
    let e = simulate_steps(&n, &n.analyses[0], &Control::new()).unwrap_err();
    assert!(matches!(e, SimError::Invalid(m) if m.contains(".step")));
}

#[test]
fn cancelling_stops_the_remaining_runs() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    let n =
        parse("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.step R2 list 1k 2k 3k 4k\n.op\n");
    let flag = Arc::new(AtomicBool::new(true));
    let runs = simulate_steps(&n, &n.analyses[0], &Control::new().with_cancel(flag)).unwrap();
    assert!(
        runs.len() < 4,
        "a cancelled sweep stops early, ran {}",
        runs.len()
    );
    assert!(matches!(runs[0].result, Err(SimError::Cancelled)));
}

mod combined {
    use super::*;
    use circuito_sim::combine_steps;

    #[test]
    fn runs_on_one_axis_keep_the_solvers_own_samples_and_are_named_by_value() {
        let runs = steps(
            "rc\nV1 in 0 DC 0 AC 1\nR1 in out 1k\nC1 out 0 1n\n.step C1 list 1n 10n\n.ac dec 5 100 100k\n",
        );
        let all = combine_steps(&runs).unwrap();
        let (a, b) = (table(&runs[0]), table(&runs[1]));
        assert_eq!(
            all.table.axis, a.axis,
            "the frequency axis is the sweep's own"
        );
        let s1 = all.table.signal("V(out) [C1=1n]").expect("first curve");
        let s2 = all.table.signal("V(out) [C1=10n]").expect("second curve");
        assert_eq!(s1.values, a.signal("V(out)").unwrap().values);
        assert_eq!(s2.values, b.signal("V(out)").unwrap().values);
        assert!(all.info.analysis.contains("over 2 values of C1"));
    }

    #[test]
    fn transient_runs_with_their_own_time_points_land_on_one_axis_and_say_so() {
        let c = 1e-6;
        let runs = steps(&format!(
            "rc\nV1 in 0 PULSE(0 1 0 1p 1p 1 2)\nR1 in out 1k\nC1 out 0 {c}\n.step R1 list 500 2k\n.tran 10u 5m\n"
        ));
        let all = combine_steps(&runs).unwrap();
        assert!(
            all.info
                .warnings
                .iter()
                .any(|w| w.contains("evenly spaced")),
            "{:?}",
            all.info.warnings
        );
        for (value, name) in [(500.0, "V(out) [R1=500]"), (2e3, "V(out) [R1=2k]")] {
            let tau = value * c;
            let got = at_time(&all.table, name, tau);
            // Linear interpolation of a smooth curve on a few thousand points adds ~1e-4.
            assert_close(got, 1.0 - (-1.0f64).exp(), 5e-3, 0.0, name);
        }
        assert_eq!(all.table.signals.len(), 2 * table(&runs[0]).signals.len());
    }

    #[test]
    fn a_failed_value_is_named_in_the_warnings_and_all_failing_returns_the_error() {
        let runs =
            steps("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.step R2 list 1k 0\n.op\n");
        let all = combine_steps(&runs).unwrap();
        assert_eq!(all.table.signals.len(), table(&runs[0]).signals.len());
        assert!(
            all.info.warnings.iter().any(|w| w.contains("R2 = 0")),
            "{:?}",
            all.info.warnings
        );
        let only_bad =
            steps("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.step R2 list 0\n.op\n");
        assert!(combine_steps(&only_bad).is_err());
        assert!(combine_steps(&[]).is_err());
    }
}

#[test]
fn a_two_source_dc_sweep_is_a_family_of_curves_one_per_outer_value() {
    // V(out) = (V1 + V2) / 2 through two equal resistors.
    let runs = steps("t\nV1 a 0 0\nV2 b 0 0\nR1 a out 1k\nR2 b out 1k\n.dc V1 0 4 2 V2 1 3 1\n");
    assert_eq!(runs.len(), 3);
    for run in &runs {
        let t = table(run);
        let v = col(t, "V(out)");
        assert_eq!(v.len(), 3);
        for (xi, vi) in t.axis.iter().zip(&v) {
            assert_close(*vi, (xi + run.value) / 2.0, 1e-9, 1e-12, "V(out)");
        }
    }
}
