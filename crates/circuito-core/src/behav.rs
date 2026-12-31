// SPDX-License-Identifier: MIT OR Apache-2.0
//! Behavioural sources: a voltage or a current given by an expression of the circuit's own
//! signals, `B1 out 0 V = 2*V(in) + sin(time)`.
//!
//! An expression is read into a small tree ([`Expr`]) and evaluated together with its partial
//! derivatives by forward-mode automatic differentiation, so the simulator can linearise it for
//! Newton's method and for AC analysis exactly, with no finite differences. The language: numbers
//! with SI suffixes, `+ - * / % ^ **`, comparisons, `&& || !`, `a ? b : c`, `V(node)`,
//! `V(a, b)`, `I(vsource)`, `time`, `temper`, `pi`, parameters, user functions and
//!
//! `abs sqrt exp ln log log10 sin cos tan asin acos atan atan2 sinh cosh tanh asinh acosh atanh
//! min max pow pwr pwrs sgn u u2 uramp floor ceil int nint limit table`.
//!
//! Functions that are not smooth (`min`, `max`, `abs`, `limit`, comparisons) have the derivative
//! of the branch that is taken. Sizes, depth and the number of distinct signals are bounded.
//! Written from the public description of the language in the SPICE literature (Kundert, "The
//! Designer's Guide to SPICE and Spectre"; Vladimirescu, "The SPICE Book"); no simulator source
//! was consulted.

use crate::netlist::NodeId;
use crate::value::parse_value;
use std::collections::BTreeMap;

/// Most distinct signals one expression may read.
pub const MAX_VARS: usize = 16;
const MAX_DEPTH: usize = 64;
/// The longest expression text [`parse`] reads.
pub const MAX_LEN: usize = 8192;
const MAX_NODES: usize = 4000;
const MAX_TABLE: usize = 4096;

/// A voltage or a current source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BKind {
    /// `V(p, n) = expression`.
    Voltage,
    /// A current `expression` from `p` through the source to `n`.
    Current,
}

/// A signal an expression reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VarRef {
    /// The voltage of a node, with respect to ground.
    Node(NodeId),
    /// The current through a voltage source or inductor, by (upper case) name.
    Current(String),
}

/// A binary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `+`.
    Add,
    /// `-`.
    Sub,
    /// `*`.
    Mul,
    /// `/`.
    Div,
    /// `%`.
    Rem,
    /// `^` and `**`.
    Pow,
    /// `<`.
    Lt,
    /// `>`.
    Gt,
    /// `<=`.
    Le,
    /// `>=`.
    Ge,
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
    /// `&&`.
    And,
    /// `||`.
    Or,
}

/// A function of the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    /// `abs(x)`.
    Abs,
    /// `sqrt(x)`.
    Sqrt,
    /// `exp(x)`.
    Exp,
    /// `ln(x)`.
    Ln,
    /// `log(x)` and `log10(x)`, base 10.
    Log10,
    /// `sin(x)`.
    Sin,
    /// `cos(x)`.
    Cos,
    /// `tan(x)`.
    Tan,
    /// `asin(x)`.
    Asin,
    /// `acos(x)`.
    Acos,
    /// `atan(x)`.
    Atan,
    /// `atan2(y, x)`.
    Atan2,
    /// `sinh(x)`.
    Sinh,
    /// `cosh(x)`.
    Cosh,
    /// `tanh(x)`.
    Tanh,
    /// `asinh(x)`.
    Asinh,
    /// `acosh(x)`.
    Acosh,
    /// `atanh(x)`.
    Atanh,
    /// `min(a, b)`.
    Min,
    /// `max(a, b)`.
    Max,
    /// `pow(x, y)`, `x` raised to `y`.
    Pow,
    /// `pwr(x, y)`: `|x|` raised to `y`.
    Pwr,
    /// `pwrs(x, y)`: `sgn(x) |x|^y`.
    Pwrs,
    /// `sgn(x)`.
    Sgn,
    /// `u(x)`: the unit step.
    Step,
    /// `u2(x)`: a ramp from 0 to 1 over `[0, 1]`.
    Step2,
    /// `uramp(x)`: `max(x, 0)`.
    Ramp,
    /// `floor(x)`.
    Floor,
    /// `ceil(x)`.
    Ceil,
    /// `int(x)`: truncate towards zero.
    Int,
    /// `nint(x)`: round to the nearest whole number.
    Nint,
    /// `limit(x, lo, hi)`.
    Limit,
}

