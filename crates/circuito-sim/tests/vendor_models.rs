// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The cards vendors write in their PSpice models, against ngspice 42 (`ngbehavior=psa`) and the
//! formulas of the PSpice reference.

mod common;
use common::*;

/// The PSpice `VSWITCH` moves smoothly from one resistance to the other between `VOFF` and
/// `VON`. With `Ron` 10, `Roff` 1 meg, `Von` 1 and `Voff` 0 the switch is 60.4296 ohm at 0.75 V,
/// sqrt(Ron Roff) at 0.5 V and `Ron` above `Von`; ngspice gives the same voltages.
#[test]
fn vswitch_moves_smoothly_between_its_resistances() {
    for (vc, want) in [
        (-1.0, 1e6 / 1.001e6),
        (0.5, 0.759746926647958),
        (0.75, 0.05698599586431996),
        (2.0, 10.0 / 1010.0),
    ] {
        let r = run_tight(&format!(
            "vswitch\nV1 a 0 1\nVc c 0 DC {vc}\nR1 a b 1k\nS1 b 0 c 0 M\n\
             .model M VSWITCH(Ron=10 Roff=1meg Von=1 Voff=0)\n.op\n"
        ));
        assert_close(op(&r.table, "V(b)"), want, 1e-9, 1e-12, "V(b)");
    }
}

/// The same switch opening above its control voltage (`Von` below `Voff`).
#[test]
fn vswitch_may_close_below_its_control_voltage() {
    for (vc, want) in [(-1.0, 10.0 / 1010.0), (2.0, 1e6 / 1.001e6)] {
        let r = run_tight(&format!(
            "vswitch\nV1 a 0 1\nVc c 0 DC {vc}\nR1 a b 1k\nS1 b 0 c 0 M\n\
             .model M VSWITCH(Ron=10 Roff=1meg Von=0 Voff=1)\n.op\n"
        ));
        assert_close(op(&r.table, "V(b)"), want, 1e-9, 1e-12, "V(b)");
    }
}

/// PSpice writes `TABLE {x} ((..)..)` and `VALUE {..}` with no `=`.
#[test]
fn table_and_value_need_no_equals_sign() {
    let r = run_tight(
        "pspice\nV1 a 0 DC 2\nG1 0 b TABLE {V(a)} ((0,0)(4,4m))\nR1 b 0 1k\n\
         E1 c 0 VALUE {V(a)*3}\nR2 c 0 1k\n.op\n",
    );
    assert_close(op(&r.table, "V(b)"), 2.0, 1e-9, 1e-12, "V(b)");
    assert_close(op(&r.table, "V(c)"), 6.0, 1e-9, 1e-12, "V(c)");
}

/// Half way, the switch is a resistor of `sqrt(Ron Roff)` ohm, noise included.
#[test]
fn vswitch_makes_the_noise_of_its_resistance() {
    let noise = |part: &str| {
        let r = run_tight(&format!(
            "noise\nV1 a 0 DC 1 AC 1\nVc c 0 DC 0.5\nR1 a b 1k\n{part}\n\
             .noise V(b) V1 lin 1 1k 1k\n"
        ));
        r.table
            .signals
            .iter()
            .map(|s| s.real(0).unwrap())
            .collect::<Vec<_>>()
    };
    let switch = noise("S1 b 0 c 0 M\n.model M VSWITCH(Ron=10 Roff=1meg Von=1 Voff=0)");
    let resistor = noise(&format!("R2 b 0 {}", (10.0f64 * 1e6).sqrt()));
    assert_eq!(switch.len(), resistor.len());
    for (got, want) in switch.iter().zip(&resistor) {
        assert_close(*got, *want, 1e-6, 0.0, "noise");
    }
}

/// PSpice resistor models: `R` multiplies the value, the card may come after its use, and at
/// 27 degrees the temperature coefficients change nothing. ngspice 42 gives the same voltages.
#[test]
fn resistor_models_scale_the_value_and_may_be_defined_later() {
    let r = run_tight(
        "res\nI1 0 a 1m\nR1 a 0 RM 1k\nI2 0 b 1m\nR2 b 0 REXP 210\nI3 0 c 1m\nR3 c 0 NONOISE 2k\n\
         .model RM RES(R=2)\n.model REXP RES TCE= 9\n.model NONOISE RES(T_ABS=-273.15)\n.op\n",
    );
    assert_close(op(&r.table, "V(a)"), 2.0, 1e-9, 1e-12, "R = 2 * 1k");
    assert_close(
        op(&r.table, "V(b)"),
        0.21,
        1e-9,
        1e-12,
        "210 ohm at 27 degrees",
    );
    assert_close(op(&r.table, "V(c)"), 2.0, 1e-9, 1e-12, "2k");
}

#[test]
fn resistor_temperature_coefficients_are_refused_away_from_27_degrees() {
    for card in [".temp 85", ".step temp 0 50 25"] {
        let err = circuito_spice::parse(&format!(
            "res\nI1 0 a 1m\nR1 a 0 RM 1k\n.model RM RES(TC1=0.004)\n{card}\n.op\n"
        ))
        .unwrap_err()
        .to_string();
        assert!(err.contains("temperature coefficient"), "{card}: {err}");
    }
}

/// PSpice boolean expressions: `IF(c, a, b)`, `|` and `&`.
#[test]
fn if_and_single_bar_operators_are_read() {
    let r = run_tight(
        "if\nV1 a 0 DC 2\nE1 b 0 VALUE {IF(V(a)>1, 5, -5)}\nR1 b 0 1k\n\
         E2 c 0 VALUE {IF((V(a)>3 | V(a)<1), 1, 0)}\nR2 c 0 1k\n\
         E3 d 0 VALUE {IF(V(a)>1 & V(a)<3, 7, 0)}\nR3 d 0 1k\n.op\n",
    );
    assert_close(op(&r.table, "V(b)"), 5.0, 1e-9, 1e-12, "IF");
    assert_close(op(&r.table, "V(c)"), 0.0, 1e-9, 1e-12, "|");
    assert_close(op(&r.table, "V(d)"), 7.0, 1e-9, 1e-12, "&");
}

/// `PWR`, `PWRS` and `LIMIT` in `.param`, as in behavioural expressions: `PWR` takes the
/// magnitude of its base.
#[test]
fn parameters_read_pwr_pwrs_and_limit() {
    let r = run_tight(
        "p\n.param A={PWR(-4,0.5)} B={PWRS(-4,0.5)} C={LIMIT(9,1,5)}\n\
         V1 a 0 {A}\nR1 a 0 1k\nV2 b 0 {B}\nR2 b 0 1k\nV3 c 0 {C}\nR3 c 0 1k\n.op\n",
    );
    assert_close(op(&r.table, "V(a)"), 2.0, 1e-12, 0.0, "PWR");
    assert_close(op(&r.table, "V(b)"), -2.0, 1e-12, 0.0, "PWRS");
    assert_close(op(&r.table, "V(c)"), 5.0, 1e-12, 0.0, "LIMIT");
}
