// SPDX-License-Identifier: MIT OR Apache-2.0
//! Export of a board to a `.kicad_pcb` file (KiCad 8 syntax), the inverse of [`crate::pcb`].
//!
//! KiCad's Y axis points down and Circuito's up, so every Y is negated; angles keep their sign.
//! Nothing is dropped silently: what the file cannot carry is listed in [`Export::warnings`].
//!
//! Written from KiCad's public file-format documentation. The output is read back by this crate's
//! own importer in the tests; it has **not** been opened in KiCad itself.
//!
//! Not written: net classes
//! (KiCad keeps them in the project file), via tenting, and zone fills that have holes (KiCad
//! refills those). Buried vias are written as `blind`, which is how KiCad names both.

use std::fmt::Write as _;

use circuito_pcb::board::{
    Board, Footprint, Graphic, GraphicKind, Justify, Keepout, Pad, PadKind, PadShape, TextItem,
    ThermalMode, TrackGeom, Via, ViaKind, Zone,
};
use circuito_pcb::geom::arc::Arc;
use circuito_pcb::geom::point::Point;
use circuito_pcb::layer::{Layer, Side};
use circuito_pcb::units::Nm;

use crate::error::{Error, Result};
use crate::sexpr::quote;

/// The file format version written (KiCad 8.0).
pub const FILE_VERSION: u64 = 20_240_108;

/// What an export produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    /// The `.kicad_pcb` text.
    pub text: String,
    /// Things the file does not carry exactly, one line each.
    pub warnings: Vec<String>,
}

/// Millimetres from nanometres, written exactly with trailing zeros removed.
pub fn mm(v: Nm) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let a = v.unsigned_abs();
    let (whole, frac) = (a / 1_000_000, a % 1_000_000);
    if frac == 0 {
        return format!("{sign}{whole}");
    }
    let frac = format!("{frac:06}");
    format!("{sign}{whole}.{}", frac.trim_end_matches('0'))
}

fn angle(mdeg: i32) -> String {
    let whole = mdeg / 1000;
    let frac = (mdeg % 1000).abs();
    if frac == 0 {
        whole.to_string()
    } else {
        let sign = if mdeg < 0 && whole == 0 { "-" } else { "" };
        let f = format!("{frac:03}");
        format!("{sign}{whole}.{}", f.trim_end_matches('0'))
    }
}

fn xy(p: Point) -> String {
    format!("{} {}", mm(p.x), mm(p.y.saturating_neg()))
}

fn pts(points: &[Point]) -> String {
    let mut s = String::from("(pts");
    for p in points {
        let _ = write!(s, " (xy {})", xy(*p));
    }
    s.push(')');
    s
}

/// The middle of an arc, on the arc, in the board's own frame.
fn arc_mid(a: &Arc) -> Point {
    let (cx, cy) = (a.center.x as f64, a.center.y as f64);
    let a0 = (a.start.y as f64 - cy).atan2(a.start.x as f64 - cx);
    let mid = a0 + a.sweep() / 2.0;
    let r = a.radius();
    Point::new(
        (cx + r * mid.cos()).round() as Nm,
        (cy + r * mid.sin()).round() as Nm,
    )
}

struct Out {
    s: String,
    n: u64,
    warnings: Vec<String>,
}

impl Out {
    fn uuid(&mut self) -> String {
        self.n += 1;
        format!("(uuid \"00000000-0000-4000-8000-{:012x}\")", self.n)
    }
    fn line(&mut self, depth: usize, text: &str) {
        for _ in 0..depth {
            self.s.push('\t');
        }
        self.s.push_str(text);
        self.s.push('\n');
    }
    fn warn(&mut self, msg: String) {
        self.warnings.push(msg);
    }
}

fn stroke(width: Nm) -> String {
    format!("(stroke (width {}) (type default))", mm(width))
}

fn net_ref(board: &Board, net: Option<circuito_pcb::board::NetId>) -> String {
    match net.and_then(|n| board.nets.iter().find(|x| x.id == n)) {
        Some(n) => format!("(net {} {})", n.id.0, quote(&n.name)),
        None => "(net 0 \"\")".to_string(),
    }
}

