// SPDX-License-Identifier: MIT OR Apache-2.0
//! Polygonal discs, stadiums and grown shapes, for clearance work with the polygon boolean.
//!
//! A true offset curve has circular arcs; these helpers replace them with polygons that are
//! *circumscribed* (outside the true disc by at most the tolerance, plus 1 nm) when a clearance must
//! never be violated, or *inscribed* (inside the true disc by at most the tolerance) when copper must
//! never grow. Rings are counter-clockwise; overlapping rings combine under the nonzero rule.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use super::point::Point;
use super::region::{ring_area2, Region};
use super::shape::{Core, Shape};
use crate::units::Nm;

/// Most sides of a full circle.
const MAX_SIDES: usize = 360;
/// Fewest sides of a full circle.
const MIN_SIDES: usize = 8;

/// Number of sides (even) of a polygon whose distance from a circle of radius `r` stays within
/// `tol`: circumscribed when `outer`, inscribed otherwise.
fn sides(r: f64, tol: f64, outer: bool) -> usize {
    if r <= 0.0 || tol <= 0.0 {
        return MAX_SIDES;
    }
    let c = if outer { r / (r + tol) } else { 1.0 - tol / r };
    let ang = c.clamp(-1.0, 1.0).acos();
    let n = if ang < 1e-9 {
        MAX_SIDES as f64
    } else {
        (PI / ang).ceil()
    };
    let n = (n as usize).clamp(MIN_SIDES, MAX_SIDES);
    n + n % 2
}

fn at(c: Point, radius: f64, angle: f64) -> Point {
    Point::new(
        c.x.saturating_add((radius * angle.cos()).round() as i64),
        c.y.saturating_add((radius * angle.sin()).round() as i64),
    )
}

/// A polygon around the disc of radius `r` centred at `c`.
pub fn disc_ring(c: Point, r: Nm, tol: Nm, outer: bool) -> Vec<Point> {
    let rf = r.max(0) as f64;
    let n = sides(rf, tol as f64, outer);
    if outer {
        let rv = rf / (PI / n as f64).cos() + 1.0;
        (0..n)
            .map(|k| at(c, rv, TAU * (k as f64 + 0.5) / n as f64))
            .collect()
    } else {
        let rv = (rf - 1.0).max(0.0);
        (0..n)
            .map(|k| at(c, rv, TAU * k as f64 / n as f64))
            .collect()
    }
}

/// A polygon around the segment `a`-`b` grown by `r` (a stadium).
pub fn stadium_ring(a: Point, b: Point, r: Nm, tol: Nm, outer: bool) -> Vec<Point> {
    if a == b {
        return disc_ring(a, r, tol, outer);
    }
    let rf = r.max(0) as f64;
    let m = sides(rf, tol as f64, outer) / 2;
    let phi = ((b.y - a.y) as f64).atan2((b.x - a.x) as f64);
    let mut ring = Vec::with_capacity(2 * m + 2);
    for (centre, turn) in [(b, 0.0), (a, PI)] {
        let start = phi - FRAC_PI_2 + turn;
        if outer {
            let rv = rf / (PI / (2.0 * m as f64)).cos() + 1.0;
            for k in 0..m {
                ring.push(at(centre, rv, start + (k as f64 + 0.5) * PI / m as f64));
            }
        } else {
            let rv = (rf - 1.0).max(0.0);
            for k in 0..=m {
                ring.push(at(centre, rv, start + k as f64 * PI / m as f64));
            }
        }
    }
    ring
}

/// Rings whose nonzero union is `core` grown by `r` (the shape's own half-diameter plus any extra).
pub fn grown_rings(core: &Core, r: Nm, tol: Nm, outer: bool) -> Vec<Vec<Point>> {
    match core {
        Core::Point(p) => {
            if r > 0 {
                vec![disc_ring(*p, r, tol, outer)]
            } else {
                Vec::new()
            }
        }
        Core::Segment(a, b) => {
            if r > 0 {
                vec![stadium_ring(*a, *b, r, tol, outer)]
            } else {
                Vec::new()
            }
        }
        Core::Region(reg) => region_rings(reg, r, tol, outer),
    }
}

