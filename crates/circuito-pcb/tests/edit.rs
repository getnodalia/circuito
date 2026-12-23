// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The editing steps: what they change, what they refuse, and that routing by hand with them
//! completes a net as the design rules check sees it.

mod common;

use circuito_pcb::board::{Board, Id, PadShape, TrackGeom};
use circuito_pcb::drc::{run_drc, CapabilityProfile, ViolationCode};
use circuito_pcb::edit::{self, Target};
use circuito_pcb::geom::Point;
use circuito_pcb::layer::{Layer, Side};
use circuito_pcb::transform::pad_center;
use circuito_pcb::units::MM;
use common::*;

/// Two resistors, 10 mm apart, whose pads 2 and 1 are on net A.
fn two_parts() -> (Board, Id, Id) {
    let mut b = base_board();
    let p1 = vec![
        pad_at(&mut b, "1", GND, p(-MM, 0), MM, MM, PadShape::Rect),
        pad_at(&mut b, "2", NA, p(MM, 0), MM, MM, PadShape::Rect),
    ];
    let a = footprint(&mut b, "R1", p(10 * MM, 20 * MM), Side::Front, p1);
    let p2 = vec![
        pad_at(&mut b, "1", NA, p(-MM, 0), MM, MM, PadShape::Rect),
        pad_at(&mut b, "2", GND, p(MM, 0), MM, MM, PadShape::Rect),
    ];
    let c = footprint(&mut b, "R2", p(20 * MM, 20 * MM), Side::Front, p2);
    (b, a, c)
}

/// How many islands of net `name` the rules check finds apart from the main one.
fn open_ends(b: &Board, name: &str) -> usize {
    let rules = CapabilityProfile::generic_2layer().rules();
    run_drc(b, &rules)
        .unwrap()
        .violations
        .iter()
        .filter(|v| v.code == ViolationCode::Unconnected && v.net.as_deref() == Some(name))
        .count()
}

#[test]
fn moving_a_footprint_takes_its_pads_along() {
    let (mut b, a, _) = two_parts();
    let before = pad_center(b.footprint(a).unwrap(), &b.footprint(a).unwrap().pads[1]).unwrap();
    edit::move_footprint(&mut b, a, p(15 * MM, 25 * MM)).unwrap();
    let after = pad_center(b.footprint(a).unwrap(), &b.footprint(a).unwrap().pads[1]).unwrap();
    assert_eq!((after.x - before.x, after.y - before.y), (5 * MM, 5 * MM));
    b.validate().unwrap();
}

#[test]
fn a_footprint_that_is_not_there_or_a_point_out_of_range_is_refused() {
    let (mut b, a, _) = two_parts();
    let copy = b.clone();
    assert!(edit::move_footprint(&mut b, Id(9_999), p(0, 0)).is_err());
    assert!(edit::move_footprint(&mut b, a, p(i64::MAX, 0)).is_err());
    assert_eq!(b, copy, "a refused edit changes nothing");
}

#[test]
fn four_quarter_turns_come_back_and_the_angle_stays_in_range() {
    let (mut b, a, _) = two_parts();
    let start = b.footprint(a).unwrap().clone();
    for _ in 0..4 {
        edit::rotate_footprint(&mut b, a, 90_000).unwrap();
        let r = b.footprint(a).unwrap().rotation;
        assert!((0..360_000).contains(&r));
    }
    assert_eq!(b.footprint(a).unwrap(), &start);
    edit::rotate_footprint(&mut b, a, -90_000).unwrap();
    assert_eq!(b.footprint(a).unwrap().rotation, 270_000);
    // The pad that was on the right is now below the origin (a quarter turn counter-clockwise
    // would put it above; three of them put it below).
    let pad = &b.footprint(a).unwrap().pads[1];
    let c = pad_center(b.footprint(a).unwrap(), pad).unwrap();
    assert_eq!(c, p(10 * MM, 19 * MM));
}

