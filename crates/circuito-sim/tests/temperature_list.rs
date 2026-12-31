// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.temp` with several temperatures runs every analysis at each of them, as PSpice and LTspice
//! do. ADI's TransImpedanceAmp example (in ngspice's own tree) has `.TEMP 0 25 50 75 100`.

mod common;
use common::*;

use circuito_sim::{simulate, simulate_steps, Control, Options};

const DIODE: &str = "d\nI1 0 a DC 1m\nD1 a 0 DM\n.model DM D(IS=1e-14)\n.op\n";

#[test]
fn several_temperatures_are_a_step_over_the_temperature() {
    let n = parse(&format!("{DIODE}.temp 0 27 100\n"));
    let a = n.analyses.first().cloned().expect("an analysis card");
    let runs = simulate_steps(&n, &a, &Control::new()).expect("a sweep to run");
    assert_eq!(
        runs.iter().map(|r| r.value).collect::<Vec<_>>(),
        [0.0, 27.0, 100.0]
    );
    for run in &runs {
        assert_eq!(run.target, "TEMP");
        // Each run is the circuit at that one temperature.
        let one = parse(&format!("{DIODE}.temp {}\n", run.value));
        let options = Options::from_netlist(&one).unwrap();
        let alone = simulate(&one, &a, &options, &Control::new()).unwrap();
        let swept = &run.result.as_ref().unwrap().table;
        assert_close(
            op(swept, "V(a)"),
            op(&alone.table, "V(a)"),
            1e-6,
            0.0,
            "V(a)",
        );
    }
}

#[test]
fn one_temperature_is_not_a_step() {
    assert!(parse(&format!("{DIODE}.temp 85\n")).step.is_none());
}

#[test]
fn a_temperature_list_next_to_a_step_is_refused_and_says_why() {
    for text in [
        format!("{DIODE}.temp 0 100\n.step I1 1m 2m 1m\n"),
        format!("{DIODE}.step I1 1m 2m 1m\n.temp 0 100\n"),
    ] {
        let e = circuito_spice::parse(&text)
            .expect_err("two sweeps")
            .to_string();
        assert!(e.contains(".temp") && e.contains(".step"), "{e}");
    }
}
