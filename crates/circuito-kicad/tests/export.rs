// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writing a board as `.kicad_pcb` and reading it back with this crate's own importer. KiCad
//! itself has not opened these files.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use circuito_kicad::pcb::import;
use circuito_kicad::write_pcb::export;
use circuito_pcb::board::{
    Board, Drill, Footprint, Graphic, GraphicKind, Id, Justify, Keepout, Net, NetId, Outline,
    OutlineSeg, Pad, PadKind, PadShape, Size, TextItem, Thermal, ThermalMode, Track, TrackGeom,
    Via, ViaKind, Zone, DEFAULT_CLASS,
};
use circuito_pcb::geom::arc::Arc;
use circuito_pcb::geom::point::Point;
use circuito_pcb::geom::region::Region;
use circuito_pcb::layer::{Layer, Side};

const MM: i64 = 1_000_000;

fn p(x: f64, y: f64) -> Point {
    Point::new(
        (x * MM as f64).round() as i64,
        (y * MM as f64).round() as i64,
    )
}

/// The same board with every id set to zero: ids are handed out in file order, so two files that
/// say the same thing can number things differently.
fn anonymous(b: &Board) -> Board {
    let mut b = b.clone();
    let z = Id(0);
    for f in &mut b.footprints {
        f.id = z;
        f.pads.iter_mut().for_each(|p| p.id = z);
        f.graphics.iter_mut().for_each(|g| g.id = z);
        f.texts.iter_mut().for_each(|t| t.id = z);
    }
    b.tracks.iter_mut().for_each(|t| t.id = z);
    b.vias.iter_mut().for_each(|v| v.id = z);
    b.zones.iter_mut().for_each(|v| v.id = z);
    b.keepouts.iter_mut().for_each(|v| v.id = z);
    b.graphics.iter_mut().for_each(|g| g.id = z);
    b.texts.iter_mut().for_each(|t| t.id = z);
    b
}

/// Gives every object its own id, as the editor would.
fn number(b: &mut Board) {
    let mut n = 0u64;
    let mut next = || {
        n += 1;
        Id(n)
    };
    for f in &mut b.footprints {
        f.id = next();
        f.pads.iter_mut().for_each(|p| p.id = next());
        f.graphics.iter_mut().for_each(|g| g.id = next());
        f.texts.iter_mut().for_each(|t| t.id = next());
    }
    b.tracks.iter_mut().for_each(|t| t.id = next());
    b.vias.iter_mut().for_each(|v| v.id = next());
    b.zones.iter_mut().for_each(|v| v.id = next());
    b.keepouts.iter_mut().for_each(|v| v.id = next());
    b.graphics.iter_mut().for_each(|g| g.id = next());
    b.texts.iter_mut().for_each(|t| t.id = next());
}

