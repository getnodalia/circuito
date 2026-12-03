// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.noise` validation against closed forms: Johnson noise, the RC low-pass and its kT/C, shot
//! noise of a diode, and the bookkeeping (per-element parts, input referral, temperature).

mod common;
use common::*;

use circuito_sim::{simulate, Control, Kind, Options, Table};

const K_B: f64 = 1.380_649e-23;
const Q_E: f64 = 1.602_176_634e-19;
/// The default simulation temperature, 27 degrees Celsius, in kelvin.
const T: f64 = 300.15;

fn sig(t: &Table, name: &str) -> Vec<f64> {
    col(t, name)
}

#[test]
fn a_divider_has_the_johnson_noise_of_the_two_resistors_in_parallel() {
    let (r1, r2) = (10e3, 10e3);
    let res = run(
        "div\nV1 in 0 DC 0 AC 1\nR1 in out 10k\nR2 out 0 10k\n.noise V(out) V1 dec 5 10 1meg\n",
    );
    assert_eq!(res.kind, Kind::Noise);
    let want = (4.0 * K_B * T * (r1 * r2 / (r1 + r2))).sqrt();
    for (f, got) in res.table.axis.iter().zip(sig(&res.table, "onoise")) {
        assert_close(got, want, 1e-9, 0.0, &format!("onoise at {f} Hz"));
    }
    // About 9.1 nV/rtHz: the figure every engineer carries for 5 kohm.
    assert!((want * 1e9 - 9.12).abs() < 0.02, "{}", want * 1e9);
}

#[test]
fn the_rc_low_pass_follows_4ktr_over_one_plus_wrc_squared() {
    let (r, c) = (10e3, 100e-12);
    let res = run(&format!(
        "rc\nV1 in 0 DC 0 AC 1\nR1 in out {r}\nC1 out 0 {c}\n.noise V(out) V1 dec 20 10 10meg\n"
    ));
    for (&f, got) in res.table.axis.iter().zip(sig(&res.table, "onoise")) {
        let w = std::f64::consts::TAU * f;
        let want = (4.0 * K_B * T * r / (1.0 + (w * r * c).powi(2))).sqrt();
        assert_close(got, want, 1e-9, 0.0, &format!("onoise at {f} Hz"));
    }
}

#[test]
fn the_total_noise_of_an_rc_is_kt_over_c_whatever_the_resistor() {
    let c = 1e-9;
    for r in [1e3, 100e3] {
        let fc = 1.0 / (std::f64::consts::TAU * r * c);
        let res = run(&format!(
            "rc\nV1 in 0 DC 0 AC 1\nR1 in out {r}\nC1 out 0 {c}\n.noise V(out) V1 dec 200 {} {}\n",
            fc / 1e3,
            fc * 1e3
        ));
        let (f, v) = (res.table.axis.clone(), sig(&res.table, "onoise"));
        // Trapezoid on the density squared; the band misses 2/pi * 1e-3 of the total at each end.
        let total: f64 = (1..f.len())
            .map(|i| 0.5 * (v[i - 1].powi(2) + v[i].powi(2)) * (f[i] - f[i - 1]))
            .sum();
        assert_close(total, K_B * T / c, 5e-3, 0.0, &format!("kT/C with R = {r}"));
    }
}

#[test]
fn the_parts_add_in_power_and_the_input_referred_noise_is_the_output_over_the_gain() {
    let res =
        run("div\nV1 in 0 DC 0 AC 1\nR1 in out 10k\nR2 out 0 30k\n.noise V(out) V1 lin 3 1k 3k\n");
    let (o, i) = (sig(&res.table, "onoise"), sig(&res.table, "inoise"));
    let (p1, p2) = (sig(&res.table, "onoise(R1)"), sig(&res.table, "onoise(R2)"));
    let gain = 30e3 / 40e3;
    for k in 0..o.len() {
        assert_close(
            o[k] * o[k],
            p1[k] * p1[k] + p2[k] * p2[k],
            1e-9,
            0.0,
            "power sum",
        );
        assert_close(i[k], o[k] / gain, 1e-9, 0.0, "inoise");
        // R2 sees R1 || source (= R1) in parallel, and vice versa: each part has its own weight.
        assert_close(
            p1[k],
            (4.0 * K_B * T / 10e3).sqrt() * (10e3 * 30e3 / 40e3),
            1e-9,
            0.0,
            "R1 part",
        );
    }
}

