// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::field_reassign_with_default
)]
//! Shove: tracks of other nets are moved aside when the walkaround alone finds no way. The rules
//! check is the independent oracle for every result.

mod common;

use circuito_pcb::board::{Board, TrackGeom};
use circuito_pcb::drc::{run_drc, ClearanceTable, Rules, Severity};
use circuito_pcb::geom::Point;
use circuito_pcb::layer::Layer;
use circuito_pcb::shove::{apply, shove, shove_rounds};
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

fn fine() -> WalkOptions {
    WalkOptions {
        tolerance: 500,
        ..WalkOptions::default()
    }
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

fn errors(b: &Board) -> Vec<String> {
    run_drc(b, &rules())
        .unwrap()
        .violations
        .iter()
        .filter(|v| v.severity == Severity::Error)
        .map(|v| v.message.clone())
        .collect()
}

/// A bulkhead of GND tracks across the whole board at x = 25 mm with a gap between y = 24.2 and
/// 25.8 mm, and a track of net B running through the middle of the gap from x = 15 to x = 35 mm.
fn channel() -> (Board, circuito_pcb::board::Id) {
    let mut b = base_board();
    track(
        &mut b,
        GND,
        Layer::FCu,
        W,
        p(25 * MM, 600_000),
        p(25 * MM, 24_200_000),
    );
    track(
        &mut b,
        GND,
        Layer::FCu,
        W,
        p(25 * MM, 25_800_000),
        p(25 * MM, 49_400_000),
    );
    let blocker = track(
        &mut b,
        NB,
        Layer::FCu,
        W,
        p(15 * MM, 25 * MM),
        p(35 * MM, 25 * MM),
    );
    (b, blocker)
}

#[test]
fn the_walkaround_fails_in_the_channel_and_the_shove_makes_room() {
    let (b, blocker) = channel();
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let r = req(p(5 * MM, 25 * MM), p(45 * MM, 25 * MM));
    assert!(walkaround(&b, &rules(), &r, &fine()).is_err());
    let s = shove(&b, &rules(), &r, &fine()).unwrap();
    assert_eq!(s.relaid.len(), 1);
    assert_eq!(s.relaid[0].id, blocker);
    // The moved track keeps both its ends.
    let path = &s.relaid[0].path;
    assert_eq!(path.first(), Some(&p(15 * MM, 25 * MM)));
    assert_eq!(path.last(), Some(&p(35 * MM, 25 * MM)));
    // The new track keeps its ends too.
    assert_eq!(s.path.first(), Some(&r.from));
    assert_eq!(s.path.last(), Some(&r.to));
    let mut done = b.clone();
    let ids = apply(&mut done, &r, &s).unwrap();
    assert!(!ids.is_empty());
    assert!(errors(&done).is_empty(), "{:?}", errors(&done));
    // The blocker was replaced, nothing else was touched.
    assert!(path.len() > 2, "{path:?}");
    assert!(!done.tracks.iter().any(|t| t.net == NB
        && matches!(t.geom, TrackGeom::Segment { start, end }
            if start == p(15 * MM, 25 * MM) && end == p(35 * MM, 25 * MM))));
    assert_eq!(
        done.tracks.iter().filter(|t| t.net == GND).count(),
        2,
        "the walls stay"
    );
}

#[test]
fn the_octilinear_shove_is_clean_too() {
    let (b, _) = channel();
    let r = req(p(5 * MM, 25 * MM), p(45 * MM, 25 * MM));
    let opts = WalkOptions {
        angles: Angles::Octilinear,
        ..fine()
    };
    let s = shove(&b, &rules(), &r, &opts).unwrap();
    let mut done = b.clone();
    apply(&mut done, &r, &s).unwrap();
    assert!(errors(&done).is_empty(), "{:?}", errors(&done));
    assert!(is_octilinear(&s.path), "{:?}", s.path);
}

#[test]
fn nothing_moves_when_the_walkaround_finds_a_way() {
    let mut b = base_board();
    let blocker = track(
        &mut b,
        NB,
        Layer::FCu,
        W,
        p(15 * MM, 25 * MM),
        p(35 * MM, 25 * MM),
    );
    let r = req(p(5 * MM, 25 * MM), p(45 * MM, 25 * MM));
    let s = shove(&b, &rules(), &r, &fine()).unwrap();
    assert!(s.relaid.is_empty());
    assert!(b.tracks.iter().any(|t| t.id == blocker));
}

#[test]
fn a_crossing_track_is_not_pushed_the_long_way_round() {
    let mut b = base_board();
    // A wall of GND tracks the new track cannot go round, and a track of B that crosses the way.
    track(
        &mut b,
        GND,
        Layer::FCu,
        W,
        p(25 * MM, 600_000),
        p(25 * MM, 10 * MM),
    );
    track(
        &mut b,
        GND,
        Layer::FCu,
        W,
        p(25 * MM, 40 * MM),
        p(25 * MM, 49_400_000),
    );
    track(
        &mut b,
        NB,
        Layer::FCu,
        W,
        p(25 * MM, 10 * MM),
        p(25 * MM, 40 * MM),
    );
    let r = req(p(5 * MM, 25 * MM), p(45 * MM, 25 * MM));
    assert!(walkaround(&b, &rules(), &r, &fine()).is_err());
    let e = shove(&b, &rules(), &r, &fine()).unwrap_err();
    assert!(e.to_string().contains("moving"), "{e}");
}

#[test]
fn a_board_with_arcs_and_other_layers_is_left_alone() {
    let (mut b, _) = channel();
    // A track on the back copper is not in the way and is never lifted.
    let back = track(
        &mut b,
        NC,
        Layer::BCu,
        W,
        p(15 * MM, 25 * MM),
        p(35 * MM, 25 * MM),
    );
    let r = req(p(5 * MM, 25 * MM), p(45 * MM, 25 * MM));
    let s = shove(&b, &rules(), &r, &fine()).unwrap();
    assert!(s.relaid.iter().all(|m| m.id != back));
    let mut done = b.clone();
    apply(&mut done, &r, &s).unwrap();
    let kept = done
        .tracks
        .iter()
        .find(|t| t.id == back)
        .map(|t| matches!(t.geom, TrackGeom::Segment { .. }));
    assert_eq!(kept, Some(true));
}

/// A wall of GND tracks at x = 25 mm with a gap from y = 24.05 to 25.95 mm, where three tracks
/// fit 0.5 mm apart (y = 24.5, 25.0 and 25.5). Net B passes at 24.75 and net C at 25.25, each
/// from x = 15 to x = 35 mm, so a third track has no room until both are moved.
fn crowded_channel() -> Board {
    let mut b = base_board();
    let line = |b: &mut Board, net, y: i64, x0: i64, x1: i64| {
        track(b, net, Layer::FCu, W, p(x0, y), p(x1, y));
    };
    track(
        &mut b,
        GND,
        Layer::FCu,
        W,
        p(25 * MM, 600_000),
        p(25 * MM, 24_050_000),
    );
    track(
        &mut b,
        GND,
        Layer::FCu,
        W,
        p(25 * MM, 25_950_000),
        p(25 * MM, 49_400_000),
    );
    line(&mut b, NB, 24_750_000, 15 * MM, 35 * MM);
    line(&mut b, NC, 25_250_000, 15 * MM, 35 * MM);
    b
}

#[test]
fn a_track_that_cannot_be_laid_again_lifts_its_neighbours_too() {
    let b = crowded_channel();
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    // The new track is on the lowest of the three lines.
    let r = req(p(5 * MM, 24_500_000), p(45 * MM, 24_500_000));
    let w = walkaround(&b, &rules(), &r, &fine());
    assert!(w.is_err(), "{w:?}");
    // Without cascade rounds only B moves and C is left where it is: no room for B.
    let e = shove_rounds(&b, &rules(), &r, &fine(), 0).unwrap_err();
    assert!(e.to_string().contains("moving 1"), "{e}");
    let s = shove(&b, &rules(), &r, &fine()).unwrap();
    assert_eq!(s.relaid.len(), 2, "{:?}", s.relaid);
    let mut done = b.clone();
    apply(&mut done, &r, &s).unwrap();
    assert!(errors(&done).is_empty(), "{:?}", errors(&done));
    // Every moved track still joins its own two ends.
    for m in &s.relaid {
        assert_eq!(m.path.first().map(|q| q.x), Some(15 * MM));
        assert_eq!(m.path.last().map(|q| q.x), Some(35 * MM));
    }
}
