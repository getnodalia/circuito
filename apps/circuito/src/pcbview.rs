// SPDX-License-Identifier: MIT OR Apache-2.0
//! A board as the window draws it.
//!
//! [`Scene::build`] turns a [`Board`] into flat drawing primitives in millimetres, Y pointing down
//! like the screen, grouped by layer and each carrying the net it belongs to. The window then only
//! paints them in order and answers pointer questions ([`Scene::net_at`], [`Scene::footprint_at`])
//! from the same data. Everything here runs without a display, and a board that cannot be drawn
//! in some detail (an arc with too many segments, a pour that will not triangulate) still draws:
//! what was approximated is listed in [`Scene::notes`].

use crate::settings::{BoardDefaults, Routing};
use std::collections::{BTreeMap, BTreeSet};

use circuito_pcb::artwork::{collect_artwork, ArtGeom};
use circuito_pcb::board::{Board, NetId, OutlineSeg, TrackGeom, ViaKind};
use circuito_pcb::drc::{Severity, Violation, ViolationCode};
use circuito_pcb::geom::arc::Arc;
use circuito_pcb::geom::point::Point;
use circuito_pcb::geom::region::Region;
use circuito_pcb::geom::shape::{Core, Shape};
use circuito_pcb::layer::{Layer, USER_LAYERS};
use circuito_pcb::transform::{pad_copper_layers, pad_hole, pad_shape, place_region};
use circuito_pcb::units::Nm;

use crate::geometry::Bounds;
use crate::i18n::{tr, trf};
use crate::triangulate::{self, P};

/// A point on the board in millimetres, Y down.
pub type Pt = (f32, f32);

/// Most primitives a scene keeps. A board past this is drawn up to it, and says so.
pub const MAX_PRIMS: usize = 3_000_000;
/// The largest deviation of a curve from its polyline, in nanometres.
const ARC_TOLERANCE: Nm = 5_000;
/// How wide the board edge is drawn, in millimetres.
const EDGE_WIDTH: f32 = 0.15;

fn mm(v: Nm) -> f32 {
    (v as f64 / 1e6) as f32
}

fn pt(p: Point) -> Pt {
    (mm(p.x), -mm(p.y))
}

fn pf(p: Point) -> P {
    (p.x as f64 / 1e6, -(p.y as f64) / 1e6)
}

/// What a primitive is drawn as.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    /// Filled triangles.
    Tris(Vec<[Pt; 3]>),
    /// A line of `width` with round ends.
    Line { a: Pt, b: Pt, width: f32 },
    /// A filled disc of diameter `d`.
    Disc { c: Pt, d: f32 },
}

/// What kind of thing a primitive belongs to (it fixes the order things are painted in).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Pour,
    Track,
    Via,
    Pad,
    Keepout,
    Courtyard,
    Fab,
    Silk,
    Edge,
    Hole,
}

/// One primitive.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub role: Role,
    pub net: Option<NetId>,
    pub prim: Prim,
    /// The box that holds it, for skipping what is off screen.
    pub min: Pt,
    pub max: Pt,
}

/// Where a footprint is, for picking it.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Index into the board's footprints.
    pub index: usize,
    pub min: Pt,
    pub max: Pt,
}

/// A board ready to draw.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The primitives of each layer.
    pub layers: BTreeMap<Layer, Vec<Item>>,
    /// Drill holes, drawn over everything.
    pub holes: Vec<Item>,
    /// The inside of the board, when it has an outline that closes.
    pub body: Vec<[Pt; 3]>,
    /// Where the footprints are.
    pub places: Vec<Place>,
    /// The bodies of the parts on the top side, for the realistic look.
    pub bodies: Vec<crate::boardlook::Body>,
    /// The extent of the board (its edge, or all it holds when it has none).
    pub bounds: Option<Bounds>,
    /// What was approximated or left out, in English.
    pub notes: Vec<String>,
    count: usize,
}

/// Where a layer sits when the board is painted, from the back to the front.
pub fn paint_rank(layer: Layer, copper_layers: u8) -> i32 {
    match layer {
        Layer::User(_) => -1,
        Layer::BFab => 0,
        Layer::FFab => 1,
        Layer::BCourtyard => 2,
        Layer::FCourtyard => 3,
        Layer::BCu => 10,
        Layer::InnerCu(n) => 10 + i32::from(copper_layers) - i32::from(n),
        Layer::FCu => 10 + i32::from(copper_layers),
        Layer::BMask | Layer::FMask | Layer::BPaste | Layer::FPaste | Layer::Drill => 60,
        Layer::BSilk => 70,
        Layer::FSilk => 71,
        Layer::EdgeCuts => 80,
    }
}

