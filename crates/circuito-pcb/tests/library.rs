// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The footprint library and the editing steps that place and connect its parts.

mod common;

use circuito_pcb::board::Id;
use circuito_pcb::drc::{run_drc, CapabilityProfile, ViolationCode};
use circuito_pcb::edit;
use circuito_pcb::library::{self, PACKAGES};
use circuito_pcb::units::MM;
use common::*;
use std::collections::HashSet;

#[test]
fn every_package_builds_validates_and_has_unique_ids() {
    for info in PACKAGES {
        let mut b = base_board();
        let id = edit::place_footprint(&mut b, info.name, p(25 * MM, 25 * MM)).unwrap();
        b.validate().unwrap();
        let fp = b.footprints.iter().find(|f| f.id == id).unwrap();
        assert_eq!(fp.pads.len(), info.pads, "{}", info.name);
        assert_eq!(fp.package, info.name);
        assert!(fp.reference.starts_with(info.prefix), "{}", fp.reference);
        let mut ids = HashSet::new();
        ids.insert(fp.id);
        for p in &fp.pads {
            assert!(ids.insert(p.id), "{}: repeated pad id", info.name);
        }
        for g in &fp.graphics {
            assert!(ids.insert(g.id), "{}: repeated graphic id", info.name);
        }
        let numbers: HashSet<_> = fp.pads.iter().map(|p| p.number.clone()).collect();
        assert_eq!(
            numbers.len(),
            info.pads,
            "{}: pad numbers repeat",
            info.name
        );
    }
}

#[test]
fn a_placed_package_with_a_net_on_every_pad_breaks_no_rule() {
    // Pads of one part are on different nets, so a land pattern that is too tight shows as a
    // clearance finding; the part is far from the edge and from everything else.
    let rules = CapabilityProfile::generic_2layer().rules();
    for info in PACKAGES {
        let mut b = base_board();
        let id = edit::place_footprint(&mut b, info.name, p(25 * MM, 25 * MM)).unwrap();
        let pads: Vec<Id> = b.footprints[0].pads.iter().map(|p| p.id).collect();
        for (i, pad) in pads.iter().enumerate() {
            let net = edit::add_net(&mut b, &format!("N{i}")).unwrap();
            edit::set_pad_net(&mut b, id, *pad, Some(net)).unwrap();
        }
        let report = run_drc(&b, &rules).unwrap();
        let bad: Vec<_> = report
            .violations
            .iter()
            .filter(|v| v.code != ViolationCode::Unconnected)
            .collect();
        assert!(bad.is_empty(), "{}: {bad:#?}", info.name);
    }
}

#[test]
fn references_count_up_and_a_reference_stays_unique() {
    let mut b = base_board();
    let a = edit::place_footprint(&mut b, "R_0603", p(10 * MM, 10 * MM)).unwrap();
    let c = edit::place_footprint(&mut b, "R_0805", p(20 * MM, 10 * MM)).unwrap();
    let d = edit::place_footprint(&mut b, "C_0603", p(30 * MM, 10 * MM)).unwrap();
    let refs: Vec<_> = b.footprints.iter().map(|f| f.reference.as_str()).collect();
    assert_eq!(refs, ["R1", "R2", "C1"]);
    // A gap is filled: removing R1 makes the next resistor R1 again.
    edit::remove(&mut b, edit::Target::Footprint(a)).unwrap();
    let e = edit::place_footprint(&mut b, "R_0402", p(10 * MM, 30 * MM)).unwrap();
    assert_eq!(
        b.footprints.iter().find(|f| f.id == e).unwrap().reference,
        "R1"
    );
    // Renaming to a name that is taken is refused and changes nothing.
    let before = b.clone();
    assert!(edit::set_footprint_fields(&mut b, c, "R1", "1k").is_err());
    assert!(edit::set_footprint_fields(&mut b, c, "  ", "1k").is_err());
    assert_eq!(b, before);
    edit::set_footprint_fields(&mut b, c, " R9 ", " 4.7k ").unwrap();
    let fp = b.footprints.iter().find(|f| f.id == c).unwrap();
    assert_eq!((fp.reference.as_str(), fp.value.as_str()), ("R9", "4.7k"));
    let _ = d;
}

