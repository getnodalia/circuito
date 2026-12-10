// SPDX-License-Identifier: MIT OR Apache-2.0
//! The scan-cycle interpreter.

use crate::ast::*;
use crate::fb::{self, Fb};
use crate::ops::{binary, call_fn, coerce, fn_arity, truthy, unary};
use crate::value::{Ty, Value};
use crate::Error;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Statements one scan may execute before it is stopped as a runaway loop.
pub const MAX_STEPS: u64 = 5_000_000;

#[derive(Debug, Clone)]
enum Body {
    Val(Ty, Value),
    Block(Fb),
}

#[derive(Debug, Clone)]
struct Slot {
    name: String,
    class: Class,
    body: Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Next,
    Exit,
    Return,
}

/// A program loaded into a simulated controller.
#[derive(Debug, Clone)]
pub struct Plc {
    prog: Arc<Program>,
    slots: Vec<Slot>,
    index: BTreeMap<String, usize>,
    time_us: i64,
    scans: u64,
    steps: u64,
}

/// A variable of the program as the outside world sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct VarInfo {
    pub name: String,
    pub class: Class,
    pub ty: String,
}

impl Plc {
    /// Check `prog` and set every variable to its initial value.
    pub fn new(prog: Program) -> Result<Plc, Error> {
        let mut plc = Plc {
            prog: Arc::new(prog.clone()),
            slots: Vec::new(),
            index: BTreeMap::new(),
            time_us: 0,
            scans: 0,
            steps: 0,
        };
        for v in &prog.vars {
            if plc.index.contains_key(&v.name) {
                return Err(Error::new(
                    v.line,
                    format!("`{}` is declared twice", v.name),
                ));
            }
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
                Decl::Value(t) => {
                    let val = match &v.init {
                        Some(e) => {
                            let x = plc.eval(e, v.line)?;
                            coerce(*t, x, v.line)?
                        }
                        None => t.default_value(),
                    };
                    Body::Val(*t, val)
                }
            };
            plc.index.insert(v.name.clone(), plc.slots.len());
            plc.slots.push(Slot {
                name: v.name.clone(),
                class: v.class,
                body,
            });
        }
        plc.check_block(&prog.body, &mut Vec::new())?;
        Ok(plc)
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
        self.slots
            .iter()
            .map(|s| VarInfo {
                name: s.name.clone(),
                class: s.class,
                ty: match &s.body {
                    Body::Val(t, _) => t.name().to_string(),
                    Body::Block(b) => format!("{:?}", b.kind).to_uppercase(),
                },
            })
            .collect()
    }

    /// The value of a variable (`name`) or of an output of a block instance (`name.Q`).
    pub fn get(&self, name: &str) -> Option<Value> {
        let name = name.to_uppercase();
        if let Some((inst, field)) = name.split_once('.') {
            match &self.slots.get(*self.index.get(inst)?)?.body {
                Body::Block(b) if !field.starts_with('_') => b.f.get(field).copied(),
                _ => None,
            }
        } else {
            match &self.slots.get(*self.index.get(&name)?)?.body {
                Body::Val(_, v) => Some(*v),
                Body::Block(_) => None,
            }
        }
    }

    /// Names of every readable value: variables, then `inst.output` for each block.
    pub fn signals(&self) -> Vec<String> {
        let mut out = Vec::new();
        for s in &self.slots {
            match &s.body {
                Body::Val(..) => out.push(s.name.clone()),
                Body::Block(b) => {
                    for (n, _) in fb::outputs(b.kind) {
                        out.push(format!("{}.{n}", s.name));
                    }
                }
            }
        }
        out
    }

    /// Give an input variable a value from outside (a sensor). Only VAR_INPUT can be set.
    pub fn set_input(&mut self, name: &str, v: Value) -> Result<(), Error> {
        let key = name.to_uppercase();
        let idx = *self
            .index
            .get(&key)
            .ok_or_else(|| Error::new(0, format!("there is no variable `{name}`")))?;
        let slot = self
            .slots
            .get_mut(idx)
            .ok_or_else(|| Error::new(0, "no such variable"))?;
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
            Body::Block(_) => Err(Error::new(0, format!("`{name}` is a function block"))),
        }
    }

    /// The type of a VAR_INPUT, `None` when `name` is not one.
    pub fn input_type(&self, name: &str) -> Option<Ty> {
        match &self.slots.get(*self.index.get(&name.to_uppercase())?)? {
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
        self.steps = 0;
        let prog = self.prog.clone();
        self.block(&prog.body)?;
        Ok(())
    }

    fn slot(&self, name: &str, line: usize) -> Result<&Slot, Error> {
        self.index
            .get(name)
            .and_then(|i| self.slots.get(*i))
            .ok_or_else(|| Error::new(line, format!("`{name}` is not declared")))
    }

    // ---- checking, so a mistake in a branch that never runs is still reported ----

    fn check_expr(&self, e: &Expr, line: usize) -> Result<(), Error> {
        match e {
            Expr::Lit(_) => Ok(()),
            Expr::Var(n) => match &self.slot(n, line)?.body {
                Body::Val(..) => Ok(()),
                Body::Block(_) => Err(Error::new(
                    line,
                    format!("`{n}` is a function block; read one of its outputs, as `{n}.Q`"),
                )),
            },
            Expr::Field(i, f) => self.check_field(i, f, line, false).map(|_| ()),
            Expr::Unary(_, a) => self.check_expr(a, line),
            Expr::Binary(_, a, b) => self
                .check_expr(a, line)
                .and_then(|_| self.check_expr(b, line)),
            Expr::Call(n, args) => {
                let Some((lo, hi)) = fn_arity(n) else {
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
                args.iter().try_for_each(|a| self.check_expr(a, line))
            }
        }
    }

    fn check_field(
        &self,
        inst: &str,
        field: &str,
        line: usize,
        writing: bool,
    ) -> Result<Ty, Error> {
        match &self.slot(inst, line)?.body {
            Body::Block(b) => {
                match fb::field_ty(b.kind, field) {
                    Some((t, is_input)) => {
                        if writing && !is_input {
                            return Err(Error::new(line, format!("`{inst}.{field}` is an output of the block; it cannot be written")));
                        }
                        Ok(t)
                    }
                    None => Err(Error::new(line, format!("`{inst}` has no field `{field}`"))),
                }
            }
            Body::Val(..) => Err(Error::new(
                line,
                format!("`{inst}` is not a function block"),
            )),
        }
    }

    fn check_target(&self, t: &Target, line: usize) -> Result<(), Error> {
        match t {
            Target::Var(n) => {
                let s = self.slot(n, line)?;
                match (&s.body, s.class) {
                    (Body::Block(_), _) => Err(Error::new(
                        line,
                        format!(
                            "`{n}` is a function block; assign to one of its inputs, as `{n}.IN`"
                        ),
                    )),
                    (_, Class::Input) => Err(Error::new(
                        line,
                        format!("`{n}` is a VAR_INPUT; the program may not write it"),
                    )),
                    (_, Class::Constant) => Err(Error::new(line, format!("`{n}` is CONSTANT"))),
                    _ => Ok(()),
                }
            }
            Target::Field(i, f) => self.check_field(i, f, line, true).map(|_| ()),
        }
    }

    fn check_block(&self, b: &[Stmt], loops: &mut Vec<String>) -> Result<(), Error> {
        for s in b {
            let l = s.line;
            match &s.kind {
                StmtKind::Assign(t, e) => {
                    self.check_target(t, l)?;
                    self.check_expr(e, l)?;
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
                        if let Body::Val(ty, _) = &self.slot(n, l)?.body {
                            coerce(*ty, v, l)
                                .map_err(|e| Error::new(l, format!("`{n}`: {}", e.message)))?;
                        }
                    }
                }
                StmtKind::If(arms, other) => {
                    for (c, body) in arms {
                        self.check_expr(c, l)?;
                        self.check_block(body, loops)?;
                    }
                    self.check_block(other, loops)?;
                }
                StmtKind::Case(sel, cases, other) => {
                    self.check_expr(sel, l)?;
                    for c in cases {
                        self.check_block(&c.body, loops)?;
                    }
                    self.check_block(other, loops)?;
                }
                StmtKind::For {
                    var,
                    from,
                    to,
                    by,
                    body,
                } => {
                    self.check_target(&Target::Var(var.clone()), l)?;
                    if !matches!(&self.slot(var, l)?.body, Body::Val(t, _) if t.range().is_some()) {
                        return Err(Error::new(
                            l,
                            format!("the FOR counter `{var}` must be an integer variable"),
                        ));
                    }
                    for e in [Some(from), Some(to), by.as_ref()].into_iter().flatten() {
                        self.check_expr(e, l)?;
                    }
                    loops.push(var.clone());
                    self.check_block(body, loops)?;
                    loops.pop();
                }
                StmtKind::While(c, body) => {
                    self.check_expr(c, l)?;
                    loops.push(String::new());
                    self.check_block(body, loops)?;
                    loops.pop();
                }
                StmtKind::Repeat(body, c) => {
                    loops.push(String::new());
                    self.check_block(body, loops)?;
                    loops.pop();
                    self.check_expr(c, l)?;
                }
                StmtKind::Exit => {
                    if loops.is_empty() {
                        return Err(Error::new(l, "EXIT is only allowed inside a loop"));
                    }
                }
                StmtKind::Return => {}
                StmtKind::Call { inst, ins, outs } => {
                    let Body::Block(b) = &self.slot(inst, l)?.body else {
                        return Err(Error::new(
                            l,
                            format!("`{inst}` is not a function block, so it cannot be called"),
                        ));
                    };
                    for (n, e) in ins {
                        match fb::field_ty(b.kind, n) {
                            Some((_, true)) => {}
                            _ => return Err(Error::new(l, format!("`{inst}` has no input `{n}`"))),
                        }
                        self.check_expr(e, l)?;
                    }
                    for (n, t) in outs {
                        match fb::field_ty(b.kind, n) {
                            Some((_, false)) => {}
                            _ => {
                                return Err(Error::new(l, format!("`{inst}` has no output `{n}`")))
                            }
                        }
                        self.check_target(t, l)?;
                    }
                }
            }
        }
        Ok(())
    }

    // ---- running ----

    fn eval(&self, e: &Expr, line: usize) -> Result<Value, Error> {
        match e {
            Expr::Lit(v) => Ok(*v),
            Expr::Var(n) => match &self.slot(n, line)?.body {
                Body::Val(_, v) => Ok(*v),
                Body::Block(_) => Err(Error::new(line, format!("`{n}` is a function block"))),
            },
            Expr::Field(i, f) => match &self.slot(i, line)?.body {
                Body::Block(b) => {
                    b.f.get(f)
                        .copied()
                        .ok_or_else(|| Error::new(line, format!("`{i}` has no field `{f}`")))
                }
                Body::Val(..) => Err(Error::new(line, format!("`{i}` is not a function block"))),
            },
            Expr::Unary(op, a) => unary(*op, self.eval(a, line)?, line),
            Expr::Binary(op, a, b) => {
                // AND and OR evaluate both sides, as the standard's operators are not short-circuit.
                let x = self.eval(a, line)?;
                let y = self.eval(b, line)?;
                binary(*op, x, y, line)
            }
            Expr::Call(n, args) => {
                let vals = args
                    .iter()
                    .map(|a| self.eval(a, line))
                    .collect::<Result<Vec<_>, _>>()?;
                call_fn(n, &vals, line)
            }
        }
    }

    fn assign(&mut self, t: &Target, v: Value, line: usize) -> Result<(), Error> {
        match t {
            Target::Var(n) => {
                let idx = *self
                    .index
                    .get(n)
                    .ok_or_else(|| Error::new(line, format!("`{n}` is not declared")))?;
                if let Some(Slot {
                    body: Body::Val(ty, cur),
                    ..
                }) = self.slots.get_mut(idx)
                {
                    *cur = coerce(*ty, v, line)
                        .map_err(|e| Error::new(line, format!("`{n}`: {}", e.message)))?;
                }
                Ok(())
            }
            Target::Field(i, f) => {
                let idx = *self
                    .index
                    .get(i)
                    .ok_or_else(|| Error::new(line, format!("`{i}` is not declared")))?;
                if let Some(Slot {
                    body: Body::Block(b),
                    ..
                }) = self.slots.get_mut(idx)
                {
                    let (ty, _) = fb::field_ty(b.kind, f)
                        .ok_or_else(|| Error::new(line, format!("`{i}` has no field `{f}`")))?;
                    let c = coerce(ty, v, line)
                        .map_err(|e| Error::new(line, format!("`{i}.{f}`: {}", e.message)))?;
                    b.f.insert(f.clone(), c);
                }
                Ok(())
            }
        }
    }

    fn tick(&mut self, line: usize) -> Result<(), Error> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(Error::new(
                line,
                format!("a scan ran more than {MAX_STEPS} statements; a loop does not end"),
            ));
        }
        Ok(())
    }

    fn block(&mut self, b: &[Stmt]) -> Result<Flow, Error> {
        for s in b {
            let f = self.stmt(s)?;
            if f != Flow::Next {
                return Ok(f);
            }
        }
        Ok(Flow::Next)
    }

    fn cond(&self, e: &Expr, line: usize) -> Result<bool, Error> {
        truthy(self.eval(e, line)?, line)
    }

    fn int(&self, e: &Expr, line: usize, what: &str) -> Result<i64, Error> {
        match self.eval(e, line)? {
            Value::Int(i) => Ok(i),
            v => Err(Error::new(
                line,
                format!("{what} must be an integer, not {}", v.kind()),
            )),
        }
    }

    fn stmt(&mut self, s: &Stmt) -> Result<Flow, Error> {
        let line = s.line;
        self.tick(line)?;
        match &s.kind {
            StmtKind::Assign(t, e) => {
                let v = self.eval(e, line)?;
                self.assign(t, v, line)?;
            }
            StmtKind::If(arms, other) => {
                for (c, body) in arms {
                    if self.cond(c, line)? {
                        return self.block(body);
                    }
                }
                return self.block(other);
            }
            StmtKind::Case(sel, cases, other) => {
                let v = self.int(sel, line, "the CASE selector")?;
                for c in cases {
                    if c.labels.iter().any(|(a, b)| v >= *a && v <= *b) {
                        return self.block(&c.body);
                    }
                }
                return self.block(other);
            }
            StmtKind::For {
                var,
                from,
                to,
                by,
                body,
            } => {
                let (a, b) = (
                    self.int(from, line, "the FOR start")?,
                    self.int(to, line, "the FOR end")?,
                );
                let step = match by {
                    Some(e) => self.int(e, line, "the BY step")?,
                    None => 1,
                };
                if step == 0 {
                    return Err(Error::new(line, "the BY step of a FOR loop is zero"));
                }
                let mut i = a;
                while (step > 0 && i <= b) || (step < 0 && i >= b) {
                    self.assign(&Target::Var(var.clone()), Value::Int(i), line)?;
                    match self.block(body)? {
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
                while self.cond(c, line)? {
                    match self.block(body)? {
                        Flow::Exit => break,
                        Flow::Return => return Ok(Flow::Return),
                        Flow::Next => {}
                    }
                    self.tick(line)?;
                }
            }
            StmtKind::Repeat(body, c) => loop {
                match self.block(body)? {
                    Flow::Exit => break,
                    Flow::Return => return Ok(Flow::Return),
                    Flow::Next => {}
                }
                self.tick(line)?;
                if self.cond(c, line)? {
                    break;
                }
            },
            StmtKind::Exit => return Ok(Flow::Exit),
            StmtKind::Return => return Ok(Flow::Return),
            StmtKind::Call { inst, ins, outs } => {
                for (n, e) in ins {
                    let v = self.eval(e, line)?;
                    self.assign(&Target::Field(inst.clone(), n.clone()), v, line)?;
                }
                let now = self.time_us;
                if let Some(Slot {
                    body: Body::Block(b),
                    ..
                }) = self
                    .index
                    .get(inst)
                    .copied()
                    .and_then(|i| self.slots.get_mut(i))
                {
                    b.run(now);
                }
                for (n, t) in outs {
                    let v = self.eval(&Expr::Field(inst.clone(), n.clone()), line)?;
                    self.assign(t, v, line)?;
                }
            }
        }
        Ok(Flow::Next)
    }
}