impl Func {
    fn from_name(name: &str) -> Option<(Func, usize)> {
        Some(match name {
            "abs" => (Func::Abs, 1),
            "sqrt" => (Func::Sqrt, 1),
            "exp" => (Func::Exp, 1),
            "ln" => (Func::Ln, 1),
            "log" | "log10" => (Func::Log10, 1),
            "sin" => (Func::Sin, 1),
            "cos" => (Func::Cos, 1),
            "tan" => (Func::Tan, 1),
            "asin" => (Func::Asin, 1),
            "acos" => (Func::Acos, 1),
            "atan" => (Func::Atan, 1),
            "atan2" => (Func::Atan2, 2),
            "sinh" => (Func::Sinh, 1),
            "cosh" => (Func::Cosh, 1),
            "tanh" => (Func::Tanh, 1),
            "asinh" => (Func::Asinh, 1),
            "acosh" => (Func::Acosh, 1),
            "atanh" => (Func::Atanh, 1),
            "min" => (Func::Min, 2),
            "max" => (Func::Max, 2),
            "pow" => (Func::Pow, 2),
            "pwr" => (Func::Pwr, 2),
            "pwrs" => (Func::Pwrs, 2),
            "sgn" => (Func::Sgn, 1),
            "u" => (Func::Step, 1),
            "u2" => (Func::Step2, 1),
            "uramp" => (Func::Ramp, 1),
            "floor" => (Func::Floor, 1),
            "ceil" => (Func::Ceil, 1),
            "int" => (Func::Int, 1),
            "nint" => (Func::Nint, 1),
            "limit" => (Func::Limit, 3),
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Func::Abs => "abs",
            Func::Sqrt => "sqrt",
            Func::Exp => "exp",
            Func::Ln => "ln",
            Func::Log10 => "log10",
            Func::Sin => "sin",
            Func::Cos => "cos",
            Func::Tan => "tan",
            Func::Asin => "asin",
            Func::Acos => "acos",
            Func::Atan => "atan",
            Func::Atan2 => "atan2",
            Func::Sinh => "sinh",
            Func::Cosh => "cosh",
            Func::Tanh => "tanh",
            Func::Asinh => "asinh",
            Func::Acosh => "acosh",
            Func::Atanh => "atanh",
            Func::Min => "min",
            Func::Max => "max",
            Func::Pow => "pow",
            Func::Pwr => "pwr",
            Func::Pwrs => "pwrs",
            Func::Sgn => "sgn",
            Func::Step => "u",
            Func::Step2 => "u2",
            Func::Ramp => "uramp",
            Func::Floor => "floor",
            Func::Ceil => "ceil",
            Func::Int => "int",
            Func::Nint => "nint",
            Func::Limit => "limit",
        }
    }
}

/// An expression tree. `Var(i)` reads signal `i` of the owning [`Behavior`].
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A number.
    Num(f64),
    /// Simulation time in seconds (0 in DC analyses).
    Time,
    /// Circuit temperature in degrees Celsius.
    Temp,
    /// A signal, by index into [`Behavior::vars`].
    Var(usize),
    /// Negation.
    Neg(Box<Expr>),
    /// Logical not.
    Not(Box<Expr>),
    /// A binary operation.
    Bin(Op, Box<Expr>, Box<Expr>),
    /// A function call.
    Call(Func, Vec<Expr>),
    /// `cond ? a : b`.
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    /// A piecewise-linear table, held at its end values outside.
    Table(Box<Expr>, Vec<(f64, f64)>),
}

/// A behavioural source's definition.
#[derive(Debug, Clone, PartialEq)]
pub struct Behavior {
    /// Voltage or current.
    pub kind: BKind,
    /// The expression.
    pub expr: Expr,
    /// The signals the expression reads, in the order `Var(i)` refers to.
    pub vars: Vec<VarRef>,
}

/// A value and its derivatives with respect to every signal.
#[derive(Debug, Clone, Copy)]
pub struct Dual {
    /// The value.
    pub v: f64,
    /// `d value / d signal i`.
    pub g: [f64; MAX_VARS],
}

impl Dual {
    fn c(v: f64) -> Dual {
        Dual {
            v,
            g: [0.0; MAX_VARS],
        }
    }
    /// `f(self)` with derivative `df` at `self`.
    fn chain(self, f: f64, df: f64) -> Dual {
        let mut g = self.g;
        for x in &mut g {
            *x *= df;
        }
        Dual { v: f, g }
    }
    fn combine(a: Dual, b: Dual, v: f64, da: f64, db: f64) -> Dual {
        let mut g = [0.0; MAX_VARS];
        for ((o, x), y) in g.iter_mut().zip(a.g.iter()).zip(b.g.iter()) {
            *o = da * x + db * y;
        }
        Dual { v, g }
    }
    fn flag(b: bool) -> Dual {
        Dual::c(if b { 1.0 } else { 0.0 })
    }
}

impl Expr {
    /// Evaluate with the signal values `vars`, the time and the temperature, returning the value
    /// and its derivatives.
    ///
    /// # Errors
    /// A message when the result or a derivative is not a finite number (division by zero, a
    /// logarithm of a negative number, ...).
    pub fn eval(&self, vars: &[f64], time: f64, temp: f64) -> Result<Dual, String> {
        let d = self.dual(vars, time, temp)?;
        if !d.v.is_finite() || d.g.iter().any(|x| !x.is_finite()) {
            return Err("the expression is not a finite number at these values".to_string());
        }
        Ok(d)
    }

