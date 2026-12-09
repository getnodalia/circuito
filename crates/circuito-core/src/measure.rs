// SPDX-License-Identifier: MIT OR Apache-2.0
//! `.meas`: named numbers taken from the result of an analysis (a peak, an average, a delay, the
//! frequency where a gain falls to -3 dB).
//!
//! This module only describes the cards and writes them back. The simulator evaluates them
//! (`circuito_sim::measure`). The grammar is the common SPICE one:
//!
//! ```text
//! .meas [tran|ac|dc] NAME  MAX|MIN|PP|AVG|RMS|INTEG expr [FROM=x] [TO=y]
//! .meas [tran|ac|dc] NAME  FIND expr AT=x
//! .meas [tran|ac|dc] NAME  FIND expr WHEN expr2=level [RISE=n|FALL=n|CROSS=n]
//! .meas [tran|ac|dc] NAME  WHEN expr2=level [RISE=n|FALL=n|CROSS=n]
//! .meas [tran|ac|dc] NAME  TRIG expr VAL=a [RISE|FALL|CROSS=n] TARG expr VAL=b [RISE|FALL|CROSS=n]
//! ```
//!
//! An `expr` is `V(node)` or `I(element)`, optionally inside `mag( )`, `db( )`, `ph( )`, `re( )`
//! or `im( )`.

use std::fmt;

use crate::value::format_value;

/// Most `.meas` cards one netlist may hold.
pub const MAX_MEASURES: usize = 256;

/// Largest crossing count (`RISE=n`) a card may ask for.
pub const MAX_CROSSING: u32 = 1_000_000;

/// Which analysis a measurement reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasureOn {
    /// A `.dc` sweep.
    Dc,
    /// An `.ac` sweep.
    Ac,
    /// A `.tran` run.
    Tran,
}

impl MeasureOn {
    /// The word on the card.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            MeasureOn::Dc => "dc",
            MeasureOn::Ac => "ac",
            MeasureOn::Tran => "tran",
        }
    }
}

/// How a (possibly complex) signal is turned into the real numbers a measurement reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The signal as it is: the value of a real signal, the magnitude of a phasor.
    Plain,
    /// The real part.
    Re,
    /// The imaginary part.
    Im,
    /// The magnitude.
    Mag,
    /// The magnitude in decibels, `20 log10 |x|`.
    Db,
    /// The phase in degrees.
    Ph,
}

/// A signal and how to look at it, e.g. `db(V(out))`.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    /// How to view it.
    pub view: View,
    /// `V(node)` or `I(element)`, as written.
    pub signal: String,
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.view {
            View::Plain => f.write_str(&self.signal),
            View::Re => write!(f, "re({})", self.signal),
            View::Im => write!(f, "im({})", self.signal),
            View::Mag => write!(f, "mag({})", self.signal),
            View::Db => write!(f, "db({})", self.signal),
            View::Ph => write!(f, "ph({})", self.signal),
        }
    }
}

impl Expr {
    /// Read `V(out)`, `I(R1)`, `db(V(out))` and the like.
    ///
    /// # Errors
    /// What is wrong with the text.
    pub fn parse(text: &str) -> Result<Expr, String> {
        let t = text.trim();
        let lower = t.to_ascii_lowercase();
        for (word, view) in [
            ("re(", View::Re),
            ("im(", View::Im),
            ("mag(", View::Mag),
            ("db(", View::Db),
            ("ph(", View::Ph),
        ] {
            if lower.starts_with(word) {
                let Some(inner) = t.get(word.len()..).and_then(|r| r.strip_suffix(')')) else {
                    return Err(format!("`{t}`: missing the closing parenthesis"));
                };
                let signal = signal_name(inner)?;
                return Ok(Expr { view, signal });
            }
        }
        Ok(Expr {
            view: View::Plain,
            signal: signal_name(t)?,
        })
    }
}

/// `V(node)` or `I(element)`; the case of the inside is kept.
fn signal_name(t: &str) -> Result<String, String> {
    let t = t.trim();
    let bad = || {
        format!("`{t}` is not a signal: write V(node) or I(element), inside mag( ), db( ), ph( ), re( ) or im( ) if you want")
    };
    let Some(open) = t.find('(') else {
        return Err(bad());
    };
    let Some(inner) = t.get(open + 1..).and_then(|r| r.strip_suffix(')')) else {
        return Err(bad());
    };
    let kind = t.get(..open).unwrap_or("");
    if !(kind.eq_ignore_ascii_case("v") || kind.eq_ignore_ascii_case("i")) {
        return Err(bad());
    }
    if inner.is_empty() || inner.contains([',', '(', ')', '=', ' ']) {
        return Err(format!(
            "`{t}`: only one node or element name is supported (V(a,b) is not: measure the difference with a part of your own)"
        ));
    }
    Ok(format!("{}({inner})", kind.to_ascii_uppercase()))
}

/// Which edge of a signal counts as a crossing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Going up through the level.
    Rise,
    /// Going down through the level.
    Fall,
    /// Either way.
    Cross,
}

impl Edge {
    /// The word on the card.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Edge::Rise => "rise",
            Edge::Fall => "fall",
            Edge::Cross => "cross",
        }
    }
}

