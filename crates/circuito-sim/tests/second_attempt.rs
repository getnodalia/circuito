// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A transient that fails is tried once more, carefully: equilibrated equations and at least 100
//! Newton iterations per time point, which is the floor ngspice puts under ITL4. ADI's
//! TransImpedanceAmp example needs it above 25 degrees.

mod common;
use common::*;

use circuito_sim::Options;

#[test]
fn a_point_that_needs_more_iterations_than_itl4_is_tried_again_and_the_result_says_so() {
    // The source jumps from 0 to 5 V at 5 us with no rise time, so the diode has to climb to its
    // forward drop inside one time point however small the step is: three iterations are never
    // enough.
    let text = "clamp\nB1 in 0 V={time > 5u ? 5 : 0}\nR1 in out 1\nD1 out 0 DM\n.model DM D\n\
                .tran 1u 10u\n";
    let normal = run_with(text, &Options::default()).unwrap();
    let starved = run_with(
        text,
        &Options {
            itl4: 3,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(
        starved
            .info
            .warnings
            .iter()
            .any(|w| w.contains("iterations")),
        "{:?}",
        starved.info.warnings
    );
    assert!(normal
        .info
        .warnings
        .iter()
        .all(|w| !w.contains("iterations")));
    let last = |r: &circuito_sim::AnalysisResult| *col(&r.table, "V(out)").last().unwrap();
    assert_close(last(&starved), last(&normal), 1e-3, 0.0, "V(out)");
}
