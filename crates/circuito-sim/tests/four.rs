// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.four` against closed forms: the harmonics of a square wave, a filtered square wave and a
//! sine, with the tolerance of each check stated.

mod common;
use common::*;

use circuito_sim::{fourier, FourierSeries};
use std::f64::consts::PI;

fn series(text: &str, tight_run: bool) -> FourierSeries {
    let n = parse(text);
    let r = if tight_run {
        run_tight(text)
    } else {
        run(text)
    };
    let mut all = fourier(&n, &r);
    assert!(!all.is_empty());
    match all.remove(0).series {
        Ok(s) => s,
        Err(e) => panic!("fourier failed: {e}"),
    }
}

fn close(got: f64, want: f64, rel: f64, what: &str) {
    let err = (got - want).abs() / want.abs().max(1e-300);
    assert!(
        err <= rel,
        "{what}: got {got}, want {want}, relative error {err} > {rel}"
    );
}

// 0..1 V, 1 kHz, 50 % duty with 1 ns edges: a trapezoid whose components differ from the ideal
// square wave's by (n tr / T) squared, about 1e-12.
const SQUARE: &str = "sq
V1 in 0 PULSE(0 1 0 1n 1n 499.999u 1m)
R1 in 0 1k
.tran 1u 5m
.four 1k V(in)
";

#[test]
fn square_wave_harmonics_follow_two_over_n_pi() {
    let s = series(SQUARE, false);
    close(s.dc, 0.5, 1e-9, "dc");
    for h in &s.harmonics {
        if h.n % 2 == 1 {
            close(
                h.magnitude,
                2.0 / (f64::from(h.n) * PI),
                1e-6,
                &format!("harmonic {}", h.n),
            );
            // A square wave starting at its rising edge is a sine: phase -90 degrees. The 1 ns
            // edges are centred half an edge late, which delays harmonic n by n * 360 * f * tr/2.
            let want = -90.0 - f64::from(h.n) * 360.0 * 1e3 * 0.5e-9;
            assert!(
                (h.phase_deg - want).abs() < 1e-6,
                "phase of {}: {} vs {want}",
                h.n,
                h.phase_deg
            );
        } else {
            assert!(h.magnitude < 1e-6, "even harmonic {}: {}", h.n, h.magnitude);
        }
    }
    let thd: f64 = [3.0_f64, 5.0, 7.0, 9.0]
        .iter()
        .map(|n| 1.0 / (n * n))
        .sum::<f64>()
        .sqrt()
        * 100.0;
    close(s.thd_percent, thd, 1e-6, "thd over harmonics 2 to 9");
    close(
        s.harmonics[2].normalized_magnitude,
        1.0 / 3.0,
        1e-6,
        "third relative to the first",
    );
    assert!(s.harmonics[0].normalized_phase_deg.abs() < 1e-9);
    assert_eq!(s.harmonics.len(), 9);
}

#[test]
fn an_rc_filter_scales_each_harmonic_by_its_transfer_function() {
    // tau = 0.1 ms against a 1 ms period; the run lasts 100 tau, so the last period is steady.
    let text = "rcsq
V1 in 0 PULSE(0 1 0 1n 1n 499.999u 1m)
R1 in out 1k
C1 out 0 100n
.tran 1u 10m
.four 1k 5 V(out)
";
    let s = series(text, true);
    let tau = 1e-4;
    close(s.dc, 0.5, 1e-6, "dc passes unchanged");
    for h in s.harmonics.iter().filter(|h| h.n % 2 == 1) {
        let w = 2.0 * PI * h.frequency;
        let gain = 1.0 / (1.0 + (w * tau).powi(2)).sqrt();
        close(
            h.magnitude,
            2.0 / (f64::from(h.n) * PI) * gain,
            2e-4,
            &format!("magnitude {}", h.n),
        );
        let phase = -90.0 - (w * tau).atan().to_degrees();
        assert!(
            (h.phase_deg - phase).abs() < 0.05,
            "phase {}: {} vs {phase}",
            h.n,
            h.phase_deg
        );
    }
}

