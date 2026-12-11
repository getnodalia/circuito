// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Suggested fixes for findings: each one is applied to a small board and the finding is checked
//! to be gone, and a fix that would make things worse is refused.

mod common;
use circuito_pcb::board::*;
use circuito_pcb::drc::fix::{apply, suggest, Fix};
use circuito_pcb::drc::{run_drc, ViolationCode as C};
use circuito_pcb::layer::{Layer, Side};
use circuito_pcb::units::MM;
use common::*;

fn first(b: &Board, code: C) -> circuito_pcb::drc::Violation {
    run_drc(b, &b.design_rules())
        .unwrap()
        .violations
        .into_iter()
        .find(|v| v.code == code)
        .unwrap_or_else(|| panic!("no {code:?} finding"))
}

fn count(b: &Board, code: C) -> usize {
    run_drc(b, &b.design_rules()).unwrap().count(code)
}

#[test]
fn a_narrow_track_is_widened_to_the_minimum() {
    let mut b = base_board();
    track(
        &mut b,
        NA,
        Layer::FCu,
        100_000,
        p(10 * MM, 10 * MM),
        p(30 * MM, 10 * MM),
    );
    let v = first(&b, C::TrackWidth);
    let fixes = suggest(&b, &v);
    assert!(
        matches!(fixes.first(), Some(Fix::WidenTrack { .. })),
        "{fixes:?}"
    );
    apply(&mut b, &fixes[0]).unwrap();
    assert_eq!(count(&b, C::TrackWidth), 0);
    // applying it again is refused: nothing to widen
    assert!(apply(&mut b, &fixes[0]).is_err());
}

#[test]
fn a_small_via_is_grown_and_one_with_a_thin_ring_gets_a_ring() {
    let mut b = base_board();
    via(&mut b, NA, p(20 * MM, 20 * MM), 400_000, 200_000);
    let v = first(&b, C::ViaDiameter);
    let fix = suggest(&b, &v).into_iter().next().unwrap();
    assert!(matches!(fix, Fix::GrowVia { .. }));
    apply(&mut b, &fix).unwrap();
    assert_eq!(count(&b, C::ViaDiameter), 0);
    // a ring of 0.05 mm: the drill stays, the pad grows to drill + 2 rings
    let mut b = base_board();
    via(&mut b, NA, p(20 * MM, 20 * MM), 700_000, 600_000);
    let v = first(&b, C::ViaAnnularRing);
    let fix = suggest(&b, &v).into_iter().next().unwrap();
    apply(&mut b, &fix).unwrap();
    assert_eq!(count(&b, C::ViaAnnularRing), 0);
}

#[test]
fn a_stub_is_deleted() {
    let mut b = base_board();
    let pads = vec![smd_pad(&mut b, "1", NA, p(0, 0), MM, MM, PadShape::Rect)];
    footprint(&mut b, "U1", p(10 * MM, 10 * MM), Side::Front, pads);
    track(
        &mut b,
        NA,
        Layer::FCu,
        250_000,
        p(10 * MM, 10 * MM),
        p(20 * MM, 10 * MM),
    );
    let v = first(&b, C::TrackDangling);
    let fix = suggest(&b, &v).into_iter().next().unwrap();
    assert!(matches!(fix, Fix::DeleteTrack { .. }));
    apply(&mut b, &fix).unwrap();
    assert!(b.tracks.is_empty());
}

#[test]
fn a_track_too_close_to_a_pad_is_laid_again_round_it() {
    let mut b = base_board();
    // a pad of net B 0.2 mm off the line of a net A track: a gap of 0.075 mm, under the 0.1524 mm rule
    let pads = vec![smd_pad(&mut b, "1", NB, p(0, 0), MM, MM, PadShape::Rect)];
    footprint(
        &mut b,
        "U1",
        p(25 * MM, 10 * MM + 700_000),
        Side::Front,
        pads,
    );
    track(
        &mut b,
        NA,
        Layer::FCu,
        250_000,
        p(10 * MM, 10 * MM),
        p(40 * MM, 10 * MM),
    );
    assert!(count(&b, C::ClearanceTrackPad) > 0);
    let v = first(&b, C::ClearanceTrackPad);
    let fixes = suggest(&b, &v);
    assert!(
        fixes.iter().any(|f| matches!(f, Fix::Reroute { .. })),
        "{fixes:?}"
    );
    let reroute = fixes
        .iter()
        .find(|f| matches!(f, Fix::Reroute { .. }))
        .unwrap();
    apply(&mut b, reroute).unwrap();
    assert_eq!(count(&b, C::ClearanceTrackPad), 0);
    assert!(b.tracks.len() > 1, "the track now has bends");
}

