// SPDX-License-Identifier: MIT OR Apache-2.0
//! Boolean operations on polygons with integer (nanometre) coordinates.
//!
//! [`combine`] takes two sets of regions and returns their union, intersection, difference or
//! symmetric difference as regions again (outer rings counter-clockwise, holes clockwise).
//!
//! # Method
//!
//! 1. Every ring edge becomes a segment with a signed weight per operand (`+1` when it runs from
//!    the lexicographically smaller end to the larger one, `-1` the other way).
//! 2. The segments are *noded*: every proper crossing is rounded to the nearest integer point and
//!    both segments are split there, every endpoint lying inside another segment splits it, and
//!    collinear overlaps are split into identical pieces whose weights add. This repeats until no
//!    two segments cross, so the result is an exact planar subdivision of the (very slightly
//!    perturbed, at most 0.71 nm per crossing) input. When rounding keeps making new crossings (two
//!    edges at a shallow angle, whose crossing creeps along one of them a nanometre a pass), the
//!    next passes snap: a segment that runs through the grid cell of any vertex or crossing is
//!    bent to it (Hobby's snap rounding), after which segments meet only at their ends. Hitting
//!    the pass limit is an error, never a wrong answer.
//! 3. A sweep over `x` computes, for each segment, the winding number of each operand on both of
//!    its sides: the winding number just above a segment is the sum of the weights of the segments
//!    below it at the same `x`, plus its own weight. Vertical segments use the segments below them
//!    just east of the segment. All comparisons are exact `i128` arithmetic.
//! 4. A segment is kept when the result predicate differs on its two sides, oriented with the
//!    result on the left. Following the tightest clockwise turn at every vertex traces simple
//!    rings (touching rings stay separate), and rings are assigned to regions by containment.
//!
//! Operand regions follow the nonzero rule, so overlapping or self-intersecting inputs behave as
//! their union. The only approximation is the rounding of crossing points, so areas are exact for
//! polygons whose crossings fall on integer points and within a nanometre per crossing otherwise.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::point::{cross, dot, on_segment, orient, Point, Rect};
use super::region::{locate_in_ring, ring_area2, Loc, Region, MAX_HOLES, MAX_RING_VERTS};
use crate::error::{PcbError, Result};

/// Largest absolute coordinate accepted (4 x the board limit, room for grown shapes).
pub const MAX_BOOL_COORD: i64 = 1 << 32;
/// Most ring edges accepted in one operation.
pub const MAX_BOOL_EDGES: usize = 1_500_000;
/// Most noding passes before giving up.
const MAX_PASSES: usize = 48;
/// Passes that only split at crossings, before the passes also snap to the vertices near by.
const PLAIN_PASSES: usize = 4;

/// The operation to perform.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Material of the subject or the clip.
    Union,
    /// Material of both.
    Intersection,
    /// Material of the subject that is not in the clip.
    Difference,
    /// Material of exactly one of them.
    Xor,
}

impl Op {
    fn keeps(self, a: bool, b: bool) -> bool {
        match self {
            Op::Union => a || b,
            Op::Intersection => a && b,
            Op::Difference => a && !b,
            Op::Xor => a != b,
        }
    }
}

/// Combines two sets of regions. Each set is the union of its regions.
pub fn combine(subject: &[Region], clip: &[Region], op: Op) -> Result<Vec<Region>> {
    let a = oriented_rings(subject);
    let b = oriented_rings(clip);
    combine_rings(&a, &b, op)
}

/// Rings of the regions: outer rings counter-clockwise, holes clockwise.
pub fn oriented_rings(regions: &[Region]) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    for r in regions {
        out.push(oriented(&r.outer, true));
        for h in &r.holes {
            out.push(oriented(h, false));
        }
    }
    out
}

fn oriented(ring: &[Point], ccw: bool) -> Vec<Point> {
    let mut v = ring.to_vec();
    if (ring_area2(&v) > 0) != ccw {
        v.reverse();
    }
    v
}

