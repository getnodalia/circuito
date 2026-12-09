// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::field_reassign_with_default
)]
//! The walkaround path finder: closed forms for a disc in the way, gaps that are too narrow,
//! ends that are not free, and random obstacle fields checked with the rules check as the
//! independent oracle.

mod common;

use circuito_pcb::board::Board;
use circuito_pcb::drc::{run_drc, ClearanceTable, Rules, ViolationCode};
use circuito_pcb::edit;
use circuito_pcb::geom::Point;
use circuito_pcb::layer::Layer;
use circuito_pcb::units::MM;
use circuito_pcb::walkaround::{is_octilinear, walkaround, Angles, WalkOptions, WalkRequest};
use common::*;

const CLR: i64 = 200_000;
const W: i64 = 200_000;

fn rules() -> Rules {
    let mut r = Rules::default();
    r.min_track_width = 100_000;
    r.clearance = ClearanceTable::uniform(CLR);
    r.copper_to_edge = 300_000;
    r.check_dangling = false;
    r
}

fn req(from: Point, to: Point) -> WalkRequest {
    WalkRequest {
        net: NA,
        layer: Layer::FCu,
        width: W,
        from,
        to,
    }
}

fn fine() -> WalkOptions {
    WalkOptions {
        tolerance: 500,
        ..WalkOptions::default()
    }
}

fn length(path: &[Point]) -> f64 {
    path.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt()
        })
        .sum()
}

#[test]
fn an_empty_board_gives_the_straight_segment() {
    let b = base_board();
    let (a, c) = (p(5 * MM, 5 * MM), p(40 * MM, 30 * MM));
    let path = walkaround(&b, &rules(), &req(a, c), &WalkOptions::default()).unwrap();
    assert_eq!(path, vec![a, c]);
}

#[test]
fn a_via_in_the_way_gives_the_tangent_and_arc_length() {
    let mut b = base_board();
    let centre = p(25 * MM, 25 * MM);
    let d = 800_000;
    via(&mut b, NB, centre, d, 400_000);
    let half = 10 * MM;
    let (a, c) = (p(centre.x - half, centre.y), p(centre.x + half, centre.y));
    let path = walkaround(&b, &rules(), &req(a, c), &fine()).unwrap();
    assert!(path.len() >= 3, "{path:?}");
    // The centre line keeps rho = d/2 + clearance + width/2 from the via centre.
    let rho = (d / 2 + CLR + W / 2) as f64;
    let h = half as f64;
    let exact =
        2.0 * (h * h - rho * rho).sqrt() + rho * (std::f64::consts::PI - 2.0 * (rho / h).acos());
    let got = length(&path);
    // Circumscribed polygon: never shorter than the exact path (less 4 nm of rounding), and
    // longer by well under 0.05 %.
    assert!(got >= exact - 4.0, "{got} < {exact}");
    assert!((got - exact) / exact < 5e-4, "{got} vs {exact}");
    // And it passes the rules check.
    let mut routed = b.clone();
    edit::add_route(&mut routed, NA, Layer::FCu, W, &path).unwrap();
    assert_clean(&routed);
}

fn assert_clean(b: &Board) {
    let report = run_drc(b, &rules()).unwrap();
    for code in [
        ViolationCode::ShortCircuit,
        ViolationCode::ClearanceTrackTrack,
        ViolationCode::ClearanceTrackPad,
        ViolationCode::ClearanceTrackVia,
        ViolationCode::TrackWidth,
    ] {
        assert_eq!(report.count(code), 0, "{code:?}: {:?}", report.violations);
    }
}

#[test]
fn copper_of_the_same_net_is_not_an_obstacle() {
    let mut b = base_board();
    via(&mut b, NA, p(25 * MM, 25 * MM), 800_000, 400_000);
    let (a, c) = (p(15 * MM, 25 * MM), p(35 * MM, 25 * MM));
    let path = walkaround(&b, &rules(), &req(a, c), &fine()).unwrap();
    assert_eq!(path, vec![a, c]);
}

