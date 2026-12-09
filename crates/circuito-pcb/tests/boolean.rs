// SPDX-License-Identifier: MIT OR Apache-2.0
//! The polygon boolean against independent oracles: exact areas by coordinate compression for
//! rectangle sets, the closed-form area of two overlapping circles, and point sampling against the
//! input polygons for random star-shaped polygons.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use circuito_pcb::geom::boolean::{combine, Op};
use circuito_pcb::geom::{Loc, Point, Region};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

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

fn keeps(op: Op, a: bool, b: bool) -> bool {
    match op {
        Op::Union => a || b,
        Op::Intersection => a && b,
        Op::Difference => a && !b,
        Op::Xor => a != b,
    }
}

/// Exact area of `op` over two sets of axis-aligned rectangles, by coordinate compression.
fn grid_area(a: &[(i64, i64, i64, i64)], b: &[(i64, i64, i64, i64)], op: Op) -> i128 {
    let mut xs: Vec<i64> = a.iter().chain(b).flat_map(|r| [r.0, r.2]).collect();
    let mut ys: Vec<i64> = a.iter().chain(b).flat_map(|r| [r.1, r.3]).collect();
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let mut total = 0i128;
    for wx in xs.windows(2) {
        for wy in ys.windows(2) {
            let inside = |set: &[(i64, i64, i64, i64)]| {
                set.iter()
                    .any(|r| r.0 <= wx[0] && wx[1] <= r.2 && r.1 <= wy[0] && wy[1] <= r.3)
            };
            if keeps(op, inside(a), inside(b)) {
                total += (wx[1] - wx[0]) as i128 * (wy[1] - wy[0]) as i128;
            }
        }
    }
    total
}

#[test]
fn random_rectangle_sets_match_exact_grid_areas() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for round in 0..300 {
        let mk = |rng: &mut Rng, n: usize| -> Vec<(i64, i64, i64, i64)> {
            (0..n)
                .map(|_| {
                    let x0 = rng.range(0, 60);
                    let y0 = rng.range(0, 60);
                    (x0, y0, x0 + rng.range(1, 30), y0 + rng.range(1, 30))
                })
                .collect()
        };
        let na = rng.range(1, 6) as usize;
        let nb = rng.range(1, 6) as usize;
        let ra = mk(&mut rng, na);
        let rb = mk(&mut rng, nb);
        let sa: Vec<Region> = ra.iter().map(|r| rect(r.0, r.1, r.2, r.3)).collect();
        let sb: Vec<Region> = rb.iter().map(|r| rect(r.0, r.1, r.2, r.3)).collect();
        for op in [Op::Union, Op::Intersection, Op::Difference, Op::Xor] {
            let got = combine(&sa, &sb, op).unwrap();
            for r in &got {
                r.validate("result").unwrap();
            }
            assert_eq!(area(&got), grid_area(&ra, &rb, op), "round {round} {op:?}");
        }
    }
}

#[test]
fn two_circles_match_the_lens_formula() {
    // Polygons inscribed in circles of radius R: compare with the same polygons' exact lens area is
    // not closed form, so use many sides and compare with the analytic lens within the sagitta
    // error of the polygons.
    let r = 1_000_000.0_f64;
    let n = 720;
    let circle = |cx: f64, cy: f64| {
        let ring: Vec<Point> = (0..n)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / n as f64;
                Point::new(
                    (cx + r * t.cos()).round() as i64,
                    (cy + r * t.sin()).round() as i64,
                )
            })
            .collect();
        Region::polygon(ring).unwrap()
    };
    for d in [200_000.0, 800_000.0, 1_500_000.0, 1_999_000.0] {
        let a = [circle(0.0, 0.0)];
        let b = [circle(d, 0.0)];
        let lens = 2.0 * r * r * (d / (2.0 * r)).acos() - 0.5 * d * (4.0 * r * r - d * d).sqrt();
        let inter = area(&combine(&a, &b, Op::Intersection).unwrap()) as f64;
        // The polygon is inside the circle by at most r(1 - cos(pi/n)) ~ 9.7e-6 * r.
        let tol =
            2.0 * std::f64::consts::TAU * r * r * (std::f64::consts::PI / n as f64).powi(2) * 0.5
                + 1.0;
        let perimeter_err = 2.0 * (std::f64::consts::PI * r) * r * 1e-5;
        assert!(
            (inter - lens).abs() < tol.max(perimeter_err),
            "d = {d}: {inter} vs {lens}"
        );
        let uni = area(&combine(&a, &b, Op::Union).unwrap()) as f64;
        let disc = std::f64::consts::PI * r * r;
        assert!((uni - (2.0 * disc - lens)).abs() < 4.0 * tol.max(perimeter_err));
    }
}

