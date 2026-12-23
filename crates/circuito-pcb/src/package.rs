// SPDX-License-Identifier: MIT OR Apache-2.0
//! The whole set of manufacturing files for a board, built in one go: Gerber layers, Excellon
//! drills, the pick-and-place file and the bill of materials.
//!
//! Everything is produced before anything is returned, so a caller that writes the files never
//! writes half a set: when one output cannot be produced the whole call fails and says which.

use crate::assembly::{self, AssemblyOptions};
use crate::board::Board;
use crate::error::{PcbError, Result};
use crate::excellon::{self, DrillOptions};
use crate::gerber::{self, GerberOptions};

/// One file of the set: its name and what goes in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
    pub name: String,
    pub content: String,
}

/// The files for one board, and what the outputs had to say about them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManufacturingSet {
    pub files: Vec<PackageFile>,
    pub warnings: Vec<String>,
}

/// A board's name as a file-name stem: letters, digits, `-` and `_`, anything else an underscore.
#[must_use]
pub fn base_name(board_name: &str) -> String {
    let s: String = board_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        "board".into()
    } else {
        s
    }
}

/// Build every manufacturing file of `board` with the default options.
///
/// # Errors
/// When any of the outputs cannot be produced; the message names which one.
pub fn manufacturing(board: &Board) -> Result<ManufacturingSet> {
    let step = |what: &str, e: PcbError| PcbError::Invalid(format!("{what}: {e}"));
    let gerbers =
        gerber::write_all(board, &GerberOptions::default()).map_err(|e| step("gerber", e))?;
    let drills =
        excellon::write_drills(board, &DrillOptions::default()).map_err(|e| step("drill", e))?;
    let pos = assembly::pick_and_place_csv(board, &AssemblyOptions::default())
        .map_err(|e| step("pick and place", e))?;
    let bom = assembly::bom_csv(board).map_err(|e| step("bill of materials", e))?;
    let base = base_name(&board.name);
    let mut files: Vec<PackageFile> = gerbers
        .files
        .iter()
        .map(|f| PackageFile {
            name: f.file_name.clone(),
            content: f.content.clone(),
        })
        .collect();
    files.extend(drills.files.iter().map(|f| PackageFile {
        name: f.file_name.clone(),
        content: f.content.clone(),
    }));
    files.push(PackageFile {
        name: format!("{base}-pos.csv"),
        content: pos,
    });
    files.push(PackageFile {
        name: format!("{base}-bom.csv"),
        content: bom,
    });
    let warnings = gerbers
        .warnings
        .iter()
        .chain(&drills.warnings)
        .cloned()
        .chain(assembly::reference_notes(board))
        .collect();
    Ok(ManufacturingSet { files, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_a_safe_file_stem() {
        assert_eq!(base_name("amp demo/1"), "amp_demo_1");
        assert_eq!(base_name(""), "board");
        assert_eq!(base_name("ok-name_2"), "ok-name_2");
    }

    #[test]
    fn the_set_holds_gerbers_drills_positions_and_parts() {
        let b = Board::from_json(include_str!("../../../examples/demo-board.circuito-pcb"))
            .expect("the demo board loads");
        let set = manufacturing(&b).expect("the demo board can be made");
        let names: Vec<&str> = set.files.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"amplifier-demo-pos.csv"), "{names:?}");
        assert!(names.contains(&"amplifier-demo-bom.csv"), "{names:?}");
        assert!(names.contains(&"amplifier-demo-F_Cu.gbr"), "{names:?}");
        assert!(names.contains(&"amplifier-demo-Edge_Cuts.gbr"), "{names:?}");
        assert!(names.contains(&"amplifier-demo-PTH.drl"), "{names:?}");
        assert!(set.files.iter().all(|f| !f.content.is_empty()));
        let bom = &set
            .files
            .iter()
            .find(|f| f.name.ends_with("-bom.csv"))
            .expect("a bill of materials")
            .content;
        assert!(bom.starts_with("Qty,Value,Package,References"), "{bom}");
    }

    #[test]
    fn a_board_with_a_repeated_reference_is_made_and_says_so() {
        let mut b = Board::from_json(include_str!("../../../examples/demo-board.circuito-pcb"))
            .expect("the demo board loads");
        let plain = manufacturing(&b).expect("the demo board can be made");
        let first = b.footprints[0].reference.clone();
        b.footprints[1].reference = first.clone();
        let set = manufacturing(&b).expect("a repeated reference does not stop the files");
        assert_eq!(set.files.len(), plain.files.len());
        assert!(
            set.warnings
                .iter()
                .any(|w| w.contains(&format!("reference {first} is used by 2 footprints"))),
            "{:?}",
            set.warnings
        );
    }
}