/// Combines two sets of raw rings under the nonzero rule: a counter-clockwise ring adds material,
/// a clockwise one removes it, and a point is inside when its winding number is not zero.
pub fn combine_rings(subject: &[Vec<Point>], clip: &[Vec<Point>], op: Op) -> Result<Vec<Region>> {
    let mut segs = Vec::new();
    for ring in subject {
        push_ring(ring, 0, &mut segs)?;
    }
    for ring in clip {
        push_ring(ring, 1, &mut segs)?;
    }
    if segs.len() > MAX_BOOL_EDGES {
        return Err(PcbError::TooLarge {
            what: "polygon operation",
            detail: format!("{} edges exceed the limit of {MAX_BOOL_EDGES}", segs.len()),
        });
    }
    let segs = node(segs)?;
    let edges = classify(&segs, op);
    let rings = trace(edges)?;
    assemble(rings)
}

/// A noded segment: `p < q` lexicographically, with a signed weight per operand.
#[derive(Copy, Clone, Debug)]
struct Seg {
    p: Point,
    q: Point,
    w: [i32; 2],
    /// Made by the last noding pass: two segments that both were there before it are known not to
    /// cross.
    fresh: bool,
}

fn push_ring(ring: &[Point], operand: usize, out: &mut Vec<Seg>) -> Result<()> {
    let n = ring.len();
    for i in 0..n {
        let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
            continue;
        };
        for c in [a.x, a.y] {
            if !(-MAX_BOOL_COORD..=MAX_BOOL_COORD).contains(&c) {
                return Err(PcbError::range(
                    "polygon operation",
                    format!("coordinate {c} nm is outside ±{MAX_BOOL_COORD} nm"),
                ));
            }
        }
        if a == b {
            continue;
        }
        let mut w = [0, 0];
        if a < b {
            w[operand] = 1;
            out.push(Seg {
                p: a,
                q: b,
                w,
                fresh: true,
            });
        } else {
            w[operand] = -1;
            out.push(Seg {
                p: b,
                q: a,
                w,
                fresh: true,
            });
        }
    }
    Ok(())
}

/// Sorts, merges identical segments (adding weights) and drops those with no net weight.
fn merge(mut segs: Vec<Seg>) -> Vec<Seg> {
    segs.sort_unstable_by_key(|s| (s.p, s.q));
    let mut out: Vec<Seg> = Vec::with_capacity(segs.len());
    for s in segs {
        match out.last_mut() {
            Some(last) if last.p == s.p && last.q == s.q => {
                last.w[0] += s.w[0];
                last.w[1] += s.w[1];
                last.fresh &= s.fresh;
            }
            _ => out.push(s),
        }
    }
    out.retain(|s| s.w != [0, 0]);
    out
}

/// Splits segments until none cross or touch except at shared endpoints.
fn node(segs: Vec<Seg>) -> Result<Vec<Seg>> {
    let mut segs = merge(segs);
    for pass in 0..MAX_PASSES {
        let mut splits = find_splits(&segs);
        if splits.is_empty() {
            return Ok(segs);
        }
        if pass >= PLAIN_PASSES {
            snap_splits(&segs, &mut splits);
        }
        let mut next = Vec::with_capacity(segs.len() + splits.len() * 2);
        for (i, s) in segs.iter().enumerate() {
            match splits.get(&i) {
                None => next.push(Seg { fresh: false, ..*s }),
                Some(pts) => {
                    // Order the cut points along the segment (rounded points can sit a hair off
                    // it, so lexicographic order is not enough), then rebuild it as a chain.
                    let mut pts = pts.clone();
                    let d = (s.q.x as i128 - s.p.x as i128, s.q.y as i128 - s.p.y as i128);
                    pts.sort_unstable_by_key(|r| {
                        (
                            (r.x as i128 - s.p.x as i128) * d.0
                                + (r.y as i128 - s.p.y as i128) * d.1,
                            *r,
                        )
                    });
                    pts.dedup();
                    let mut prev = s.p;
                    for &r in pts.iter().chain(std::iter::once(&s.q)) {
                        if r == prev {
                            continue;
                        }
                        if prev < r {
                            next.push(Seg {
                                p: prev,
                                q: r,
                                w: s.w,
                                fresh: true,
                            });
                        } else {
                            next.push(Seg {
                                p: r,
                                q: prev,
                                w: [-s.w[0], -s.w[1]],
                                fresh: true,
                            });
                        }
                        prev = r;
                    }
                }
            }
        }
        if next.len() > MAX_BOOL_EDGES * 4 {
            return Err(PcbError::TooLarge {
                what: "polygon operation",
                detail: "the noded edge count exceeds the limit".to_string(),
            });
        }
        segs = merge(next);
    }
    Err(PcbError::geometry(
        "polygon operation",
        format!("edges did not separate after {MAX_PASSES} noding passes"),
    ))
}

