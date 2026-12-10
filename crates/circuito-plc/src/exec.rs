// SPDX-License-Identifier: MIT OR Apache-2.0
//! The scan-cycle interpreter.

use crate::ast::*;
use crate::fb::{self, Fb};
use crate::ops::{binary, call_fn, coerce, fn_arity, truthy, unary};
use crate::value::{Ty, Value};
use crate::Error;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Statements one scan may execute before it is stopped as a runaway loop.
pub const MAX_STEPS: u64 = 5_000_000;

#[derive(Debug, Clone)]
enum Body {
    Val(Ty, Value),
    Block(Fb),
    /// An instance of a function block of the file: its pou name and its own variables.
    User(String, Box<Frame>),
}

#[derive(Debug, Clone)]
struct Slot {
    name: String,
    class: Class,
    body: Body,
}

/// The variables of one program, function call or function block instance.
#[derive(Debug, Clone, Default)]
struct Frame {
    slots: Vec<Slot>,
    index: BTreeMap<String, usize>,
}

impl Frame {
    fn get(&self, name: &str) -> Option<&Slot> {
        self.index.get(name).and_then(|i| self.slots.get(*i))
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut Slot> {
        let i = *self.index.get(name)?;
        self.slots.get_mut(i)
    }

    fn push(&mut self, slot: Slot) {
        self.index.insert(slot.name.clone(), self.slots.len());
        self.slots.push(slot);
    }

    /// A field of an instance the outside world may see: an input or an output.
    fn visible(&self, field: &str) -> Option<&Slot> {
        self.get(field)
            .filter(|s| matches!(s.class, Class::Input | Class::Output))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Next,
    Exit,
    Return,
}

/// Slots (variables and block instances, nested ones included) a program may allocate at load.
const MAX_SLOTS: usize = 100_000;
/// Deepest chain of functions and function-block instances calling one another.
const MAX_NEST: usize = 32;

/// A program loaded into a simulated controller.
#[derive(Debug, Clone)]
pub struct Plc {
    prog: Arc<Program>,
    pous: Arc<BTreeMap<String, Pou>>,
    frame: Frame,
    time_us: i64,
    scans: u64,
}

/// A variable of the program as the outside world sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct VarInfo {
    pub name: String,
    pub class: Class,
    pub ty: String,
}

/// What running needs besides the variables: the user units, the clock and the step budget.
struct Cx<'a> {
    pous: &'a BTreeMap<String, Pou>,
    time_us: i64,
    steps: Cell<u64>,
    /// Slots still allowed while loading; unused (a very large number) while scanning.
    room: Cell<usize>,
}

impl Plc {
    /// Check `prog` and set every variable to its initial value.
    pub fn new(prog: Program) -> Result<Plc, Error> {
        let mut pous = BTreeMap::new();
        for p in &prog.pous {
            if fn_arity(&p.name).is_some() || fb::kind_of(&p.name).is_some() {
                return Err(Error::new(
                    p.line,
                    format!("`{}` is the name of a standard function or block", p.name),
                ));
            }
            if p.name == prog.name || pous.insert(p.name.clone(), p.clone()).is_some() {
                return Err(Error::new(p.line, format!("`{}` is defined twice", p.name)));
            }
        }
        let cx = Cx {
            pous: &pous,
            time_us: 0,
            steps: Cell::new(0),
            room: Cell::new(MAX_SLOTS),
        };
        cx.check_nesting()?;
        for p in pous.values() {
            let frame = cx.build(&p.vars)?;
            cx.check_pou(p, &frame)?;
        }
        let frame = cx.build(&prog.vars)?;
        cx.check_block(&frame, &prog.body, &mut Vec::new())?;
        Ok(Plc {
            prog: Arc::new(prog),
            pous: Arc::new(pous),
            frame,
            time_us: 0,
            scans: 0,
        })
    }

    /// The simulated time of the last scan, in microseconds.
    pub fn time_us(&self) -> i64 {
        self.time_us
    }