#[test]
fn removing_takes_exactly_the_thing_and_a_second_time_is_an_error() {
    let (mut b, a, _) = two_parts();
    let t = edit::add_track(&mut b, NA, Layer::FCu, 250_000, p(0, 0), p(MM, 0)).unwrap();
    let v = edit::add_via(&mut b, NA, p(5 * MM, 5 * MM), 800_000, 400_000).unwrap();
    edit::remove(&mut b, Target::Track(t)).unwrap();
    edit::remove(&mut b, Target::Via(v)).unwrap();
    edit::remove(&mut b, Target::Footprint(a)).unwrap();
    assert!(b.tracks.is_empty() && b.vias.is_empty() && b.footprints.len() == 1);
    assert!(edit::remove(&mut b, Target::Track(t)).is_err());
    b.validate().unwrap();
}

#[test]
fn tracks_and_vias_are_checked_before_they_are_added() {
    let (mut b, _, _) = two_parts();
    let copy = b.clone();
    let line = |b: &mut Board, layer, width, a, c| edit::add_track(b, NA, layer, width, a, c);
    assert!(
        line(&mut b, Layer::FCu, 0, p(0, 0), p(1, 0)).is_err(),
        "no width"
    );
    assert!(
        line(&mut b, Layer::FCu, 250_000, p(1, 1), p(1, 1)).is_err(),
        "no length"
    );
    assert!(
        line(&mut b, Layer::FSilk, 250_000, p(0, 0), p(1, 0)).is_err(),
        "not copper"
    );
    assert!(
        line(&mut b, Layer::InnerCu(1), 250_000, p(0, 0), p(1, 0)).is_err(),
        "2 layers"
    );
    assert!(
        line(&mut b, Layer::FCu, 250_000, p(0, 0), p(i64::MAX, 0)).is_err(),
        "range"
    );
    assert!(edit::add_track(
        &mut b,
        Some(circuito_pcb::board::NetId(99)),
        Layer::FCu,
        1,
        p(0, 0),
        p(1, 0)
    )
    .is_err());
    assert!(
        edit::add_via(&mut b, NA, p(0, 0), 400_000, 400_000).is_err(),
        "drill = pad"
    );
    assert!(
        edit::add_via(&mut b, NA, p(0, 0), 400_000, 0).is_err(),
        "no drill"
    );
    assert_eq!(b, copy);
}

#[test]
fn a_route_is_all_or_nothing_and_skips_repeated_points() {
    let (mut b, _, _) = two_parts();
    let pts = [p(0, 0), p(MM, 0), p(MM, 0), p(MM, MM)];
    let ids = edit::add_route(&mut b, NA, Layer::FCu, 250_000, &pts).unwrap();
    assert_eq!(ids.len(), 2);
    let copy = b.clone();
    // The third point is out of range: nothing of the first leg stays.
    let bad = [p(0, 0), p(MM, 0), p(i64::MAX, 0)];
    assert!(edit::add_route(&mut b, NA, Layer::FCu, 250_000, &bad).is_err());
    assert_eq!(b, copy);
    assert!(edit::add_route(&mut b, NA, Layer::FCu, 250_000, &[p(0, 0), p(0, 0)]).is_err());
    assert!(edit::add_route(&mut b, NA, Layer::FCu, 250_000, &[]).is_err());
    let mut seen = std::collections::HashSet::new();
    assert!(b.tracks.iter().all(|t| seen.insert(t.id)), "ids are unique");
}

#[test]
fn snapping_rounds_to_the_nearest_grid_point_both_sides_of_zero() {
    let g = 100_000;
    assert_eq!(edit::snap(p(149_999, -149_999), g), p(100_000, -100_000));
    assert_eq!(edit::snap(p(150_000, -150_000), g), p(200_000, -200_000));
    assert_eq!(edit::snap(p(0, 49_999), g), p(0, 0));
    assert_eq!(edit::snap(p(7, 7), 0), p(7, 7), "no grid, no change");
    assert_eq!(edit::snap(p(i64::MAX, i64::MIN), g).x % g, 0);
}

