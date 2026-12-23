// SPDX-License-Identifier: MIT OR Apache-2.0
//! A small library of footprints drawn in code: chip resistors and capacitors, SOT-23, SOIC-8,
//! DIP-8 and pin headers.
//!
//! The dimensions are nominal values of the common packages (pad sizes, pitches and drills are
//! facts about the parts, not anyone's artwork); the drawing and the numbering are generated here.
//! Pin 1 is at the top left in the footprint's frame (Y up), numbers run down the left side and up
//! the right one. Nothing here claims a land pattern is fit for production: check the part's
//! datasheet before ordering a board.

use crate::board::{
    Drill, Footprint, Graphic, GraphicKind, Id, Justify, Pad, PadKind, PadShape, Size, TextItem,
};
use crate::error::{PcbError, Result};
use crate::geom::point::Point;
use crate::geom::region::Region;
use crate::layer::{Layer, Side};
use crate::units::{Nm, MM};

/// What the library offers for one package.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// The package name stored in the footprint (`R_0603`).
    pub name: &'static str,
    /// A readable description for a list.
    pub label: &'static str,
    /// The reference designator prefix (`R`).
    pub prefix: &'static str,
    /// Number of pads.
    pub pads: usize,
}

/// Every package in the library, in the order a list shows them.
pub const PACKAGES: [Package; 14] = [
    pkg("R_0402", "Resistor 0402", "R", 2),
    pkg("R_0603", "Resistor 0603", "R", 2),
    pkg("R_0805", "Resistor 0805", "R", 2),
    pkg("R_1206", "Resistor 1206", "R", 2),
    pkg("C_0402", "Capacitor 0402", "C", 2),
    pkg("C_0603", "Capacitor 0603", "C", 2),
    pkg("C_0805", "Capacitor 0805", "C", 2),
    pkg("SOT-23", "Transistor SOT-23", "Q", 3),
    pkg("SOIC-8", "IC SOIC-8 (1.27 mm)", "U", 8),
    pkg("DIP-8", "IC DIP-8 (7.62 mm)", "U", 8),
    pkg("PinHeader_1x02", "Pin header 1x2 (2.54 mm)", "J", 2),
    pkg("PinHeader_1x04", "Pin header 1x4 (2.54 mm)", "J", 4),
    pkg("SolderJumper_2_Bridged", "Solder jumper, bridged", "JP", 2),
    pkg("NetTie_2", "Net tie, two pads", "NT", 2),
];

const fn pkg(
    name: &'static str,
    label: &'static str,
    prefix: &'static str,
    pads: usize,
) -> Package {
    Package {
        name,
        label,
        prefix,
        pads,
    }
}

/// Look a package up by name.
#[must_use]
pub fn package(name: &str) -> Option<&'static Package> {
    PACKAGES.iter().find(|p| p.name == name)
}

fn mm(v: f64) -> Nm {
    (v * MM as f64).round() as Nm
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mm(x), mm(y))
}

/// One pad before it has an id.
struct PadSpec {
    number: String,
    centre: Point,
    w: Nm,
    h: Nm,
    shape: PadShape,
    through: Option<Nm>,
}

fn smd(number: usize, x: f64, y: f64, w: f64, h: f64) -> PadSpec {
    PadSpec {
        number: number.to_string(),
        centre: at(x, y),
        w: mm(w),
        h: mm(h),
        shape: PadShape::RoundRect {
            corner_radius: mm(w.min(h) * 0.25),
        },
        through: None,
    }
}

fn hole(number: usize, x: f64, y: f64, size: f64, drill: f64, first: bool) -> PadSpec {
    PadSpec {
        number: number.to_string(),
        centre: at(x, y),
        w: mm(size),
        h: mm(size),
        shape: if first {
            PadShape::Rect
        } else {
            PadShape::Circle
        },
        through: Some(mm(drill)),
    }
}

/// Two pads on the x axis: `pitch` is the distance between their centres.
fn chip(w: f64, h: f64, pitch: f64) -> Vec<PadSpec> {
    vec![
        smd(1, -pitch / 2.0, 0.0, w, h),
        smd(2, pitch / 2.0, 0.0, w, h),
    ]
}

/// A dual in-line outline: `n` pads, `rows` apart, `pitch` along the rows.
fn dual(
    n: usize,
    row_gap: f64,
    pitch: f64,
    through: Option<(f64, f64)>,
    smd_w: f64,
) -> Vec<PadSpec> {
    let side = n / 2;
    let top = (side as f64 - 1.0) * pitch / 2.0;
    let mut v = Vec::new();
    for i in 0..n {
        let (x, y) = if i < side {
            (-row_gap / 2.0, top - i as f64 * pitch)
        } else {
            (row_gap / 2.0, -top + (i - side) as f64 * pitch)
        };
        match through {
            Some((size, drill)) => v.push(hole(i + 1, x, y, size, drill, i == 0)),
            None => v.push(smd(i + 1, x, y, smd_w, 0.6)),
        }
    }
    v
}