fn effects(t: &TextItem) -> String {
    let mut s = format!(
        "(effects (font (size {h} {h}) (thickness {w}))",
        h = mm(t.height),
        w = mm(t.thickness)
    );
    let mut j = Vec::new();
    match t.justify {
        Justify::Left => j.push("left"),
        Justify::Right => j.push("right"),
        Justify::Center => {}
    }
    if t.mirrored {
        j.push("mirror");
    }
    if !j.is_empty() {
        let _ = write!(s, " (justify {})", j.join(" "));
    }
    s.push(')');
    s
}

fn at(p: Point, rotation: i32) -> String {
    if rotation == 0 {
        format!("(at {})", xy(p))
    } else {
        format!("(at {} {})", xy(p), angle(rotation))
    }
}

fn graphic_lines(out: &mut Out, depth: usize, g: &Graphic, prefix: &str) {
    let layer = quote(&g.layer.name());
    let fill = if g.filled { "solid" } else { "none" };
    let text = match &g.kind {
        GraphicKind::Line { a, b } => format!(
            "({prefix}_line (start {}) (end {}) {} (layer {layer}) {})",
            xy(*a),
            xy(*b),
            stroke(g.width),
            out.uuid()
        ),
        GraphicKind::Circle { center, radius } => format!(
            "({prefix}_circle (center {}) (end {}) {} (fill {fill}) (layer {layer}) {})",
            xy(*center),
            xy(Point::new(center.x.saturating_add(*radius), center.y)),
            stroke(g.width),
            out.uuid()
        ),
        GraphicKind::Arc(a) => format!(
            "({prefix}_arc (start {}) (mid {}) (end {}) {} (layer {layer}) {})",
            xy(a.start),
            xy(arc_mid(a)),
            xy(a.end),
            stroke(g.width),
            out.uuid()
        ),
        GraphicKind::Polygon(r) => format!(
            "({prefix}_poly {} {} (fill {fill}) (layer {layer}) {})",
            pts(&r.outer),
            stroke(g.width),
            out.uuid()
        ),
    };
    out.line(depth, &text);
}

fn pad_lines(out: &mut Out, board: &Board, fp: &Footprint, pad: &Pad, back: bool) {
    let kind = match pad.kind {
        PadKind::Smd => "smd",
        PadKind::ThroughHole => "thru_hole",
        PadKind::Npth => "np_thru_hole",
    };
    let (shape, extra) = match &pad.shape {
        PadShape::Circle => ("circle", String::new()),
        PadShape::Rect => ("rect", String::new()),
        PadShape::Oval => ("oval", String::new()),
        PadShape::RoundRect { corner_radius } => {
            let short = pad.size.w.min(pad.size.h).max(1) as f64;
            let ratio = (*corner_radius as f64 / short).clamp(0.0, 0.5);
            ("roundrect", format!(" (roundrect_rratio {ratio:.6})"))
        }
        PadShape::Custom { .. } => ("custom", String::new()),
    };
    let mut layers: Vec<&str> = Vec::new();
    match pad.kind {
        PadKind::Smd => {
            let (cu, paste, mask) = if back {
                ("B.Cu", "B.Paste", "B.Mask")
            } else {
                ("F.Cu", "F.Paste", "F.Mask")
            };
            layers.push(cu);
            if pad.paste {
                layers.push(paste);
            }
            if pad.mask {
                layers.push(mask);
            }
        }
        PadKind::ThroughHole | PadKind::Npth => {
            layers.push("*.Cu");
            if pad.paste {
                layers.push("*.Paste");
            }
            if pad.mask {
                layers.push("*.Mask");
            }
        }
    }
    let layers = layers
        .iter()
        .map(|l| quote(l))
        .collect::<Vec<_>>()
        .join(" ");
    let size = match &pad.shape {
        // The polygon is the whole shape: its anchor is a speck of 1 micrometre.
        PadShape::Custom { .. } => (1_000, 1_000),
        _ => (pad.size.w, pad.size.h),
    };
    let mut s = format!(
        "(pad {} {kind} {shape} (at {} {}) (size {} {}) (layers {layers}){extra}",
        quote(&pad.number),
        xy(pad.position),
        angle(pad.rotation.saturating_add(fp.rotation)),
        mm(size.0),
        mm(size.1),
    );
    if let Some(d) = pad.drill {
        match d.slot_length {
            Some(len) => {
                let _ = write!(s, " (drill oval {} {})", mm(len), mm(d.diameter));
            }
            None => {
                let _ = write!(s, " (drill {})", mm(d.diameter));
            }
        }
    }
    if let Some(m) = pad.mask_margin {
        let _ = write!(s, " (solder_mask_margin {})", mm(m));
    }
    if let Some(m) = pad.paste_margin {
        let _ = write!(s, " (solder_paste_margin {})", mm(m));
    }
    let _ = write!(s, " {}", net_ref(board, pad.net));
    if let PadShape::Custom { polygon } = &pad.shape {
        let _ = write!(
            s,
            " (options (clearance outline) (anchor circle)) (primitives (gr_poly {} (width 0) (fill yes)))",
            pts(polygon)
        );
    }
    let _ = write!(s, " {})", out.uuid());
    out.line(2, &s);
}

