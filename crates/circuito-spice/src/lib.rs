// SPDX-License-Identifier: MIT OR Apache-2.0
//! Circuito's SPICE netlist reader and writer.
//!
//! [`parse`] reads text into a [`circuito_core::netlist::Netlist`]; [`write`] prints one back so
//! that reading it again gives an equal netlist. Errors carry line numbers. [`parse`] never opens
//! a file and rejects `.include` and `.lib`; [`parse_with`] fills them in through a loader the
//! caller supplies.

pub mod expr;
mod include;
mod parser;
mod poly;
mod res;
mod writer;

pub use include::{parse_with, Loader, MAX_DEPTH, MAX_INCLUDES};
pub use parser::{parse, ParseError, Parsed, Warning, MAX_INPUT_BYTES, MAX_LINE_BYTES};
pub use writer::write;
