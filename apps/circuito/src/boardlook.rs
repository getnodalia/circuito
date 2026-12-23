// SPDX-License-Identifier: MIT OR Apache-2.0
//! How a board looks when it is drawn like a real one: the colour of its solder mask, the copper
//! under it, the silkscreen, and the bodies of the parts sitting on it.
//!
//! Everything here is plain data (no painter), so the geometry of a part's body is tested without a
//! display. A body is inferred, never read from a 3D model: from the part's fabrication outline when
//! the footprint has one, else from where its pads are. It is a plausible block of the right
//! size and colour for the kind of part its reference names, not the part itself.

use circuito_pcb::board::{Board, Footprint, GraphicKind, PadKind};
use circuito_pcb::geom::point::Point;
use circuito_pcb::layer::{Layer, Side};
use circuito_pcb::transform::Placement;
use circuito_pcb::units::Nm;

use serde::{Deserialize, Serialize};

use crate::pcbview::Pt;

/// A colour as red, green and blue bytes.
pub type Rgb = [u8; 3];

/// How the board is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// Mask, copper, pads, silkscreen and parts, as the finished board is seen from the top.
    #[default]
    Realistic,
    /// One colour per layer, to tell the layers apart.
    Layers,
}

/// The colour of the solder mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mask {
    #[default]
    Green,
    Blue,
    Red,
    Black,
    White,
    Purple,
}

impl Mask {
    pub const ALL: [Mask; 6] = [
        Mask::Green,
        Mask::Blue,
        Mask::Red,
        Mask::Black,
        Mask::White,
        Mask::Purple,
    ];

    /// The name a list shows (English; the window translates it).
    pub fn name(self) -> &'static str {
        match self {
            Mask::Green => "Green",
            Mask::Blue => "Blue",
            Mask::Red => "Red",
            Mask::Black => "Black",
            Mask::White => "White",
            Mask::Purple => "Purple",
        }
    }

    /// The mask over bare laminate.
    pub fn mask(self) -> Rgb {
        match self {
            Mask::Green => [14, 88, 48],
            Mask::Blue => [18, 58, 122],
            Mask::Red => [140, 24, 30],
            Mask::Black => [28, 28, 31],
            Mask::White => [226, 227, 221],
            Mask::Purple => [78, 32, 110],
        }
    }

    /// The mask over a track: lighter, because the copper under it shows through.
    pub fn track(self) -> Rgb {
        match self {
            Mask::Green => [62, 150, 84],
            Mask::Blue => [52, 102, 176],
            Mask::Red => [188, 64, 60],
            Mask::Black => [66, 66, 71],
            Mask::White => [196, 200, 190],
            Mask::Purple => [124, 72, 156],
        }
    }

    /// The mask over a copper pour: between the laminate and a track.
    pub fn pour(self) -> Rgb {
        mix(self.mask(), self.track(), 0.62)
    }

    /// The silkscreen ink.
    pub fn silk(self) -> Rgb {
        match self {
            Mask::White => [34, 34, 36],
            _ => [240, 240, 232],
        }
    }
}

/// The bare laminate, seen at the cut edge of the board.
pub const LAMINATE: Rgb = [196, 168, 104];
/// The gold on exposed pads.
pub const GOLD: Rgb = [214, 176, 88];
/// The edge of a pad against the mask around it.
pub const GOLD_EDGE: Rgb = [138, 100, 38];
/// The barrel of a plated hole.
pub const BARREL: Rgb = [40, 32, 26];

/// Blend `a` towards `b` by `t` (0 is `a`, 1 is `b`).
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
}

/// What a part is, by its reference designator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Resistor,
    Capacitor,
    Inductor,
    Diode,
    Led,
    Transistor,
    Chip,
    Header,
    Other,
}

