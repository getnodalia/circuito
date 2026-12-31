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

/// PSpice `AKO:` models start from another model's parameters; `VA` is the other name of `VAF`.
#[test]
fn ako_models_inherit_and_old_parameter_names_are_read() {
    let deck = |model: &str| {
        format!(
            "ako\nVcc c 0 10\nIb 0 b 10u\nQ1 c b 0 QP\n.model BASE NPN(IS=1e-15 BF=70 VAF=50)\n{model}\n.op\n"
        )
    };
    let ako = run_tight(&deck(".model QP AKO:BASE NPN(BF=150 VA=100)"));
    let plain = run_tight(&deck(".model QP NPN(IS=1e-15 BF=150 VAF=100)"));
    assert_close(
        op(&ako.table, "I(VCC)"),
        op(&plain.table, "I(VCC)"),
        1e-9,
        0.0,
        "collector current",
    );
}

/// Vendor libraries use one model name in several subcircuits with different values: each
/// subcircuit keeps its own.
#[test]
fn a_model_name_may_be_used_again_in_another_subcircuit() {
    let r = run_tight(
        "local\n.subckt A p\nS1 p 0 p 0 M\n.model M VSWITCH(Ron=1k Roff=1meg Von=-1 Voff=-2)\n.ends\n\
         .subckt B p\nS1 p 0 p 0 M\n.model M VSWITCH(Ron=3k Roff=1meg Von=-1 Voff=-2)\n.ends\n\
         I1 0 a 1m\nXa a A\nI2 0 b 1m\nXb b B\n.op\n",
    );
    assert_close(op(&r.table, "V(a)"), 1.0, 1e-9, 1e-12, "A: 1 mA into 1k");
    assert_close(op(&r.table, "V(b)"), 3.0, 1e-9, 1e-12, "B: 1 mA into 3k");
}

/// In a PSpice model a subcircuit port may be called `GND`; inside, it is that port.
#[test]
fn a_subcircuit_port_may_be_called_gnd() {
    let r = run_tight(
        "gnd\n.subckt D in out GND\nR1 in out 1k\nR2 out gnd 1k\n.ends\n\
         V1 a 0 4\nV2 r 0 2\nX1 a m r D\n.op\n",
    );
    // Between 4 V and 2 V, not between 4 V and ground.
    assert_close(op(&r.table, "V(m)"), 3.0, 1e-9, 1e-12, "midpoint");
}

#[test]
fn a_parametrised_subcircuit_port_may_be_called_gnd_too() {
    let r = run_tight(
        "gndp\nV1 a 0 3\nV2 g 0 1\nX1 a out g div PARAMS: r=1k\n\
         .subckt div in out gnd PARAMS: r=1\nR1 in out {r}\nR2 out gnd {r}\n.ends\n.op\n",
    );
    assert_close(op(&r.table, "V(out)"), 2.0, 1e-9, 1e-12, "V(out)");
}

/// Vendor files define the helpers with parameters below the model that uses them, and use
/// them inside it (TI's TLC555). V(out) is the divider of the resistances they work out.
#[test]
fn parametrised_subcircuits_may_be_used_inside_others_and_before_they_are_defined() {
    let r = run_tight(
        "nested\nV1 a 0 3\nX1 a out top\nXL out 0 res PARAMS: r=1k\n\
         .subckt top p q\nX2 p m res PARAMS: r=500\nX3 m q twice PARAMS: rr=250\n.ends\n\
         .subckt twice p q PARAMS: rr=1\nX1 p m res PARAMS: r={rr}\nX2 m q res PARAMS: r={rr*5}\n.ends\n\
         .subckt res p q PARAMS: r=1\nR1 p q {r}\n.ends\n.op\n",
    );
    assert_close(op(&r.table, "V(out)"), 1.0, 1e-9, 1e-12, "V(out)");
}

#[test]
fn a_subcircuit_that_contains_itself_is_refused() {
    let e = circuito_spice::parse(
        "loop\nV1 p 0 1\nX1 p loop PARAMS: n=1\n\
         .subckt loop p PARAMS: n=1\nX1 p loop PARAMS: n={n+1}\n.ends\n.op\n",
    )
    .unwrap_err();
    assert!(e.message.contains("deep"), "{}", e.message);
}

/// Vendor files gather their `.param`s at the end; as in ngspice and PSpice, global parameters
/// hold wherever they are written.
#[test]
fn global_parameters_may_be_defined_below_their_use() {
    let r = run_tight(
        "late\nV1 a 0 3\nX1 a out res PARAMS: w=2\nR1 out 0 {base}\n\
         .subckt res p q PARAMS: w=1\nR1 p q {sheet*w}\n.ends\n\
         .param base={sheet*2}\n.param sheet=500\n.op\n",
    );
    assert_close(op(&r.table, "V(out)"), 1.5, 1e-9, 1e-12, "V(out)");
}