#[test]
fn the_anchor_under_a_pad_is_its_centre_and_its_net_wherever_inside_you_click() {
    let (b, a, _) = two_parts();
    let fp = b.footprint(a).unwrap();
    let centre = pad_center(fp, &fp.pads[1]).unwrap();
    let off = Point::new(centre.x + 300_000, centre.y - 200_000);
    let hit = edit::anchor_at(&b, off, Layer::FCu, 10_000).unwrap();
    assert_eq!((hit.at, hit.net), (centre, NA));
    assert!(edit::anchor_at(&b, p(40 * MM, 40 * MM), Layer::FCu, 10_000).is_none());
    assert!(
        edit::anchor_at(&b, off, Layer::BCu, 10_000).is_none(),
        "an SMD pad on the front is not copper on the back"
    );
}

#[test]
fn the_anchor_on_a_track_is_its_end_near_the_end_and_the_click_in_the_middle() {
    let (mut b, _, _) = two_parts();
    edit::add_track(
        &mut b,
        NB,
        Layer::FCu,
        250_000,
        p(30 * MM, 30 * MM),
        p(40 * MM, 30 * MM),
    )
    .unwrap();
    let near_end = edit::anchor_at(&b, p(40 * MM - 50_000, 30 * MM), Layer::FCu, 10_000).unwrap();
    assert_eq!((near_end.at, near_end.net), (p(40 * MM, 30 * MM), NB));
    let middle = p(35 * MM, 30 * MM + 100_000);
    assert_eq!(
        edit::anchor_at(&b, middle, Layer::FCu, 10_000).unwrap().at,
        middle
    );
}

#[test]
fn a_via_is_copper_on_both_layers_and_is_found_from_either() {
    let (mut b, _, _) = two_parts();
    edit::add_via(&mut b, NC, p(35 * MM, 35 * MM), 800_000, 400_000).unwrap();
    for layer in [Layer::FCu, Layer::BCu] {
        let hit = edit::anchor_at(&b, p(35 * MM + 100_000, 35 * MM), layer, 10_000).unwrap();
        assert_eq!((hit.at, hit.net), (p(35 * MM, 35 * MM), NC));
    }
}

#[test]
fn routing_by_hand_completes_the_net_the_rules_check_was_missing() {
    let (mut b, a, c) = two_parts();
    // Lift R2 so the route needs a corner.
    edit::move_footprint(&mut b, c, p(20 * MM, 25 * MM)).unwrap();
    assert_eq!(open_ends(&b, "A"), 1, "net A is open between R1.2 and R2.1");
    let from = pad_center(b.footprint(a).unwrap(), &b.footprint(a).unwrap().pads[1]).unwrap();
    let to = pad_center(b.footprint(c).unwrap(), &b.footprint(c).unwrap().pads[0]).unwrap();
    let start = edit::anchor_at(&b, from, Layer::FCu, 10_000).unwrap();
    let end = edit::anchor_at(&b, to, Layer::FCu, 10_000).unwrap();
    assert_eq!(start.net, end.net);
    let width = edit::track_width_for(&b, start.net);
    let corner = p(end.at.x, start.at.y);
    let ids = edit::add_route(
        &mut b,
        start.net,
        Layer::FCu,
        width,
        &[start.at, corner, end.at],
    )
    .unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(open_ends(&b, "A"), 0, "the copper now joins them");
    assert!(matches!(b.tracks[0].geom, TrackGeom::Segment { .. }));
    // A route that stops short of the second pad is not a connection.
    edit::remove(&mut b, Target::Track(ids[1])).unwrap();
    assert_eq!(open_ends(&b, "A"), 1);
}

