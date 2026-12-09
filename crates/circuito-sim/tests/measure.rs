// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.meas` validated against closed forms: the RC step and low pass, the series RLC, a sine and a
//! divider sweep, with the tolerance of each check stated.

mod common;
use common::*;

use circuito_sim::{measure, MeasureOutcome};

fn outcomes(text: &str) -> Vec<MeasureOutcome> {
    let n = parse(text);
    let r = run(text);
    measure(&n, &r)
}

fn value(o: &[MeasureOutcome], name: &str) -> f64 {
    let m = o
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no measurement {name}"));
    match &m.value {
        Ok(v) => *v,
        Err(e) => panic!("{name} failed: {e}"),
    }
}

fn failure(o: &[MeasureOutcome], name: &str) -> String {
    let m = o
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
        .unwrap();
    match &m.value {
        Ok(v) => panic!("{name} should have failed, gave {v}"),
        Err(e) => e.clone(),
    }
}

fn close(got: f64, want: f64, rel: f64, what: &str) {
    let err = (got - want).abs() / want.abs().max(1e-300);
    assert!(
        err <= rel,
        "{what}: got {got}, want {want}, relative error {err} > {rel}"
    );
}

const RC_STEP: &str = "rc
V1 in 0 PULSE(0 1 0 1p 1p 1 2)
R1 in out 1k
C1 out 0 1u
.tran 2u 6m
.meas tran t63 when v(out)=0.6321205588285577 rise=1
.meas tran t10_90 trig v(out) val=0.1 rise=1 targ v(out) val=0.9 rise=1
.meas tran vmax max v(out)
.meas tran vmin min v(out)
.meas tran vat find v(out) at=2m
.meas tran vend find v(out) when v(out)=0.5 rise=1
";

#[test]
fn rc_step_measurements_match_the_closed_forms() {
    let o = outcomes(RC_STEP);
    let tau = 1e-3;
    // Default tolerances: the crossing is a linear interpolation between accepted steps.
    close(value(&o, "t63"), tau, 2e-3, "time to 63.2 %");
    close(
        value(&o, "t10_90"),
        tau * 9f64.ln(),
        2e-3,
        "10-90 % rise time",
    );
    close(
        value(&o, "vmax"),
        1.0 - (-6.0f64).exp(),
        1e-3,
        "value at 6 tau",
    );
    assert!(value(&o, "vmin").abs() < 1e-6, "starts at 0 V");
    close(
        value(&o, "vat"),
        1.0 - (-2.0f64).exp(),
        1e-3,
        "value at 2 tau",
    );
    close(
        value(&o, "vend"),
        0.5,
        1e-3,
        "FIND at its own crossing is the level",
    );
}

#[test]
fn average_rms_and_integral_over_a_window_match_the_exact_values() {
    let text = "rc
V1 in 0 PULSE(0 1 0 1p 1p 1 2)
R1 in out 1k
C1 out 0 1u
.tran 2u 6m
.meas tran q integ v(out) from=0 to=3m
.meas tran mean avg v(out) from=0 to=3m
.meas tran rms rms v(out) from=0 to=3m
";
    let o = outcomes(text);
    let tau = 1e-3;
    let t = 3.0_f64;
    // integral of 1 - e^-x over 0..3 tau; trapezoid error of the accepted steps is second order.
    let q = tau * (t - (1.0 - (-t).exp()));
    close(value(&o, "q"), q, 2e-3, "integral");
    close(value(&o, "mean"), q / 3e-3, 2e-3, "mean");
    // mean of (1 - e^-x)^2 = 1 - 2 (1 - e^-t)/t + (1 - e^-2t)/(2t)
    let ms = 1.0 - 2.0 * (1.0 - (-t).exp()) / t + (1.0 - (-2.0 * t).exp()) / (2.0 * t);
    close(value(&o, "rms"), ms.sqrt(), 2e-3, "rms");
}

#[test]
fn a_sine_has_rms_peak_and_zero_mean() {
    let text = "sine
V1 in 0 SIN(0 2 1k)
R1 in 0 1k
.tran 1u 5m
.meas tran vrms rms v(in) from=0 to=5m
.meas tran vpp pp v(in)
.meas tran vavg avg v(in) from=0 to=5m
.meas tran tsecond when v(in)=1 rise=2
";
    let o = outcomes(text);
    close(
        value(&o, "vrms"),
        2.0 / 2f64.sqrt(),
        1e-4,
        "rms of a 2 V sine",
    );
    close(value(&o, "vpp"), 4.0, 1e-3, "peak to peak");
    assert!(value(&o, "vavg").abs() < 1e-4, "mean of whole periods");
    // 2 sin(2 pi 1k t) = 1 first at 1/12 ms going up, and again one period later.
    close(
        value(&o, "tsecond"),
        1e-3 + 1.0 / 12e3,
        1e-3,
        "second rising crossing of 1 V",
    );
}