/// The layers a board shows, back to front.
pub fn drawn_layers(board: &Board) -> Vec<Layer> {
    let mut v: Vec<Layer> = vec![
        Layer::FFab,
        Layer::BFab,
        Layer::FCourtyard,
        Layer::BCourtyard,
        Layer::FSilk,
        Layer::BSilk,
        Layer::EdgeCuts,
    ];
    v.extend(board.copper_stack());
    // A drawing layer is listed when something is drawn on it.
    let used = |l: Layer| {
        board.graphics.iter().any(|g| g.layer == l)
            || board.texts.iter().any(|t| t.layer == l)
            || board.footprints.iter().any(|f| {
                f.graphics
                    .iter()
                    .any(|g| g.layer.flipped() == l || g.layer == l)
                    || f.texts.iter().any(|t| t.layer == l)
            })
    };
    v.extend((0..USER_LAYERS).map(Layer::User).filter(|l| used(*l)));
    v.sort_by_key(|l| std::cmp::Reverse(paint_rank(*l, board.copper_layers)));
    v
}

/// The name of a layer as the list shows it.
pub fn layer_name(layer: Layer) -> String {
    match layer {
        Layer::FCu => tr("Top copper").to_owned(),
        Layer::BCu => tr("Bottom copper").to_owned(),
        Layer::InnerCu(n) => crate::i18n::trf("Inner copper {}", &[&n.to_string()]),
        Layer::FSilk => tr("Top silkscreen").to_owned(),
        Layer::BSilk => tr("Bottom silkscreen").to_owned(),
        Layer::FFab => tr("Top fabrication").to_owned(),
        Layer::BFab => tr("Bottom fabrication").to_owned(),
        Layer::FCourtyard => tr("Top courtyards").to_owned(),
        Layer::BCourtyard => tr("Bottom courtyards").to_owned(),
        Layer::EdgeCuts => tr("Board edge").to_owned(),
        Layer::FMask => tr("Top solder mask").to_owned(),
        Layer::BMask => tr("Bottom solder mask").to_owned(),
        Layer::FPaste => tr("Top paste").to_owned(),
        Layer::BPaste => tr("Bottom paste").to_owned(),
        Layer::Drill => tr("Drill drawing").to_owned(),
        Layer::User(0) => tr("Drawings").to_owned(),
        Layer::User(1) => tr("Comments").to_owned(),
        Layer::User(2) => tr("Engineering notes 1").to_owned(),
        Layer::User(3) => tr("Engineering notes 2").to_owned(),
        Layer::User(4) => tr("Margin").to_owned(),
        Layer::User(5) => tr("Top adhesive").to_owned(),
        Layer::User(6) => tr("Bottom adhesive").to_owned(),
        Layer::User(n) => crate::i18n::trf("User layer {}", &[&n.saturating_sub(6).to_string()]),
    }
}

/// The layers a person sees by default: everything but fabrication and courtyards.
pub fn default_hidden() -> BTreeSet<Layer> {
    [
        Layer::FFab,
        Layer::BFab,
        Layer::FCourtyard,
        Layer::BCourtyard,
    ]
    .into_iter()
    .chain((0..USER_LAYERS).map(Layer::User))
    .collect()
}

struct Builder<'a> {
    board: &'a Board,
    scene: Scene,
    min: Pt,
    max: Pt,
    any: bool,
}