    /// The number of scans run.
    pub fn scans(&self) -> u64 {
        self.scans
    }

    /// The variables in declaration order.
    pub fn variables(&self) -> Vec<VarInfo> {
        self.frame
            .slots
            .iter()
            .map(|s| VarInfo {
                name: s.name.clone(),
                class: s.class,
                ty: match &s.body {
                    Body::Val(t, _) => t.name().to_string(),
                    Body::Block(b) => format!("{:?}", b.kind).to_uppercase(),
                    Body::User(n, _) => n.clone(),
                },
            })
            .collect()
    }

    /// The value of a variable (`name`) or of an output of a block instance (`name.Q`).
    pub fn get(&self, name: &str) -> Option<Value> {
        let name = name.to_uppercase();
        if let Some((inst, field)) = name.split_once('.') {
            match &self.frame.get(inst)?.body {
                Body::Block(b) if !field.starts_with('_') => b.f.get(field).copied(),
                Body::User(_, f) => match &f.visible(field)?.body {
                    Body::Val(_, v) => Some(*v),
                    _ => None,
                },
                _ => None,
            }
        } else {
            match &self.frame.get(&name)?.body {
                Body::Val(_, v) => Some(*v),
                _ => None,
            }
        }
    }

    /// Names of every readable value: variables, then `inst.output` for each block.
    pub fn signals(&self) -> Vec<String> {
        let mut out = Vec::new();
        for s in &self.frame.slots {
            match &s.body {
                Body::Val(..) => out.push(s.name.clone()),
                Body::Block(b) => {
                    for (n, _) in fb::outputs(b.kind) {
                        out.push(format!("{}.{n}", s.name));
                    }
                }
                Body::User(_, f) => {
                    for o in f.slots.iter().filter(|o| o.class == Class::Output) {
                        if matches!(o.body, Body::Val(..)) {
                            out.push(format!("{}.{}", s.name, o.name));
                        }
                    }
                }
            }
        }
        out
    }

    /// Give an input variable a value from outside (a sensor). Only VAR_INPUT can be set.
    pub fn set_input(&mut self, name: &str, v: Value) -> Result<(), Error> {
        let key = name.to_uppercase();
        let slot = self
            .frame
            .get_mut(&key)
            .ok_or_else(|| Error::new(0, format!("there is no variable `{name}`")))?;
        if slot.class != Class::Input {
            return Err(Error::new(
                0,
                format!("`{name}` is not a VAR_INPUT; only inputs can be set from outside"),
            ));
        }
        match &mut slot.body {
            Body::Val(t, cur) => {
                *cur = coerce(*t, v, 0)
                    .map_err(|e| Error::new(0, format!("`{name}`: {}", e.message)))?;
                Ok(())
            }
            _ => Err(Error::new(0, format!("`{name}` is a function block"))),
        }
    }

    /// The type of a VAR_INPUT, `None` when `name` is not one.
    pub fn input_type(&self, name: &str) -> Option<Ty> {
        match self.frame.get(&name.to_uppercase())? {
            Slot {
                class: Class::Input,
                body: Body::Val(t, _),
                ..
            } => Some(*t),
            _ => None,
        }
    }

    /// Run one scan. The first scan is at time zero; each later one is `dt_us` after the last.
    pub fn scan(&mut self, dt_us: i64) -> Result<(), Error> {
        if dt_us <= 0 {
            return Err(Error::new(0, "the scan period must be positive"));
        }
        if self.scans > 0 {
            self.time_us = self
                .time_us
                .checked_add(dt_us)
                .ok_or_else(|| Error::new(0, "the simulated time overflowed"))?;
        }
        self.scans += 1;
        let prog = self.prog.clone();
        let pous = self.pous.clone();
        let cx = Cx {
            pous: &pous,
            time_us: self.time_us,
            steps: Cell::new(0),
            room: Cell::new(usize::MAX),
        };
        cx.block(&mut self.frame, &prog.body)?;
        Ok(())
    }
}

