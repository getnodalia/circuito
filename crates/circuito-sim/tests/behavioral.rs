// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Behavioural sources (`B`, `E`/`G` with `VALUE=` and `TABLE`, `.func`) against closed forms:
//! the operating point, the small-signal gain of a nonlinear expression, a time-dependent source
//! in a transient and the way a mistake is reported.

mod common;
use common::*;

use nodalia_numerics::Complex64;

#[test]
fn a_voltage_source_of_a_node_voltage_gives_the_linear_map() {
    let r = run_tight("b\nV1 in 0 3\nB1 out 0 V=2*V(in)+1\nR1 out 0 1k\n.op\n");
    assert_close(op(&r.table, "V(out)"), 7.0, 1e-12, 1e-12, "2*3+1");
    // The branch current is the load current, flowing into the + terminal as for V sources.
    assert_close(op(&r.table, "I(B1)"), -7e-3, 1e-9, 1e-12, "I(B1)");
}

#[test]
fn a_nonlinear_current_source_solves_its_own_quadratic() {
    // 1 mA into a node held by R = 1k and a "B resistor" I = V^2/1k:
    // V/1k + V^2/1k = 1m, so V^2 + V - 1 = 0 and V = (sqrt(5) - 1)/2.
    let r = run_tight("q\nI1 0 a 1m\nR1 a 0 1k\nB1 a 0 I=V(a)**2/1k\n.op\n");
    let want = (5f64.sqrt() - 1.0) / 2.0;
    assert_close(
        op(&r.table, "V(a)"),
        want,
        1e-9,
        1e-12,
        "golden ratio conjugate",
    );
    assert_close(
        op(&r.table, "I(B1)"),
        want * want / 1e3,
        1e-8,
        1e-12,
        "I(B1)",
    );
}

#[test]
fn a_behavioural_conductance_keeps_a_node_from_floating() {
    // Nothing but B1 ties `a` to ground at DC: it reads its own terminal voltage, so it is a
    // conductance and the node has a path (1 mA through 2 mS is 0.5 V).
    let r = run_tight("g\nI1 0 a 1m\nB1 a 0 I=2m*V(a)\n.op\n");
    assert_close(op(&r.table, "V(a)"), 0.5, 1e-9, 1e-12, "V(a)");
}

#[test]
fn a_source_can_read_the_current_of_another() {
    // VS drives 1 V into 1k: its branch current is -1 mA, so the B source reports -1 V.
    let r = run_tight("i\nVS in 0 1\nR1 in 0 1k\nB1 out 0 V=I(VS)*1k\nR2 out 0 1k\n.op\n");
    assert_close(op(&r.table, "V(out)"), -1.0, 1e-9, 1e-12, "I(VS)*1k");
}

#[test]
fn conditions_functions_and_user_functions() {
    let r = run_tight(
        "f\nV1 in 0 2\n.func sq(x) {x*x}\n.param k=3\n\
         B1 a 0 V=V(in) > 1 ? sq(V(in)) + k : -1\nR1 a 0 1k\n\
         B2 b 0 V=limit(5*V(in), -3, 3) + table(V(in), 0, 0, 4, 8)\nR2 b 0 1k\n\
         B3 c 0 V=pwr(V(in), 3) + min(V(in), 1) + atan2(1, 1)*0 + floor(2.7)\nR3 c 0 1k\n.op\n",
    );
    assert_close(op(&r.table, "V(a)"), 7.0, 1e-12, 1e-12, "sq(2)+3");
    assert_close(
        op(&r.table, "V(b)"),
        3.0 + 4.0,
        1e-12,
        1e-12,
        "limit + table",
    );
    assert_close(
        op(&r.table, "V(c)"),
        8.0 + 1.0 + 2.0,
        1e-12,
        1e-12,
        "pwr+min+floor",
    );
}

#[test]
fn e_and_g_with_value_and_table() {
    let r = run_tight(
        "eg\nV1 in 0 2\nE1 e 0 VALUE={3*V(in)}\nR1 e 0 1k\n\
         G1 0 g VALUE={V(in)/1k}\nR2 g 0 1k\n\
         E2 t 0 TABLE {V(in)} = (0,0) (1,10) (3,30)\nR3 t 0 1k\n.op\n",
    );
    assert_close(op(&r.table, "V(e)"), 6.0, 1e-12, 1e-12, "E VALUE");
    // G pushes its current from 0 to g through the source: 2 mA into 1k.
    assert_close(op(&r.table, "V(g)"), 2.0, 1e-9, 1e-12, "G VALUE");
    assert_close(op(&r.table, "V(t)"), 20.0, 1e-12, 1e-12, "E TABLE");
}

