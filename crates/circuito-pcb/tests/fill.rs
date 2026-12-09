// SPDX-License-Identifier: MIT OR Apache-2.0
//! Zone fill: areas against closed forms, DRC cleanliness of the result, thermal relief,
//! islands, minimum width, priorities and hostile input.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use circuito_pcb::board::*;
use circuito_pcb::drc::{run_drc, ObjKind, Rules, ViolationCode};
use circuito_pcb::fill::{fill_zones, FillOptions};
use circuito_pcb::geom::{Point, Region};
use circuito_pcb::layer::{Layer, Side};
use circuito_pcb::units::MM;
use common::*;

fn add_zone(b: &mut Board, net: Option<NetId>, outline: Region, min_width: i64) -> Id {
    let id = fresh();
    b.zones.push(Zone {
        id,
        net,
        layer: Layer::FCu,
        outline,
        clearance: 300_000,
        min_width,
        thermal: Thermal::default(),
        priority: 0,
        filled: vec![],
    });
    id
}

fn fill(b: &mut Board) -> Vec<circuito_pcb::fill::ZoneFill> {
    fill_zones(b, &Rules::default(), &FillOptions::default()).unwrap()
}

fn zone_area(b: &Board, id: Id) -> i128 {
    b.zones
        .iter()
        .find(|z| z.id == id)
        .unwrap()
        .filled
        .iter()
        .map(Region::area2)
        .sum::<i128>()
        / 2
}

fn mm2(v: f64) -> f64 {
    v * (MM as f64) * (MM as f64)
}

#[test]
fn pad_hole_area_matches_the_closed_form() {
    let mut b = base_board();
    let pad = smd_pad(
        &mut b,
        "1",
        NB,
        p(25 * MM, 25 * MM),
        2 * MM,
        MM,
        PadShape::Rect,
    );
    footprint(&mut b, "R1", p(0, 0), Side::Front, vec![pad]);
    via(&mut b, GND, p(5 * MM, 5 * MM), 800_000, 400_000);
    let z = add_zone(
        &mut b,
        GND,
        rect_region(2 * MM, 2 * MM, 48 * MM, 48 * MM),
        0,
    );
    let rep = fill(&mut b);
    assert_eq!(rep.len(), 1);
    assert_eq!(rep[0].pieces, 1);
    // Clearance 0.3 mm (the larger of the zone's and the default rules'), a rounded rectangle hole.
    let c = 0.3;
    let hole = (2.0 + 2.0 * c) * (1.0 + 2.0 * c) - (4.0 - std::f64::consts::PI) * c * c;
    let want = mm2(46.0 * 46.0 - hole);
    let got = zone_area(&b, z) as f64;
    // The polygon offset adds at most tolerance + 2 nm around the hole (perimeter ~ 7 mm).
    let slack = 7.0 * MM as f64 * 5_100.0;
    assert!(
        got <= want && want - got < slack,
        "got {got}, want {want}, slack {slack}"
    );
    // Region validates and has exactly one hole.
    let f = &b.zones[0].filled;
    f[0].validate("fill").unwrap();
    assert_eq!(f[0].holes.len(), 1);
}

#[test]
fn fill_is_clean_under_the_design_rules_on_a_busy_board() {
    let mut b = base_board();
    let mut s = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = |n: i64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s % n as u64) as i64
    };
    let nets = [NA, NB, NC];
    for _ in 0..40 {
        let net = nets[rnd(3) as usize];
        let a = p((6 + rnd(38)) * MM, (6 + rnd(38)) * MM);
        let c = p(a.x + (rnd(9) - 4) * MM, a.y + (rnd(9) - 4) * MM);
        if a != c {
            track(&mut b, net, Layer::FCu, 250_000 + rnd(3) * 100_000, a, c);
        }
    }
    for k in 0..12 {
        let net = nets[rnd(3) as usize];
        let at = p((6 + rnd(38)) * MM, (6 + rnd(38)) * MM);
        let shape = match k % 3 {
            0 => PadShape::Rect,
            1 => PadShape::Circle,
            _ => PadShape::Oval,
        };
        let (w, h) = if shape == PadShape::Circle {
            (MM, MM)
        } else {
            (1_400_000, 800_000)
        };
        let pad = smd_pad(&mut b, "1", net, at, w, h, shape);
        footprint(&mut b, &format!("U{k}"), p(0, 0), Side::Front, vec![pad]);
    }
    for _ in 0..8 {
        via(
            &mut b,
            nets[rnd(3) as usize],
            p((6 + rnd(38)) * MM, (6 + rnd(38)) * MM),
            700_000,
            350_000,
        );
    }
    for _ in 0..4 {
        via(
            &mut b,
            GND,
            p((3 + rnd(44)) * MM, (3 + rnd(44)) * MM),
            700_000,
            350_000,
        );
    }
    add_zone(&mut b, GND, rect_region(0, 0, 50 * MM, 50 * MM), 200_000);
    let rep = fill(&mut b);
    assert!(rep[0].pieces >= 1 && rep[0].area > 0);
    let rules = Rules::default();
    let drc = run_drc(&b, &rules).unwrap();
    for code in [
        ViolationCode::ClearanceZoneCopper,
        ViolationCode::ShortCircuit,
        ViolationCode::EdgeClearance,
    ] {
        let found: Vec<_> = drc
            .violations
            .iter()
            .filter(|v| v.code == code && v.objects.iter().any(|o| o.kind == ObjKind::Zone))
            .collect();
        assert!(found.is_empty(), "{code:?}: {found:?}");
    }
    // The check has teeth: with the raw outline as the fill, the same board fails it.
    let mut raw = b.clone();
    raw.zones[0].filled = vec![raw.zones[0].outline.clone()];
    let bad = run_drc(&raw, &rules).unwrap();
    let zone_findings = bad
        .violations
        .iter()
        .filter(|v| v.objects.iter().any(|o| o.kind == ObjKind::Zone))
        .count();
    assert!(zone_findings > 5, "{zone_findings}");
    for r in &b.zones[0].filled {
        r.validate("fill").unwrap();
    }
    // The random tracks do short each other here and there; the zone must add none of its own.
    assert!(drc
        .violations
        .iter()
        .all(|v| { v.code != ViolationCode::ClearanceZoneCopper }));
}

