// SPDX-License-Identifier: MIT OR Apache-2.0
//! `.include`, `.inc` and `.lib` cards: other files spliced into the netlist before it is read.
//!
//! The reader itself never opens a file. [`parse_with`] takes a loader, a function that answers
//! "the text of this file", so whoever calls decides where files may be read from (the command
//! line only allows the netlist's own folder). Errors and warnings from an included file name it
//! and give the line in that file.

use crate::parser::{parse, ParseError, Parsed, MAX_INPUT_BYTES};

/// Deepest nesting of included files.
pub const MAX_DEPTH: usize = 8;
/// Most include cards in one netlist.
pub const MAX_INCLUDES: usize = 1000;

/// Reads a file for an include card. It gets the name as written and the file that asked for it
/// (`None` for the netlist itself) and returns the text or the reason it could not.
pub type Loader<'a> = &'a mut dyn FnMut(&str, Option<&str>) -> Result<String, String>;

/// Where a line of the spliced text came from.
#[derive(Clone)]
struct Origin {
    /// The included file, `None` for the netlist itself.
    file: Option<usize>,
    line: usize,
}

struct Splicer<'a, 'b> {
    loader: Loader<'a>,
    out: Vec<String>,
    origins: Vec<Origin>,
    files: &'b mut Vec<String>,
    bytes: usize,
    includes: usize,
}

fn err<T>(line: usize, message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        line,
        message: message.into(),
    })
}

/// The words of a card, with `"quoted names"` and `'quoted names'` kept whole.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Lines `section` holds in a library file: from `.lib section` to the next `.endl`.
fn section_of(text: &str, section: &str) -> Option<Vec<(usize, String)>> {
    let mut found = false;
    let mut lines = Vec::new();
    for (i, raw) in text.split('\n').enumerate() {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let w = words(raw);
        let head = w.first().map(|h| h.to_lowercase());
        if !found {
            if head.as_deref() == Some(".lib") && w.len() == 2 && w[1].eq_ignore_ascii_case(section)
            {
                found = true;
            }
        } else if head.as_deref() == Some(".endl") {
            return Some(lines);
        } else {
            lines.push((i + 1, raw.to_string()));
        }
    }
    found.then_some(lines)
}

impl Splicer<'_, '_> {
    fn push(&mut self, text: &str, origin: Origin) -> Result<(), ParseError> {
        self.bytes = self.bytes.saturating_add(text.len() + 1);
        if self.bytes > MAX_INPUT_BYTES {
            return err(
                0,
                format!(
                    "the netlist with its included files is longer than {MAX_INPUT_BYTES} bytes"
                ),
            );
        }
        self.out.push(text.to_string());
        self.origins.push(origin);
        Ok(())
    }

    /// Splice the lines of one file (the netlist or an included one).
    fn file(
        &mut self,
        lines: &[(usize, String)],
        file: Option<usize>,
        depth: usize,
        skip_title: bool,
    ) -> Result<(), ParseError> {
        let from = file.and_then(|i| self.files.get(i).cloned());
        for (k, (line_no, raw)) in lines.iter().enumerate() {
            let origin = Origin {
                file,
                line: *line_no,
            };
            if skip_title && k == 0 {
                self.push(raw, origin)?;
                continue;
            }
            let w = words(raw);
            let head = w.first().map(|h| h.to_lowercase()).unwrap_or_default();
            let is_include = matches!(head.as_str(), ".include" | ".inc");
            let is_lib = matches!(head.as_str(), ".lib" | ".library");
            if file.is_some() && head == ".end" {
                // The end of an included file is not the end of the netlist.
                continue;
            }
            if !(is_include || is_lib) || w.len() < 2 || (is_lib && w.len() > 3) {
                self.push(raw, origin)?;
                continue;
            }
            if is_include && w.len() != 2 {
                return err(*line_no, format!("{head}: expected `{head} file`"));
            }
            self.includes += 1;
            if self.includes > MAX_INCLUDES {
                return err(
                    *line_no,
                    format!("more than {MAX_INCLUDES} include cards; the netlist is too large"),
                );
            }
            if depth >= MAX_DEPTH {
                return err(
                    *line_no,
                    format!(
                        "{head}: included files are nested more than {MAX_DEPTH} deep (does a file include itself?)"
                    ),
                );
            }
            let name = &w[1];
            let text = (self.loader)(name, from.as_deref()).map_err(|e| ParseError {
                line: *line_no,
                message: format!("{head} {name}: {e}"),
            })?;
            let body: Vec<(usize, String)> = match w.get(2) {
                Some(section) => section_of(&text, section).ok_or_else(|| ParseError {
                    line: *line_no,
                    message: format!(
                        "{head} {name}: no `.lib {section}` section ending with `.endl`"
                    ),
                })?,
                None => text
                    .split('\n')
                    .enumerate()
                    .map(|(i, l)| (i + 1, l.strip_suffix('\r').unwrap_or(l).to_string()))
                    .collect(),
            };
            self.files.push(name.clone());
            let idx = self.files.len() - 1;
            // Report problems inside the file with the file's own name and lines.
            self.file(&body, Some(idx), depth + 1, false)?;
        }
        Ok(())
    }
}

/// Read a netlist whose `.include`, `.inc` and `.lib file [section]` cards are filled in by
/// `loader`.
///
/// # Errors
/// A [`ParseError`] as [`parse`] gives; a problem inside an included file says which file and the
/// line in it. A file the loader cannot give, a missing `.lib` section, includes nested too deep
/// or too much text are errors on the card that asked.
pub fn parse_with(text: &str, loader: Loader<'_>) -> Result<Parsed, ParseError> {
    let mut files: Vec<String> = Vec::new();
    let lines: Vec<(usize, String)> = text
        .split('\n')
        .enumerate()
        .map(|(i, l)| (i + 1, l.strip_suffix('\r').unwrap_or(l).to_string()))
        .collect();
    let mut s = Splicer {
        loader,
        out: Vec::new(),
        origins: Vec::new(),
        files: &mut files,
        bytes: 0,
        includes: 0,
    };
    s.file(&lines, None, 0, true)?;
    let (spliced, origins) = (s.out.join("\n"), s.origins);
    if origins.iter().all(|o| o.file.is_none()) {
        return parse(text);
    }
    let name_of = |line: usize| -> (usize, Option<String>) {
        match origins.get(line.wrapping_sub(1)) {
            Some(o) => (o.line, o.file.and_then(|i| files.get(i).cloned())),
            None => (line, None),
        }
    };
    match parse(&spliced) {
        Ok(mut parsed) => {
            for w in &mut parsed.warnings {
                relocate(&mut w.line, &mut w.message, &name_of);
            }
            Ok(parsed)
        }
        Err(mut e) => {
            relocate(&mut e.line, &mut e.message, &name_of);
            Err(e)
        }
    }
}

fn relocate(
    line: &mut usize,
    message: &mut String,
    name_of: &dyn Fn(usize) -> (usize, Option<String>),
) {
    if *line == 0 {
        return;
    }
    let (l, file) = name_of(*line);
    *line = l;
    if let Some(f) = file {
        message.push_str(&format!(" (in included file `{f}`)"));
    }
}