fn rich_board() -> Board {
    let mut b = Board::new("rich", 4).unwrap();
    b.outline = Some(Outline {
        outer: vec![
            OutlineSeg::Line {
                start: p(0.0, 0.0),
                end: p(40.0, 0.0),
            },
            OutlineSeg::Line {
                start: p(40.0, 0.0),
                end: p(40.0, 20.0),
            },
            OutlineSeg::Line {
                start: p(40.0, 20.0),
                end: p(0.0, 20.0),
            },
            OutlineSeg::Line {
                start: p(0.0, 20.0),
                end: p(0.0, 0.0),
            },
        ],
        cutouts: vec![],
    });
    b.nets = vec![
        Net {
            id: NetId(1),
            name: "GND".into(),
            class: DEFAULT_CLASS.into(),
        },
        Net {
            id: NetId(2),
            name: "V \"3.3\"".into(),
            class: DEFAULT_CLASS.into(),
        },
    ];
    let pad = |n: &str, kind, shape, at: Point, size: (f64, f64), net: u32| Pad {
        id: Id(0),
        number: n.into(),
        kind,
        shape,
        position: at,
        rotation: 0,
        size: Size {
            w: (size.0 * MM as f64) as i64,
            h: (size.1 * MM as f64) as i64,
        },
        drill: None,
        net: Some(NetId(net)),
        mask: true,
        paste: kind == PadKind::Smd,
        mask_margin: None,
        paste_margin: None,
    };
    let mut r1 = Footprint {
        id: Id(0),
        reference: "R1".into(),
        value: "10k".into(),
        package: "R_0603".into(),
        position: p(10.0, 5.0),
        rotation: 90_000,
        side: Side::Front,
        pads: vec![
            pad(
                "1",
                PadKind::Smd,
                PadShape::Rect,
                p(-0.825, 0.0),
                (0.8, 0.95),
                1,
            ),
            pad(
                "2",
                PadKind::Smd,
                PadShape::RoundRect {
                    corner_radius: 200_000,
                },
                p(0.825, 0.0),
                (0.8, 0.8),
                2,
            ),
        ],
        courtyard: Some(
            Region::polygon(vec![p(-1.5, 0.8), p(1.5, 0.8), p(1.5, -0.8), p(-1.5, -0.8)]).unwrap(),
        ),
        graphics: vec![Graphic {
            id: Id(0),
            layer: Layer::FSilk,
            kind: GraphicKind::Line {
                a: p(-0.2, 0.5),
                b: p(0.2, 0.5),
            },
            width: 120_000,
            filled: false,
        }],
        texts: vec![TextItem {
            id: Id(0),
            layer: Layer::FSilk,
            text: "${REF}".into(),
            position: p(0.0, 1.4),
            height: MM,
            thickness: 150_000,
            rotation: 0,
            mirrored: false,
            justify: Justify::Center,
        }],
        exclude_from_bom: true,
        exclude_from_pos: false,
        dnp: false,
        joined: Vec::new(),
    };
    r1.pads[1].rotation = 45_000;
    r1.pads[0].mask_margin = Some(50_000);
    let mut j1 = Footprint {
        reference: "J1".into(),
        value: "Pin".into(),
        package: "PinHeader".into(),
        position: p(30.0, 10.0),
        rotation: 0,
        pads: vec![
            pad(
                "1",
                PadKind::ThroughHole,
                PadShape::Circle,
                p(0.0, 0.0),
                (1.7, 1.7),
                1,
            ),
            pad(
                "2",
                PadKind::ThroughHole,
                PadShape::Oval,
                p(2.54, 0.0),
                (1.7, 2.2),
                2,
            ),
            pad(
                "",
                PadKind::Npth,
                PadShape::Circle,
                p(5.08, 0.0),
                (1.0, 1.0),
                1,
            ),
        ],
        courtyard: None,
        graphics: vec![],
        texts: vec![],
        exclude_from_bom: false,
        exclude_from_pos: true,
        dnp: true,
        joined: vec![vec!["1".into(), "2".into()]],
        ..r1.clone()
    };
    j1.pads[0].drill = Some(Drill {
        diameter: MM,
        slot_length: None,
    });
    j1.pads[1].drill = Some(Drill {
        diameter: MM,
        slot_length: Some(1_500_000),
    });
    j1.pads[2].net = None;
    j1.pads[2].mask = false;
    j1.pads[2].drill = Some(Drill {
        diameter: MM,
        slot_length: None,
    });
    b.footprints = vec![r1, j1];
    b.tracks = vec![
        Track {
            id: Id(0),
            net: Some(NetId(1)),
            layer: Layer::FCu,
            width: 250_000,
            geom: TrackGeom::Segment {
                start: p(9.175, 5.0),
                end: p(20.0, 5.0),
            },
        },
        Track {
            id: Id(0),
            net: Some(NetId(2)),
            layer: Layer::InnerCu(1),
            width: 200_000,
            geom: TrackGeom::Arc(
                Arc::new(p(20.0, 5.0), p(25.0, 10.0), p(20.0, 10.0), false).unwrap(),
            ),
        },
    ];
    b.vias = vec![Via {
        id: Id(0),
        net: Some(NetId(1)),
        position: p(20.0, 5.0),
        diameter: 800_000,
        drill: 400_000,
        kind: ViaKind::Through,
        from: Layer::FCu,
        to: Layer::BCu,
        tented: true,
    }];
    b.zones = vec![Zone {
        id: Id(0),
        net: Some(NetId(1)),
        layer: Layer::BCu,
        outline: Region::polygon(vec![p(1.0, 1.0), p(39.0, 1.0), p(39.0, 19.0), p(1.0, 19.0)])
            .unwrap(),
        clearance: 300_000,
        min_width: 250_000,
        thermal: Thermal {
            mode: ThermalMode::Solid,
            gap: 400_000,
            spoke_width: 600_000,
        },
        priority: 2,
        filled: vec![
            Region::polygon(vec![p(1.5, 1.5), p(38.5, 1.5), p(38.5, 18.5), p(1.5, 18.5)]).unwrap(),
        ],
    }];
    b.keepouts = vec![Keepout {
        id: Id(0),
        layers: vec![Layer::FCu],
        outline: Region::polygon(vec![
            p(15.0, 12.0),
            p(18.0, 12.0),
            p(18.0, 15.0),
            p(15.0, 15.0),
        ])
        .unwrap(),
        no_tracks: true,
        no_vias: true,
        no_pads: false,
        no_zones: true,
    }];
    b.graphics = vec![
        Graphic {
            id: Id(0),
            layer: Layer::FSilk,
            kind: GraphicKind::Circle {
                center: p(35.0, 15.0),
                radius: 2 * MM,
            },
            width: 150_000,
            filled: true,
        },
        Graphic {
            id: Id(0),
            layer: Layer::BFab,
            kind: GraphicKind::Arc(
                Arc::new(p(5.0, 15.0), p(8.0, 18.0), p(5.0, 18.0), false).unwrap(),
            ),
            width: 100_000,
            filled: false,
        },
    ];
    b.texts = vec![TextItem {
        id: Id(0),
        layer: Layer::FSilk,
        text: "Rev A".into(),
        position: p(20.0, 18.0),
        height: 1_500_000,
        thickness: 200_000,
        rotation: 90_000,
        mirrored: false,
        justify: Justify::Left,
    }];
    number(&mut b);
    b
}