/// PSpice and ngspice predefine `VT`, the thermal voltage kT/q (TI's TLC555 works out its diode
/// emission coefficients with it).
#[test]
fn vt_is_the_thermal_voltage_of_the_netlist_temperature() {
    let kq = 1.380649e-23 / 1.602176634e-19;
    for (card, kelvin) in [("", 300.15), (".temp 100\n", 373.15)] {
        let r = run_tight(&format!("vt\n{card}V1 a 0 {{vt*100}}\nR1 a 0 1k\n.op\n"));
        assert_close(
            op(&r.table, "V(a)"),
            100.0 * kq * kelvin,
            1e-6,
            1e-12,
            "V(a)",
        );
    }
    let r = run_tight("own\n.param vt=2\nV1 a 0 {vt}\nR1 a 0 1k\n.op\n");
    assert_close(
        op(&r.table, "V(a)"),
        2.0,
        1e-9,
        1e-12,
        "the netlist's own VT",
    );
    let e = circuito_spice::parse("swept\nV1 a 0 {vt}\nR1 a 0 1k\n.step temp 0 100 50\n.op\n")
        .unwrap_err();
    assert!(
        e.message.contains("VT") || e.message.contains("vt"),
        "{}",
        e.message
    );
}

/// Comparisons, `&`, `|` and `IF` work in `.param` as they do in behavioural sources, and a
/// `.subckt` body's own `.param`s may use later ones (TI's TLC555).
#[test]
fn parameters_may_choose_with_if_and_use_later_local_ones() {
    for (card, want) in [
        ("{IF((1 < 2) & (3 >= 3), 5, 1/0)}", 5.0),
        ("{if(1 > 2 | 2 != 2, 1/0, 7)}", 7.0),
        ("{(2 == 2) + (1 <= 0) && 1}", 1.0),
        ("{0 && 1/0}", 0.0),
    ] {
        let r = run_tight(&format!(
            "if\n.param x={card}\nV1 a 0 {{x}}\nR1 a 0 1k\n.op\n"
        ));
        assert_close(op(&r.table, "V(a)"), want, 1e-9, 1e-12, card);
    }
    let r = run_tight(
        "local\nX1 a s PARAMS: t=2\nR1 a 0 1k\n.subckt s p PARAMS: t=1\n\
         .param ro={if(td > 1, td, t)}\n.param td={t*3}\nV1 p 0 {ro}\n.ends\n.op\n",
    );
    assert_close(op(&r.table, "V(a)"), 6.0, 1e-9, 1e-12, "V(a)");
}

/// `Qname c b e model area`, where the model is an `AKO:` one (ADI's AD22057N): the last
/// field is the area, not a fifth node.
#[test]
fn a_transistor_of_an_ako_model_takes_an_area() {
    let r = run_tight(
        "akoq\nV1 c 0 5\nI1 0 b 10u\nQ1 c b 0 QN 2\nQ2 c b2 0 QN2\nI2 0 b2 10u\n\
         .model BASE NPN(IS=1e-15 BF=100)\n.model QN AKO:BASE NPN(BF=50)\n\
         .model QN2 AKO:BASE NPN(IS=2e-15 BF=50)\n.op\n",
    );
    assert_close(
        op(&r.table, "V(b)"),
        op(&r.table, "V(b2)"),
        1e-9,
        1e-12,
        "V(b)",
    );
}

/// PSpice and ngspice take the two bounds of `LIMIT` in either order; vendor models write
/// `LIMIT(x, value, 0)` to keep a value that may be positive.
#[test]
fn limit_takes_its_bounds_in_either_order() {
    let r = run(
        "limit\n.param P={LIMIT(0.5,1,0)} Q={LIMIT(2,1,0)} S={LIMIT(-1,1,0)}\n\
         V1 in 0 0.5\nE1 a 0 value={LIMIT(V(in),1,0)}\nE2 b 0 value={LIMIT(4*V(in),1,0)}\n\
         E3 c 0 value={LIMIT(-V(in),1,0)}\nV2 p 0 {P}\nV3 q 0 {Q}\nV4 s 0 {S}\n.op\n",
    );
    for (node, want) in [
        ("V(a)", 0.5),
        ("V(b)", 1.0),
        ("V(c)", 0.0),
        ("V(p)", 0.5),
        ("V(q)", 1.0),
        ("V(s)", 0.0),
    ] {
        assert_close(op(&r.table, node), want, 1e-9, 1e-12, node);
    }
}
