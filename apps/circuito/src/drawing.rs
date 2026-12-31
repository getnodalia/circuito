// SPDX-License-Identifier: MIT OR Apache-2.0
//! How the preferences shape a drawing: the sheet it is on, the marks of the grid, and how heavy
//! its lines and how large its words are. The schematic and the board share it.

use std::borrow::Cow;

use circuito_app::settings::{GridStyle, Paper, Settings};
use egui::{pos2, vec2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use nodalia_theme::engineering::{self as eng, Look};
use nodalia_theme::for_egui::color;
use nodalia_theme::Accent;

use crate::app::mode_for;

/// The colours the sheet is drawn with: the interface's, unless the person wants the schematic on
/// light or dark paper whatever the theme.
pub fn paper<'a>(look: &'a Look, s: &Settings) -> Cow<'a, Look> {
    let dark = match s.paper {
        Paper::Theme => return Cow::Borrowed(look),
        Paper::Light => false,
        Paper::Dark => true,
    };
    Cow::Owned(Look::new(eng::palette(
        mode_for(dark, s.high_contrast),
        Accent::Circuito,
    )))
}

/// The sheet itself: the window's own surface, so the panels float on it.
pub fn sheet(look: &Look) -> Color32 {
    color(look.palette.surface_window)
}

/// The marks of the grid: faint, and still there on white paper.
pub fn grid_ink(look: &Look) -> Color32 {
    let p = &look.palette;
    if light(look) {
        color(p.border_default)
    } else {
        color(p.border_subtle)
    }
}

fn light(look: &Look) -> bool {
    color(look.palette.surface_panel).intensity() > 0.5
}

/// The width of a wire or of a symbol's line at `zoom` points a grid unit.
pub fn line_width(s: &Settings, zoom: f32) -> f32 {
    (zoom * 0.13).clamp(1.1, 2.4) * s.wire_weight.factor()
}

/// The radius of a junction dot. It never goes under the wire it joins.
pub fn junction_radius(s: &Settings, zoom: f32) -> f32 {
    ((zoom * 0.2).clamp(2.0, 5.0) * s.junction_size.factor()).max(line_width(s, zoom))
}

/// The face of values and names.
pub fn font(s: &Settings, zoom: f32) -> FontId {
    let size = (zoom * 0.95).clamp(8.0, 15.0) * f32::from(s.drawing_text) / 100.0;
    FontId::new(size, FontFamily::Proportional)
}

/// The face of references, a little heavier than the values beside them.
pub fn strong(s: &Settings, zoom: f32) -> FontId {
    FontId::new(font(s, zoom).size, FontFamily::Name(eng::SEMIBOLD.into()))
}

/// Draw the marks of a grid whose lines cross at every one of `xs` and `ys` (points of the
/// screen).
pub fn grid(painter: &Painter, rect: Rect, xs: &[f32], ys: &[f32], style: GridStyle, ink: Color32) {
    if style == GridStyle::Lines {
        let stroke = Stroke::new(1.0, ink.gamma_multiply(0.7));
        for x in xs {
            painter.vline(*x, rect.y_range(), stroke);
        }
        for y in ys {
            painter.hline(rect.x_range(), *y, stroke);
        }
        return;
    }
    for x in xs {
        for y in ys {
            let at = pos2(*x, *y);
            if !rect.contains(at) {
                continue;
            }
            let mark = |size| painter.rect_filled(Rect::from_center_size(at, size), 0.0, ink);
            if style == GridStyle::Crosses {
                mark(vec2(7.0, 1.0));
                mark(vec2(1.0, 7.0));
            } else {
                mark(vec2(1.8, 1.8));
            }
        }
    }
}

/// Where a tag of `size` goes beside one of the `runs` of a wire (longest first) without covering
/// anything in `taken`: the middle of a run is tried first, then towards its ends, on both sides.
pub fn beside(runs: &[(Pos2, Pos2)], size: Vec2, taken: &[Rect]) -> Option<Rect> {
    const GAP: f32 = 5.0;
    for (a, b) in runs {
        let upright = (b.y - a.y).abs() > (b.x - a.x).abs();
        let away = if upright {
            vec2(size.x / 2.0 + GAP, 0.0)
        } else {
            vec2(0.0, -size.y / 2.0 - GAP)
        };
        for along in [0.5, 0.35, 0.65, 0.2, 0.8, 0.0, 1.0] {
            let at = *a + (*b - *a) * along;
            for side in [away, -away] {
                let tag = Rect::from_center_size(at + side, size);
                if !taken.iter().any(|t| t.intersects(tag)) {
                    return Some(tag);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use circuito_app::settings::Weight;

    #[test]
    fn a_junction_is_never_thinner_than_its_wire() {
        for wire in Weight::ALL {
            for dot in Weight::ALL {
                let s = Settings {
                    wire_weight: wire,
                    junction_size: dot,
                    ..Settings::default()
                };
                for zoom in [1.0, 8.0, 60.0] {
                    assert!(junction_radius(&s, zoom) * 2.0 > line_width(&s, zoom));
                }
            }
        }
    }

    #[test]
    fn the_paper_does_not_follow_the_theme_when_told_not_to() {
        let dark = Look::new(eng::palette(mode_for(true, false), Accent::Circuito));
        let mut s = Settings::default();
        assert_eq!(paper(&dark, &s).palette, dark.palette);
        s.paper = Paper::Light;
        let light = paper(&dark, &s);
        assert!(
            color(light.palette.surface_sunken).intensity()
                > color(dark.palette.surface_sunken).intensity()
        );
    }

    #[test]
    fn the_grid_reads_on_the_sheet_in_both_themes() {
        for dark in [false, true] {
            let look = Look::new(eng::palette(mode_for(dark, false), Accent::Circuito));
            let gap = (sheet(&look).intensity() - grid_ink(&look).intensity()).abs();
            assert!(gap > 0.05, "dark {dark}: {gap}");
        }
    }

    #[test]
    fn every_grid_style_draws() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(60.0, 60.0));
        for style in [GridStyle::Dots, GridStyle::Lines, GridStyle::Crosses] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let at = [10.0, 30.0, 50.0];
                grid(ui.painter(), rect, &at, &at, style, Color32::WHITE);
            });
            assert!(!out.shapes.is_empty(), "{style:?}");
            out.textures_delta.clear();
        }
    }

    #[test]
    fn a_tag_keeps_off_what_is_drawn_and_gives_up_when_there_is_no_room() {
        let run = [(pos2(0.0, 0.0), pos2(200.0, 0.0))];
        let size = vec2(40.0, 14.0);
        let free = beside(&run, size, &[]).unwrap();
        assert_eq!((free.center().x, free.max.y), (100.0, -5.0));
        // A word over the middle of the wire sends it to the other side of the wire.
        let word = Rect::from_center_size(pos2(100.0, -10.0), vec2(30.0, 12.0));
        let moved = beside(&run, size, &[word]).unwrap();
        assert_eq!((moved.center().x, moved.min.y), (100.0, 5.0));
        assert!(!moved.intersects(word));
        let all = Rect::from_center_size(pos2(100.0, 0.0), vec2(900.0, 900.0));
        assert_eq!(beside(&run, size, &[all]), None);
        assert_eq!(beside(&[], size, &[]), None);
    }
}