impl Cx<'_> {
    // ---- loading: instances, nesting, and checking ----

    fn take_room(&self, line: usize) -> Result<(), Error> {
        let left = self.room.get();
        if left == 0 {
            return Err(Error::new(
                line,
                format!(
                    "the program allocates more than {MAX_SLOTS} variables, instances included"
                ),
            ));
        }
        self.room.set(left.saturating_sub(1));
        Ok(())
    }

    /// Set every variable of `vars` to its initial value; an initial value may use the earlier ones.
    fn build(&self, vars: &[VarDecl]) -> Result<Frame, Error> {
        let mut frame = Frame::default();
        for v in vars {
            if frame.index.contains_key(&v.name) {
                return Err(Error::new(
                    v.line,
                    format!("`{}` is declared twice", v.name),
                ));
            }
            self.take_room(v.line)?;
            let body = match &v.decl {
                Decl::Block(k) => {
                    if v.class == Class::Constant {
                        return Err(Error::new(
                            v.line,
                            "a function block instance cannot be CONSTANT",
                        ));
                    }
                    Body::Block(Fb::new(*k))
                }
                Decl::User(n) => {
                    if v.class == Class::Constant {
                        return Err(Error::new(
                            v.line,
                            "a function block instance cannot be CONSTANT",
                        ));
                    }
                    let pou = self.pous.get(n).filter(|p| p.kind == PouKind::Block);
                    let Some(pou) = pou else {
                        return Err(Error::new(v.line, format!("`{n}` is not a function block")));
                    };
                    Body::User(n.clone(), Box::new(self.build(&pou.vars)?))
                }
                Decl::Value(t) => {
                    let val = match &v.init {
                        Some(e) => {
                            let x = self.eval(&frame, e, v.line)?;
                            coerce(*t, x, v.line)?
                        }
                        None => t.default_value(),
                    };
                    Body::Val(*t, val)
                }
            };
            frame.push(Slot {
                name: v.name.clone(),
                class: v.class,
                body,
            });
        }
        Ok(frame)
    }

    /// Reject recursion (direct or through other units) and chains deeper than [`MAX_NEST`].
    fn check_nesting(&self) -> Result<(), Error> {
        for p in self.pous.values() {
            self.nest(&p.name, &mut Vec::new())?;
        }
        Ok(())
    }

    /// The units `p` uses: the function blocks it instantiates and the functions it calls.
    fn uses(p: &Pou) -> Vec<String> {
        let mut out: Vec<String> = p
            .vars
            .iter()
            .filter_map(|v| match &v.decl {
                Decl::User(n) => Some(n.clone()),
                _ => None,
            })
            .collect();
        for v in &p.vars {
            if let Some(e) = &v.init {
                calls_in_expr(e, &mut out);
            }
        }
        calls_in_block(&p.body, &mut out);
        out
    }

    fn nest(&self, name: &str, path: &mut Vec<String>) -> Result<(), Error> {
        let Some(p) = self.pous.get(name) else {
            return Ok(()); // a standard function, or an unknown name the checker reports
        };
        if path.iter().any(|n| n == name) {
            return Err(Error::new(
                p.line,
                format!("`{name}` calls itself, directly or through other units; recursion is not allowed"),
            ));
        }
        if path.len() >= MAX_NEST {
            return Err(Error::new(
                p.line,
                format!("units call one another more than {MAX_NEST} levels deep"),
            ));
        }
        path.push(name.to_string());
        for u in Self::uses(p) {
            self.nest(&u, path)?;
        }
        path.pop();
        Ok(())
    }

    fn check_pou(&self, p: &Pou, frame: &Frame) -> Result<(), Error> {
        if let PouKind::Function(_) = p.kind {
            for v in &p.vars {
                if matches!(v.decl, Decl::Block(_) | Decl::User(_)) {
                    return Err(Error::new(
                        v.line,
                        "a function keeps nothing between calls, so it cannot hold a function block instance",
                    ));
                }
                if v.class == Class::Output && v.name != p.name {
                    return Err(Error::new(
                        v.line,
                        "a function gives its result through its own name; it has no VAR_OUTPUT",
                    ));
                }
            }
        }
        self.check_block(frame, &p.body, &mut Vec::new())
    }

    fn slot<'f>(&self, frame: &'f Frame, name: &str, line: usize) -> Result<&'f Slot, Error> {
        frame
            .get(name)
            .ok_or_else(|| Error::new(line, format!("`{name}` is not declared")))
    }

    /// Inputs of a user function, in declaration order.
    fn fn_inputs(p: &Pou) -> Vec<&VarDecl> {
        p.vars.iter().filter(|v| v.class == Class::Input).collect()
    }

    fn user_fn(&self, name: &str) -> Option<&Pou> {
        self.pous
            .get(name)
            .filter(|p| matches!(p.kind, PouKind::Function(_)))
    }

    fn check_expr(&self, frame: &Frame, e: &Expr, line: usize) -> Result<(), Error> {
        match e {
            Expr::Lit(_) => Ok(()),
            Expr::Var(n) => match &self.slot(frame, n, line)?.body {
                Body::Val(..) => Ok(()),
                _ => Err(Error::new(
                    line,
                    format!("`{n}` is a function block; read one of its outputs, as `{n}.Q`"),
                )),
            },
            Expr::Field(i, f) => self.check_field(frame, i, f, line, false).map(|_| ()),
            Expr::Unary(_, a) => self.check_expr(frame, a, line),
            Expr::Binary(_, a, b) => self
                .check_expr(frame, a, line)
                .and_then(|_| self.check_expr(frame, b, line)),
            Expr::Call(n, args) => {
                let (lo, hi) = if let Some(r) = fn_arity(n) {
                    r
                } else if let Some(p) = self.user_fn(n) {
                    let k = Self::fn_inputs(p).len();
                    (k, k)
                } else if self.pous.contains_key(n) {
                    return Err(Error::new(
                        line,
                        format!("`{n}` is a function block; declare an instance and call it as a statement"),
                    ));
                } else {
                    return Err(Error::new(line, format!("unknown function `{n}`")));
                };
                if args.len() < lo || args.len() > hi {
                    return Err(Error::new(
                        line,
                        format!(
                            "{n} takes {} argument(s), got {}",
                            if lo == hi {
                                lo.to_string()
                            } else {
                                format!("{lo} to {hi}")
                            },
                            args.len()
                        ),
                    ));
                }
                args.iter()
                    .try_for_each(|a| self.check_expr(frame, a, line))
            }
        }
    }

    fn check_field(
        &self,
        frame: &Frame,
        inst: &str,
        field: &str,
        line: usize,
        writing: bool,
    ) -> Result<Ty, Error> {
        match &self.slot(frame, inst, line)?.body {
            Body::Block(b) => {
                match fb::field_ty(b.kind, field) {
                    Some((t, is_input)) => {
                        if writing && !is_input {
                            return Err(Error::new(
                            line,
                            format!("`{inst}.{field}` is an output of the block; it cannot be written"),
                        ));
                        }
                        Ok(t)
                    }
                    None => Err(Error::new(line, format!("`{inst}` has no field `{field}`"))),
                }
            }
            Body::User(_, f) => {
                match f.visible(field) {
                    Some(Slot {
                        class,
                        body: Body::Val(t, _),
                        ..
                    }) => {
                        if writing && *class != Class::Input {
                            return Err(Error::new(
                            line,
                            format!("`{inst}.{field}` is an output of the block; it cannot be written"),
                        ));
                        }
                        Ok(*t)
                    }
                    _ => Err(Error::new(line, format!("`{inst}` has no field `{field}`"))),
                }
            }
            Body::Val(..) => Err(Error::new(
                line,
                format!("`{inst}` is not a function block"),
            )),
        }
    }

    fn check_target(&self, frame: &Frame, t: &Target, line: usize) -> Result<(), Error> {
        match t {
            Target::Var(n) => {
                let s = self.slot(frame, n, line)?;
                match (&s.body, s.class) {
                    (Body::Val(..), Class::Input) => Err(Error::new(
                        line,
                        format!("`{n}` is a VAR_INPUT; the program may not write it"),
                    )),
                    (Body::Val(..), Class::Constant) => {
                        Err(Error::new(line, format!("`{n}` is CONSTANT")))
                    }
                    (Body::Val(..), _) => Ok(()),
                    _ => Err(Error::new(
                        line,
                        format!(
                            "`{n}` is a function block; assign to one of its inputs, as `{n}.IN`"
                        ),
                    )),
                }
            }
            Target::Field(i, f) => self.check_field(frame, i, f, line, true).map(|_| ()),
        }
    }

    fn check_block(&self, frame: &Frame, b: &[Stmt], loops: &mut Vec<String>) -> Result<(), Error> {
        for s in b {
            let l = s.line;
            match &s.kind {
                StmtKind::Assign(t, e) => {
                    self.check_target(frame, t, l)?;
                    self.check_expr(frame, e, l)?;
                    // A literal that can never fit is a mistake whether or not the line runs.
                    let lit = match e {
                        Expr::Lit(v) => Some(*v),
                        Expr::Unary(Op::Neg, a) => match **a {
                            Expr::Lit(Value::Int(i)) => Some(Value::Int(-i)),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let (Some(v), Target::Var(n)) = (lit, t) {
                        if let Body::Val(ty, _) = &self.slot(frame, n, l)?.body {
                            coerce(*ty, v, l)
                                .map_err(|e| Error::new(l, format!("`{n}`: {}", e.message)))?;
                        }
                    }
                }
                StmtKind::If(arms, other) => {
                    for (c, body) in arms {
                        self.check_expr(frame, c, l)?;
                        self.check_block(frame, body, loops)?;
                    }
                    self.check_block(frame, other, loops)?;
                }
                StmtKind::Case(sel, cases, other) => {
                    self.check_expr(frame, sel, l)?;
                    for c in cases {
                        self.check_block(frame, &c.body, loops)?;
                    }
                    self.check_block(frame, other, loops)?;
                }
                StmtKind::For {
                    var,
                    from,
                    to,
                    by,
                    body,
                } => {
                    self.check_target(frame, &Target::Var(var.clone()), l)?;
                    if !matches!(&self.slot(frame, var, l)?.body, Body::Val(t, _) if t.range().is_some())
                    {
                        return Err(Error::new(
                            l,
                            format!("the FOR counter `{var}` must be an integer variable"),
                        ));
                    }
                    for e in [Some(from), Some(to), by.as_ref()].into_iter().flatten() {
                        self.check_expr(frame, e, l)?;
                    }
                    loops.push(var.clone());
                    self.check_block(frame, body, loops)?;
                    loops.pop();
                }
                StmtKind::While(c, body) => {
                    self.check_expr(frame, c, l)?;
                    loops.push(String::new());
                    self.check_block(frame, body, loops)?;
                    loops.pop();
                }
                StmtKind::Repeat(body, c) => {
                    loops.push(String::new());
                    self.check_block(frame, body, loops)?;
                    loops.pop();
                    self.check_expr(frame, c, l)?;
                }
                StmtKind::Exit => {
                    if loops.is_empty() {
                        return Err(Error::new(l, "EXIT is only allowed inside a loop"));
                    }
                }
                StmtKind::Return => {}
                StmtKind::Call { inst, ins, outs } => {
                    let Some(slot) = frame.get(inst) else {
                        if self.pous.contains_key(inst) {
                            return Err(Error::new(
                                l,
                                format!("`{inst}` is a type; declare an instance and call that"),
                            ));
                        }
                        return Err(Error::new(l, format!("`{inst}` is not declared")));
                    };
                    for (n, e) in ins {
                        self.check_call_arg(&slot.body, inst, n, true, l)?;
                        self.check_expr(frame, e, l)?;
                    }
                    for (n, t) in outs {
                        self.check_call_arg(&slot.body, inst, n, false, l)?;
                        self.check_target(frame, t, l)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn check_call_arg(
        &self,
        body: &Body,
        inst: &str,
        name: &str,
        input: bool,
        line: usize,
    ) -> Result<(), Error> {
        let found = match body {
            Body::Block(b) => matches!(fb::field_ty(b.kind, name), Some((_, i)) if i == input),
            Body::User(_, f) => matches!(
                f.visible(name),
                Some(s) if matches!(s.body, Body::Val(..))
                    && (s.class == Class::Input) == input
            ),
            Body::Val(..) => {
                return Err(Error::new(
                    line,
                    format!("`{inst}` is not a function block, so it cannot be called"),
                ))
            }
        };
        if found {
            Ok(())
        } else {
            Err(Error::new(
                line,
                format!(
                    "`{inst}` has no {} `{name}`",
                    if input { "input" } else { "output" }
                ),
            ))
        }
    }

    // ---- running ----

    fn eval(&self, frame: &Frame, e: &Expr, line: usize) -> Result<Value, Error> {
        match e {
            Expr::Lit(v) => Ok(*v),
            Expr::Var(n) => match &self.slot(frame, n, line)?.body {
                Body::Val(_, v) => Ok(*v),
                _ => Err(Error::new(line, format!("`{n}` is a function block"))),
            },
            Expr::Field(i, f) => match &self.slot(frame, i, line)?.body {
                Body::Block(b) => {
                    b.f.get(f)
                        .copied()
                        .ok_or_else(|| Error::new(line, format!("`{i}` has no field `{f}`")))
                }
                Body::User(_, inner) => match inner.visible(f).map(|s| &s.body) {
                    Some(Body::Val(_, v)) => Ok(*v),
                    _ => Err(Error::new(line, format!("`{i}` has no field `{f}`"))),
                },
                Body::Val(..) => Err(Error::new(line, format!("`{i}` is not a function block"))),
            },
            Expr::Unary(op, a) => unary(*op, self.eval(frame, a, line)?, line),
            Expr::Binary(op, a, b) => {
                // AND and OR evaluate both sides, as the standard's operators are not short-circuit.
                let x = self.eval(frame, a, line)?;
                let y = self.eval(frame, b, line)?;
                binary(*op, x, y, line)
            }
            Expr::Call(n, args) => {
                let vals = args
                    .iter()
                    .map(|a| self.eval(frame, a, line))
                    .collect::<Result<Vec<_>, _>>()?;
                match self.user_fn(n) {
                    Some(p) if fn_arity(n).is_none() => self.call_function(p, &vals, line),
                    _ => call_fn(n, &vals, line),
                }
            }
        }
    }

    /// Run a user function on fresh variables and return what it assigned to its own name.
    fn call_function(&self, p: &Pou, args: &[Value], line: usize) -> Result<Value, Error> {
        self.tick(line)?;
        let mut f = self.build(&p.vars)?;
        let inputs = Self::fn_inputs(p);
        if inputs.len() != args.len() {
            return Err(Error::new(
                line,
                format!(
                    "{} takes {} argument(s), got {}",
                    p.name,
                    inputs.len(),
                    args.len()
                ),
            ));
        }
        for (v, a) in inputs.iter().zip(args) {
            self.assign(&mut f, &Target::Var(v.name.clone()), *a, line)?;
        }
        self.block(&mut f, &p.body)?;
        match f.get(&p.name).map(|s| &s.body) {
            Some(Body::Val(_, v)) => Ok(*v),
            _ => Err(Error::new(line, format!("`{}` has no result", p.name))),
        }
    }

    /// Write `v` to `t`. Whether the program may write it is the checker's business, not this.
    fn assign(&self, frame: &mut Frame, t: &Target, v: Value, line: usize) -> Result<(), Error> {
        match t {
            Target::Var(n) => {
                if let Some(Slot {
                    body: Body::Val(ty, cur),
                    ..
                }) = frame.get_mut(n)
                {
                    *cur = coerce(*ty, v, line)
                        .map_err(|e| Error::new(line, format!("`{n}`: {}", e.message)))?;
                    return Ok(());
                }
                Err(Error::new(line, format!("`{n}` is not declared")))
            }
            Target::Field(i, f) => {
                let slot = frame
                    .get_mut(i)
                    .ok_or_else(|| Error::new(line, format!("`{i}` is not declared")))?;
                match &mut slot.body {
                    Body::Block(b) => {
                        let (ty, _) = fb::field_ty(b.kind, f)
                            .ok_or_else(|| Error::new(line, format!("`{i}` has no field `{f}`")))?;
                        let c = coerce(ty, v, line)
                            .map_err(|e| Error::new(line, format!("`{i}.{f}`: {}", e.message)))?;
                        b.f.insert(f.clone(), c);
                    }
                    Body::User(_, inner) => {
                        if let Some(Slot {
                            class: Class::Input,
                            body: Body::Val(ty, cur),
                            ..
                        }) = inner.get_mut(f)
                        {
                            *cur = coerce(*ty, v, line).map_err(|e| {
                                Error::new(line, format!("`{i}.{f}`: {}", e.message))
                            })?;
                        } else {
                            return Err(Error::new(line, format!("`{i}` has no input `{f}`")));
                        }
                    }
                    Body::Val(..) => {}
                }
                Ok(())
            }
        }
    }

    fn tick(&self, line: usize) -> Result<(), Error> {
        let n = self.steps.get().saturating_add(1);
        self.steps.set(n);
        if n > MAX_STEPS {
            return Err(Error::new(
                line,
                format!("a scan ran more than {MAX_STEPS} statements; a loop does not end"),
            ));
        }
        Ok(())
    }

    fn block(&self, frame: &mut Frame, b: &[Stmt]) -> Result<Flow, Error> {
        for s in b {
            let f = self.stmt(frame, s)?;
            if f != Flow::Next {
                return Ok(f);
            }
        }
        Ok(Flow::Next)
    }

    fn cond(&self, frame: &Frame, e: &Expr, line: usize) -> Result<bool, Error> {
        truthy(self.eval(frame, e, line)?, line)
    }

    fn int(&self, frame: &Frame, e: &Expr, line: usize, what: &str) -> Result<i64, Error> {
        match self.eval(frame, e, line)? {
            Value::Int(i) => Ok(i),
            v => Err(Error::new(
                line,
                format!("{what} must be an integer, not {}", v.kind()),
            )),
        }
    }

    fn stmt(&self, frame: &mut Frame, s: &Stmt) -> Result<Flow, Error> {
        let line = s.line;
        self.tick(line)?;
        match &s.kind {
            StmtKind::Assign(t, e) => {
                let v = self.eval(frame, e, line)?;
                self.assign(frame, t, v, line)?;
            }
            StmtKind::If(arms, other) => {
                for (c, body) in arms {
                    if self.cond(frame, c, line)? {
                        return self.block(frame, body);
                    }
                }
                return self.block(frame, other);
            }
            StmtKind::Case(sel, cases, other) => {
                let v = self.int(frame, sel, line, "the CASE selector")?;
                for c in cases {
                    if c.labels.iter().any(|(a, b)| v >= *a && v <= *b) {
                        return self.block(frame, &c.body);
                    }
                }
                return self.block(frame, other);
            }
            StmtKind::For {
                var,
                from,
                to,
                by,
                body,
            } => {
                let (a, b) = (
                    self.int(frame, from, line, "the FOR start")?,
                    self.int(frame, to, line, "the FOR end")?,
                );
                let step = match by {
                    Some(e) => self.int(frame, e, line, "the BY step")?,
                    None => 1,
                };
                if step == 0 {
                    return Err(Error::new(line, "the BY step of a FOR loop is zero"));
                }
                let mut i = a;
                while (step > 0 && i <= b) || (step < 0 && i >= b) {
                    self.assign(frame, &Target::Var(var.clone()), Value::Int(i), line)?;
                    match self.block(frame, body)? {
                        Flow::Exit => break,
                        Flow::Return => return Ok(Flow::Return),
                        Flow::Next => {}
                    }
                    self.tick(line)?;
                    i = i
                        .checked_add(step)
                        .ok_or_else(|| Error::new(line, "the FOR counter overflowed"))?;
                }
            }
            StmtKind::While(c, body) => {
                while self.cond(frame, c, line)? {
                    match self.block(frame, body)? {
                        Flow::Exit => break,
                        Flow::Return => return Ok(Flow::Return),
                        Flow::Next => {}
                    }
                    self.tick(line)?;
                }
            }
            StmtKind::Repeat(body, c) => loop {
                match self.block(frame, body)? {
                    Flow::Exit => break,
                    Flow::Return => return Ok(Flow::Return),
                    Flow::Next => {}
                }
                self.tick(line)?;
                if self.cond(frame, c, line)? {
                    break;
                }
            },
            StmtKind::Exit => return Ok(Flow::Exit),
            StmtKind::Return => return Ok(Flow::Return),
            StmtKind::Call { inst, ins, outs } => {
                let mut vals = Vec::with_capacity(ins.len());
                for (n, e) in ins {
                    vals.push((n, self.eval(frame, e, line)?));
                }
                for (n, v) in vals {
                    self.assign(frame, &Target::Field(inst.clone(), n.clone()), v, line)?;
                }
                match frame.get_mut(inst).map(|s| &mut s.body) {
                    Some(Body::Block(b)) => b.run(self.time_us),
                    Some(Body::User(name, inner)) => {
                        let pou = self.pous.get(name).ok_or_else(|| {
                            Error::new(line, format!("`{name}` is not a function block"))
                        })?;
                        self.tick(line)?;
                        self.block(inner, &pou.body)?;
                    }
                    _ => {}
                }
                for (n, t) in outs {
                    let v = self.eval(frame, &Expr::Field(inst.clone(), n.clone()), line)?;
                    self.assign(frame, t, v, line)?;
                }
            }
        }
        Ok(Flow::Next)
    }
}

/// The names called as functions in an expression.
fn calls_in_expr(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Call(n, args) => {
            out.push(n.clone());
            args.iter().for_each(|a| calls_in_expr(a, out));
        }
        Expr::Unary(_, a) => calls_in_expr(a, out),
        Expr::Binary(_, a, b) => {
            calls_in_expr(a, out);
            calls_in_expr(b, out);
        }
        Expr::Lit(_) | Expr::Var(_) | Expr::Field(..) => {}
    }
}

/// The names called as functions anywhere in a block.
fn calls_in_block(b: &[Stmt], out: &mut Vec<String>) {
    for s in b {
        match &s.kind {
            StmtKind::Assign(_, e) => calls_in_expr(e, out),
            StmtKind::If(arms, other) => {
                for (c, body) in arms {
                    calls_in_expr(c, out);
                    calls_in_block(body, out);
                }
                calls_in_block(other, out);
            }
            StmtKind::Case(sel, cases, other) => {
                calls_in_expr(sel, out);
                for c in cases {
                    calls_in_block(&c.body, out);
                }
                calls_in_block(other, out);
            }
            StmtKind::For {
                from, to, by, body, ..
            } => {
                for e in [Some(from), Some(to), by.as_ref()].into_iter().flatten() {
                    calls_in_expr(e, out);
                }
                calls_in_block(body, out);
            }
            StmtKind::While(c, body) | StmtKind::Repeat(body, c) => {
                calls_in_expr(c, out);
                calls_in_block(body, out);
            }
            StmtKind::Call { ins, .. } => ins.iter().for_each(|(_, e)| calls_in_expr(e, out)),
            StmtKind::Exit | StmtKind::Return => {}
        }
    }
}
