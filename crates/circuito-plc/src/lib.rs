// SPDX-License-Identifier: MIT OR Apache-2.0
//! Circuito's PLC engine: IEC 61131-3 Structured Text run in a deterministic scan cycle.
//!
//! What it is: a simulator for controller logic. A program is read with [`parse`], loaded with
//! [`Plc::new`] and run one scan at a time with [`Plc::scan`]; inputs are set from outside with
//! [`Plc::set_input`] and outputs read with [`Plc::get`]. Time is the simulated clock of the scan
//! cycle (the first scan is at 0, every later one a fixed period after the last), so a run is
//! reproducible to the bit and independent of the speed of the machine.
//!
//! What it is not: it drives no hardware, speaks no fieldbus and makes no claim of conformance
//! with IEC 61131-3. The supported subset is listed in the crate README.

mod ast;
mod exec;
mod fb;
mod lex;
mod ops;
mod parse;
mod trace;
mod value;

pub use ast::Class;
pub use exec::{Plc, VarInfo, MAX_STEPS};
pub use lex::MAX_SOURCE;
pub use parse::parse;
pub use trace::{parse_duration_us, parse_inputs, run, Run, TraceError, MAX_CELLS};
pub use value::{Ty, Value};

/// A problem in a program, with the line it was found on (0 when there is no line).
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub line: usize,
    pub message: String,
}

impl Error {
    pub(crate) fn new(line: usize, message: impl Into<String>) -> Error {
        Error {
            line,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for Error {}