/// Horizontal bands over the segments' height, so that a sweep over `x` looks only at the segments
/// near one instead of at all those the sweep line crosses.
struct Bands {
    y0: i64,
    height: i64,
    count: usize,
}

impl Bands {
    fn over(segs: &[Seg]) -> Bands {
        let ys = || segs.iter().flat_map(|s| [s.p.y, s.q.y]);
        let (y0, y1) = (ys().min().unwrap_or(0), ys().max().unwrap_or(0));
        // Enough bands to part the segments, few enough that a tall one does not sit in too many.
        let wanted = (segs.len().isqrt() * 4).clamp(1, 4096) as i64;
        let height = (y1 - y0) / wanted + 1;
        Bands {
            y0,
            height,
            count: ((y1 - y0) / height) as usize + 1,
        }
    }

    fn at(&self, y: i64) -> usize {
        (((y - self.y0) / self.height).max(0) as usize).min(self.count - 1)
    }

    /// The bands a segment touches, first and last.
    fn of(&self, s: &Seg) -> (usize, usize) {
        (self.at(s.p.y.min(s.q.y)), self.at(s.p.y.max(s.q.y)))
    }
}

fn find_splits(segs: &[Seg]) -> HashMap<usize, Vec<Point>> {
    let mut splits: HashMap<usize, Vec<Point>> = HashMap::new();
    let mut order: Vec<usize> = (0..segs.len()).collect();
    order.sort_unstable_by_key(|&i| segs.get(i).map_or(0, |s| s.p.x));
    let bands = Bands::over(segs);
    let mut active: Vec<Vec<usize>> = vec![Vec::new(); bands.count];
    for &i in &order {
        let Some(s) = segs.get(i) else { continue };
        let (sy0, sy1) = (s.p.y.min(s.q.y), s.p.y.max(s.q.y));
        let (first, last) = bands.of(s);
        for (b, list) in active.iter_mut().enumerate().take(last + 1).skip(first) {
            list.retain(|&j| segs.get(j).is_some_and(|t| t.q.x >= s.p.x));
            for &j in list.iter() {
                let Some(t) = segs.get(j).filter(|t| s.fresh || t.fresh) else {
                    continue;
                };
                let ty0 = t.p.y.min(t.q.y);
                // Two segments may share several bands: they are compared in the first.
                if bands.at(sy0.max(ty0)) != b || sy0 > t.p.y.max(t.q.y) || sy1 < ty0 {
                    continue;
                }
                intersect(i, s, j, t, &mut splits);
            }
            list.push(i);
        }
    }
    splits
}

/// Adds to `splits` every vertex and crossing whose grid cell a segment runs through: Hobby's snap
/// rounding ("Practical segment intersection with finite precision output", 1999).
fn snap_splits(segs: &[Seg], splits: &mut HashMap<usize, Vec<Point>>) {
    let mut hot: Vec<Point> = segs.iter().flat_map(|s| [s.p, s.q]).collect();
    hot.extend(splits.values().flatten());
    hot.sort_unstable();
    hot.dedup();
    for (i, s) in segs.iter().enumerate() {
        let (y0, y1) = (s.p.y.min(s.q.y) - 1, s.p.y.max(s.q.y) + 1);
        let from = hot.partition_point(|h| h.x < s.p.x - 1);
        let near = hot.iter().skip(from).take_while(|h| h.x <= s.q.x + 1);
        for &h in near.filter(|h| (y0..=y1).contains(&h.y)) {
            if through_cell(s, h) {
                add_split(splits, i, s, h);
            }
        }
    }
}

/// True when the segment meets the unit square centred on `c`.
fn through_cell(s: &Seg, c: Point) -> bool {
    // At twice the scale, relative to the centre: the square is [-1, 1] by [-1, 1].
    let at = |p: Point| {
        (
            2 * (p.x as i128 - c.x as i128),
            2 * (p.y as i128 - c.y as i128),
        )
    };
    let (p, q) = (at(s.p), at(s.q));
    if p.0.min(q.0) > 1 || p.0.max(q.0) < -1 || p.1.min(q.1) > 1 || p.1.max(q.1) < -1 {
        return false;
    }
    // The boxes meet; the line must have a corner of the square on each side, or touch one.
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    (dx * p.1 - dy * p.0).abs() <= dx.abs() + dy.abs()
}

