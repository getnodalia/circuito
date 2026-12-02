// SPDX-License-Identifier: MIT OR Apache-2.0
//! Polygons with holes cut into triangles, so a window can fill a copper pour or a pad outline
//! that is not convex. Holes are joined to the outline by a bridge, then the result is ear
//! clipped. Sizes are capped: a polygon that is too big, or has too few points, returns `None`
//! and the caller draws its outline instead.

/// A point in millimetres.
pub type P = (f64, f64);

/// The most vertices (outline plus holes) one polygon may have.
pub const MAX_VERTICES: usize = 10_000;
/// How many outline vertices are tried as the other end of a bridge to a hole.
const BRIDGE_TRIES: usize = 256;

fn cross(o: P, a: P, b: P) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Twice the signed area: positive when the ring runs counter-clockwise.
pub fn area2(ring: &[P]) -> f64 {
    let mut sum = 0.0;
    for (i, a) in ring.iter().enumerate() {
        let b = ring.get((i + 1) % ring.len()).copied().unwrap_or(*a);
        sum += a.0 * b.1 - b.0 * a.1;
    }
    sum
}

/// The ring without consecutive repeats and without a repeated closing point.
fn clean(ring: &[P]) -> Vec<P> {
    let mut out: Vec<P> = Vec::with_capacity(ring.len());
    for p in ring {
        if !(p.0.is_finite() && p.1.is_finite()) {
            return Vec::new();
        }
        if out.last() != Some(p) {
            out.push(*p);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

fn on_segment_strict(a: P, b: P, p: P) -> bool {
    cross(a, b, p).abs() < 1e-12
        && p.0 >= a.0.min(b.0) - 1e-12
        && p.0 <= a.0.max(b.0) + 1e-12
        && p.1 >= a.1.min(b.1) - 1e-12
        && p.1 <= a.1.max(b.1) + 1e-12
}

/// Whether segments `ab` and `cd` touch or cross.
fn segments_meet(a: P, b: P, c: P, d: P) -> bool {
    let d1 = cross(a, b, c);
    let d2 = cross(a, b, d);
    let d3 = cross(c, d, a);
    let d4 = cross(c, d, b);
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    on_segment_strict(a, b, c)
        || on_segment_strict(a, b, d)
        || on_segment_strict(c, d, a)
        || on_segment_strict(c, d, b)
}

/// Whether `p` is inside `ring` (even-odd rule).
pub fn inside(ring: &[P], p: P) -> bool {
    let mut inside = false;
    let mut j = ring.len().wrapping_sub(1);
    for (i, a) in ring.iter().enumerate() {
        let Some(b) = ring.get(j) else {
            break;
        };
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Whether the bridge from `from` to `to` is clear of every edge of `rings` (edges that share one
/// of its ends do not count).
fn bridge_clear(from: P, to: P, rings: &[&[P]]) -> bool {
    for ring in rings {
        for (i, a) in ring.iter().enumerate() {
            let Some(b) = ring.get((i + 1) % ring.len()) else {
                continue;
            };
            if *a == from || *a == to || *b == from || *b == to {
                continue;
            }
            if segments_meet(from, to, *a, *b) {
                return false;
            }
        }
    }
    true
}

/// Join `hole` (clockwise) to `poly` (counter-clockwise) by one bridge. `others` are the holes
/// still to be joined.
fn join_hole(poly: &[P], hole: &[P], others: &[Vec<P>]) -> Option<Vec<P>> {
    // The hole's rightmost point is the natural end of a bridge.
    let (m, mp) = hole
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
    let mut order: Vec<(usize, f64)> = poly
        .iter()
        .enumerate()
        .map(|(i, p)| (i, (p.0 - mp.0).powi(2) + (p.1 - mp.1).powi(2)))
        .collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut rings: Vec<&[P]> = vec![poly, hole];
    rings.extend(others.iter().map(Vec::as_slice));
    for (v, _) in order.into_iter().take(BRIDGE_TRIES) {
        let vp = *poly.get(v)?;
        if !bridge_clear(mp, vp, &rings) {
            continue;
        }
        let mid = ((mp.0 + vp.0) / 2.0, (mp.1 + vp.1) / 2.0);
        if !inside(poly, mid) {
            continue;
        }
        let mut out = Vec::with_capacity(poly.len() + hole.len() + 2);
        out.extend_from_slice(poly.get(..=v)?);
        for k in 0..=hole.len() {
            out.push(*hole.get((m + k) % hole.len())?);
        }
        out.push(vp);
        out.extend_from_slice(poly.get(v + 1..)?);
        return Some(out);
    }
    None
}

/// Cut `outer` (with `holes`) into triangles. `None` when the polygon is degenerate, too big, or
/// a hole cannot be joined to the outline.
pub fn triangulate(outer: &[P], holes: &[Vec<P>]) -> Option<Vec<[P; 3]>> {
    let mut poly = clean(outer);
    let mut holes: Vec<Vec<P>> = holes.iter().map(|h| clean(h)).collect();
    holes.retain(|h| h.len() >= 3);
    if poly.len() < 3 {
        return None;
    }
    let total = poly.len() + holes.iter().map(Vec::len).sum::<usize>();
    if total > MAX_VERTICES {
        return None;
    }
    if area2(&poly) < 0.0 {
        poly.reverse();
    }
    for h in &mut holes {
        if area2(h) > 0.0 {
            h.reverse();
        }
    }
    // Rightmost holes first, so each bridge runs into room the earlier ones did not use up.
    holes.sort_by(|a, b| {
        let max = |h: &Vec<P>| h.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        max(b).total_cmp(&max(a))
    });
    while !holes.is_empty() {
        let hole = holes.remove(0);
        poly = join_hole(&poly, &hole, &holes)?;
    }
    ear_clip(&poly)
}

/// Ear clipping of one weakly simple counter-clockwise ring.
fn ear_clip(ring: &[P]) -> Option<Vec<[P; 3]>> {
    let n = ring.len();
    if n < 3 {
        return None;
    }
    let mut prev: Vec<usize> = (0..n).map(|i| (i + n - 1) % n).collect();
    let mut next: Vec<usize> = (0..n).map(|i| (i + 1) % n).collect();
    let at = |i: usize| ring.get(i).copied();
    let mut convex = vec![false; n];
    let update = |i: usize, prev: &[usize], next: &[usize], convex: &mut Vec<bool>| {
        let (Some(p), Some(c), Some(q)) = (
            prev.get(i).and_then(|k| at(*k)),
            at(i),
            next.get(i).and_then(|k| at(*k)),
        ) else {
            return;
        };
        if let Some(slot) = convex.get_mut(i) {
            *slot = cross(p, c, q) > 0.0;
        }
    };
    for i in 0..n {
        update(i, &prev, &next, &mut convex);
    }
    let mut tris = Vec::with_capacity(n.saturating_sub(2));
    let mut left = n;
    let mut cur = 0usize;
    let mut idle = 0usize;
    while left > 3 {
        let (pi, ni) = (*prev.get(cur)?, *next.get(cur)?);
        let (a, b, c) = (at(pi)?, at(cur)?, at(ni)?);
        let mut ear = *convex.get(cur)?;
        if ear {
            // Any reflex vertex inside the triangle spoils it (one that sits on a bridge copy of
            // a corner does not).
            let mut k = *next.get(ni)?;
            while k != pi {
                if !convex.get(k).copied().unwrap_or(true) {
                    let p = at(k)?;
                    if p != a && p != b && p != c && in_triangle(a, b, c, p) {
                        ear = false;
                        break;
                    }
                }
                k = *next.get(k)?;
            }
        }
        if ear {
            tris.push([a, b, c]);
            *next.get_mut(pi)? = ni;
            *prev.get_mut(ni)? = pi;
            left -= 1;
            update(pi, &prev, &next, &mut convex);
            update(ni, &prev, &next, &mut convex);
            cur = ni;
            idle = 0;
            continue;
        }
        cur = ni;
        idle += 1;
        if idle > left {
            // No ear anywhere: the ring touches itself. Drop the flattest corner and go on, so
            // a pour with a hairline pinch still fills.
            let mut best = (cur, f64::INFINITY);
            let mut k = cur;
            for _ in 0..left {
                let (p, c, q) = (at(*prev.get(k)?)?, at(k)?, at(*next.get(k)?)?);
                let flat = cross(p, c, q).abs();
                if flat < best.1 {
                    best = (k, flat);
                }
                k = *next.get(k)?;
            }
            let (k, _) = best;
            let (pk, nk) = (*prev.get(k)?, *next.get(k)?);
            let tri = [at(pk)?, at(k)?, at(nk)?];
            if cross(tri[0], tri[1], tri[2]) > 0.0 {
                tris.push(tri);
            }
            *next.get_mut(pk)? = nk;
            *prev.get_mut(nk)? = pk;
            left -= 1;
            update(pk, &prev, &next, &mut convex);
            update(nk, &prev, &next, &mut convex);
            cur = nk;
            idle = 0;
        }
    }
    let (a, b, c) = (at(cur)?, at(*next.get(cur)?)?, at(*prev.get(cur)?)?);
    if cross(a, b, c) > 0.0 {
        tris.push([a, b, c]);
    }
    Some(tris)
}

fn in_triangle(a: P, b: P, c: P, p: P) -> bool {
    let d1 = cross(a, b, p);
    let d2 = cross(b, c, p);
    let d3 = cross(c, a, p);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(tris: &[[P; 3]]) -> f64 {
        tris.iter()
            .map(|t| cross(t[0], t[1], t[2]).abs() / 2.0)
            .sum()
    }

    #[test]
    fn a_square_is_two_triangles() {
        let sq = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
        let t = triangulate(&sq, &[]).unwrap_or_default();
        assert_eq!(t.len(), 2);
        assert!((total(&t) - 16.0).abs() < 1e-9);
    }

    #[test]
    fn a_concave_l_keeps_its_area() {
        // An L of area 12 (a 4 by 4 square minus a 2 by 2 corner).
        let l = [
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 2.0),
            (2.0, 2.0),
            (2.0, 4.0),
            (0.0, 4.0),
        ];
        let t = triangulate(&l, &[]).unwrap_or_default();
        assert_eq!(t.len(), 4);
        assert!((total(&t) - 12.0).abs() < 1e-9);
    }

    #[test]
    fn the_order_of_the_ring_does_not_matter() {
        let mut sq = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
        sq.reverse();
        let t = triangulate(&sq, &[]).unwrap_or_default();
        assert!((total(&t) - 16.0).abs() < 1e-9);
    }

    #[test]
    fn a_hole_is_left_empty() {
        let outer = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let hole = vec![(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)];
        let t = triangulate(&outer, &[hole]).unwrap_or_default();
        assert!((total(&t) - 84.0).abs() < 1e-9, "area {}", total(&t));
        // The middle of the hole is covered by no triangle.
        let covered = t.iter().any(|t| in_triangle(t[0], t[1], t[2], (5.0, 5.0)));
        assert!(!covered);
    }

    #[test]
    fn two_holes_are_both_left_empty() {
        let outer = [(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)];
        let a = vec![(2.0, 2.0), (6.0, 2.0), (6.0, 8.0), (2.0, 8.0)];
        let b = vec![(10.0, 2.0), (14.0, 2.0), (14.0, 8.0), (10.0, 8.0)];
        let t = triangulate(&outer, &[a, b]).unwrap_or_default();
        assert!((total(&t) - (200.0 - 24.0 - 24.0)).abs() < 1e-9);
    }

    #[test]
    fn junk_returns_nothing() {
        assert!(triangulate(&[(0.0, 0.0), (1.0, 1.0)], &[]).is_none());
        assert!(triangulate(&[(0.0, 0.0), (f64::NAN, 1.0), (2.0, 2.0)], &[]).is_none());
        let big: Vec<P> = (0..MAX_VERTICES + 1)
            .map(|i| {
                let a = i as f64 / MAX_VERTICES as f64 * std::f64::consts::TAU;
                (a.cos(), a.sin())
            })
            .collect();
        assert!(triangulate(&big, &[]).is_none());
    }

    #[test]
    fn a_circle_of_many_points_fills() {
        let n = 400;
        let ring: Vec<P> = (0..n)
            .map(|i| {
                let a = f64::from(i) / f64::from(n) * std::f64::consts::TAU;
                (5.0 * a.cos(), 5.0 * a.sin())
            })
            .collect();
        let t = triangulate(&ring, &[]).unwrap_or_default();
        assert_eq!(t.len(), n as usize - 2);
        let want = area2(&ring) / 2.0;
        assert!((total(&t) - want).abs() < 1e-6);
    }
}
