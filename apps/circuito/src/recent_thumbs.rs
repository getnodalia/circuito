// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pictures of the recent files on Home: a schematic's first sheet or the board, drawn by the
//! canvas's own code on the background thread of `nodalia_theme::thumbs`, which keeps them on disk.

use std::path::Path;
use std::sync::Arc;

use circuito_app::document::Drawing;
use nodalia_theme::engineering::{self as eng, Look};
use nodalia_theme::for_egui::color;
use nodalia_theme::thumbs::{self, Thumbnail, Thumbs};
use nodalia_theme::{Accent, Mode};

use crate::{boardcanvas, canvas};

/// The canvas the picture is drawn on, in points: the shape of Home's frame at twice its size.
/// Drawn small on purpose, so lines keep their weight.
const CANVAS: (u32, u32) = (124, 80);

pub fn new() -> Thumbs {
    Thumbs::new("circuito", Arc::new(render))
}

/// The picture of the file at `path`, on paper whatever the theme (it is kept on disk).
fn render(path: &Path) -> Option<Thumbnail> {
    let drawing = Drawing::read(path).ok()?;
    let look = Look::new(eng::palette(Mode::Light, Accent::Circuito));
    let paper = color(look.palette.surface_raised);
    thumbs::paint(
        CANVAS.0,
        CANVAS.1,
        None,
        paper,
        |painter, rect| match &drawing {
            Drawing::Schematic(s) => canvas::file_picture(painter, &look, rect, s),
            Drawing::Board(b) => boardcanvas::preview(painter, &look, rect, b),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    /// How many colours a picture has: a blank one has a single one.
    fn colours(t: &Thumbnail) -> usize {
        t.rgba
            .chunks(4)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    #[test]
    fn schematics_and_boards_get_a_picture_and_decks_do_not() {
        for name in [
            "common-emitter.circ",
            "divider.circuito",
            "demo-board.circuito-pcb",
        ] {
            let t = render(&example(name)).unwrap_or_else(|| panic!("{name}: no picture"));
            assert_eq!((t.width, t.height), CANVAS, "{name}");
            assert!(colours(&t) > 8, "{name}: {} colours", colours(&t));
        }
        assert_eq!(render(&example("rc-lowpass.cir")), None);
    }

    #[test]
    fn a_damaged_or_missing_file_has_no_picture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.circuito-pcb");
        std::fs::write(&path, "{\"name\": [").unwrap();
        assert_eq!(render(&path), None);
        assert_eq!(render(&dir.path().join("gone.circuito")), None);
    }
}