fn add_split(splits: &mut HashMap<usize, Vec<Point>>, i: usize, s: &Seg, r: Point) {
    if r != s.p && r != s.q {
        splits.entry(i).or_default().push(r);
    }
}

fn intersect(i: usize, s: &Seg, j: usize, t: &Seg, splits: &mut HashMap<usize, Vec<Point>>) {
    let (a, b, c, d) = (s.p, s.q, t.p, t.q);
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    if o1 * o2 < 0 && o3 * o4 < 0 {
        let r = crossing_point(a, b, c, d);
        add_split(splits, i, s, r);
        add_split(splits, j, t, r);
        return;
    }
    // Endpoints lying on the other segment (T junctions, collinear overlaps).
    if o1 == 0 && on_segment(a, b, c) {
        add_split(splits, i, s, c);
    }
    if o2 == 0 && on_segment(a, b, d) {
        add_split(splits, i, s, d);
    }
    if o3 == 0 && on_segment(c, d, a) {
        add_split(splits, j, t, a);
    }
    if o4 == 0 && on_segment(c, d, b) {
        add_split(splits, j, t, b);
    }
}

/// Intersection of two properly crossing segments, rounded to the nearest integer point.
fn crossing_point(a: Point, b: Point, c: Point, d: Point) -> Point {
    let den = {
        let (rx, ry) = ((b.x - a.x) as i128, (b.y - a.y) as i128);
        let (sx, sy) = ((d.x - c.x) as i128, (d.y - c.y) as i128);
        rx * sy - ry * sx
    };
    let num = {
        let (qx, qy) = ((c.x - a.x) as i128, (c.y - a.y) as i128);
        let (sx, sy) = ((d.x - c.x) as i128, (d.y - c.y) as i128);
        qx * sy - qy * sx
    };
    if den == 0 {
        return a;
    }
    let x = a.x as i128 + round_div((b.x - a.x) as i128 * num, den);
    let y = a.y as i128 + round_div((b.y - a.y) as i128 * num, den);
    Point::new(
        x.clamp(a.x.min(b.x) as i128, a.x.max(b.x) as i128) as i64,
        y.clamp(a.y.min(b.y) as i128, a.y.max(b.y) as i128) as i64,
    )
}

/// `n / d` rounded to the nearest integer (halves up); `d` may be negative, not zero.
fn round_div(n: i128, d: i128) -> i128 {
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    (2 * n + d).div_euclid(2 * d)
}

/// True when non-vertical segment `t`, which starts at or before `s.p.x` and ends after it, runs
/// below the start of `s` just east of `s.p.x` (ties at a shared start point break by slope).
fn below_start(t: &Seg, s: &Seg) -> bool {
    match orient(t.p, t.q, s.p) {
        1 => true,
        -1 => false,
        _ => orient(t.p, t.q, s.q) > 0,
    }
}

/// True when non-vertical segment `t` (spanning `x`) runs below the middle of vertical segment `v`.
fn below_middle(t: &Seg, v: &Seg) -> bool {
    // Everything at twice the scale so the middle `(x, (y0 + y1) / 2)` is an integer point.
    let dx = 2 * (t.q.x as i128 - t.p.x as i128);
    let dy = 2 * (t.q.y as i128 - t.p.y as i128);
    let px = 2 * (v.p.x as i128 - t.p.x as i128);
    let py = (v.p.y as i128 + v.q.y as i128) - 2 * t.p.y as i128;
    dx * py - dy * px > 0
}

