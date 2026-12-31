// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The substrate junction capacitance of the bipolar transistor (`CJS`, `VJS`, `MJS`, `SUBS`),
//! as SPICE has it: no forward-bias coefficient, so the capacitance continues in a straight line
//! above zero bias, and `gmin` across the junction. Voltages not derived in a comment were read
//! from ngspice 42.

mod common;
use common::*;

const W: f64 = 2.0 * std::f64::consts::PI * 1e6;

/// The capacitance seen from the substrate node `s` with the other terminals held.
fn seen(card: &str, q: &str, vs: f64, vc: f64, vb: f64) -> f64 {
    let r = run_tight(&format!(
        "n\nVs s 0 DC {vs} AC 1\nVc c 0 {vc}\nVb b 0 {vb}\n{q}\n.model QM {card}\n\
         .ac lin 1 1meg 1meg\n"
    ));
    let i = r.table.signal("I(Vs)").unwrap().at(0).unwrap();
    -i.im / W
}

/// `cjs (1 - v/vjs)^-mjs` below zero and `cjs (1 + mjs v/vjs)` above it.
fn junction(v: f64) -> f64 {
    let (cj, vj, mj) = (2e-12, 0.7_f64, 0.4_f64);
    if v < 0.0 {
        cj * (1.0 - v / vj).powf(-mj)
    } else {
        cj * (1.0 + mj * v / vj)
    }
}

/// An NPN's substrate junction is to the collector and a PNP's to the base, unless `SUBS` says
/// otherwise; the polarity follows the transistor type and the side.
#[test]
fn the_substrate_junction_is_on_the_side_and_polarity_of_the_type() {
    let q = "Q1 c b 0 s QM";
    // (model, vs, vc, vb, junction voltage)
    for (model, vs, vc, vb, v) in [
        ("NPN", -5.0, 0.0, 0.0, -5.0),
        ("NPN", 0.3, 0.0, 0.0, 0.3),
        ("NPN", 0.0, 3.0, 1.0, -3.0),
        ("PNP", 5.0, 0.0, 0.0, 5.0),
        ("PNP", -5.0, 0.0, 0.0, -5.0),
        ("NPN SUBS=-1", 0.0, 3.0, 1.0, 1.0),
        ("PNP SUBS=1", 0.0, -3.0, -1.0, -3.0),
    ] {
        let (kind, subs) = model.split_once(' ').unwrap_or((model, ""));
        let card = format!("{kind}(CJS=2p VJS=0.7 MJS=0.4 {subs})");
        let got = seen(&card, q, vs, vc, vb);
        assert_close(got, junction(v), 1e-6, 0.0, &format!("{model} v={v}"));
    }
}

/// The area multiplies it, `CCS`, `PS` and `MS` are the older names, and without a substrate
/// node it goes to ground.
#[test]
fn area_older_names_and_a_grounded_substrate() {
    let got = seen(
        "NPN(CCS=2p PS=0.7 MS=0.4)",
        "Q1 c b 0 s QM 3",
        -5.0,
        0.0,
        0.0,
    );
    assert_close(got, 3.0 * junction(-5.0), 1e-6, 0.0, "area 3");
    let r = run_tight(
        "n\nVc c 0 DC 5 AC 1\nVb b 0 0\nQ1 c b 0 QM\n.model QM NPN(CJS=2p VJS=0.7 MJS=0.4)\n\
         .ac lin 1 1meg 1meg\n",
    );
    let i = r.table.signal("I(Vc)").unwrap().at(0).unwrap();
    // The substrate is at ground, 5 V below the collector.
    assert_close(-i.im / W, junction(-5.0), 1e-6, 0.0, "to ground");
}

/// The substrate node charged through 10 kOhm, from reverse into forward bias and back.
#[test]
fn a_substrate_transient_matches_ngspice() {
    let r = run_tight(
        "n\nV1 in 0 PULSE(-2 2 10n 1n 1n 100n 300n)\nR1 in s 10k\nVC c 0 5\nQ1 c 0 0 s QM\n\
         .model QM NPN(CJS=20p VJS=0.7 MJS=0.4)\n.tran 1n 200n 0 0.1n\n",
    );
    let t = &r.table.axis;
    let v = col(&r.table, "V(s)");
    let at = |when: f64| {
        let i = t.partition_point(|&x| x < when);
        v[i - 1] + (v[i] - v[i - 1]) * (when - t[i - 1]) / (t[i] - t[i - 1])
    };
    for (when, want) in [
        (30e-9, -1.120_714),
        (100e-9, 0.619_770),
        (200e-9, -1.016_723),
    ] {
        assert_close(at(when), want, 0.0, 2e-3, &format!("V(s) at {when:e}"));
    }
}

/// A substrate node with nothing else on it has the `gmin` of the junction to sit on, as in
/// SPICE, whether or not the model has a capacitance.
#[test]
fn a_substrate_node_alone_follows_the_collector() {
    for card in ["NPN", "NPN(CJS=2p)"] {
        let r = run_tight(&format!(
            "n\nVc c 0 5\nIb 0 b 10u\nQ1 c b 0 s QM\n.model QM {card}\n.op\n"
        ));
        assert_close(op(&r.table, "V(s)"), 5.0, 1e-6, 0.0, card);
    }
}
