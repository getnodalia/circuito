// SPDX-License-Identifier: MIT OR Apache-2.0
//! The board canvas: copper, silkscreen and the board edge painted layer by layer from the
//! scene, panned with a drag and zoomed with the wheel or a pinch. A click lights up the net
//! under the pointer (or picks a footprint); what the design rules check found is ringed in the
//! danger and warning colours. The board is only looked at here: nothing on this canvas edits it.

use circuito_app::geometry::View;
use circuito_app::i18n::{tr, trf};
use circuito_app::pcbview::{self, Item, Prim, Role, Scene};
use circuito_app::workspace::Open;
use circuito_pcb::board::Board;
use circuito_pcb::drc::Severity;
use circuito_pcb::layer::Layer;
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, vec2, Align2, Color32, PointerButton, Pos2, Rect, Sense, Shape, Stroke, TextureId, Ui,
};
use nodalia_theme::engineering::{self as eng, Look};
use nodalia_theme::for_egui::color;

/// What the person did on the board this frame.
#[derive(Default)]
pub struct Out {
    /// Where the pointer is on the board, in millimetres (Y up).
    pub hover: Option<(f32, f32)>,
}

struct Frame {
    origin: Pos2,
    size: (f32, f32),
    view: View,
}

impl Frame {
    fn at(&self, p: (f32, f32)) -> Pos2 {
        let s = self.view.to_screen(p, self.size);
        pos2(self.origin.x + s.0, self.origin.y + s.1)
    }

    fn world(&self, at: Pos2) -> (f32, f32) {
        self.view
            .to_world((at.x - self.origin.x, at.y - self.origin.y), self.size)
    }
}

fn ink(look: &Look, layer: Layer) -> Color32 {
    crate::boardpanels::layer_ink(look, layer)
}

fn dim(c: Color32, by: f32) -> Color32 {
    c.gamma_multiply(by)
}

/// Draw `doc`'s board in the room `ui` has.
pub fn show(ui: &mut Ui, look: &Look, doc: &mut Open, grid: bool) -> Out {
    let p = &look.palette;
    let mut out = Out::default();
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, color(p.surface_sunken));
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let (Some(scene), Some(board)) = (doc.circuit.scene.clone(), doc.circuit.board.clone()) else {
        return out;
    };

    if doc.fit_pending {
        if let Some(bounds) = scene.bounds {
            doc.view = View::fit(bounds, size, 48.0);
        }
        doc.fit_pending = false;
    }
    // Pan and zoom first, so what is drawn is where the pointer now is. Nothing here moves, so
    // a plain drag pans.
    if response.dragged_by(PointerButton::Primary)
        || response.dragged_by(PointerButton::Middle)
        || response.dragged_by(PointerButton::Secondary)
    {
        let d = response.drag_delta();
        doc.view = doc.view.panned((d.x, d.y));
    }
    if response.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = pinch * (scroll * 0.0015).exp();
        if (factor - 1.0).abs() > 1e-4 {
            if let Some(at) = response.hover_pos() {
                doc.view =
                    doc.view
                        .zoomed_at(factor, (at.x - rect.left(), at.y - rect.top()), size);
            }
        }
    }
    let frame = Frame {
        origin: rect.min,
        size,
        view: doc.view,
    };
    let hover_world = response.hover_pos().map(|at| frame.world(at));
    out.hover = hover_world.map(|w| (w.0, -w.1));
    let slack = 3.0 / frame.view.zoom;

    if response.clicked_by(PointerButton::Primary) {
        if let Some(world) = response.interact_pointer_pos().map(|at| frame.world(at)) {
            pick(doc, &scene, &board, world, slack);
        }
    }
    if response.hovered()
        && ui.input(|i| i.key_pressed(egui::Key::Escape))
        && (doc.pcb.net.is_some() || doc.pcb.footprint.is_some())
    {
        doc.pcb.net = None;
        doc.pcb.footprint = None;
    }
    if hover_world.is_some() {
        ui.ctx().set_cursor_icon(if response.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Default
        });
    }

    if grid {
        draw_grid(&painter, rect, &frame, color(p.border_subtle));
    }
    draw_board(&painter, look, &frame, rect, &scene, doc, &board);
    draw_findings(&painter, look, &frame, rect, doc);

    if let Some(world) = hover_world {
        if let Some(text) = describe(&scene, &board, doc, world, slack) {
            response.clone().on_hover_text_at_pointer(text);
        }
    }
    if scene.bounds.is_none() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr("This board has nothing to draw yet."),
            eng::body(),
            color(p.text_secondary),
        );
    }
    out
}