impl Builder<'_> {
    fn grow(&mut self, p: Pt, r: f32) {
        self.any = true;
        self.min = (self.min.0.min(p.0 - r), self.min.1.min(p.1 - r));
        self.max = (self.max.0.max(p.0 + r), self.max.1.max(p.1 + r));
    }

    fn note(&mut self, text: &str) {
        if !self.scene.notes.iter().any(|n| n == text) {
            self.scene.notes.push(text.to_owned());
        }
    }

    fn push(&mut self, layer: Option<Layer>, role: Role, net: Option<NetId>, prim: Prim) {
        if self.scene.count >= MAX_PRIMS {
            self.note("The board has more to draw than Circuito keeps; the rest is left out.");
            return;
        }
        let mut lo = (f32::MAX, f32::MAX);
        let mut hi = (f32::MIN, f32::MIN);
        let mut cover = |p: Pt, r: f32| {
            lo = (lo.0.min(p.0 - r), lo.1.min(p.1 - r));
            hi = (hi.0.max(p.0 + r), hi.1.max(p.1 + r));
        };
        match &prim {
            Prim::Tris(t) => {
                for tri in t {
                    for p in tri {
                        cover(*p, 0.0);
                    }
                }
            }
            Prim::Line { a, b, width } => {
                cover(*a, width / 2.0);
                cover(*b, width / 2.0);
            }
            Prim::Disc { c, d } => cover(*c, d / 2.0),
        }
        self.grow(lo, 0.0);
        self.grow(hi, 0.0);
        self.scene.count += 1;
        let item = Item {
            role,
            net,
            prim,
            min: lo,
            max: hi,
        };
        match layer {
            Some(l) => self.scene.layers.entry(l).or_default().push(item),
            None => self.scene.holes.push(item),
        }
    }

    fn polyline(
        &mut self,
        layer: Option<Layer>,
        role: Role,
        net: Option<NetId>,
        pts: &[Point],
        width: f32,
    ) {
        for w in pts.windows(2) {
            if let [a, b] = w {
                self.push(
                    layer,
                    role,
                    net,
                    Prim::Line {
                        a: pt(*a),
                        b: pt(*b),
                        width,
                    },
                );
            }
        }
    }

    fn arc_points(&mut self, arc: &Arc) -> Vec<Point> {
        match arc.approximate(ARC_TOLERANCE) {
            Ok(p) => p,
            Err(_) => {
                self.note("An arc has too many segments to draw smoothly and is drawn straight.");
                vec![arc.start, arc.end]
            }
        }
    }

    fn ring_lines(
        &mut self,
        layer: Option<Layer>,
        role: Role,
        net: Option<NetId>,
        ring: &[Point],
        width: f32,
    ) {
        for (i, a) in ring.iter().enumerate() {
            if let Some(b) = ring.get((i + 1) % ring.len()) {
                self.polyline(layer, role, net, &[*a, *b], width);
            }
        }
    }

    /// A filled polygon with holes; when it will not triangulate its outline is drawn instead.
    fn region(&mut self, layer: Option<Layer>, role: Role, net: Option<NetId>, r: &Region) {
        let outer: Vec<P> = r.outer.iter().map(|p| pf(*p)).collect();
        let holes: Vec<Vec<P>> = r
            .holes
            .iter()
            .map(|h| h.iter().map(|p| pf(*p)).collect())
            .collect();
        match triangulate::triangulate(&outer, &holes) {
            Some(tris) if !tris.is_empty() => {
                let tris = tris
                    .into_iter()
                    .map(|t| t.map(|p| (p.0 as f32, p.1 as f32)))
                    .collect();
                self.push(layer, role, net, Prim::Tris(tris));
            }
            _ => {
                self.note("A filled area is too complex to fill and is drawn as its outline.");
                self.ring_lines(layer, role, net, &r.outer, 0.1);
                for h in &r.holes {
                    self.ring_lines(layer, role, net, h, 0.1);
                }
            }
        }
    }

    /// A clearance shape (a core grown by a disc), as the primitives that cover it.
    fn shape(&mut self, layer: Option<Layer>, role: Role, net: Option<NetId>, s: &Shape) {
        let d = mm(s.diam);
        match &s.core {
            Core::Point(c) => self.push(layer, role, net, Prim::Disc { c: pt(*c), d }),
            Core::Segment(a, b) => self.push(
                layer,
                role,
                net,
                Prim::Line {
                    a: pt(*a),
                    b: pt(*b),
                    width: d,
                },
            ),
            Core::Region(r) => {
                self.region(layer, role, net, r);
                if s.diam > 0 {
                    // A rounded pad is its core grown by half a pen: stroke the edge with round
                    // ends.
                    let rings = std::iter::once(&r.outer).chain(r.holes.iter());
                    for ring in rings {
                        self.ring_lines(layer, role, net, ring, d);
                    }
                }
            }
        }
    }
}

impl Scene {
    /// Everything a board draws. Never fails: what cannot be drawn is noted and left out.
    pub fn build(board: &Board) -> Scene {
        let mut b = Builder {
            board,
            scene: Scene::default(),
            min: (f32::MAX, f32::MAX),
            max: (f32::MIN, f32::MIN),
            any: false,
        };
        b.outline();
        let edge = b.any.then_some((b.min, b.max));
        b.zones();
        b.tracks();
        b.footprints();
        b.vias();
        b.art();
        let mut scene = b.scene;
        scene.bodies = crate::boardlook::bodies(board);
        for items in scene.layers.values_mut() {
            items.sort_by_key(|i| i.role);
        }
        let (min, max) = edge.unwrap_or((b.min, b.max));
        scene.bounds = (b.any && min.0 <= max.0 && min.1 <= max.1).then_some(Bounds {
            min: (min.0, min.1),
            max: (max.0, max.1),
        });
        scene
    }

    /// The net of the copper under `p` on the visible layers, the topmost first. `slack` is how
    /// far off, in millimetres, still counts as on it.
    pub fn net_at(
        &self,
        p: Pt,
        hidden: &BTreeSet<Layer>,
        copper_layers: u8,
        slack: f32,
    ) -> Option<NetId> {
        let mut layers: Vec<Layer> = self
            .layers
            .keys()
            .copied()
            .filter(|l| l.is_copper() && !hidden.contains(l))
            .collect();
        layers.sort_by_key(|l| std::cmp::Reverse(paint_rank(*l, copper_layers)));
        for layer in layers {
            let Some(items) = self.layers.get(&layer) else {
                continue;
            };
            for item in items.iter().rev() {
                let Some(net) = item.net else {
                    continue;
                };
                if covers(&item.prim, p, slack) {
                    return Some(net);
                }
            }
        }
        None
    }