    fn dual(&self, vars: &[f64], time: f64, temp: f64) -> Result<Dual, String> {
        Ok(match self {
            Expr::Num(x) => Dual::c(*x),
            Expr::Time => Dual::c(time),
            Expr::Temp => Dual::c(temp),
            Expr::Var(i) => {
                let mut d = Dual::c(vars.get(*i).copied().unwrap_or(0.0));
                if let Some(s) = d.g.get_mut(*i) {
                    *s = 1.0;
                }
                d
            }
            Expr::Neg(a) => {
                let a = a.dual(vars, time, temp)?;
                a.chain(-a.v, -1.0)
            }
            Expr::Not(a) => Dual::flag(a.dual(vars, time, temp)?.v == 0.0),
            Expr::Bin(op, a, b) => {
                let x = a.dual(vars, time, temp)?;
                // Short-circuit like C: the right side of `&&`/`||` is only read when needed.
                match op {
                    Op::And if x.v == 0.0 => return Ok(Dual::flag(false)),
                    Op::Or if x.v != 0.0 => return Ok(Dual::flag(true)),
                    _ => {}
                }
                let y = b.dual(vars, time, temp)?;
                binary(*op, x, y)
            }
            Expr::Call(f, args) => {
                let mut a = Vec::with_capacity(args.len());
                for e in args {
                    a.push(e.dual(vars, time, temp)?);
                }
                call(*f, &a)?
            }
            Expr::Cond(c, a, b) => {
                if c.dual(vars, time, temp)?.v != 0.0 {
                    a.dual(vars, time, temp)?
                } else {
                    b.dual(vars, time, temp)?
                }
            }
            Expr::Table(x, pts) => {
                let x = x.dual(vars, time, temp)?;
                let (v, slope) = table_at(pts, x.v);
                x.chain(v, slope)
            }
        })
    }

    /// The expression as SPICE text, fully parenthesised; `signal(i)` names signal `i`.
    #[must_use]
    pub fn to_text(&self, signal: &dyn Fn(usize) -> String) -> String {
        match self {
            Expr::Num(x) => {
                if *x < 0.0 {
                    format!("({x})")
                } else {
                    format!("{x}")
                }
            }
            Expr::Time => "time".to_string(),
            Expr::Temp => "temper".to_string(),
            Expr::Var(i) => signal(*i),
            Expr::Neg(a) => format!("(-{})", a.to_text(signal)),
            Expr::Not(a) => format!("(!{})", a.to_text(signal)),
            Expr::Bin(op, a, b) => {
                let s = match op {
                    Op::Add => "+",
                    Op::Sub => "-",
                    Op::Mul => "*",
                    Op::Div => "/",
                    Op::Rem => "%",
                    Op::Pow => "**",
                    Op::Lt => "<",
                    Op::Gt => ">",
                    Op::Le => "<=",
                    Op::Ge => ">=",
                    Op::Eq => "==",
                    Op::Ne => "!=",
                    Op::And => "&&",
                    Op::Or => "||",
                };
                format!("({} {s} {})", a.to_text(signal), b.to_text(signal))
            }
            Expr::Call(f, args) => {
                let a: Vec<String> = args.iter().map(|e| e.to_text(signal)).collect();
                format!("{}({})", f.name(), a.join(", "))
            }
            Expr::Cond(c, a, b) => format!(
                "({} ? {} : {})",
                c.to_text(signal),
                a.to_text(signal),
                b.to_text(signal)
            ),
            Expr::Table(x, pts) => {
                let mut s = format!("table({}", x.to_text(signal));
                for (a, b) in pts {
                    s.push_str(&format!(", {a}, {b}"));
                }
                s.push(')');
                s
            }
        }
    }

    fn nodes(&self) -> usize {
        match self {
            Expr::Num(_) | Expr::Time | Expr::Temp | Expr::Var(_) => 1,
            Expr::Neg(a) | Expr::Not(a) => 1 + a.nodes(),
            Expr::Bin(_, a, b) => 1 + a.nodes() + b.nodes(),
            Expr::Call(_, a) => 1 + a.iter().map(Expr::nodes).sum::<usize>(),
            Expr::Cond(a, b, c) => 1 + a.nodes() + b.nodes() + c.nodes(),
            Expr::Table(a, p) => 1 + a.nodes() + p.len(),
        }
    }
}

fn binary(op: Op, x: Dual, y: Dual) -> Dual {
    match op {
        Op::Add => Dual::combine(x, y, x.v + y.v, 1.0, 1.0),
        Op::Sub => Dual::combine(x, y, x.v - y.v, 1.0, -1.0),
        Op::Mul => Dual::combine(x, y, x.v * y.v, y.v, x.v),
        Op::Div => {
            let q = x.v / y.v;
            Dual::combine(x, y, q, 1.0 / y.v, -q / y.v)
        }
        Op::Rem => Dual::combine(x, y, x.v % y.v, 1.0, -(x.v / y.v).trunc()),
        Op::Pow => power(x, y),
        Op::Lt => Dual::flag(x.v < y.v),
        Op::Gt => Dual::flag(x.v > y.v),
        Op::Le => Dual::flag(x.v <= y.v),
        Op::Ge => Dual::flag(x.v >= y.v),
        Op::Eq => Dual::flag(x.v == y.v),
        Op::Ne => Dual::flag(x.v != y.v),
        Op::And => Dual::flag(x.v != 0.0 && y.v != 0.0),
        Op::Or => Dual::flag(x.v != 0.0 || y.v != 0.0),
    }
}