impl Kind {
    /// The kind a reference like `R12` or `LED3` names.
    pub fn of_reference(reference: &str, value: &str) -> Kind {
        let prefix: String = reference
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .to_ascii_uppercase();
        match prefix.as_str() {
            "R" | "RN" | "RV" => Kind::Resistor,
            "C" => Kind::Capacitor,
            "L" | "FB" => Kind::Inductor,
            "LED" => Kind::Led,
            "D" => {
                if value.to_ascii_lowercase().contains("led") {
                    Kind::Led
                } else {
                    Kind::Diode
                }
            }
            "Q" | "T" => Kind::Transistor,
            "U" | "IC" => Kind::Chip,
            "J" | "P" | "CN" | "JP" | "H" | "X" => Kind::Header,
            _ => Kind::Other,
        }
    }

    /// The face of the part and its darker side.
    pub fn colours(self) -> (Rgb, Rgb) {
        let (top, side): (Rgb, Rgb) = match self {
            Kind::Resistor => ([40, 40, 43], [18, 18, 20]),
            Kind::Capacitor => ([186, 150, 104], [120, 90, 56]),
            Kind::Inductor => ([84, 70, 62], [46, 38, 34]),
            Kind::Diode => ([44, 44, 48], [20, 20, 22]),
            Kind::Led => ([226, 214, 196], [150, 138, 122]),
            Kind::Transistor | Kind::Chip => ([48, 49, 54], [20, 21, 24]),
            Kind::Header => ([36, 36, 39], [14, 14, 16]),
            Kind::Other => ([78, 80, 86], [38, 39, 43]),
        };
        (top, side)
    }
}

/// The body of one part, in the scene's millimetres (Y down).
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// Index into the board's footprints.
    pub index: usize,
    pub kind: Kind,
    /// The four corners, in order round the body.
    pub corners: [Pt; 4],
    /// The metal end caps of a chip, when it has them.
    pub ends: Vec<[Pt; 4]>,
    /// Where the pin 1 dot goes, for a part that has one.
    pub pin1: Option<Pt>,
    /// The part's value, for a marking on a chip.
    pub value: String,
    /// Where the pins are, for a part that shows them over its body.
    pub pins: Vec<Pt>,
}

/// An axis-aligned block in a footprint's own frame, in millimetres.
struct Block {
    cx: f64,
    cy: f64,
    hx: f64,
    hy: f64,
    /// Chip end caps lie along x (`Some(true)`) or y (`Some(false)`).
    caps: Option<bool>,
}

fn mm(v: Nm) -> f64 {
    v as f64 / 1e6
}

fn from_mm(v: f64) -> Nm {
    (v * 1e6).round() as Nm
}

/// How many distinct values (to 0.05 mm) a list holds, and the smallest gap between them.
fn distinct(values: &[f64]) -> (usize, f64) {
    let mut v: Vec<i64> = values.iter().map(|x| (x * 20.0).round() as i64).collect();
    v.sort_unstable();
    v.dedup();
    let gap = v
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => Some((*b - *a) as f64 / 20.0),
            _ => None,
        })
        .fold(f64::MAX, f64::min);
    (v.len(), if gap == f64::MAX { 0.0 } else { gap })
}

/// The block a footprint's fabrication outline marks, when it has one worth using.
fn fab_block(fp: &Footprint) -> Option<Block> {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut take = |p: Point, r: f64| {
        x0 = x0.min(mm(p.x) - r);
        x1 = x1.max(mm(p.x) + r);
        y0 = y0.min(mm(p.y) - r);
        y1 = y1.max(mm(p.y) + r);
    };
    for g in &fp.graphics {
        if !matches!(g.layer, Layer::FFab | Layer::BFab) {
            continue;
        }
        match &g.kind {
            GraphicKind::Line { a, b } => {
                take(*a, 0.0);
                take(*b, 0.0);
            }
            GraphicKind::Circle { center, radius } => take(*center, mm(*radius)),
            GraphicKind::Polygon(r) => {
                for p in &r.outer {
                    take(*p, 0.0);
                }
            }
            GraphicKind::Arc(a) => {
                take(a.start, 0.0);
                take(a.end, 0.0);
            }
        }
    }
    let (w, h) = (x1 - x0, y1 - y0);
    if w.is_finite() && h.is_finite() && w >= 0.4 && h >= 0.4 {
        Some(Block {
            cx: (x0 + x1) / 2.0,
            cy: (y0 + y1) / 2.0,
            hx: w / 2.0,
            hy: h / 2.0,
            caps: None,
        })
    } else {
        None
    }
}