fn gnd_thermal_board(mode: ThermalMode) -> (Board, Id) {
    let mut b = base_board();
    let pad = th_pad(&mut b, "1", GND, p(25 * MM, 25 * MM), 1_600_000, 900_000);
    footprint(&mut b, "J1", p(0, 0), Side::Front, vec![pad]);
    let z = add_zone(
        &mut b,
        GND,
        rect_region(10 * MM, 10 * MM, 40 * MM, 40 * MM),
        0,
    );
    b.zones[0].thermal = Thermal {
        mode,
        gap: 400_000,
        spoke_width: 400_000,
    };
    (b, z)
}

#[test]
fn thermal_relief_leaves_a_ring_and_four_spokes() {
    let (mut b, z) = gnd_thermal_board(ThermalMode::Relief);
    fill(&mut b);
    let area_relief = zone_area(&b, z) as f64;
    let full = mm2(30.0 * 30.0);
    // Gap ring: pad radius 0.8 + gap 0.4 = 1.2 mm; disc area minus four spokes (0.4 x 0.4 mm of gap each).
    let ring = std::f64::consts::PI * 1.2 * 1.2;
    let spokes = 4.0 * 0.4 * (1.2 - 0.8);
    let want = full - mm2(ring - spokes);
    // Spokes also reach into the pad itself (same-net copper): count its area once more.
    let inside_pad = mm2(
        std::f64::consts::PI * 0.8 * 0.8 - (std::f64::consts::PI * 0.8 * 0.8 - 4.0 * 0.4 * 0.8)
    );
    let slack = mm2(0.5);
    assert!(
        (area_relief - (want + inside_pad)).abs() < slack,
        "{} vs {}",
        area_relief / mm2(1.0),
        (want + inside_pad) / mm2(1.0)
    );
    // The pad is connected to the zone: no unconnected finding on GND.
    let drc = run_drc(&b, &Rules::default()).unwrap();
    assert!(!drc.has(ViolationCode::Unconnected), "{:?}", drc.violations);
}

#[test]
fn solid_connects_directly_and_none_does_not() {
    let (mut solid, z) = gnd_thermal_board(ThermalMode::Solid);
    fill(&mut solid);
    assert_eq!(solid.zones[0].filled[0].holes.len(), 0);
    assert!((zone_area(&solid, z) as f64 - mm2(900.0)).abs() < mm2(0.01));

    let (mut none, z) = gnd_thermal_board(ThermalMode::None);
    // With no connection and no other GND copper, the whole fill is an island of the zone's net.
    let rep = fill(&mut none);
    assert_eq!(rep[0].pieces, 0);
    assert_eq!(rep[0].islands_removed, 1);
    assert_eq!(zone_area(&none, z), 0);
    // Keeping islands gives the full zone minus the pad's clearance hole.
    let rep = fill_zones(
        &mut none,
        &Rules::default(),
        &FillOptions {
            remove_islands: false,
            ..FillOptions::default()
        },
    )
    .unwrap();
    assert_eq!(rep[0].pieces, 1);
    assert_eq!(none.zones[0].filled[0].holes.len(), 1);
}