fn power(x: Dual, y: Dual) -> Dual {
    let p = x.v.powf(y.v);
    // d/dx = y x^(y-1); d/dy = x^y ln x (only when x > 0, otherwise there is no real value).
    let dx = if y.v == 0.0 {
        0.0
    } else {
        y.v * x.v.powf(y.v - 1.0)
    };
    let dy = if x.v > 0.0 { p * x.v.ln() } else { 0.0 };
    Dual::combine(x, y, p, dx, dy)
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn call(f: Func, a: &[Dual]) -> Result<Dual, String> {
    let get = |i: usize| -> Result<Dual, String> {
        a.get(i)
            .copied()
            .ok_or_else(|| format!("{} is missing an argument", f.name()))
    };
    let x = get(0)?;
    let v = x.v;
    Ok(match f {
        Func::Abs => x.chain(v.abs(), sign(v)),
        Func::Sqrt => {
            let r = v.sqrt();
            x.chain(r, 0.5 / r.max(1e-150))
        }
        Func::Exp => {
            let e = v.exp();
            x.chain(e, e)
        }
        Func::Ln => x.chain(v.ln(), 1.0 / v),
        Func::Log10 => x.chain(v.log10(), 1.0 / (v * std::f64::consts::LN_10)),
        Func::Sin => x.chain(v.sin(), v.cos()),
        Func::Cos => x.chain(v.cos(), -v.sin()),
        Func::Tan => {
            let c = v.cos();
            x.chain(v.tan(), 1.0 / (c * c))
        }
        Func::Asin => x.chain(v.asin(), 1.0 / (1.0 - v * v).sqrt()),
        Func::Acos => x.chain(v.acos(), -1.0 / (1.0 - v * v).sqrt()),
        Func::Atan => x.chain(v.atan(), 1.0 / (1.0 + v * v)),
        Func::Atan2 => {
            let y = get(1)?;
            // atan2(x, y): the angle of the point (y, x).
            let r2 = v * v + y.v * y.v;
            Dual::combine(x, y, v.atan2(y.v), y.v / r2, -v / r2)
        }
        Func::Sinh => x.chain(v.sinh(), v.cosh()),
        Func::Cosh => x.chain(v.cosh(), v.sinh()),
        Func::Tanh => {
            let t = v.tanh();
            x.chain(t, 1.0 - t * t)
        }
        Func::Asinh => x.chain(v.asinh(), 1.0 / (v * v + 1.0).sqrt()),
        Func::Acosh => x.chain(v.acosh(), 1.0 / (v * v - 1.0).sqrt()),
        Func::Atanh => x.chain(v.atanh(), 1.0 / (1.0 - v * v)),
        Func::Min => {
            let y = get(1)?;
            if x.v <= y.v {
                x
            } else {
                y
            }
        }
        Func::Max => {
            let y = get(1)?;
            if x.v >= y.v {
                x
            } else {
                y
            }
        }
        Func::Pow => power(x, get(1)?),
        Func::Pwr => {
            let y = get(1)?;
            power(x.chain(v.abs(), sign(v)), y)
        }
        Func::Pwrs => {
            let y = get(1)?;
            let m = power(x.chain(v.abs(), sign(v)), y);
            m.chain(sign(v) * m.v, sign(v))
        }
        Func::Sgn => Dual::c(sign(v)),
        Func::Step => Dual::c(if v > 0.0 { 1.0 } else { 0.0 }),
        Func::Step2 => {
            if v <= 0.0 {
                Dual::c(0.0)
            } else if v >= 1.0 {
                Dual::c(1.0)
            } else {
                x.chain(v, 1.0)
            }
        }
        Func::Ramp => {
            if v > 0.0 {
                x
            } else {
                Dual::c(0.0)
            }
        }
        Func::Floor => Dual::c(v.floor()),
        Func::Ceil => Dual::c(v.ceil()),
        Func::Int => Dual::c(v.trunc()),
        Func::Nint => Dual::c(v.round()),
        Func::Limit => {
            // PSpice and ngspice take the bounds in either order.
            let (a, b) = (get(1)?, get(2)?);
            let (lo, hi) = if a.v <= b.v { (a, b) } else { (b, a) };
            if v < lo.v {
                lo
            } else if v > hi.v {
                hi
            } else {
                x
            }
        }
    })
}

/// Value and slope of a piecewise-linear table at `x`, held constant outside.
fn table_at(pts: &[(f64, f64)], x: f64) -> (f64, f64) {
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
        return (0.0, 0.0);
    };
    if x <= first.0 {
        return (first.1, 0.0);
    }
    if x >= last.0 {
        return (last.1, 0.0);
    }
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if x >= a.0 && x <= b.0 {
            let dx = b.0 - a.0;
            let slope = if dx > 0.0 { (b.1 - a.1) / dx } else { 0.0 };
            return (a.1 + slope * (x - a.0), slope);
        }
    }
    (last.1, 0.0)
}

/// What the expression reader needs to know about the netlist around it.
pub trait Scope {
    /// The node of this name (created when new).
    ///
    /// # Errors
    /// A message for an invalid name.
    fn node(&mut self, name: &str) -> Result<NodeId, String>;
    /// The value of a parameter (the name is upper case).
    fn param(&self, name: &str) -> Option<f64>;
    /// A user function: its argument names and body text.
    fn function(&self, name: &str) -> Option<(Vec<String>, String)>;
}

