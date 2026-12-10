// SPDX-License-Identifier: MIT OR Apache-2.0
//! Structured Text parser: one `PROGRAM ... END_PROGRAM`.

use crate::ast::*;
use crate::lex::{lex, Tok, Token};
use crate::value::{Ty, Value};
use crate::Error;

mod ladder;

const MAX_DEPTH: usize = 64;
const MAX_OPS: usize = 500;

struct P {
    /// Names of the function blocks written in the file, so a variable may use one before its definition.
    user_fbs: Vec<String>,
    t: Vec<Token>,
    i: usize,
    depth: usize,
    /// Operators read in the current expression; bounds the depth of its tree.
    ops: usize,
}

/// Read a Structured Text program.
pub fn parse(src: &str) -> Result<Program, Error> {
    let t = lex(src)?;
    let user_fbs = t
        .windows(2)
        .filter_map(|w| match (&w[0].tok, &w[1].tok) {
            (Tok::Ident(k), Tok::Ident(n)) if k == "FUNCTION_BLOCK" => Some(n.clone()),
            _ => None,
        })
        .collect();
    let mut p = P {
        user_fbs,
        t,
        i: 0,
        depth: 0,
        ops: 0,
    };
    p.file()
}

impl P {
    fn peek(&self) -> &Tok {
        self.t.get(self.i).map_or(&Tok::Eof, |t| &t.tok)
    }

    fn line(&self) -> usize {
        self.t.get(self.i).or(self.t.last()).map_or(1, |t| t.line)
    }

    fn err(&self, m: impl Into<String>) -> Error {
        Error::new(self.line(), m)
    }

