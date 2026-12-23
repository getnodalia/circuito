// SPDX-License-Identifier: MIT OR Apache-2.0
//! Walkaround: the shortest track that keeps its clearance from other nets' copper.
//!
//! The copper the track must stay away from (other nets' tracks, pads and vias, plated and
//! non-plated holes, keepouts and the board edge) is grown by the clearance and half the track
//! width with the polygon engine, and taken from the board. What is left is the space the track's
//! centre line may use, a polygon with holes. The shortest path through it is a polyline whose
//! corners are corners of the holes, found by A* over the visibility graph.
//!
//! Every offset is circumscribed (it never under-keeps a clearance) and carries 2 nm of margin, so
//! a path from here passes the rules check; the tests check that with the rules check itself.
//!
//! Limits: the path is the shortest one at any angle, not one at 0, 45 or 90 degrees; pours of
//! other nets are not avoided (a pour is filled around the track afterwards); a track never moves
//! what is already on the board, which is what push-and-shove would add; the search gives up on
//! boards with more than 2 500 corners to go round.

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashSet};

use crate::board::{Board, NetId, PadKind};
use crate::drc::items::{build_items, CopperKind};
use crate::drc::Rules;
use crate::error::{PcbError, Result};
use crate::geom::boolean::{combine, combine_rings, oriented_rings, Op};
use crate::geom::offset::{region_rings, shape_rings, stadium_ring};
use crate::geom::point::{cross, dot, on_segment, segments_cross_properly, Point, Rect};
use crate::geom::region::{Loc, Region};
use crate::layer::Layer;
use crate::route::{connector_points, ConnectorShape};
use crate::transform::pad_hole;
use crate::units::{check_coord, check_positive, Nm};

/// Margin added to every clearance so that rounding to whole nanometres never costs clearance.
const MARGIN: Nm = 2;
/// The most corners the search will go round.
const MAX_CORNERS: usize = 2_500;
/// How many corners ahead a 45 degree connector is tried from a corner.
const OCTI_WINDOW: usize = 64;
/// The most edge-to-edge visibility tests one search may make.
const MAX_CHECKS: usize = 4_000_000;

/// The track to lay.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WalkRequest {
    /// The net of the track; copper of this net is not an obstacle.
    pub net: Option<NetId>,
    pub layer: Layer,
    pub width: Nm,
    pub from: Point,
    pub to: Point,
}

/// The angles the legs of a track may have.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Angles {
    /// Any angle: the shortest path.
    #[default]
    Any,
    /// Only 0, 45 and 90 degrees (and their multiples). Each leg of the shortest path is replaced
    /// by a connector of one straight and one diagonal piece that stays in the free space, with
    /// the farthest corner that can be reached that way taken first. It is not the shortest
    /// 45 degree path, and a leg no connector fits (a gap too tight for the elbow) stays at its
    /// angle: [`is_octilinear`] tells.
    Octilinear,
}

/// Options of a search.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WalkOptions {
    /// Largest distance (nm) an offset polygon may be from the true circular offset.
    pub tolerance: Nm,
    pub angles: Angles,
}

impl Default for WalkOptions {
    fn default() -> Self {
        WalkOptions {
            tolerance: 10_000,
            angles: Angles::Any,
        }
    }
}

/// Whether every leg of `path` is along a row, a column or a 45 degree diagonal.
pub fn is_octilinear(path: &[Point]) -> bool {
    path.windows(2).all(|w| match (w.first(), w.get(1)) {
        (Some(a), Some(b)) => {
            let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
            dx == 0 || dy == 0 || dx == dy
        }
        _ => true,
    })
}

