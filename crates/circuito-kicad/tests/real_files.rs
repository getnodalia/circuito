// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real boards from the internet, checked against what their own files say.
//!
//! Set `CIRCUITO_REAL_FILES` to a directory of `.kicad_pcb` files (for example KiCad's own demo
//! projects, downloaded by hand: they are not in this repository). Without it the test passes
//! having checked nothing. For every board:
//!
//! * the board imports, and what the file holds of tracks, vias and footprints is counted;
//! * every pad is where the file puts it, worked out here from the file with KiCad's own rotation
//!   formula (not with this crate's placement code), on both sides of the board;
//! * exporting and importing again keeps the same pads, tracks and vias at the same places.
//!
//! What the import reports as not imported is printed, not hidden.
use circuito_kicad::pcb::import;
use circuito_kicad::sexpr::{parse, Node};
use circuito_kicad::write_pcb::export;
use circuito_pcb::board::{Board, TrackGeom};
use circuito_pcb::transform::pad_center;

fn num(n: Option<&Node>) -> f64 {
    n.and_then(Node::text)
        .and_then(|t| t.parse().ok())
        .unwrap_or(0.0)
}

/// The pad centres of the footprints of a board file in board coordinates (nm, Y up), from the
/// file alone: position plus the pad's offset turned by the footprint's angle.
/// Whether a pad of a file has copper: a pad on paste or mask layers only is not a copper object.
fn has_copper(pad: &Node) -> bool {
    pad.child("layers").is_some_and(|l| {
        l.args()
            .iter()
            .filter_map(Node::text)
            .any(|n| n.ends_with(".Cu"))
    })
}

fn expected_pads(root: &Node) -> Vec<Vec<(i64, i64)>> {
    let mut out = Vec::new();
    for fp in root.children("footprint") {
        let at = fp.child("at").map(Node::args).unwrap_or(&[]);
        let (x, y, a) = (num(at.first()), num(at.get(1)), num(at.get(2)));
        let (s, c) = a.to_radians().sin_cos();
        let mut pads = Vec::new();
        for pad in fp.children("pad").filter(|p| has_copper(p)) {
            let pat = pad.child("at").map(Node::args).unwrap_or(&[]);
            let (lx, ly) = (num(pat.first()), num(pat.get(1)));
            // KiCad turns with Y down: x' = x cos + y sin, y' = -x sin + y cos.
            let (px, py) = (x + lx * c + ly * s, y - lx * s + ly * c);
            pads.push(((px * 1e6).round() as i64, (-py * 1e6).round() as i64));
        }
        out.push(pads);
    }
    out
}

fn placed(board: &Board) -> Vec<Vec<(i64, i64)>> {
    board
        .footprints
        .iter()
        .map(|f| {
            f.pads
                .iter()
                .filter_map(|p| pad_center(f, p).ok().map(|c| (c.x, c.y)))
                .collect()
        })
        .collect()
}

fn tracks(board: &Board) -> Vec<(i64, i64, i64, i64)> {
    let mut v: Vec<_> = board
        .tracks
        .iter()
        .map(|t| {
            let (a, b) = match &t.geom {
                TrackGeom::Segment { start, end } => (*start, *end),
                TrackGeom::Arc(a) => (a.start, a.end),
            };
            let (a, b) = if (a.x, a.y) <= (b.x, b.y) {
                (a, b)
            } else {
                (b, a)
            };
            (a.x, a.y, b.x, b.y)
        })
        .collect();
    v.sort_unstable();
    v
}

fn vias(board: &Board) -> Vec<(i64, i64, i64)> {
    let mut v: Vec<_> = board
        .vias
        .iter()
        .map(|v| (v.position.x, v.position.y, v.diameter))
        .collect();
    v.sort_unstable();
    v
}

#[test]
fn real_boards_import_where_their_files_say_and_survive_a_round_trip() {
    let Ok(dir) = std::env::var("CIRCUITO_REAL_FILES") else {
        eprintln!("CIRCUITO_REAL_FILES is not set: no real board was checked");
        return;
    };
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "kicad_pcb"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no .kicad_pcb file in {dir}");
    let mut failures = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&path).unwrap();
        let root = parse(&text).unwrap();
        let imp = match import(&text, &name) {
            Ok(i) => i,
            Err(e) => {
                failures.push(format!("{name}: does not import: {e}"));
                continue;
            }
        };
        let b = &imp.board;
        let file_fp = root.children("footprint").count();
        let file_pads: usize = root
            .children("footprint")
            .map(|f| f.children("pad").filter(|p| has_copper(p)).count())
            .sum();
        // A segment from a point to itself has no direction or length: the import says it skips it.
        let file_tracks = root
            .children("segment")
            .filter(|t| t.child("start").map(Node::args) != t.child("end").map(Node::args))
            .count()
            + root.children("arc").count();
        let file_vias = root.children("via").count();
        let pads: usize = b.footprints.iter().map(|f| f.pads.len()).sum();
        eprintln!(
            "{name}: footprints {}/{file_fp}, pads {pads}/{file_pads}, tracks {}/{file_tracks}, vias {}/{file_vias}, {} warning(s)",
            b.footprints.len(),
            b.tracks.len(),
            b.vias.len(),
            imp.warnings.len()
        );
        for w in imp.warnings.iter().take(40) {
            eprintln!("    {w}");
        }
        if (b.footprints.len(), pads, b.tracks.len(), b.vias.len())
            != (file_fp, file_pads, file_tracks, file_vias)
        {
            failures.push(format!("{name}: items are missing after the import"));
            continue;
        }
        let (want, got) = (expected_pads(&root), placed(b));
        let off = want
            .iter()
            .zip(&got)
            .flat_map(|(w, g)| w.iter().zip(g))
            .filter(|(w, g)| (w.0 - g.0).abs() > 5 || (w.1 - g.1).abs() > 5)
            .count();
        if off > 0 {
            failures.push(format!(
                "{name}: {off} pad(s) are not where the file puts them"
            ));
        }
        let out = match export(b) {
            Ok(o) => o,
            Err(e) => {
                failures.push(format!("{name}: does not export: {e}"));
                continue;
            }
        };
        let back = match import(&out.text, &name) {
            Ok(i) => i.board,
            Err(e) => {
                failures.push(format!("{name}: its export does not import: {e}"));
                continue;
            }
        };
        if placed(&back) != got || tracks(&back) != tracks(b) || vias(&back) != vias(b) {
            failures.push(format!(
                "{name}: pads, tracks or vias moved in the round trip"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