/// Directed result edges, the result on the left of each.
fn classify(segs: &[Seg], op: Op) -> Vec<(Point, Point)> {
    const REMOVE: u8 = 0;
    const ADD: u8 = 1;
    const QUERY: u8 = 2;
    let n = segs.len();
    let mut events: Vec<(i64, u8, usize)> = Vec::with_capacity(n * 3);
    for (i, s) in segs.iter().enumerate() {
        events.push((2 * s.p.x, QUERY, i));
        if s.p.x != s.q.x {
            events.push((2 * s.p.x, ADD, i));
            events.push((2 * s.q.x, REMOVE, i));
        }
    }
    events.sort_unstable();
    // The segments under the sweep line: by band, and the weights of those that end (upwards) in
    // each band as a Fenwick tree, for the sum over every band below one.
    let bands = Bands::over(segs);
    let mut active: Vec<Vec<usize>> = vec![Vec::new(); bands.count];
    let mut tops = vec![[0i32; 2]; bands.count + 1];
    let mut weigh = |band: usize, w: [i32; 2], sign: i32| {
        let mut k = band + 1;
        while let Some(t) = tops.get_mut(k) {
            t[0] += sign * w[0];
            t[1] += sign * w[1];
            k += k & k.wrapping_neg();
        }
        // The sum over the bands under `band`.
        let mut k = band;
        let mut sum = [0i32; 2];
        while let Some(t) = tops.get(k).filter(|_| k > 0) {
            sum[0] += t[0];
            sum[1] += t[1];
            k &= k - 1;
        }
        sum
    };
    let mut under = vec![[0i32; 2]; n];
    for &(x2, kind, i) in &events {
        let Some(s) = segs.get(i) else { continue };
        let (first, last) = bands.of(s);
        match kind {
            ADD => {
                weigh(last, s.w, 1);
                for list in active.iter_mut().take(last + 1).skip(first) {
                    list.push(i);
                }
            }
            REMOVE => {
                weigh(last, s.w, -1);
            }
            _ => {
                // Winding just below a rising segment, or just east of a vertical one: the sum of
                // the weights of the segments underneath at the segment's first `x`. Those whose
                // band ends lower are underneath, those that start higher are not, and only those
                // in the band itself are compared.
                let vertical = s.p.x == s.q.x;
                let y = if vertical {
                    (s.p.y + s.q.y).div_euclid(2)
                } else {
                    s.p.y
                };
                let band = bands.at(y);
                let mut sum = weigh(band, [0, 0], 0);
                let Some(list) = active.get_mut(band) else {
                    continue;
                };
                list.retain(|&j| segs.get(j).is_some_and(|t| 2 * t.q.x > x2));
                for &j in list.iter() {
                    if j == i {
                        continue;
                    }
                    if let Some(t) = segs.get(j) {
                        let under_it = if vertical {
                            below_middle(t, s)
                        } else {
                            below_start(t, s)
                        };
                        if under_it {
                            sum[0] += t.w[0];
                            sum[1] += t.w[1];
                        }
                    }
                }
                if let Some(u) = under.get_mut(i) {
                    *u = sum;
                }
            }
        }
    }
    let mut edges = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        let u = under.get(i).copied().unwrap_or([0, 0]);
        let far = [u[0] + s.w[0], u[1] + s.w[1]];
        // Left of p -> q is above a rising segment and west of a vertical one.
        let left = far;
        let right = u;
        let in_left = op.keeps(left[0] != 0, left[1] != 0);
        let in_right = op.keeps(right[0] != 0, right[1] != 0);
        if in_left && !in_right {
            edges.push((s.p, s.q));
        } else if !in_left && in_right {
            edges.push((s.q, s.p));
        }
    }
    edges
}

/// True when `a` has a smaller counter-clockwise angle than `b` measured from `r`.
fn ccw_before(r: (i128, i128), a: (i128, i128), b: (i128, i128)) -> bool {
    let half = |v: (i128, i128)| {
        let c = r.0 * v.1 - r.1 * v.0;
        match c.cmp(&0) {
            Ordering::Greater => 0,
            Ordering::Less => 1,
            Ordering::Equal => {
                if r.0 * v.0 + r.1 * v.1 > 0 {
                    0
                } else {
                    1
                }
            }
        }
    };
    let (ha, hb) = (half(a), half(b));
    if ha != hb {
        return ha < hb;
    }
    a.0 * b.1 - a.1 * b.0 > 0
}

fn vec_of(from: Point, to: Point) -> (i128, i128) {
    ((to.x - from.x) as i128, (to.y - from.y) as i128)
}