#[test]
fn rc_low_pass_corner_gain_and_phase() {
    let text = "lp
V1 in 0 AC 1
R1 in out 1k
C1 out 0 1u
.ac dec 400 1 100k
.meas ac fc when db(v(out))=-3.0102999566398 fall=1
.meas ac fphase when ph(v(out))=-45 fall=1
.meas ac gain find db(v(out)) at=159.15494309189535
.meas ac top max mag(v(out))
.meas ac bw trig mag(v(out)) val=0.5 fall=1 targ mag(v(out)) val=0.1 fall=1
";
    let o = outcomes(text);
    let fc = 1.0 / (2.0 * std::f64::consts::PI * 1e3 * 1e-6);
    // 400 points per decade: linear interpolation of a smooth curve between neighbours 0.58 % apart.
    close(value(&o, "fc"), fc, 2e-4, "-3 dB frequency");
    close(value(&o, "fphase"), fc, 2e-4, "-45 degree frequency");
    assert!(
        (value(&o, "gain") + 3.0102999566).abs() < 2e-3,
        "gain at fc in dB"
    );
    close(
        value(&o, "top"),
        1.0 / (1.0 + (1.0 / fc).powi(2)).sqrt(),
        1e-9,
        "gain at 1 Hz",
    );
    // |H| = 0.5 at f = fc sqrt(3); |H| = 0.1 at f = fc sqrt(99).
    close(
        value(&o, "bw"),
        fc * (99f64.sqrt() - 3f64.sqrt()),
        1e-3,
        "distance between two gains",
    );
}

#[test]
fn series_rlc_resonance_and_bandwidth_follow_the_textbook_values() {
    // The output is the voltage across R: a band-pass with f0 = 1/(2 pi sqrt(LC)) and a -3 dB
    // bandwidth R / (2 pi L), whatever the Q.
    let text = "rlc
V1 in 0 AC 1
L1 in a 1m
C1 a out 1u
R1 out 0 10
.ac dec 1000 100 1meg
.meas ac f0 when ph(v(out))=0 fall=1
.meas ac peak max mag(v(out))
.meas ac bw trig mag(v(out)) val=0.7071067811865476 rise=1 targ mag(v(out)) val=0.7071067811865476 fall=1
";
    let o = outcomes(text);
    let f0 = 1.0 / (2.0 * std::f64::consts::PI * (1e-3f64 * 1e-6).sqrt());
    close(
        value(&o, "f0"),
        f0,
        1e-3,
        "resonant frequency from the zero phase",
    );
    close(
        value(&o, "peak"),
        1.0,
        1e-3,
        "gain at resonance is 1 across R",
    );
    close(
        value(&o, "bw"),
        10.0 / (2.0 * std::f64::consts::PI * 1e-3),
        5e-3,
        "bandwidth",
    );
}

#[test]
fn dc_sweeps_measure_the_same_going_up_or_down() {
    for sweep in [".dc V1 0 10 0.5", ".dc V1 10 0 0.5"] {
        let text = format!(
            "div\nV1 in 0 0\nR1 in out 3k\nR2 out 0 1k\n{sweep}\n.meas dc half find v(out) at=4\n.meas dc top max v(out)\n.meas dc slope_in when v(out)=1 rise=1\n.meas dc slope_in_fall when v(out)=1 fall=1\n"
        );
        let o = outcomes(&text);
        close(value(&o, "half"), 1.0, 1e-9, "a quarter of 4 V");
        close(value(&o, "top"), 2.5, 1e-9, "a quarter of 10 V");
        // Ascending sweep: v(out) rises through 1 V at 4 V in. Descending: it falls there, and the
        // measurement runs along the reversed axis, so the same card sees a rising edge.
        close(value(&o, "slope_in"), 4.0, 1e-9, "input that gives 1 V out");
        assert!(failure(&o, "slope_in_fall").contains("has only 0 falling crossing(s)"));
    }
}

