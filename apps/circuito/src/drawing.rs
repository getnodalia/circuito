// SPDX-License-Identifier: MIT OR Apache-2.0
//! How the preferences shape a drawing: the sheet it is on, the marks of the grid, and how heavy
//! its lines and how large its words are. The schematic and the board share it.

use std::borrow::Cow;

use circuito_app::settings::{GridStyle, Paper, Settings};
use egui::{pos2, vec2, Color32, FontFamily, FontId, Painter, Rect, Stroke};
use nodalia_theme::engineering::{self as eng, Look};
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

/// The width of a wire or of a symbol's line at `zoom` points a grid unit.
pub fn line_width(s: &Settings, zoom: f32) -> f32 {
    (zoom * 0.13).clamp(1.1, 2.4) * s.wire_weight.factor()
}

/// The radius of a junction dot. It never goes under the wire it joins.
pub fn junction_radius(s: &Settings, zoom: f32) -> f32 {
    ((zoom * 0.2).clamp(2.0, 5.0) * s.junction_size.factor()).max(line_width(s, zoom))
}

/// The face of references, values and names.
pub fn font(s: &Settings, zoom: f32) -> FontId {
    let size = (zoom * 0.8).clamp(8.0, 15.0) * f32::from(s.drawing_text) / 100.0;
    FontId::new(size, FontFamily::Monospace)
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

#[cfg(test)]
mod tests {
    use super::*;
    use circuito_app::settings::Weight;
    use nodalia_theme::for_egui::color;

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
}