/// Joins directed edges into closed rings, taking the tightest clockwise turn at every vertex.
fn trace(mut edges: Vec<(Point, Point)>) -> Result<Vec<Vec<Point>>> {
    edges.sort_unstable();
    edges.dedup();
    let mut out_of: HashMap<Point, Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        out_of.entry(e.0).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut rings = Vec::new();
    for start in 0..edges.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut ring = Vec::new();
        let mut cur = start;
        let mut steps = 0usize;
        loop {
            let Some(&(from, to)) = edges.get(cur) else {
                return Err(PcbError::geometry("polygon operation", "lost an edge"));
            };
            if let Some(u) = used.get_mut(cur) {
                *u = true;
            }
            ring.push(from);
            steps += 1;
            if steps > edges.len() {
                return Err(PcbError::geometry(
                    "polygon operation",
                    "an edge chain did not close",
                ));
            }
            let back = vec_of(to, from);
            let mut best: Option<(usize, (i128, i128))> = None;
            for &k in out_of.get(&to).map(Vec::as_slice).unwrap_or(&[]) {
                let Some(&(f2, t2)) = edges.get(k) else {
                    continue;
                };
                let v = vec_of(f2, t2);
                best = match best {
                    None => Some((k, v)),
                    Some((bk, bv)) => {
                        if ccw_before(back, bv, v) {
                            Some((k, v))
                        } else {
                            Some((bk, bv))
                        }
                    }
                };
            }
            let Some((next, _)) = best else {
                return Err(PcbError::geometry(
                    "polygon operation",
                    "an edge chain ended at a vertex with no way out",
                ));
            };
            cur = next;
            if cur == start {
                break;
            }
        }
        for piece in split_pinches(ring) {
            rings.push(simplify_ring(piece));
        }
    }
    rings.retain(|r| r.len() >= 3);
    Ok(rings)
}

/// Splits a ring that visits a vertex more than once into simple rings that touch there.
fn split_pinches(ring: Vec<Point>) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let mut stack: Vec<Point> = Vec::new();
    let mut at: HashMap<Point, usize> = HashMap::new();
    for p in ring {
        match at.get(&p).copied() {
            Some(k) => {
                let tail = stack.split_off(k + 1);
                for q in &tail {
                    at.remove(q);
                }
                let mut lp = Vec::with_capacity(tail.len() + 1);
                lp.push(p);
                lp.extend(tail);
                out.push(lp);
            }
            None => {
                at.insert(p, stack.len());
                stack.push(p);
            }
        }
    }
    out.push(stack);
    out
}

/// Drops vertices where the ring runs straight on, and rotates it to start at its smallest vertex.
fn simplify_ring(ring: Vec<Point>) -> Vec<Point> {
    let mut r = ring;
    loop {
        let n = r.len();
        if n < 3 {
            return r;
        }
        let mut keep = Vec::with_capacity(n);
        for i in 0..n {
            let (Some(&a), Some(&b), Some(&c)) =
                (r.get((i + n - 1) % n), r.get(i), r.get((i + 1) % n))
            else {
                continue;
            };
            if cross(a, b, c) == 0 && dot(b, a, c) < 0 {
                continue;
            }
            keep.push(b);
        }
        if keep.len() == n {
            break;
        }
        r = keep;
    }
    if let Some(k) = (0..r.len()).min_by_key(|&i| r.get(i).copied()) {
        r.rotate_left(k);
    }
    r
}