fn specs(name: &str) -> Option<Vec<PadSpec>> {
    Some(match name {
        "R_0402" | "C_0402" => chip(0.56, 0.62, 1.02),
        "R_0603" | "C_0603" => chip(0.9, 0.95, 1.65),
        "R_0805" | "C_0805" => chip(1.0, 1.45, 2.0),
        "R_1206" => chip(1.15, 1.8, 3.0),
        "SOT-23" => vec![
            smd(1, -0.95, 1.0, 0.8, 0.9),
            smd(2, 0.95, 1.0, 0.8, 0.9),
            smd(3, 0.0, -1.0, 0.8, 0.9),
        ],
        "SOIC-8" => dual(8, 5.4, 1.27, None, 1.55),
        "DIP-8" => dual(8, 7.62, 2.54, Some((1.6, 0.8)), 0.0),
        "PinHeader_1x02" => header(2),
        "PinHeader_1x04" => header(4),
        // Two pads a hair apart under one blob of solder, or two small pads that overlap.
        "SolderJumper_2_Bridged" => chip(1.0, 1.5, 1.3),
        "NetTie_2" => chip(0.5, 0.5, 0.4),
        _ => return None,
    })
}

fn header(n: usize) -> Vec<PadSpec> {
    let top = (n as f64 - 1.0) * 2.54 / 2.0;
    (0..n)
        .map(|i| hole(i + 1, 0.0, top - i as f64 * 2.54, 1.7, 1.0, i == 0))
        .collect()
}

/// Build the footprint `name` with its origin at `position`. Ids are `first_id`, `first_id + 1`, ...
/// in the order footprint, pads, drawing, texts. Pads carry no net.
///
/// # Errors
/// For a package that is not in [`PACKAGES`], or for an empty reference.
pub fn build(
    name: &str,
    first_id: u64,
    reference: &str,
    value: &str,
    position: Point,
) -> Result<Footprint> {
    let spec =
        specs(name).ok_or_else(|| PcbError::Invalid(format!("no footprint named {name}")))?;
    if reference.trim().is_empty() {
        return Err(PcbError::Invalid("a footprint needs a reference".into()));
    }
    let joined = matches!(name, "SolderJumper_2_Bridged" | "NetTie_2");
    let mut next = first_id;
    let mut take = || {
        let id = Id(next);
        next = next.saturating_add(1);
        id
    };
    let id = take();
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    let mut pads = Vec::with_capacity(spec.len());
    for p in &spec {
        x0 = x0.min(p.centre.x - p.w / 2);
        x1 = x1.max(p.centre.x + p.w / 2);
        y0 = y0.min(p.centre.y - p.h / 2);
        y1 = y1.max(p.centre.y + p.h / 2);
        pads.push(Pad {
            id: take(),
            number: p.number.clone(),
            kind: if p.through.is_some() {
                PadKind::ThroughHole
            } else {
                PadKind::Smd
            },
            shape: p.shape.clone(),
            position: p.centre,
            rotation: 0,
            size: Size { w: p.w, h: p.h },
            drill: p.through.map(|d| Drill {
                diameter: d,
                slot_length: None,
            }),
            net: None,
            mask: true,
            paste: p.through.is_none(),
            mask_margin: None,
            paste_margin: None,
        });
    }
    let rect = |m: Nm| {
        [
            Point::new(x0 - m, y0 - m),
            Point::new(x1 + m, y0 - m),
            Point::new(x1 + m, y1 + m),
            Point::new(x0 - m, y1 + m),
        ]
    };
    let silk = rect(mm(0.3));
    let mut graphics = Vec::new();
    for i in 0..4 {
        graphics.push(Graphic {
            id: take(),
            layer: Layer::FSilk,
            kind: GraphicKind::Line {
                a: silk[i],
                b: silk[(i + 1) % 4],
            },
            width: mm(0.15),
            filled: false,
        });
    }
    let courtyard = Region::new(rect(mm(0.5)).to_vec(), Vec::new()).ok();
    let texts = vec![TextItem {
        id: take(),
        layer: Layer::FSilk,
        text: "${REF}".into(),
        position: Point::new((x0 + x1) / 2, y1 + mm(1.1)),
        height: mm(0.8),
        thickness: mm(0.15),
        rotation: 0,
        mirrored: false,
        justify: Justify::Center,
    }];
    Ok(Footprint {
        id,
        reference: reference.to_string(),
        value: value.to_string(),
        package: name.to_string(),
        position,
        rotation: 0,
        side: Side::Front,
        pads,
        courtyard,
        graphics,
        texts,
        // A bridged jumper and a net tie carry no part: no bill-of-materials line, no placement.
        exclude_from_bom: joined,
        exclude_from_pos: joined,
        dnp: false,
        joined: if joined {
            vec![vec!["1".into(), "2".into()]]
        } else {
            Vec::new()
        },
    })
}
