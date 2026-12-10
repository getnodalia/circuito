// SPDX-License-Identifier: MIT OR Apache-2.0
//! The syntax tree of a Structured Text program.

use crate::value::{Ty, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Input,
    Output,
    Local,
    Constant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbKind {
    Ton,
    Tof,
    Tp,
    RTrig,
    FTrig,
    Ctu,
    Ctd,
    Ctud,
    Sr,
    Rs,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decl {
    Value(Ty),
    Block(FbKind),
}

#[derive(Debug, Clone)]
pub struct VarDecl {
    pub name: String,
    pub class: Class,
    pub decl: Decl,
    pub init: Option<Expr>,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Or,
    Xor,
    And,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Neg,
    Not,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Lit(Value),
    Var(String),
    Field(String, String),
    Unary(Op, Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

/// Where an assignment writes: a variable or a field of a function block instance.
#[derive(Debug, Clone)]
pub enum Target {
    Var(String),
    Field(String, String),
}

#[derive(Debug, Clone)]
pub struct Case {
    /// Inclusive ranges; a single label is a range of one.
    pub labels: Vec<(i64, i64)>,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub line: usize,
    pub kind: StmtKind,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Assign(Target, Expr),
    If(Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>),
    Case(Expr, Vec<Case>, Vec<Stmt>),
    For {
        var: String,
        from: Expr,
        to: Expr,
        by: Option<Expr>,
        body: Vec<Stmt>,
    },
    While(Expr, Vec<Stmt>),
    Repeat(Vec<Stmt>, Expr),
    Exit,
    Return,
    /// `inst(in := x, ...)`; `outs` are `out => target` bindings.
    Call {
        inst: String,
        ins: Vec<(String, Expr)>,
        outs: Vec<(String, Target)>,
    },
}

#[derive(Debug, Clone)]
pub struct Program {
    pub name: String,
    pub vars: Vec<VarDecl>,
    pub body: Vec<Stmt>,
}