#[test]
fn a_layer_change_through_a_via_joins_copper_on_both_sides() {
    let mut b = base_board();
    let p1 = vec![pad_at(&mut b, "1", NA, p(0, 0), MM, MM, PadShape::Rect)];
    let a = footprint(&mut b, "R1", p(10 * MM, 20 * MM), Side::Front, p1);
    let p2 = vec![th_pad(&mut b, "1", NA, p(0, 0), 1_600_000, 800_000)];
    let c = footprint(&mut b, "J1", p(20 * MM, 20 * MM), Side::Front, p2);
    let from = pad_center(b.footprint(a).unwrap(), &b.footprint(a).unwrap().pads[0]).unwrap();
    let to = pad_center(b.footprint(c).unwrap(), &b.footprint(c).unwrap().pads[0]).unwrap();
    let mid = p(15 * MM, 20 * MM);
    assert_eq!(open_ends(&b, "A"), 1);
    edit::add_track(&mut b, NA, Layer::FCu, 250_000, from, mid).unwrap();
    assert_eq!(open_ends(&b, "A"), 1, "half way is not there yet");
    // The back track alone does not touch the via yet: the via is what joins the two layers.
    edit::add_track(&mut b, NA, Layer::BCu, 250_000, mid, to).unwrap();
    assert_eq!(
        open_ends(&b, "A"),
        1,
        "without a via the two layers are separate"
    );
    edit::add_via(&mut b, NA, mid, 800_000, 400_000).unwrap();
    assert_eq!(
        open_ends(&b, "A"),
        0,
        "front copper, via, back copper, through-hole pad"
    );
}

#[test]
fn class_sizes_win_and_the_fallbacks_fill_the_gaps() {
    let (b, _, _) = two_parts();
    assert_eq!(edit::track_width_for(&b, NA), edit::FALLBACK_TRACK_WIDTH);
    let (d, drill) = edit::via_size_for(&b, NA);
    assert!(drill > 0 && drill < d);
    let mut b = b;
    b.net_classes.push(circuito_pcb::board::NetClass {
        name: "Power".into(),
        clearance: None,
        track_width: Some(600_000),
        min_track_width: None,
        via_diameter: Some(1_000_000),
        via_drill: Some(500_000),
        min_via_diameter: None,
        min_via_drill: None,
        diff_pair: None,
    });
    b.nets[3].class = "Power".into();
    assert_eq!(edit::track_width_for(&b, GND), 600_000);
    assert_eq!(edit::via_size_for(&b, GND), (1_000_000, 500_000));
    assert_eq!(edit::track_width_for(&b, None), edit::FALLBACK_TRACK_WIDTH);
}

#[test]
fn picking_prefers_vias_then_the_footprint_under_the_pad_then_tracks() {
    let (mut b, a, _) = two_parts();
    let fp = b.footprint(a).unwrap();
    let on_pad = pad_center(fp, &fp.pads[0]).unwrap();
    assert_eq!(
        edit::pick(&b, on_pad, Layer::FCu, 10_000),
        Some(Target::Footprint(a))
    );
    let away = p(on_pad.x, on_pad.y + 5 * MM);
    let t = edit::add_track(
        &mut b,
        NA,
        Layer::FCu,
        250_000,
        p(on_pad.x, on_pad.y + 2 * MM),
        away,
    )
    .unwrap();
    assert_eq!(
        edit::pick(&b, away, Layer::FCu, 10_000),
        Some(Target::Track(t))
    );
    assert_eq!(
        edit::pick(&b, away, Layer::BCu, 10_000),
        None,
        "a track on the front is not on the back"
    );
    // A track that ends on a pad does not hide the pad's footprint.
    edit::add_track(
        &mut b,
        NA,
        Layer::FCu,
        250_000,
        on_pad,
        p(on_pad.x, on_pad.y + 2 * MM),
    )
    .unwrap();
    assert_eq!(
        edit::pick(&b, on_pad, Layer::FCu, 10_000),
        Some(Target::Footprint(a))
    );
    let v = edit::add_via(&mut b, NA, on_pad, 800_000, 400_000).unwrap();
    assert_eq!(
        edit::pick(&b, on_pad, Layer::FCu, 10_000),
        Some(Target::Via(v))
    );
    assert_eq!(
        edit::pick(&b, p(45 * MM, 45 * MM), Layer::FCu, 10_000),
        None
    );
}

