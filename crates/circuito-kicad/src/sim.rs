// SPDX-License-Identifier: MIT OR Apache-2.0
//! KiCad's simulation properties of a placed symbol (`Sim.Device`, `Sim.Type`, `Sim.Params`,
//! `Sim.Pins`, `Sim.Library`, `Sim.Name`) as plain text: the pieces that need no schematic.

use std::collections::HashMap;

/// A simulation property by its short name (`Device`), read as KiCad 8 writes it (`Sim.Device`) or
/// as KiCad 7 did (`Sim_Device`). Empty text is no property.
pub(crate) fn prop<'a>(props: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    [format!("Sim.{name}"), format!("Sim_{name}")]
        .iter()
        .find_map(|k| props.get(k))
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
}

/// `key=value` pairs, keys in lower case. A value may be quoted with `"` or `'`, and spaces around
/// the `=` are allowed (`freq = 317k`).
pub(crate) fn parse_params(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let skip_space = |i: &mut usize| {
        while chars.get(*i).is_some_and(|c| c.is_whitespace()) {
            *i += 1;
        }
    };
    while i < chars.len() {
        skip_space(&mut i);
        let start = i;
        while chars
            .get(i)
            .is_some_and(|c| !c.is_whitespace() && *c != '=')
        {
            i += 1;
        }
        let key: String = chars[start..i].iter().collect();
        skip_space(&mut i);
        if chars.get(i) != Some(&'=') {
            // A word with no value is not a parameter.
            continue;
        }
        i += 1;
        skip_space(&mut i);
        let value: String = match chars.get(i) {
            Some(&q @ ('"' | '\'')) => {
                i += 1;
                let from = i;
                while chars.get(i).is_some_and(|c| *c != q) {
                    i += 1;
                }
                let v = chars[from..i].iter().collect();
                i += 1;
                v
            }
            _ => {
                let from = i;
                while chars.get(i).is_some_and(|c| !c.is_whitespace()) {
                    i += 1;
                }
                chars[from..i].iter().collect()
            }
        };
        if !key.is_empty() {
            out.push((key.to_lowercase(), value));
        }
    }
    out
}

/// The value of a parameter by its lower-case name.
pub(crate) fn param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// `1=C 2=B 3=E` as (symbol pin number, model pin name).
pub(crate) fn pin_map(text: &str) -> Vec<(String, String)> {
    text.split_whitespace()
        .filter_map(|w| {
            let (n, name) = w.split_once('=')?;
            Some((n.to_string(), name.to_string()))
        })
        .collect()
}

/// The SPICE text of an independent source from KiCad's `Sim.Type` and its parameters.
///
/// # Errors
/// The reason when the type is one that has no plain SPICE form (the digital drivers, a raw
/// expression) or a parameter is missing.
pub(crate) fn source_text(
    kind: Option<&str>,
    params: &[(String, String)],
    value: Option<&str>,
) -> Result<String, String> {
    let get = |k: &str| param(params, k);
    // A plain DC source (`Simulation_SPICE:VDC`, `IDC`) keeps its level in the Value field.
    let is_dc = kind.is_none_or(|k| k.eq_ignore_ascii_case("DC"));
    let value = value
        .map(str::trim)
        .filter(|v| is_dc && circuito_core::value::parse_value(v).is_ok());
    let or0 = |k: &str| {
        get(k)
            .or(if k == "dc" { value } else { None })
            .unwrap_or("0")
            .to_string()
    };
    let ac = get("ac").map(|a| format!(" AC {a}")).unwrap_or_default();
    match kind
        .map_or_else(|| "DC".to_string(), str::to_uppercase)
        .as_str()
    {
        "DC" => Ok(format!("DC {}{ac}", or0("dc"))),
        "SIN" => {
            let f = get("f").ok_or("a sine source needs `f`")?;
            Ok(format!(
                "DC {}{ac} SIN({} {} {f} {} {} {})",
                or0("dc"),
                or0("dc"),
                or0("ampl"),
                or0("td"),
                or0("theta"),
                or0("phase")
            ))
        }
        "PULSE" => Ok(format!(
            "DC {}{ac} PULSE({} {} {} {} {} {} {})",
            or0("dc"),
            or0("y1"),
            or0("y2"),
            or0("td"),
            or0("tr"),
            or0("tf"),
            or0("tw"),
            or0("per")
        )),
        "PWL" => {
            let pwl = get("pwl").ok_or("a piece-wise linear source needs `pwl`")?;
            Ok(format!("DC {}{ac} PWL({pwl})", or0("dc")))
        }
        other => Err(format!("the source type `{other}` has no plain SPICE form")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_read_quotes_and_spaces() {
        let p = parse_params(r#"type="C" model="100n" freq = 317k r='TIME > 350m ? 8 : 89' lone"#);
        assert_eq!(param(&p, "type"), Some("C"));
        assert_eq!(param(&p, "model"), Some("100n"));
        assert_eq!(param(&p, "freq"), Some("317k"));
        assert_eq!(param(&p, "r"), Some("TIME > 350m ? 8 : 89"));
        assert_eq!(param(&p, "lone"), None);
    }

    #[test]
    fn hostile_params_do_not_panic() {
        for t in [
            "=",
            "a=",
            "a=\"",
            "\"=\"",
            "= = =",
            "a='b",
            "\u{0}=\u{ffff}",
        ] {
            let _ = parse_params(t);
        }
    }

    #[test]
    fn sources_become_spice_text() {
        let p = parse_params("dc=0 ampl=1 f=1k ac=1");
        assert_eq!(
            source_text(Some("SIN"), &p, None).as_deref(),
            Ok("DC 0 AC 1 SIN(0 1 1k 0 0 0)")
        );
        let p = parse_params("y1=0 y2=5 td=1m tr=1n tf=1n tw=1u per=2u");
        assert_eq!(
            source_text(Some("PULSE"), &p, None).as_deref(),
            Ok("DC 0 PULSE(0 5 1m 1n 1n 1u 2u)")
        );
        assert_eq!(
            source_text(None, &parse_params("dc=5"), None).as_deref(),
            Ok("DC 5")
        );
        assert!(source_text(Some("DCDRIVER"), &[], None).is_err());
        assert!(source_text(Some("SIN"), &[], None).is_err());
        // The level of a plain DC source is its Value; Sim.Params wins; other types ignore it.
        assert_eq!(
            source_text(Some("DC"), &[], Some("12V")).as_deref(),
            Ok("DC 12V")
        );
        assert_eq!(
            source_text(None, &parse_params("dc=3"), Some("12V")).as_deref(),
            Ok("DC 3")
        );
        assert_eq!(
            source_text(Some("DC"), &[], Some("VDC")).as_deref(),
            Ok("DC 0")
        );
        assert_eq!(
            source_text(Some("PWL"), &parse_params("pwl=\"0 0 1 1\""), Some("5V")).as_deref(),
            Ok("DC 0 PWL(0 0 1 1)")
        );
    }

    #[test]
    fn pins_pair_numbers_with_names() {
        assert_eq!(
            pin_map("1=C 2=B 3=E"),
            vec![
                ("1".into(), "C".into()),
                ("2".into(), "B".into()),
                ("3".into(), "E".into())
            ]
        );
    }

    #[test]
    fn the_old_property_names_work() {
        let mut m = HashMap::new();
        m.insert("Sim_Device".to_string(), " R ".to_string());
        m.insert("Sim.Name".to_string(), "  ".to_string());
        assert_eq!(prop(&m, "Device"), Some("R"));
        assert_eq!(prop(&m, "Name"), None);
    }
}