    /// The footprint whose box holds `p` (the smallest, when boxes overlap).
    pub fn footprint_at(&self, p: Pt) -> Option<usize> {
        self.places
            .iter()
            .filter(|f| p.0 >= f.min.0 && p.0 <= f.max.0 && p.1 >= f.min.1 && p.1 <= f.max.1)
            .min_by(|a, b| {
                let area = |f: &Place| (f.max.0 - f.min.0) * (f.max.1 - f.min.1);
                area(a).total_cmp(&area(b))
            })
            .map(|f| f.index)
    }

    /// The box of a footprint.
    pub fn place_of(&self, footprint: usize) -> Option<&Place> {
        self.places.iter().find(|f| f.index == footprint)
    }
}

fn covers(prim: &Prim, p: Pt, slack: f32) -> bool {
    match prim {
        Prim::Disc { c, d } => dist(*c, p) <= d / 2.0 + slack,
        Prim::Line { a, b, width } => seg_dist(*a, *b, p) <= width / 2.0 + slack,
        Prim::Tris(t) => t.iter().any(|tri| in_tri(tri, p)),
    }
}

fn dist(a: Pt, b: Pt) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn seg_dist(a: Pt, b: Pt, p: Pt) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= f32::EPSILON {
        return dist(a, p);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    dist((a.0 + t * dx, a.1 + t * dy), p)
}

fn in_tri(t: &[Pt; 3], p: Pt) -> bool {
    let side = |a: Pt, b: Pt| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let (d1, d2, d3) = (side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0]));
    !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
}

