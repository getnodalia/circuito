// SPDX-License-Identifier: MIT OR Apache-2.0
//! Operators, conversions and the standard functions. Nothing converts silently in a way that
//! loses information: an integer that does not fit, a non-finite real and a division by zero are
//! errors that name the line.

use crate::ast::Op;
use crate::value::{Ty, Value};
use crate::Error;

pub(crate) fn truthy(v: Value, line: usize) -> Result<bool, Error> {
    match v {
        Value::Bool(b) => Ok(b),
        v => Err(Error::new(
            line,
            format!("a condition must be BOOL, not {}", v.kind()),
        )),
    }
}

/// Store `v` in a variable of type `ty`: integers must fit, a REAL never becomes an integer
/// without `REAL_TO_INT` or `TRUNC`, an integer widens to REAL.
pub(crate) fn coerce(ty: Ty, v: Value, line: usize) -> Result<Value, Error> {
    let bad = |v: Value| {
        Error::new(
            line,
            format!("cannot store {} in a {} variable", v.kind(), ty.name()),
        )
    };
    match (ty, v) {
        (Ty::Bool, Value::Bool(_)) | (Ty::Time, Value::Time(_)) => Ok(v),
        (Ty::Real, Value::Real(x)) => finite(x, line).map(Value::Real),
        (Ty::Real, Value::Int(i)) => Ok(Value::Real(i as f64)),
        (t, Value::Int(i)) => match t.range() {
            Some((lo, hi)) if i >= lo && i <= hi => Ok(v),
            Some((lo, hi)) => Err(Error::new(
                line,
                format!("{i} is outside the range of {} ({lo} to {hi})", t.name()),
            )),
            None => Err(bad(v)),
        },
        (_, v) => Err(bad(v)),
    }
}

fn finite(x: f64, line: usize) -> Result<f64, Error> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err(Error::new(line, "the result is not a finite number"))
    }
}

fn num(v: Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(i as f64),
        Value::Real(r) => Some(r),
        _ => None,
    }
}

pub(crate) fn unary(op: Op, v: Value, line: usize) -> Result<Value, Error> {
    match (op, v) {
        (Op::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
        (Op::Neg, Value::Int(i)) => i
            .checked_neg()
            .map(Value::Int)
            .ok_or_else(|| Error::new(line, "integer overflow")),
        (Op::Neg, Value::Real(r)) => Ok(Value::Real(-r)),
        (Op::Neg, Value::Time(t)) => Ok(Value::Time(-t)),
        (Op::Not, v) => Err(Error::new(
            line,
            format!("NOT needs BOOL, not {}", v.kind()),
        )),
        (_, v) => Err(Error::new(line, format!("cannot negate {}", v.kind()))),
    }
}

pub(crate) fn binary(op: Op, a: Value, b: Value, line: usize) -> Result<Value, Error> {
    use Op::*;
    let mismatch = || {
        Error::new(
            line,
            format!(
                "cannot combine {} and {} with `{}`",
                a.kind(),
                b.kind(),
                sym(op)
            ),
        )
    };
    match op {
        And | Or | Xor => match (a, b) {
            (Value::Bool(x), Value::Bool(y)) => Ok(Value::Bool(match op {
                And => x && y,
                Or => x || y,
                _ => x ^ y,
            })),
            _ => Err(mismatch()),
        },
        Eq | Ne | Lt | Gt | Le | Ge => compare(op, a, b).ok_or_else(mismatch).map(Value::Bool),
        Add | Sub | Mul | Div | Mod | Pow => arith(op, a, b, line).ok_or_else(mismatch)?,
        Neg | Not => Err(mismatch()),
    }
}

fn sym(op: Op) -> &'static str {
    match op {
        Op::Or => "OR",
        Op::Xor => "XOR",
        Op::And => "AND",
        Op::Eq => "=",
        Op::Ne => "<>",
        Op::Lt => "<",
        Op::Gt => ">",
        Op::Le => "<=",
        Op::Ge => ">=",
        Op::Add => "+",
        Op::Sub => "-",
        Op::Mul => "*",
        Op::Div => "/",
        Op::Mod => "MOD",
        Op::Pow => "**",
        Op::Neg => "-",
        Op::Not => "NOT",
    }
}

fn compare(op: Op, a: Value, b: Value) -> Option<bool> {
    use std::cmp::Ordering;
    let ord: Option<Ordering> = match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => {
            if !matches!(op, Op::Eq | Op::Ne) {
                return None;
            }
            x.partial_cmp(&y)
        }
        (Value::Int(x), Value::Int(y)) => x.partial_cmp(&y),
        (Value::Time(x), Value::Time(y)) => x.partial_cmp(&y),
        (x, y) => num(x)?.partial_cmp(&num(y)?),
    };
    Some(match op {
        Op::Eq => ord == Some(Ordering::Equal),
        Op::Ne => ord != Some(Ordering::Equal),
        Op::Lt => ord == Some(Ordering::Less),
        Op::Gt => ord == Some(Ordering::Greater),
        Op::Le => matches!(ord, Some(Ordering::Less | Ordering::Equal)),
        _ => matches!(ord, Some(Ordering::Greater | Ordering::Equal)),
    })
}

