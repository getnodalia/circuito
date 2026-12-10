// SPDX-License-Identifier: MIT OR Apache-2.0
//! Values and the elementary data types.

use std::fmt;

/// An elementary data type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Bool,
    Sint,
    Int,
    Dint,
    Lint,
    Usint,
    Uint,
    Udint,
    Real,
    Time,
}

impl Ty {
    pub fn from_name(name: &str) -> Option<Ty> {
        Some(match name {
            "BOOL" => Ty::Bool,
            "SINT" => Ty::Sint,
            "INT" => Ty::Int,
            "DINT" => Ty::Dint,
            "LINT" => Ty::Lint,
            "USINT" => Ty::Usint,
            "UINT" => Ty::Uint,
            "UDINT" => Ty::Udint,
            "REAL" | "LREAL" => Ty::Real,
            "TIME" => Ty::Time,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Ty::Bool => "BOOL",
            Ty::Sint => "SINT",
            Ty::Int => "INT",
            Ty::Dint => "DINT",
            Ty::Lint => "LINT",
            Ty::Usint => "USINT",
            Ty::Uint => "UINT",
            Ty::Udint => "UDINT",
            Ty::Real => "REAL",
            Ty::Time => "TIME",
        }
    }

    /// The inclusive range of an integer type.
    pub fn range(self) -> Option<(i64, i64)> {
        Some(match self {
            Ty::Sint => (i8::MIN.into(), i8::MAX.into()),
            Ty::Int => (i16::MIN.into(), i16::MAX.into()),
            Ty::Dint => (i32::MIN.into(), i32::MAX.into()),
            Ty::Lint => (i64::MIN, i64::MAX),
            Ty::Usint => (0, u8::MAX.into()),
            Ty::Uint => (0, u16::MAX.into()),
            Ty::Udint => (0, u32::MAX.into()),
            _ => return None,
        })
    }

    pub fn default_value(self) -> Value {
        match self {
            Ty::Bool => Value::Bool(false),
            Ty::Real => Value::Real(0.0),
            Ty::Time => Value::Time(0),
            _ => Value::Int(0),
        }
    }
}

/// A value held by a variable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Real(f64),
    /// A duration in microseconds.
    Time(i64),
}

impl Value {
    pub fn kind(&self) -> &'static str {
        match self {
            Value::Bool(_) => "BOOL",
            Value::Int(_) => "an integer",
            Value::Real(_) => "REAL",
            Value::Time(_) => "TIME",
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{}", if *b { "TRUE" } else { "FALSE" }),
            Value::Int(i) => write!(f, "{i}"),
            Value::Real(r) => write!(f, "{r}"),
            Value::Time(us) => {
                if us % 1000 == 0 {
                    write!(f, "T#{}ms", us / 1000)
                } else {
                    write!(f, "T#{us}us")
                }
            }
        }
    }
}
