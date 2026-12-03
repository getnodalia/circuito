// SPDX-License-Identifier: MIT OR Apache-2.0
//! The board painted like a finished one, seen from the top: laminate and solder mask, copper
//! showing through the mask, gold pads, plated holes, white silkscreen and the parts standing on it
//! with a little height and a shadow. The board canvas calls [`draw`] for this look and paints the
//! layer-by-layer one itself.
//!
//! It draws from the same [`Scene`] as the other look, so what you click, pick and light up is the
//! same thing; only the paint differs. It is a picture of a board, not a 3D model, and the parts are
//! blocks sized from the footprint (see `boardlook`).

use std::collections::HashMap;

use circuito_app::boardlook::{self, Body, Kind, Rgb};
use circuito_app::pcbview::{Item, Prim, Pt, Role, Scene};
use circuito_app::workspace::Open;
use circuito_pcb::board::Board;
use circuito_pcb::layer::Layer;
use egui::epaint::{Mesh, Vertex};
use egui::{vec2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2};
use nodalia_theme::engineering::Look as Theme;
use nodalia_theme::for_egui::color;

use crate::boardcanvas::Frame;

fn rgb(c: Rgb) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn rgba(c: Rgb, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a)
}

fn tint(c: Rgb, toward: Rgb, t: f32) -> Color32 {
    rgb(boardlook::mix(c, toward, t))
}

const WHITE: Rgb = [255, 255, 255];
const BLACK: Rgb = [0, 0, 0];

fn visible(frame: &Frame, rect: Rect, item: &Item) -> bool {
    Rect::from_two_pos(frame.at(item.min), frame.at(item.max))
        .expand(2.0)
        .intersects(rect)
}