#[test]
fn a_board_with_every_kind_of_item_survives_a_trip_through_a_kicad_file() {
    let board = rich_board();
    board.validate().unwrap();
    let out = export(&board).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let back = import(&out.text, "rich").unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert_eq!(
        back.file_version,
        Some(circuito_kicad::write_pcb::FILE_VERSION)
    );
    assert_eq!(anonymous(&back.board), anonymous(&board));
}

#[test]
fn the_output_is_stable_and_parses_as_one_expression() {
    let board = rich_board();
    let a = export(&board).unwrap().text;
    let b = export(&board).unwrap().text;
    assert_eq!(a, b);
    let root = circuito_kicad::sexpr::parse(&a).unwrap();
    assert_eq!(root.head(), Some("kicad_pcb"));
    // Four copper layers are declared, and the quote in a net name is escaped.
    let copper = root
        .child("layers")
        .unwrap()
        .items()
        .iter()
        .skip(1)
        .filter(|n| {
            n.items()
                .get(1)
                .and_then(|x| x.text())
                .is_some_and(|s| s.ends_with(".Cu"))
        })
        .count();
    assert_eq!(copper, 4);
    assert!(a.contains(r#"(net 2 "V \"3.3\"")"#));
}

#[test]
fn what_kicad_cannot_hold_is_reported() {
    let mut board = rich_board();
    let mut bottom = board.footprints[0].clone();
    bottom.side = Side::Back;
    bottom.id = board.next_id();
    let mut next = bottom.id.0;
    for p in &mut bottom.pads {
        next += 1;
        p.id = Id(next);
    }
    for g in &mut bottom.graphics {
        next += 1;
        g.id = Id(next);
    }
    for t in &mut bottom.texts {
        next += 1;
        t.id = Id(next);
    }
    board.footprints.push(bottom);
    board.zones[0].filled[0] = Region::new(
        vec![p(1.5, 1.5), p(38.5, 1.5), p(38.5, 18.5), p(1.5, 18.5)],
        vec![vec![
            p(10.0, 10.0),
            p(12.0, 10.0),
            p(12.0, 12.0),
            p(10.0, 12.0),
        ]],
    )
    .unwrap();
    board.net_classes.push(circuito_pcb::board::NetClass {
        name: "Power".into(),
        ..Default::default()
    });
    let out = export(&board).unwrap();
    let joined = out.warnings.join("\n");
    assert!(!joined.contains("bottom side"), "{joined}");
    assert!(joined.contains("has holes"), "{joined}");
    assert!(joined.contains("net class"), "{joined}");
    let back = import(&out.text, "x").unwrap();
    assert_eq!(
        back.board.footprints.len(),
        3,
        "the bottom footprint is in the file"
    );
    let n = back.board.footprints.len();
    let written = back.board.footprints.get(n - 1).unwrap();
    assert_eq!(written.side, Side::Back);
    assert_eq!(written.pads.len(), board.footprints[n - 1].pads.len());
    assert!(
        back.board.zones[0].filled.is_empty(),
        "the holed fill was left for KiCad to redo"
    );
}

#[test]
fn a_board_read_from_kicad_is_written_back_the_same() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pcb.rs"),
    )
    .unwrap();
    let start = text.find("const BOARD: &str = r#\"").unwrap() + "const BOARD: &str = r#\"".len();
    let fixture = &text[start..text[start..].find("\"#;").unwrap() + start];
    let first = import(fixture, "fixture").unwrap();
    let out = export(&first.board).unwrap();
    let second = import(&out.text, "fixture").unwrap();
    assert_eq!(anonymous(&second.board), anonymous(&first.board));
}