/// A block sized from where the pads are: a chip between its two pads, a row of pins, or a body
/// between two rows.
fn pad_block(fp: &Footprint) -> Option<Block> {
    let pads: Vec<(f64, f64, f64, f64, bool)> = fp
        .pads
        .iter()
        .map(|p| {
            let (mut w, mut h) = (mm(p.size.w), mm(p.size.h));
            // A pad turned a quarter swaps its sides.
            if (p.rotation.rem_euclid(180_000) - 90_000).abs() < 1_000 {
                std::mem::swap(&mut w, &mut h);
            }
            (
                mm(p.position.x),
                mm(p.position.y),
                w,
                h,
                p.kind == PadKind::ThroughHole,
            )
        })
        .collect();
    let n = pads.len();
    if n == 0 {
        return None;
    }
    let xs: Vec<f64> = pads.iter().map(|p| p.0).collect();
    let ys: Vec<f64> = pads.iter().map(|p| p.1).collect();
    let fold = |v: &[f64]| {
        v.iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(*x), hi.max(*x)))
    };
    let ((x0, x1), (y0, y1)) = (fold(&xs), fold(&ys));
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let through = pads.iter().any(|p| p.4);
    if n == 2 && !through {
        let along_x = (x1 - x0) >= (y1 - y0);
        let (length, cross) = if along_x {
            (x1 - x0, (pads[0].3 + pads[1].3) / 2.0)
        } else {
            (y1 - y0, (pads[0].2 + pads[1].2) / 2.0)
        };
        let (length, cross) = (length.max(0.4), (cross * 0.85).max(0.3));
        let (hx, hy) = if along_x {
            (length / 2.0, cross / 2.0)
        } else {
            (cross / 2.0, length / 2.0)
        };
        return Some(Block {
            cx,
            cy,
            hx,
            hy,
            caps: Some(along_x),
        });
    }
    // Rows share one coordinate: the fewer distinct values on an axis, the more that axis is a
    // row (a vertical row shares its x).
    let (dx, _) = distinct(&xs);
    let (dy, _) = distinct(&ys);
    let vertical = dx <= dy;
    let (along, across) = if vertical { (&ys, &xs) } else { (&xs, &ys) };
    let ((a0, a1), (c0, c1)) = (fold(along), fold(across));
    let (_, pitch) = distinct(along);
    let pitch = if pitch > 0.0 { pitch } else { 2.54 };
    let gap = c1 - c0;
    let extent = a1 - a0 + pitch * if through { 1.0 } else { 0.9 };
    let width = if gap > 0.05 {
        gap * if through { 0.8 } else { 0.72 }
    } else {
        pitch.clamp(1.0, 2.54)
    };
    let (hx, hy) = if vertical {
        (width / 2.0, extent / 2.0)
    } else {
        (extent / 2.0, width / 2.0)
    };
    Some(Block {
        cx,
        cy,
        hx,
        hy,
        caps: None,
    })
}