fn overflow(line: usize) -> Error {
    Error::new(line, "integer overflow")
}

fn arith(op: Op, a: Value, b: Value, line: usize) -> Option<Result<Value, Error>> {
    use Op::*;
    Some(match (a, b) {
        (Value::Int(x), Value::Int(y)) if op != Pow => match op {
            Add => x
                .checked_add(y)
                .map(Value::Int)
                .ok_or_else(|| overflow(line)),
            Sub => x
                .checked_sub(y)
                .map(Value::Int)
                .ok_or_else(|| overflow(line)),
            Mul => x
                .checked_mul(y)
                .map(Value::Int)
                .ok_or_else(|| overflow(line)),
            Div if y == 0 => Err(Error::new(line, "division by zero")),
            Div => x
                .checked_div(y)
                .map(Value::Int)
                .ok_or_else(|| overflow(line)),
            // The standard defines MOD by a zero divisor as zero.
            _ if y == 0 => Ok(Value::Int(0)),
            _ => Ok(Value::Int(x.checked_rem(y).unwrap_or(0))),
        },
        (Value::Time(x), Value::Time(y)) => match op {
            Add => x
                .checked_add(y)
                .map(Value::Time)
                .ok_or_else(|| overflow(line)),
            Sub => x
                .checked_sub(y)
                .map(Value::Time)
                .ok_or_else(|| overflow(line)),
            _ => return None,
        },
        (Value::Time(t), n @ (Value::Int(_) | Value::Real(_)))
        | (n @ (Value::Int(_) | Value::Real(_)), Value::Time(t))
            if matches!(op, Mul) || (matches!(op, Div) && matches!(a, Value::Time(_))) =>
        {
            let k = num(n)?;
            if op == Div && k == 0.0 {
                Err(Error::new(line, "division by zero"))
            } else {
                let r = if op == Mul {
                    t as f64 * k
                } else {
                    t as f64 / k
                };
                if r.is_finite() && r.abs() < 9.0e18 {
                    Ok(Value::Time(r.round() as i64))
                } else {
                    Err(overflow(line))
                }
            }
        }
        (x, y) => {
            let (p, q) = (num(x)?, num(y)?);
            let r = match op {
                Add => p + q,
                Sub => p - q,
                Mul => p * q,
                Div if q == 0.0 => return Some(Err(Error::new(line, "division by zero"))),
                Div => p / q,
                Pow => p.powf(q),
                _ => return None,
            };
            finite(r, line).map(Value::Real)
        }
    })
}

/// `(min, max)` argument counts of a standard function, `None` when there is no such function.
pub(crate) fn fn_arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "ABS" | "SQRT" | "LN" | "LOG" | "EXP" | "SIN" | "COS" | "TAN" | "ASIN" | "ACOS"
        | "ATAN" | "TRUNC" => (1, 1),
        "MIN" | "MAX" => (2, 8),
        "LIMIT" | "SEL" => (3, 3),
        _ => {
            conversion(name)?;
            (1, 1)
        }
    })
}

fn conversion(name: &str) -> Option<(Option<Ty>, Ty)> {
    let (from, to) = name.split_once("_TO_")?;
    let to = Ty::from_name(to)?;
    let from = if from == "ANY" {
        None
    } else {
        Some(Ty::from_name(from)?)
    };
    Some((from, to))
}

