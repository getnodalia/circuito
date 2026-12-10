// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ladder diagrams written as text, compiled to the same syntax tree as Structured Text so that
//! both run in the same scan cycle.
//!
//! ```text
//! LADDER motor
//!   VAR_INPUT start_pb : BOOL; stop_pb : BOOL; END_VAR
//!   VAR_OUTPUT run : BOOL; END_VAR
//!   VAR delay : TON; END_VAR
//!   RUNG
//!     [ start_pb | run ] /stop_pb -> ( run )
//!   END_RUNG
//!   RUNG
//!     run BOX TON delay ( PT := T#3s ) -> ( lamp ) ( /idle )
//!   END_RUNG
//! END_LADDER
//! ```
//!
//! A rung is a chain read left to right: `x` is a normally open contact, `/x` a normally closed
//! one, `RISING x` and `FALLING x` contact on an edge, `{ expression }` on any BOOL expression,
//! `[ chain | chain ]` a parallel branch (an empty branch is a plain wire) and `BOX TYPE name
//! ( arg := value )` a standard block fed by the power flow. After `->` come the coils: `( y )`,
//! `( /y )` negated, `( S y )` set and `( R y )` reset.

use super::P;
use crate::ast::*;
use crate::lex::Tok;
use crate::value::{Ty, Value};
use crate::Error;

/// Elements one rung may hold; bounds the depth of the expressions a rung compiles to.
const MAX_ELEMENTS: usize = 500;

#[derive(Default)]
struct Gen {
    vars: Vec<VarDecl>,
    body: Vec<Stmt>,
    rung: usize,
    node: usize,
    edge: usize,
    elements: usize,
}

impl Gen {
    fn local(&mut self, name: &str, decl: Decl, line: usize) {
        self.vars.push(VarDecl {
            name: name.to_string(),
            class: Class::Local,
            decl,
            init: None,
            line,
        });
    }

    fn push(&mut self, line: usize, kind: StmtKind) {
        self.body.push(Stmt { line, kind });
    }

    fn element(&mut self, line: usize) -> Result<(), Error> {
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return Err(Error::new(
                line,
                "a rung has more than 500 elements; split it into several rungs",
            ));
        }
        Ok(())
    }
}

fn truth() -> Expr {
    Expr::Lit(Value::Bool(true))
}

fn and(a: Expr, b: Expr) -> Expr {
    match a {
        Expr::Lit(Value::Bool(true)) => b,
        a => Expr::Binary(Op::And, Box::new(a), Box::new(b)),
    }
}

fn or(a: Expr, b: Expr) -> Expr {
    Expr::Binary(Op::Or, Box::new(a), Box::new(b))
}

/// `(input, output)` the power flow uses on a standard block.
fn box_ports(ty: &str) -> Option<(&'static str, &'static str)> {
    Some(match ty {
        "TON" | "TOF" | "TP" => ("IN", "Q"),
        "R_TRIG" | "F_TRIG" => ("CLK", "Q"),
        "CTU" => ("CU", "Q"),
        "CTD" => ("CD", "Q"),
        "SR" => ("S1", "Q1"),
        "RS" => ("S", "Q1"),
        _ => return None,
    })
}

enum Coil {
    Normal,
    Negated,
    Set,
    Reset,
}

impl P {
    pub(super) fn ladder(&mut self) -> Result<Program, Error> {
        self.expect_kw("LADDER")?;
        let name = self.ident()?;
        let mut vars = self.var_sections()?;
        let mut g = Gen::default();
        while self.is_kw("RUNG") {
            self.rung(&mut g)?;
        }
        self.expect_kw("END_LADDER")?;
        vars.extend(g.vars);
        Ok(Program {
            name,
            vars,
            body: g.body,
            pous: Vec::new(),
        })
    }

    fn rung(&mut self, g: &mut Gen) -> Result<(), Error> {
        let line = self.line();
        self.i += 1;
        g.rung += 1;
        g.elements = 0;
        let name = format!("RUNG_{}", g.rung);
        let flow = self.chain(g, truth())?;
        g.local(&name, Decl::Value(Ty::Bool), line);
        g.push(line, StmtKind::Assign(Target::Var(name.clone()), flow));
        if self.eat_sym("->") {
            if !self.is_sym("(") {
                return Err(self.err("expected a coil such as `( y )` after `->`"));
            }
            while self.is_sym("(") {
                self.coil(g, &name)?;
            }
        }
        if !self.is_kw("END_RUNG") {
            return Err(self.err(format!(
                "expected a contact, a branch, a BOX, `->` or END_RUNG but found {}",
                self.describe()
            )));
        }
        self.i += 1;
        Ok(())
    }

    fn coil(&mut self, g: &mut Gen, rung: &str) -> Result<(), Error> {
        let line = self.line();
        self.expect_sym("(")?;
        let two_names = matches!(
            (self.peek(), self.t.get(self.i + 1).map(|t| &t.tok)),
            (Tok::Ident(_), Some(Tok::Ident(_)))
        );
        let kind = if self.eat_sym("/") {
            Coil::Negated
        } else if two_names && self.is_kw("S") {
            self.i += 1;
            Coil::Set
        } else if two_names && self.is_kw("R") {
            self.i += 1;
            Coil::Reset
        } else {
            Coil::Normal
        };
        let target = self.target()?;
        self.expect_sym(")")?;
        let flow = Expr::Var(rung.to_string());
        let stmt = |kind| Stmt { line, kind };
        let kind = match kind {
            Coil::Normal => StmtKind::Assign(target, flow),
            Coil::Negated => StmtKind::Assign(target, Expr::Unary(Op::Not, Box::new(flow))),
            Coil::Set => StmtKind::If(
                vec![(
                    flow,
                    vec![stmt(StmtKind::Assign(target, Expr::Lit(Value::Bool(true))))],
                )],
                Vec::new(),
            ),
            Coil::Reset => StmtKind::If(
                vec![(
                    flow,
                    vec![stmt(StmtKind::Assign(
                        target,
                        Expr::Lit(Value::Bool(false)),
                    ))],
                )],
                Vec::new(),
            ),
        };
        g.push(line, kind);
        Ok(())
    }