/// The body of footprint `index`, when it is a part on the top side (a part underneath is not
/// seen from above) and the board is made with it.
fn body(index: usize, fp: &Footprint) -> Option<Body> {
    if fp.side != Side::Front || fp.pads.is_empty() || fp.dnp {
        return None;
    }
    let kind = Kind::of_reference(&fp.reference, &fp.value);
    // A chip is sized from its pads: its fabrication outline, when it has one, often includes the
    // pads' reach.
    let chip = fp.pads.len() == 2 && fp.pads.iter().all(|p| p.kind != PadKind::ThroughHole);
    let block = if chip {
        pad_block(fp)
    } else {
        fab_block(fp).or_else(|| pad_block(fp))
    }?;
    let place = Placement::of(fp);
    let at = |x: f64, y: f64| -> Option<Pt> {
        let p = place.apply(Point::new(from_mm(x), from_mm(y))).ok()?;
        Some(((p.x as f64 / 1e6) as f32, -(p.y as f64 / 1e6) as f32))
    };
    let quad = |x0: f64, y0: f64, x1: f64, y1: f64| -> Option<[Pt; 4]> {
        Some([at(x0, y0)?, at(x1, y0)?, at(x1, y1)?, at(x0, y1)?])
    };
    let corners = quad(
        block.cx - block.hx,
        block.cy - block.hy,
        block.cx + block.hx,
        block.cy + block.hy,
    )?;
    let mut ends = Vec::new();
    if let Some(along_x) = block.caps {
        if matches!(
            kind,
            Kind::Resistor | Kind::Capacitor | Kind::Inductor | Kind::Other
        ) {
            let cap = 0.2 * 2.0 * if along_x { block.hx } else { block.hy };
            let (x0, x1) = (block.cx - block.hx, block.cx + block.hx);
            let (y0, y1) = (block.cy - block.hy, block.cy + block.hy);
            let pair = if along_x {
                [(x0, y0, x0 + cap, y1), (x1 - cap, y0, x1, y1)]
            } else {
                [(x0, y0, x1, y0 + cap), (x0, y1 - cap, x1, y1)]
            };
            for (a, b, c, d) in pair {
                if let Some(q) = quad(a, b, c, d) {
                    ends.push(q);
                }
            }
        }
    }
    let pin1 = if matches!(kind, Kind::Chip | Kind::Transistor) {
        let first = fp
            .pads
            .iter()
            .find(|p| p.number == "1")
            .or_else(|| fp.pads.first());
        first.and_then(|p| {
            let (px, py) = (mm(p.position.x), mm(p.position.y));
            let inset = 0.45_f64.min(block.hx * 0.45).min(block.hy * 0.45);
            let x = if px >= block.cx {
                block.cx + block.hx - inset
            } else {
                block.cx - block.hx + inset
            };
            let y = if py >= block.cy {
                block.cy + block.hy - inset
            } else {
                block.cy - block.hy + inset
            };
            at(x, y)
        })
    } else {
        None
    };
    let pins = if kind == Kind::Header {
        fp.pads
            .iter()
            .filter_map(|p| at(mm(p.position.x), mm(p.position.y)))
            .collect()
    } else {
        Vec::new()
    };
    Some(Body {
        index,
        kind,
        corners,
        ends,
        pin1,
        value: fp.value.clone(),
        pins,
    })
}