#[test]
fn ac_gain_of_a_nonlinear_expression_is_its_slope_at_the_operating_point() {
    // out = in^2: at in = 2 V the small-signal gain is 2*2 = 4 exactly (automatic derivative).
    let r = run_tight("ac\nV1 in 0 DC 2 AC 1\nB1 out 0 V=V(in)**2\nR1 out 0 1k\n.ac lin 3 1 100\n");
    let out = r.table.signal("V(out)").unwrap();
    for i in 0..3 {
        let g = out.at(i).unwrap();
        assert!((g - Complex64::new(4.0, 0.0)).norm() < 1e-9, "{g}");
    }
    // A behavioural transconductance into an RC: H = -gm R / (1 + jwRC) with gm = 1/1k.
    let (rl, c) = (2e3, 1e-7);
    let r = run_tight(&format!(
        "ac2\nV1 in 0 DC 0 AC 1\nB1 out 0 I=V(in)/1k\nR1 out 0 {rl}\nC1 out 0 {c}\n.ac dec 5 10 100k\n"
    ));
    let out = r.table.signal("V(out)").unwrap();
    for (i, &f) in r.table.axis.iter().enumerate() {
        let jw = Complex64::new(0.0, std::f64::consts::TAU * f);
        // The source pulls current out of `out` for a positive input: gain is negative.
        let h = Complex64::new(-rl / 1e3, 0.0) / (Complex64::new(1.0, 0.0) + jw * (rl * c));
        let got = out.at(i).unwrap();
        assert!(
            (got - h).norm() <= 1e-9 * h.norm() + 1e-12,
            "f={f}: {got} vs {h}"
        );
    }
}

#[test]
fn a_time_dependent_source_follows_its_formula_in_a_transient() {
    let r = run_tight("t\nB1 out 0 V=sin(2*pi*1k*time) + 0.5*time*1k\nR1 out 0 1k\n.tran 5u 2m\n");
    let t = &r.table.axis;
    let v = col(&r.table, "V(out)");
    let mut worst = 0.0f64;
    for (ti, vi) in t.iter().zip(&v) {
        let want = (std::f64::consts::TAU * 1e3 * ti).sin() + 0.5 * ti * 1e3;
        worst = worst.max((vi - want).abs());
    }
    assert!(worst < 1e-9, "worst deviation {worst}");
    assert!(t.len() > 200);
}

#[test]
fn a_behavioural_nonlinear_rc_matches_the_ode_solution() {
    // C dV/dt = -I with I = V^3/R: with V(0) = 1, V = 1/sqrt(1 + 2 t/(R C)).
    let (r, c) = (1e3, 1e-6);
    let res = run_with(
        &format!("n\nC1 a 0 {c} IC=1\nB1 a 0 I=V(a)**3/{r}\n.tran 20u 4m UIC\n"),
        &tight(),
    )
    .unwrap();
    let t = &res.table.axis;
    let v = col(&res.table, "V(a)");
    let mut worst = 0.0f64;
    for (ti, vi) in t.iter().zip(&v) {
        let want = 1.0 / (1.0 + 2.0 * ti / (r * c)).sqrt();
        worst = worst.max((vi - want).abs());
    }
    // Trapezoidal integration, local error bounded by the step; 1e-3 of the 1 V swing.
    assert!(worst < 1e-3, "worst deviation {worst}");
}

#[test]
fn a_netlist_written_back_runs_the_same() {
    let text = "w\nV1 in 0 2\nB1 out 0 V=V(in) > 1 ? 3*V(in) + sin(1) : table(V(in), 0, 0, 1, 1)\nR1 out 0 1k\n.op\n";
    let n = parse(text);
    let written = circuito_spice::write(&n).unwrap();
    let again = parse(&written);
    let a = circuito_sim::simulate(
        &n,
        &circuito_core::netlist::Analysis::Op,
        &tight(),
        &circuito_sim::Control::new(),
    )
    .unwrap();
    let b = circuito_sim::simulate(
        &again,
        &circuito_core::netlist::Analysis::Op,
        &tight(),
        &circuito_sim::Control::new(),
    )
    .unwrap();
    assert_close(
        op(&a.table, "V(out)"),
        6.0 + 1f64.sin(),
        1e-12,
        1e-12,
        "value",
    );
    assert_close(
        op(&b.table, "V(out)"),
        op(&a.table, "V(out)"),
        1e-14,
        1e-14,
        "round trip",
    );
}

