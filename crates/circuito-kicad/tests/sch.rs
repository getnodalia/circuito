// SPDX-License-Identifier: MIT OR Apache-2.0
//! Importing schematics written in KiCad 8 syntax. The fixtures are written by hand from the
//! public file-format documentation: they have not been produced or checked by KiCad itself.
use circuito_core::library::Device;
use circuito_core::schematic::{resolve_nets, LabelScope, PinRef, PowerStyle, Rotation};
use circuito_erc::{check, extract};
use circuito_kicad::sch::{import, import_with};
use circuito_kicad::Error;

/// `Device:R` as KiCad draws it: pin 1 above the origin, pin 2 below (library y points up).
const R_SYMBOL: &str = r#"(symbol "Device:R" (pin_numbers hide) (pin_names (offset 0)) (in_bom yes) (on_board yes)
      (property "Reference" "R" (at 2.032 0 90) (effects (font (size 1.27 1.27))))
      (property "Value" "R" (at 0 0 90) (effects (font (size 1.27 1.27))))
      (property "Description" "Resistor" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
      (symbol "R_0_1" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none))))
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 0 -3.81 90) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;

const GND_SYMBOL: &str = r##"(symbol "power:GND" (power) (pin_numbers hide) (pin_names (offset 0) hide)
      (property "Reference" "#PWR" (at 0 -6.35 0) (effects (font (size 1.27 1.27)) hide))
      (property "Value" "GND" (at 0 -3.81 0) (effects (font (size 1.27 1.27))))
      (symbol "GND_0_1" (polyline (pts (xy 0 0) (xy 0 -1.27) (xy 1.27 -1.27) (xy 0 -2.54) (xy -1.27 -1.27) (xy 0 -1.27)) (stroke (width 0) (type default)) (fill (type none))))
      (symbol "GND_1_1" (pin power_in line (at 0 0 270) (length 0) hide (name "GND" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))))"##;

const V5_SYMBOL: &str = r##"(symbol "power:+5V" (power) (pin_numbers hide) (pin_names (offset 0) hide)
      (property "Reference" "#PWR" (at 0 -3.81 0) (effects (font (size 1.27 1.27)) hide))
      (property "Value" "+5V" (at 0 3.81 0) (effects (font (size 1.27 1.27))))
      (symbol "+5V_1_1" (pin power_in line (at 0 0 90) (length 0) hide (name "+5V" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))))"##;

