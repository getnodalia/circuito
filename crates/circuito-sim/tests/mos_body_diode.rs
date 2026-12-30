// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The bulk junctions of the level-1 MOSFET (the body diode of a part with its bulk tied to its
//! source). The voltages are those ngspice 42 gives for the same circuit.

mod common;
use common::*;

#[test]
fn bulk_junctions_conduct_like_ngspice() {
    let r = run_tight(
        "body diode\nV1 n 0 -5\nR1 n d 1k\nM1 d 0 0 0 N\nV2 p 0 5\nR2 p e 1k\nV3 s 0 0\n\
         M2 e s s s P\nI1 0 f 1u\nM3 g 0 f f N\nR3 g 0 1k\n\
         .model N NMOS(KP=20u VTO=1)\n.model P PMOS(KP=10u VTO=-1)\n.op\n",
    );
    for (node, want) in [
        ("V(d)", -0.692887598603),
        ("V(e)", 0.6928875986034),
        ("V(f)", 0.4774493789040),
        ("V(g)", 1e-3),
    ] {
        // ngspice takes Boltzmann's constant from CODATA 2014, which moves a junction voltage by
        // some 4e-7 of its value.
        assert_close(op(&r.table, node), want, 1e-6, 1e-9, node);
    }
}