/// Builds regions: counter-clockwise rings are outer rings, clockwise rings holes of the smallest
/// outer ring that contains them.
fn assemble(rings: Vec<Vec<Point>>) -> Result<Vec<Region>> {
    let mut outers: Vec<(Vec<Point>, i128, Rect)> = Vec::new();
    let mut holes: Vec<Vec<Point>> = Vec::new();
    for r in rings {
        let a = ring_area2(&r);
        if a > 0 {
            if r.len() > MAX_RING_VERTS {
                return Err(PcbError::range(
                    "polygon operation",
                    format!(
                        "a result ring has {} vertices (limit {MAX_RING_VERTS})",
                        r.len()
                    ),
                ));
            }
            let bb = Rect::of_points(&r).unwrap_or(Rect::from_point(Point::ORIGIN));
            outers.push((r, a, bb));
        } else if a < 0 {
            holes.push(r);
        }
    }
    outers.sort_by(|x, y| x.0.first().cmp(&y.0.first()));
    let mut regions: Vec<Region> = outers
        .iter()
        .map(|(r, _, _)| Region {
            outer: r.clone(),
            holes: Vec::new(),
        })
        .collect();
    let mut hole_count = 0usize;
    for h in holes {
        let hb = Rect::of_points(&h).unwrap_or(Rect::from_point(Point::ORIGIN));
        // A point strictly inside the hole's boundary band: the middle of its first edge, at 2x.
        let (Some(&a), Some(&b)) = (h.first(), h.get(1)) else {
            continue;
        };
        let mut best: Option<(usize, i128)> = None;
        for (k, (ring, area, bb)) in outers.iter().enumerate() {
            if bb.inflate(0).intersects(hb)
                && bb.contains(a)
                && bb.contains(b)
                && mid_inside(ring, a, b)
                && best.is_none_or(|(_, ba)| *area < ba)
            {
                best = Some((k, *area));
            }
        }
        let Some((k, _)) = best else {
            return Err(PcbError::geometry(
                "polygon operation",
                "a hole has no enclosing outer ring",
            ));
        };
        if let Some(reg) = regions.get_mut(k) {
            reg.holes.push(h);
            hole_count += 1;
        }
    }
    if hole_count > MAX_HOLES * 4 {
        return Err(PcbError::range(
            "polygon operation",
            format!("{hole_count} result holes"),
        ));
    }
    for reg in &mut regions {
        if reg.holes.len() > MAX_HOLES {
            return Err(PcbError::range(
                "polygon operation",
                format!(
                    "a result region has {} holes (limit {MAX_HOLES})",
                    reg.holes.len()
                ),
            ));
        }
        reg.holes.sort_by(|x, y| x.first().cmp(&y.first()));
    }
    Ok(regions)
}