impl Builder<'_> {
    fn outline(&mut self) {
        let Some(outline) = &self.board.outline else {
            return;
        };
        let rings = std::iter::once(&outline.outer).chain(outline.cutouts.iter());
        let mut lines: Vec<Vec<Point>> = Vec::new();
        for ring in rings {
            for seg in ring {
                match seg {
                    OutlineSeg::Line { start, end } => lines.push(vec![*start, *end]),
                    OutlineSeg::Arc(a) => {
                        let pts = self.arc_points(a);
                        lines.push(pts);
                    }
                }
            }
        }
        for pts in lines {
            self.polyline(Some(Layer::EdgeCuts), Role::Edge, None, &pts, EDGE_WIDTH);
        }
        if let Ok(region) = outline.to_region(ARC_TOLERANCE) {
            let outer: Vec<P> = region.outer.iter().map(|p| pf(*p)).collect();
            let holes: Vec<Vec<P>> = region
                .holes
                .iter()
                .map(|h| h.iter().map(|p| pf(*p)).collect())
                .collect();
            if let Some(tris) = triangulate::triangulate(&outer, &holes) {
                self.scene.body = tris
                    .into_iter()
                    .map(|t| t.map(|p| (p.0 as f32, p.1 as f32)))
                    .collect();
            }
        }
    }

    fn zones(&mut self) {
        for zone in &self.board.zones {
            if zone.filled.is_empty() {
                self.ring_lines(
                    Some(zone.layer),
                    Role::Pour,
                    zone.net,
                    &zone.outline.outer,
                    0.1,
                );
                continue;
            }
            for r in &zone.filled {
                self.region(Some(zone.layer), Role::Pour, zone.net, r);
            }
        }
        for k in &self.board.keepouts {
            for layer in &k.layers {
                self.ring_lines(Some(*layer), Role::Keepout, None, &k.outline.outer, 0.1);
            }
        }
    }

    fn tracks(&mut self) {
        for t in &self.board.tracks {
            let w = mm(t.width);
            match &t.geom {
                TrackGeom::Segment { start, end } => {
                    self.polyline(Some(t.layer), Role::Track, t.net, &[*start, *end], w);
                }
                TrackGeom::Arc(a) => {
                    let pts = self.arc_points(a);
                    self.polyline(Some(t.layer), Role::Track, t.net, &pts, w);
                }
            }
        }
    }

    fn vias(&mut self) {
        let stack = self.board.copper_stack();
        let n = self.board.copper_layers;
        for v in &self.board.vias {
            let span = match v.kind {
                ViaKind::Through => stack.clone(),
                _ => {
                    let (a, b) = (v.from.copper_index(n), v.to.copper_index(n));
                    match (a, b) {
                        (Some(a), Some(b)) => {
                            let (lo, hi) = (a.min(b), a.max(b));
                            stack
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i >= lo && *i <= hi)
                                .map(|(_, l)| *l)
                                .collect()
                        }
                        _ => stack.clone(),
                    }
                }
            };
            for layer in span {
                self.push(
                    Some(layer),
                    Role::Via,
                    v.net,
                    Prim::Disc {
                        c: pt(v.position),
                        d: mm(v.diameter),
                    },
                );
            }
            self.push(
                None,
                Role::Hole,
                None,
                Prim::Disc {
                    c: pt(v.position),
                    d: mm(v.drill),
                },
            );
        }
    }

    fn footprints(&mut self) {
        let n = self.board.copper_layers;
        for (index, fp) in self.board.footprints.iter().enumerate() {
            let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
            let mut hit = |p: Pt, r: f32| {
                lo = (lo.0.min(p.0 - r), lo.1.min(p.1 - r));
                hi = (hi.0.max(p.0 + r), hi.1.max(p.1 + r));
            };
            for pad in &fp.pads {
                let shape = match pad_shape(fp, pad, 0) {
                    Ok(Some(s)) => s,
                    _ => {
                        self.note("A pad could not be placed and is left out.");
                        continue;
                    }
                };
                match &shape.core {
                    Core::Point(c) => hit(pt(*c), mm(shape.diam) / 2.0),
                    Core::Segment(a, b) => {
                        hit(pt(*a), mm(shape.diam) / 2.0);
                        hit(pt(*b), mm(shape.diam) / 2.0);
                    }
                    Core::Region(r) => {
                        for p in &r.outer {
                            hit(pt(*p), mm(shape.diam) / 2.0);
                        }
                    }
                }
                for layer in pad_copper_layers(fp, pad, n) {
                    self.shape(Some(layer), Role::Pad, pad.net, &shape);
                }
                if let Ok(Some(hole)) = pad_hole(fp, pad) {
                    self.shape(None, Role::Hole, None, &hole);
                }
            }
            if let Some(cy) = &fp.courtyard {
                if let Ok(placed) = place_region(fp, cy) {
                    for p in &placed.outer {
                        hit(pt(*p), 0.0);
                    }
                    self.ring_lines(
                        Some(fp.side.courtyard()),
                        Role::Courtyard,
                        None,
                        &placed.outer,
                        0.05,
                    );
                }
            }
            if lo.0 <= hi.0 && lo.1 <= hi.1 {
                self.scene.places.push(Place {
                    index,
                    min: lo,
                    max: hi,
                });
            }
        }
    }

    /// Graphics and text on the board and in the footprints.
    fn art(&mut self) {
        let art = match collect_artwork(self.board) {
            Ok(a) => a,
            Err(_) => {
                self.note("The drawings and text of the board could not be placed.");
                return;
            }
        };
        if art.unsupported_chars > 0 {
            self.note("Some characters are not in the drawing font and are drawn as boxes.");
        }
        for prim in art.prims {
            let layer = prim.layer;
            let role = match layer {
                Layer::FSilk | Layer::BSilk => Role::Silk,
                Layer::FFab | Layer::BFab => Role::Fab,
                Layer::FCourtyard | Layer::BCourtyard => Role::Courtyard,
                Layer::EdgeCuts => Role::Edge,
                _ => Role::Silk,
            };
            let w = mm(prim.width).max(0.02);
            match &prim.geom {
                ArtGeom::Line { a, b } => self.polyline(Some(layer), role, None, &[*a, *b], w),
                ArtGeom::Arc(a) => {
                    let pts = self.arc_points(a);
                    self.polyline(Some(layer), role, None, &pts, w);
                }
                ArtGeom::Circle { center, radius } => {
                    let arc = Arc {
                        start: Point::new(center.x.saturating_add(*radius), center.y),
                        end: Point::new(center.x.saturating_add(*radius), center.y),
                        center: *center,
                        ccw: true,
                    };
                    let pts = self.arc_points(&arc);
                    self.polyline(Some(layer), role, None, &pts, w);
                }
                ArtGeom::Disc { center, diameter } => self.push(
                    Some(layer),
                    role,
                    None,
                    Prim::Disc {
                        c: pt(*center),
                        d: mm(*diameter),
                    },
                ),
                ArtGeom::Polygon(r) => {
                    self.region(Some(layer), role, None, r);
                    if prim.width > 0 {
                        self.ring_lines(Some(layer), role, None, &r.outer, w);
                    }
                }
                ArtGeom::PolyOutline(r) => {
                    self.ring_lines(Some(layer), role, None, &r.outer, w);
                    for h in &r.holes {
                        self.ring_lines(Some(layer), role, None, h, w);
                    }
                }
            }
        }
    }
}

// --- What the person has chosen to look at --------------------------------------------------------

/// Which list the left panel shows for a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Layers,
    Nets,
    Parts,
}

/// What the pointer does on a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BoardTool {
    /// Pick, and drag footprints.
    #[default]
    Select,
    /// Lay tracks from a pad, a via or a track.
    Route,
    /// Put new footprints from the library on the board.
    Place,
}

/// A track being laid: where it started, where it is now and how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub net: Option<NetId>,
    pub layer: Layer,
    pub width: i64,
    /// The end of what is laid so far: the next leg starts here.
    pub tail: circuito_pcb::geom::Point,
    /// Which of the two elbows joins the legs (turned with the space bar).
    pub flip: bool,
}