/// The corner points of the shortest clearance-keeping track from `req.from` to `req.to`,
/// both included. A single segment when nothing is in the way.
///
/// # Errors
/// The request is not valid, an end is closer to other copper or to the board edge than the track
/// may be, no way exists, or the board has too many corners to search.
pub fn walkaround(
    board: &Board,
    rules: &Rules,
    req: &WalkRequest,
    opts: &WalkOptions,
) -> Result<Vec<Point>> {
    board.validate()?;
    rules.validate()?;
    for p in [req.from, req.to] {
        check_coord(p.x, "track end")?;
        check_coord(p.y, "track end")?;
    }
    check_positive(req.width, "track width")?;
    if req.from == req.to {
        return Err(PcbError::Invalid("a track needs two different ends".into()));
    }
    let Some(layer_index) = req.layer.copper_index(board.copper_layers) else {
        return Err(PcbError::Invalid(format!(
            "{} is not a copper layer of this board",
            req.layer
        )));
    };
    let free = free_space(board, rules, req, layer_index, opts)?;
    find(&free, req.from, req.to, opts)
}

/// The free space of one net on one layer, to look for several ways in it.
pub(crate) struct Space {
    free: Vec<Region>,
    opts: WalkOptions,
}

impl Space {
    /// As [`walkaround`] sees it for `req`. Without a board outline, only near the ends of `req`.
    pub(crate) fn new(
        board: &Board,
        rules: &Rules,
        req: &WalkRequest,
        opts: WalkOptions,
    ) -> Result<Space> {
        Ok(Space {
            free: free_regions(board, rules, req, &opts)?,
            opts,
        })
    }

    pub(crate) fn walk(&self, from: Point, to: Point) -> Result<Vec<Point>> {
        let holds = |r: &Region, p| r.locate(p) != Loc::Outside;
        // Said at once: a search has to try every corner to find that there is no way.
        if !self.free.iter().any(|r| holds(r, from) && holds(r, to)) {
            return Err(PcbError::Invalid(
                "no track fits between the other copper from the start to the end".into(),
            ));
        }
        find(&self.free, from, to, &self.opts)
    }

    pub(crate) fn holds(&self, p: Point) -> bool {
        self.free.iter().any(|r| r.locate(p) == Loc::Inside)
    }
}

fn find(free: &[Region], from: Point, to: Point, opts: &WalkOptions) -> Result<Vec<Point>> {
    if from == to {
        return Err(PcbError::Invalid("a track needs two different ends".into()));
    }
    let mut finder = Finder::new(free)?;
    for (p, what) in [(from, "start"), (to, "end")] {
        if !finder.inside(p) {
            return Err(PcbError::Invalid(format!(
                "the {what} of the track is closer than the clearance to other copper or to the board edge"
            )));
        }
    }
    let path = straighten(finder.shortest(from, to)?);
    Ok(match opts.angles {
        Angles::Any => path,
        Angles::Octilinear => straighten(finder.octilinear(&path)),
    })
}

