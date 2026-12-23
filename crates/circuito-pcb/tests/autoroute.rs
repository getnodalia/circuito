// SPDX-License-Identifier: MIT OR Apache-2.0
//! Placing and routing whole boards: everything joined, no rule broken.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use circuito_pcb::autoplace::{footprint_box, place};
use circuito_pcb::autoroute::{autoroute, AutoOptions};
use circuito_pcb::board::{Board, Id, NetId, Outline, Thermal, Zone};
use circuito_pcb::drc::{airwires, run_drc, ViolationCode};
use circuito_pcb::edit::{add_net, add_track, place_footprint, set_pad_net};
use circuito_pcb::geom::{Point, Region};
use circuito_pcb::layer::Layer;
use circuito_pcb::units::MM;

fn part(b: &mut Board, package: &str, at: (i64, i64), nets: &[&str]) -> Id {
    let id = place_footprint(b, package, Point::new(at.0 * MM, at.1 * MM)).unwrap();
    let pads: Vec<Id> = b.footprint(id).unwrap().pads.iter().map(|p| p.id).collect();
    for (pad, net) in pads.iter().zip(nets) {
        if !net.is_empty() {
            let n = add_net(b, net).unwrap();
            set_pad_net(b, id, *pad, Some(n)).unwrap();
        }
    }
    id
}

fn board(w: i64, h: i64) -> Board {
    let mut b = Board::new("test", 2).unwrap();
    b.outline = Some(Outline::rectangle(0, 0, w * MM, h * MM));
    b
}

fn pour(b: &mut Board, net: NetId, layer: Layer, w: i64, h: i64) {
    let m = MM / 2;
    let outline = Region::polygon(vec![
        Point::new(m, m),
        Point::new(w * MM - m, m),
        Point::new(w * MM - m, h * MM - m),
        Point::new(m, h * MM - m),
    ])
    .unwrap();
    b.zones.push(Zone {
        id: b.next_id(),
        net: Some(net),
        layer,
        outline,
        clearance: 300_000,
        min_width: 250_000,
        thermal: Thermal::default(),
        priority: 0,
        filled: vec![],
    });
}

const GO: AutoOptions = AutoOptions {
    nets: None,
    keep_going: &|| true,
};

/// An amplifier: an op-amp, its network, two connectors.
fn amplifier(b: &mut Board) -> Vec<Id> {
    vec![
        part(
            b,
            "SOIC-8",
            (5, 5),
            &["", "FB", "IN", "VEE", "", "OUT", "VCC", ""],
        ),
        part(b, "R_0805", (5, 5), &["GND", "FB"]),
        part(b, "R_0805", (5, 5), &["FB", "OUT"]),
        part(b, "R_0805", (5, 5), &["IN", "GND"]),
        part(b, "C_0805", (5, 5), &["VCC", "GND"]),
        part(b, "C_0805", (5, 5), &["VEE", "GND"]),
        part(b, "PinHeader_1x04", (5, 5), &["VCC", "GND", "VEE", "IN"]),
        part(b, "PinHeader_1x02", (5, 5), &["OUT", "GND"]),
    ]
}

#[test]
fn an_amplifier_is_placed_and_routed_with_a_ground_pour_and_no_rule_broken() {
    let mut b = board(36, 26);
    let ids = amplifier(&mut b);
    place(&mut b, &ids, MM).unwrap();
    for (i, x) in b.footprints.iter().enumerate() {
        for y in b.footprints.iter().skip(i + 1) {
            let (p, q) = (footprint_box(x).unwrap(), footprint_box(y).unwrap());
            assert!(!p.intersects(q), "{} over {}", x.reference, y.reference);
        }
    }
    let gnd = add_net(&mut b, "GND").unwrap();
    pour(&mut b, gnd, Layer::BCu, 36, 26);
    let rules = b.design_rules();
    let report = autoroute(&mut b, &rules, &GO).unwrap();
    assert_eq!(report.left, vec![], "{report:?}");
    assert!(
        report.vias > 0,
        "the surface pads reach the pour: {report:?}"
    );
    assert!(airwires(&b, &rules).unwrap().is_empty());
    let drc = run_drc(&b, &rules).unwrap();
    assert!(drc.is_clean(), "{:?}", drc.violations);
}

#[test]
fn a_crossing_goes_through_two_vias() {
    // Two nets that cross on the front: one must dive under the other.
    let mut b = board(24, 24);
    part(&mut b, "R_0805", (4, 12), &["", "A"]);
    part(&mut b, "R_0805", (20, 12), &["A", ""]);
    // A wall of copper from edge to edge between them.
    let wall = add_net(&mut b, "W").unwrap();
    add_track(
        &mut b,
        Some(wall),
        Layer::FCu,
        MM / 4,
        Point::new(12 * MM, MM / 2),
        Point::new(12 * MM, 23 * MM + MM / 2),
    )
    .unwrap();
    let rules = b.design_rules();
    let report = autoroute(&mut b, &rules, &GO).unwrap();
    assert_eq!((report.laid, report.vias), (1, 2), "{report:?}");
    assert!(b.tracks.iter().any(|t| t.layer == Layer::BCu));
}

