// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! MOSFET level 3 (without the short-channel parameters) and the instance geometry that vendor
//! models use: `M`, `LD`, `AD`/`PD`, `RSH`/`NRD`/`NRS`. Unless a closed form is written out, the
//! expected numbers are those ngspice 42 gives for the same circuit.

mod common;
use common::*;

/// The drain current of the device fed by the voltage source `source`.
fn drain(table: &circuito_sim::Table, source: &str) -> f64 {
    -op(table, source)
}

#[test]
fn level_3_mobility_degradation_follows_its_closed_form() {
    let text = |vd: f64| {
        format!(
            "l3\nVd d 0 {vd}\nVg g 0 3\nVb b 0 -1\nM1 d g 0 b N W=100u L=10u M=7\n\
             .model N NMOS LEVEL=3 KP=50u VTO=0.8 THETA=0.18 LD=70n\n.op\n"
        )
    };
    let beta = 7.0 * 50e-6 * 100.0 / (10.0 - 0.14);
    let (vov, mobility) = (2.2_f64, 1.0 / (1.0 + 0.18 * 2.2));
    // Saturation.
    let r = run_tight(&text(5.0));
    let want = beta * mobility * vov * vov / 2.0;
    assert_close(drain(&r.table, "I(Vd)"), want, 1e-9, 1e-11, "saturation");
    // Triode.
    let r = run_tight(&text(0.3));
    let want = beta * mobility * (vov - 0.15) * 0.3;
    assert_close(drain(&r.table, "I(Vd)"), want, 1e-9, 1e-11, "triode");
}

#[test]
fn level_3_body_effect_and_static_feedback_match_ngspice() {
    for (vd, want) in [(5.0, 6.880317e-4), (0.3, 2.034857e-4)] {
        let r = run_tight(&format!(
            "l3\nVd d 0 {vd}\nVg g 0 3\nVb b 0 -1\nM2 d g 0 b N W=100u L=10u\n\
             .model N NMOS LEVEL=3 KP=50u VTO=0.8 THETA=0.18 ETA=0.5 TOX=20n GAMMA=0.4 PHI=0.65\n.op\n"
        ));
        assert_close(drain(&r.table, "I(Vd)"), want, 1e-6, 1e-10, "M2");
    }
}

#[test]
fn level_3_kp_from_the_oxide_reverse_operation_and_pmos_match_ngspice() {
    let r = run_tight(
        "l3\nVd d 0 0.3\nVg g 0 3\nVb b 0 -1\nVd6 d6 0 0.3\nVs s 0 4\nVp p 0 -5\nVq q 0 -3\n\
         M5 d g 0 b N W=50u L=2u\nM6 d6 g s b N W=50u L=2u\nM7 p q 0 0 P W=100u L=10u M=3\n\
         .model N NMOS LEVEL=3 VTO=0.8 ETA=2 TOX=20n LD=0.2u U0=550 THETA=0.1\n\
         .model P PMOS LEVEL=3 KP=20u VTO=-0.9 THETA=0.22 GAMMA=0.3\n.op\n",
    );
    assert_close(drain(&r.table, "I(Vd)"), 1.537677e-3, 1e-6, 1e-10, "M5");
    assert_close(drain(&r.table, "I(Vd6)"), -8.81678e-3, 1e-6, 1e-10, "M6");
    assert_close(drain(&r.table, "I(Vp)"), -8.250406e-4, 1e-6, 1e-10, "M7");
}

#[test]
fn drain_and_source_squares_give_series_resistance_like_ngspice() {
    // LD shortens the channel; NRD and NRS are one square each when the card does not say.
    for (vd, one, more) in [
        (5.0, 1.397317e-3, 1.362155e-3),
        (0.3, 3.219851e-4, 3.116625e-4),
    ] {
        let r = run_tight(&format!(
            "rsh\nVd d 0 {vd}\nVe e 0 {vd}\nVg g 0 3\nVb b 0 -1\nM3 d g 0 b N W=100u L=10u\n\
             M4 e g 0 b N W=100u L=10u NRD=2 NRS=3\n\
             .model N NMOS LEVEL=1 KP=50u VTO=0.8 LD=300n LAMBDA=0.02 RSH=10\n.op\n"
        ));
        assert_close(drain(&r.table, "I(Vd)"), one, 1e-6, 1e-10, "M3");
        assert_close(drain(&r.table, "I(Ve)"), more, 1e-6, 1e-10, "M4");
    }
}

#[test]
fn junction_and_overlap_capacitances_match_ngspice() {
    let r = run_tight(
        "caps\nVd d 0 dc 5 ac 1\nM1 d 0 0 0 N W=100u L=10u AD=2e-9 PD=300u M=4\n\
         .model N NMOS LEVEL=1 VTO=1 CJ=3e-4 CJSW=2e-10 PB=0.65 MJ=0.45 MJSW=0.3\n\
         Vd2 e 0 dc 2 ac 1\nM2 e 0 0 0 N2 W=100u L=10u\n\
         .model N2 NMOS LEVEL=3 VTO=1 CBD=5p\n\
         Vg h 0 dc 0 ac 1\nM3 0 h 0 0 N3 W=100u L=10u M=2\n\
         .model N3 NMOS LEVEL=1 VTO=1 CGSO=3e-10 CGDO=4e-10 CGBO=2e-9 LD=0.5u\n\
         .ac lin 1 1meg 1meg\n",
    );
    for (name, want) in [
        ("I(Vd)", -6.48699e-6),
        ("I(Vd2)", -1.67925e-5),
        ("I(Vg)", -1.10584e-6),
    ] {
        let got = r.table.signal(name).unwrap().at(0).unwrap().im;
        assert_close(got, want, 1e-5, 1e-12, name);
    }
}

#[test]
fn level_3_short_channel_parameters_are_refused_rather_than_ignored() {
    for p in ["NSUB=1e16", "XJ=0.5u", "VMAX=1e5", "NFS=1e11", "DELTA=1"] {
        let text = format!("l3\nVd d 0 1\nM1 d d 0 0 N\n.model N NMOS LEVEL=3 VTO=1 {p}\n.op\n");
        let why = match circuito_spice::parse(&text) {
            Err(e) => e.to_string(),
            Ok(_) => run_with(&text, &tight()).expect_err(p).to_string(),
        };
        let key = p.split('=').next().unwrap();
        assert!(why.contains(key), "{p}: {why}");
    }
    // Level 2 and BSIM are still refused.
    let e = circuito_spice::parse("x\nM1 d d 0 0 N\n.model N NMOS LEVEL=2\n.op\n").unwrap_err();
    assert!(e.to_string().contains("LEVEL"), "{e}");
}