/// A resistor placed with its centre at `(x, y)`.
fn resistor(reference: &str, value: &str, x: f64, y: f64, extra: &str) -> String {
    format!(
        r#"(symbol (lib_id "Device:R") (at {x} {y} 0) {extra} (unit 1) (in_bom yes) (on_board yes) (dnp no) (uuid "{reference}")
    (property "Reference" "{reference}" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "{value}" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "Resistor_SMD:R_0603_1608Metric" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (property "Datasheet" "~" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (pin "1" (uuid "a")) (pin "2" (uuid "b")))"#
    )
}

fn power(lib: &str, reference: &str, x: f64, y: f64) -> String {
    format!(
        r#"(symbol (lib_id "{lib}") (at {x} {y} 0) (unit 1) (uuid "{reference}")
    (property "Reference" "{reference}" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (property "Value" "{}" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (pin "1" (uuid "p")))"#,
        lib.rsplit(':').next().unwrap_or("")
    )
}

fn sheet(libs: &str, body: &str) -> String {
    format!(
        r#"(kicad_sch (version 20231120) (generator "eeschema") (generator_version "8.0") (uuid "root") (paper "A4")
  (title_block (title "Divider") (rev "1"))
  (lib_symbols {libs})
  {body}
  (sheet_instances (path "/" (page "1"))))"#
    )
}

/// 5 V -> R1 -> `mid` -> R2 -> ground, drawn on KiCad's 1.27 mm grid. R1 is centred at
/// (101.6, 101.6) so its pins are at y = 97.79 and 105.41; R2 is centred at (101.6, 114.3).
fn divider() -> String {
    let body = [
        power("power:+5V", "#PWR01", 101.6, 97.79),
        resistor("R1", "10k", 101.6, 101.6, ""),
        resistor("R2", "4k7", 101.6, 114.3, ""),
        power("power:GND", "#PWR02", 101.6, 118.11),
        r#"(wire (pts (xy 101.6 105.41) (xy 101.6 110.49)) (stroke (width 0) (type default)) (uuid "w1"))"#
            .to_string(),
        r#"(label "mid" (at 101.6 105.41 0) (effects (font (size 1.27 1.27))) (uuid "l1"))"#
            .to_string(),
    ]
    .join("\n  ");
    sheet(&[R_SYMBOL, GND_SYMBOL, V5_SYMBOL].join("\n    "), &body)
}

#[test]
fn a_divider_imports_with_its_parts_power_ports_and_label() {
    let imp = import(&divider(), "divider").unwrap();
    assert_eq!(imp.file_version, Some(20_231_120));
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    let s = &imp.schematic;
    assert_eq!(s.title, "Divider");
    assert_eq!(s.sheets.len(), 1);
    let sh = &s.sheets[0];
    let refs: Vec<_> = sh
        .parts
        .iter()
        .map(|p| (p.refdes.as_str(), p.value.as_str()))
        .collect();
    assert_eq!(refs, [("R1", "10k"), ("R2", "4k7")]);
    assert_eq!(
        sh.parts[0].fields.get("footprint").map(String::as_str),
        Some("Resistor_SMD:R_0603_1608Metric")
    );
    assert!(
        !sh.parts[0].fields.contains_key("datasheet"),
        "`~` means none"
    );
    assert_eq!(sh.power_ports.len(), 2);
    assert_eq!(sh.power_ports[0].name, "+5V");
    assert_eq!(sh.power_ports[0].style, PowerStyle::Supply);
    assert_eq!(sh.power_ports[1].style, PowerStyle::Ground);
    assert_eq!(sh.labels.len(), 1);
    assert_eq!(sh.labels[0].scope, LabelScope::Local);
    // One symbol, shared by both resistors, that behaves as a resistor.
    assert_eq!(s.symbols.len(), 1);
    assert_eq!(s.symbols[0].id, "Device:R");
    assert_eq!(s.symbols[0].device, Device::Resistor);
    assert_eq!(s.symbols[0].description, "Resistor");
    assert_eq!(s.symbols[0].pins.len(), 2);
    // Pin 1 is above the origin in the schematic (y grows downwards).
    assert_eq!(s.symbols[0].pins[0].position.y, -3);
}

#[test]
fn the_imported_divider_is_wired_as_drawn_and_simulates() {
    let s = import(&divider(), "divider").unwrap().schematic;
    let x = extract(&s).unwrap();
    assert!(x.issues.is_empty(), "{:?}", x.issues);
    let text = x.netlist.to_string();
    // R1 joins the supply and `mid`; R2 joins `mid` and ground.
    assert!(text.lines().any(|l| l == "R1 +5V mid 10k"), "{text}");
    assert!(text.lines().any(|l| l == "R2 mid 0 4.7k"), "{text}");
    // The rules check finds nothing wrong with a divider.
    let report = check(&s);
    let errors: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.severity == circuito_erc::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn the_import_round_trips_through_the_circuito_file_format() {
    let s = import(&divider(), "divider").unwrap().schematic;
    let again = circuito_core::schematic::Schematic::from_json(&s.to_json().unwrap()).unwrap();
    assert_eq!(s, again);
}

#[test]
fn rotated_and_mirrored_pins_land_where_kicad_puts_them() {
    // A symbol with three asymmetric pins, placed in all eight orientations.
    let lib = r#"(symbol "Test:U" (property "Reference" "U" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "Value" "U" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "U_1_1"
        (pin input line (at -5.08 2.54 0) (length 1.27) (name "A" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin output line (at 5.08 0 180) (length 1.27) (name "B" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))
        (pin power_in line (at 0 -7.62 90) (length 1.27) (name "V" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27)))))))"#;
    let lib_pins = [(-5.08, 2.54), (5.08, 0.0), (0.0, -7.62)];
    let mut body = Vec::new();
    let mut expected = Vec::new();
    let mut n = 0;
    for angle in [0.0_f64, 90.0, 180.0, 270.0] {
        for mirror in ["", "(mirror x)", "(mirror y)"] {
            n += 1;
            let (px, py) = (127.0 * f64::from(n), 127.0);
            body.push(format!(
                r#"(symbol (lib_id "Test:U") (at {px} {py} {angle}) {mirror} (unit 1) (uuid "u{n}")
    (property "Reference" "U{n}" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "x" (at 0 0 0) (effects (font (size 1.27 1.27)))))"#
            ));
            // KiCad: mirror first (x flips y, y flips x), then turn counter-clockwise by the
            // angle, all with y up; the schematic's y grows downwards.
            let (c, s) = (angle.to_radians().cos(), angle.to_radians().sin());
            let pins: Vec<(i64, i64)> = lib_pins
                .iter()
                .map(|&(x, y)| {
                    let (x, y) = match mirror {
                        "(mirror x)" => (x, -y),
                        "(mirror y)" => (-x, y),
                        _ => (x, y),
                    };
                    let (rx, ry) = (x * c - y * s, x * s + y * c);
                    (
                        ((px + rx) / 1.27).round() as i64,
                        ((py - ry) / 1.27).round() as i64,
                    )
                })
                .collect();
            expected.push(pins);
        }
    }
    let s = import(&sheet(lib, &body.join("\n  ")), "t")
        .unwrap()
        .schematic;
    let res = resolve_nets(&s, &s.library()).unwrap();
    for (pi, want) in expected.iter().enumerate() {
        for (k, w) in want.iter().enumerate() {
            let at = res.pin_points[&PinRef {
                sheet: 0,
                part: pi,
                pin: k,
            }];
            assert_eq!(
                (i64::from(at.x), i64::from(at.y)),
                *w,
                "part {} pin {}",
                pi + 1,
                k + 1
            );
        }
    }
    // The pin types are KiCad's.
    let pins = &s.symbols[0].pins;
    assert_eq!(
        format!("{:?}", pins.iter().map(|p| p.pin_type).collect::<Vec<_>>()),
        "[Input, Output, PowerIn]"
    );
    // The upright, unmirrored one is not rotated.
    assert_eq!(s.sheets[0].parts[0].rotation, Rotation::R0);
}

