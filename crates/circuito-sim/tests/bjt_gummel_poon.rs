// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The Gummel-Poon terms of the bipolar transistor: high injection, leakage, temperature, base
//! resistance that falls with current, transit time that depends on bias and the split of the
//! base-collector capacitance. Unless a closed form is written out, the expected numbers are those
//! ngspice 42 gives for the same circuit.

mod common;
use circuito_sim::Options;
use common::*;

const CARD: &str = ".model qn npn (IS=5.07f BF=100 NF=1 VAF=161 IKF=30m ISE=3.9p NE=2 BR=4 NR=1 \
                    VAR=16 IKR=45m ISC=1p NC=1.8 XTB=1.5 XTI=3 EG=1.11)";

#[test]
fn high_injection_leakage_and_temperature_match_ngspice() {
    // (temperature, Vbe, Ic, Ib) at Vce = 5 V. ngspice 42 keeps the 2014 values of the physical
    // constants, which moves exp(Vbe/Vt) by up to 1.3e-5 here, hence the tolerances.
    for (temp, vb, ic, ib) in [
        (27, 0.45, 1.823_722e-7, 2.520_751e-8),
        (27, 0.75, 1.337_436e-2, 2.064_036e-4),
        (27, 0.95, 1.111_783, 4.536_161e-1),
        (100, 0.45, 5.150_351e-5, 6.555_548e-7),
        (100, 0.75, 1.154_818e-1, 4.223_046e-3),
        (100, 0.95, 2.844_526, 2.107_971),
        (-40, 0.45, 5.588_819e-11, 5.988_074e-10),
        (-40, 0.75, 1.661_716e-4, 3.536_969e-6),
        (-40, 0.95, 3.028_291e-1, 5.260_260e-2),
    ] {
        let opts = Options {
            temp: f64::from(temp),
            ..tight()
        };
        let r = run_with(
            &format!("gp\nVc c 0 5\nVb b 0 {vb}\nQ1 c b 0 qn\n{CARD}\n.op\n"),
            &opts,
        )
        .unwrap();
        let what = format!("{temp} C, Vbe {vb}");
        assert_close(-op(&r.table, "I(Vc)"), ic, 3e-5, 1e-13, &what);
        assert_close(-op(&r.table, "I(Vb)"), ib, 3e-5, 1e-13, &what);
    }
    // Saturated: both junctions forward, so both knee currents and both leakages act.
    let r = run_tight(&format!(
        "gp\nVc c 0 0.05\nVb b 0 0.85\nQ1 c b 0 qn\n{CARD}\n.op\n"
    ));
    assert_close(
        -op(&r.table, "I(Vc)"),
        8.490_144e-2,
        3e-5,
        1e-11,
        "saturated Ic",
    );
    assert_close(
        -op(&r.table, "I(Vb)"),
        4.389_967e-2,
        3e-5,
        1e-11,
        "saturated Ib",
    );
}

#[test]
fn base_resistance_falls_with_current_like_ngspice() {
    let r = run_tight(
        "rbm\n.model a npn (IS=1f BF=100 RB=500 RBM=50 IKF=10m)\n\
         .model b npn (IS=1f BF=100 RB=500 RBM=50 IRB=100u)\n\
         Vb in 0 0.85\nQ1 c1 in 0 a\nVc1 c1 0 3\nVb2 in2 0 0.85\nQ2 c2 in2 0 b\nVc2 c2 0 3\n.op\n",
    );
    for (source, want) in [
        ("I(Vc1)", 1.028_853e-2),
        ("I(Vb)", 2.087_392e-4),
        ("I(Vc2)", 2.419_767e-2),
        ("I(Vb2)", 2.419_767e-4),
    ] {
        assert_close(-op(&r.table, source), want, 3e-5, 1e-11, source);
    }
}

#[test]
fn transit_time_and_split_collector_capacitance_match_ngspice() {
    let r = run_tight(
        "tf\n.model a npn (IS=1f BF=100 TF=1n XTF=5 ITF=20m VTF=3 IKF=50m CJE=10p CJC=5p \
         XCJC=0.4 RB=200)\nVb in 0 DC 0.8 AC 1\nR1 in b 1k\nQ1 c b 0 a\nVcc cc 0 3\n\
         Rc cc c 50\n.ac lin 1 100meg 100meg\n",
    );
    for (node, re, im) in [
        ("V(c)", 1.363_122e-2, 4.869_468e-2),
        ("V(b)", 1.493_502e-1, -3.259_183e-2),
    ] {
        let s = r.table.signal(node).unwrap();
        let z = s.at(0).unwrap();
        assert_close(z.re, re, 3e-5, 1e-9, node);
        assert_close(z.im, im, 3e-5, 1e-9, node);
    }
}

#[test]
fn the_older_and_pspice_names_of_the_knee_currents_are_read() {
    let ic = |card: &str| {
        let r = run_tight(&format!(
            "alias\nVc c 0 5\nVb b 0 0.8\nQ1 c b 0 q\n.model q npn {card}\n.op\n"
        ));
        -op(&r.table, "I(Vc)")
    };
    let full = ic("(IS=1f IKF=10m NKF=0.7)");
    assert_close(ic("(IS=1f IK=10m NK=0.7)"), full, 1e-12, 0.0, "aliases");
    assert!(full < ic("(IS=1f)"), "the knee lowers the current");
}