/// The side of a region's boundary a band runs along.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Side {
    /// Outside the region: what growing it adds.
    Outside,
    /// Inside the region: what shrinking it takes away.
    Inside,
}

/// Rings whose nonzero union is the band of width `r` along the region's boundary, on one side.
///
/// A point within `r` of the boundary has its nearest point either inside an edge, and so lies in
/// that edge's strip, or at a corner that turns away from it, and so lies in that corner's sector.
/// A strip an edge and a sector a corner are the whole band; a stadium along every edge is
/// the same area, with some forty more edges for each that all cross their neighbours'.
pub fn band_rings(reg: &Region, r: Nm, tol: Nm, side: Side, outer: bool) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    if r <= 0 {
        return out;
    }
    let rf = r as f64;
    // One more nanometre than the rounding of a strip's corners takes, or one less.
    let reach = if outer { rf + 1.0 } else { (rf - 1.0).max(0.0) };
    let step = TAU / sides(rf, tol as f64, outer) as f64;
    // The region is on the left of its oriented rings.
    let normal = match side {
        Side::Outside => -FRAC_PI_2,
        Side::Inside => FRAC_PI_2,
    };
    for ring in super::boolean::oriented_rings(std::slice::from_ref(reg)) {
        let edges: Vec<(Point, Point, f64)> = ring
            .iter()
            .zip(ring.iter().cycle().skip(1))
            .filter(|(a, b)| a != b)
            .map(|(a, b)| {
                let angle = ((b.y - a.y) as f64).atan2((b.x - a.x) as f64);
                (*a, *b, angle + normal)
            })
            .collect();
        for (&(a, b, n), &(_, _, next)) in edges.iter().zip(edges.iter().cycle().skip(1)) {
            let (a1, b1) = (at(a, reach, n), at(b, reach, n));
            out.push(match side {
                Side::Outside => vec![a, a1, b1, b],
                Side::Inside => vec![a, b, b1, a1],
            });
            // How far the boundary turns at `b`, in (-π, π]; a sector opens where it turns away.
            let turn = -(-(next - n) + PI).rem_euclid(TAU) + PI;
            let (start, open) = match side {
                Side::Outside => (n, turn),
                // Turning straight back opens both sides.
                Side::Inside if turn >= PI => (n - turn, turn),
                Side::Inside => (next, -turn),
            };
            if open <= 0.0 {
                continue;
            }
            let k = (open / step).ceil().max(1.0);
            let part = open / k;
            let mut sector = vec![b, at(b, reach, start)];
            for i in 0..k as usize {
                if outer {
                    let rv = reach / (part / 2.0).cos();
                    sector.push(at(b, rv, start + (i as f64 + 0.5) * part));
                } else if i > 0 {
                    sector.push(at(b, reach, start + i as f64 * part));
                }
            }
            // The corner of the next strip, or of this one: the same point it was given there.
            sector.push(at(b, reach, if start == n { next } else { n }));
            if ring_area2(&sector) > 0 {
                out.push(sector);
            }
        }
    }
    out
}

/// The region's own rings plus, when `r > 0`, the band around it: the region grown by `r`.
pub fn region_rings(reg: &Region, r: Nm, tol: Nm, outer: bool) -> Vec<Vec<Point>> {
    let mut rings = super::boolean::oriented_rings(std::slice::from_ref(reg));
    rings.extend(band_rings(reg, r, tol, Side::Outside, outer));
    rings
}

