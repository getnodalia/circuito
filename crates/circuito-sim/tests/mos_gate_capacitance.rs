// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The gate capacitances of the MOS channel (J. E. Meyer, "MOS models and circuit simulation",
//! RCA Review 32, 1971), present when the card gives the oxide thickness `TOX` (always at level 3,
//! where it has a default). The smooth passage through the threshold is the SPICE3 one. Numbers
//! not derived in a comment were read from ngspice 42 on the same circuits.

mod common;
use common::*;

const TOX: f64 = 20e-9;
/// The oxide capacitance per square metre.
const COX: f64 = 3.9 * 8.854_214_871e-12 / TOX;
const AREA: f64 = 100e-6 * 10e-6;

/// The capacitance seen from one terminal (`g` or `d`) with the others at AC ground, over `full`.
fn seen(model: &str, inst: &str, bias: [f64; 4], port: char, full: f64) -> f64 {
    let mut net = String::from("n\n");
    for (node, volts) in ['g', 'd', 's', 'b'].into_iter().zip(bias) {
        let ac = if node == port { " AC 1" } else { "" };
        net.push_str(&format!("V{node} {node} 0 DC {volts}{ac}\n"));
    }
    net.push_str(&format!(
        "M1 d g s b MX {inst}\n.model MX {model}\n.ac lin 1 1meg 1meg\n"
    ));
    let r = run_tight(&net);
    let i = r
        .table
        .signal(&format!("I(V{port})"))
        .unwrap()
        .at(0)
        .unwrap();
    -i.im / (2.0 * std::f64::consts::PI * 1e6) / full
}

/// Every region of the channel, against the formulas of the model: the whole oxide to the bulk
/// below threshold, two thirds of it to the source in saturation, shared with the drain as `vds`
/// falls to zero.
#[test]
fn the_gate_capacitance_follows_the_region_of_the_channel() {
    let card = "NMOS(LEVEL=1 VTO=1 KP=50u PHI=0.6 TOX=20n)";
    let full = COX * AREA;
    // (vg, vd, capacitance of the gate over the oxide's)
    for (vg, vd, want) in [
        // Accumulation.
        (-3.0, 0.0, 1.0),
        // Depletion: to the bulk only, falling as -(vgs - vt) / phi.
        (0.45, 0.0, 0.55 / 0.6),
        // Near threshold, saturated: the bulk part and the growing source part.
        (0.75, 0.1, 0.25 / 0.6 + 2.0 / 3.0 * (1.0 - 0.5 / 0.6)),
        // On, at vds = 0: all of it, shared between source and drain.
        (3.0, 0.0, 1.0),
        // Triode, vdsat = 2, vds = 1.
        (
            3.0,
            1.0,
            2.0 / 3.0 * ((1.0 - 1.0 / 9.0) + (1.0 - 4.0 / 9.0)),
        ),
        // Saturation.
        (3.0, 5.0, 2.0 / 3.0),
        // Source and drain exchanged: vgs = 4 seen from the drain.
        (
            3.0,
            -1.0,
            2.0 / 3.0 * ((1.0 - 9.0 / 25.0) + (1.0 - 4.0 / 25.0)),
        ),
    ] {
        let got = seen(card, "W=100u L=10u", [vg, vd, 0.0, 0.0], 'g', full);
        assert_close(got, want, 1e-6, 0.0, &format!("Cg at vg={vg} vd={vd}"));
    }
    let cgd = seen(card, "W=100u L=10u", [3.0, 1.0, 0.0, 0.0], 'd', full);
    assert_close(
        cgd,
        2.0 / 3.0 * (1.0 - 4.0 / 9.0),
        1e-6,
        0.0,
        "Cgd in triode",
    );
}

#[test]
fn a_p_channel_transistor_mirrors_the_capacitances() {
    let full = COX * AREA;
    let card = "PMOS(VTO=-1 KP=50u PHI=0.6 TOX=20n)";
    let got = seen(card, "W=100u L=10u", [-3.0, -1.0, 0.0, 0.0], 'g', full);
    let want = 2.0 / 3.0 * ((1.0 - 1.0 / 9.0) + (1.0 - 4.0 / 9.0));
    assert_close(got, want, 1e-6, 0.0, "Cg");
}

