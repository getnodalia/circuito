// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A negative capacitance, which vendor macromodels use to shape their phase (ADI's and TI's
//! op-amp models among them). SPICE accepts it.

mod common;
use common::*;

/// `1 / (1 + j w R C)` for R = 1 kOhm, C = -1 nF at 100 kHz: the phase leads instead of lagging.
#[test]
fn a_negative_capacitor_leads_in_ac() {
    let r = run_tight("n\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 -1n\n.ac lin 1 100k 100k\n");
    let z = r.table.signal("V(out)").unwrap().at(0).unwrap();
    let x = -2.0 * std::f64::consts::PI * 1e5 * 1e3 * 1e-9;
    assert_close(z.re, 1.0 / (1.0 + x * x), 1e-9, 0.0, "re");
    assert_close(z.im, -x / (1.0 + x * x), 1e-9, 0.0, "im");
}

/// A negative capacitor across a larger positive one subtracts from it, so the circuit stays
/// stable: the step response is that of their sum.
#[test]
fn a_negative_capacitor_takes_away_from_the_one_beside_it() {
    let r = run_tight(
        "n\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 3n\nC2 out 0 -1n\n\
         .tran 0.1u 4u 0 10n\n",
    );
    let t = r.table.axis.clone();
    let v = col(&r.table, "V(out)");
    let (last_t, last_v) = (*t.last().unwrap(), *v.last().unwrap());
    let want = 1.0 - (-(last_t - 1e-9) / (1e3 * 2e-9)).exp();
    assert_close(last_v, want, 1e-4, 0.0, "after two time constants");
}