/// What a walkaround search is asked: the revision of the board it is for and the track to lay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkKey {
    pub rev: u64,
    pub net: Option<NetId>,
    pub layer: Layer,
    pub width: i64,
    /// Any angle, not only 0, 45 and 90 degrees.
    pub any_angle: bool,
    /// Move tracks of other nets aside when there is no way round them.
    pub shove: bool,
    pub from: circuito_pcb::geom::Point,
    pub to: circuito_pcb::geom::Point,
}

/// A footprint being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drag {
    pub id: circuito_pcb::board::Id,
    /// The pointer's offset from the footprint's origin when it was picked up, in nm.
    pub grab: circuito_pcb::geom::Point,
}

/// What the person is looking at on a board, and what they are in the middle of doing to it.
#[derive(Clone, Debug)]
pub struct State {
    pub tool: BoardTool,
    /// The grid positions snap to, in nm.
    pub grid: i64,
    /// The copper layer tracks are laid on.
    pub layer: Layer,
    pub route: Option<Route>,
    /// Lay tracks round the copper in the way instead of with a fixed elbow.
    pub walk: bool,
    /// Walkaround at any angle instead of 0, 45 and 90 degrees.
    pub walk_any: bool,
    /// When the walkaround finds no way, move the straight tracks of other nets aside.
    pub shove: bool,
    /// The search the pointer asks for now (made on a thread, see `Open::walk_wanted`).
    pub walk_want: Option<WalkKey>,
    /// The last search that finished, and what it found.
    pub walk_found: Option<(WalkKey, Result<circuito_pcb::shove::Shove, String>)>,
    /// A search is running.
    pub walk_busy: bool,
    /// The library package the place tool puts down.
    pub package: String,
    pub drag: Option<Drag>,
    /// A track or via that is picked (a footprint is `footprint`).
    pub picked: Option<circuito_pcb::edit::Target>,
    pub panel: Panel,
    /// Layers that are not drawn.
    pub hidden: BTreeSet<Layer>,
    /// The net lit up, with everything else dimmed.
    pub net: Option<NetId>,
    /// The footprint picked (an index into the board's footprints).
    pub footprint: Option<usize>,
    /// The finding picked (an index into the design rules report).
    pub finding: Option<usize>,
    /// What is typed in the list's filter.
    pub filter: String,
    /// Drawn like a real board, or one colour per layer.
    pub look: crate::boardlook::Look,
    /// The colour of the solder mask in the realistic look.
    pub mask: crate::boardlook::Mask,
}

impl Default for State {
    fn default() -> Self {
        State {
            tool: BoardTool::Select,
            grid: 100_000,
            layer: Layer::FCu,
            route: None,
            walk: false,
            walk_any: false,
            shove: false,
            walk_want: None,
            walk_found: None,
            walk_busy: false,
            package: "R_0603".to_owned(),
            drag: None,
            picked: None,
            panel: Panel::Layers,
            hidden: default_hidden(),
            net: None,
            footprint: None,
            finding: None,
            filter: String::new(),
            look: crate::boardlook::Look::default(),
            mask: crate::boardlook::Mask::default(),
        }
    }
}

impl State {
    /// Take the person's defaults for boards: all of them, or only what differs from `before`, so
    /// changing one preference leaves the rest of an open board as it was set.
    pub fn adopt(&mut self, before: Option<BoardDefaults>, now: BoardDefaults) {
        let moved = |same: fn(&BoardDefaults, &BoardDefaults) -> bool| {
            before.is_none_or(|b| !same(&b, &now))
        };
        if moved(|a, b| a.look == b.look) {
            self.look = now.look;
        }
        if moved(|a, b| a.mask == b.mask) {
            self.mask = now.mask;
        }
        if moved(|a, b| a.grid == b.grid) {
            self.grid = now.grid;
        }
        // A track being laid keeps the way it was started.
        if self.route.is_none() && moved(|a, b| a.routing == b.routing) {
            self.walk = now.routing != Routing::Elbow;
            self.walk_any = now.routing == Routing::AnyAngle;
            self.shove = now.routing == Routing::Shove;
        }
    }

    pub fn toggle_layer(&mut self, layer: Layer) {
        if !self.hidden.remove(&layer) {
            self.hidden.insert(layer);
        }
    }

    /// Light up `net`, or turn the light off when it is the one already lit.
    pub fn toggle_net(&mut self, net: NetId) {
        self.net = if self.net == Some(net) {
            None
        } else {
            Some(net)
        };
    }

    /// Show only `layer` among the copper layers (and every other layer as it was).
    pub fn solo_copper(&mut self, layer: Layer, board: &Board) {
        for l in board.copper_stack() {
            if l == layer {
                self.hidden.remove(&l);
            } else {
                self.hidden.insert(l);
            }
        }
    }