/// A wall of vias across the board with one gap.
fn wall(gap: i64) -> Board {
    let mut b = base_board();
    let x = 25 * MM;
    let d = 800_000;
    // Vias from the bottom edge up to y = 25 mm - gap/2 - d/2 and from the top down likewise.
    let mut y = 0;
    let lower_end = 25 * MM - gap / 2 - d / 2;
    while y <= lower_end {
        via(&mut b, NB, p(x, y), d, 400_000);
        y += 600_000;
    }
    via(&mut b, NB, p(x, lower_end), d, 400_000);
    let mut y = 50 * MM;
    let upper_end = 25 * MM + gap / 2 + d / 2;
    while y >= upper_end {
        via(&mut b, NB, p(x, y), d, 400_000);
        y -= 600_000;
    }
    via(&mut b, NB, p(x, upper_end), d, 400_000);
    b
}

#[test]
fn a_gap_wide_enough_is_used_and_a_narrow_one_is_refused() {
    let (a, c) = (p(10 * MM, 25 * MM), p(40 * MM, 25 * MM));
    // The wall's vias are 0.8 mm; the track needs 0.2 mm + 2 x 0.2 mm clearance = 0.6 mm.
    let wide = wall(2 * MM);
    let path = walkaround(&wide, &rules(), &req(a, c), &WalkOptions::default()).unwrap();
    let mut routed = wide.clone();
    edit::add_route(&mut routed, NA, Layer::FCu, W, &path).unwrap();
    assert_clean(&routed);
    let narrow = wall(500_000);
    assert!(walkaround(&narrow, &rules(), &req(a, c), &WalkOptions::default()).is_err());
}

#[test]
fn an_end_inside_the_clearance_of_other_copper_is_refused() {
    let mut b = base_board();
    via(&mut b, NB, p(25 * MM, 25 * MM), 800_000, 400_000);
    let near = p(25 * MM + 600_000, 25 * MM);
    assert!(walkaround(&b, &rules(), &req(near, p(40 * MM, 25 * MM)), &fine()).is_err());
    assert!(walkaround(&b, &rules(), &req(p(40 * MM, 25 * MM), near), &fine()).is_err());
}

#[test]
fn the_board_edge_is_kept_away_from() {
    let b = base_board();
    // Copper to edge 0.3 mm + half the width 0.1 mm = 0.4 mm.
    assert!(walkaround(
        &b,
        &rules(),
        &req(p(300_000, 10 * MM), p(20 * MM, 20 * MM)),
        &fine()
    )
    .is_err());
    assert!(walkaround(
        &b,
        &rules(),
        &req(p(500_000, 10 * MM), p(20 * MM, 20 * MM)),
        &fine()
    )
    .is_ok());
}

#[test]
fn hostile_requests_are_errors_not_panics() {
    let b = base_board();
    let r = rules();
    let o = WalkOptions::default();
    let ok = req(p(5 * MM, 5 * MM), p(20 * MM, 20 * MM));
    for bad in [
        WalkRequest { width: 0, ..ok },
        WalkRequest { width: -5, ..ok },
        WalkRequest {
            width: i64::MAX,
            ..ok
        },
        WalkRequest { to: ok.from, ..ok },
        WalkRequest {
            from: p(i64::MAX, 0),
            ..ok
        },
        WalkRequest {
            to: p(0, i64::MIN),
            ..ok
        },
        WalkRequest {
            layer: Layer::FSilk,
            ..ok
        },
        WalkRequest {
            layer: Layer::InnerCu(9),
            ..ok
        },
    ] {
        assert!(walkaround(&b, &r, &bad, &o).is_err(), "{bad:?}");
    }
    assert!(walkaround(
        &b,
        &r,
        &ok,
        &WalkOptions {
            tolerance: 0,
            ..WalkOptions::default()
        }
    )
    .is_ok());
    let _ = walkaround(
        &b,
        &r,
        &ok,
        &WalkOptions {
            tolerance: i64::MAX,
            ..WalkOptions::default()
        },
    );
    for angles in [Angles::Any, Angles::Octilinear] {
        let o = WalkOptions {
            angles,
            ..WalkOptions::default()
        };
        assert!(walkaround(&b, &r, &WalkRequest { width: 0, ..ok }, &o).is_err());
    }
}