#[test]
fn lowering_a_rule_is_offered_last_flagged_and_stored_on_the_board() {
    let mut b = base_board();
    let pads = vec![smd_pad(&mut b, "1", NB, p(0, 0), MM, MM, PadShape::Rect)];
    footprint(
        &mut b,
        "U1",
        p(25 * MM, 10 * MM + 700_000),
        Side::Front,
        pads,
    );
    track(
        &mut b,
        NA,
        Layer::FCu,
        250_000,
        p(10 * MM, 10 * MM),
        p(40 * MM, 10 * MM),
    );
    let v = first(&b, C::ClearanceTrackPad);
    let fixes = suggest(&b, &v);
    let last = fixes.last().unwrap();
    assert!(last.weakens_rules(), "{fixes:?}");
    assert!(fixes[..fixes.len() - 1].iter().all(|f| !f.weakens_rules()));
    assert!(b.rules.is_none());
    apply(&mut b, last).unwrap();
    assert!(b.rules.is_some());
    assert_eq!(count(&b, C::ClearanceTrackPad), 0);
    // the board with its own rules survives a trip through JSON
    let text = serde_json::to_string(&b).unwrap();
    let back: Board = serde_json::from_str(&text).unwrap();
    assert_eq!(back, b);
}

#[test]
fn rules_a_board_cannot_hold_are_refused() {
    let mut b = base_board();
    let mut r = b.design_rules();
    r.min_track_width = -1;
    b.rules = Some(r);
    assert!(b.validate().is_err());
}

#[test]
fn a_fix_for_an_object_that_is_gone_changes_nothing() {
    let mut b = base_board();
    track(
        &mut b,
        NA,
        Layer::FCu,
        100_000,
        p(10 * MM, 10 * MM),
        p(30 * MM, 10 * MM),
    );
    let before = b.clone();
    assert!(apply(
        &mut b,
        &Fix::WidenTrack {
            track: Id(999_999),
            to: 300_000
        }
    )
    .is_err());
    assert!(apply(&mut b, &Fix::Reroute { track: Id(999_999) }).is_err());
    assert_eq!(b, before);
}

#[test]
fn every_rule_is_listed_once_and_its_code_parses_back() {
    use std::collections::HashSet;
    let mut seen = HashSet::new();
    for c in C::ALL {
        assert!(seen.insert(c.as_str()), "{} twice", c.as_str());
        assert_eq!(C::parse(c.as_str()), Some(c));
    }
    assert_eq!(C::parse("not.a.rule"), None);
    // a rule added to the enum but not to ALL leaves a gap in the editor: the match below stops
    // compiling when a variant is added, which is the reminder
    for c in C::ALL {
        let _ = match c {
            C::TrackWidth
            | C::ClearanceTrackTrack
            | C::ClearanceTrackPad
            | C::ClearanceTrackVia
            | C::ClearancePadPad
            | C::ClearancePadVia
            | C::ClearanceViaVia
            | C::ClearanceZoneCopper
            | C::ShortCircuit
            | C::Unconnected
            | C::TrackDangling
            | C::TrackAcuteAngle
            | C::ViaDiameter
            | C::ViaAnnularRing
            | C::PadAnnularRing
            | C::DrillMin
            | C::HoleToHole
            | C::SilkOverPad
            | C::SilkWidth
            | C::MaskBridge
            | C::MaskSliver
            | C::CourtyardOverlap
            | C::EdgeClearance
            | C::EdgeOutside
            | C::OutlineMissing
            | C::KeepoutTrack
            | C::KeepoutVia
            | C::KeepoutPad
            | C::KeepoutZone
            | C::ZoneUnfilled
            | C::ProfileLayers
            | C::ProfileViaType => 0,
        };
    }
}