#[test]
fn a_sine_has_one_component_and_no_distortion() {
    let text = "sine\nV1 in 0 SIN(1 2 1k)\nR1 in 0 1k\n.tran 1u 4m\n.four 1k 7 V(in)\n";
    let s = series(text, false);
    close(s.dc, 1.0, 1e-6, "dc offset");
    close(s.harmonics[0].magnitude, 2.0, 1e-5, "amplitude");
    assert!(
        (s.harmonics[0].phase_deg + 90.0).abs() < 0.05,
        "{}",
        s.harmonics[0].phase_deg
    );
    // Chords between 1 us samples distort a sine by about (omega h)^2 / 12, far under this.
    assert!(s.thd_percent < 1e-3, "thd {}%", s.thd_percent);
}

#[test]
fn problems_are_reported_per_signal_and_never_as_numbers() {
    let text = "sine
V1 in 0 SIN(0 1 1k)
R1 in 0 1k
V2 dcsrc 0 3
R2 dcsrc 0 1k
.tran 1u 500u
.four 1k V(in) V(dcsrc) V(nope) I(R1)
";
    let n = parse(text);
    let r = run(text);
    let out = fourier(&n, &r);
    assert_eq!(out.len(), 4);
    let err = |i: usize| out[i].series.clone().unwrap_err();
    assert!(err(0).contains("less than one period"), "{}", err(0));
    assert!(err(2).contains("no signal V(nope)"), "{}", err(2));
    // A longer run for the DC-only and the missing-fundamental cases.
    let text = text.replace(".tran 1u 500u", ".tran 1u 3m");
    let n = parse(&text);
    let r = run(&text);
    let out = fourier(&n, &r);
    assert!(out[0].series.is_ok());
    assert!(out[1]
        .series
        .clone()
        .unwrap_err()
        .contains("fundamental component is zero"));
}

#[test]
fn few_time_steps_per_period_are_flagged() {
    let text = "sine\nV1 in 0 SIN(0 1 1k)\nR1 in 0 1k\n.tran 100u 4m 0 100u\n.four 1k 9 V(in)\n";
    let s = series(text, false);
    assert!(
        s.warnings.iter().any(|w| w.contains("not reliable")),
        "{:?}",
        s.warnings
    );
}

#[test]
fn only_transient_results_have_components() {
    let n = parse("x\nV1 in 0 1\nR1 in 0 1k\n.op\n.four 1k V(in)\n");
    assert!(fourier(&n, &run("x\nV1 in 0 1\nR1 in 0 1k\n.op\n")).is_empty());
}

#[test]
fn cards_round_trip_and_bad_cards_are_errors_with_a_line() {
    let n = parse("x\nV1 in 0 1\nR1 in 0 1k\n.four 1k 5 V(in) I(R1)\n.four 50 v(in)\n");
    assert_eq!(n.fours.len(), 2);
    assert_eq!(n.fours[1].harmonics, 9);
    assert_eq!(parse(&n.to_string()).fours, n.fours);
    for (card, expect) in [
        (".four", "expected"),
        (".four 1k", "at least one signal"),
        (".four 0 V(in)", "positive"),
        (".four 1k 0 V(in)", "whole number"),
        (".four 1k 101 V(in)", "whole number"),
        (".four 1k 2.5 V(in)", "whole number"),
        (".four 1k db(v(in))", "plain"),
        (".four 1k 3", "at least one signal"),
        (".four 1k bogus", "not a signal"),
    ] {
        let text = format!("x\nV1 in 0 1\nR1 in 0 1k\n{card}\n");
        match circuito_spice::parse(&text) {
            Ok(_) => panic!("`{card}` should not parse"),
            Err(e) => {
                assert_eq!(e.line, 4, "{card}");
                assert!(e.message.contains(expect), "`{card}`: {}", e.message);
            }
        }
    }
}

#[test]
fn hostile_cards_never_panic() {
    let words = [
        ".four",
        "1k",
        "1e999",
        "nan",
        "0",
        "9",
        "100",
        "-3",
        "v(in)",
        "i(R1)",
        "(",
        ")",
        "=",
        "\u{1F600}",
    ];
    let mut seed = 0xD1B5_4A32_D192_ED03u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..3000 {
        let n = 1 + (next() % 6) as usize;
        let card: Vec<&str> = (0..n)
            .map(|_| words[(next() % words.len() as u64) as usize])
            .collect();
        let _ = circuito_spice::parse(&format!(
            "t\nV1 in 0 1\nR1 in 0 1k\n{}\n.op\n",
            card.join(" ")
        ));
    }
}
