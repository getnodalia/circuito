// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Structured Text tokenizer. Identifiers and keywords are case-insensitive and are kept in
//! upper case; comments are `(* ... *)` (not nested) and `// ...`.

use crate::Error;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Ident(String),
    Int(i64),
    Real(f64),
    /// A duration in microseconds.
    Time(i64),
    Sym(&'static str),
    Eof,
}

#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub tok: Tok,
    pub line: usize,
}

const SYMS: [&str; 27] = [
    ":=", "=>", "->", "<=", ">=", "<>", "**", "..", "(", ")", ",", ";", ":", ".", "+", "-", "*",
    "/", "=", "<", ">", "&", "[", "]", "|", "{", "}",
];

/// The longest source the engine reads (bytes).
pub const MAX_SOURCE: usize = 1 << 20;

pub(crate) fn lex(src: &str) -> Result<Vec<Token>, Error> {
    if src.len() > MAX_SOURCE {
        return Err(Error::new(1, "the program is longer than 1 MiB"));
    }
    let b: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line) = (0usize, 1usize);
    while let Some(&c) = b.get(i) {
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while b.get(i).is_some_and(|&c| c != '\n') {
                i += 1;
            }
        } else if c == '(' && b.get(i + 1) == Some(&'*') {
            let start = line;
            i += 2;
            loop {
                match (b.get(i), b.get(i + 1)) {
                    (Some('*'), Some(')')) => {
                        i += 2;
                        break;
                    }
                    (Some(&ch), _) => {
                        if ch == '\n' {
                            line += 1;
                        }
                        i += 1;
                    }
                    (None, _) => return Err(Error::new(start, "a `(*` comment is never closed")),
                }
            }
        } else if c.is_ascii_digit() {
            let (tok, next) = number(&b, i, line)?;
            out.push(Token { tok, line });
            i = next;
        } else if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while b.get(j).is_some_and(|&c| c.is_alphanumeric() || c == '_') {
                j += 1;
            }
            let word: String = b
                .get(i..j)
                .unwrap_or(&[])
                .iter()
                .collect::<String>()
                .to_uppercase();
            if (word == "T" || word == "TIME") && b.get(j) == Some(&'#') {
                let (us, next) = duration(&b, j + 1, line)?;
                out.push(Token {
                    tok: Tok::Time(us),
                    line,
                });
                i = next;
            } else {
                out.push(Token {
                    tok: Tok::Ident(word),
                    line,
                });
                i = j;
            }
        } else if c == '\'' || c == '"' {
            return Err(Error::new(line, "strings are not supported"));
        } else if c == '%' {
            return Err(Error::new(
                line,
                "located variables (`AT %...`) are not supported; give the inputs by name",
            ));
        } else {
            let rest: String = b
                .get(i..(i + 2).min(b.len()))
                .unwrap_or(&[])
                .iter()
                .collect();
            let Some(sym) = SYMS.iter().find(|s| rest.starts_with(**s)) else {
                return Err(Error::new(line, format!("unexpected character `{c}`")));
            };
            out.push(Token {
                tok: Tok::Sym(sym),
                line,
            });
            i += sym.chars().count();
        }
    }
    out.push(Token {
        tok: Tok::Eof,
        line,
    });
    Ok(out)
}

fn digits(b: &[char], mut i: usize, radix: u32) -> (String, usize) {
    let mut s = String::new();
    while let Some(&c) = b.get(i) {
        if c == '_' {
            i += 1;
        } else if c.is_digit(radix) {
            s.push(c);
            i += 1;
        } else {
            break;
        }
    }
    (s, i)
}

fn number(b: &[char], start: usize, line: usize) -> Result<(Tok, usize), Error> {
    let (int_part, mut i) = digits(b, start, 10);
    if b.get(i) == Some(&'#') {
        let radix: u32 = int_part.parse().unwrap_or(0);
        if ![2, 8, 16].contains(&radix) {
            return Err(Error::new(
                line,
                format!("base {int_part} is not 2, 8 or 16"),
            ));
        }
        let (d, next) = digits(b, i + 1, radix);
        let v = i64::from_str_radix(&d, radix)
            .map_err(|_| Error::new(line, format!("`{int_part}#{d}` is not a valid number")))?;
        return Ok((Tok::Int(v), next));
    }
    let mut text = int_part;
    let mut real = false;
    if b.get(i) == Some(&'.') && b.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
        let (frac, next) = digits(b, i + 1, 10);
        text.push('.');
        text.push_str(&frac);
        i = next;
        real = true;
    }
    if matches!(b.get(i), Some('e' | 'E')) {
        let mut j = i + 1;
        let mut exp = String::from("e");
        if let Some(&s) = b.get(j).filter(|c| **c == '+' || **c == '-') {
            exp.push(s);
            j += 1;
        }
        let (d, next) = digits(b, j, 10);
        if !d.is_empty() {
            exp.push_str(&d);
            text.push_str(&exp);
            i = next;
            real = true;
        }
    }
    if real {
        let v: f64 = text
            .parse()
            .map_err(|_| Error::new(line, format!("`{text}` is not a valid number")))?;
        Ok((Tok::Real(v), i))
    } else {
        let v: i64 = text
            .parse()
            .map_err(|_| Error::new(line, format!("`{text}` does not fit in 64 bits")))?;
        Ok((Tok::Int(v), i))
    }
}

/// `1d2h3m4s5ms6us`, `1.5s`, `-250ms`: microseconds.
pub(crate) fn duration(b: &[char], start: usize, line: usize) -> Result<(i64, usize), Error> {
    let mut i = start;
    let neg = b.get(i) == Some(&'-');
    if neg {
        i += 1;
    }
    let mut total = 0f64;
    let mut any = false;
    loop {
        let begin = i;
        let mut num = String::new();
        while let Some(&c) = b.get(i) {
            if c.is_ascii_digit() || c == '.' {
                num.push(c);
                i += 1;
            } else if c == '_' {
                i += 1;
            } else {
                break;
            }
        }
        if num.is_empty() {
            i = begin;
            break;
        }
        let mut unit = String::new();
        while let Some(&c) = b.get(i).filter(|c| c.is_ascii_alphabetic()) {
            unit.push(c.to_ascii_lowercase());
            i += 1;
        }
        let scale = match unit.as_str() {
            "d" => 86_400e6,
            "h" => 3_600e6,
            "m" => 60e6,
            "s" => 1e6,
            "ms" => 1e3,
            "us" => 1.0,
            "ns" => 1e-3,
            _ => {
                return Err(Error::new(
                    line,
                    format!("`{unit}` is not a duration unit (d h m s ms us ns)"),
                ))
            }
        };
        let n: f64 = num
            .parse()
            .map_err(|_| Error::new(line, format!("`{num}` is not a valid duration number")))?;
        total += n * scale;
        any = true;
    }
    if !any || !total.is_finite() || total.abs() > 9.0e18 {
        return Err(Error::new(
            line,
            "a duration looks like T#1h30m, T#250ms or T#1.5s",
        ));
    }
    let us = total.round() as i64;
    Ok((if neg { -us } else { us }, i))
}