pub(crate) fn call_fn(name: &str, a: &[Value], line: usize) -> Result<Value, Error> {
    let real = |i: usize| -> Result<f64, Error> {
        a.get(i)
            .copied()
            .and_then(num)
            .ok_or_else(|| Error::new(line, format!("{name} needs a number")))
    };
    let math = |f: fn(f64) -> f64, domain: fn(f64) -> bool| -> Result<Value, Error> {
        let x = real(0)?;
        if !domain(x) {
            return Err(Error::new(
                line,
                format!("{name}({x}) is outside the function's domain"),
            ));
        }
        finite(f(x), line).map(Value::Real)
    };
    match name {
        "ABS" => match a.first() {
            Some(Value::Int(i)) => i
                .checked_abs()
                .map(Value::Int)
                .ok_or_else(|| overflow(line)),
            Some(Value::Real(r)) => Ok(Value::Real(r.abs())),
            Some(Value::Time(t)) => Ok(Value::Time(t.abs())),
            _ => Err(Error::new(line, "ABS needs a number")),
        },
        "SQRT" => math(f64::sqrt, |x| x >= 0.0),
        "LN" => math(f64::ln, |x| x > 0.0),
        "LOG" => math(f64::log10, |x| x > 0.0),
        "EXP" => math(f64::exp, |_| true),
        "SIN" => math(f64::sin, |_| true),
        "COS" => math(f64::cos, |_| true),
        "TAN" => math(f64::tan, |_| true),
        "ASIN" => math(f64::asin, |x| (-1.0..=1.0).contains(&x)),
        "ACOS" => math(f64::acos, |x| (-1.0..=1.0).contains(&x)),
        "ATAN" => math(f64::atan, |_| true),
        "TRUNC" => to_int(real(0)?.trunc(), line),
        "MIN" | "MAX" => {
            let mut best = *a
                .first()
                .ok_or_else(|| Error::new(line, format!("{name} needs arguments")))?;
            for &v in a.iter().skip(1) {
                let less = compare(Op::Lt, v, best).ok_or_else(|| {
                    Error::new(
                        line,
                        format!("{name} cannot compare {} and {}", v.kind(), best.kind()),
                    )
                })?;
                if less == (name == "MIN") {
                    best = v;
                }
            }
            Ok(best)
        }
        "LIMIT" => {
            let (lo, x, hi) = (
                *a.first().ok_or_else(arg(line))?,
                *a.get(1).ok_or_else(arg(line))?,
                *a.get(2).ok_or_else(arg(line))?,
            );
            let bad = || Error::new(line, "LIMIT cannot compare these values");
            if compare(Op::Gt, lo, hi).ok_or_else(bad)? {
                return Err(Error::new(line, "LIMIT: the minimum is above the maximum"));
            }
            if compare(Op::Lt, x, lo).ok_or_else(bad)? {
                Ok(lo)
            } else if compare(Op::Gt, x, hi).ok_or_else(bad)? {
                Ok(hi)
            } else {
                Ok(x)
            }
        }
        "SEL" => match (a.first(), a.get(1), a.get(2)) {
            (Some(Value::Bool(g)), Some(x), Some(y)) => Ok(if *g { *y } else { *x }),
            _ => Err(Error::new(line, "SEL needs a BOOL selector and two values")),
        },
        _ => {
            let (_, to) = conversion(name)
                .ok_or_else(|| Error::new(line, format!("unknown function `{name}`")))?;
            let v = *a.first().ok_or_else(arg(line))?;
            convert(v, to, line)
        }
    }
}

fn arg(line: usize) -> impl Fn() -> Error {
    move || Error::new(line, "missing argument")
}

fn to_int(x: f64, line: usize) -> Result<Value, Error> {
    if x.is_finite() && x.abs() < 9.2e18 {
        Ok(Value::Int(x as i64))
    } else {
        Err(Error::new(line, "the value does not fit in an integer"))
    }
}

/// `X_TO_Y`. A REAL is rounded to the nearest integer with halves away from zero (use `TRUNC` to
/// cut); a value outside the target's range is an error, never wrapped.
fn convert(v: Value, to: Ty, line: usize) -> Result<Value, Error> {
    let r = match (v, to) {
        (Value::Bool(b), Ty::Bool) => Value::Bool(b),
        (Value::Bool(b), t) if t.range().is_some() => Value::Int(i64::from(b)),
        (Value::Bool(b), Ty::Real) => Value::Real(if b { 1.0 } else { 0.0 }),
        (Value::Int(i), Ty::Bool) => Value::Bool(i != 0),
        (Value::Real(x), Ty::Bool) => Value::Bool(x != 0.0),
        (Value::Int(i), Ty::Real) => Value::Real(i as f64),
        (Value::Real(x), Ty::Real) => Value::Real(x),
        (Value::Real(x), t) if t.range().is_some() => to_int(x.round(), line)?,
        (Value::Int(i), t) if t.range().is_some() => Value::Int(i),
        (Value::Time(t), Ty::Time) => Value::Time(t),
        (Value::Time(t), Ty::Real) => Value::Real(t as f64 / 1000.0),
        (Value::Time(t), ty) if ty.range().is_some() => Value::Int(t / 1000),
        (Value::Int(i), Ty::Time) => {
            Value::Time(i.checked_mul(1000).ok_or_else(|| overflow(line))?)
        }
        (Value::Real(x), Ty::Time) => Value::Time(finite(x * 1000.0, line)?.round() as i64),
        (v, t) => {
            return Err(Error::new(
                line,
                format!("cannot convert {} to {}", v.kind(), t.name()),
            ))
        }
    };
    coerce(to, r, line)
}