/// Body effect, lateral diffusion, `M` and the level 3 threshold and saturation voltage all move
/// the capacitances.
#[test]
fn body_bias_and_level_3_match_ngspice() {
    let l1 = "NMOS(LEVEL=1 VTO=1 KP=50u PHI=0.6 GAMMA=0.5 TOX=20n LD=0.5u)";
    let l3 = "NMOS(LEVEL=3 VTO=1 KP=50u PHI=0.6 GAMMA=0.5 THETA=0.1 ETA=0.5 TOX=20n)";
    let inst1 = "W=100u L=10u M=2";
    let full1 = COX * 100e-6 * 9e-6 * 2.0;
    let full3 = COX * AREA;
    for (card, inst, full, vg, vd, want_g, want_d) in [
        (l1, inst1, full1, 1.4, 2.0, 0.656_151, 0.0),
        (l1, inst1, full1, 3.0, 0.5, 0.988_241, 0.431_515),
        (l1, inst1, full1, 3.0, -0.5, 0.994_306, 0.540_721),
        (l3, "W=100u L=10u", full3, 1.0, 0.5, 0.698_016, 0.0),
        (l3, "W=100u L=10u", full3, 1.4, 2.0, 0.656_414, 0.0),
        (l3, "W=100u L=10u", full3, 3.0, 0.5, 0.985_944, 0.424_522),
    ] {
        for (port, want) in [('g', want_g), ('d', want_d)] {
            let got = seen(card, inst, [vg, vd, 0.0, -2.0], port, full);
            assert_close(got, want, 0.0, 2e-6, &format!("C{port} {card} {vg} {vd}"));
        }
    }
}

/// Level 3 without `TOX` uses 100 nm; level 1 without it has no channel capacitance.
#[test]
fn the_oxide_thickness_decides_whether_there_is_a_gate_capacitance() {
    let full = 3.9 * 8.854_214_871e-12 / 1e-7 * AREA;
    let bias = [3.0, 0.5, 0.0, -2.0];
    let l3 = seen(
        "NMOS(LEVEL=3 VTO=1 PHI=0.6)",
        "W=100u L=10u",
        bias,
        'g',
        full,
    );
    assert_close(l3, 0.993_197, 0.0, 2e-6, "level 3 default TOX");
    let l1 = seen("NMOS(VTO=1 PHI=0.6)", "W=100u L=10u", bias, 'g', full);
    assert_close(l1, 0.0, 0.0, 1e-12, "level 1 without TOX");
}

/// The gate of an inverter charged through 10 kOhm, with the Miller capacitance of the channel as
/// the drain swings. Voltages from ngspice 42.
#[test]
fn a_switching_inverter_matches_ngspice() {
    let r = run_tight(
        "n\nV1 in 0 PULSE(0 5 10n 1n 1n 100n 300n)\nR1 in g 10k\nVDD vdd 0 5\nRD vdd d 1k\n\
         M1 d g 0 0 MN W=200u L=5u\n.model MN NMOS(VTO=1 KP=50u PHI=0.6 TOX=20n CGDO=3e-10 CGSO=3e-10)\n\
         .tran 0.5n 200n 0 0.05n\n",
    );
    let t = &r.table.axis;
    let at = |signal: &str, when: f64| {
        let v = col(&r.table, signal);
        let i = t.partition_point(|&x| x < when);
        let (t0, t1, v0, v1) = (t[i - 1], t[i], v[i - 1], v[i]);
        v0 + (v1 - v0) * (when - t0) / (t1 - t0)
    };
    for (signal, when, want) in [
        ("V(g)", 20e-9, 2.459_447),
        ("V(d)", 20e-9, 2.911_294),
        ("V(g)", 30e-9, 3.450_245),
        ("V(d)", 30e-9, 1.046_907),
        ("V(g)", 50e-9, 4.402_309),
        ("V(d)", 50e-9, 0.709_000),
        ("V(g)", 130e-9, 1.817_335),
        ("V(d)", 130e-9, 4.310_788),
    ] {
        assert_close(
            at(signal, when),
            want,
            0.0,
            5e-3,
            &format!("{signal} at {when:e}"),
        );
    }
}

/// A current into the gate of an accumulated device raises it at `I / Cox`.
#[test]
fn a_current_charges_the_gate_at_i_over_c() {
    let c = COX * AREA;
    let r = run_tight(
        "n\nI1 0 g 1u\nR1 g 0 1e12\nM1 0 g 0 0 MN W=100u L=10u\n\
         .model MN NMOS(VTO=10 PHI=0.6 TOX=20n)\n.ic v(g)=-5\n.tran 1n 1u 0 5n uic\n",
    );
    let t = *r.table.axis.last().unwrap();
    let v = *col(&r.table, "V(g)").last().unwrap();
    assert_close(v, -5.0 + 1e-6 * t / c, 1e-3, 0.0, "V(g) after 1 us");
}