/// The regions the centre line of the track may use.
fn free_space(
    board: &Board,
    rules: &Rules,
    req: &WalkRequest,
    layer_index: usize,
    opts: &WalkOptions,
) -> Result<Vec<Region>> {
    let bit = 1u32 << layer_index;
    let tol = opts.tolerance.max(1);
    let half = req.width / 2 + req.width % 2;
    let net_clear = board
        .net_class(req.net)
        .and_then(|c| c.clearance)
        .unwrap_or(0);
    let mut hard: Vec<Vec<Point>> = Vec::new();
    let mut seen = Rect::from_point(req.from).include(req.to);

    for it in build_items(board, rules)? {
        if it.kind == CopperKind::Zone || it.mask & bit == 0 {
            continue;
        }
        seen = seen.union(it.bbox);
        if req.net.is_some() && it.net == req.net {
            continue;
        }
        let base = match it.kind {
            CopperKind::Track => rules.clearance.track_track,
            CopperKind::Pad => rules.clearance.track_pad,
            CopperKind::Via => rules.clearance.track_via,
            CopperKind::Zone => continue,
        };
        let grow = base
            .max(it.own_clearance)
            .max(net_clear)
            .saturating_add(half)
            .saturating_add(MARGIN);
        for s in &it.shapes {
            hard.extend(shape_rings(s, grow, tol, true));
        }
    }
    // Holes that are not copper keep the edge distance.
    let hole_grow = rules
        .copper_to_edge
        .max(rules.clearance.track_pad)
        .saturating_add(half)
        .saturating_add(MARGIN);
    for fp in &board.footprints {
        for pad in &fp.pads {
            if pad.kind != PadKind::Npth {
                continue;
            }
            if let Some(h) = pad_hole(fp, pad)? {
                hard.extend(shape_rings(&h, hole_grow, tol, true));
            }
        }
    }
    for k in &board.keepouts {
        if k.no_tracks && (k.layers.is_empty() || k.layers.contains(&req.layer)) {
            hard.extend(region_rings(
                &k.outline,
                half.saturating_add(MARGIN),
                tol,
                true,
            ));
        }
    }

    let mut avail = Vec::new();
    if let Some(outline) = &board.outline {
        let region = outline.to_region(rules.arc_tolerance)?;
        let reach = rules
            .copper_to_edge
            .saturating_add(half)
            .saturating_add(MARGIN);
        for (a, b) in region.edges() {
            hard.push(stadium_ring(a, b, reach, tol, true));
        }
        avail.push(region);
    } else {
        // No board edge: the area the copper and the ends occupy, with room round it.
        let r = seen.inflate(10_000_000);
        avail.push(Region::polygon(vec![
            Point::new(r.min.x, r.min.y),
            Point::new(r.max.x, r.min.y),
            Point::new(r.max.x, r.max.y),
            Point::new(r.min.x, r.max.y),
        ])?);
    }
    let rings = oriented_rings(&avail);
    combine_rings(&rings, &hard, Op::Difference)
}

