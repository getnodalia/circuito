// SPDX-License-Identifier: MIT OR Apache-2.0
//! Parameter expressions: `{2*pi*f0}`, `{sqrt(a^2 + b^2)}`, `{r1 || r2}` is not supported.
//!
//! Grammar: `+ - * / ^ **` (power is right-associative and binds tighter than unary minus on its
//! left), parentheses, numbers with SI suffixes, parameter names (case-insensitive), the constant
//! `pi`, and the functions `sqrt abs exp ln log log10 sin cos tan asin acos atan atan2 sinh cosh
//! tanh min max pow floor ceil`. Nesting depth, length and result are bounded.
//!
//! Random values for Monte Carlo and corner runs, reproducible by construction: `flat(x)` is
//! uniform in [-x, x], `gauss(s)` is normal with standard deviation s, `mc(x, tol)` is
//! `x * (1 + flat(tol))` and `wc(x, tol)` is `x * (1 ± tol)`. They read the parameter `run`
//! (required, a whole number: 0 is the nominal circuit, every value from 1 draws again) and the
//! optional `seed`; the draw is a hash of seed, run and the call's position in the netlist, so the
//! same netlist and the same run always give the same numbers, whatever the order of evaluation.
//! `wc` takes its sign from bit `n` of `run - 1` for the n-th `wc` call, so `run` from 1 to 2^n
//! visits every corner of n tolerances.

use circuito_core::value::parse_value;
use std::cell::Cell;
use std::collections::BTreeMap;

/// Counters of the random calls evaluated while one netlist is read: a draw depends on which call
/// of the text it is, so equal text always draws equal numbers.
#[derive(Debug, Default)]
pub struct Sites {
    random: Cell<u32>,
    corner: Cell<u32>,
}

/// Most random calls in one netlist, and most `wc` calls (2^30 corners is already far beyond the
/// values a `.step` may run).
const MAX_RANDOM_SITES: u32 = 1_000_000;
const MAX_CORNER_SITES: u32 = 30;

const MAX_LEN: usize = 4096;
const MAX_DEPTH: usize = 64;