#[test]
fn a_hotter_circuit_is_noisier_in_proportion_to_the_temperature() {
    let at = |temp: f64| {
        let n = parse(&format!(
            "div\n.options temp={temp}\nV1 in 0 DC 0 AC 1\nR1 in out 10k\nR2 out 0 10k\n.noise V(out) V1 lin 1 1k 1k\n"
        ));
        let opts = Options::from_netlist(&n).unwrap();
        let res = simulate(&n, &n.analyses[0], &opts, &Control::new()).unwrap();
        sig(&res.table, "onoise")[0].powi(2)
    };
    assert_close(
        at(127.0) / at(27.0),
        400.15 / 300.15,
        1e-9,
        0.0,
        "power ratio",
    );
}

#[test]
fn a_biased_diode_has_shot_noise_two_q_i_times_its_dynamic_resistance_squared() {
    let res =
        run("d\nI1 0 a DC 1m AC 1\nD1 a 0 DM\n.model DM D(IS=1e-14)\n.noise V(a) I1 lin 1 1k 1k\n");
    let vt = K_B * T / Q_E;
    // v^2 = 2 q Id * (Vt/Id)^2 for an ideal junction (n = 1); Id = 1 mA less what gmin carries.
    let id = 1e-3;
    let want = (2.0 * Q_E * id * (vt / id).powi(2)).sqrt();
    assert_close(
        sig(&res.table, "onoise")[0],
        want,
        2e-3,
        0.0,
        "diode shot noise",
    );
}

#[test]
fn a_request_the_engine_cannot_serve_is_refused_with_the_reason() {
    let base = "div\nV1 in 0 DC 0 AC 1\nR1 in out 10k\nR2 out 0 10k\n";
    let refused = |card: &str| -> String {
        let n = parse(&format!("{base}{card}\n"));
        simulate(&n, &n.analyses[0], &Options::default(), &Control::new())
            .unwrap_err()
            .to_string()
    };
    assert!(refused(".noise V(out,out) V1 lin 1 1k 1k").contains("same node"));
    // The parser already refuses an unknown node or source; here the source is not a source.
    let n = parse(&format!("{base}.noise V(out) V1 lin 1 1k 1k\n"));
    let mut bad = n.clone();
    bad.analyses = vec![circuito_core::netlist::Analysis::Noise {
        output: "out".into(),
        reference: None,
        source: "R1".into(),
        sweep: circuito_core::netlist::Sweep::Lin,
        points: 1,
        fstart: 1e3,
        fstop: 1e3,
    }];
    let e = simulate(&bad, &bad.analyses[0], &Options::default(), &Control::new()).unwrap_err();
    assert!(
        e.to_string().contains("not a voltage or current source"),
        "{e}"
    );
}

#[test]
fn an_unconnected_input_has_no_gain_so_its_referred_noise_is_infinite_not_a_wrong_number() {
    let res = run(
        "x\nV1 in 0 DC 0 AC 1\nR1 in 0 1k\nV2 b 0 DC 0\nR2 b out 1k\nR3 out 0 1k\n.noise V(out) V1 lin 1 1k 1k\n",
    );
    assert!(sig(&res.table, "inoise")[0].is_infinite());
    assert!(sig(&res.table, "onoise")[0] > 0.0);
}

#[test]
fn a_transistor_is_named_in_the_warnings_because_its_channel_noise_is_left_out() {
    let res = run(
        "q\nV1 in 0 DC 0 AC 1\nVCC vcc 0 DC 5\nRB vcc b 100k\nR1 in b 1k\nQ1 c b 0 QN\nRC vcc c 2k\n.model QN NPN(IS=1e-15 BF=100)\n.noise V(c) V1 dec 2 100 100k\n",
    );
    assert!(
        res.info.warnings.iter().any(|w| w.contains("Q1")),
        "{:?}",
        res.info.warnings
    );
}
