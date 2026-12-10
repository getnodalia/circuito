// SPDX-License-Identifier: MIT OR Apache-2.0
//! Design variants: one schematic, several builds.
//!
//! A [`Variant`] names the parts that differ from the drawing: a part left off the board
//! (`fitted = false`, "do not populate"), a part forced on although the drawing marks it `dnp`,
//! a different value, a different model. Everything else stays as drawn, so the schematic, the
//! wiring and the board are shared and only the bill of materials and the simulated circuit change.
//!
//! A variant never edits the schematic; [`Schematic::with_variant`] returns a resolved copy that
//! the extraction, the rules check and the assembly outputs read like any other schematic.
//! References match by designator and apply to every part carrying it. A change that names a
//! designator the schematic no longer has is reported as a warning, never dropped silently.

use super::{Part, Schematic, SchematicError, MAX_PARTS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Most variants in one schematic.
pub const MAX_VARIANTS: usize = 256;
/// The field a part carries when the drawing marks it "do not populate".
pub const DNP_FIELD: &str = "dnp";

/// What a variant changes about one reference designator.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PartChange {
    /// `Some(false)`: not fitted in this variant. `Some(true)`: fitted even if the drawing marks
    /// the part `dnp`. `None`: as drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fitted: Option<bool>,
    /// A different value text (`10k`, `100n`...). `None`: as drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A different simulation model name. `None`: as drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl PartChange {
    /// Whether the change does nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fitted.is_none() && self.value.is_none() && self.model.is_none()
    }
}

/// A named build of the design.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Variant {
    /// The name people pick it by (`Low-cost`, `Pro`). Unique, ignoring case.
    pub name: String,
    /// What the build is for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The changes, by reference designator.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub changes: BTreeMap<String, PartChange>,
}

impl Variant {
    /// An empty variant.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Variant {
            name: name.to_string(),
            ..Variant::default()
        }
    }

    /// Leave `refdes` off the board in this variant.
    pub fn not_fitted(&mut self, refdes: &str) -> &mut Self {
        self.changes.entry(refdes.to_string()).or_default().fitted = Some(false);
        self
    }

    /// Give `refdes` another value in this variant.
    pub fn value(&mut self, refdes: &str, value: &str) -> &mut Self {
        self.changes.entry(refdes.to_string()).or_default().value = Some(value.to_string());
        self
    }

    /// Give `refdes` another model in this variant.
    pub fn model(&mut self, refdes: &str, model: &str) -> &mut Self {
        self.changes.entry(refdes.to_string()).or_default().model = Some(model.to_string());
        self
    }
}

/// A variant applied to a schematic.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The schematic with the changes made. It carries no variants of its own.
    pub schematic: Schematic,
    /// Changes that did nothing because the designator is not in the schematic.
    pub warnings: Vec<String>,
}

impl Part {
    /// Whether the part is populated: it is unless it carries `dnp = yes`, `true` or `1`.
    #[must_use]
    pub fn is_fitted(&self) -> bool {
        !self.fields.get(DNP_FIELD).is_some_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "yes" | "true" | "1" | "dnp"
            )
        })
    }
}

impl Schematic {
    /// The variant called `name` (ignoring case).
    #[must_use]
    pub fn variant(&self, name: &str) -> Option<&Variant> {
        self.variants
            .iter()
            .find(|v| v.name.eq_ignore_ascii_case(name.trim()))
    }

    /// The schematic as built in the variant `name`.
    ///
    /// # Errors
    /// [`SchematicError::UnknownVariant`] when no variant has that name.
    pub fn with_variant(&self, name: &str) -> Result<Applied, SchematicError> {
        let v = self
            .variant(name)
            .ok_or_else(|| SchematicError::UnknownVariant {
                name: name.to_string(),
                available: self.variants.iter().map(|v| v.name.clone()).collect(),
            })?;
        let mut out = self.clone();
        out.variants = Vec::new();
        let mut hit: Vec<&str> = Vec::new();
        for sheet in &mut out.sheets {
            for part in &mut sheet.parts {
                let Some(ch) = v.changes.get(&part.refdes) else {
                    continue;
                };
                hit.push(v.changes.get_key_value(&part.refdes).map_or("", |(k, _)| k));
                match ch.fitted {
                    Some(false) => {
                        part.fields.insert(DNP_FIELD.into(), "yes".into());
                    }
                    Some(true) => {
                        part.fields.remove(DNP_FIELD);
                    }
                    None => {}
                }
                if let Some(val) = &ch.value {
                    part.value.clone_from(val);
                }
                if let Some(m) = &ch.model {
                    part.model = Some(m.clone());
                }
            }
        }
        let warnings = v
            .changes
            .keys()
            .filter(|k| !hit.contains(&k.as_str()))
            .map(|k| {
                format!(
                    "variant `{}` changes {k}, which is not in the schematic",
                    v.name
                )
            })
            .collect();
        Ok(Applied {
            schematic: out,
            warnings,
        })
    }

