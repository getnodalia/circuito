// SPDX-License-Identifier: MIT OR Apache-2.0
//! Polygonal discs, stadiums and grown shapes, for clearance work with the polygon boolean.
//!
//! A true offset curve has circular arcs; these helpers replace them with polygons that are
//! *circumscribed* (outside the true disc by at most the tolerance, plus 1 nm) when a clearance must
//! never be violated, or *inscribed* (inside the true disc by at most the tolerance) when copper must
//! never grow. Rings are counter-clockwise; overlapping rings combine under the nonzero rule.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use super::point::Point;
use super::region::Region;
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

/// The region's own rings plus, when `r > 0`, a stadium along every edge: the region grown by `r`.
pub fn region_rings(reg: &Region, r: Nm, tol: Nm, outer: bool) -> Vec<Vec<Point>> {
    let mut rings = super::boolean::oriented_rings(std::slice::from_ref(reg));
    if r > 0 {
        for (a, b) in reg.edges() {
            rings.push(stadium_ring(a, b, r, tol, outer));
        }
    }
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
    use crate::geom::region::ring_area2;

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
}