/// The `n`th time a signal passes through a level.
#[derive(Debug, Clone, PartialEq)]
pub struct Crossing {
    /// The signal.
    pub expr: Expr,
    /// The level.
    pub level: f64,
    /// Which edges count.
    pub edge: Edge,
    /// Which one (1 is the first).
    pub n: u32,
}

/// A reduction over a window of the axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    /// The largest value.
    Max,
    /// The smallest value.
    Min,
    /// Largest minus smallest.
    Pp,
    /// The mean over the window: the integral divided by its width.
    Avg,
    /// The root of the mean of the square over the window.
    Rms,
    /// The integral.
    Integ,
}

impl Func {
    /// The word on the card.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Func::Max => "max",
            Func::Min => "min",
            Func::Pp => "pp",
            Func::Avg => "avg",
            Func::Rms => "rms",
            Func::Integ => "integ",
        }
    }
}

/// What a measurement computes.
#[derive(Debug, Clone, PartialEq)]
pub enum Spec {
    /// A reduction over `[from, to]` (the whole axis when absent).
    Stat {
        /// The reduction.
        func: Func,
        /// The signal.
        expr: Expr,
        /// Window start, in axis units.
        from: Option<f64>,
        /// Window end, in axis units.
        to: Option<f64>,
    },
    /// The value of a signal at one axis position.
    FindAt {
        /// The signal.
        expr: Expr,
        /// The position.
        at: f64,
    },
    /// The value of a signal where another one crosses a level.
    FindWhen {
        /// The signal to read.
        expr: Expr,
        /// The crossing that picks the position.
        when: Crossing,
    },
    /// The axis position of a crossing.
    When(Crossing),
    /// The axis distance from one crossing to another.
    TrigTarg {
        /// The start.
        trig: Crossing,
        /// The end.
        targ: Crossing,
    },
}

/// One `.meas` card.
#[derive(Debug, Clone, PartialEq)]
pub struct Measure {
    /// The name the result is listed under (kept as written, unique ignoring case).
    pub name: String,
    /// The analysis it reads (every `.dc`, `.ac` and `.tran` result when absent).
    pub on: Option<MeasureOn>,
    /// What to compute.
    pub spec: Spec,
}

impl Measure {
    /// Check the card.
    ///
    /// # Errors
    /// What is wrong, naming the measurement.
    pub fn validate(&self) -> Result<(), String> {
        let who = &self.name;
        if self.name.is_empty()
            || self.name.len() > 128
            || self
                .name
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || "(),=;{}\"'".contains(c))
        {
            return Err(format!("`{who}` is not a valid measurement name"));
        }
        let finite = |label: &str, x: f64| {
            if x.is_finite() {
                Ok(())
            } else {
                Err(format!("{who}: {label} must be a finite number"))
            }
        };
        let crossing = |c: &Crossing| {
            finite("the level", c.level)?;
            if c.n == 0 || c.n > MAX_CROSSING {
                return Err(format!(
                    "{who}: the crossing number must be between 1 and {MAX_CROSSING}"
                ));
            }
            Ok(())
        };
        match &self.spec {
            Spec::Stat { from, to, .. } => {
                if let Some(x) = from {
                    finite("FROM", *x)?;
                }
                if let Some(x) = to {
                    finite("TO", *x)?;
                }
                if let (Some(a), Some(b)) = (from, to) {
                    if b <= a {
                        return Err(format!("{who}: TO must be greater than FROM"));
                    }
                }
                Ok(())
            }
            Spec::FindAt { at, .. } => finite("AT", *at),
            Spec::FindWhen { when, .. } | Spec::When(when) => crossing(when),
            Spec::TrigTarg { trig, targ } => {
                crossing(trig)?;
                crossing(targ)
            }
        }
    }
}

fn write_crossing(f: &mut fmt::Formatter<'_>, c: &Crossing) -> fmt::Result {
    write!(
        f,
        "{}={} {}={}",
        c.expr,
        format_value(c.level),
        c.edge.word(),
        c.n
    )
}

fn write_trig(f: &mut fmt::Formatter<'_>, word: &str, c: &Crossing) -> fmt::Result {
    write!(
        f,
        " {word} {} val={} {}={}",
        c.expr,
        format_value(c.level),
        c.edge.word(),
        c.n
    )
}

impl fmt::Display for Measure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(".meas")?;
        if let Some(on) = self.on {
            write!(f, " {}", on.word())?;
        }
        write!(f, " {}", self.name)?;
        match &self.spec {
            Spec::Stat {
                func,
                expr,
                from,
                to,
            } => {
                write!(f, " {} {expr}", func.word())?;
                if let Some(x) = from {
                    write!(f, " from={}", format_value(*x))?;
                }
                if let Some(x) = to {
                    write!(f, " to={}", format_value(*x))?;
                }
                Ok(())
            }
            Spec::FindAt { expr, at } => write!(f, " find {expr} at={}", format_value(*at)),
            Spec::FindWhen { expr, when } => {
                write!(f, " find {expr} when ")?;
                write_crossing(f, when)
            }
            Spec::When(when) => {
                f.write_str(" when ")?;
                write_crossing(f, when)
            }
            Spec::TrigTarg { trig, targ } => {
                write_trig(f, "trig", trig)?;
                write_trig(f, "targ", targ)
            }
        }
    }
}