    fn contact_ref(&mut self) -> Result<Expr, Error> {
        let n = self.ident()?;
        if self.eat_sym(".") {
            let f = self.ident()?;
            Ok(Expr::Field(n, f))
        } else {
            Ok(Expr::Var(n))
        }
    }

    /// Elements in series, starting from `flow`; returns the power flow at their end.
    fn chain(&mut self, g: &mut Gen, mut flow: Expr) -> Result<Expr, Error> {
        loop {
            let line = self.line();
            match self.peek().clone() {
                Tok::Sym("[") => {
                    g.element(line)?;
                    self.i += 1;
                    self.enter()?;
                    // Branches start from a named node, so a long rung does not copy its own
                    // expression once per branch.
                    let base = match flow {
                        Expr::Lit(_) | Expr::Var(_) => flow,
                        other => {
                            g.node += 1;
                            let name = format!("NODE_{}", g.node);
                            g.local(&name, Decl::Value(Ty::Bool), line);
                            g.push(line, StmtKind::Assign(Target::Var(name.clone()), other));
                            Expr::Var(name)
                        }
                    };
                    let mut ends = Vec::new();
                    loop {
                        ends.push(self.chain(g, base.clone())?);
                        if !self.eat_sym("|") {
                            break;
                        }
                    }
                    self.expect_sym("]")?;
                    self.depth -= 1;
                    let mut it = ends.into_iter();
                    let first = it.next().unwrap_or(base);
                    flow = it.fold(first, or);
                }
                Tok::Sym("/") => {
                    g.element(line)?;
                    self.i += 1;
                    let r = self.contact_ref()?;
                    flow = and(flow, Expr::Unary(Op::Not, Box::new(r)));
                }
                Tok::Sym("{") => {
                    g.element(line)?;
                    self.i += 1;
                    self.ops = 0;
                    let e = self.expr()?;
                    self.expect_sym("}")?;
                    flow = and(flow, e);
                }
                Tok::Ident(k) if k == "RISING" || k == "FALLING" => {
                    g.element(line)?;
                    self.i += 1;
                    let r = self.contact_ref()?;
                    g.edge += 1;
                    let name = format!("EDGE_{}", g.edge);
                    let kind = if k == "RISING" {
                        FbKind::RTrig
                    } else {
                        FbKind::FTrig
                    };
                    g.local(&name, Decl::Block(kind), line);
                    g.push(
                        line,
                        StmtKind::Call {
                            inst: name.clone(),
                            ins: vec![("CLK".to_string(), r)],
                            outs: Vec::new(),
                        },
                    );
                    flow = and(flow, Expr::Field(name, "Q".to_string()));
                }
                Tok::Ident(k) if k == "BOX" => {
                    g.element(line)?;
                    self.i += 1;
                    flow = self.boxed(g, flow)?;
                }
                Tok::Ident(k) if !matches!(k.as_str(), "END_RUNG" | "RUNG" | "END_LADDER") => {
                    g.element(line)?;
                    let r = self.contact_ref()?;
                    flow = and(flow, r);
                }
                _ => return Ok(flow),
            }
        }
    }

    /// `BOX TYPE name ( arg := value, out => target )`: the power flow feeds the block's main
    /// input and its main output is the power flow afterwards.
    fn boxed(&mut self, g: &mut Gen, flow: Expr) -> Result<Expr, Error> {
        let line = self.line();
        let ty = self.ident()?;
        let Some((main_in, main_out)) = box_ports(&ty) else {
            return Err(Error::new(
                line,
                format!("BOX supports TON TOF TP R_TRIG F_TRIG CTU CTD SR RS, not `{ty}`; use Structured Text for other blocks"),
            ));
        };
        let inst = self.ident()?;
        let mut ins = vec![(main_in.to_string(), flow)];
        let mut outs = Vec::new();
        if self.eat_sym("(") {
            if !self.is_sym(")") {
                loop {
                    let n = self.ident()?;
                    self.ops = 0;
                    if self.eat_sym(":=") {
                        if n == main_in {
                            return Err(self.err(format!(
                                "`{n}` is fed by the power flow of the rung; do not set it"
                            )));
                        }
                        ins.push((n, self.expr()?));
                    } else if self.eat_sym("=>") {
                        outs.push((n, self.target()?));
                    } else {
                        return Err(self
                            .err("write each argument as `name := value` or `name => variable`"));
                    }
                    if !self.eat_sym(",") {
                        break;
                    }
                }
            }
            self.expect_sym(")")?;
        }
        g.push(
            line,
            StmtKind::Call {
                inst: inst.clone(),
                ins,
                outs,
            },
        );
        Ok(Expr::Field(inst, main_out.to_string()))
    }
}