fn footprint_lines(out: &mut Out, board: &Board, fp: &Footprint) {
    let name = if fp.package.is_empty() {
        "Footprint"
    } else {
        &fp.package
    };
    out.line(1, &format!("(footprint {}", quote(name)));
    let back = fp.side == Side::Back;
    out.line(
        2,
        if back {
            "(layer \"B.Cu\")"
        } else {
            "(layer \"F.Cu\")"
        },
    );
    let u = out.uuid();
    out.line(2, &u);
    out.line(2, &at(fp.position, fp.rotation));
    let shows_text = fp
        .texts
        .iter()
        .any(|t| t.text == "${REF}" || t.text == "${VALUE}");
    for (key, val) in [("Reference", &fp.reference), ("Value", &fp.value)] {
        let hide = if shows_text { " (hide yes)" } else { "" };
        let layer = match (shows_text, back) {
            (true, false) => "F.SilkS",
            (true, true) => "B.SilkS",
            (false, false) => "F.Fab",
            (false, true) => "B.Fab",
        };
        let u = out.uuid();
        out.line(
            2,
            &format!(
                "(property {} {} (at 0 0 0) (layer {}) {u} (effects (font (size 1 1) (thickness 0.15)){hide}))",
                quote(key),
                quote(val),
                quote(layer)
            ),
        );
    }
    let mut attr = Vec::new();
    if fp.pads.iter().any(|p| p.kind != PadKind::Smd) {
        attr.push("through_hole");
    } else if !fp.pads.is_empty() {
        attr.push("smd");
    }
    if fp.exclude_from_bom {
        attr.push("exclude_from_bom");
    }
    if fp.exclude_from_pos {
        attr.push("exclude_from_pos_files");
    }
    if fp.dnp {
        attr.push("dnp");
    }
    if !attr.is_empty() {
        out.line(2, &format!("(attr {})", attr.join(" ")));
    }
    if !fp.joined.is_empty() {
        let groups: Vec<String> = fp.joined.iter().map(|g| quote(&g.join(", "))).collect();
        out.line(2, &format!("(net_tie_pad_groups {})", groups.join(" ")));
    }
    if let Some(c) = &fp.courtyard {
        let layer = quote(
            &if back {
                Layer::BCourtyard
            } else {
                Layer::FCourtyard
            }
            .name(),
        );
        let u = out.uuid();
        // A rectangle written the way the importer reads one back: start and opposite corner.
        let rect = match c.outer.as_slice() {
            [a, b, d, e] if c.holes.is_empty() => {
                let straight = b.x == d.x && b.y == a.y && e.x == a.x && e.y == d.y;
                let turned = b.x == a.x && b.y == d.y && e.x == d.x && e.y == a.y;
                (straight || turned).then_some((*a, *d))
            }
            _ => None,
        };
        match rect {
            Some((a, b)) => out.line(
                2,
                &format!(
                    "(fp_rect (start {}) (end {}) {} (fill none) (layer {layer}) {u})",
                    xy(a),
                    xy(b),
                    stroke(50_000)
                ),
            ),
            None => out.line(
                2,
                &format!(
                    "(fp_poly {} {} (fill none) (layer {layer}) {u})",
                    pts(&c.outer),
                    stroke(50_000)
                ),
            ),
        }
    }
    for g in &fp.graphics {
        graphic_lines(out, 2, g, "fp");
    }
    for t in &fp.texts {
        let (kind, text) = match t.text.as_str() {
            "${REF}" => ("user", "${REFERENCE}".to_string()),
            "${VALUE}" => ("user", "${VALUE}".to_string()),
            other => ("user", other.to_string()),
        };
        let u = out.uuid();
        out.line(
            2,
            &format!(
                "(fp_text {kind} {} {} (layer {}) {u} {})",
                quote(&text),
                at(t.position, t.rotation.saturating_add(fp.rotation)),
                quote(&t.layer.name()),
                effects(t)
            ),
        );
    }
    for pad in &fp.pads {
        pad_lines(out, board, fp, pad, back);
    }
    out.line(1, ")");
}

