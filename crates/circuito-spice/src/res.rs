// SPDX-License-Identifier: MIT OR Apache-2.0
//! PSpice resistor models (`.model NAME RES(R=.. TC1=.. TC2=.. TCE=.. T_ABS=..)`).
//!
//! A resistor with such a model is read as a plain resistor of `value * R`. That is exact at
//! 27 degrees, where every temperature coefficient leaves the value as written.

use circuito_core::value::parse_value;

/// What a `.model ... RES` card says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ResModel {
    /// The factor on the value (`R`, 1).
    pub r: f64,
    /// Whether the resistance changes with temperature.
    pub varies: bool,
    /// Whether the model sets the resistor's own temperature (`T_ABS` and relatives), which
    /// changes the noise it makes.
    pub own_temperature: bool,
}

/// Reads the parameters after `.model NAME RES`; returns the model and the names not used.
pub(crate) fn read(params: &[String]) -> Result<(ResModel, Vec<String>), String> {
    let mut m = ResModel {
        r: 1.0,
        varies: false,
        own_temperature: false,
    };
    let mut unused = Vec::new();
    for t in params {
        let Some((k, v)) = t.split_once('=') else {
            return Err(format!("expected `param=value`, found `{t}`"));
        };
        let k = k.to_uppercase();
        let v = parse_value(v).map_err(|_| format!("{k}: `{v}` is not a number"))?;
        if !v.is_finite() {
            return Err(format!("{k} is not a finite number"));
        }
        match k.as_str() {
            "R" => {
                if v <= 0.0 {
                    return Err(format!("R must be positive, not {v}"));
                }
                m.r = v;
            }
            "TC1" | "TC2" | "TCE" => m.varies |= v != 0.0,
            "T_ABS" | "T_REL_GLOBAL" | "T_REL_LOCAL" => m.own_temperature = true,
            _ => unused.push(k),
        }
    }
    Ok((m, unused))
}