/// Evaluate `text` with the given parameters (keys upper case).
///
/// # Errors
/// A message naming what is wrong: unknown name, bad number, arity, non-finite result.
pub fn evaluate(text: &str, params: &BTreeMap<String, f64>, sites: &Sites) -> Result<f64, String> {
    if text.len() > MAX_LEN {
        return Err(format!("expression is longer than {MAX_LEN} characters"));
    }
    let mut p = Parser {
        s: text.as_bytes(),
        pos: 0,
        params,
        sites,
        depth: 0,
        dead: false,
        src: text,
    };
    let v = p.expr()?;
    p.ws();
    if p.pos < p.s.len() {
        return Err(format!(
            "unexpected `{}` in expression `{}`",
            p.rest(),
            text.trim()
        ));
    }
    if !v.is_finite() {
        return Err(format!(
            "expression `{}` is not a finite number (division by zero or overflow?)",
            text.trim()
        ));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
    params: &'a BTreeMap<String, f64>,
    sites: &'a Sites,
    depth: usize,
    /// Reading a branch that `IF`, `&` or `|` does not take: it must parse, but a division by
    /// zero or a domain error in it is not one.
    dead: bool,
    src: &'a str,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }
    fn rest(&self) -> String {
        self.src
            .get(self.pos..)
            .unwrap_or("")
            .chars()
            .take(12)
            .collect()
    }
    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            Err("expression is nested too deeply".to_string())
        } else {
            Ok(())
        }
    }

    /// Eat `op` if it is next.
    fn eat(&mut self, op: &str) -> bool {
        self.ws();
        let found = self
            .s
            .get(self.pos..)
            .is_some_and(|r| r.starts_with(op.as_bytes()));
        if found {
            self.pos += op.len();
        }
        found
    }

    /// Read with `read`, as a branch not taken when `dead`.
    fn branch(
        &mut self,
        dead: bool,
        read: fn(&mut Self) -> Result<f64, String>,
    ) -> Result<f64, String> {
        let outer = self.dead;
        self.dead |= dead;
        let v = read(self);
        self.dead = outer;
        v
    }

    fn expr(&mut self) -> Result<f64, String> {
        self.enter()?;
        let mut v = self.and()?;
        while self.eat("||") || self.eat("|") {
            let r = self.branch(v != 0.0, Self::and)?;
            v = flag(v != 0.0 || r != 0.0);
        }
        self.depth -= 1;
        Ok(v)
    }

    fn and(&mut self) -> Result<f64, String> {
        let mut v = self.equality()?;
        while self.eat("&&") || self.eat("&") {
            let r = self.branch(v == 0.0, Self::equality)?;
            v = flag(v != 0.0 && r != 0.0);
        }
        Ok(v)
    }

    fn equality(&mut self) -> Result<f64, String> {
        let mut v = self.relation()?;
        loop {
            if self.eat("==") {
                v = flag(v == self.relation()?);
            } else if self.eat("!=") || self.eat("<>") {
                v = flag(v != self.relation()?);
            } else {
                return Ok(v);
            }
        }
    }

    fn relation(&mut self) -> Result<f64, String> {
        let mut v = self.sum()?;
        loop {
            if self.eat("<=") {
                v = flag(v <= self.sum()?);
            } else if self.eat(">=") {
                v = flag(v >= self.sum()?);
            } else if !self.s.get(self.pos..).is_some_and(|r| r.starts_with(b"<>")) && self.eat("<")
            {
                v = flag(v < self.sum()?);
            } else if self.eat(">") {
                v = flag(v > self.sum()?);
            } else {
                return Ok(v);
            }
        }
    }

    fn sum(&mut self) -> Result<f64, String> {
        let mut v = self.term()?;
        loop {
            self.ws();
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    v += self.term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    v -= self.term()?;
                }
                _ => break,
            }
        }
        Ok(v)
    }

    fn term(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            self.ws();
            match self.peek() {
                Some(b'*') if self.s.get(self.pos + 1) != Some(&b'*') => {
                    self.pos += 1;
                    v *= self.unary()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let d = self.unary()?;
                    if d == 0.0 && !self.dead {
                        return Err("division by zero in expression".to_string());
                    }
                    v /= d;
                }
                _ => break,
            }
        }
        Ok(v)
    }

    fn unary(&mut self) -> Result<f64, String> {
        self.ws();
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                self.enter()?;
                let v = self.unary()?;
                self.depth -= 1;
                Ok(-v)
            }
            Some(b'+') => {
                self.pos += 1;
                self.enter()?;
                let v = self.unary()?;
                self.depth -= 1;
                Ok(v)
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<f64, String> {
        let base = self.atom()?;
        self.ws();
        let is_pow = match (self.peek(), self.s.get(self.pos + 1)) {
            (Some(b'^'), _) => {
                self.pos += 1;
                true
            }
            (Some(b'*'), Some(b'*')) => {
                self.pos += 2;
                true
            }
            _ => false,
        };
        if is_pow {
            self.enter()?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(base.powf(e));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<f64, String> {
        self.ws();
        match self.peek() {
            Some(b'(') => {
                self.pos += 1;
                let v = self.expr()?;
                self.ws();
                if self.peek() != Some(b')') {
                    return Err("missing `)` in expression".to_string());
                }
                self.pos += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => self.number(),
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => self.name(),
            Some(_) => Err(format!(
                "unexpected `{}` in expression `{}`",
                self.rest(),
                self.src.trim()
            )),
            None => Err(format!("expression `{}` ends too early", self.src.trim())),
        }
    }

    fn number(&mut self) -> Result<f64, String> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == b'.') {
            self.pos += 1;
        }
        // Exponent only when followed by digits (so `2e` is a suffix error, `1e-3` is a number).
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mut j = self.pos + 1;
            if matches!(self.s.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            if self.s.get(j).is_some_and(u8::is_ascii_digit) {
                while self.s.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                self.pos = j;
            }
        }
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let tok = self.src.get(start..self.pos).unwrap_or("");
        parse_value(tok).map_err(|e| e.to_string())
    }

    /// `flat`, `gauss`, `mc` and `wc`: see the module documentation.
    fn random(&self, name: &str, a: &[f64]) -> Result<f64, String> {
        let lower = name.to_lowercase();
        let want = if matches!(name, "FLAT" | "GAUSS") {
            1
        } else {
            2
        };
        if a.len() != want {
            return Err(format!("{lower} takes {want} argument(s), got {}", a.len()));
        }
        let whole = |key: &str| -> Result<Option<u64>, String> {
            match self.params.get(key) {
                None => Ok(None),
                Some(v) if v.is_finite() && *v >= 0.0 && v.fract() == 0.0 && *v < 9.0e15 => {
                    // Checked to be a whole number in range just above.
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    Ok(Some(*v as u64))
                }
                Some(v) => Err(format!(
                    "{lower}: the parameter {} must be a whole number of at least 0, not {v}",
                    key.to_lowercase()
                )),
            }
        };
        let Some(run) = whole("RUN")? else {
            return Err(format!(
                "{lower} needs `.param run=0` (0 is the nominal circuit); step it with `.step param run 1 N 1` so every run is reproducible"
            ));
        };
        let seed = whole("SEED")?.unwrap_or(0);
        let x = a.first().copied().unwrap_or(0.0);
        let y = a.get(1).copied().unwrap_or(0.0);
        let site = self.sites.random.get();
        if site >= MAX_RANDOM_SITES {
            return Err(format!(
                "more than {MAX_RANDOM_SITES} random values in one netlist"
            ));
        }
        self.sites.random.set(site + 1);
        let tol = |t: f64| -> Result<f64, String> {
            if t.is_finite() && t >= 0.0 {
                Ok(t)
            } else {
                Err(format!(
                    "{lower}: the tolerance must be zero or positive, not {t}"
                ))
            }
        };
        match name {
            "FLAT" => Ok(if run == 0 {
                0.0
            } else {
                x * flat(seed, run, site, 0)
            }),
            "GAUSS" => {
                let sigma = tol(x)?;
                if run == 0 {
                    return Ok(0.0);
                }
                let u1 = 1.0 - unit(seed, run, site, 0);
                let u2 = unit(seed, run, site, 1);
                Ok(sigma * (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos())
            }
            "MC" => {
                let t = tol(y)?;
                Ok(if run == 0 {
                    x
                } else {
                    x * (1.0 + t * flat(seed, run, site, 0))
                })
            }
            _ => {
                let t = tol(y)?;
                let bit = self.sites.corner.get();
                if bit >= MAX_CORNER_SITES {
                    return Err(format!(
                        "more than {MAX_CORNER_SITES} wc() calls in one netlist"
                    ));
                }
                self.sites.corner.set(bit + 1);
                if run == 0 {
                    return Ok(x);
                }
                let sign = if ((run - 1) >> bit) & 1 == 1 {
                    1.0
                } else {
                    -1.0
                };
                Ok(x * (1.0 + sign * t))
            }
        }
    }

    /// `IF(condition, then, else)`, after its `(`.
    fn choose(&mut self) -> Result<f64, String> {
        let wrong = || "if takes 3 argument(s): condition, then, else".to_string();
        let c = self.expr()? != 0.0;
        if !self.eat(",") {
            return Err(wrong());
        }
        let a = self.branch(!c, Self::expr)?;
        if !self.eat(",") {
            return Err(wrong());
        }
        let b = self.branch(c, Self::expr)?;
        if !self.eat(")") {
            return Err(wrong());
        }
        Ok(if c { a } else { b })
    }

    fn name(&mut self) -> Result<f64, String> {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            self.pos += 1;
        }
        let name = self.src.get(start..self.pos).unwrap_or("").to_uppercase();
        self.ws();
        if self.peek() == Some(b'(') {
            self.pos += 1;
            if name == "IF" {
                return self.choose();
            }
            let mut args = Vec::new();
            self.ws();
            if self.peek() == Some(b')') {
                self.pos += 1;
            } else {
                loop {
                    args.push(self.expr()?);
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b')') => {
                            self.pos += 1;
                            break;
                        }
                        _ => {
                            return Err(format!(
                                "missing `)` after the arguments of `{}`",
                                name.to_lowercase()
                            ))
                        }
                    }
                    if args.len() > 16 {
                        return Err("too many function arguments".into());
                    }
                }
            }
            if matches!(name.as_str(), "FLAT" | "GAUSS" | "MC" | "WC") {
                return self.random(&name, &args);
            }
            return match call(&name, &args) {
                Err(_) if self.dead => Ok(0.0),
                v => v,
            };
        }
        if let Some(v) = self.params.get(&name) {
            return Ok(*v);
        }
        if name == "PI" {
            return Ok(std::f64::consts::PI);
        }
        Err(format!(
            "unknown parameter `{}` (define it with .param before use)",
            name.to_lowercase()
        ))
    }
}