/// True when the midpoint of `a`-`b` lies inside the ring (neither outside nor on its boundary).
fn mid_inside(ring: &[Point], a: Point, b: Point) -> bool {
    // Work at twice the scale so the midpoint stays an integer.
    let scaled: Vec<Point> = ring.iter().map(|p| Point::new(p.x * 2, p.y * 2)).collect();
    let m = Point::new(a.x + b.x, a.y + b.y);
    locate_in_ring(&scaled, m) == Loc::Inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Region {
        Region::polygon(vec![
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x0, y1),
        ])
        .unwrap()
    }

    fn area(rs: &[Region]) -> i128 {
        rs.iter().map(Region::area2).sum::<i128>() / 2
    }

    #[test]
    fn overlapping_rectangles() {
        let a = [rect(0, 0, 10, 10)];
        let b = [rect(5, 5, 15, 15)];
        assert_eq!(area(&combine(&a, &b, Op::Union).unwrap()), 175);
        assert_eq!(area(&combine(&a, &b, Op::Intersection).unwrap()), 25);
        assert_eq!(area(&combine(&a, &b, Op::Difference).unwrap()), 75);
        assert_eq!(area(&combine(&a, &b, Op::Xor).unwrap()), 150);
    }

    #[test]
    fn hole_and_island() {
        let big = [rect(0, 0, 100, 100)];
        let small = [rect(40, 40, 60, 60)];
        let d = combine(&big, &small, Op::Difference).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].holes.len(), 1);
        assert_eq!(area(&d), 10_000 - 400);
        d[0].validate("d").unwrap();
        // Putting an island in the hole gives two regions.
        let island = [rect(45, 45, 55, 55)];
        let e = combine(&d, &island, Op::Union).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(area(&e), 10_000 - 400 + 100);
    }

    #[test]
    fn touching_and_identical_edges() {
        let a = [rect(0, 0, 10, 10)];
        let b = [rect(10, 0, 20, 10)];
        let u = combine(&a, &b, Op::Union).unwrap();
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].outer.len(), 4);
        assert_eq!(area(&u), 200);
        assert!(combine(&a, &b, Op::Intersection).unwrap().is_empty());
        // Identical operands.
        assert!(combine(&a, &a, Op::Difference).unwrap().is_empty());
        assert!(combine(&a, &a, Op::Xor).unwrap().is_empty());
        assert_eq!(area(&combine(&a, &a, Op::Union).unwrap()), 100);
    }

    #[test]
    fn corner_touch_stays_two_regions() {
        let a = [rect(0, 0, 10, 10)];
        let b = [rect(10, 10, 20, 20)];
        let u = combine(&a, &b, Op::Union).unwrap();
        assert_eq!(u.len(), 2);
        for r in &u {
            r.validate("r").unwrap();
        }
    }

    #[test]
    fn hole_touching_outer_at_a_vertex() {
        // A diamond hole whose tip touches the outer ring.
        let outer = [rect(0, 0, 100, 100)];
        let diamond = [Region::polygon(vec![
            Point::new(50, 0),
            Point::new(80, 50),
            Point::new(50, 100),
            Point::new(20, 50),
        ])
        .unwrap()];
        let d = combine(&outer, &diamond, Op::Difference).unwrap();
        let total: i128 = area(&d);
        assert_eq!(total, 10_000 - 3_000);
        for r in &d {
            r.validate("r").unwrap();
        }
    }

    #[test]
    fn rotated_squares_crossing_on_non_integer_points() {
        // Two diamonds; their edges cross at half-integer points, which round.
        let a = [Region::polygon(vec![
            Point::new(0, 0),
            Point::new(1000, 0),
            Point::new(1000, 1000),
            Point::new(0, 1000),
        ])
        .unwrap()];
        let b = [Region::polygon(vec![
            Point::new(500, -300),
            Point::new(1300, 500),
            Point::new(500, 1300),
            Point::new(-300, 500),
        ])
        .unwrap()];
        let i = combine(&a, &b, Op::Intersection).unwrap();
        let u = combine(&a, &b, Op::Union).unwrap();
        let ai = area(&i);
        let au = area(&u);
        let a_area = 1_000_000i128;
        let b_area = 1_280_000i128; // diagonals of 1600: area = d1 * d2 / 2
                                    // inclusion-exclusion within rounding of a handful of vertices
        let lhs = ai + au;
        let rhs = a_area + b_area;
        assert!((lhs - rhs).abs() <= 16, "{lhs} vs {rhs}");
        for r in i.iter().chain(u.iter()) {
            r.validate("r").unwrap();
        }
    }

    #[test]
    fn vertical_and_horizontal_collinear_overlaps() {
        let a = [rect(0, 0, 10, 10)];
        let b = [rect(0, 5, 10, 20)];
        let u = combine(&a, &b, Op::Union).unwrap();
        assert_eq!(u.len(), 1);
        assert_eq!(area(&u), 200);
        let x = combine(&a, &b, Op::Xor).unwrap();
        assert_eq!(area(&x), 50 + 100);
    }

    /// Two nearly equal edges and a third across them, cut down from a real board's copper pour:
    /// each rounded crossing bends an edge a hair, so that the next piece crosses its neighbour a
    /// little further on. The crossing crept along until the passes ran out.
    #[test]
    fn a_crossing_that_creeps_along_an_edge_settles() {
        let tri = |p: [(i64, i64); 3]| p.map(|(x, y)| Point::new(x, y)).to_vec();
        let rings = [
            tri([(0, 0), (56_040, -12_425), (47_567, 138_393)]),
            tri([(1, -1), (56_042, -12_425), (86_035, 122_871)]),
            tri([(-33_653, 27_299), (14_760, -3_542), (44_211, 143_577)]),
        ];
        let all = combine_rings(&rings, &[], Op::Union).unwrap();
        // |A| + |B| = |A or B| + |A and B|, to a few nanometres along the edges.
        let both = combine_rings(&rings[..2], &rings[2..], Op::Intersection).unwrap();
        let two = combine_rings(&rings[..2], &[], Op::Union).unwrap();
        let gap = area(&two) + ring_area2(&rings[2]).abs() / 2 - area(&all) - area(&both);
        assert!(gap.abs() < 4_000_000, "{gap}");
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        assert!(combine(&[], &[], Op::Union).unwrap().is_empty());
        let a = [rect(0, 0, 10, 10)];
        assert_eq!(area(&combine(&a, &[], Op::Union).unwrap()), 100);
        assert!(combine(&a, &[], Op::Intersection).unwrap().is_empty());
        // Raw rings with repeated points, zero-length edges and a self-intersecting bow tie.
        let bow = vec![vec![
            Point::new(0, 0),
            Point::new(0, 0),
            Point::new(10, 10),
            Point::new(10, 0),
            Point::new(0, 10),
        ]];
        let r = combine_rings(&bow, &[], Op::Union).unwrap();
        assert!(!r.is_empty());
        // Out-of-range coordinates are an error, not a wrap.
        let far = vec![vec![
            Point::new(0, 0),
            Point::new(i64::MAX / 2, 0),
            Point::new(0, 5),
        ]];
        assert!(combine_rings(&far, &[], Op::Union).is_err());
    }
}