/// A click: the net of the copper under it, else the footprint, else nothing.
fn pick(doc: &mut Open, scene: &Scene, board: &Board, world: (f32, f32), slack: f32) {
    let net = scene.net_at(world, &doc.pcb.hidden, board.copper_layers, slack);
    match net {
        Some(n) => {
            doc.pcb.toggle_net(n);
            doc.pcb.footprint = scene.footprint_at(world);
        }
        None => {
            doc.pcb.footprint = scene.footprint_at(world);
            doc.pcb.net = None;
        }
    }
}

/// What the pointer is over, as a line of text.
fn describe(
    scene: &Scene,
    board: &Board,
    doc: &Open,
    world: (f32, f32),
    slack: f32,
) -> Option<String> {
    let footprint = scene
        .footprint_at(world)
        .and_then(|i| board.footprints.get(i));
    let net = scene.net_at(world, &doc.pcb.hidden, board.copper_layers, slack);
    match (footprint, net) {
        (Some(f), Some(n)) => Some(trf(
            "{} · {} · net {}",
            &[&f.reference, &f.value, &board.net_name(Some(n))],
        )),
        (Some(f), None) => Some(format!("{} · {}", f.reference, f.value)),
        (None, Some(n)) => Some(trf("Net {}", &[&board.net_name(Some(n))])),
        (None, None) => None,
    }
}

fn draw_grid(painter: &egui::Painter, rect: Rect, frame: &Frame, ink: Color32) {
    // Dots on a round number of millimetres, thinned out until they are 14 points apart.
    const STEPS: [f32; 13] = [
        0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0,
    ];
    let step = STEPS
        .iter()
        .copied()
        .find(|s| s * frame.view.zoom >= 14.0)
        .unwrap_or(1000.0);
    let (w0, w1) = (
        frame.view.to_world((0.0, 0.0), frame.size),
        frame.view.to_world(frame.size, frame.size),
    );
    let (x0, x1) = ((w0.0 / step).floor() as i32, (w1.0 / step).ceil() as i32);
    let (y0, y1) = ((w0.1 / step).floor() as i32, (w1.1 / step).ceil() as i32);
    if (x1 - x0).saturating_mul(y1 - y0) > 40_000 {
        return;
    }
    for gx in x0..=x1 {
        for gy in y0..=y1 {
            let at = frame.at((gx as f32 * step, gy as f32 * step));
            if rect.contains(at) {
                painter.rect_filled(Rect::from_center_size(at, vec2(1.6, 1.6)), 0.0, ink);
            }
        }
    }
}

fn visible(frame: &Frame, rect: Rect, item: &Item) -> bool {
    let a = frame.at(item.min);
    let b = frame.at(item.max);
    Rect::from_two_pos(a, b).intersects(rect)
}

/// A mesh of flat triangles in one colour.
fn fill(mesh: &mut Mesh, frame: &Frame, tris: &[[(f32, f32); 3]], c: Color32) {
    for t in tris {
        let base = mesh.vertices.len() as u32;
        for v in t {
            mesh.vertices.push(Vertex {
                pos: frame.at(*v),
                uv: egui::epaint::WHITE_UV,
                color: c,
            });
        }
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
        // Triangles come out counter-clockwise on the board and clockwise once Y is down; the
        // painter fills either way.
    }
}