#[test]
fn air_wires_are_the_open_connections_and_vanish_when_the_copper_is_there() {
    use circuito_pcb::drc::airwires;
    let (mut b, a, c) = two_parts();
    let rules = CapabilityProfile::generic_2layer().rules();
    let wires = airwires(&b, &rules).unwrap();
    // Net A (R1.2 - R2.1) and the ground net (R1.1 - R2.2) are both open.
    assert_eq!(wires.len(), 2);
    let report = run_drc(&b, &rules).unwrap();
    assert_eq!(
        wires.len(),
        report.count(ViolationCode::Unconnected),
        "same as the rules check"
    );
    let a_wire = wires.iter().find(|w| Some(w.net) == NA).unwrap();
    let r1_2 = pad_center(b.footprint(a).unwrap(), &b.footprint(a).unwrap().pads[1]).unwrap();
    let r2_1 = pad_center(b.footprint(c).unwrap(), &b.footprint(c).unwrap().pads[0]).unwrap();
    let ends = [a_wire.from, a_wire.to];
    assert!(ends.contains(&r1_2) && ends.contains(&r2_1));
    edit::add_track(&mut b, NA, Layer::FCu, 250_000, r1_2, r2_1).unwrap();
    let wires = airwires(&b, &rules).unwrap();
    assert_eq!(wires.len(), 1);
    assert_eq!(Some(wires[0].net), GND);
}

/// The corners of the box the footprint's texts are printed in.
fn printed(b: &Board, id: Id) -> (Point, Point) {
    let mut alone = b.clone();
    alone.footprints.retain(|f| f.id == id);
    alone.footprints[0].graphics.clear();
    let art = circuito_pcb::artwork::collect_artwork(&alone).unwrap();
    let ends: Vec<Point> = art
        .prims
        .iter()
        .flat_map(|p| match p.geom {
            circuito_pcb::artwork::ArtGeom::Line { a, b } => [a, b],
            _ => panic!("a text is lines"),
        })
        .collect();
    let of = |f: fn(&Point) -> i64| {
        let v = ends.iter().map(f);
        (v.clone().min().unwrap(), v.max().unwrap())
    };
    let (x, y) = (of(|p| p.x), of(|p| p.y));
    (Point::new(x.0, y.0), Point::new(x.1, y.1))
}

#[test]
fn the_name_of_a_turned_part_is_never_upside_down() {
    let mut b = Board::new("test", 2).unwrap();
    let id = edit::place_footprint(&mut b, "R_0805", Point::new(10 * MM, 10 * MM)).unwrap();
    // Letters that fill their room, so that the box says where they are.
    b.footprints[0].reference = "HH".to_owned();
    let before = b.footprint(id).unwrap().texts.clone();
    for (turned, reads) in [(90, 90), (180, 0), (270, 90), (0, 0)] {
        edit::rotate_footprint(&mut b, id, 90_000).unwrap();
        let fp = b.footprint(id).unwrap();
        assert_eq!(fp.rotation, turned * 1000);
        let seen = (fp.rotation + fp.texts[0].rotation) % 360_000;
        assert_eq!(seen, reads * 1000, "part at {turned}");
        // Turned over in its place: the letters keep the room they had.
        let mut plain = b.clone();
        plain.footprints[0].texts.clone_from(&before);
        let (now, was) = (printed(&b, id), printed(&plain, id));
        // A nanometre is the rounding of the letters.
        let near = |p: Point, q: Point| p.dist2(q) <= 2;
        assert!(near(now.0, was.0) && near(now.1, was.1), "{now:?} {was:?}");
    }
    assert_eq!(b.footprint(id).unwrap().texts, before);
}