#[test]
fn enclosed_copper_without_the_net_is_an_island() {
    let mut b = base_board();
    // A closed loop of net-A track, with GND copper only outside it.
    let (x0, y0, x1, y1) = (20 * MM, 20 * MM, 26 * MM, 26 * MM);
    for (a, c) in [
        (p(x0, y0), p(x1, y0)),
        (p(x1, y0), p(x1, y1)),
        (p(x1, y1), p(x0, y1)),
        (p(x0, y1), p(x0, y0)),
    ] {
        track(&mut b, NA, Layer::FCu, 500_000, a, c);
    }
    via(&mut b, GND, p(5 * MM, 5 * MM), 800_000, 400_000);
    let z = add_zone(
        &mut b,
        GND,
        rect_region(2 * MM, 2 * MM, 48 * MM, 48 * MM),
        0,
    );
    let rep = fill(&mut b);
    assert_eq!(rep[0].pieces, 1);
    assert_eq!(rep[0].islands_removed, 1);
    let kept = zone_area(&b, z);
    let rep = fill_zones(
        &mut b,
        &Rules::default(),
        &FillOptions {
            remove_islands: false,
            ..FillOptions::default()
        },
    )
    .unwrap();
    assert_eq!(rep[0].pieces, 2);
    assert!(zone_area(&b, z) > kept);
}

#[test]
fn minimum_width_removes_a_thin_neck() {
    let dumbbell = Region::polygon(vec![
        p(0, 0),
        p(10 * MM, 0),
        p(10 * MM, 4_950_000),
        p(20 * MM, 4_950_000),
        p(20 * MM, 0),
        p(30 * MM, 0),
        p(30 * MM, 10 * MM),
        p(20 * MM, 10 * MM),
        p(20 * MM, 5_050_000),
        p(10 * MM, 5_050_000),
        p(10 * MM, 10 * MM),
        p(0, 10 * MM),
    ])
    .unwrap();
    let mut b = base_board();
    b.outline = Some(Outline::rectangle(-5 * MM, -5 * MM, 40 * MM, 20 * MM));
    add_zone(&mut b, None, dumbbell.clone(), 0);
    assert_eq!(fill(&mut b)[0].pieces, 1);
    b.zones[0].min_width = 200_000;
    let rep = fill(&mut b);
    assert_eq!(rep[0].pieces, 2, "the 0.1 mm neck must be cut");
    // Each end loses only the rounded corners: below 0.25 % of its 100 mm².
    let a = rep[0].area as f64;
    assert!(a < mm2(200.0) && a > mm2(199.0), "{}", a / mm2(1.0));
    for r in &b.zones[0].filled {
        r.validate("fill").unwrap();
    }
}

#[test]
fn higher_priority_zone_keeps_its_clearance_from_the_other() {
    let mut b = base_board();
    via(&mut b, GND, p(5 * MM, 5 * MM), 800_000, 400_000);
    via(&mut b, NA, p(45 * MM, 45 * MM), 800_000, 400_000);
    add_zone(
        &mut b,
        GND,
        rect_region(2 * MM, 2 * MM, 30 * MM, 30 * MM),
        0,
    );
    add_zone(
        &mut b,
        NA,
        rect_region(20 * MM, 20 * MM, 48 * MM, 48 * MM),
        0,
    );
    b.zones[0].priority = 5;
    fill(&mut b);
    let drc = run_drc(&b, &Rules::default()).unwrap();
    assert_eq!(
        drc.count(ViolationCode::ClearanceZoneCopper),
        0,
        "{:?}",
        drc.violations
    );
    assert_eq!(drc.count(ViolationCode::ShortCircuit), 0);
    // The higher-priority zone is untouched by the other: a full 28 x 28 mm square less the via is
    // not needed (same net), so exactly its outline.
    let first = b.zones[0].filled.iter().map(Region::area2).sum::<i128>() / 2;
    assert_eq!(first as f64, mm2(28.0 * 28.0));
}

#[test]
fn hostile_zones_are_handled() {
    let mut b = base_board();
    // Entirely off the board.
    add_zone(
        &mut b,
        None,
        rect_region(100 * MM, 100 * MM, 110 * MM, 110 * MM),
        0,
    );
    // Huge, partly outside the board.
    add_zone(
        &mut b,
        None,
        Region::polygon(vec![
            Point::new(-(1 << 29), -(1 << 29)),
            Point::new(1 << 29, -(1 << 29)),
            Point::new(1 << 29, 1 << 29),
            Point::new(-(1 << 29), 1 << 29),
        ])
        .unwrap(),
        200_000,
    );
    let rep = fill(&mut b);
    assert_eq!(rep[0].pieces + rep[1].pieces, 1);
    // The second zone is clipped to the board, edge clearance away from it.
    let got = zone_area(&b, b.zones[1].id) as f64;
    let inner = 50.0 - 2.0 * 0.3;
    assert!(
        got < mm2(inner * inner) && got > mm2(inner * inner - 1.0),
        "{}",
        got / mm2(1.0)
    );
}
