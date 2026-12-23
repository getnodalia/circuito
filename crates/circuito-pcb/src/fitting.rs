// SPDX-License-Identifier: MIT OR Apache-2.0
//! Which footprints a build populates: the board side of a design variant.
//!
//! A [`Fitting`] lists the reference designators left off the board ("do not populate") and the
//! values that differ from the ones stored on the board. [`Fitting::apply`] returns a copy of the
//! board in which the outputs already read the result: an unfitted footprint is left out of the
//! bill of materials and the pick-and-place file and gets no solder paste, and a changed value
//! shows in both files. A part the board itself marks "do not populate" stays out unless the build
//! names it as fitted. Copper, mask, silkscreen and drills stay: the bare board is the same in
//! every variant, only what is soldered on it differs.

use crate::board::Board;
use std::collections::{BTreeMap, BTreeSet};

/// Parts of a build that differ from the board as stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fitting {
    /// Reference designators that are not populated.
    pub not_fitted: BTreeSet<String>,
    /// Reference designators this build populates although the board marks them "do not
    /// populate".
    pub fitted: BTreeSet<String>,
    /// Designator to the value this build uses.
    pub values: BTreeMap<String, String>,
}

impl Fitting {
    /// Whether the build is the board as stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.not_fitted.is_empty() && self.fitted.is_empty() && self.values.is_empty()
    }

    /// The designators this fitting names that no footprint of `board` carries, in order. A
    /// variant written for another revision of the design shows up here instead of being ignored.
    #[must_use]
    pub fn unknown_references(&self, board: &Board) -> Vec<String> {
        let have: BTreeSet<&str> = board
            .footprints
            .iter()
            .map(|f| f.reference.as_str())
            .collect();
        self.not_fitted
            .iter()
            .chain(&self.fitted)
            .chain(self.values.keys())
            .filter(|r| !have.contains(r.as_str()))
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The board as this build populates it.
    #[must_use]
    pub fn apply(&self, board: &Board) -> Board {
        let mut out = board.clone();
        for f in &mut out.footprints {
            if self.fitted.contains(&f.reference) {
                f.dnp = false;
            }
            if self.not_fitted.contains(&f.reference) {
                f.exclude_from_bom = true;
                f.exclude_from_pos = true;
                for p in &mut f.pads {
                    p.paste = false;
                }
            } else if let Some(v) = self.values.get(&f.reference) {
                f.value.clone_from(v);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::{bom_lines, pick_and_place_csv, AssemblyOptions};

    fn demo() -> Board {
        Board::from_json(include_str!("../../../examples/demo-board.circuito-pcb"))
            .expect("the demo board loads")
    }

    #[test]
    fn an_unfitted_part_leaves_the_bom_the_positions_and_the_paste() {
        let b = demo();
        let first = b
            .footprints
            .iter()
            .find(|f| !f.exclude_from_bom && f.pads.iter().any(|p| p.paste))
            .expect("a footprint with paste");
        let r = first.reference.clone();
        let fit = Fitting {
            not_fitted: BTreeSet::from([r.clone()]),
            ..Fitting::default()
        };
        let v = fit.apply(&b);
        let count = |bd: &Board| {
            bom_lines(bd)
                .unwrap()
                .iter()
                .map(|l| l.quantity)
                .sum::<usize>()
        };
        assert_eq!(count(&v) + 1, count(&b));
        assert!(bom_lines(&v)
            .unwrap()
            .iter()
            .all(|l| !l.references.contains(&r)));
        let pos = pick_and_place_csv(&v, &AssemblyOptions::default()).unwrap();
        assert!(
            !pos.lines().any(|l| l.starts_with(&format!("{r},"))),
            "{pos}"
        );
        let fp = v.footprints.iter().find(|f| f.reference == r).unwrap();
        assert!(fp.pads.iter().all(|p| !p.paste));
        // The bare board is untouched.
        assert_eq!(v.tracks, b.tracks);
        assert_eq!(v.footprints.len(), b.footprints.len());
        assert!(Fitting::default().is_empty());
        assert_eq!(Fitting::default().apply(&b), b);
    }

    #[test]
    fn a_build_can_populate_what_the_board_marks_do_not_populate() {
        let mut b = demo();
        let r = b.footprints[0].reference.clone();
        b.footprints[0].dnp = true;
        let listed = |b: &Board| {
            bom_lines(b)
                .unwrap()
                .iter()
                .any(|l| l.references.contains(&r))
        };
        assert!(!listed(&b));
        let fit = Fitting {
            fitted: BTreeSet::from([r.clone()]),
            ..Fitting::default()
        };
        assert!(!fit.is_empty());
        assert!(listed(&fit.apply(&b)));
    }

    #[test]
    fn a_new_value_shows_in_the_bom_and_a_stale_name_is_reported() {
        let b = demo();
        let r = b.footprints[0].reference.clone();
        let fit = Fitting {
            not_fitted: BTreeSet::from(["Z999".to_string()]),
            values: BTreeMap::from([
                (r.clone(), "42 ohm".to_string()),
                ("Z998".into(), "1".into()),
            ]),
            fitted: BTreeSet::from(["Z997".to_string()]),
        };
        assert_eq!(fit.unknown_references(&b), ["Z997", "Z998", "Z999"]);
        let v = fit.apply(&b);
        assert!(bom_lines(&v)
            .unwrap()
            .iter()
            .any(|l| l.value == "42 ohm" && l.references.contains(&r)));
    }
}