    fn bump(&mut self) -> Tok {
        let t = self.peek().clone();
        if self.i < self.t.len() {
            self.i += 1;
        }
        t
    }

    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Sym(x) if *x == s)
    }

    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Ident(x) if x == k)
    }

    fn eat_sym(&mut self, s: &str) -> bool {
        let hit = self.is_sym(s);
        if hit {
            self.i += 1;
        }
        hit
    }

    fn eat_kw(&mut self, k: &str) -> bool {
        let hit = self.is_kw(k);
        if hit {
            self.i += 1;
        }
        hit
    }

    fn describe(&self) -> String {
        match self.peek() {
            Tok::Ident(s) => format!("`{s}`"),
            Tok::Int(v) => format!("`{v}`"),
            Tok::Real(v) => format!("`{v}`"),
            Tok::Time(_) => "a duration".into(),
            Tok::Sym(s) => format!("`{s}`"),
            Tok::Eof => "the end of the program".into(),
        }
    }

    fn expect_sym(&mut self, s: &str) -> Result<(), Error> {
        if self.eat_sym(s) {
            Ok(())
        } else {
            Err(self.err(format!("expected `{s}` but found {}", self.describe())))
        }
    }

    fn expect_kw(&mut self, k: &str) -> Result<(), Error> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            Err(self.err(format!("expected `{k}` but found {}", self.describe())))
        }
    }

    fn ident(&mut self) -> Result<String, Error> {
        match self.peek().clone() {
            Tok::Ident(s) if !is_reserved(&s) => {
                self.i += 1;
                Ok(s)
            }
            _ => Err(self.err(format!("expected a name but found {}", self.describe()))),
        }
    }

    fn enter(&mut self) -> Result<(), Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err("nesting is deeper than 64 levels"));
        }
        Ok(())
    }

    /// The whole file: any number of functions and function blocks and exactly one program.
    fn file(&mut self) -> Result<Program, Error> {
        let mut pous = Vec::new();
        let mut prog = None;
        loop {
            if self.is_kw("FUNCTION") {
                pous.push(self.pou(true)?);
            } else if self.is_kw("FUNCTION_BLOCK") {
                pous.push(self.pou(false)?);
            } else if self.is_kw("PROGRAM") || self.is_kw("LADDER") {
                if prog.is_some() {
                    return Err(self.err("only one PROGRAM or LADDER per file is supported"));
                }
                prog = Some(if self.is_kw("LADDER") {
                    self.ladder()?
                } else {
                    self.program()?
                });
            } else if self.peek() == &Tok::Eof {
                break;
            } else {
                return Err(self.err(format!(
                    "expected PROGRAM, LADDER, FUNCTION or FUNCTION_BLOCK but found {}",
                    self.describe()
                )));
            }
        }
        let mut prog = prog.ok_or_else(|| self.err("the file has no PROGRAM or LADDER"))?;
        prog.pous = pous;
        Ok(prog)
    }

    /// The `VAR ... END_VAR` sections up to the first statement.
    fn var_sections(&mut self) -> Result<Vec<VarDecl>, Error> {
        let mut vars = Vec::new();
        loop {
            let class = if self.is_kw("VAR_INPUT") {
                Class::Input
            } else if self.is_kw("VAR_OUTPUT") {
                Class::Output
            } else if self.is_kw("VAR") {
                Class::Local
            } else if self.is_kw("VAR_IN_OUT")
                || self.is_kw("VAR_GLOBAL")
                || self.is_kw("VAR_TEMP")
                || self.is_kw("VAR_EXTERNAL")
            {
                return Err(self.err(format!(
                    "{} is not supported; use VAR_INPUT, VAR_OUTPUT or VAR",
                    self.describe()
                )));
            } else {
                break;
            };
            self.i += 1;
            let mut class = class;
            loop {
                if self.eat_kw("CONSTANT") {
                    class = Class::Constant;
                } else if self.eat_kw("RETAIN") || self.eat_kw("PERSISTENT") {
                    // No power cycle is simulated, so retention changes nothing.
                } else {
                    break;
                }
            }
            while !self.is_kw("END_VAR") {
                if self.peek() == &Tok::Eof {
                    return Err(self.err("the program ends before END_VAR"));
                }
                self.decl(class, &mut vars)?;
            }
            self.i += 1;
        }
        Ok(vars)
    }

    fn program(&mut self) -> Result<Program, Error> {
        self.expect_kw("PROGRAM")?;
        let name = self.ident()?;
        let vars = self.var_sections()?;
        let body = self.block(&["END_PROGRAM"])?;
        self.expect_kw("END_PROGRAM")?;
        Ok(Program {
            name,
            vars,
            body,
            pous: Vec::new(),
        })
    }

    /// `FUNCTION name : TYPE ... END_FUNCTION` or `FUNCTION_BLOCK name ... END_FUNCTION_BLOCK`.
    fn pou(&mut self, function: bool) -> Result<Pou, Error> {
        let line = self.line();
        self.i += 1;
        let name = self.ident()?;
        let kind = if function {
            self.expect_sym(":")?;
            let tname = match self.bump() {
                Tok::Ident(s) => s,
                _ => return Err(self.err("expected the type the function returns")),
            };
            let Some(ty) = Ty::from_name(&tname) else {
                return Err(Error::new(
                    line,
                    format!("a function returns an elementary type, not `{tname}`"),
                ));
            };
            PouKind::Function(ty)
        } else {
            PouKind::Block
        };
        let mut vars = self.var_sections()?;
        if let PouKind::Function(ty) = kind {
            // The result is a variable named after the function, as the standard defines.
            vars.insert(
                0,
                VarDecl {
                    name: name.clone(),
                    class: Class::Output,
                    decl: Decl::Value(ty),
                    init: None,
                    line,
                },
            );
        }
        let end = if function {
            "END_FUNCTION"
        } else {
            "END_FUNCTION_BLOCK"
        };
        let body = self.block(&[end])?;
        self.expect_kw(end)?;
        Ok(Pou {
            name,
            kind,
            vars,
            body,
            line,
        })
    }

    fn decl(&mut self, class: Class, vars: &mut Vec<VarDecl>) -> Result<(), Error> {
        let line = self.line();
        let mut names = vec![self.ident()?];
        while self.eat_sym(",") {
            names.push(self.ident()?);
        }
        if self.is_kw("AT") {
            return Err(self
                .err("located variables (`AT %...`) are not supported; give the inputs by name"));
        }
        self.expect_sym(":")?;
        let tname = match self.bump() {
            Tok::Ident(s) => s,
            _ => return Err(self.err("expected a type name")),
        };
        let decl = if let Some(t) = Ty::from_name(&tname) {
            Decl::Value(t)
        } else if let Some(k) = crate::fb::kind_of(&tname) {
            Decl::Block(k)
        } else if self.user_fbs.contains(&tname) {
            Decl::User(tname)
        } else if tname == "ARRAY" || tname == "STRING" || tname == "STRUCT" || tname == "WSTRING" {
            return Err(Error::new(
                line,
                format!("{tname} variables are not supported yet"),
            ));
        } else {
            return Err(Error::new(
                line,
                format!("unknown type `{tname}` (supported: BOOL, SINT, INT, DINT, LINT, USINT, UINT, UDINT, REAL, LREAL, TIME, the standard blocks TON TOF TP R_TRIG F_TRIG CTU CTD CTUD SR RS and the FUNCTION_BLOCKs of the file)"),
            ));
        };
        self.ops = 0;
        let init = if self.eat_sym(":=") {
            if matches!(decl, Decl::Block(_) | Decl::User(_)) {
                return Err(self.err("a function block instance cannot take an initial value here; set its inputs in the program"));
            }
            Some(self.expr()?)
        } else {
            None
        };
        self.expect_sym(";")?;
        for name in names {
            vars.push(VarDecl {
                name,
                class,
                decl: decl.clone(),
                init: init.clone(),
                line,
            });
        }
        Ok(())
    }

    /// Statements up to (not including) one of `stops`.
    fn block(&mut self, stops: &[&str]) -> Result<Vec<Stmt>, Error> {
        self.enter()?;
        let mut out = Vec::new();
        loop {
            if let Tok::Ident(k) = self.peek() {
                if stops.contains(&k.as_str()) {
                    break;
                }
            }
            if self.peek() == &Tok::Eof {
                return Err(self.err(format!(
                    "the program ends before {}",
                    stops.first().unwrap_or(&"the end")
                )));
            }
            if self.eat_sym(";") {
                continue;
            }
            out.push(self.stmt()?);
        }
        self.depth -= 1;
        Ok(out)
    }

    fn stmt(&mut self) -> Result<Stmt, Error> {
        self.ops = 0;
        let line = self.line();
        let kind = match self.peek().clone() {
            Tok::Ident(k) => match k.as_str() {
                "IF" => self.if_stmt()?,
                "CASE" => self.case_stmt()?,
                "FOR" => self.for_stmt()?,
                "WHILE" => {
                    self.i += 1;
                    let c = self.expr()?;
                    self.expect_kw("DO")?;
                    let b = self.block(&["END_WHILE"])?;
                    self.i += 1;
                    self.semi()?;
                    StmtKind::While(c, b)
                }
                "REPEAT" => {
                    self.i += 1;
                    let b = self.block(&["UNTIL"])?;
                    self.i += 1;
                    let c = self.expr()?;
                    self.expect_kw("END_REPEAT")?;
                    self.semi()?;
                    StmtKind::Repeat(b, c)
                }
                "EXIT" => {
                    self.i += 1;
                    self.semi()?;
                    StmtKind::Exit
                }
                "RETURN" => {
                    self.i += 1;
                    self.semi()?;
                    StmtKind::Return
                }
                _ => self.simple()?,
            },
            _ => {
                return Err(self.err(format!(
                    "expected a statement but found {}",
                    self.describe()
                )))
            }
        };
        Ok(Stmt { line, kind })
    }

    fn semi(&mut self) -> Result<(), Error> {
        self.expect_sym(";")
    }

    fn target(&mut self) -> Result<Target, Error> {
        let name = self.ident()?;
        if self.eat_sym(".") {
            let f = self.ident()?;
            Ok(Target::Field(name, f))
        } else {
            Ok(Target::Var(name))
        }
    }

    fn simple(&mut self) -> Result<StmtKind, Error> {
        let target = self.target()?;
        if self.eat_sym(":=") {
            let e = self.expr()?;
            self.semi()?;
            return Ok(StmtKind::Assign(target, e));
        }
        if self.is_sym("[") {
            return Err(self.err("arrays are not supported yet"));
        }
        if let Target::Var(inst) = target {
            if self.eat_sym("(") {
                let (mut ins, mut outs) = (Vec::new(), Vec::new());
                if !self.is_sym(")") {
                    loop {
                        let n = self.ident()?;
                        if self.eat_sym(":=") {
                            ins.push((n, self.expr()?));
                        } else if self.eat_sym("=>") {
                            outs.push((n, self.target()?));
                        } else {
                            return Err(self.err(
                                "write each argument as `name := value` or `name => variable`",
                            ));
                        }
                        if !self.eat_sym(",") {
                            break;
                        }
                    }
                }
                self.expect_sym(")")?;
                self.semi()?;
                return Ok(StmtKind::Call { inst, ins, outs });
            }
            return Err(self.err(format!(
                "`{inst}` needs `:=` or `(`; found {}",
                self.describe()
            )));
        }
        Err(self.err(format!("expected `:=` but found {}", self.describe())))
    }

    fn if_stmt(&mut self) -> Result<StmtKind, Error> {
        self.i += 1;
        let mut arms = Vec::new();
        let c = self.expr()?;
        self.expect_kw("THEN")?;
        arms.push((c, self.block(&["ELSIF", "ELSE", "END_IF"])?));
        let mut other = Vec::new();
        loop {
            if self.eat_kw("ELSIF") {
                let c = self.expr()?;
                self.expect_kw("THEN")?;
                arms.push((c, self.block(&["ELSIF", "ELSE", "END_IF"])?));
            } else if self.eat_kw("ELSE") {
                other = self.block(&["END_IF"])?;
            } else {
                break;
            }
        }
        self.expect_kw("END_IF")?;
        self.semi()?;
        Ok(StmtKind::If(arms, other))
    }

    fn label(&mut self) -> Result<i64, Error> {
        let neg = self.eat_sym("-");
        match self.bump() {
            Tok::Int(v) => Ok(if neg { -v } else { v }),
            _ => Err(self.err("a CASE label is an integer or a range such as 3..5")),
        }
    }

    fn case_stmt(&mut self) -> Result<StmtKind, Error> {
        self.i += 1;
        let sel = self.expr()?;
        self.expect_kw("OF")?;
        let (mut cases, mut other) = (Vec::new(), Vec::new());
        loop {
            if self.eat_kw("ELSE") {
                other = self.block(&["END_CASE"])?;
                break;
            }
            if self.is_kw("END_CASE") {
                break;
            }
            let mut labels = Vec::new();
            loop {
                let a = self.label()?;
                let b = if self.eat_sym("..") { self.label()? } else { a };
                labels.push((a, b));
                if !self.eat_sym(",") {
                    break;
                }
            }
            self.expect_sym(":")?;
            // A label's statements end at the next label or ELSE.
            self.enter()?;
            let mut body = Vec::new();
            loop {
                if self.is_kw("ELSE") || self.is_kw("END_CASE") || self.starts_label() {
                    break;
                }
                if self.peek() == &Tok::Eof {
                    return Err(self.err("the program ends before END_CASE"));
                }
                if self.eat_sym(";") {
                    continue;
                }
                body.push(self.stmt()?);
            }
            self.depth -= 1;
            cases.push(Case { labels, body });
        }
        self.expect_kw("END_CASE")?;
        self.semi()?;
        Ok(StmtKind::Case(sel, cases, other))
    }

    fn starts_label(&self) -> bool {
        let mut j = self.i;
        if matches!(self.t.get(j).map(|t| &t.tok), Some(Tok::Sym("-"))) {
            j += 1;
        }
        matches!(self.t.get(j).map(|t| &t.tok), Some(Tok::Int(_)))
    }

    fn for_stmt(&mut self) -> Result<StmtKind, Error> {
        self.i += 1;
        let var = self.ident()?;
        self.expect_sym(":=")?;
        let from = self.expr()?;
        self.expect_kw("TO")?;
        let to = self.expr()?;
        let by = if self.eat_kw("BY") {
            Some(self.expr()?)
        } else {
            None
        };
        self.expect_kw("DO")?;
        let body = self.block(&["END_FOR"])?;
        self.i += 1;
        self.semi()?;
        Ok(StmtKind::For {
            var,
            from,
            to,
            by,
            body,
        })
    }

    // Precedence, loosest first: OR, XOR, AND/&, = <>, < > <= >=, + -, * / MOD, unary, **.
    fn expr(&mut self) -> Result<Expr, Error> {
        self.enter()?;
        let e = self.bin(0)?;
        self.depth -= 1;
        Ok(e)
    }

    fn level_ops(level: usize) -> &'static [(&'static str, Op)] {
        match level {
            0 => &[("OR", Op::Or)],
            1 => &[("XOR", Op::Xor)],
            2 => &[("AND", Op::And), ("&", Op::And)],
            3 => &[("=", Op::Eq), ("<>", Op::Ne)],
            4 => &[("<", Op::Lt), (">", Op::Gt), ("<=", Op::Le), (">=", Op::Ge)],
            5 => &[("+", Op::Add), ("-", Op::Sub)],
            _ => &[("*", Op::Mul), ("/", Op::Div), ("MOD", Op::Mod)],
        }
    }

    fn bin(&mut self, level: usize) -> Result<Expr, Error> {
        if level > 6 {
            return self.unary();
        }
        let mut lhs = self.bin(level + 1)?;
        loop {
            let op = match self.peek() {
                Tok::Sym(s) => Self::level_ops(level)
                    .iter()
                    .find(|(n, _)| n == s)
                    .map(|(_, o)| *o),
                Tok::Ident(s) => Self::level_ops(level)
                    .iter()
                    .find(|(n, _)| *n == s.as_str())
                    .map(|(_, o)| *o),
                _ => None,
            };
            let Some(op) = op else { break };
            self.i += 1;
            self.ops += 1;
            if self.ops > MAX_OPS {
                return Err(
                    self.err("an expression has more than 500 operators; split it into steps")
                );
            }
            let rhs = self.bin(level + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, Error> {
        if self.eat_sym("-") {
            self.enter()?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Unary(Op::Neg, Box::new(e)));
        }
        if self.eat_sym("+") {
            return self.unary();
        }
        if self.eat_kw("NOT") {
            self.enter()?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Unary(Op::Not, Box::new(e)));
        }
        let base = self.atom()?;
        if self.eat_sym("**") {
            self.enter()?;
            let exp = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Binary(Op::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Expr, Error> {
        match self.peek().clone() {
            Tok::Int(v) => {
                self.i += 1;
                Ok(Expr::Lit(Value::Int(v)))
            }
            Tok::Real(v) => {
                self.i += 1;
                Ok(Expr::Lit(Value::Real(v)))
            }
            Tok::Time(v) => {
                self.i += 1;
                Ok(Expr::Lit(Value::Time(v)))
            }
            Tok::Sym("(") => {
                self.i += 1;
                let e = self.expr()?;
                self.expect_sym(")")?;
                Ok(e)
            }
            Tok::Ident(s) if s == "TRUE" || s == "FALSE" => {
                self.i += 1;
                Ok(Expr::Lit(Value::Bool(s == "TRUE")))
            }
            Tok::Ident(_) => {
                let name = self.ident()?;
                if self.eat_sym("(") {
                    let mut args = Vec::new();
                    if !self.is_sym(")") {
                        loop {
                            args.push(self.expr()?);
                            if !self.eat_sym(",") {
                                break;
                            }
                        }
                    }
                    self.expect_sym(")")?;
                    Ok(Expr::Call(name, args))
                } else if self.eat_sym(".") {
                    let f = self.ident()?;
                    Ok(Expr::Field(name, f))
                } else {
                    Ok(Expr::Var(name))
                }
            }
            _ => Err(self.err(format!("expected a value but found {}", self.describe()))),
        }
    }
}

fn is_reserved(s: &str) -> bool {
    matches!(
        s,
        "IF" | "THEN"
            | "ELSIF"
            | "ELSE"
            | "END_IF"
            | "CASE"
            | "OF"
            | "END_CASE"
            | "FOR"
            | "TO"
            | "BY"
            | "DO"
            | "END_FOR"
            | "WHILE"
            | "END_WHILE"
            | "REPEAT"
            | "UNTIL"
            | "END_REPEAT"
            | "EXIT"
            | "RETURN"
            | "VAR"
            | "END_VAR"
            | "PROGRAM"
            | "END_PROGRAM"
            | "FUNCTION"
            | "END_FUNCTION"
            | "FUNCTION_BLOCK"
            | "END_FUNCTION_BLOCK"
            | "LADDER"
            | "END_LADDER"
            | "RUNG"
            | "END_RUNG"
            | "AND"
            | "OR"
            | "XOR"
            | "NOT"
            | "MOD"
            | "TRUE"
            | "FALSE"
    )
}