#[test]
fn mistakes_name_the_card_and_the_problem() {
    for (text, needle) in [
        ("e\nB1 a 0 V=V(nope)*\nR1 a 0 1k\n.op\n", "B1"),
        ("e\nB1 a 0 X=1\nR1 a 0 1k\n.op\n", "V=expression"),
        ("e\nB1 a 0 V=foo(1)\nR1 a 0 1k\n.op\n", "unknown function"),
        ("e\nB1 a 0 V=I(VX)\nR1 a 0 1k\n.op\n", "VX"),
        ("e\nB1 a 0 V=sin(1,2)\nR1 a 0 1k\n.op\n", "argument"),
        ("e\nB1 a 0 V=nothing\nR1 a 0 1k\n.op\n", "unknown name"),
    ] {
        let err = circuito_spice::parse(text)
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(err.contains(needle), "{text:?}: {err}");
    }
}

#[test]
fn an_expression_that_has_no_value_is_an_error_naming_the_source() {
    // ln of a negative voltage cannot be solved: the error names the source, not "singular".
    let err = run_with(
        "ln\nV1 in 0 -2\nB1 out 0 V=ln(V(in))\nR1 out 0 1k\n.op\n",
        &tight(),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("B1"), "{err}");
}

#[test]
fn e_and_g_value_elements_survive_a_write_and_read() {
    let n = parse("eg\nV1 in 0 2\nE1 e 0 VALUE={3*V(in)}\nR1 e 0 1k\nG1 0 g VALUE={V(in)/1k}\nR2 g 0 1k\n.op\n");
    let written = circuito_spice::write(&n).unwrap();
    assert!(written.contains("E1 e 0 VALUE="), "{written}");
    assert!(written.contains("G1 0 g VALUE="), "{written}");
    let again = parse(&written);
    let r = circuito_sim::simulate(
        &again,
        &circuito_core::netlist::Analysis::Op,
        &tight(),
        &circuito_sim::Control::new(),
    )
    .unwrap();
    assert_close(op(&r.table, "V(e)"), 6.0, 1e-12, 1e-12, "E after write");
    assert_close(op(&r.table, "V(g)"), 2.0, 1e-9, 1e-12, "G after write");
}

#[test]
fn spaces_around_the_equals_and_temperature_coefficients_read_as_ngspice_does() {
    let r = run_tight("sp\nV1 in 0 2\nB1   out   0   V  =  2*V(in)\nR1 out 0 1k\n.op\n");
    assert_close(op(&r.table, "V(out)"), 4.0, 1e-12, 1e-12, "spaces");
    // tc1 = 0.01 per kelvin: at 127 C the source is scaled by 1 + 0.01 * 100 = 2.
    let hot = circuito_sim::Options {
        temp: 127.0,
        ..tight()
    };
    let r = run_with(
        "tc\nV1 in 0 2\nB1 out 0 V=2*V(in) tc1=0.01\nR1 out 0 1k\n.op\n",
        &hot,
    )
    .unwrap();
    assert_close(op(&r.table, "V(out)"), 8.0, 1e-9, 1e-12, "tc1 at 127 C");
    let r = run_tight("tc\nV1 in 0 2\nB1 out 0 V=2*V(in) tc1=0.01\nR1 out 0 1k\n.op\n");
    assert_close(op(&r.table, "V(out)"), 4.0, 1e-9, 1e-12, "tc1 at 27 C");
}

#[test]
fn a_behavioural_source_inside_a_subcircuit_is_remapped_per_instance() {
    // Each instance squares its own input and reads the current of its own sense source.
    let r = run_tight(
        "sub\n.subckt sq in out\nVs in mid 0\nR1 mid 0 1k\nB1 out 0 V=V(in)*V(in) + 1000*I(Vs)\nR2 out 0 1k\n.ends\n\
         V1 a 0 2\nV2 b 0 3\nX1 a ao sq\nX2 b bo sq\n.op\n",
    );
    // I(Vs) = V(in)/1k, so the output is V^2 + V.
    assert_close(op(&r.table, "V(ao)"), 6.0, 1e-9, 1e-12, "X1");
    assert_close(op(&r.table, "V(bo)"), 12.0, 1e-9, 1e-12, "X2");
}

/// PSpice and ngspice take the two bounds of `LIMIT` in either order; vendor models write them
/// both ways, so reversed bounds must not pick the wrong one.
#[test]
fn limit_takes_its_bounds_in_either_order() {
    let r = run_tight(
        "l\nV1 in 0 0.5\n.param p={limit(5, 3, -3)}\n\
         B1 a 0 V=limit(V(in), 3, -3)\nR1 a 0 1k\n\
         B2 b 0 V=limit(10*V(in), 3, -3)\nR2 b 0 1k\n\
         B3 c 0 V=p\nR3 c 0 1k\n.op\n",
    );
    assert_close(op(&r.table, "V(a)"), 0.5, 1e-12, 1e-12, "inside");
    assert_close(op(&r.table, "V(b)"), 3.0, 1e-12, 1e-12, "above");
    assert_close(op(&r.table, "V(c)"), 3.0, 1e-12, 1e-12, "parameter");
}
