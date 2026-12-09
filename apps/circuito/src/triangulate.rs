// SPDX-License-Identifier: MIT OR Apache-2.0
//! Polygons with holes cut into triangles, so a window can fill a copper pour or a pad outline
//! that is not convex. Holes are joined to the outline by a bridge, then the result is ear
//! clipped. Sizes are capped: a polygon that is too big, or has too few points, returns `None`
//! and the caller draws its outline instead.

/// A point in millimetres.
pub type P = (f64, f64);

/// The most vertices (outline plus holes) one polygon may have.
pub const MAX_VERTICES: usize = 60_000;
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

/// Whether `q` lies inside the corner of the counter-clockwise ring at index `i`.
fn locally_inside(poly: &[P], i: usize, q: P) -> bool {
    let n = poly.len();
    let (Some(p), Some(a), Some(b)) = (
        poly.get(i),
        poly.get((i + n - 1) % n),
        poly.get((i + 1) % n),
    ) else {
        return false;
    };
    let left_of_in = cross(*a, *p, q) > 0.0;
    let left_of_out = cross(*p, *b, q) > 0.0;
    if cross(*a, *p, *b) > 0.0 {
        left_of_in && left_of_out
    } else {
        left_of_in || left_of_out
    }
}

/// The outline vertex a bridge from `mp` should end at: cast a ray to the right, take the edge it
/// leaves the material through, and of the corners inside the triangle that cuts off, the one
/// seen at the smallest angle. Holes are joined rightmost first, so no hole still waiting can be
/// in the ray's way.
fn ray_bridge(poly: &[P], mp: P) -> Option<usize> {
    let n = poly.len();
    let mut hit: Option<(usize, f64)> = None;
    for i in 0..n {
        let (a, b) = (*poly.get(i)?, *poly.get((i + 1) % n)?);
        // The material is to the left of every edge, so the ray leaves it through an edge that
        // climbs; the half-open test counts a corner on the ray once.
        if !(a.1 <= mp.1 && mp.1 < b.1) {
            continue;
        }
        let x = a.0 + (mp.1 - a.1) * (b.0 - a.0) / (b.1 - a.1);
        if x >= mp.0 && hit.is_none_or(|(_, best)| x < best) {
            hit = Some((if a.0 > b.0 { i } else { (i + 1) % n }, x));
        }
    }
    let (mut best, qx) = hit?;
    let end = *poly.get(best)?;
    if end.0 <= mp.0 {
        return Some(best);
    }
    let tri = (mp, (qx, mp.1), end);
    let mut tan_min = f64::INFINITY;
    for (i, p) in poly.iter().enumerate() {
        if i == best || p.0 <= mp.0 || p.0 > end.0 {
            continue;
        }
        if !in_triangle(tri.0, tri.1, tri.2, *p) || !locally_inside(poly, i, mp) {
            continue;
        }
        let tan = (p.1 - mp.1).abs() / (p.0 - mp.0);
        if tan < tan_min {
            tan_min = tan;
            best = i;
        }
    }
    Some(best)
}