/// A small deterministic generator (xorshift) so the field is reproducible.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo) as u64)) as i64
    }
}

#[test]
fn random_obstacle_fields_give_routes_the_rules_check_accepts() {
    let mut found = 0;
    for seed in 1..=30u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut b = base_board();
        let from = p(4 * MM, rng.range(8 * MM, 42 * MM));
        let to = p(46 * MM, rng.range(8 * MM, 42 * MM));
        for _ in 0..rng.range(5, 25) {
            let at = p(rng.range(6 * MM, 44 * MM), rng.range(3 * MM, 47 * MM));
            let net = if rng.next().is_multiple_of(2) { NB } else { NC };
            if rng.next().is_multiple_of(2) {
                via(&mut b, net, at, rng.range(600_000, 1_400_000), 300_000);
            } else {
                let end = p(
                    at.x + rng.range(-4 * MM, 4 * MM),
                    at.y + rng.range(-4 * MM, 4 * MM),
                );
                track(
                    &mut b,
                    net,
                    Layer::FCu,
                    rng.range(150_000, 600_000),
                    at,
                    end,
                );
            }
        }
        let Ok(path) = walkaround(&b, &rules(), &req(from, to), &fine()) else {
            continue;
        };
        found += 1;
        assert_eq!(path.first(), Some(&from));
        assert_eq!(path.last(), Some(&to));
        let straight = length(&[from, to]);
        assert!(length(&path) >= straight - 1.0, "seed {seed}");
        let mut routed = b.clone();
        let ids = edit::add_route(&mut routed, NA, Layer::FCu, W, &path).unwrap();
        // The obstacles may break the rules among themselves; only what involves the new
        // track counts.
        let report = run_drc(&routed, &rules()).unwrap();
        let mine: Vec<_> = report
            .violations
            .iter()
            .filter(|v| v.objects.iter().any(|o| ids.contains(&o.id)))
            .filter(|v| {
                matches!(
                    v.code,
                    ViolationCode::ShortCircuit
                        | ViolationCode::ClearanceTrackTrack
                        | ViolationCode::ClearanceTrackVia
                        | ViolationCode::ClearanceTrackPad
                )
            })
            .collect();
        assert!(mine.is_empty(), "seed {seed}: {mine:?}");
    }
    assert!(found >= 15, "only {found} of 30 fields had a route");
}

fn octi() -> WalkOptions {
    WalkOptions {
        angles: Angles::Octilinear,
        ..WalkOptions::default()
    }
}

#[test]
fn at_45_degrees_an_empty_board_gives_one_straight_and_one_diagonal_piece() {
    let b = base_board();
    let (a, c) = (p(5 * MM, 5 * MM), p(40 * MM, 30 * MM));
    let path = walkaround(&b, &rules(), &req(a, c), &octi()).unwrap();
    assert_eq!(path.len(), 3, "{path:?}");
    assert!(is_octilinear(&path));
    // 25 mm of diagonal and 10 mm straight.
    let exact = 10.0 * MM as f64 + 25.0 * MM as f64 * std::f64::consts::SQRT_2;
    assert!((length(&path) - exact).abs() < 1.0, "{}", length(&path));
    // Points already on a row, a column or a diagonal stay one segment.
    let path = walkaround(&b, &rules(), &req(a, p(30 * MM, 5 * MM)), &octi()).unwrap();
    assert_eq!(path.len(), 2);
}

