// SPDX-License-Identifier: MIT OR Apache-2.0
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
//! Circuito's circuit simulator: modified nodal analysis with Newton-Raphson, DC operating point
//! and sweep, small-signal AC and transient analyses.
//!
//! See the README for what is modelled, the references each model was checked against and the
//! known limits.

mod analysis;
mod compile;
pub mod devices;
mod engine;
mod error;
mod fourier;
mod linear;
mod measure;
mod options;
mod pz;
mod result;
mod sparse;
mod stats;

pub use analysis::{
    ac_frequencies, combine_steps, simulate, simulate_all, simulate_steps, StepRun, MAX_SAMPLES,
};
pub use compile::MAX_UNKNOWNS;
pub use error::SimError;
pub use fourier::{fourier, FourierOutcome, FourierSeries, Harmonic};
pub use measure::{measure, MeasureOutcome};
pub use options::{Control, Integration, Options};
pub use result::{AnalysisResult, Kind, RunInfo, Signal, Table, Unit, Values};
pub use stats::{measure_statistics, point_statistics, Statistics};