#[test]
fn diodes_and_transistors_are_simulated_with_their_pins_in_netlist_order() {
    let d = r#"(symbol "Device:D" (property "Reference" "D" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "Value" "D" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "D_1_1"
        (pin passive line (at -3.81 0 0) (length 2.54) (name "K" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 3.81 0 180) (length 2.54) (name "A" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))"#;
    let q = r#"(symbol "Device:Q_NPN_BCE" (property "Reference" "Q" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "Value" "Q_NPN_BCE" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "Q_NPN_BCE_1_1"
        (pin input line (at -5.08 0 0) (length 2.54) (name "B" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 2.54 5.08 270) (length 2.54) (name "C" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))
        (pin passive line (at 2.54 -5.08 90) (length 2.54) (name "E" (effects (font (size 1.27 1.27)))) (number "3" (effects (font (size 1.27 1.27)))))))"#;
    let body = r#"(symbol (lib_id "Device:D") (at 25.4 25.4 0) (unit 1) (uuid "d")
    (property "Reference" "D1" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "1N4148" (at 0 0 0) (effects (font (size 1.27 1.27)))))
  (symbol (lib_id "Device:Q_NPN_BCE") (at 63.5 25.4 0) (unit 1) (uuid "q")
    (property "Reference" "Q1" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "BC547" (at 0 0 0) (effects (font (size 1.27 1.27)))))"#;
    let s = import(&sheet(&format!("{d}\n{q}"), body), "t")
        .unwrap()
        .schematic;
    let by_id = |id: &str| s.symbols.iter().find(|d| d.id == id).unwrap();
    let diode = by_id("Device:D");
    assert_eq!(diode.device, Device::Diode);
    assert_eq!(diode.default_model.as_deref(), Some("D"));
    // The anode (KiCad pin 2) comes first, as the extractor expects.
    assert_eq!(diode.pins[0].name, "A");
    assert_eq!(diode.pins[1].name, "K");
    let npn = by_id("Device:Q_NPN_BCE");
    assert_eq!(npn.device, Device::Npn);
    let order: Vec<&str> = npn.pins.iter().map(|p| &*p.name).collect();
    assert_eq!(order, ["C", "B", "E"]);
}

#[test]
fn parts_without_a_simulation_are_generic_and_left_out_of_the_netlist() {
    let lib = r#"(symbol "MCU:Chip" (property "Reference" "U" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "Value" "Chip" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "Chip_1_1"
        (pin bidirectional line (at -5.08 0 0) (length 2.54) (name "IO") (number "1"))))"#;
    let body = r#"(symbol (lib_id "MCU:Chip") (at 25.4 25.4 0) (unit 1) (uuid "u")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "Chip" (at 0 0 0) (effects (font (size 1.27 1.27)))))"#;
    let s = import(&sheet(lib, body), "t").unwrap().schematic;
    assert_eq!(s.symbols[0].device, Device::Generic);
    let x = extract(&s).unwrap();
    assert!(x.issues.is_empty(), "{:?}", x.issues);
    assert!(!x.netlist.to_string().contains("U1"));
}