/// `path` without the corners that lie on the straight line between their neighbours.
fn straighten(path: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(path.len());
    for p in path {
        while out.len() >= 2 {
            let (Some(&a), Some(&b)) = (out.get(out.len() - 2), out.last()) else {
                break;
            };
            if cross(a, b, p) == 0 && dot(b, a, p) < 0 {
                out.pop();
            } else {
                break;
            }
        }
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// A distance as an ordered key.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Key(f64);

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

fn dist(a: Point, b: Point) -> f64 {
    (a.dist2(b) as f64).sqrt()
}

/// The edges of the free space in a grid, so a segment is tested only against the edges near it.
struct EdgeGrid {
    min: Point,
    cell: i64,
    cols: i64,
    rows: i64,
    cells: Vec<Vec<u32>>,
}

impl EdgeGrid {
    fn new(edges: &[(Point, Point)]) -> EdgeGrid {
        let mut bounds: Option<Rect> = None;
        for (a, b) in edges {
            let r = Rect::from_point(*a).include(*b);
            bounds = Some(bounds.map_or(r, |u| u.union(r)));
        }
        let b = bounds.unwrap_or(Rect::from_point(Point::ORIGIN));
        let span = (b.max.x - b.min.x).max(b.max.y - b.min.y).max(1);
        let side = ((edges.len() as f64).sqrt().ceil() as i64).clamp(1, 512);
        let cell = (span / side).max(1) + 1;
        let cols = (b.max.x - b.min.x) / cell + 1;
        let rows = (b.max.y - b.min.y) / cell + 1;
        let mut grid = EdgeGrid {
            min: b.min,
            cell,
            cols,
            rows,
            cells: vec![Vec::new(); (cols * rows) as usize],
        };
        for (i, (a, c)) in edges.iter().enumerate() {
            let r = Rect::from_point(*a).include(*c);
            let (c0, r0) = grid.at(r.min);
            let (c1, r1) = grid.at(r.max);
            for row in r0..=r1 {
                for col in c0..=c1 {
                    if let Some(cell) = grid.cells.get_mut((row * grid.cols + col) as usize) {
                        cell.push(i as u32);
                    }
                }
            }
        }
        grid
    }

    fn at(&self, p: Point) -> (i64, i64) {
        (
            ((p.x - self.min.x) / self.cell).clamp(0, self.cols - 1),
            ((p.y - self.min.y) / self.cell).clamp(0, self.rows - 1),
        )
    }

    /// Calls `each` with every edge in a cell that the segment `a`-`b` passes through or touches
    /// (each edge once); stops when `each` says so.
    fn near(
        &self,
        a: Point,
        b: Point,
        seen: &mut [u32],
        stamp: u32,
        mut each: impl FnMut(usize) -> bool,
    ) {
        let len = (b.x - a.x).abs().max((b.y - a.y).abs());
        let steps = (len / (self.cell / 2).max(1) + 1).min(200_000);
        let mut last = (i64::MIN, i64::MIN);
        for i in 0..=steps {
            let x = a.x as i128 + (b.x as i128 - a.x as i128) * i as i128 / steps as i128;
            let y = a.y as i128 + (b.y as i128 - a.y as i128) * i as i128 / steps as i128;
            let here = self.at(Point::new(x as i64, y as i64));
            if here == last {
                continue;
            }
            last = here;
            for row in (here.1 - 1).max(0)..=(here.1 + 1).min(self.rows - 1) {
                for col in (here.0 - 1).max(0)..=(here.0 + 1).min(self.cols - 1) {
                    let Some(cell) = self.cells.get((row * self.cols + col) as usize) else {
                        continue;
                    };
                    for &e in cell {
                        match seen.get_mut(e as usize) {
                            Some(s) if *s != stamp => *s = stamp,
                            _ => continue,
                        }
                        if each(e as usize) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

struct Finder<'a> {
    free: &'a [Region],
    edges: Vec<(Point, Point)>,
    grid: EdgeGrid,
    corners: Vec<Point>,
    seen: Vec<u32>,
    stamp: u32,
}

/// A node whose edges are being tried, nearest first.
struct Expansion {
    node: usize,
    g: f64,
    order: Vec<u32>,
    next: usize,
}

impl<'a> Finder<'a> {
    fn new(free: &'a [Region]) -> Result<Finder<'a>> {
        let edges: Vec<(Point, Point)> = free.iter().flat_map(Region::edges).collect();
        let mut corners = Vec::new();
        let mut known = HashSet::new();
        for ring in oriented_rings(free) {
            let n = ring.len();
            for i in 0..n {
                let (Some(&prev), Some(&v), Some(&next)) = (
                    ring.get((i + n - 1) % n),
                    ring.get(i),
                    ring.get((i + 1) % n),
                ) else {
                    continue;
                };
                // The material is to the left of the ring, so a right turn is a corner to go round.
                if cross(prev, v, next) < 0 && known.insert(v) {
                    corners.push(v);
                }
            }
        }
        if corners.len() > MAX_CORNERS {
            return Err(PcbError::Invalid(format!(
                "{} corners to go round is more than the search takes ({MAX_CORNERS})",
                corners.len()
            )));
        }
        let grid = EdgeGrid::new(&edges);
        let seen = vec![0; edges.len()];
        Ok(Finder {
            free,
            edges,
            grid,
            corners,
            seen,
            stamp: 0,
        })
    }

    fn inside(&self, p: Point) -> bool {
        self.free.iter().any(|r| {
            r.bbox().inflate(1).intersects(Rect::from_point(p)) && r.locate(p) != Loc::Outside
        })
    }

    /// Whether the middle of `p`-`q` is in the free space (within a nanometre of rounding).
    fn middle_free(&self, p: Point, q: Point) -> bool {
        if p.dist2(q) < 4 {
            return true;
        }
        let mx = (p.x as i128 + q.x as i128).div_euclid(2) as i64;
        let my = (p.y as i128 + q.y as i128).div_euclid(2) as i64;
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .iter()
            .any(|(dx, dy)| self.inside(Point::new(mx + dx, my + dy)))
    }

    /// Whether the straight track `a`-`b` stays in the free space.
    fn visible(&mut self, a: Point, b: Point) -> bool {
        if a == b {
            return true;
        }
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.seen.iter_mut().for_each(|s| *s = 0);
            self.stamp = 1;
        }
        let mut splits: Vec<Point> = Vec::new();
        let mut blocked = false;
        let edges = &self.edges;
        self.grid.near(a, b, &mut self.seen, self.stamp, |i| {
            let Some(&(c, d)) = edges.get(i) else {
                return false;
            };
            if segments_cross_properly(a, b, c, d) {
                blocked = true;
                return true;
            }
            for p in [c, d] {
                if p != a && p != b && on_segment(a, b, p) {
                    splits.push(p);
                }
            }
            false
        });
        if blocked {
            return false;
        }
        splits.sort_by_key(|p| a.dist2(*p));
        splits.dedup();
        let mut prev = a;
        for p in splits.into_iter().chain(std::iter::once(b)) {
            if !self.middle_free(prev, p) {
                return false;
            }
            prev = p;
        }
        true
    }

    /// The free connector of one straight and one diagonal piece from `a` to `b`, if any.
    fn connector(&mut self, a: Point, b: Point) -> Option<Vec<Point>> {
        for shape in [
            ConnectorShape::StraightThenDiagonal,
            ConnectorShape::DiagonalThenStraight,
        ] {
            let pts = connector_points(a, b, shape).ok()?;
            if pts.windows(2).all(|w| match (w.first(), w.get(1)) {
                (Some(p), Some(q)) => self.visible(*p, *q),
                _ => false,
            }) {
                return Some(pts);
            }
        }
        None
    }

    /// `a` to `b` (a free straight segment) as a 45 degree connector, split in halves until one
    /// fits; the segment itself when nothing does within `depth` halvings.
    fn connect_or_split(&mut self, a: Point, b: Point, depth: u32) -> Vec<Point> {
        if let Some(c) = self.connector(a, b) {
            return c;
        }
        if depth == 0 {
            return vec![a, b];
        }
        let m = Point::new(
            (a.x as i128 + b.x as i128).div_euclid(2) as i64,
            (a.y as i128 + b.y as i128).div_euclid(2) as i64,
        );
        if m == a || m == b {
            return vec![a, b];
        }
        let mut left = self.connect_or_split(a, m, depth - 1);
        let right = self.connect_or_split(m, b, depth - 1);
        left.extend(right.into_iter().skip(1));
        left
    }

    /// The path at 0, 45 and 90 degrees along `path` (a shortest path): from each point the
    /// farthest later point a free connector reaches, else the next point by halving the leg.
    fn octilinear(&mut self, path: &[Point]) -> Vec<Point> {
        let Some(&first) = path.first() else {
            return Vec::new();
        };
        let mut out = vec![first];
        let mut i = 0;
        while i + 1 < path.len() {
            let Some(&a) = path.get(i) else { break };
            let last = (i + OCTI_WINDOW).min(path.len() - 1);
            let mut reached = None;
            for j in (i + 1..=last).rev() {
                let Some(&b) = path.get(j) else { continue };
                if let Some(c) = self.connector(a, b) {
                    reached = Some((j, c));
                    break;
                }
            }
            if let Some((j, c)) = reached {
                out.extend(c.into_iter().skip(1));
                i = j;
            } else if let Some(&b) = path.get(i + 1) {
                out.extend(self.connect_or_split(a, b, 6).into_iter().skip(1));
                i += 1;
            } else {
                break;
            }
        }
        out
    }

    /// A* over the visibility graph, with the edges of each node tried nearest-first and only
    /// when they come up, so the many edges that are never needed are never tested.
    fn shortest(&mut self, from: Point, to: Point) -> Result<Vec<Point>> {
        let mut nodes = vec![from, to];
        nodes.extend(
            self.corners
                .iter()
                .copied()
                .filter(|c| *c != from && *c != to),
        );
        let h: Vec<f64> = nodes.iter().map(|p| dist(*p, to)).collect();
        let mut closed = vec![false; nodes.len()];
        let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
        let mut expansions: Vec<Expansion> = Vec::new();
        let mut heap: BinaryHeap<Reverse<(Key, usize)>> = BinaryHeap::new();

        let open = |node: usize,
                    g: f64,
                    closed: &[bool],
                    nodes: &[Point],
                    expansions: &mut Vec<Expansion>,
                    heap: &mut BinaryHeap<Reverse<(Key, usize)>>| {
            let Some(&at) = nodes.get(node) else { return };
            let mut order: Vec<(f64, u32)> = (0..nodes.len())
                .filter(|m| !closed.get(*m).copied().unwrap_or(true))
                .filter_map(|m| {
                    let p = nodes.get(m)?;
                    Some((dist(at, *p) + dist(*p, to), m as u32))
                })
                .collect();
            order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            if let Some(&(first, _)) = order.first() {
                heap.push(Reverse((Key(g + first), expansions.len())));
            }
            expansions.push(Expansion {
                node,
                g,
                order: order.into_iter().map(|(_, m)| m).collect(),
                next: 0,
            });
        };

        if let Some(c) = closed.get_mut(0) {
            *c = true;
        }
        open(0, 0.0, &closed, &nodes, &mut expansions, &mut heap);
        let mut checks = 0usize;
        while let Some(Reverse((_, e))) = heap.pop() {
            let (u, gu, m, upcoming) = {
                let Some(ex) = expansions.get_mut(e) else {
                    continue;
                };
                let Some(&m) = ex.order.get(ex.next) else {
                    continue;
                };
                ex.next += 1;
                (ex.node, ex.g, m as usize, ex.order.get(ex.next).copied())
            };
            if let Some(nx) = upcoming {
                if let (Some(&pu), Some(&pn)) = (nodes.get(u), nodes.get(nx as usize)) {
                    let f = gu + dist(pu, pn) + h.get(nx as usize).copied().unwrap_or(0.0);
                    heap.push(Reverse((Key(f), e)));
                }
            }
            if closed.get(m).copied().unwrap_or(true) {
                continue;
            }
            checks += 1;
            if checks > MAX_CHECKS {
                return Err(PcbError::Invalid(
                    "the search gave up: too many corners to try".into(),
                ));
            }
            let (Some(&pu), Some(&pm)) = (nodes.get(u), nodes.get(m)) else {
                continue;
            };
            if !self.visible(pu, pm) {
                continue;
            }
            if let Some(c) = closed.get_mut(m) {
                *c = true;
            }
            if let Some(p) = parent.get_mut(m) {
                *p = Some(u);
            }
            if m == 1 {
                let mut path = vec![to];
                let mut at = 1usize;
                while let Some(Some(prev)) = parent.get(at) {
                    if let Some(&p) = nodes.get(*prev) {
                        path.push(p);
                    }
                    at = *prev;
                }
                path.reverse();
                return Ok(path);
            }
            open(
                m,
                gu + dist(pu, pm),
                &closed,
                &nodes,
                &mut expansions,
                &mut heap,
            );
        }
        Err(PcbError::Invalid(
            "no track fits between the other copper from the start to the end".into(),
        ))
    }
}

/// Convenience: the region of the free space is exposed for tests and tools.
#[doc(hidden)]
pub fn free_regions(
    board: &Board,
    rules: &Rules,
    req: &WalkRequest,
    opts: &WalkOptions,
) -> Result<Vec<Region>> {
    let Some(layer_index) = req.layer.copper_index(board.copper_layers) else {
        return Err(PcbError::Invalid("not a copper layer".into()));
    };
    let free = free_space(board, rules, req, layer_index, opts)?;
    // Union with nothing normalises the regions.
    combine(&free, &[], Op::Union)
}