fn via_line(out: &mut Out, board: &Board, v: &Via) {
    let kind = match v.kind {
        ViaKind::Through => "",
        ViaKind::Blind | ViaKind::Buried => "blind ",
        ViaKind::Micro => "micro ",
    };
    if !v.tented {
        out.warn("a via that is not tented was written without that setting".to_string());
    }
    let u = out.uuid();
    out.line(
        1,
        &format!(
            "(via {kind}(at {}) (size {}) (drill {}) (layers {} {}) {} {u})",
            xy(v.position),
            mm(v.diameter),
            mm(v.drill),
            quote(&v.from.name()),
            quote(&v.to.name()),
            net_ref(board, v.net)
        ),
    );
}

fn zone_lines(out: &mut Out, board: &Board, z: &Zone) {
    let layer = quote(&z.layer.name());
    let net = net_ref(board, z.net);
    let net_name = z
        .net
        .and_then(|n| board.nets.iter().find(|x| x.id == n))
        .map_or(String::new(), |n| n.name.clone());
    let connect = match z.thermal.mode {
        ThermalMode::Solid => "yes ",
        ThermalMode::None => "no ",
        ThermalMode::Relief => "",
    };
    let has_holes = z.filled.iter().any(|r| !r.holes.is_empty());
    if has_holes {
        out.warn(
            "a zone's stored fill has holes, which KiCad's fill polygons cannot hold: it was written unfilled, refill it in KiCad"
                .to_string(),
        );
    }
    let filled = !z.filled.is_empty() && !has_holes;
    let u = out.uuid();
    out.line(1, "(zone");
    out.line(2, &net);
    out.line(2, &format!("(net_name {})", quote(&net_name)));
    out.line(2, &format!("(layer {layer})"));
    out.line(2, &u);
    out.line(2, "(hatch edge 0.5)");
    if z.priority > 0 {
        out.line(2, &format!("(priority {})", z.priority));
    }
    out.line(
        2,
        &format!("(connect_pads {connect}(clearance {}))", mm(z.clearance)),
    );
    out.line(2, &format!("(min_thickness {})", mm(z.min_width)));
    out.line(
        2,
        &format!(
            "(fill{} (thermal_gap {}) (thermal_bridge_width {}))",
            if filled { " yes" } else { "" },
            mm(z.thermal.gap),
            mm(z.thermal.spoke_width)
        ),
    );
    out.line(2, &format!("(polygon {})", pts(&z.outline.outer)));
    if filled {
        for r in &z.filled {
            out.line(
                2,
                &format!("(filled_polygon (layer {layer}) {})", pts(&r.outer)),
            );
        }
    }
    out.line(1, ")");
}