/// 1 for true, 0 for false, as behavioural sources have it.
fn flag(b: bool) -> f64 {
    f64::from(u8::from(b))
}

/// SplitMix64: a well-mixed 64-bit hash of its input.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A number in [0, 1) that depends only on the seed, the run, the call and the draw.
fn unit(seed: u64, run: u64, site: u32, draw: u64) -> f64 {
    let h = mix(mix(mix(seed) ^ run) ^ (u64::from(site) << 1 | draw));
    // The top 53 bits: exactly the mantissa of an f64.
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// A number in [-1, 1).
fn flat(seed: u64, run: u64, site: u32, draw: u64) -> f64 {
    2.0 * unit(seed, run, site, draw) - 1.0
}

fn call(name: &str, a: &[f64]) -> Result<f64, String> {
    let one = |f: fn(f64) -> f64| -> Result<f64, String> {
        match a {
            [x] => Ok(f(*x)),
            _ => Err(format!(
                "{} takes 1 argument, got {}",
                name.to_lowercase(),
                a.len()
            )),
        }
    };
    let two = |f: fn(f64, f64) -> f64| -> Result<f64, String> {
        match a {
            [x, y] => Ok(f(*x, *y)),
            _ => Err(format!(
                "{} takes 2 arguments, got {}",
                name.to_lowercase(),
                a.len()
            )),
        }
    };
    match name {
        "SQRT" => {
            if a.first().is_some_and(|x| *x < 0.0) {
                return Err("sqrt of a negative number".into());
            }
            one(f64::sqrt)
        }
        "ABS" => one(f64::abs),
        "EXP" => one(f64::exp),
        "LN" | "LOG" => {
            if a.first().is_some_and(|x| *x <= 0.0) {
                return Err(format!("{} of a non-positive number", name.to_lowercase()));
            }
            one(f64::ln)
        }
        "LOG10" => {
            if a.first().is_some_and(|x| *x <= 0.0) {
                return Err("log10 of a non-positive number".into());
            }
            one(f64::log10)
        }
        "SIN" => one(f64::sin),
        "COS" => one(f64::cos),
        "TAN" => one(f64::tan),
        "ASIN" => one(f64::asin),
        "ACOS" => one(f64::acos),
        "ATAN" => one(f64::atan),
        "SINH" => one(f64::sinh),
        "COSH" => one(f64::cosh),
        "TANH" => one(f64::tanh),
        "FLOOR" => one(f64::floor),
        "CEIL" => one(f64::ceil),
        "NINT" => one(f64::round_ties_even),
        "INT" => one(f64::trunc),
        "SGN" => one(|x| {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }),
        "ASINH" => one(f64::asinh),
        "ACOSH" => one(f64::acosh),
        "ATANH" => one(f64::atanh),
        "ATAN2" => two(f64::atan2),
        "POW" => two(f64::powf),
        "PWR" => two(|x, y| x.abs().powf(y)),
        "PWRS" => two(|x, y| x.abs().powf(y).copysign(x)),
        "LIMIT" => match a {
            [x, lo, hi] if lo <= hi => Ok(x.max(*lo).min(*hi)),
            [_, lo, hi] => Err(format!("limit: {lo} is above {hi}")),
            _ => Err(format!("limit takes 3 arguments, got {}", a.len())),
        },
        "MIN" => two(f64::min),
        "MAX" => two(f64::max),
        _ => Err(format!("unknown function `{}`", name.to_lowercase())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> Result<f64, String> {
        let mut p = BTreeMap::new();
        p.insert("R1".to_string(), 1000.0);
        p.insert("C".to_string(), 1e-7);
        evaluate(s, &p, &Sites::default())
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(ev("1+2*3").unwrap(), 7.0);
        assert_eq!(ev("(1+2)*3").unwrap(), 9.0);
        assert_eq!(ev("2^3^2").unwrap(), 512.0);
        assert_eq!(ev("2**3").unwrap(), 8.0);
        assert_eq!(ev("-2^2").unwrap(), -4.0);
        assert_eq!(ev("10/4").unwrap(), 2.5);
        assert_eq!(ev("4.7k*2").unwrap(), 9400.0);
        assert_eq!(ev("1e-3+1m").unwrap(), 2e-3);
    }

    #[test]
    fn parameters_and_functions() {
        assert_eq!(ev("r1*2").unwrap(), 2000.0);
        assert!((ev("1/(2*pi*r1*c)").unwrap() - 1_591.549_430_918_953_4).abs() < 1e-9);
        assert_eq!(ev("sqrt(16)+max(1,2)").unwrap(), 6.0);
        assert_eq!(ev("min(3, 2)").unwrap(), 2.0);
        assert!((ev("log10(1000)").unwrap() - 3.0).abs() < 1e-12);
    }

    fn with(run: f64, seed: Option<f64>, s: &str) -> Result<f64, String> {
        let mut p = BTreeMap::new();
        p.insert("RUN".to_string(), run);
        if let Some(sd) = seed {
            p.insert("SEED".to_string(), sd);
        }
        evaluate(s, &p, &Sites::default())
    }

    #[test]
    fn random_values_need_a_run_and_run_zero_is_the_nominal_circuit() {
        let e = ev("mc(1k, 0.05)").unwrap_err();
        assert!(e.contains("run"), "{e}");
        assert_eq!(with(0.0, None, "mc(1k, 0.05)").unwrap(), 1000.0);
        assert_eq!(with(0.0, None, "flat(3)").unwrap(), 0.0);
        assert_eq!(with(0.0, None, "gauss(2)").unwrap(), 0.0);
        assert_eq!(with(0.0, None, "wc(1k, 0.1)").unwrap(), 1000.0);
        for bad in ["flat()", "mc(1)", "gauss(-1)", "mc(1,-0.1)", "wc(1,2,3)"] {
            assert!(with(1.0, None, bad).is_err(), "{bad}");
        }
        for run in [-1.0, 1.5, f64::NAN, 1e30] {
            assert!(with(run, None, "flat(1)").is_err(), "run {run}");
        }
    }

    #[test]
    fn a_draw_depends_only_on_seed_run_and_which_call_it_is() {
        let a = with(7.0, None, "mc(1k, 0.05)").unwrap();
        assert_eq!(a, with(7.0, None, "mc(1k, 0.05)").unwrap());
        assert_ne!(a, with(8.0, None, "mc(1k, 0.05)").unwrap());
        assert_ne!(a, with(7.0, Some(1.0), "mc(1k, 0.05)").unwrap());
        // Two calls in one expression draw different numbers.
        let two = with(7.0, None, "flat(1) - flat(1)").unwrap();
        assert_ne!(two, 0.0);
        assert!((a - 1000.0).abs() <= 50.0, "{a}");
    }

    #[test]
    fn flat_and_gauss_have_the_stated_mean_and_spread() {
        // 20 000 runs: the mean of a flat(1) is within 5 sigma = 0.02 of 0 and its variance is
        // within 4 % of 1/3; for gauss(2) the mean is within 0.07 of 0 and the deviation within 3 % of 2.
        let n = 20_000;
        for (card, sd) in [("flat(1)", (1.0f64 / 3.0).sqrt()), ("gauss(2)", 2.0)] {
            let xs: Vec<f64> = (1..=n)
                .map(|r| with(f64::from(r), None, card).unwrap())
                .collect();
            let mean = xs.iter().sum::<f64>() / f64::from(n);
            let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / f64::from(n - 1);
            assert!(mean.abs() < 0.035 * sd.max(1.0), "{card}: mean {mean}");
            assert!(
                (var.sqrt() / sd - 1.0).abs() < 0.03,
                "{card}: sd {} vs {sd}",
                var.sqrt()
            );
            if card == "flat(1)" {
                assert!(xs.iter().all(|x| (-1.0..1.0).contains(x)));
            }
        }
    }

    #[test]
    fn wc_visits_every_corner_of_its_tolerances() {
        let mut seen: Vec<f64> = (1..=4)
            .map(|r| with(f64::from(r), None, "wc(100, 0.1)*1000 + wc(10, 0.5)").unwrap())
            .collect();
        for (got, want) in seen.iter().zip([90_005.0, 110_005.0, 90_015.0, 110_015.0]) {
            assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        }
        seen.sort_by(f64::total_cmp);
        seen.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn errors_are_messages() {
        for bad in [
            "",
            "1+",
            "(1",
            "1)",
            "foo",
            "foo(1)",
            "sqrt(-1)",
            "1/0",
            "ln(0)",
            "sin()",
            "1 2",
            "2$",
            "max(1)",
            "1e999*10",
            "unknown+1",
        ] {
            let e = ev(bad);
            assert!(e.is_err(), "{bad:?} -> {e:?}");
            assert!(!e.unwrap_err().is_empty());
        }
        assert!(ev(&"(".repeat(1000)).is_err());
        assert!(ev(&"-".repeat(1000)).is_err());
        assert!(ev(&format!("1{}", "+1".repeat(5000))).is_err());
    }
}