fn draw_board(
    painter: &egui::Painter,
    look: &Look,
    frame: &Frame,
    rect: Rect,
    scene: &Scene,
    doc: &Open,
    board: &Board,
) {
    let p = &look.palette;
    let state = &doc.pcb;
    // The board's own surface, a step above the canvas.
    if !scene.body.is_empty() {
        let mut mesh = Mesh::with_texture(TextureId::default());
        fill(&mut mesh, frame, &scene.body, color(p.surface_panel));
        painter.add(Shape::mesh(mesh));
    }
    let zoom = frame.view.zoom;
    let lit = state.net;
    for layer in pcbview::drawn_layers(board) {
        if state.hidden.contains(&layer) {
            continue;
        }
        let Some(items) = scene.layers.get(&layer) else {
            continue;
        };
        let base = ink(look, layer);
        let mut mesh = Mesh::with_texture(TextureId::default());
        let mut shapes: Vec<Shape> = Vec::new();
        for item in items {
            if !visible(frame, rect, item) {
                continue;
            }
            // With a net lit, everything else steps back.
            let mut c = base;
            if layer.is_copper() {
                c = match item.role {
                    Role::Pour => dim(c, 0.55),
                    _ => dim(c, 0.9),
                };
            }
            if lit.is_some() {
                c = if item.net == lit { base } else { dim(c, 0.22) };
            }
            match &item.prim {
                Prim::Tris(t) => fill(&mut mesh, frame, t, c),
                Prim::Line { a, b, width } => {
                    let px = (width * zoom).max(1.0);
                    let (pa, pb) = (frame.at(*a), frame.at(*b));
                    shapes.push(Shape::line_segment([pa, pb], Stroke::new(px, c)));
                    if px > 2.5 {
                        shapes.push(Shape::circle_filled(pa, px / 2.0, c));
                        shapes.push(Shape::circle_filled(pb, px / 2.0, c));
                    }
                }
                Prim::Disc { c: at, d } => {
                    shapes.push(Shape::circle_filled(
                        frame.at(*at),
                        (d * zoom / 2.0).max(0.7),
                        c,
                    ));
                }
            }
        }
        // Areas under, then the lines and discs over them (pours before tracks and pads).
        painter.add(Shape::mesh(mesh));
        painter.extend(shapes);
    }
    let hole = color(p.surface_sunken);
    for item in &scene.holes {
        if !visible(frame, rect, item) {
            continue;
        }
        match &item.prim {
            Prim::Disc { c, d } => {
                painter.circle_filled(frame.at(*c), (d * zoom / 2.0).max(0.8), hole);
            }
            Prim::Line { a, b, width } => {
                let px = (width * zoom).max(1.0);
                let (pa, pb) = (frame.at(*a), frame.at(*b));
                painter.line_segment([pa, pb], Stroke::new(px, hole));
                painter.circle_filled(pa, px / 2.0, hole);
                painter.circle_filled(pb, px / 2.0, hole);
            }
            Prim::Tris(_) => {}
        }
    }
    // The footprint that is picked.
    if let Some(place) = state.footprint.and_then(|i| scene.place_of(i)) {
        let r = Rect::from_two_pos(frame.at(place.min), frame.at(place.max)).expand(4.0);
        painter.rect_stroke(
            r,
            4.0,
            Stroke::new(1.5, color(p.accent_default)),
            egui::StrokeKind::Outside,
        );
    }
}

/// A ring at each finding the design rules check made.
fn draw_findings(painter: &egui::Painter, look: &Look, frame: &Frame, rect: Rect, doc: &Open) {
    let p = &look.palette;
    let Some(report) = &doc.circuit.drc else {
        return;
    };
    for (i, v) in report.violations.iter().enumerate() {
        let selected = doc.pcb.finding == Some(i);
        let c = match v.severity {
            Severity::Error => color(p.status_danger_fg),
            Severity::Warning => color(p.status_warning_fg),
        };
        for loc in &v.locations {
            let at = frame.at((loc.x as f32 / 1e6, -(loc.y as f32) / 1e6));
            if !rect.expand(20.0).contains(at) {
                continue;
            }
            let radius = if selected { 11.0 } else { 7.0 };
            painter.circle_stroke(at, radius, Stroke::new(if selected { 2.5 } else { 1.5 }, c));
            if selected {
                painter.circle_stroke(at, radius + 5.0, Stroke::new(1.0, dim(c, 0.6)));
            }
        }
    }
}