    pub fn show_all(&mut self) {
        self.hidden.clear();
    }
}

// --- Design rules ---------------------------------------------------------------------------------

/// The title of a design rule in the interface's language.
pub fn rule_title(code: ViolationCode) -> &'static str {
    use ViolationCode::*;
    match code {
        TrackWidth => tr("Track too narrow"),
        ClearanceTrackTrack => tr("Tracks too close"),
        ClearanceTrackPad => tr("Track too close to a pad"),
        ClearanceTrackVia => tr("Track too close to a via"),
        ClearancePadPad => tr("Pads too close"),
        ClearancePadVia => tr("Pad too close to a via"),
        ClearanceViaVia => tr("Vias too close"),
        ClearanceZoneCopper => tr("Copper too close to a pour"),
        ShortCircuit => tr("Short circuit"),
        Unconnected => tr("Unconnected"),
        TrackDangling => tr("Dangling track"),
        TrackAcuteAngle => tr("Acute angle"),
        ViaDiameter => tr("Via too small"),
        ViaAnnularRing => tr("Via ring too thin"),
        PadAnnularRing => tr("Pad ring too thin"),
        DrillMin => tr("Drill too small"),
        HoleToHole => tr("Holes too close"),
        SilkOverPad => tr("Silkscreen over a pad"),
        SilkWidth => tr("Silkscreen too thin"),
        MaskBridge => tr("Mask bridge too thin"),
        MaskSliver => tr("Mask sliver"),
        CourtyardOverlap => tr("Courtyards overlap"),
        EdgeClearance => tr("Copper too close to the edge"),
        EdgeOutside => tr("Outside the board"),
        OutlineMissing => tr("No board outline"),
        KeepoutTrack => tr("Track in a keep-out"),
        KeepoutVia => tr("Via in a keep-out"),
        KeepoutPad => tr("Pad in a keep-out"),
        KeepoutZone => tr("Pour in a keep-out"),
        ZoneUnfilled => tr("Pour not filled"),
        ProfileLayers => tr("Too many layers for the process"),
        ProfileViaType => tr("Via type the process cannot make"),
    }
}

/// What a suggested fix does, in the interface's language.
pub fn fix_label(fix: &circuito_pcb::drc::fix::Fix) -> String {
    use circuito_pcb::drc::fix::Fix;
    let mm = |nm: i64| crate::region::shown(&format!("{:.3}", nm as f64 / 1e6));
    match fix {
        Fix::WidenTrack { to, .. } => trf("Widen the track to {} mm", &[&mm(*to)]),
        Fix::GrowVia { to, .. } => trf("Enlarge the via to {} mm", &[&mm(*to)]),
        Fix::DeleteTrack { .. } => tr("Delete the track").to_owned(),
        Fix::Reroute { .. } => tr("Lay the track again round what is in the way").to_owned(),
        Fix::RelaxRule { to, .. } => trf("Lower the rule to {} mm", &[&mm(*to)]),
    }
}

/// The word for a severity.
pub fn severity_word(s: Severity) -> &'static str {
    match s {
        Severity::Error => tr("Error"),
        Severity::Warning => tr("Warning"),
    }
}

/// Where a finding is on the board, in millimetres (Y down), when it says.
pub fn finding_at(v: &Violation) -> Option<Pt> {
    let n = v.locations.len();
    if n == 0 {
        return None;
    }
    let (sx, sy) = v.locations.iter().fold((0.0f64, 0.0f64), |(x, y), p| {
        (x + p.x as f64, y + p.y as f64)
    });
    Some((
        (sx / n as f64 / 1e6) as f32,
        (-(sy / n as f64) / 1e6) as f32,
    ))
}

/// The findings of the design rules check, ready to list.
pub fn counts(report: &circuito_pcb::drc::DrcReport) -> (usize, usize) {
    (report.errors(), report.warnings())
}

#[cfg(test)]
mod default_tests {
    use super::*;
    use crate::boardlook::Mask;

