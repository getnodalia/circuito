// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! SPICE2's temperature law of junction potentials and capacitances, and what it moves in the
//! MOSFET (`PHI` and `VTO`). The numbers at -40 and 125 degrees were read from ngspice 42; at
//! 27 degrees, the nominal temperature, nothing moves.

mod common;
use common::*;

fn at(text: &str, temp: f64) -> circuito_sim::AnalysisResult {
    run_with(text, &circuito_sim::Options { temp, ..tight() }).unwrap()
}

#[test]
fn mosfet_currents_follow_the_threshold_and_surface_potential() {
    let nmos = "n\nVD d 0 3\nVG g 0 2\nVB b 0 -1\nM1 d g 0 b MN W=10u L=1u\n\
                .model MN NMOS(VTO=0.8 KP=100u PHI=0.65 GAMMA=0.5)\n.op\n";
    let pmos = "n\nVD d 0 -3\nVG g 0 -2\nVB b 0 1\nM1 d g 0 b MP W=10u L=1u\n\
                .model MP PMOS(VTO=-0.8 KP=40u PHI=0.65 GAMMA=0.5)\n.op\n";
    let level3 = "n\nVD d 0 3\nVG g 0 2\nVB b 0 -1\nM1 d g 0 b MN W=10u L=1u\n\
                  .model MN NMOS(LEVEL=3 VTO=0.8 KP=100u PHI=0.65 GAMMA=0.5 ETA=0.2 THETA=0.1)\n.op\n";
    for (name, net, want) in [
        ("nmos", nmos, [-5.597_768e-4, -4.616_176e-4, -3.913_767e-4]),
        ("pmos", pmos, [2.155_708e-4, 1.846_470e-4, 1.649_567e-4]),
        (
            "level 3",
            level3,
            [-2.853_310e-3, -2.080_017e-3, -1.492_311e-3],
        ),
    ] {
        for (temp, want) in [-40.0, 27.0, 125.0].into_iter().zip(want) {
            let got = op(&at(net, temp).table, "I(VD)");
            assert_close(got, want, 2e-5, 0.0, &format!("{name} at {temp}"));
        }
    }
}

/// The capacitance seen from the source `VA`, in pF.
fn capacitance(body: &str, temp: f64) -> f64 {
    let r = at(&format!("n\n{body}\n.ac lin 1 1meg 1meg\n"), temp);
    let i = r.table.signal("I(VA)").unwrap().at(0).unwrap();
    -i.im / (2.0 * std::f64::consts::PI * 1e6) * 1e12
}

#[test]
fn junction_capacitances_follow_the_temperature() {
    let cases = [
        (
            "diode, reverse",
            "VA a 0 DC -3 AC 1\nD1 a 0 DM\n.model DM D(CJO=2p VJ=0.7 M=0.4)",
            [0.994_033, 1.027_516, 1.038_823],
        ),
        (
            "diode, forward",
            "VA a 0 DC 0.3 AC 1\nD1 a 0 DM\n.model DM D(CJO=2p VJ=0.7 M=0.4 IS=1e-30)",
            [2.200_786, 2.501_758, 3.192_031],
        ),
        (
            "base-emitter",
            "VA a 0 DC -3 AC 1\nQ1 0 a 0 QM\n.model QM NPN(CJE=2p VJE=0.7 MJE=0.4 IS=1e-30)",
            [0.994_033, 1.027_516, 1.038_823],
        ),
        (
            "base-collector",
            "VA a 0 DC -3 AC 1\nQ1 a 0 0 QM\n.model QM NPN(CJC=2p VJC=0.6 MJC=0.3 IS=1e-30)",
            [7.036_240, 9.110_469, 15.277_644],
        ),
        (
            "substrate",
            "VA a 0 DC -3 AC 1\nQ1 0 0 0 a QM\n.model QM NPN(CJS=2p VJS=0.7 MJS=0.4 IS=1e-30)",
            [0.994_033, 1.027_516, 1.038_823],
        ),
        (
            "MOS CBD",
            "VA a 0 DC 3 AC 1\nM1 a 0 0 0 MN\n.model MN NMOS(VTO=5 CBD=2p PB=0.8 MJ=0.5 IS=1e-30)",
            [0.887_399, 0.917_663, 0.938_852],
        ),
        (
            "MOS CJSW",
            "VA a 0 DC 3 AC 1\nM1 a 0 0 0 MN W=10u L=1u PD=100u\n\
             .model MN NMOS(VTO=5 CJSW=1n PB=0.8 MJSW=0.33 IS=1e-30)",
            [0.058_532, 0.059_799, 0.060_793],
        ),
        (
            "MOS CJ",
            "VA a 0 DC 3 AC 1\nM1 a 0 0 0 MN W=10u L=1u AD=1e-9\n\
             .model MN NMOS(VTO=5 CJ=1m PB=0.8 MJ=0.5 IS=1e-30)",
            [0.443_699, 0.458_831, 0.469_426],
        ),
    ];
    for (name, body, want) in cases {
        for (temp, want) in [-40.0, 27.0, 125.0].into_iter().zip(want) {
            let got = capacitance(body, temp);
            assert_close(got, want, 2e-5, 1e-6, &format!("{name} at {temp}"));
        }
    }
}

/// A low Schottky potential crosses zero when hot; the 27 degree value is kept, and said.
#[test]
fn a_potential_the_law_takes_below_zero_is_kept_and_said() {
    let body = "VA a 0 DC -3 AC 1\nD1 a 0 DM\n.model DM D(CJO=2p VJ=0.3 M=0.4)";
    let hot = at(&format!("n\n{body}\n.ac lin 1 1meg 1meg\n"), 150.0);
    assert!(
        hot.info.warnings.iter().any(|w| w.contains("VJ")),
        "{:?}",
        hot.info.warnings
    );
    assert_close(
        capacitance(body, 150.0),
        capacitance(body, 27.0),
        1e-9,
        0.0,
        "kept",
    );
}