#[test]
fn bad_requests_change_nothing() {
    let mut b = base_board();
    let before = b.clone();
    assert!(edit::place_footprint(&mut b, "QFN-9000", p(MM, MM)).is_err());
    assert!(edit::place_footprint(&mut b, "R_0603", p(i64::MAX, 0)).is_err());
    assert!(edit::add_net(&mut b, "   ").is_err());
    assert!(edit::add_net(&mut b, &"x".repeat(65)).is_err());
    assert_eq!(b, before);
    let id = edit::place_footprint(&mut b, "R_0603", p(10 * MM, 10 * MM)).unwrap();
    let before = b.clone();
    assert!(edit::set_pad_net(&mut b, id, Id(999_999), None).is_err());
    assert!(edit::set_pad_net(&mut b, Id(999_999), Id(1), None).is_err());
    let pad = b.footprints[0].pads[0].id;
    assert!(edit::set_pad_net(&mut b, id, pad, Some(circuito_pcb::board::NetId(777))).is_err());
    assert_eq!(b, before);
    assert!(library::package("nope").is_none());
}

#[test]
fn add_net_reuses_a_name_and_connecting_pads_makes_airwires() {
    let mut b = base_board();
    let n1 = edit::add_net(&mut b, "SIG").unwrap();
    assert_eq!(edit::add_net(&mut b, " SIG ").unwrap(), n1);
    let a = edit::place_footprint(&mut b, "R_0603", p(10 * MM, 10 * MM)).unwrap();
    let c = edit::place_footprint(&mut b, "R_0603", p(30 * MM, 10 * MM)).unwrap();
    let pa = b.footprints.iter().find(|f| f.id == a).unwrap().pads[1].id;
    let pc = b.footprints.iter().find(|f| f.id == c).unwrap().pads[0].id;
    edit::set_pad_net(&mut b, a, pa, Some(n1)).unwrap();
    edit::set_pad_net(&mut b, c, pc, Some(n1)).unwrap();
    let rules = CapabilityProfile::generic_2layer().rules();
    let wires = circuito_pcb::drc::airwires(&b, &rules).unwrap();
    assert_eq!(wires.len(), 1, "{wires:?}");
    assert_eq!(wires[0].net, n1);
    // And routing the pads together removes it.
    let ra = circuito_pcb::transform::pad_center(
        b.footprints.iter().find(|f| f.id == a).unwrap(),
        &b.footprints.iter().find(|f| f.id == a).unwrap().pads[1],
    )
    .unwrap();
    let rc = circuito_pcb::transform::pad_center(
        b.footprints.iter().find(|f| f.id == c).unwrap(),
        &b.footprints.iter().find(|f| f.id == c).unwrap().pads[0],
    )
    .unwrap();
    edit::add_track(
        &mut b,
        Some(n1),
        circuito_pcb::layer::Layer::FCu,
        250_000,
        ra,
        rc,
    )
    .unwrap();
    assert!(circuito_pcb::drc::airwires(&b, &rules).unwrap().is_empty());
}

#[test]
fn a_bridged_jumper_and_a_net_tie_join_their_pads_and_are_not_parts_to_buy() {
    for name in ["SolderJumper_2_Bridged", "NetTie_2"] {
        let mut b = base_board();
        let id = edit::place_footprint(&mut b, name, p(25 * MM, 25 * MM)).unwrap();
        let fp = b.footprints.iter().find(|f| f.id == id).unwrap();
        assert_eq!(fp.joined, vec![vec!["1".to_string(), "2".to_string()]]);
        assert!(fp.exclude_from_bom && fp.exclude_from_pos, "{name}");
    }
    // an ordinary chip joins nothing
    let mut b = base_board();
    let id = edit::place_footprint(&mut b, "R_0603", p(25 * MM, 25 * MM)).unwrap();
    let fp = b.footprints.iter().find(|f| f.id == id).unwrap();
    assert!(fp.joined.is_empty() && !fp.exclude_from_bom);
}
