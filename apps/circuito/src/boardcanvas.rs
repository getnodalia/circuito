// SPDX-License-Identifier: MIT OR Apache-2.0
//! The board canvas: copper, silkscreen and the board edge painted layer by layer from the
//! scene, panned with a drag and zoomed with the wheel or a pinch. A click lights up the net
//! under the pointer (or picks a footprint, a track or a via); what the design rules check found is
//! ringed in the danger and warning colours. With the select tool a footprint is dragged to move
//! it; with the route tool a click starts a track on copper and each further click lays a leg. Every
//! change goes through [`Open`]'s editing methods (`boardedit`), which the tests cover; this file
//! only turns the pointer into those calls and draws the result.

use circuito_app::boardlook;
use circuito_app::commands::Cmd;
use circuito_app::geometry::View;
use circuito_app::i18n::{tr, trf};
use circuito_app::pcbview::{self, BoardTool, Item, Prim, Role, Scene, State};
use circuito_app::settings::Settings;
use circuito_app::workspace::Open;
use circuito_pcb::board::{Board, TrackGeom};
use circuito_pcb::drc::Severity;
use circuito_pcb::edit::Target;
use circuito_pcb::geom::Point;
use circuito_pcb::layer::Layer;
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, vec2, Align2, Color32, PointerButton, Pos2, Rect, Sense, Shape, Stroke, TextureId, Ui,
};
use nodalia_theme::engineering::{self as eng, layout, Look};
use nodalia_theme::for_egui::color;

use crate::drawing;

/// What the person did on the board this frame.
#[derive(Default)]
pub struct Out {
    /// Where the pointer is on the board, in millimetres (Y up).
    pub hover: Option<(f32, f32)>,
    /// Something the person should be told (an edit the engine refused).
    pub message: Option<String>,
    pub commands: Vec<Cmd>,
}

pub(crate) struct Frame {
    origin: Pos2,
    size: (f32, f32),
    pub(crate) view: View,
}

impl Frame {
    pub(crate) fn at(&self, p: (f32, f32)) -> Pos2 {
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
pub fn show(ui: &mut Ui, look: &Look, doc: &mut Open, settings: &Settings) -> Out {
    let p = &look.palette;
    let mut out = Out::default();
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, layout::ISLAND_RADIUS, drawing::sheet(look));
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let (Some(scene), Some(board)) = (doc.circuit.scene.clone(), doc.circuit.board.clone()) else {
        return out;
    };

    doc.fit_view(size, |_| scene.bounds);
    let tool = doc.pcb.tool;
    // Where a press began, read against the view as it was before this frame moved it.
    let before = Frame {
        origin: rect.min,
        size,
        view: doc.view,
    };
    let pointer_world = response.interact_pointer_pos().map(|at| before.world(at));
    if tool == BoardTool::Select && response.drag_started_by(PointerButton::Primary) {
        let origin = ui
            .input(|i| i.pointer.press_origin())
            .map(|at| before.world(at))
            .or(pointer_world);
        if let Some(index) = origin.and_then(|w| scene.footprint_at(w).map(|i| (i, w))) {
            doc.start_drag(index.0, index.1);
        }
    }
    if doc.pcb.drag.is_some() {
        if response.dragged_by(PointerButton::Primary) {
            if let Some(w) = pointer_world {
                if let Err(e) = doc.drag_to(w) {
                    out.message = Some(e);
                    doc.end_board_gesture();
                }
            }
        }
        if response.drag_stopped() {
            doc.end_board_gesture();
        }
    } else if response.dragged_by(PointerButton::Primary)
        || response.dragged_by(PointerButton::Middle)
        || response.dragged_by(PointerButton::Secondary)
    {
        // Nothing is being carried, so a drag pans.
        let d = response.drag_delta();
        doc.view = doc.view.panned((d.x, d.y));
    }
    if response.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = pinch * settings.zoom_factor(scroll);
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
    let slack_nm = (f64::from(slack) * 1e6) as i64;

    if response.clicked_by(PointerButton::Primary) {
        if let Some(world) = response.interact_pointer_pos().map(|at| frame.world(at)) {
            match tool {
                BoardTool::Select => pick(doc, &scene, &board, world, slack, slack_nm),
                BoardTool::Route => {
                    if let Err(e) = doc.route_press(world, slack_nm) {
                        out.message = Some(e);
                    }
                }
                BoardTool::Place => {
                    if let Err(e) = doc.place_press(world) {
                        out.message = Some(e);
                    }
                }
            }
        }
    }
    if response.double_clicked_by(PointerButton::Primary) && tool == BoardTool::Route {
        doc.finish_route();
    }
    if response.clicked_by(PointerButton::Secondary) && doc.pcb.route.is_some() {
        doc.finish_route();
    }
    if response.hovered() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if doc.pcb.route.is_some() {
            doc.finish_route();
        } else if tool == BoardTool::Place {
            doc.set_board_tool(BoardTool::Select);
        } else {
            doc.pcb.net = None;
            doc.pcb.footprint = None;
            doc.pcb.picked = None;
        }
    }
    if let Some(world) = hover_world {
        doc.walk_hover(world, slack_nm);
        let over_footprint = scene.footprint_at(world).is_some();
        ui.ctx()
            .set_cursor_icon(if doc.pcb.drag.is_some() || response.dragged() {
                egui::CursorIcon::Grabbing
            } else if matches!(tool, BoardTool::Route | BoardTool::Place) {
                egui::CursorIcon::Crosshair
            } else if over_footprint {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::Default
            });
    }