#[test]
fn at_45_degrees_a_via_is_gone_round_and_the_rules_check_accepts_it() {
    let mut b = base_board();
    let centre = p(25 * MM, 25 * MM);
    via(&mut b, NB, centre, 800_000, 400_000);
    let (a, c) = (
        p(centre.x - 10 * MM, centre.y),
        p(centre.x + 10 * MM, centre.y),
    );
    let any = walkaround(&b, &rules(), &req(a, c), &WalkOptions::default()).unwrap();
    let path = walkaround(&b, &rules(), &req(a, c), &octi()).unwrap();
    assert!(is_octilinear(&path), "{path:?}");
    assert!(length(&path) >= length(&any) - 4.0);
    assert!(
        length(&path) < length(&any) * 1.04,
        "{} vs {}",
        length(&path),
        length(&any)
    );
    assert!(path.len() <= 6, "few bends: {path:?}");
    let mut routed = b.clone();
    edit::add_route(&mut routed, NA, Layer::FCu, W, &path).unwrap();
    assert_clean(&routed);
}

#[test]
fn at_45_degrees_the_gap_in_a_wall_is_used() {
    let (a, c) = (p(10 * MM, 25 * MM), p(40 * MM, 25 * MM));
    let wide = wall(2 * MM);
    let path = walkaround(&wide, &rules(), &req(a, c), &octi()).unwrap();
    assert!(is_octilinear(&path), "{path:?}");
    let mut routed = wide.clone();
    edit::add_route(&mut routed, NA, Layer::FCu, W, &path).unwrap();
    assert_clean(&routed);
    assert!(walkaround(&wall(500_000), &rules(), &req(a, c), &octi()).is_err());
}

#[test]
fn at_45_degrees_random_obstacle_fields_give_routes_the_rules_check_accepts() {
    let (mut found, mut octilinear) = (0, 0);
    for seed in 1..=30u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut b = base_board();
        let from = p(4 * MM, rng.range(8 * MM, 42 * MM));
        let to = p(46 * MM, rng.range(8 * MM, 42 * MM));
        for _ in 0..rng.range(5, 25) {
            let at = p(rng.range(6 * MM, 44 * MM), rng.range(3 * MM, 47 * MM));
            let net = if rng.next().is_multiple_of(2) { NB } else { NC };
            if rng.next().is_multiple_of(2) {
                via(&mut b, net, at, rng.range(600_000, 1_400_000), 300_000);
            } else {
                let end = p(
                    at.x + rng.range(-4 * MM, 4 * MM),
                    at.y + rng.range(-4 * MM, 4 * MM),
                );
                track(
                    &mut b,
                    net,
                    Layer::FCu,
                    rng.range(150_000, 600_000),
                    at,
                    end,
                );
            }
        }
        let Ok(path) = walkaround(&b, &rules(), &req(from, to), &octi()) else {
            // The same field must have no any-angle route either.
            assert!(walkaround(&b, &rules(), &req(from, to), &WalkOptions::default()).is_err());
            continue;
        };
        found += 1;
        octilinear += usize::from(is_octilinear(&path));
        assert_eq!(path.first(), Some(&from));
        assert_eq!(path.last(), Some(&to));
        let mut routed = b.clone();
        let ids = edit::add_route(&mut routed, NA, Layer::FCu, W, &path).unwrap();
        let report = run_drc(&routed, &rules()).unwrap();
        let mine: Vec<_> = report
            .violations
            .iter()
            .filter(|v| v.objects.iter().any(|o| ids.contains(&o.id)))
            .filter(|v| {
                matches!(
                    v.code,
                    ViolationCode::ShortCircuit
                        | ViolationCode::ClearanceTrackTrack
                        | ViolationCode::ClearanceTrackVia
                        | ViolationCode::ClearanceTrackPad
                )
            })
            .collect();
        assert!(mine.is_empty(), "seed {seed}: {mine:?}");
    }
    assert!(found >= 15, "only {found} of 30 fields had a route");
    assert!(
        octilinear * 10 >= found * 8,
        "{octilinear} of {found} at 45 degrees"
    );
}