#[test]
fn net_tie_pad_groups_are_read_and_names_of_missing_pads_are_left_out() {
    let text = r#"(kicad_pcb (version 20240108) (generator "t") (general (thickness 1.6)) (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "A") (net 2 "B")
  (footprint "NetTie:NetTie-2_SMD_Pad0.5mm" (layer "F.Cu") (at 10 10)
    (property "Reference" "NT1") (property "Value" "NetTie")
    (net_tie_pad_groups "1, 2, 7" "1, 9")
    (pad "1" smd rect (at -0.25 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "A"))
    (pad "2" smd rect (at 0.25 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B"))))"#;
    let imported = import(text, "tie").unwrap();
    let fp = &imported.board.footprints[0];
    assert_eq!(fp.joined, vec![vec!["1".to_string(), "2".to_string()]]);
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| w.contains("net tie pad groups")),
        "{:?}",
        imported.warnings
    );
    let again = import(&export(&imported.board).unwrap().text, "tie").unwrap();
    assert_eq!(again.board.footprints[0].joined, fp.joined);
}

#[test]
fn a_board_with_rules_of_its_own_says_kicad_does_not_get_them() {
    let mut board = Board::new("r", 2).unwrap();
    assert!(export(&board).unwrap().warnings.is_empty());
    board.rules = Some(board.design_rules());
    let w = export(&board).unwrap().warnings;
    assert!(w.iter().any(|m| m.contains("design rules")), "{w:?}");
}

#[test]
fn the_do_not_populate_mark_is_read_and_written_back() {
    let text = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (footprint "R" (layer "F.Cu") (at 10 10)
    (property "Reference" "R8" (at 0 0) (layer "F.SilkS"))
    (attr smd dnp)
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask")))
  (footprint "R" (layer "F.Cu") (at 20 10)
    (property "Reference" "R9" (at 0 0) (layer "F.SilkS"))
    (attr smd)
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask"))))"#;
    let board = import(text, "b").unwrap().board;
    let marks: Vec<bool> = board.footprints.iter().map(|f| f.dnp).collect();
    assert_eq!(marks, [true, false]);
    let written = export(&board).unwrap().text;
    assert!(written.contains("(attr smd dnp)"), "{written}");
    assert_eq!(written.matches("dnp").count(), 1);
}