    if settings.show_grid {
        draw_grid(&painter, rect, &frame, drawing::grid_ink(look), settings);
    }
    draw_board(&painter, look, &frame, rect, &scene, &doc.pcb, &board);
    draw_airwires(&painter, look, &frame, rect, doc);
    draw_picked(&painter, look, &frame, doc, &board);
    draw_route(&painter, look, &frame, doc, hover_world, slack_nm);
    draw_place(&painter, look, &frame, doc, hover_world);
    draw_findings(&painter, look, &frame, rect, doc);

    let said = painter.layout_no_wrap(
        trf(
            "{} copper layers · {} footprints",
            &[
                &board.copper_layers.to_string(),
                &board.footprints.len().to_string(),
            ],
        ),
        eng::caption(),
        color(p.text_secondary),
    );
    // On a plate of its own, so it reads over the board too.
    let plate = Rect::from_min_size(
        rect.right_top() + vec2(-said.size().x - 32.0, 12.0),
        said.size() + vec2(20.0, 10.0),
    );
    painter.rect_filled(plate, plate.height() / 2.0, color(p.surface_panel));
    painter.galley(plate.min + vec2(10.0, 5.0), said, color(p.text_secondary));
    crate::canvas::view_bar(ui, look, rect, &mut out.commands);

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

/// A click: the net of the copper under it, else the footprint, else nothing. A track or a via
/// under the click is picked as well, to delete or look at.
fn pick(doc: &mut Open, scene: &Scene, board: &Board, world: (f32, f32), slack: f32, nm: i64) {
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
    doc.pcb.picked = match doc.target_at(world, nm) {
        Some(t @ (Target::Track(_) | Target::Via(_))) => {
            doc.pcb.footprint = None;
            Some(t)
        }
        _ => None,
    };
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

fn draw_grid(
    painter: &egui::Painter,
    rect: Rect,
    frame: &Frame,
    ink: Color32,
    settings: &Settings,
) {
    let min_px = settings.grid_spacing.min_points();
    // Marks on a round number of millimetres, thinned out until they are `min_px` points apart.
    const STEPS: [f32; 13] = [
        0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0,
    ];
    let step = STEPS
        .iter()
        .copied()
        .find(|s| s * frame.view.zoom >= min_px)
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
    let xs: Vec<f32> = (x0..=x1)
        .map(|x| frame.at((x as f32 * step, 0.0)).x)
        .collect();
    let ys: Vec<f32> = (y0..=y1)
        .map(|y| frame.at((0.0, y as f32 * step)).y)
        .collect();
    crate::drawing::grid(painter, rect, &xs, &ys, settings.grid_style, ink);
}

pub(crate) fn visible(frame: &Frame, rect: Rect, item: &Item) -> bool {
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

/// `board` drawn to fill `rect`, with nothing picked: a picture of the file.
pub fn preview(painter: &egui::Painter, look: &Look, rect: Rect, board: &Board) {
    let scene = Scene::build(board);
    let Some(bounds) = scene.bounds else { return };
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let frame = Frame {
        origin: rect.min,
        size,
        view: View::fit(bounds, size, 6.0),
    };
    draw_board(
        painter,
        look,
        &frame,
        rect,
        &scene,
        &State::default(),
        board,
    );
}

fn draw_board(
    painter: &egui::Painter,
    look: &Look,
    frame: &Frame,
    rect: Rect,
    scene: &Scene,
    state: &State,
    board: &Board,
) {
    let p = &look.palette;
    if state.look == boardlook::Look::Realistic {
        crate::boardpaint::draw(painter, look, frame, rect, scene, state, board);
        // What the real board does not show, when asked: fabrication and courtyards.
        for layer in [
            Layer::BFab,
            Layer::FFab,
            Layer::BCourtyard,
            Layer::FCourtyard,
        ] {
            if !state.hidden.contains(&layer) {
                paint_layer(painter, look, frame, rect, scene, layer, state.net);
            }
        }
        picked_footprint(painter, look, frame, scene, state);
        return;
    }
    // The board's own surface, a step above the canvas.
    if !scene.body.is_empty() {
        let mut mesh = Mesh::with_texture(TextureId::default());
        fill(&mut mesh, frame, &scene.body, color(p.surface_panel));
        painter.add(Shape::mesh(mesh));
    }
    for layer in pcbview::drawn_layers(board) {
        if !state.hidden.contains(&layer) {
            paint_layer(painter, look, frame, rect, scene, layer, state.net);
        }
    }
    let zoom = frame.view.zoom;
    let hole = drawing::sheet(look);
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
    picked_footprint(painter, look, frame, scene, state);
}

/// One layer painted in its own colour: areas under, then the lines and discs over them.
fn paint_layer(
    painter: &egui::Painter,
    look: &Look,
    frame: &Frame,
    rect: Rect,
    scene: &Scene,
    layer: Layer,
    lit: Option<circuito_pcb::board::NetId>,
) {
    let zoom = frame.view.zoom;
    let Some(items) = scene.layers.get(&layer) else {
        return;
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
    painter.add(Shape::mesh(mesh));
    painter.extend(shapes);
}

/// A frame round the footprint that is picked.
fn picked_footprint(
    painter: &egui::Painter,
    look: &Look,
    frame: &Frame,
    scene: &Scene,
    state: &State,
) {
    let p = &look.palette;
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

fn board_at(frame: &Frame, p: Point) -> Pos2 {
    frame.at((p.x as f32 / 1e6, -(p.y as f32) / 1e6))
}

/// The connections still to make, as thin dashed lines between pads.
fn draw_airwires(painter: &egui::Painter, look: &Look, frame: &Frame, rect: Rect, doc: &Open) {
    let p = &look.palette;
    let lit = doc.pcb.net;
    for w in &doc.airwires {
        let (a, b) = (board_at(frame, w.from), board_at(frame, w.to));
        if !rect.expand(40.0).intersects(Rect::from_two_pos(a, b)) {
            continue;
        }
        let c = match lit {
            Some(n) if n == w.net => color(p.accent_default),
            Some(_) => dim(color(p.text_tertiary), 0.3),
            None => color(p.text_secondary),
        };
        painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.2, c), 5.0, 4.0));
    }
}

/// A halo around the track or via that is picked.
fn draw_picked(painter: &egui::Painter, look: &Look, frame: &Frame, doc: &Open, board: &Board) {
    let halo = color(look.palette.accent_default).gamma_multiply(0.5);
    let zoom = frame.view.zoom;
    match doc.pcb.picked {
        Some(Target::Track(id)) => {
            let Some(t) = board.tracks.iter().find(|t| t.id == id) else {
                return;
            };
            if let TrackGeom::Segment { start, end } = &t.geom {
                let (a, b) = (board_at(frame, *start), board_at(frame, *end));
                let px = (t.width as f32 / 1e6 * zoom + 6.0).max(7.0);
                painter.line_segment([a, b], Stroke::new(px, halo));
                painter.circle_filled(a, px / 2.0, halo);
                painter.circle_filled(b, px / 2.0, halo);
            }
        }
        Some(Target::Via(id)) => {
            if let Some(v) = board.vias.iter().find(|v| v.id == id) {
                let at = board_at(frame, v.position);
                painter.circle_stroke(
                    at,
                    v.diameter as f32 / 1e6 * zoom / 2.0 + 4.0,
                    Stroke::new(3.0, halo),
                );
            }
        }
        _ => {}
    }
}

/// The track being laid: the legs the next click would add, ringed where they would join copper.
/// The footprint the place tool would put down, as its pads outlined at the pointer.
fn draw_place(
    painter: &egui::Painter,
    look: &Look,
    frame: &Frame,
    doc: &Open,
    hover: Option<(f32, f32)>,
) {
    if doc.pcb.tool != BoardTool::Place {
        return;
    }
    let Some(fp) = hover.and_then(|w| doc.place_preview(w)) else {
        return;
    };
    let ghost = ink(look, Layer::FCu).gamma_multiply(0.7);
    for pad in &fp.pads {
        let (hw, hh) = (pad.size.w / 2, pad.size.h / 2);
        let a = board_at(
            frame,
            Point::new(
                fp.position.x + pad.position.x - hw,
                fp.position.y + pad.position.y - hh,
            ),
        );
        let b = board_at(
            frame,
            Point::new(
                fp.position.x + pad.position.x + hw,
                fp.position.y + pad.position.y + hh,
            ),
        );
        painter.rect_filled(egui::Rect::from_two_pos(a, b), 1.0, ghost);
    }
    for g in &fp.graphics {
        if let circuito_pcb::board::GraphicKind::Line { a, b } = &g.kind {
            let at =
                |q: &Point| board_at(frame, Point::new(fp.position.x + q.x, fp.position.y + q.y));
            painter.line_segment([at(a), at(b)], egui::Stroke::new(1.0, ghost));
        }
    }
}

fn draw_route(
    painter: &egui::Painter,
    look: &Look,
    frame: &Frame,
    doc: &Open,
    hover: Option<(f32, f32)>,
    slack_nm: i64,
) {
    let p = &look.palette;
    let zoom = frame.view.zoom;
    let Some(world) = hover else {
        return;
    };
    let Some(route) = doc.pcb.route else {
        if doc.pcb.tool == BoardTool::Route {
            if let Some(at) = doc.route_start_at(world, slack_nm) {
                painter.circle_stroke(
                    board_at(frame, at),
                    7.0,
                    Stroke::new(1.5, color(p.accent_default)),
                );
            }
        }
        return;
    };
    painter.circle_filled(board_at(frame, route.tail), 3.5, color(p.accent_default));
    let Some((points, joins)) = doc.route_preview(world, slack_nm) else {
        return;
    };
    let ink = ink(look, route.layer).gamma_multiply(0.75);
    let px = (route.width as f32 / 1e6 * zoom).max(2.0);
    // The tracks of other nets that would be laid again, drawn thinner and in the accent colour so
    // they read as "moved" and not as new copper.
    for path in doc.route_moves(world, slack_nm) {
        for pair in path.windows(2) {
            if let (Some(a), Some(b)) = (pair.first(), pair.get(1)) {
                painter.line_segment(
                    [board_at(frame, *a), board_at(frame, *b)],
                    Stroke::new((px * 0.6).max(1.5), color(p.accent_default)),
                );
            }
        }
    }
    for pair in points.windows(2) {
        if let (Some(a), Some(b)) = (pair.first(), pair.get(1)) {
            let (a, b) = (board_at(frame, *a), board_at(frame, *b));
            painter.line_segment([a, b], Stroke::new(px, ink));
            painter.circle_filled(b, px / 2.0, ink);
        }
    }
    if let Some(end) = points.last() {
        painter.circle_stroke(
            board_at(frame, *end),
            7.0,
            Stroke::new(
                1.5,
                if joins {
                    color(p.status_success_fg)
                } else {
                    color(p.accent_default)
                },
            ),
        );
    }
}