#[test]
fn the_units_of_a_multi_unit_symbol_share_a_reference_without_clashing() {
    let lib = r#"(symbol "Amplifier_Operational:Dual" (property "Reference" "U" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (property "Value" "Dual" (at 0 0 0) (effects (font (size 1.27 1.27))))
      (symbol "Dual_1_1" (pin input line (at -5.08 0 0) (length 2.54) (name "+") (number "3")))
      (symbol "Dual_2_1" (pin input line (at -5.08 0 0) (length 2.54) (name "+") (number "5")))
      (symbol "Dual_3_1" (pin power_in line (at 0 5.08 270) (length 2.54) (name "V+") (number "8"))))"#;
    let unit = |n: u32, x: f64| {
        format!(
            r#"(symbol (lib_id "Amplifier_Operational:Dual") (at {x} 25.4 0) (unit {n}) (uuid "u{n}")
    (property "Reference" "U1" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "Dual" (at 0 0 0) (effects (font (size 1.27 1.27)))))"#
        )
    };
    let body = [unit(1, 25.4), unit(2, 50.8), unit(3, 76.2)].join("\n  ");
    let s = import(&sheet(lib, &body), "t").unwrap().schematic;
    assert_eq!(s.symbols.len(), 3);
    let numbers: Vec<String> = s
        .symbols
        .iter()
        .map(|d| d.pins[0].number.to_string())
        .collect();
    assert_eq!(numbers, ["3", "5", "8"]);
    let report = check(&s);
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.rule == circuito_erc::Rule::DuplicateRefdes),
        "{:?}",
        report.violations
    );
}

#[test]
fn buses_and_unknown_symbols_are_reported_not_dropped_silently() {
    let body = r#"(bus (pts (xy 25.4 25.4) (xy 50.8 25.4)) (stroke (width 0) (type default)) (uuid "b"))
  (bus_entry (at 25.4 25.4) (size 2.54 2.54) (stroke (width 0) (type default)) (uuid "e"))
  (label "D[0..7]" (at 25.4 25.4 0) (effects (font (size 1.27 1.27))) (uuid "bl"))
  (symbol (lib_id "Nowhere:X") (at 25.4 25.4 0) (unit 1) (uuid "x")
    (property "Reference" "X1" (at 0 0 0) (effects (font (size 1.27 1.27)))))"#;
    let imp = import(&sheet("", body), "t").unwrap();
    let all = imp.warnings.join("\n");
    assert!(all.contains("bus(es) not imported"), "{all}");
    assert!(all.contains("bus entrie(s) not imported"), "{all}");
    assert!(all.contains("bus label(s) not imported"), "{all}");
    assert!(
        all.contains("Nowhere:X") && all.contains("not defined"),
        "{all}"
    );
    assert!(imp.schematic.sheets[0].parts.is_empty());
}

#[test]
fn points_off_the_grid_are_moved_and_counted_once() {
    let body = r#"(wire (pts (xy 25.5 25.4) (xy 50.8 25.4)) (stroke (width 0) (type default)) (uuid "w"))
  (junction (at 25.55 25.4) (diameter 0) (color 0 0 0 0) (uuid "j"))"#;
    let imp = import(&sheet("", body), "t").unwrap();
    let off: Vec<_> = imp
        .warnings
        .iter()
        .filter(|w| w.contains("not on the 1.27 mm grid"))
        .collect();
    assert_eq!(off.len(), 1, "{:?}", imp.warnings);
    assert!(off[0].starts_with("2 point(s)"), "{}", off[0]);
}