#[test]
fn what_cannot_be_laid_is_said_and_nothing_is_forced() {
    // One layer and a wall: there is no way.
    let mut b = Board::new("one", 1).unwrap();
    b.outline = Some(Outline::rectangle(0, 0, 24 * MM, 24 * MM));
    part(&mut b, "R_0805", (4, 12), &["", "A"]);
    part(&mut b, "R_0805", (20, 12), &["A", ""]);
    let wall = add_net(&mut b, "W").unwrap();
    let ends = [
        Point::new(12 * MM, MM / 2),
        Point::new(12 * MM, 23 * MM + MM / 2),
    ];
    add_track(&mut b, Some(wall), Layer::FCu, MM / 4, ends[0], ends[1]).unwrap();
    let rules = b.design_rules();
    let before = b.clone();
    let report = autoroute(&mut b, &rules, &GO).unwrap();
    assert_eq!((report.laid, report.left.len()), (0, 1));
    assert_eq!(b, before);
}

#[test]
fn only_the_nets_asked_for_are_routed_and_the_work_can_be_ended() {
    let mut b = board(36, 26);
    let ids = amplifier(&mut b);
    place(&mut b, &ids, MM).unwrap();
    let fb = add_net(&mut b, "FB").unwrap();
    let rules = b.design_rules();
    let mut only = b.clone();
    let opts = AutoOptions {
        nets: Some(vec![fb]),
        keep_going: &|| true,
    };
    let report = autoroute(&mut only, &rules, &opts).unwrap();
    assert!(report.left.is_empty() && report.laid == 2, "{report:?}");
    assert!(only.tracks.iter().all(|t| t.net == Some(fb)));
    let stop = AutoOptions {
        nets: None,
        keep_going: &|| false,
    };
    let report = autoroute(&mut b, &rules, &stop).unwrap();
    assert!(report.stopped && report.laid == 0);
}

#[test]
fn a_part_with_no_room_is_named_and_the_board_stays() {
    let mut b = board(8, 8);
    let ids = vec![
        part(&mut b, "R_0805", (4, 4), &["A", "B"]),
        part(&mut b, "DIP-8", (4, 4), &["A", "B"]),
    ];
    let before = b.clone();
    let why = place(&mut b, &ids, MM).unwrap_err().to_string();
    assert!(why.contains("no room for U1"), "{why}");
    assert_eq!(b, before);
}

#[test]
#[ignore = "slow in a debug build; run it with --release"]
fn a_crowded_board_of_two_amplifiers_and_a_driver_is_joined() {
    let mut b = board(50, 40);
    let mut ids = Vec::new();
    for k in ["A", "B"] {
        let n = |s: &str| format!("{s}_{k}");
        let (fb, input, out, base) = (n("FB"), n("IN"), n("OUT"), n("BASE"));
        let led = n("LED");
        let ic = ["", &fb, &input, "VEE", "", &out, "VCC", ""];
        ids.push(part(&mut b, "SOIC-8", (5, 5), &ic));
        ids.push(part(&mut b, "R_0805", (5, 5), &["GND", &fb]));
        ids.push(part(&mut b, "R_0805", (5, 5), &[&fb, &out]));
        ids.push(part(&mut b, "R_0805", (5, 5), &[&input, "GND"]));
        ids.push(part(&mut b, "R_0805", (5, 5), &[&out, &base]));
        ids.push(part(&mut b, "SOT-23", (5, 5), &[&base, "GND", &led]));
        ids.push(part(&mut b, "R_0805", (5, 5), &["VCC", &led]));
        ids.push(part(&mut b, "C_0805", (5, 5), &["VCC", "GND"]));
        ids.push(part(&mut b, "C_0805", (5, 5), &["VEE", "GND"]));
        ids.push(part(
            &mut b,
            "PinHeader_1x04",
            (5, 5),
            &["GND", &input, &out, &led],
        ));
    }
    ids.push(part(
        &mut b,
        "PinHeader_1x04",
        (5, 5),
        &["VCC", "GND", "VEE", ""],
    ));
    place(&mut b, &ids, MM).unwrap();
    let gnd = add_net(&mut b, "GND").unwrap();
    pour(&mut b, gnd, Layer::BCu, 50, 40);
    let rules = b.design_rules();
    let started = std::time::Instant::now();
    let report = autoroute(&mut b, &rules, &GO).unwrap();
    println!("{} vias in {:?}", report.vias, started.elapsed());
    let drc = run_drc(&b, &rules).unwrap();
    assert_eq!(report.left, vec![]);
    // Only sharp angles where tracks meet in a pad, which are warnings.
    let other = drc
        .violations
        .iter()
        .find(|v| v.code != ViolationCode::TrackAcuteAngle);
    assert_eq!(other, None);
}