#[test]
fn a_measurement_that_cannot_be_taken_says_why() {
    let text = "rc
V1 in 0 PULSE(0 1 0 1p 1p 1 2)
R1 in out 1k
C1 out 0 1u
.tran 2u 1m
.meas tran never when v(out)=5 rise=1
.meas tran nosig max v(nothere)
.meas tran outside find v(out) at=2
.meas tran wide integ v(out) from=0 to=2
.meas tran second when v(out)=0.5 rise=2
.meas ac only_ac max mag(v(out))
";
    let o = outcomes(text);
    assert!(
        failure(&o, "never").contains("has only 0 rising crossing(s) of 5"),
        "{}",
        failure(&o, "never")
    );
    assert!(failure(&o, "nosig").contains("no signal V(nothere)"));
    assert!(failure(&o, "outside").contains("outside the swept range"));
    assert!(failure(&o, "wide").contains("outside the swept range"));
    assert!(failure(&o, "second").contains("number 2 was asked for"));
    // A card for another analysis is not evaluated here at all.
    assert!(o.iter().all(|m| m.name != "only_ac"));
}

#[test]
fn op_and_noise_results_are_not_measured() {
    let n = parse("div\nV1 in 0 1\nR1 in 0 1k\n.op\n.meas vmax max v(in)\n");
    let r = run("div\nV1 in 0 1\nR1 in 0 1k\n.op\n");
    assert!(measure(&n, &r).is_empty());
}

#[test]
fn cards_round_trip_through_the_writer_and_the_reader() {
    let n = parse(RC_STEP);
    let text = n.to_string();
    let again = parse(&text);
    assert_eq!(again.measures, n.measures, "written as:\n{text}");
    assert_eq!(n.measures.len(), 6);
}

#[test]
fn bad_cards_are_errors_with_a_line_number() {
    for (card, expect) in [
        (".meas tran m max", "needs a signal"),
        (".meas tran m max v(a,b)", "only one node"),
        (".meas tran m max 3", "not a signal"),
        (".meas tran m median v(in)", "not a measurement"),
        (".meas tran m find v(in)", "needs AT= or WHEN"),
        (".meas tran m find v(in) at=1m extra", "follows AT="),
        (".meas tran m when v(in)=1 rise=0", "whole number"),
        (".meas tran m when v(in)=1 rise=1.5", "whole number"),
        (".meas tran m trig v(in) val=1 rise=1", "TARG"),
        (".meas tran m max v(in) from=2 to=1", "TO must be greater"),
        (".meas tran m max v(in) bogus", "not understood"),
        (".meas op m max v(in)", "results"),
        (".meas", "expected"),
    ] {
        let text = format!("t\nV1 in 0 1\nR1 in 0 1k\n{card}\n.op\n");
        match circuito_spice::parse(&text) {
            Ok(_) => panic!("`{card}` should not parse"),
            Err(e) => {
                assert_eq!(e.line, 4, "{card}");
                assert!(e.message.contains(expect), "`{card}`: {}", e.message);
            }
        }
    }
    let twice = "t\nV1 in 0 1\nR1 in 0 1k\n.meas tran a max v(in)\n.meas ac A max v(in)\n.op\n";
    assert!(
        circuito_spice::parse(twice).is_err(),
        "names are unique ignoring case"
    );
}

#[test]
fn spaces_around_equals_are_accepted() {
    let n = parse("t\nV1 in 0 1\nR1 in 0 1k\n.meas tran m when v(in) = 0.5 rise = 1\n.op\n");
    assert_eq!(n.measures.len(), 1);
}

#[test]
fn hostile_cards_never_panic() {
    let words = [
        ".meas",
        "tran",
        "ac",
        "dc",
        "m",
        "max",
        "find",
        "when",
        "trig",
        "targ",
        "v(in)",
        "i(R1)",
        "db(v(in))",
        "mag(",
        "=",
        "val=",
        "at=1e999",
        "rise=",
        "cross=4294967296",
        "from=nan",
        "to=-1",
        "(",
        ")",
        "\u{1F600}",
    ];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..3000 {
        let n = 1 + (next() % 8) as usize;
        let card: Vec<&str> = (0..n)
            .map(|_| words[(next() % words.len() as u64) as usize])
            .collect();
        let text = format!("t\nV1 in 0 1\nR1 in 0 1k\n{}\n.op\n", card.join(" "));
        let _ = circuito_spice::parse(&text);
    }
}