#[test]
fn a_hierarchy_is_joined_by_sheet_pins_and_read_through_the_loader() {
    let root = sheet(
        "",
        r#"(sheet (at 25.4 25.4) (size 25.4 12.7) (uuid "s")
    (property "Sheetname" "Power" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Sheetfile" "sub/power.kicad_sch" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (pin "VIN" input (at 25.4 30.48 180) (effects (font (size 1.27 1.27))) (uuid "p")))"#,
    );
    let child = sheet(
        "",
        r#"(hierarchical_label "VIN" (shape input) (at 12.7 12.7 0) (effects (font (size 1.27 1.27))) (uuid "h"))
  (label "local" (at 12.7 12.7 0) (effects (font (size 1.27 1.27))) (uuid "l"))"#,
    );
    let mut asked = Vec::new();
    let mut loader = |path: &str| -> Result<String, String> {
        asked.push(path.to_string());
        Ok(child.clone())
    };
    let imp = import_with(&root, "top", Some(&mut loader)).unwrap();
    assert_eq!(asked, ["sub/power.kicad_sch"]);
    let s = &imp.schematic;
    assert_eq!(s.sheets.len(), 2);
    assert_eq!(s.sheets[0].name, "top");
    assert_eq!(s.sheets[1].name, "Power");
    // Both ends carry the same global name, so the nets meet.
    assert_eq!(s.sheets[0].labels[0].name, "Power/VIN");
    assert_eq!(s.sheets[0].labels[0].scope, LabelScope::Global);
    let names: Vec<_> = s.sheets[1]
        .labels
        .iter()
        .map(|l| (l.name.as_str(), l.scope))
        .collect();
    assert_eq!(
        names,
        [
            ("Power/VIN", LabelScope::Global),
            ("local", LabelScope::Local)
        ]
    );
    let res = resolve_nets(s, &s.library()).unwrap();
    // The sheet pin (sheet 0) and the hierarchical label (sheet 1) are one net, and the local
    // label that sits on the same point as the hierarchical one joins it.
    let joined = res
        .nets
        .iter()
        .find(|n| n.labels.iter().any(|l| l.sheet == 0));
    assert_eq!(joined.map(|n| n.labels.len()), Some(3));
}

#[test]
fn sheets_that_cannot_be_read_are_warnings() {
    let root = sheet(
        "",
        r#"(sheet (at 25.4 25.4) (size 25.4 12.7) (uuid "s")
    (property "Sheetname" "Up" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Sheetfile" "../outside.kicad_sch" (at 0 0 0) (effects (font (size 1.27 1.27)))))
  (sheet (at 25.4 50.8) (size 25.4 12.7) (uuid "t")
    (property "Sheetname" "Loop" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Sheetfile" "loop.kicad_sch" (at 0 0 0) (effects (font (size 1.27 1.27)))))"#,
    );
    let looping = sheet(
        "",
        r#"(sheet (at 25.4 25.4) (size 25.4 12.7) (uuid "s")
    (property "Sheetname" "Again" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Sheetfile" "loop.kicad_sch" (at 0 0 0) (effects (font (size 1.27 1.27)))))"#,
    );
    let mut loader = |_: &str| -> Result<String, String> { Ok(looping.clone()) };
    let imp = import_with(&root, "t", Some(&mut loader)).unwrap();
    let all = imp.warnings.join("\n");
    assert!(all.contains("cannot be read from here"), "{all}");
    assert!(all.contains("includes it again"), "{all}");
    assert_eq!(
        imp.schematic.sheets.len(),
        2,
        "the root and one loop.kicad_sch"
    );
    // Without a loader the inside of a sheet is reported, not guessed.
    let imp = import(&root, "t").unwrap();
    assert!(
        imp.warnings.iter().any(|w| w.contains("not read here")),
        "{:?}",
        imp.warnings
    );
}

#[test]
fn files_that_are_not_schematics_or_are_hostile_fail_with_an_error() {
    assert!(matches!(
        import("(kicad_pcb (version 1))", "t"),
        Err(Error::WrongKind { .. })
    ));
    assert!(matches!(
        import("not a list", "t"),
        Err(Error::Syntax { .. })
    ));
    assert!(import("", "t").is_err());
    let huge = r#"(kicad_sch (wire (pts (xy 1e300 0) (xy 0 0))))"#;
    assert!(matches!(import(huge, "t"), Err(Error::Invalid { .. })));
    let deep = format!("(kicad_sch {}{})", "(".repeat(5000), ")".repeat(5000));
    assert!(import(&deep, "t").is_err());
    // A symbol with no position or a missing definition is skipped, not a panic.
    let odd = sheet(
        "",
        r#"(symbol (lib_id "A:B")) (wire (pts (xy 1))) (label) (junction) (sheet)"#,
    );
    assert!(import(&odd, "t").is_ok());
}
