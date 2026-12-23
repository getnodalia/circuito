// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reading what a model wrote in a call. All of it is untrusted: what is wrong is an error that
//! says what is allowed, which the model reads and corrects.

use circuito_pcb::geom::point::Point;
use circuito_pcb::units::{Nm, MM};
use serde_json::{json, Value};

/// The farthest a board coordinate goes from the origin, in millimetres.
const FARTHEST: f64 = 2_000.0;

pub(super) fn maybe_text<'a>(input: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("\"{key}\" must be text")),
    }
}

pub(super) fn text<'a>(input: &'a Value, key: &str) -> Result<&'a str, String> {
    maybe_text(input, key)?.ok_or_else(|| format!("\"{key}\" is missing"))
}

/// A value the model may write as text or as a number (`"4.7k"`, `470`).
pub(super) fn maybe_word(input: &Value, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(_) => Err(format!("\"{key}\" must be text or a number")),
    }
}

pub(super) fn maybe_number(input: &Value, key: &str) -> Result<Option<f64>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| format!("\"{key}\" must be a number")),
    }
}

pub(super) fn flag(input: &Value, key: &str, default: bool) -> Result<bool, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("\"{key}\" must be true or false")),
    }
}

/// The list under `key`, empty when it is left out.
pub(super) fn list<'a>(input: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(format!("\"{key}\" must be a list")),
    }
}

/// The words in the list under `key`.
pub(super) fn words(input: &Value, key: &str) -> Result<Vec<String>, String> {
    list(input, key)?
        .iter()
        .map(|v| match v {
            Value::String(s) => Ok(s.trim().to_owned()),
            _ => Err(format!("\"{key}\" must be a list of texts")),
        })
        .collect()
}

/// The entries of the object under `key`, none when it is left out.
pub(super) fn entries<'a>(
    input: &'a Value,
    key: &str,
) -> Result<Vec<(&'a String, &'a Value)>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(map)) => Ok(map.iter().collect()),
        Some(_) => Err(format!("\"{key}\" must be an object")),
    }
}

/// A length in millimetres as the board's own unit.
pub(super) fn nm(mm: f64, what: &str) -> Result<Nm, String> {
    if !mm.is_finite() || mm.abs() > FARTHEST {
        return Err(format!(
            "{what} must be between -{FARTHEST} and {FARTHEST} mm"
        ));
    }
    Ok((mm * MM as f64).round() as Nm)
}

/// A length in millimetres above zero.
pub(super) fn maybe_size(input: &Value, key: &str) -> Result<Option<Nm>, String> {
    match maybe_number(input, key)? {
        None => Ok(None),
        Some(v) if v <= 0.0 => Err(format!("\"{key}\" must be above zero")),
        Some(v) => nm(v, &format!("\"{key}\"")).map(Some),
    }
}

/// `[x, y]` in millimetres.
pub(super) fn point(value: &Value, what: &str) -> Result<Point, String> {
    let wrong = || format!("{what} must be [x, y] in mm");
    let [x, y] = value.as_array().map(Vec::as_slice).ok_or_else(wrong)? else {
        return Err(wrong());
    };
    let (x, y) = (x.as_f64().ok_or_else(wrong)?, y.as_f64().ok_or_else(wrong)?);
    Ok(Point {
        x: nm(x, what)?,
        y: nm(y, what)?,
    })
}

pub(super) fn maybe_point(input: &Value, key: &str) -> Result<Option<Point>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => point(v, &format!("\"{key}\"")).map(Some),
    }
}

/// The board's unit in millimetres, to the micrometre.
pub(super) fn mm(v: Nm) -> f64 {
    (v as f64 / 1_000.0).round() / 1_000.0
}

pub(super) fn at(p: Point) -> Value {
    json!([mm(p.x), mm(p.y)])
}

/// A number with six significant digits, which is what is worth reading.
pub(super) fn six(v: f64) -> Value {
    if !v.is_finite() {
        return Value::Null;
    }
    format!("{v:.5e}")
        .parse::<f64>()
        .map_or(Value::Null, |v| json!(v))
}

/// Puts one more entry in the answer of a tool.
pub(super) fn add(out: &mut Value, key: &str, value: Value) {
    if let Some(map) = out.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}

/// The start of a text, cut at a character.
pub(super) fn head(text: &str, most: usize) -> &str {
    text.char_indices()
        .nth(most)
        .map_or(text, |(at, _)| text.get(..at).unwrap_or(text))
}

/// The first `most` of a list, and how many were left out.
pub(super) fn first<T: Into<Value>>(items: impl IntoIterator<Item = T>, most: usize) -> Value {
    let mut all: Vec<Value> = items.into_iter().map(Into::into).collect();
    let more = all.len().saturating_sub(most);
    all.truncate(most);
    if more > 0 {
        all.push(json!(format!("and {more} more")));
    }
    Value::Array(all)
}