/// Flat triangles in one colour, shifted by `off` screen points.
fn tris(mesh: &mut Mesh, frame: &Frame, t: &[[Pt; 3]], c: Color32, off: Vec2) {
    for tri in t {
        let base = mesh.vertices.len() as u32;
        for v in tri {
            mesh.vertices.push(Vertex {
                pos: frame.at(*v) + off,
                uv: egui::epaint::WHITE_UV,
                color: c,
            });
        }
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
}

/// The edges that belong to one triangle only: the outline of a filled shape.
fn outline(t: &[[Pt; 3]]) -> Vec<(Pt, Pt)> {
    type Key = ((i32, i32), (i32, i32));
    let q = |p: Pt| ((p.0 * 1000.0).round() as i32, (p.1 * 1000.0).round() as i32);
    let mut seen: HashMap<Key, (u32, Pt, Pt)> = HashMap::new();
    for tri in t {
        for i in 0..3 {
            let (a, b) = (tri[i], tri[(i + 1) % 3]);
            let key = if q(a) <= q(b) {
                (q(a), q(b))
            } else {
                (q(b), q(a))
            };
            seen.entry(key).or_insert((0, a, b)).0 += 1;
        }
    }
    seen.into_values()
        .filter(|(n, _, _)| *n == 1)
        .map(|(_, a, b)| (a, b))
        .collect()
}

fn line(painter: &Painter, frame: &Frame, a: Pt, b: Pt, px: f32, c: Color32) {
    let (pa, pb) = (frame.at(a), frame.at(b));
    painter.line_segment([pa, pb], Stroke::new(px, c));
    if px > 2.5 {
        painter.circle_filled(pa, px / 2.0, c);
        painter.circle_filled(pb, px / 2.0, c);
    }
}

/// Lines and discs of one colour, as shapes; the triangles go to `mesh`.
#[allow(clippy::too_many_arguments)]
fn paint_prim(
    painter: &Painter,
    frame: &Frame,
    mesh: &mut Mesh,
    prim: &Prim,
    c: Color32,
    grow_px: f32,
    zoom: f32,
) {
    match prim {
        Prim::Tris(t) => tris(mesh, frame, t, c, Vec2::ZERO),
        Prim::Line { a, b, width } => {
            line(painter, frame, *a, *b, (width * zoom).max(1.0) + grow_px, c)
        }
        Prim::Disc { c: at, d } => {
            painter.circle_filled(frame.at(*at), (d * zoom / 2.0).max(0.7) + grow_px / 2.0, c);
        }
    }
}

/// Draw `board` as a finished one.
pub fn draw(
    painter: &Painter,
    theme: &Theme,
    frame: &Frame,
    rect: Rect,
    scene: &Scene,
    doc: &Open,
    board: &Board,
) {
    let state = &doc.pcb;
    let kind = state.mask;
    let (mask, track, pour) = (kind.mask(), kind.track(), kind.pour());
    let zoom = frame.view.zoom;
    let lit = state.net;
    let hidden = |l: Layer| state.hidden.contains(&l);
    let accent = color(theme.palette.accent_default);
    // With a net lit, everything else sinks into the mask.
    let dimmed = |item: &Item, base: Rgb| -> Color32 {
        match lit {
            Some(n) if item.net != Some(n) => tint(base, mask, 0.78),
            _ => rgb(base),
        }
    };

    // The board: a soft shadow, then the mask over the laminate.
    let corners_of_bounds;
    let body: &[[Pt; 3]] = if scene.body.is_empty() {
        corners_of_bounds = scene
            .bounds
            .map(|b| {
                let (x0, y0, x1, y1) = (b.min.0 - 1.5, b.min.1 - 1.5, b.max.0 + 1.5, b.max.1 + 1.5);
                vec![
                    [(x0, y0), (x1, y0), (x1, y1)],
                    [(x0, y0), (x1, y1), (x0, y1)],
                ]
            })
            .unwrap_or_default();
        &corners_of_bounds
    } else {
        &scene.body
    };
    let lift = (zoom / 8.0).clamp(0.35, 1.0);
    for (dx, dy, alpha) in [(2.0, 3.0, 34u8), (5.0, 7.0, 26), (9.0, 12.0, 16)] {
        let mut shadow = Mesh::with_texture(TextureId::default());
        tris(
            &mut shadow,
            frame,
            body,
            Color32::from_black_alpha(alpha),
            vec2(dx, dy) * lift,
        );
        painter.add(Shape::mesh(shadow));
    }
    let mut mesh = Mesh::with_texture(TextureId::default());
    tris(&mut mesh, frame, body, rgb(mask), Vec2::ZERO);
    painter.add(Shape::mesh(mesh));

    // The cut edge, where the laminate shows.
    if !hidden(Layer::EdgeCuts) {
        for item in scene.layers.get(&Layer::EdgeCuts).into_iter().flatten() {
            if let Prim::Line { a, b, .. } = &item.prim {
                if !visible(frame, rect, item) {
                    continue;
                }
                let w = (0.3 * zoom).max(2.0);
                line(
                    painter,
                    frame,
                    *a,
                    *b,
                    w + 1.8,
                    Color32::from_black_alpha(120),
                );
                line(painter, frame, *a, *b, w, rgb(boardlook::LAMINATE));
            }
        }
    }

    // Copper on the back shows faintly through the board.
    for layer in board.copper_stack() {
        if layer == Layer::FCu || hidden(layer) {
            continue;
        }
        let mut ghost = Mesh::with_texture(TextureId::default());
        for item in scene.layers.get(&layer).into_iter().flatten() {
            if !matches!(item.role, Role::Track | Role::Pour) || !visible(frame, rect, item) {
                continue;
            }
            paint_prim(
                painter,
                frame,
                &mut ghost,
                &item.prim,
                rgba(track, 46),
                0.0,
                zoom,
            );
        }
        painter.add(Shape::mesh(ghost));
    }

    // Copper under the mask on the top side: pours, tracks (with a darker rim), vias.
    if !hidden(Layer::FCu) {
        let items = scene
            .layers
            .get(&Layer::FCu)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let seen = || items.iter().filter(|i| visible(frame, rect, i));
        let mut m = Mesh::with_texture(TextureId::default());
        for item in seen().filter(|i| i.role == Role::Pour) {
            paint_prim(
                painter,
                frame,
                &mut m,
                &item.prim,
                dimmed(item, pour),
                0.0,
                zoom,
            );
        }
        painter.add(Shape::mesh(m));
        let rim = boardlook::mix(track, mask, 0.6);
        for item in seen().filter(|i| i.role == Role::Track) {
            let c = match lit {
                Some(n) if item.net == Some(n) => accent.gamma_multiply(0.55),
                Some(_) => tint(rim, mask, 0.78),
                None => rgb(rim),
            };
            let mut none = Mesh::default();
            paint_prim(painter, frame, &mut none, &item.prim, c, 1.8, zoom);
        }
        for item in seen().filter(|i| i.role == Role::Track) {
            let c = match lit {
                Some(n) if item.net == Some(n) => accent,
                _ => dimmed(item, track),
            };
            let mut none = Mesh::default();
            paint_prim(painter, frame, &mut none, &item.prim, c, 0.0, zoom);
        }
        let via_face = boardlook::mix(track, WHITE, 0.14);
        for item in seen().filter(|i| i.role == Role::Via) {
            if let Prim::Disc { c, d } = &item.prim {
                let (at, r) = (frame.at(*c), (d * zoom / 2.0).max(1.0));
                painter.circle_filled(
                    at,
                    r + 0.9,
                    tint(
                        rim,
                        mask,
                        if lit.is_some() && item.net != lit {
                            0.78
                        } else {
                            0.0
                        },
                    ),
                );
                painter.circle_filled(at, r, dimmed(item, via_face));
            }
        }
        for item in seen().filter(|i| i.role == Role::Keepout) {
            let mut none = Mesh::default();
            paint_prim(
                painter,
                frame,
                &mut none,
                &item.prim,
                color(theme.palette.status_warning_fg).gamma_multiply(0.7),
                0.0,
                zoom,
            );
        }

        // Pads: bare gold, with a darker rim where the mask opens.
        let gold = |item: &Item| match lit {
            Some(n) if item.net == Some(n) => boardlook::mix(boardlook::GOLD, WHITE, 0.35),
            Some(_) => boardlook::mix(boardlook::GOLD, mask, 0.7),
            None => boardlook::GOLD,
        };
        let edge = |item: &Item| match lit {
            Some(n) if item.net != Some(n) => boardlook::mix(boardlook::GOLD_EDGE, mask, 0.7),
            _ => boardlook::GOLD_EDGE,
        };
        for item in seen().filter(|i| i.role == Role::Pad) {
            match &item.prim {
                Prim::Tris(t) => {
                    if (item.max.0 - item.min.0) * zoom > 4.0 {
                        for (a, b) in outline(t) {
                            line(painter, frame, a, b, 1.6, rgb(edge(item)));
                        }
                    }
                }
                other => {
                    let mut none = Mesh::default();
                    paint_prim(painter, frame, &mut none, other, rgb(edge(item)), 2.2, zoom);
                }
            }
        }
        let mut m = Mesh::with_texture(TextureId::default());
        for item in seen().filter(|i| i.role == Role::Pad) {
            paint_prim(
                painter,
                frame,
                &mut m,
                &item.prim,
                rgb(gold(item)),
                0.0,
                zoom,
            );
        }
        painter.add(Shape::mesh(m));
    }

    // Plated holes: a dark barrel with a darker throat.
    for item in &scene.holes {
        if !visible(frame, rect, item) {
            continue;
        }
        match &item.prim {
            Prim::Disc { c, d } => {
                let (at, r) = (frame.at(*c), (d * zoom / 2.0).max(0.8));
                painter.circle_filled(at, r, rgb(boardlook::BARREL));
                if r > 3.0 {
                    painter.circle_filled(
                        at + vec2(r * 0.12, r * 0.12),
                        r * 0.72,
                        Color32::from_black_alpha(235),
                    );
                    painter.circle_stroke(at, r, Stroke::new(1.0, rgba(boardlook::GOLD_EDGE, 200)));
                }
            }
            Prim::Line { a, b, width } => {
                line(
                    painter,
                    frame,
                    *a,
                    *b,
                    (width * zoom).max(1.0),
                    rgb(boardlook::BARREL),
                );
            }
            Prim::Tris(_) => {}
        }
    }

    // The parts.
    for body in &scene.bodies {
        paint_body(painter, frame, rect, body, zoom, lit.is_some());
    }

    // Silkscreen on top of everything but the holes' view.
    if !hidden(Layer::FSilk) {
        let ink = kind.silk();
        let alpha = if lit.is_some() { 110 } else { 240 };
        let mut m = Mesh::with_texture(TextureId::default());
        for item in scene.layers.get(&Layer::FSilk).into_iter().flatten() {
            if visible(frame, rect, item) {
                paint_prim(
                    painter,
                    frame,
                    &mut m,
                    &item.prim,
                    rgba(ink, alpha),
                    0.0,
                    zoom,
                );
            }
        }
        painter.add(Shape::mesh(m));
    }
}

/// A part: a shadow on the board, a dark wall under a lit face, metal ends or pins, a dot and a
/// marking where the part has them.
fn paint_body(painter: &Painter, frame: &Frame, rect: Rect, body: &Body, zoom: f32, dim: bool) {
    let pts: Vec<Pos2> = body.corners.iter().map(|c| frame.at(*c)).collect();
    let bounds = Rect::from_points(&pts).expand(24.0);
    if !bounds.intersects(rect) {
        return;
    }
    let (face, wall) = body.kind.colours();
    let fade = if dim { 0.55 } else { 1.0 };
    let k = (0.11 * zoom).clamp(1.0, 7.0);
    let d = vec2(k * 0.8, k);
    let shift = |off: Vec2| -> Vec<Pos2> { pts.iter().map(|p| *p + off).collect() };
    let centre = pts.iter().fold(Vec2::ZERO, |s, p| s + p.to_vec2()) / pts.len().max(1) as f32;
    // Shadow on the board.
    painter.add(Shape::convex_polygon(
        shift(d * 2.3),
        Color32::from_black_alpha((70.0 * fade) as u8),
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        shift(d * 3.4),
        Color32::from_black_alpha((32.0 * fade) as u8),
        Stroke::NONE,
    ));
    // The wall: the face moved down, joined to the face by one quad per edge.
    let wall_c = rgb(wall);
    painter.add(Shape::convex_polygon(shift(d), wall_c, Stroke::NONE));
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        painter.add(Shape::convex_polygon(
            vec![a, b, b + d, a + d],
            wall_c,
            Stroke::new(0.5, wall_c),
        ));
    }
    // The face, with a light edge towards the lamp (top left) and a dark one away from it.
    painter.add(Shape::convex_polygon(
        pts.clone(),
        rgb(face),
        Stroke::new(1.0, tint(face, BLACK, 0.45)),
    ));
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let out = ((a.to_vec2() + b.to_vec2()) / 2.0 - centre).normalized();
        let toward_lamp = out.x * -0.6 + out.y * -0.8;
        if toward_lamp > 0.35 {
            painter.line_segment([a, b], Stroke::new(1.0, rgba(WHITE, 70)));
        }
    }
    // Metal ends of a chip.
    for cap in &body.ends {
        let q: Vec<Pos2> = cap.iter().map(|c| frame.at(*c)).collect();
        painter.add(Shape::convex_polygon(
            q,
            Color32::from_rgb(196, 198, 204),
            Stroke::new(0.8, Color32::from_rgb(110, 112, 118)),
        ));
    }
    // Pins of a header, standing proud of the plastic.
    for pin in &body.pins {
        let at = frame.at(*pin);
        let half = (0.32 * zoom).max(1.2);
        let r = Rect::from_center_size(at, vec2(half * 2.0, half * 2.0));
        painter.rect_filled(
            r.translate(vec2(0.8, 1.0)),
            1.0,
            Color32::from_black_alpha(90),
        );
        painter.rect_filled(r, 1.0, rgb(boardlook::GOLD));
        painter.rect_stroke(
            r,
            1.0,
            Stroke::new(0.8, rgb(boardlook::GOLD_EDGE)),
            egui::StrokeKind::Inside,
        );
        painter.circle_filled(
            at - vec2(half * 0.25, half * 0.25),
            (half * 0.28).max(0.6),
            rgba(WHITE, 150),
        );
    }
    // Pin 1 dot and the marking of a chip.
    if let Some(p) = body.pin1 {
        painter.circle_filled(frame.at(p), (0.22 * zoom).max(1.3), tint(face, WHITE, 0.4));
    }
    if matches!(body.kind, Kind::Chip) && !body.value.is_empty() && zoom > 14.0 {
        let b = Rect::from_points(&pts);
        let size = (b.width().min(b.height()) * 0.2).clamp(7.0, 16.0);
        let galley = painter.layout_no_wrap(
            body.value.clone(),
            FontId::proportional(size),
            rgba([176, 178, 186], 190),
        );
        if galley.size().x < b.width() * 0.8 && galley.size().y < b.height() * 0.8 {
            painter.galley(b.center() - galley.size() / 2.0, galley, Color32::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outline_of_a_square_is_its_four_sides() {
        let t = [
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)],
            [(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
        ];
        assert_eq!(outline(&t).len(), 4);
    }

    #[test]
    fn two_squares_that_touch_have_no_inner_edge() {
        let a = [
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)],
            [(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
        ];
        let b: Vec<[Pt; 3]> = a.iter().map(|t| t.map(|p| (p.0 + 1.0, p.1))).collect();
        let both: Vec<[Pt; 3]> = a.iter().chain(b.iter()).cloned().collect();
        assert_eq!(outline(&both).len(), 6);
    }
}