    pub(super) fn check_variants(
        &self,
        text: &dyn Fn(&str, &str) -> Result<(), SchematicError>,
    ) -> Result<(), SchematicError> {
        let lim = |m: String| Err(SchematicError::Limit(m));
        if self.variants.len() > MAX_VARIANTS {
            return lim(format!("more than {MAX_VARIANTS} variants"));
        }
        let mut seen = std::collections::HashSet::new();
        for v in &self.variants {
            text("variant name", &v.name)?;
            text("variant note", &v.note)?;
            if v.name.trim().is_empty() {
                return lim("a variant needs a name".into());
            }
            if v.name.chars().any(char::is_control) {
                return lim(format!(
                    "variant `{}` has a control character in its name",
                    v.name.escape_debug()
                ));
            }
            if !seen.insert(v.name.trim().to_lowercase()) {
                return lim(format!("variant `{}` is defined more than once", v.name));
            }
            if v.changes.len() > MAX_PARTS {
                return lim(format!(
                    "variant `{}` has more than {MAX_PARTS} changes",
                    v.name
                ));
            }
            for (k, c) in &v.changes {
                text("variant reference", k)?;
                if let Some(x) = &c.value {
                    text("variant value", x)?;
                }
                if let Some(x) = &c.model {
                    text("variant model", x)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schematic::{Point, Rotation};

    fn part(refdes: &str, value: &str) -> Part {
        Part {
            refdes: refdes.into(),
            lib_id: "R".into(),
            value: value.into(),
            position: Point::new(0, 0),
            rotation: Rotation::R0,
            mirror: false,
            model: None,
            fields: BTreeMap::new(),
        }
    }

    fn base() -> Schematic {
        let mut s = Schematic::new("v");
        s.sheets[0].parts.push(part("R1", "1k"));
        s.sheets[0].parts.push(part("R2", "2k"));
        let mut r3 = part("R3", "3k");
        r3.fields.insert("dnp".into(), "yes".into());
        s.sheets[0].parts.push(r3);
        s
    }

    #[test]
    fn a_variant_changes_only_what_it_names() {
        let mut s = base();
        let mut v = Variant::new("Low-cost");
        v.not_fitted("R1").value("R2", "4.7k");
        v.changes.entry("R3".into()).or_default().fitted = Some(true);
        s.variants.push(v);
        let a = s.with_variant("low-COST").unwrap();
        assert!(a.warnings.is_empty());
        let p = &a.schematic.sheets[0].parts;
        assert!(!p[0].is_fitted());
        assert_eq!(p[0].value, "1k");
        assert!(p[1].is_fitted());
        assert_eq!(p[1].value, "4.7k");
        assert!(p[2].is_fitted(), "forced on although the drawing says dnp");
        assert!(a.schematic.variants.is_empty());
        // The original is untouched.
        assert!(s.sheets[0].parts[0].is_fitted());
        assert!(!s.sheets[0].parts[2].is_fitted());
    }

    #[test]
    fn a_stale_designator_is_a_warning_and_an_unknown_name_an_error() {
        let mut s = base();
        let mut v = Variant::new("X");
        v.not_fitted("R99");
        s.variants.push(v);
        let a = s.with_variant("X").unwrap();
        assert_eq!(a.warnings.len(), 1, "{:?}", a.warnings);
        assert!(a.warnings[0].contains("R99"));
        let e = s.with_variant("nope").unwrap_err();
        assert!(e.to_string().contains("X"), "{e}");
    }

    #[test]
    fn variants_round_trip_and_are_bounded() {
        let mut s = base();
        let mut v = Variant::new("A");
        v.not_fitted("R1").model("R2", "FOO");
        s.variants.push(v);
        let back = Schematic::from_json(&s.to_json().unwrap()).unwrap();
        assert_eq!(s, back);
        // A schematic without variants writes no `variants` key at all.
        assert!(!base().to_json().unwrap().contains("variants"));
        // Duplicate names (ignoring case) and empty names are refused.
        let mut d = s.clone();
        d.variants.push(Variant::new("a"));
        assert!(Schematic::from_json(&d.to_json().unwrap()).is_err());
        let mut e = s.clone();
        e.variants.push(Variant::new("  "));
        assert!(Schematic::from_json(&e.to_json().unwrap()).is_err());
        let mut f = s;
        for i in 0..MAX_VARIANTS {
            f.variants.push(Variant::new(&format!("v{i}")));
        }
        assert!(f.check_limits().is_err());
    }

    #[test]
    fn dnp_spellings() {
        for (v, fitted) in [
            ("yes", false),
            ("YES", false),
            (" true ", false),
            ("1", false),
            ("no", true),
            ("", true),
        ] {
            let mut p = part("R1", "1");
            p.fields.insert("dnp".into(), v.into());
            assert_eq!(p.is_fitted(), fitted, "{v:?}");
        }
    }
}