/// `poly` with `hole` (starting at its vertex `m`) joined to its vertex `v` by a bridge.
fn splice(poly: &[P], hole: &[P], m: usize, v: usize) -> Option<Vec<P>> {
    let vp = *poly.get(v)?;
    let mut out = Vec::with_capacity(poly.len() + hole.len() + 2);
    out.extend_from_slice(poly.get(..=v)?);
    for k in 0..=hole.len() {
        out.push(*hole.get((m + k) % hole.len())?);
    }
    out.push(vp);
    out.extend_from_slice(poly.get(v + 1..)?);
    Some(out)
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
    let mut rings: Vec<&[P]> = vec![poly, hole];
    rings.extend(others.iter().map(Vec::as_slice));
    let usable = |v: usize| -> Option<bool> {
        let vp = *poly.get(v)?;
        let mid = ((mp.0 + vp.0) / 2.0, (mp.1 + vp.1) / 2.0);
        Some(bridge_clear(mp, vp, &rings) && inside(poly, mid))
    };
    if let Some(v) = ray_bridge(poly, mp) {
        if usable(v) == Some(true) {
            return splice(poly, hole, m, v);
        }
    }
    // The ray found nothing usable (a corner on the ray, a pinch): try the nearest corners.
    let mut order: Vec<(usize, f64)> = poly
        .iter()
        .enumerate()
        .map(|(i, p)| (i, (p.0 - mp.0).powi(2) + (p.1 - mp.1).powi(2)))
        .collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (v, _) in order.into_iter().take(BRIDGE_TRIES) {
        if usable(v) == Some(true) {
            return splice(poly, hole, m, v);
        }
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

/// The reflex corners of a ring, bucketed by position, so an ear test looks only at the corners
/// near its triangle instead of walking the whole ring. Corners only ever turn from reflex to
/// convex as ears are cut, so the buckets are filled once and stale entries are skipped.
struct Grid {
    min: P,
    cell: f64,
    cols: i64,
    rows: i64,
    cells: Vec<Vec<usize>>,
}

impl Grid {
    fn new(ring: &[P], reflex: impl Iterator<Item = usize>) -> Grid {
        let (mut lo, mut hi) = (
            (f64::INFINITY, f64::INFINITY),
            (f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for p in ring {
            lo = (lo.0.min(p.0), lo.1.min(p.1));
            hi = (hi.0.max(p.0), hi.1.max(p.1));
        }
        let span = (hi.0 - lo.0).max(hi.1 - lo.1).max(1e-9);
        let side = (ring.len() as f64).sqrt().ceil().clamp(1.0, 1024.0);
        let cell = span / side;
        let cols = (((hi.0 - lo.0) / cell).floor() as i64 + 1).max(1);
        let rows = (((hi.1 - lo.1) / cell).floor() as i64 + 1).max(1);
        let mut g = Grid {
            min: lo,
            cell,
            cols,
            rows,
            cells: vec![Vec::new(); (cols * rows) as usize],
        };
        for k in reflex {
            if let Some(p) = ring.get(k) {
                let (c, r) = g.at(*p);
                if let Some(slot) = g.cells.get_mut((r * g.cols + c) as usize) {
                    slot.push(k);
                }
            }
        }
        g
    }

    fn at(&self, p: P) -> (i64, i64) {
        let c = (((p.0 - self.min.0) / self.cell).floor() as i64).clamp(0, self.cols - 1);
        let r = (((p.1 - self.min.1) / self.cell).floor() as i64).clamp(0, self.rows - 1);
        (c, r)
    }

    /// Every vertex stored in a bucket the box `a`–`b`–`c` touches.
    fn near(&self, a: P, b: P, c: P, mut each: impl FnMut(usize) -> bool) {
        let lo = (a.0.min(b.0).min(c.0), a.1.min(b.1).min(c.1));
        let hi = (a.0.max(b.0).max(c.0), a.1.max(b.1).max(c.1));
        let ((c0, r0), (c1, r1)) = (self.at(lo), self.at(hi));
        for r in r0..=r1 {
            for col in c0..=c1 {
                if let Some(cell) = self.cells.get((r * self.cols + col) as usize) {
                    for k in cell {
                        if each(*k) {
                            return;
                        }
                    }
                }
            }
        }
    }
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
    let grid = Grid::new(ring, (0..n).filter(|i| convex.get(*i).is_some_and(|v| !*v)));
    let mut gone = vec![false; n];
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
            grid.near(a, b, c, |k| {
                let alive = gone.get(k).is_some_and(|g| !*g);
                let reflex = convex.get(k).is_some_and(|v| !*v);
                if !alive || !reflex {
                    return false;
                }
                let Some(p) = at(k) else { return false };
                if p != a && p != b && p != c && in_triangle(a, b, c, p) {
                    ear = false;
                    return true;
                }
                false
            });
        }
        if ear {
            tris.push([a, b, c]);
            *gone.get_mut(cur)? = true;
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
            *gone.get_mut(k)? = true;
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

    /// A pour round a busy board: tens of holes, every one drawn with hundreds of points. It used
    /// to be refused for having more than 10 000 points, and the board showed its outline only.
    #[test]
    fn a_busy_pour_with_many_round_holes_fills() {
        let circle = |cx: f64, cy: f64, r: f64, n: u32| -> Vec<P> {
            (0..n)
                .map(|i| {
                    let a = f64::from(i) / f64::from(n) * std::f64::consts::TAU;
                    (cx + r * a.cos(), cy + r * a.sin())
                })
                .collect()
        };
        let outer = [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)];
        let mut holes = Vec::new();
        let mut want = 100.0 * 60.0;
        for row in 0..5 {
            for col in 0..8 {
                let h = circle(
                    6.0 + 12.0 * f64::from(col),
                    6.0 + 12.0 * f64::from(row),
                    4.0,
                    400,
                );
                want -= area2(&h).abs() / 2.0;
                holes.push(h);
            }
        }
        assert!(holes.iter().map(Vec::len).sum::<usize>() > 10_000);
        let started = std::time::Instant::now();
        let t = triangulate(&outer, &holes).unwrap_or_default();
        assert!(!t.is_empty(), "the pour was refused");
        assert!((total(&t) - want).abs() < 1e-3, "{} vs {want}", total(&t));
        assert!(started.elapsed().as_secs_f64() < 20.0);
    }

    /// Dense, elongated holes (the clearance round a long track) beside small ones. The corners
    /// nearest a small hole all belong to a neighbour that hides the rest, so a bridge has to be
    /// found by looking along a ray rather than at the closest corners.
    #[test]
    fn holes_crowded_by_dense_neighbours_are_all_joined() {
        // A deterministic scatter, so the test is the same everywhere.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let stadium = |cx: f64, cy: f64, len: f64, r: f64, n: u32| -> Vec<P> {
            // A long hole with a round end at each side, `n` points in all.
            let half = n / 2;
            let mut out = Vec::new();
            for i in 0..=half {
                let a = -std::f64::consts::FRAC_PI_2
                    + std::f64::consts::PI * f64::from(i) / f64::from(half);
                out.push((cx + len / 2.0 + r * a.cos(), cy + r * a.sin()));
            }
            for i in 0..=half {
                let a = std::f64::consts::FRAC_PI_2
                    + std::f64::consts::PI * f64::from(i) / f64::from(half);
                out.push((cx - len / 2.0 + r * a.cos(), cy + r * a.sin()));
            }
            out
        };
        let mut holes: Vec<Vec<P>> = Vec::new();
        let mut want = 200.0 * 120.0;
        for row in 0..6 {
            for col in 0..8 {
                let (cx, cy) = (12.0 + 25.0 * f64::from(col), 10.0 + 20.0 * f64::from(row));
                let h = if rnd() < 0.5 {
                    stadium(cx, cy, 14.0 + 4.0 * rnd(), 1.0, 1200)
                } else {
                    stadium(cx, cy, 0.0, 1.0 + rnd(), 30)
                };
                want -= area2(&h).abs() / 2.0;
                holes.push(h);
            }
        }
        for mirror in [1.0, -1.0] {
            let flip = |r: &[P]| -> Vec<P> { r.iter().map(|p| (p.0, mirror * p.1)).collect() };
            let outer = flip(&[(0.0, 0.0), (200.0, 0.0), (200.0, 120.0), (0.0, 120.0)]);
            let hs: Vec<Vec<P>> = holes.iter().map(|h| flip(h)).collect();
            let t = triangulate(&outer, &hs).unwrap_or_default();
            assert!(!t.is_empty(), "refused (mirror {mirror})");
            assert!((total(&t) - want).abs() < 1e-3, "{} vs {want}", total(&t));
        }
    }
}