/// Read `text` into an expression and the signals it reads.
///
/// # Errors
/// A message that names what is wrong.
pub fn parse(text: &str, scope: &mut dyn Scope) -> Result<(Expr, Vec<VarRef>), String> {
    if text.len() > MAX_LEN {
        return Err(format!("expression is longer than {MAX_LEN} characters"));
    }
    let mut p = P {
        s: text,
        b: text.as_bytes(),
        pos: 0,
        depth: 0,
        scope,
        vars: Vec::new(),
        bound: Vec::new(),
        expansions: 0,
    };
    let e = p.ternary()?;
    p.ws();
    if p.pos < p.b.len() {
        return Err(format!(
            "unexpected `{}` in expression `{}`",
            p.rest(),
            text.trim()
        ));
    }
    if e.nodes() > MAX_NODES {
        return Err(format!("expression has more than {MAX_NODES} terms"));
    }
    Ok((e, p.vars))
}

struct P<'a> {
    s: &'a str,
    b: &'a [u8],
    pos: usize,
    depth: usize,
    scope: &'a mut dyn Scope,
    vars: Vec<VarRef>,
    /// Arguments of the user functions being expanded, innermost last.
    bound: Vec<BTreeMap<String, Expr>>,
    expansions: usize,
}

impl P<'_> {
    fn rest(&self) -> &str {
        self.s.get(self.pos..).unwrap_or("").trim()
    }

    fn ws(&mut self) {
        while self
            .b
            .get(self.pos)
            .is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'{' | b'}' | b'\''))
        {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.b.get(self.pos).copied()
    }

    fn eat(&mut self, tok: &str) -> bool {
        self.ws();
        if self.s.get(self.pos..).is_some_and(|r| r.starts_with(tok)) {
            self.pos += tok.len();
            true
        } else {
            false
        }
    }

    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(format!(
                "expression is nested deeper than {MAX_DEPTH} levels"
            ));
        }
        Ok(())
    }

    fn ternary(&mut self) -> Result<Expr, String> {
        self.enter()?;
        let c = self.or()?;
        let r = if self.eat("?") {
            let a = self.ternary()?;
            if !self.eat(":") {
                return Err("`?` needs a `:` branch".to_string());
            }
            let b = self.ternary()?;
            Expr::Cond(Box::new(c), Box::new(a), Box::new(b))
        } else {
            c
        };
        self.depth -= 1;
        Ok(r)
    }

    fn or(&mut self) -> Result<Expr, String> {
        let mut l = self.and()?;
        // PSpice writes `|` and `&` for the boolean operators too.
        while self.eat("||") || self.eat("|") {
            let r = self.and()?;
            l = Expr::Bin(Op::Or, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut l = self.equality()?;
        while self.eat("&&") || self.eat("&") {
            let r = self.equality()?;
            l = Expr::Bin(Op::And, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn equality(&mut self) -> Result<Expr, String> {
        let mut l = self.relation()?;
        loop {
            let op = if self.eat("==") {
                Op::Eq
            } else if self.eat("!=") || self.eat("<>") {
                Op::Ne
            } else {
                break;
            };
            let r = self.relation()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn relation(&mut self) -> Result<Expr, String> {
        let mut l = self.sum()?;
        loop {
            let op = if self.eat("<=") {
                Op::Le
            } else if self.eat(">=") {
                Op::Ge
            } else if self.peek() == Some(b'<') && self.b.get(self.pos + 1) != Some(&b'>') {
                self.pos += 1;
                Op::Lt
            } else if self.eat(">") {
                Op::Gt
            } else {
                break;
            };
            let r = self.sum()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut l = self.product()?;
        loop {
            let op = match self.peek() {
                Some(b'+') => Op::Add,
                Some(b'-') => Op::Sub,
                _ => break,
            };
            self.pos += 1;
            let r = self.product()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut l = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(b'*') if self.b.get(self.pos + 1) != Some(&b'*') => Op::Mul,
                Some(b'/') => Op::Div,
                Some(b'%') => Op::Rem,
                _ => break,
            };
            self.pos += 1;
            let r = self.unary()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                self.enter()?;
                let e = self.unary()?;
                self.depth -= 1;
                Ok(Expr::Neg(Box::new(e)))
            }
            Some(b'+') => {
                self.pos += 1;
                self.unary()
            }
            Some(b'!') if self.b.get(self.pos + 1) != Some(&b'=') => {
                self.pos += 1;
                self.enter()?;
                let e = self.unary()?;
                self.depth -= 1;
                Ok(Expr::Not(Box::new(e)))
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Expr, String> {
        let base = self.atom()?;
        self.ws();
        if self.eat("**") || self.eat("^") {
            self.enter()?;
            // Right-associative, and the exponent may carry a sign: `2^-3`.
            let exp = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Bin(Op::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn signal(&mut self, v: VarRef) -> Result<Expr, String> {
        if let Some(i) = self.vars.iter().position(|x| *x == v) {
            return Ok(Expr::Var(i));
        }
        if self.vars.len() >= MAX_VARS {
            return Err(format!(
                "an expression may read at most {MAX_VARS} different signals"
            ));
        }
        self.vars.push(v);
        Ok(Expr::Var(self.vars.len() - 1))
    }

    /// The text between `(` and the matching `)`, for `V(...)` and `I(...)`.
    fn raw_args(&mut self) -> Result<String, String> {
        if !self.eat("(") {
            return Err("expected `(`".to_string());
        }
        let start = self.pos;
        let mut depth = 1;
        while let Some(&c) = self.b.get(self.pos) {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        let t = self.s.get(start..self.pos).unwrap_or("").to_string();
                        self.pos += 1;
                        return Ok(t);
                    }
                }
                _ => {}
            }
            self.pos += 1;
        }
        Err("`(` has no matching `)`".to_string())
    }

    fn node_signal(&mut self, name: &str) -> Result<Expr, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("V( ) needs a node name".to_string());
        }
        let id = self.scope.node(name)?;
        if id.is_ground() {
            return Ok(Expr::Num(0.0));
        }
        self.signal(VarRef::Node(id))
    }

    fn atom(&mut self) -> Result<Expr, String> {
        let Some(c) = self.peek() else {
            return Err("the expression ends where a value was expected".to_string());
        };
        if c == b'(' {
            self.pos += 1;
            let e = self.ternary()?;
            if !self.eat(")") {
                return Err("`(` has no matching `)`".to_string());
            }
            return Ok(e);
        }
        if c.is_ascii_digit() || c == b'.' {
            return self.number();
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            return self.name();
        }
        Err(format!("unexpected `{}` in the expression", self.rest()))
    }

    fn number(&mut self) -> Result<Expr, String> {
        let start = self.pos;
        while self
            .b
            .get(self.pos)
            .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
        {
            self.pos += 1;
        }
        if matches!(self.b.get(self.pos), Some(b'e' | b'E')) {
            let mut j = self.pos + 1;
            if matches!(self.b.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            if self.b.get(j).is_some_and(u8::is_ascii_digit) {
                while self.b.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                self.pos = j;
            }
        }
        while self
            .b
            .get(self.pos)
            .is_some_and(|c| c.is_ascii_alphabetic())
        {
            self.pos += 1;
        }
        let tok = self.s.get(start..self.pos).unwrap_or("");
        parse_value(tok).map(Expr::Num).map_err(|e| e.to_string())
    }

    fn name(&mut self) -> Result<Expr, String> {
        let start = self.pos;
        while self
            .b
            .get(self.pos)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            self.pos += 1;
        }
        let word = self.s.get(start..self.pos).unwrap_or("");
        let lower = word.to_lowercase();
        let upper = word.to_uppercase();
        let call = self.peek() == Some(b'(');
        if call && lower == "v" {
            let args = self.raw_args()?;
            let mut parts = args.split(',');
            let a = parts.next().unwrap_or("");
            let b = parts.next();
            if parts.next().is_some() {
                return Err("V( ) takes one or two nodes".to_string());
            }
            let first = self.node_signal(a)?;
            return Ok(match b {
                Some(b) => {
                    let second = self.node_signal(b)?;
                    Expr::Bin(Op::Sub, Box::new(first), Box::new(second))
                }
                None => first,
            });
        }
        if call && lower == "i" {
            let name = self.raw_args()?.trim().to_uppercase();
            if name.is_empty() {
                return Err("I( ) needs the name of a voltage source".to_string());
            }
            return self.signal(VarRef::Current(name));
        }
        if call && lower == "table" {
            return self.table();
        }
        if call && lower == "if" {
            let mut args = self.args()?.into_iter();
            let (Some(c), Some(a), Some(b), None) =
                (args.next(), args.next(), args.next(), args.next())
            else {
                return Err("if takes 3 argument(s): condition, then, else".to_string());
            };
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        if call {
            // A user function expands in place with its arguments bound.
            if let Some((params, body)) = self.scope.function(&upper) {
                return self.expand(&upper, &params, &body);
            }
            let Some((f, arity)) = Func::from_name(&lower) else {
                return Err(format!("unknown function `{word}`"));
            };
            let args = self.args()?;
            if args.len() != arity {
                return Err(format!(
                    "{lower} takes {arity} argument(s), got {}",
                    args.len()
                ));
            }
            return Ok(Expr::Call(f, args));
        }
        for frame in self.bound.iter().rev() {
            if let Some(e) = frame.get(&upper) {
                return Ok(e.clone());
            }
        }
        match lower.as_str() {
            "time" => return Ok(Expr::Time),
            "temper" => return Ok(Expr::Temp),
            "pi" => return Ok(Expr::Num(std::f64::consts::PI)),
            _ => {}
        }
        if let Some(v) = self.scope.param(&upper) {
            return Ok(Expr::Num(v));
        }
        Err(format!(
            "unknown name `{word}` (use V(node), I(source), time, a parameter or a function)"
        ))
    }

    fn args(&mut self) -> Result<Vec<Expr>, String> {
        if !self.eat("(") {
            return Err("expected `(`".to_string());
        }
        let mut out = Vec::new();
        if self.eat(")") {
            return Ok(out);
        }
        loop {
            out.push(self.ternary()?);
            if self.eat(",") {
                continue;
            }
            if self.eat(")") {
                return Ok(out);
            }
            return Err("expected `,` or `)` in the arguments".to_string());
        }
    }

    fn table(&mut self) -> Result<Expr, String> {
        let mut args = self.args()?;
        if args.len() < 3 || args.len() % 2 == 0 {
            return Err("table(x, x1, y1, x2, y2, ...) needs x and at least one point".to_string());
        }
        let rest = args.split_off(1);
        let Some(x) = args.pop() else {
            return Err("table needs an argument".to_string());
        };
        let mut pts = Vec::new();
        for pair in rest.chunks(2) {
            let (Some(Expr::Num(a)), Some(Expr::Num(b))) = (pair.first(), pair.get(1)) else {
                return Err("table points must be numbers".to_string());
            };
            pts.push((*a, *b));
        }
        sorted_table(&pts)?;
        Ok(Expr::Table(Box::new(x), pts))
    }

    fn expand(&mut self, name: &str, params: &[String], body: &str) -> Result<Expr, String> {
        let args = self.args()?;
        if args.len() != params.len() {
            return Err(format!(
                "{name} takes {} argument(s), got {}",
                params.len(),
                args.len()
            ));
        }
        self.expansions += 1;
        if self.expansions > 256 || self.bound.len() >= 16 {
            return Err(format!(
                "{name}: user functions are used too often or nested too deeply (recursion?)"
            ));
        }
        let mut frame = BTreeMap::new();
        for (p, a) in params.iter().zip(args) {
            frame.insert(p.to_uppercase(), a);
        }
        // Read the body with its own cursor over the same signal list.
        let mut inner = P {
            s: body,
            b: body.as_bytes(),
            pos: 0,
            depth: self.depth,
            scope: &mut *self.scope,
            vars: std::mem::take(&mut self.vars),
            bound: {
                let mut b = std::mem::take(&mut self.bound);
                b.push(frame);
                b
            },
            expansions: self.expansions,
        };
        let r = inner.ternary();
        inner.ws();
        let trailing = inner.pos < inner.b.len();
        self.vars = std::mem::take(&mut inner.vars);
        self.bound = std::mem::take(&mut inner.bound);
        self.bound.pop();
        self.expansions = inner.expansions;
        let e = r.map_err(|m| format!("in function {name}: {m}"))?;
        if trailing {
            return Err(format!(
                "in function {name}: unexpected text after the body"
            ));
        }
        Ok(e)
    }
}

/// Check that table abscissae increase.
///
/// # Errors
/// A message when they do not, or when the table is empty or too long.
pub fn sorted_table(pts: &[(f64, f64)]) -> Result<(), String> {
    if pts.is_empty() {
        return Err("a table needs at least one point".to_string());
    }
    if pts.len() > MAX_TABLE {
        return Err(format!("a table may have at most {MAX_TABLE} points"));
    }
    if pts.iter().any(|(a, b)| !a.is_finite() || !b.is_finite()) {
        return Err("table points must be finite".to_string());
    }
    if pts.windows(2).any(|w| w[1].0 <= w[0].0) {
        return Err("table x values must increase".to_string());
    }
    Ok(())
}

/// A table written as `TABLE expr = (x1, y1) (x2, y2) ...` over an expression.
///
/// # Errors
/// As [`sorted_table`].
pub fn table(x: Expr, pts: Vec<(f64, f64)>) -> Result<Expr, String> {
    sorted_table(&pts)?;
    Ok(Expr::Table(Box::new(x), pts))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct S {
        nodes: Vec<String>,
    }
    impl Scope for S {
        fn node(&mut self, name: &str) -> Result<NodeId, String> {
            if name == "0" {
                return Ok(NodeId::GROUND);
            }
            if let Some(i) = self.nodes.iter().position(|n| n == name) {
                return Ok(NodeId(i as u32 + 1));
            }
            self.nodes.push(name.to_string());
            Ok(NodeId(self.nodes.len() as u32))
        }
        fn param(&self, name: &str) -> Option<f64> {
            (name == "K").then_some(3.0)
        }
        fn function(&self, name: &str) -> Option<(Vec<String>, String)> {
            (name == "SQ").then(|| (vec!["x".to_string()], "x*x".to_string()))
        }
    }

    fn run(text: &str, vals: &[f64]) -> Result<Dual, String> {
        let mut s = S { nodes: Vec::new() };
        let (e, _) = parse(text, &mut s)?;
        e.eval(vals, 0.5, 27.0)
    }

    #[test]
    fn products_and_chains_have_exact_derivatives() {
        // v = a*b + sin(a): dv/da = b + cos(a), dv/db = a.
        let d = run("V(a)*V(b) + sin(V(a))", &[2.0, 5.0]).unwrap();
        assert!((d.v - (10.0 + 2f64.sin())).abs() < 1e-14);
        assert!((d.g[0] - (5.0 + 2f64.cos())).abs() < 1e-14);
        assert!((d.g[1] - 2.0).abs() < 1e-14);
    }

    #[test]
    fn power_division_and_exponentials() {
        let d = run("V(a)^3 / V(b) + exp(-V(a))", &[2.0, 4.0]).unwrap();
        assert!((d.v - (2.0 + (-2f64).exp())).abs() < 1e-14);
        assert!((d.g[0] - (3.0 * 4.0 / 4.0 - (-2f64).exp())).abs() < 1e-13);
        assert!((d.g[1] - (-8.0 / 16.0)).abs() < 1e-14);
        // 2^3^2 is right-associative; -2^2 is -(2^2).
        assert_eq!(run("2^3^2", &[]).unwrap().v, 512.0);
        assert_eq!(run("-2^2", &[]).unwrap().v, -4.0);
        assert_eq!(run("2**-1", &[]).unwrap().v, 0.5);
    }

    #[test]
    fn differences_parameters_time_and_si_suffixes() {
        let d = run("k*(V(a,b)) + time + 2k + 3meg*0", &[1.0, 4.0]).unwrap();
        assert_eq!(d.v, 3.0 * -3.0 + 0.5 + 2000.0);
        assert_eq!((d.g[0], d.g[1]), (3.0, -3.0));
        // Ground reads as a constant zero and takes no slot.
        let mut s = S { nodes: Vec::new() };
        let (_, vars) = parse("V(0) + V(a, 0)", &mut s).unwrap();
        assert_eq!(vars.len(), 1);
    }

    #[test]
    fn conditions_take_the_derivative_of_the_branch_they_pick() {
        let d = run("V(a) > 1 ? 2*V(a) : V(a)^2", &[3.0]).unwrap();
        assert_eq!((d.v, d.g[0]), (6.0, 2.0));
        let d = run("V(a) > 1 ? 2*V(a) : V(a)^2", &[0.5]).unwrap();
        assert_eq!((d.v, d.g[0]), (0.25, 1.0));
        let d = run("limit(V(a), -1, 1)", &[7.0]).unwrap();
        assert_eq!((d.v, d.g[0]), (1.0, 0.0));
        let d = run("max(V(a), V(b))", &[1.0, 2.0]).unwrap();
        assert_eq!((d.v, d.g[1]), (2.0, 1.0));
        assert_eq!(run("1 && 0 || 1", &[]).unwrap().v, 1.0);
        assert_eq!(run("!(2 > 1)", &[]).unwrap().v, 0.0);
        // The branch not taken is never evaluated, so its error never happens.
        assert_eq!(run("1 ? 5 : 1/0", &[]).unwrap().v, 5.0);
    }

    #[test]
    fn user_functions_expand_with_their_arguments() {
        let d = run("sq(V(a) + 1)", &[2.0]).unwrap();
        assert_eq!((d.v, d.g[0]), (9.0, 6.0));
        assert!(run("sq(1, 2)", &[]).is_err());
    }

    #[test]
    fn tables_interpolate_hold_their_ends_and_have_a_slope() {
        let d = run("table(V(a), 0, 0, 1, 10, 3, 30)", &[0.5]).unwrap();
        assert_eq!((d.v, d.g[0]), (5.0, 10.0));
        let d = run("table(V(a), 0, 0, 1, 10, 3, 30)", &[9.0]).unwrap();
        assert_eq!((d.v, d.g[0]), (30.0, 0.0));
        assert!(run("table(V(a), 1, 0, 1, 5)", &[0.0]).is_err());
    }

    #[test]
    fn mistakes_are_messages() {
        for bad in [
            "",
            "1 +",
            "foo(2)",
            "V(a",
            "unknown",
            "sin(1, 2)",
            "(1",
            "1 2",
            "1 ? 2",
            "V()",
        ] {
            assert!(run(bad, &[0.0]).is_err(), "{bad}");
        }
        assert!(run("1/0", &[]).is_err());
        assert!(run("ln(-1)", &[]).is_err());
        let deep = format!("{}1{}", "(".repeat(200), ")".repeat(200));
        assert!(run(&deep, &[]).is_err());
        let many = (0..20)
            .map(|i| format!("V(n{i})"))
            .collect::<Vec<_>>()
            .join("+");
        assert!(run(&many, &[]).is_err());
    }

    #[test]
    fn text_written_from_a_tree_reads_back_the_same() {
        let src = "(V(a) > 1) ? table(V(a), 0, 0, 2, 4) * sq(2) : -V(b)^2 + max(V(a), 3)";
        let mut s = S { nodes: Vec::new() };
        let (e, vars) = parse(src, &mut s).unwrap();
        let names: Vec<String> = vars
            .iter()
            .map(|v| match v {
                VarRef::Node(n) => format!("V(n{})", n.0),
                VarRef::Current(c) => format!("I({c})"),
            })
            .collect();
        let text = e.to_text(&|i| names.get(i).cloned().unwrap_or_default());
        let mut s2 = S { nodes: Vec::new() };
        let (e2, vars2) = parse(&text, &mut s2).unwrap();
        for vals in [[0.5, 2.0], [3.0, 1.0]] {
            let a = e.eval(&vals, 0.0, 27.0).unwrap();
            let b = e2.eval(&vals, 0.0, 27.0).unwrap();
            assert_eq!(a.v, b.v);
            assert_eq!(vars.len(), vars2.len());
        }
    }
}