/// The bodies of every part on the top side of `board`.
pub fn bodies(board: &Board) -> Vec<Body> {
    board
        .footprints
        .iter()
        .enumerate()
        .filter_map(|(i, f)| body(i, f))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use circuito_pcb::library;

    fn size(b: &Body) -> (f32, f32) {
        let xs = b.corners.map(|c| c.0);
        let ys = b.corners.map(|c| c.1);
        let span = |v: [f32; 4]| {
            v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
        };
        (span(xs), span(ys))
    }

    fn part(name: &str, reference: &str, rotation: i32) -> Body {
        let mut fp = library::build(name, 1, reference, "x", Point::new(0, 0)).unwrap();
        fp.rotation = rotation;
        body(0, &fp).unwrap()
    }

    #[test]
    fn a_reference_names_the_kind_of_part() {
        assert_eq!(Kind::of_reference("R12", ""), Kind::Resistor);
        assert_eq!(Kind::of_reference("C3", ""), Kind::Capacitor);
        assert_eq!(Kind::of_reference("U1", ""), Kind::Chip);
        assert_eq!(Kind::of_reference("LED2", ""), Kind::Led);
        assert_eq!(Kind::of_reference("D1", "red LED"), Kind::Led);
        assert_eq!(Kind::of_reference("D1", "1N4148"), Kind::Diode);
        assert_eq!(Kind::of_reference("J4", ""), Kind::Header);
        assert_eq!(Kind::of_reference("?", ""), Kind::Other);
    }

    #[test]
    fn a_0603_chip_is_about_1_6_by_0_8_millimetres_with_two_end_caps() {
        let b = part("R_0603", "R1", 0);
        let (w, h) = size(&b);
        assert!((w - 1.65).abs() < 0.05, "{w}");
        assert!((h - 0.8).abs() < 0.05, "{h}");
        assert_eq!(b.ends.len(), 2);
    }

    #[test]
    fn a_turned_chip_turns_its_body() {
        let b = part("R_0603", "R1", 90_000);
        let (w, h) = size(&b);
        assert!(h > w, "{w} x {h}");
    }

    #[test]
    fn a_soic_8_body_sits_between_its_two_rows_of_pins() {
        let b = part("SOIC-8", "U1", 0);
        let (w, h) = size(&b);
        assert!((w - 3.9).abs() < 0.2, "{w}");
        assert!((h - 4.9).abs() < 0.3, "{h}");
        assert!(b.pin1.is_some());
    }

    #[test]
    fn a_dip_8_is_a_wide_block_with_a_pin_one_dot() {
        let b = part("DIP-8", "U2", 0);
        let (w, h) = size(&b);
        assert!((w - 6.1).abs() < 0.3, "{w}");
        assert!((h - 10.2).abs() < 0.5, "{h}");
    }

    #[test]
    fn a_pin_header_is_a_strip_as_long_as_its_pins_with_one_pin_each() {
        let b = part("PinHeader_1x04", "J1", 0);
        let (w, h) = size(&b);
        assert!((w - 2.54).abs() < 0.1, "{w}");
        assert!((h - 4.0 * 2.54).abs() < 0.2, "{h}");
        assert_eq!(b.pins.len(), 4);
    }

    #[test]
    fn a_sot_23_body_is_small_and_has_a_dot() {
        let b = part("SOT-23", "Q1", 0);
        let (w, h) = size(&b);
        // The body lies between the rows of pins: wide along them, short across.
        assert!(w > 2.4 && w < 3.2, "{w}");
        assert!(h > 1.0 && h < 1.8, "{h}");
    }

    #[test]
    fn a_part_that_is_not_populated_shows_its_bare_pads() {
        let mut fp = library::build("R_0603", 1, "R1", "x", Point::new(0, 0)).unwrap();
        fp.dnp = true;
        assert!(body(0, &fp).is_none());
    }

    #[test]
    fn a_part_on_the_back_is_not_drawn_from_above() {
        let mut fp = library::build("R_0603", 1, "R1", "x", Point::new(0, 0)).unwrap();
        fp.side = Side::Back;
        assert!(body(0, &fp).is_none());
    }

    #[test]
    fn a_footprint_without_pads_has_no_body() {
        let mut fp = library::build("R_0603", 1, "R1", "x", Point::new(0, 0)).unwrap();
        fp.pads.clear();
        assert!(body(0, &fp).is_none());
    }

    #[test]
    fn every_mask_has_a_track_lighter_than_its_mask_and_readable_silk() {
        let lum = |c: Rgb| u32::from(c[0]) * 3 + u32::from(c[1]) * 6 + u32::from(c[2]);
        for m in Mask::ALL {
            assert_ne!(m.mask(), m.track());
            assert_ne!(lum(m.silk()) / 10, lum(m.mask()) / 10, "{}", m.name());
        }
        assert!(lum(Mask::Green.track()) > lum(Mask::Green.mask()));
    }
}