    #[test]
    fn a_changed_default_leaves_the_rest_of_an_open_board_alone() {
        let mut s = State::default();
        let first = BoardDefaults {
            routing: Routing::Shove,
            ..BoardDefaults::default()
        };
        s.adopt(None, first);
        assert!(s.walk && s.shove && !s.walk_any);
        // The person picks another colour for this board; then only the grid preference moves.
        s.mask = Mask::Red;
        let second = BoardDefaults {
            grid: 500_000,
            ..first
        };
        s.adopt(Some(first), second);
        assert_eq!((s.mask, s.grid), (Mask::Red, 500_000));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use circuito_pcb::board::Board;

    fn sample() -> Board {
        let text = include_str!("../../../examples/sample-board.circuito-pcb");
        Board::from_json(text).expect("the sample board reads")
    }

    #[test]
    fn the_sample_board_has_copper_silk_and_an_edge() {
        let scene = Scene::build(&sample());
        assert!(scene.layers.get(&Layer::FCu).is_some_and(|v| !v.is_empty()));
        assert!(scene
            .layers
            .get(&Layer::EdgeCuts)
            .is_some_and(|v| v.len() >= 4));
        let b = scene.bounds.expect("it has a board edge");
        // The sample is 30 by 20 mm; the edge is the extent (with the width of the pen).
        assert!((b.width() - 30.15).abs() < 0.2, "width {}", b.width());
        assert!((b.height() - 20.15).abs() < 0.2, "height {}", b.height());
        assert!(!scene.places.is_empty());
    }

    #[test]
    fn a_point_on_a_track_finds_its_net_and_empty_board_finds_none() {
        let board = sample();
        let scene = Scene::build(&board);
        let track = board.tracks.first().expect("the sample has a track");
        let TrackGeom::Segment { start, end } = &track.geom else {
            return;
        };
        let mid = ((start.x / 2 + end.x / 2), (start.y / 2 + end.y / 2));
        let p = (mm(mid.0), -mm(mid.1));
        let hidden = BTreeSet::new();
        assert_eq!(
            scene.net_at(p, &hidden, board.copper_layers, 0.0),
            track.net
        );
        assert_eq!(
            scene.net_at((500.0, 500.0), &hidden, board.copper_layers, 0.0),
            None
        );
        // A hidden layer is not picked.
        let all: BTreeSet<Layer> = board.copper_stack().into_iter().collect();
        assert_eq!(scene.net_at(p, &all, board.copper_layers, 0.0), None);
    }

    #[test]
    fn paint_order_runs_from_the_back_to_the_front() {
        let n = 4;
        assert!(paint_rank(Layer::BCu, n) < paint_rank(Layer::InnerCu(2), n));
        assert!(paint_rank(Layer::InnerCu(2), n) < paint_rank(Layer::InnerCu(1), n));
        assert!(paint_rank(Layer::InnerCu(1), n) < paint_rank(Layer::FCu, n));
        assert!(paint_rank(Layer::FCu, n) < paint_rank(Layer::FSilk, n));
        assert!(paint_rank(Layer::FSilk, n) < paint_rank(Layer::EdgeCuts, n));
    }

    #[test]
    fn a_via_is_copper_on_every_layer_it_crosses_and_has_a_hole() {
        let mut b = Board::new("v", 4).expect("a board");
        let id = b.next_id();
        b.vias.push(circuito_pcb::board::Via {
            id,
            net: None,
            position: Point::new(1_000_000, 2_000_000),
            diameter: 600_000,
            drill: 300_000,
            kind: ViaKind::Through,
            from: Layer::FCu,
            to: Layer::BCu,
            tented: true,
        });
        let s = Scene::build(&b);
        for l in b.copper_stack() {
            assert_eq!(s.layers.get(&l).map_or(0, Vec::len), 1, "{l:?}");
        }
        assert_eq!(s.holes.len(), 1);
        // Y points down on the screen.
        match s.holes.first().map(|h| &h.prim) {
            Some(Prim::Disc { c, d }) => {
                assert_eq!(*c, (1.0, -2.0));
                assert!((d - 0.3).abs() < 1e-6);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn toggling_a_layer_and_a_net_goes_back_and_forth() {
        let mut s = State::default();
        assert!(s.hidden.contains(&Layer::FFab));
        s.toggle_layer(Layer::FFab);
        assert!(!s.hidden.contains(&Layer::FFab));
        s.toggle_layer(Layer::FFab);
        assert!(s.hidden.contains(&Layer::FFab));
        s.toggle_net(NetId(3));
        assert_eq!(s.net, Some(NetId(3)));
        s.toggle_net(NetId(3));
        assert_eq!(s.net, None);
    }

    #[test]
    fn solo_keeps_one_copper_layer() {
        let b = Board::new("v", 4).expect("a board");
        let mut s = State::default();
        s.solo_copper(Layer::InnerCu(1), &b);
        assert!(!s.hidden.contains(&Layer::InnerCu(1)));
        assert!(s.hidden.contains(&Layer::FCu));
        assert!(s.hidden.contains(&Layer::BCu));
        s.show_all();
        assert!(s.hidden.is_empty());
    }

    #[test]
    fn a_finding_points_at_the_middle_of_its_marks_with_y_down() {
        let v = Violation {
            code: ViolationCode::ShortCircuit,
            severity: Severity::Error,
            layer: None,
            locations: vec![Point::new(0, 0), Point::new(2_000_000, 4_000_000)],
            objects: vec![],
            net: None,
            measured: None,
            required: None,
            message: String::new(),
        };
        assert_eq!(finding_at(&v), Some((1.0, -2.0)));
        let none = Violation {
            locations: vec![],
            ..v
        };
        assert_eq!(finding_at(&none), None);
    }
}
