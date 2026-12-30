// SPDX-License-Identifier: MIT OR Apache-2.0
//! The files Circuito opens are the files its installers say it opens: the Linux MIME package and
//! `.desktop`, the macOS document types and the Windows registrations name the same extensions.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use circuito_app::document::{
    Circuit, Drawing, Module, BOARD_EXTENSIONS, KICAD_BOARD_EXTENSIONS, KICAD_EXTENSIONS,
    SCHEMATIC_EXTENSIONS, SCRIPT_EXTENSIONS, SPICE_EXTENSIONS,
};

fn packaging(path: &str) -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packaging")
        .join(path);
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
}

/// Every extension Circuito opens, except `.net`: too generic a name to offer the app for.
fn associated() -> Vec<&'static str> {
    SCHEMATIC_EXTENSIONS
        .iter()
        .chain(SCRIPT_EXTENSIONS.iter())
        .chain(BOARD_EXTENSIONS.iter())
        .chain(KICAD_EXTENSIONS.iter())
        .chain(KICAD_BOARD_EXTENSIONS.iter())
        .chain(SPICE_EXTENSIONS.iter().filter(|e| **e != "net"))
        .copied()
        .collect()
}

#[test]
fn every_installer_names_every_associated_extension() {
    let mime = packaging("linux/dev.danielmiguelt.Circuito.mime.xml");
    let plist = packaging("macos/Info.plist.in");
    let wix = packaging("windows/circuito.wxs");
    for ext in associated() {
        assert!(
            mime.contains(&format!("pattern=\"*.{ext}\"")),
            "mime.xml: .{ext}"
        );
        assert!(
            plist.contains(&format!("<string>{ext}</string>")),
            "Info.plist.in: .{ext}"
        );
        assert!(
            wix.contains(&format!("Name=\".{ext}\""))
                || wix.contains(&format!("Extension Id=\"{ext}\"")),
            "circuito.wxs: .{ext}"
        );
    }
}

#[test]
fn the_desktop_entry_lists_every_declared_mime_type() {
    let mime = packaging("linux/dev.danielmiguelt.Circuito.mime.xml");
    let desktop = packaging("linux/dev.danielmiguelt.Circuito.desktop");
    let line = desktop
        .lines()
        .find_map(|l| l.strip_prefix("MimeType="))
        .expect("MimeType=");
    for part in mime.split("<mime-type type=\"").skip(1) {
        let name = part.split('"').next().unwrap_or_default();
        assert!(line.split(';').any(|m| m == name), "{name}");
    }
}

/// `.cir` is both Circuito's schematic and a SPICE deck: the content decides which.
#[test]
fn a_cir_file_is_told_apart_by_its_content() {
    let dir = std::env::temp_dir().join(format!("circuito-cir-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let schematic = dir.join("drawn.cir");
    std::fs::write(
        &schematic,
        include_str!("../../../examples/divider.circuito"),
    )
    .unwrap();
    let deck = dir.join("deck.cir");
    std::fs::write(&deck, "divider\nV1 in 0 1\nR1 in 0 1k\n.op\n.end\n").unwrap();
    assert_eq!(Module::of_path(&schematic), Module::Schematic);
    assert_eq!(Module::of_path(&deck), Module::Spice);
    assert!(Circuit::open(&schematic).unwrap().schematic.is_some());
    assert!(Circuit::open(&deck).unwrap().schematic.is_none());
    assert!(Drawing::read(&schematic).is_ok());
    assert!(Drawing::read(&deck).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
