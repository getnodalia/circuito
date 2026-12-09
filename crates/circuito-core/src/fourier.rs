// SPDX-License-Identifier: MIT OR Apache-2.0
//! `.four`: the Fourier components of the last period of a transient result.
//!
//! ```text
//! .four FREQ [HARMONICS] V(node) [I(element) ...]
//! ```
//!
//! The simulator evaluates it on a `.tran` result (`circuito_sim::fourier`). `HARMONICS` is how
//! many components are reported besides the DC one (9 when omitted, at most 100).

use std::fmt;

use crate::measure::Expr;
use crate::value::format_value;

/// Components reported when the card gives no count.
pub const DEFAULT_HARMONICS: u32 = 9;
/// Most components one card may ask for.
pub const MAX_HARMONICS: u32 = 100;
/// Most signals one card may list.
pub const MAX_FOUR_SIGNALS: usize = 32;
/// Most `.four` cards one netlist may hold.
pub const MAX_FOURS: usize = 16;

/// One `.four` card.
#[derive(Debug, Clone, PartialEq)]
pub struct Four {
    /// The fundamental frequency, hertz.
    pub frequency: f64,
    /// How many harmonics (the fundamental is the first).
    pub harmonics: u32,
    /// The signals, `V(node)` or `I(element)` as written.
    pub signals: Vec<String>,
}

impl Four {
    /// Check the card.
    ///
    /// # Errors
    /// What is wrong with it.
    pub fn validate(&self) -> Result<(), String> {
        if !self.frequency.is_finite() || self.frequency <= 0.0 {
            return Err("the fundamental frequency must be a positive number".into());
        }
        if self.harmonics == 0 || self.harmonics > MAX_HARMONICS {
            return Err(format!(
                "the number of harmonics must be from 1 to {MAX_HARMONICS}"
            ));
        }
        if self.signals.is_empty() {
            return Err("list at least one signal, like V(out)".into());
        }
        if self.signals.len() > MAX_FOUR_SIGNALS {
            return Err(format!("at most {MAX_FOUR_SIGNALS} signals per card"));
        }
        for s in &self.signals {
            Expr::parse(s)?;
        }
        Ok(())
    }
}

impl fmt::Display for Four {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            ".four {} {}",
            format_value(self.frequency),
            self.harmonics
        )?;
        for s in &self.signals {
            write!(f, " {s}")?;
        }
        Ok(())
    }
}