fn star(rng: &mut Rng, cx: i64, cy: i64, rmin: f64, rmax: f64) -> Vec<Point> {
    let n = rng.range(5, 40) as usize;
    let mut pts: Vec<Point> = (0..n)
        .map(|k| {
            let t = std::f64::consts::TAU * (k as f64 + 0.8 * rng.unit()) / n as f64;
            let rad = rmin + (rmax - rmin) * rng.unit();
            Point::new(cx + (rad * t.cos()) as i64, cy + (rad * t.sin()) as i64)
        })
        .collect();
    pts.dedup();
    pts
}

fn sample_is_clear(regions: &[Region], p: (f64, f64)) -> bool {
    // Farther than 4 nm from every edge, so rounding of crossings cannot flip the answer.
    regions.iter().all(|r| {
        r.edges().all(|(a, b)| {
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let (dx, dy) = (bx - ax, by - ay);
            let l2 = dx * dx + dy * dy;
            let t = if l2 == 0.0 {
                0.0
            } else {
                (((p.0 - ax) * dx + (p.1 - ay) * dy) / l2).clamp(0.0, 1.0)
            };
            let (qx, qy) = (ax + t * dx, ay + t * dy);
            ((p.0 - qx).powi(2) + (p.1 - qy).powi(2)).sqrt() > 4.0
        })
    })
}

fn inside(regions: &[Region], p: Point) -> bool {
    regions.iter().any(|r| r.locate(p) == Loc::Inside)
}

#[test]
fn random_polygons_agree_with_point_sampling() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let mut checked = 0usize;
    for round in 0..250 {
        let make = |rng: &mut Rng, k: usize| -> Vec<Region> {
            let mut v = Vec::new();
            for _ in 0..k {
                let cx = rng.range(-300_000, 300_000);
                let cy = rng.range(-300_000, 300_000);
                let outer = star(rng, cx, cy, 80_000.0, 400_000.0);
                if let Ok(reg) = Region::polygon(outer) {
                    // Sometimes cut a small hole near the centre.
                    if rng.next().is_multiple_of(3) {
                        let hole = star(rng, cx, cy, 10_000.0, 60_000.0);
                        if let Ok(h) = Region::new(reg.outer.clone(), vec![hole]) {
                            v.push(h);
                            continue;
                        }
                    }
                    v.push(reg);
                }
            }
            v
        };
        let a = make(&mut rng, 1 + (round % 3));
        let b = make(&mut rng, 1 + (round % 2));
        for op in [Op::Union, Op::Intersection, Op::Difference, Op::Xor] {
            let got = combine(&a, &b, op).unwrap();
            for r in &got {
                r.validate("result").unwrap();
            }
            for _ in 0..120 {
                let p = (
                    rng.range(-800_000, 800_000) as f64 + 0.37,
                    rng.range(-800_000, 800_000) as f64 + 0.61,
                );
                if !sample_is_clear(&a, p) || !sample_is_clear(&b, p) || !sample_is_clear(&got, p) {
                    continue;
                }
                let pt = Point::new(p.0 as i64, p.1 as i64);
                // The sample is 0.4..0.6 nm off the integer point, well inside the 4 nm margin.
                let want = keeps(op, inside(&a, pt), inside(&b, pt));
                assert_eq!(inside(&got, pt), want, "round {round} {op:?} at {pt:?}");
                checked += 1;
            }
        }
    }
    assert!(checked > 10_000, "only {checked} samples were usable");
}