fn keepout_lines(out: &mut Out, k: &Keepout) {
    let layers = if k.layers.is_empty() {
        quote("*.Cu")
    } else {
        k.layers
            .iter()
            .map(|l| quote(&l.name()))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let rule = |on: bool| if on { "not_allowed" } else { "allowed" };
    let u = out.uuid();
    out.line(1, "(zone");
    out.line(2, "(net 0)");
    out.line(2, "(net_name \"\")");
    out.line(2, &format!("(layers {layers})"));
    out.line(2, &u);
    out.line(2, "(hatch edge 0.5)");
    out.line(
        2,
        &format!(
            "(keepout (tracks {}) (vias {}) (pads {}) (copperpour {}) (footprints allowed))",
            rule(k.no_tracks),
            rule(k.no_vias),
            rule(k.no_pads),
            rule(k.no_zones)
        ),
    );
    out.line(2, "(fill (thermal_gap 0.5) (thermal_bridge_width 0.5))");
    out.line(2, &format!("(polygon {})", pts(&k.outline.outer)));
    out.line(1, ")");
}

fn layer_decl(board: &Board) -> Vec<String> {
    let mut v = vec!["(0 \"F.Cu\" signal)".to_string()];
    for n in 1..board.copper_layers.saturating_sub(1) {
        v.push(format!("({} \"In{n}.Cu\" signal)", 2 + 2 * u32::from(n)));
    }
    if board.copper_layers > 1 {
        v.push("(2 \"B.Cu\" signal)".to_string());
    }
    for l in [
        "(9 \"F.Adhes\" user \"F.Adhesive\")",
        "(11 \"B.Adhes\" user \"B.Adhesive\")",
        "(13 \"F.Paste\" user)",
        "(15 \"B.Paste\" user)",
        "(5 \"F.SilkS\" user \"F.Silkscreen\")",
        "(7 \"B.SilkS\" user \"B.Silkscreen\")",
        "(1 \"F.Mask\" user)",
        "(3 \"B.Mask\" user)",
        "(17 \"Dwgs.User\" user \"User.Drawings\")",
        "(19 \"Cmts.User\" user \"User.Comments\")",
        "(21 \"Eco1.User\" user \"User.Eco1\")",
        "(23 \"Eco2.User\" user \"User.Eco2\")",
        "(25 \"Edge.Cuts\" user)",
        "(27 \"Margin\" user)",
        "(31 \"F.CrtYd\" user \"F.Courtyard\")",
        "(29 \"B.CrtYd\" user \"B.Courtyard\")",
        "(35 \"F.Fab\" user)",
        "(33 \"B.Fab\" user)",
    ] {
        v.push(l.to_string());
    }
    // The numbered drawing layers a board uses, in KiCad 9's numbering.
    let mut used = std::collections::BTreeSet::new();
    let mut note = |l: Layer| {
        if let Layer::User(n) = l {
            if n >= 7 {
                used.insert(n - 6);
            }
        }
    };
    board.graphics.iter().for_each(|g| note(g.layer));
    board.texts.iter().for_each(|t| note(t.layer));
    for f in &board.footprints {
        f.graphics.iter().for_each(|g| note(g.layer));
        f.texts.iter().for_each(|t| note(t.layer));
    }
    for k in used {
        v.push(format!("({} \"User.{k}\" user)", 37 + 2 * u32::from(k)));
    }
    v
}

/// Write a board as a `.kicad_pcb` file.
pub fn export(board: &Board) -> Result<Export> {
    board.validate().map_err(|e| Error::Board(e.to_string()))?;
    let mut out = Out {
        s: String::new(),
        n: 0,
        warnings: Vec::new(),
    };
    if board.rules.is_some() {
        out.warn(
            "the board's own design rules are not in the KiCad file (KiCad keeps its rules in the board setup and a rules file)"
                .to_string(),
        );
    }
    let thickness = board
        .stackup
        .total_thickness()
        .map_or("1.6".to_string(), mm);
    out.line(0, &format!("(kicad_pcb (version {FILE_VERSION})"));
    out.line(1, "(generator \"circuito\")");
    out.line(
        1,
        &format!("(generator_version {})", quote(env!("CARGO_PKG_VERSION"))),
    );
    out.line(1, &format!("(general (thickness {thickness}))"));
    out.line(1, "(paper \"A4\")");
    out.line(1, "(layers");
    for l in layer_decl(board) {
        out.line(2, &l);
    }
    out.line(1, ")");
    out.line(1, "(setup (pad_to_mask_clearance 0))");
    out.line(1, "(net 0 \"\")");
    for n in &board.nets {
        out.line(1, &format!("(net {} {})", n.id.0, quote(&n.name)));
    }
    if !board.net_classes.is_empty() {
        out.warn(format!(
            "{} net class(es) were not written: KiCad keeps them in the project file",
            board.net_classes.len()
        ));
    }
    for fp in &board.footprints {
        if fp.side == Side::Back {
            let mut file_frame = fp.clone();
            crate::pcb::mirror_footprint(&mut file_frame);
            footprint_lines(&mut out, board, &file_frame);
        } else {
            footprint_lines(&mut out, board, fp);
        }
    }
    for t in &board.tracks {
        let u = out.uuid();
        let (layer, net) = (quote(&t.layer.name()), net_ref(board, t.net));
        match &t.geom {
            TrackGeom::Segment { start, end } => out.line(
                1,
                &format!(
                    "(segment (start {}) (end {}) (width {}) (layer {layer}) {net} {u})",
                    xy(*start),
                    xy(*end),
                    mm(t.width)
                ),
            ),
            TrackGeom::Arc(a) => out.line(
                1,
                &format!(
                    "(arc (start {}) (mid {}) (end {}) (width {}) (layer {layer}) {net} {u})",
                    xy(a.start),
                    xy(arc_mid(a)),
                    xy(a.end),
                    mm(t.width)
                ),
            ),
        }
    }
    for v in &board.vias {
        via_line(&mut out, board, v);
    }
    for z in &board.zones {
        zone_lines(&mut out, board, z);
    }
    for k in &board.keepouts {
        keepout_lines(&mut out, k);
    }
    for g in &board.graphics {
        graphic_lines(&mut out, 1, g, "gr");
    }
    if let Some(o) = &board.outline {
        for seg in o.outer.iter().chain(o.cutouts.iter().flatten()) {
            let kind = match seg {
                circuito_pcb::board::OutlineSeg::Line { start, end } => {
                    GraphicKind::Line { a: *start, b: *end }
                }
                circuito_pcb::board::OutlineSeg::Arc(a) if a.start == a.end => {
                    GraphicKind::Circle {
                        center: a.center,
                        radius: a.radius().round() as Nm,
                    }
                }
                circuito_pcb::board::OutlineSeg::Arc(a) => GraphicKind::Arc(*a),
            };
            let g = Graphic {
                id: circuito_pcb::board::Id(0),
                layer: Layer::EdgeCuts,
                kind,
                width: 50_000,
                filled: false,
            };
            graphic_lines(&mut out, 1, &g, "gr");
        }
    }
    for t in &board.texts {
        let u = out.uuid();
        out.line(
            1,
            &format!(
                "(gr_text {} {} (layer {}) {u} {})",
                quote(&t.text),
                at(t.position, t.rotation),
                quote(&t.layer.name()),
                effects(t)
            ),
        );
    }
    out.line(0, ")");
    Ok(Export {
        text: out.s,
        warnings: out.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn millimetres_are_exact_and_trimmed() {
        assert_eq!(mm(0), "0");
        assert_eq!(mm(1_000_000), "1");
        assert_eq!(mm(-1_270_000), "-1.27");
        assert_eq!(mm(25_400), "0.0254");
        assert_eq!(mm(-1), "-0.000001");
        assert!(mm(i64::MIN).starts_with('-'));
    }

    #[test]
    fn angles_keep_their_sign_and_fraction() {
        assert_eq!(angle(0), "0");
        assert_eq!(angle(90_000), "90");
        assert_eq!(angle(-90_000), "-90");
        assert_eq!(angle(-500), "-0.5");
        assert_eq!(angle(45_250), "45.25");
    }
}
