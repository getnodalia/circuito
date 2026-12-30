// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! SPICE2 `POLY(n)` sources against values worked out by hand. The same circuit was run in
//! ngspice 42, which agrees on every node except the lone coefficient of `POLY(1)`: SPICE2 reads
//! it as the gain, ngspice as a constant.

mod common;
use common::*;

const DECK: &str = "poly
V1 a 0 DC 2
V2 b 0 DC 3
E1 e1 0 POLY(1) a 0 1 2 3
R1 e1 0 1k
E2 e2 0 POLY(2) a 0 b 0 1 2 3 4 5 6
R2 e2 0 1k
E3 e3 0 POLY(1) a 0 5
R3 e3 0 1k
G1 0 g1 POLY(2) (a,0) (b,a) 0 0 0 0 1m
R4 g1 0 1k
F1 0 f1 POLY(1) V1S 0 2
V1S s 0 DC 0
I1 0 s DC 1m
R5 f1 0 1k
H1 h1 0 POLY(2) V1S V2S 1 1000 2000 0 500000
V2S t 0 DC 0
I2 0 t DC 2m
R6 h1 0 1k
.op
";

/// Node, expected voltage and the arithmetic behind it (`x1 = 2`, `x2 = 3` unless said).
const EXPECTED: [(&str, f64, &str); 6] = [
    ("V(e1)", 17.0, "1 + 2*2 + 3*2^2"),
    ("V(e2)", 114.0, "1 + 2*2 + 3*3 + 4*2^2 + 5*2*3 + 6*3^2"),
    ("V(e3)", 10.0, "a lone coefficient is the gain: 5*2"),
    ("V(g1)", 2.0, "1m * V(a) * V(b,a) = 2 mA into 1k"),
    ("V(f1)", 2.0, "2 * I(V1S) = 2 mA into 1k"),
    ("V(h1)", 7.0, "1 + 1000*1m + 2000*2m + 500000*1m*2m"),
];

#[test]
fn polynomial_sources_follow_spice2_order() {
    let r = run_tight(DECK);
    for (node, want, why) in EXPECTED {
        assert_close(op(&r.table, node), want, 1e-9, 1e-12, why);
    }
}

#[test]
fn polynomial_sources_survive_a_write_and_read() {
    let first = parse(DECK);
    let written = circuito_spice::write(&first).unwrap();
    let again = parse(&written);
    assert_eq!(first, again, "{written}");
    let r = circuito_sim::simulate(
        &again,
        &circuito_core::netlist::Analysis::Op,
        &tight(),
        &circuito_sim::Control::new(),
    )
    .unwrap();
    for (node, want, why) in EXPECTED {
        assert_close(op(&r.table, node), want, 1e-9, 1e-12, why);
    }
}

#[test]
fn negative_coefficients_and_subcircuits_keep_their_values_after_a_write() {
    let deck = "sub
.subckt SQ in out
E1 out 0 POLY(2) in 0 out 0 -1 0 0 2 0 0
R1 out 0 1k
.ends
V1 in 0 3
X1 in out SQ
.op
";
    // out = -1 + 2*V(in)^2 = 17.
    let first = parse(deck);
    let again = parse(&circuito_spice::write(&first).unwrap());
    assert_eq!(first, again);
    for netlist in [&first, &again] {
        let r = circuito_sim::simulate(
            netlist,
            &circuito_core::netlist::Analysis::Op,
            &tight(),
            &circuito_sim::Control::new(),
        )
        .unwrap();
        assert_close(op(&r.table, "V(out)"), 17.0, 1e-9, 1e-12, "-1 + 2*3^2");
    }
}

#[test]
fn a_polynomial_that_cannot_be_read_names_the_source() {
    let many = "1 ".repeat(65);
    for (card, needle) in [
        ("E1 o 0 POLY a 0 1", "POLY needs"),
        ("E1 o 0 POLY(0) 1", "POLY needs"),
        ("E1 o 0 POLY(99) a 0 1", "POLY needs"),
        ("E1 o 0 POLY(2) a 0 b", "control nodes"),
        ("E1 o 0 POLY(1) a 0", "at least one coefficient"),
        ("E1 o 0 POLY(1) a 0 x", "coefficient"),
        ("F1 o 0 POLY(1) VNONE 1 2", "VNONE"),
    ] {
        let text = format!("e\nV1 a 0 1\n{card}\nR1 o 0 1k\n.op\n");
        let err = circuito_spice::parse(&text)
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(err.contains(needle), "{card:?}: {err}");
    }
    let text = format!("e\nV1 a 0 1\nE1 o 0 POLY(1) a 0 {many}\nR1 o 0 1k\n.op\n");
    let err = circuito_spice::parse(&text)
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(err.contains("more than 64"), "{err}");
}