/// Rings for a clearance shape grown by `extra` more nanometres on top of its own half-diameter.
pub fn shape_rings(shape: &Shape, extra: Nm, tol: Nm, outer: bool) -> Vec<Vec<Point>> {
    let r = shape
        .diam
        .saturating_add(1)
        .saturating_div(2)
        .saturating_add(extra);
    grown_rings(&shape.core, r, tol, outer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygons_bracket_the_circle() {
        let r = 400_000i64;
        let c = Point::new(10, -20);
        let area = |ring: &[Point]| ring_area2(ring) as f64 / 2.0;
        let disc = PI * (r as f64).powi(2);
        let out = disc_ring(c, r, 5_000, true);
        let inn = disc_ring(c, r, 5_000, false);
        assert!(area(&out) > disc && area(&inn) < disc);
        // The circumscribed polygon is within the tolerance of the circle everywhere.
        for p in &out {
            let d = (((p.x - c.x) as f64).powi(2) + ((p.y - c.y) as f64).powi(2)).sqrt();
            assert!(d >= r as f64 && d <= (r + 5_000 + 2) as f64, "{d}");
        }
        for p in &inn {
            let d = (((p.x - c.x) as f64).powi(2) + ((p.y - c.y) as f64).powi(2)).sqrt();
            assert!(d <= r as f64 && d >= (r - 5_001) as f64, "{d}");
        }
    }

    #[test]
    fn stadium_area_matches_closed_form() {
        let (a, b, r) = (
            Point::new(0, 0),
            Point::new(3_000_000, 1_000_000),
            300_000i64,
        );
        let len = (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt();
        let exact = 2.0 * r as f64 * len + PI * (r as f64).powi(2);
        let got = ring_area2(&stadium_ring(a, b, r, 2_000, true)) as f64 / 2.0;
        assert!(
            got > exact && (got - exact) / exact < 0.01,
            "{got} vs {exact}"
        );
        let inn = ring_area2(&stadium_ring(a, b, r, 2_000, false)) as f64 / 2.0;
        assert!(inn < exact && (exact - inn) / exact < 0.01);
    }

    /// The band of strips and sectors is the band of stadiums, on the side asked for, to within the
    /// tolerance; and it takes a fraction of the edges.
    #[test]
    fn a_band_covers_what_stadiums_along_the_edges_cover() {
        use crate::geom::boolean::{combine, combine_rings, oriented_rings, Op};
        let mm = 1_000_000;
        // A notch, a needle that turns nearly straight back, a rounded corner of short edges
        // and a square hole.
        let mut outer: Vec<Point> = [(0, 0), (9, 0), (9, 3), (6, 3), (6, 4), (9, 4)]
            .map(|(x, y)| Point::new(x * mm, y * mm))
            .to_vec();
        outer.extend((0..=60).map(|k| {
            let t = FRAC_PI_2 * k as f64 / 60.0;
            Point::new(
                7 * mm + (2e6 * t.cos()) as i64,
                6 * mm + (2e6 * t.sin()) as i64,
            )
        }));
        outer.extend([
            Point::new(5 * mm, 8 * mm),
            Point::new(5 * mm + 20_000, 12 * mm),
            Point::new(5 * mm - 20_000, 8 * mm),
            Point::new(0, 8 * mm),
        ]);
        let hole = [(2, 2), (4, 2), (4, 5), (2, 5)].map(|(x, y)| Point::new(x * mm, y * mm));
        let reg = Region::new(outer, vec![hole.to_vec()]).unwrap();
        let area = |rs: &[Region]| {
            oriented_rings(rs)
                .iter()
                .map(|r| ring_area2(r) as f64 / 2e12)
                .sum::<f64>()
        };
        let own = std::slice::from_ref(&reg);
        let (r, tol) = (300_000, 2_000);
        for (side, op, outer) in [
            (Side::Outside, Op::Difference, true),
            (Side::Outside, Op::Difference, false),
            (Side::Inside, Op::Intersection, true),
        ] {
            let all: Vec<_> = reg
                .edges()
                .map(|(a, b)| stadium_ring(a, b, r, tol, outer))
                .collect();
            let strips = band_rings(&reg, r, tol, side, outer);
            let count = |v: &[Vec<Point>]| v.iter().map(Vec::len).sum::<usize>();
            assert!(count(&strips) * 3 < count(&all), "{}", count(&strips));
            let want = combine(&combine_rings(&all, &[], Op::Union).unwrap(), own, op).unwrap();
            let got = combine(&combine_rings(&strips, &[], Op::Union).unwrap(), own, op).unwrap();
            let apart = area(&combine(&want, &got, Op::Xor).unwrap());
            // Some 60 mm of boundary, at most the tolerance apart.
            assert!(area(&want) > 10.0 && apart < 0.02, "{side:?}: {apart} mm2");
        }
    }
}