#[test]
fn idempotence_and_inverse_identities() {
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..80 {
        let cx = rng.range(-100_000, 100_000);
        let a = [Region::polygon(star(&mut rng, cx, 0, 100_000.0, 500_000.0)).unwrap()];
        let b = [Region::polygon(star(&mut rng, 0, cx, 100_000.0, 500_000.0)).unwrap()];
        // A ∪ A = A, A − A = ∅, (A − B) ∪ (A ∩ B) has the area of A.
        assert_eq!(area(&combine(&a, &a, Op::Union).unwrap()), area(&a));
        assert!(combine(&a, &a, Op::Difference).unwrap().is_empty());
        let d = combine(&a, &b, Op::Difference).unwrap();
        let i = combine(&a, &b, Op::Intersection).unwrap();
        // Each rounded crossing moves an edge by at most 0.71 nm; edges are up to ~1e6 nm long,
        // so a few dozen crossings stay below 1e8 nm² on areas of ~1e12 nm².
        let slack = 100_000_000;
        assert!((area(&d) + area(&i) - area(&a)).abs() <= slack);
        let u = combine(&a, &b, Op::Union).unwrap();
        assert!((area(&u) + area(&i) - area(&a) - area(&b)).abs() <= slack);
    }
}

/// Winding number of `rings` around the point `(px2, py2) / 2`, exact (no tie is possible when
/// `px2` and `py2` are odd and all vertices are even).
fn winding(rings: &[Vec<Point>], px2: i64, py2: i64) -> i32 {
    let mut w = 0;
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let (ax, ay, bx, by) = (2 * a.x, 2 * a.y, 2 * b.x, 2 * b.y);
            let side =
                (bx - ax) as i128 * (py2 - ay) as i128 - (by - ay) as i128 * (px2 - ax) as i128;
            if ay <= py2 {
                if by > py2 && side > 0 {
                    w += 1;
                }
            } else if by <= py2 && side < 0 {
                w -= 1;
            }
        }
    }
    w
}

#[test]
fn random_degenerate_rings_never_fail_and_match_the_winding_oracle() {
    use circuito_pcb::geom::boolean::{combine_rings, oriented_rings};
    let mut rng = Rng(0x0BAD_C0FF_EE12_3457);
    let mut compared = 0usize;
    for round in 0..400 {
        // Vertices on a coarse grid make shared vertices, collinear edges and overlaps common;
        // self-intersecting rings are allowed (nonzero rule).
        let ring_set = |rng: &mut Rng| -> Vec<Vec<Point>> {
            (0..rng.range(1, 3))
                .map(|_| {
                    (0..rng.range(3, 8))
                        .map(|_| Point::new(rng.range(0, 8) * 1000, rng.range(0, 8) * 1000))
                        .collect()
                })
                .collect()
        };
        let a = ring_set(&mut rng);
        let b = ring_set(&mut rng);
        for op in [Op::Union, Op::Intersection, Op::Difference, Op::Xor] {
            let got =
                combine_rings(&a, &b, op).unwrap_or_else(|e| panic!("round {round} {op:?}: {e}"));
            for r in &got {
                r.validate("result").unwrap();
            }
            let result_rings = oriented_rings(&got);
            for _ in 0..60 {
                let (px2, py2) = (rng.range(0, 8000) * 2 + 1, rng.range(0, 8000) * 2 + 1);
                // Stay 4 nm away from every input edge (rounding moves crossings by < 1 nm).
                let near = a.iter().chain(b.iter()).any(|ring| {
                    (0..ring.len()).any(|i| {
                        let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                        let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                        let l2 = dx * dx + dy * dy;
                        let (fx, fy) =
                            (px2 as f64 / 2.0 - p.x as f64, py2 as f64 / 2.0 - p.y as f64);
                        let t = if l2 == 0.0 {
                            0.0
                        } else {
                            ((fx * dx + fy * dy) / l2).clamp(0.0, 1.0)
                        };
                        ((fx - t * dx).powi(2) + (fy - t * dy).powi(2)).sqrt() < 4.0
                    })
                });
                if near {
                    continue;
                }
                let want = keeps(op, winding(&a, px2, py2) != 0, winding(&b, px2, py2) != 0);
                assert_eq!(
                    winding(&result_rings, px2, py2) != 0,
                    want,
                    "round {round} {op:?} at ({px2},{py2})/2"
                );
                compared += 1;
            }
        }
    }
    assert!(compared > 20_000, "only {compared} comparisons");
}
