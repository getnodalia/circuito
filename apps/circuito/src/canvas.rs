// SPDX-License-Identifier: MIT OR Apache-2.0
//! The schematic canvas: the sheet drawn from the library's symbols, panned with a drag and
//! zoomed with the wheel or a pinch. With the select tool a press picks, moves or rubber-bands;
//! the other tools place parts, wires, labels and ports on the grid. What the rules check points
//! at is ringed in the danger colour. Every change goes through the open circuit's editing
//! methods, so it can be undone.

use circuito_app::commands::Cmd;
use circuito_app::editing::{Gesture, Ghost, Tool};
use circuito_app::format::with_unit;
use circuito_app::geometry::{self, Insets, Selection, View};
use circuito_app::hit;
use circuito_app::i18n::tr;
use circuito_app::parts::Payload;
use circuito_app::probes::{self, Channel};
use circuito_app::settings::{ResistorSymbol, Settings};
use circuito_app::workspace::{NodeVoltage, Open};
use circuito_core::edit::{self, Item, Items};
use circuito_core::library::{Device, Library, PartDef, Shape};
use circuito_core::schematic::hops::{self, Hop};
use circuito_core::schematic::{
    LabelScope, Part, Point, PowerStyle, Rotation, Schematic, Sheet, Wire,
};
use egui::{
    pos2, vec2, Align2, Color32, FontFamily, FontId, Key, PointerButton, Pos2, Rect, Sense, Stroke,
    Ui,
};
use nodalia_theme::engineering::{self as eng, menu, Look};
use nodalia_theme::for_egui::color;

use crate::drawing;

/// What the person did on the canvas this frame.
#[derive(Default)]
pub struct Out {
    /// Where the pointer is, in grid units.
    pub hover: Option<(f32, f32)>,
    pub commands: Vec<Cmd>,
    /// The tool to go back to (Escape or a right click ends the current one).
    pub tool: Option<Tool>,
    /// A probe was put where there is no net.
    pub no_net: bool,
}

/// What the drawing needs to know about the pen: the tool, how a part would be turned and whether
/// keys belong to the drawing right now (no dialog or text field has them).
pub struct Pen<'a> {
    pub tool: &'a Tool,
    pub ghost: Ghost,
    pub keys: bool,
    /// What the islands over the sheet cover of it.
    pub clear: Insets,
    /// Write the operating point's voltages on their nets.
    pub voltages: bool,
}

/// Sheets with more wires than this are drawn without hops, so a huge sheet stays quick.
const HOP_WIRE_LIMIT: usize = 5_000;
/// How far a hop reaches to each side of the crossing, in grid units.
const HOP_RADIUS: f32 = 0.45;

#[derive(Clone, Copy)]
struct Ink {
    part: Color32,
    /// What closed bodies are filled with.
    body: Color32,
    wire: Color32,
    /// The ends of a selected part.
    pin: Color32,
    chosen: Color32,
    label: Color32,
    power: Color32,
    refdes: Color32,
    value: Color32,
    mark: Color32,
}

impl Ink {
    fn of(look: &Look) -> Ink {
        let p = &look.palette;
        Ink {
            part: color(p.text_primary),
            body: Color32::TRANSPARENT,
            wire: color(p.text_primary),
            pin: color(p.status_info_fg),
            chosen: color(p.accent_default),
            label: color(p.text_primary),
            power: color(p.text_primary),
            refdes: color(p.text_primary),
            value: color(p.text_secondary),
            mark: color(p.status_danger_fg),
        }
    }

    /// Everything in one colour.
    fn plain(ink: Color32) -> Ink {
        Ink {
            part: ink,
            body: Color32::TRANSPARENT,
            wire: ink,
            pin: ink,
            chosen: ink,
            label: ink,
            power: ink,
            refdes: ink,
            value: ink,
            mark: ink,
        }
    }
}

/// How a symbol is drawn: the width of its lines, the face of its words, and which of them the
/// person wants beside it.
struct Hand {
    line: f32,
    /// The face of values and of references.
    font: FontId,
    strong: FontId,
    names: bool,
    references: bool,
    values: bool,
    zigzag: bool,
}

impl Hand {
    fn of(s: &Settings, zoom: f32) -> Hand {
        let names = zoom >= 4.0;
        Hand {
            line: drawing::line_width(s, zoom),
            font: drawing::font(s, zoom),
            strong: drawing::strong(s, zoom),
            names,
            references: names && s.show_references,
            values: names && s.show_values,
            zigzag: s.resistor == ResistorSymbol::Zigzag,
        }
    }

    /// For a small picture of one symbol: no words.
    fn thumbnail(zigzag: bool) -> Hand {
        Hand {
            line: 1.4,
            font: FontId::new(8.0, FontFamily::Proportional),
            strong: FontId::new(8.0, FontFamily::Proportional),
            names: false,
            references: false,
            values: false,
            zigzag,
        }
    }
}

/// What the build in use does to the drawing: parts left off, and values that differ.
#[derive(Default)]
struct Build<'a> {
    not_fitted: Vec<&'a str>,
    values: std::collections::BTreeMap<&'a str, &'a str>,
    hops: Vec<Hop>,
    /// The parts that are selected, drawn in the accent.
    chosen: Vec<usize>,
    /// The wires a probe is on, in the colour of its trace.
    probed: std::collections::BTreeMap<usize, Color32>,
}

impl<'a> Build<'a> {
    fn of(doc: &'a Open, hops: Vec<Hop>, look: &Look) -> Self {
        let mut b = Build {
            hops,
            chosen: doc
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Part(k) => Some(*k),
                    _ => None,
                })
                .collect(),
            ..Build::default()
        };
        for channel in Channel::ALL {
            if let Some(probe) = doc.probes.get(channel) {
                let ink = probe_ink(look, channel);
                b.probed
                    .extend(doc.wires_of_net(&probe.net).into_iter().map(|w| (w, ink)));
            }
        }
        if let Some(x) = doc.circuit.extraction.as_deref() {
            b.not_fitted = x.not_fitted.iter().map(String::as_str).collect();
        }
        let variant = doc
            .circuit
            .variant
            .as_deref()
            .and_then(|n| doc.circuit.schematic.as_ref()?.variant(n));
        if let Some(v) = variant {
            for (refdes, change) in &v.changes {
                if let Some(value) = &change.value {
                    b.values.insert(refdes.as_str(), value.as_str());
                }
            }
        }
        b
    }
}

/// The colour of a probe, of its trace and of the wires it is on.
pub fn probe_ink(look: &Look, channel: Channel) -> Color32 {
    color(match channel {
        Channel::A => look.palette.status_info_fg,
        Channel::B => look.palette.accent_default,
    })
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

fn payload_tool(p: &Payload) -> Tool {
    match p {
        Payload::Part(id) => Tool::Part((*id).to_owned()),
        Payload::Power(name) => Tool::Power(name.clone()),
    }
}

/// Place what `tool` places at `at`. Returns whether the drawing changed.
fn place(doc: &mut Open, tool: &Tool, ghost: Ghost, at: Point) -> bool {
    match tool {
        Tool::Part(id) => doc.place_part(id, at, ghost.rotation(), ghost.mirror),
        Tool::Power(name) => doc.place_power(name, at),
        Tool::Label => doc.place_label(at),
        Tool::NoConnect => doc.place_no_connect(at),
        Tool::Probe => doc.probe_at(at),
        Tool::Select | Tool::Wire => false,
    }
}

/// Pick what is under a click: shift adds it to or takes it from the selection.
fn pick(doc: &mut Open, world: (f32, f32), shift: bool) {
    let lib = doc.library();
    let hit = doc
        .current_sheet()
        .and_then(|s| hit::item_at(&lib, s, world));
    let mut items = if shift {
        doc.items.clone()
    } else {
        Items::new()
    };
    if let Some(item) = hit {
        if !items.remove(&item) {
            items.insert(item);
        }
    }
    doc.set_items(items);
}

/// The pointer started dragging at `origin`: what that grabs.
fn begin_drag(doc: &mut Open, tool: &Tool, origin: (f32, f32), shift: bool) {
    let lib = doc.library();
    doc.end_gesture();
    let pin = doc
        .current_sheet()
        .and_then(|s| hit::pin_at(&lib, s, origin, hit::PIN_SLACK));
    match tool {
        Tool::Wire => {
            doc.gesture = Gesture::Wire {
                from: pin.unwrap_or_else(|| hit::snap(origin)),
                flip: false,
                dragging: true,
            };
        }
        Tool::Select => {
            if let Some(from) = pin {
                doc.gesture = Gesture::Wire {
                    from,
                    flip: false,
                    dragging: true,
                };
                return;
            }
            let hit = doc
                .current_sheet()
                .and_then(|s| hit::item_at(&lib, s, origin));
            match hit {
                Some(item) => {
                    if !doc.items.contains(&item) {
                        let mut items = if shift {
                            doc.items.clone()
                        } else {
                            Items::new()
                        };
                        items.insert(item);
                        doc.set_items(items);
                    }
                    doc.gesture = Gesture::Move {
                        last: hit::snap(origin),
                    };
                }
                None => {
                    if !shift {
                        doc.set_items(Items::new());
                    }
                    doc.gesture = Gesture::Band { from: origin };
                }
            }
        }
        _ => {}
    }
}

/// The pointer was released after a drag: finish what it was doing.
fn end_drag(doc: &mut Open, at: (f32, f32), shift: bool) {
    let lib = doc.library();
    match std::mem::take(&mut doc.gesture) {
        Gesture::Move { .. } => doc.end_gesture(),
        Gesture::Band { from } => {
            let inside = doc
                .current_sheet()
                .map(|s| hit::items_in(&lib, s, from, at))
                .unwrap_or_default();
            let mut items = if shift {
                doc.items.clone()
            } else {
                Items::new()
            };
            items.extend(inside);
            doc.set_items(items);
        }
        Gesture::Wire {
            from,
            flip,
            dragging: true,
        } => {
            let to = hit::snap(at);
            doc.add_wire(&edit::route(from, to, !flip));
        }
        other => doc.gesture = other,
    }
}

/// A click while drawing wires: start a run, or add to it.
fn wire_click(doc: &mut Open, at: Point) {
    let lib = doc.library();
    match doc.gesture.clone() {
        Gesture::Wire { from, flip, .. } => {
            if at == from {
                doc.gesture = Gesture::Idle;
                return;
            }
            // Ending on something that connects finishes the run; ending in the open goes on.
            let lands = doc
                .current_sheet()
                .is_some_and(|s| hit::is_connection(&lib, s, at));
            doc.add_wire(&edit::route(from, at, !flip));
            doc.gesture = if lands {
                Gesture::Idle
            } else {
                Gesture::Wire {
                    from: at,
                    flip: false,
                    dragging: false,
                }
            };
        }
        _ => {
            doc.gesture = Gesture::Wire {
                from: at,
                flip: false,
                dragging: false,
            };
        }
    }
}

pub fn show(ui: &mut Ui, look: &Look, doc: &mut Open, settings: &Settings, pen: &Pen) -> Out {
    let lib = doc.library();
    // The tools that float over the sheet keep the interface's colours.
    let chrome = look;
    let paper = drawing::paper(look, settings);
    let look: &Look = &paper;
    let p = &look.palette;
    let mut out = Out::default();
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, drawing::sheet(look));
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    if doc.current_sheet().is_none() {
        return out;
    }
    doc.fit_view(size, pen.clear, |d| {
        geometry::sheet_bounds(&lib, d.current_sheet()?)
    });

    let (shift, space) = ui.input(|i| (i.modifiers.shift, i.key_down(Key::Space)));
    // Pan and zoom first, so what is drawn is where the pointer now is.
    let panning = response.dragged_by(PointerButton::Middle)
        || response.dragged_by(PointerButton::Secondary)
        || (space && response.dragged_by(PointerButton::Primary));
    if panning {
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
    let dropped = response.dnd_release_payload::<Payload>();
    let dragged_in = response.dnd_hover_payload::<Payload>();
    let pointer = ui.input(|i| i.pointer.latest_pos());
    let hover_world = response
        .hover_pos()
        .or_else(|| dragged_in.as_ref().and(pointer))
        .map(|at| frame.world(at));
    out.hover = hover_world;

    // What the person did this frame.
    let primary = PointerButton::Primary;
    if !panning {
        if response.drag_started_by(primary) {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                begin_drag(doc, pen.tool, frame.world(origin), shift);
            }
        }
        if response.dragged_by(primary) {
            if let (Gesture::Move { last }, Some(at)) = (doc.gesture.clone(), pointer) {
                let now = hit::snap(frame.world(at));
                doc.move_selection(now.x - last.x, now.y - last.y);
                doc.gesture = Gesture::Move { last: now };
            }
        }
        if response.drag_stopped_by(primary) {
            if let Some(at) = pointer {
                end_drag(doc, frame.world(at), shift);
            }
        }
        if response.clicked_by(primary) {
            if let Some(at) = response.interact_pointer_pos() {
                let world = frame.world(at);
                let snapped = hit::snap(world);
                match pen.tool {
                    Tool::Select => pick(doc, world, shift),
                    Tool::Wire => wire_click(doc, snapped),
                    Tool::Probe => out.no_net = !doc.probe_at(snapped),
                    other => {
                        place(doc, other, pen.ghost, snapped);
                    }
                }
            }
        }
    }
    if let (Some(payload), Some(at)) = (dropped, pointer) {
        let snapped = hit::snap(frame.world(at));
        place(doc, &payload_tool(&payload), pen.ghost, snapped);
    }
    if response.secondary_clicked() && doc.gesture != Gesture::Idle {
        doc.gesture = Gesture::Idle;
    } else if response.secondary_clicked() && *pen.tool != Tool::Select {
        out.tool = Some(Tool::Select);
    }
    if pen.keys {
        keys(ui, doc, pen, &mut out);
    }
    if *pen.tool == Tool::Select && doc.gesture == Gesture::Idle {
        // A right click acts on what is under it, as in every editor: pick it first unless it is
        // already part of the selection, so the menu's Cut, Rotate and Delete mean that thing.
        if response.secondary_clicked() && !panning {
            if let Some(at) = pointer {
                let under = doc
                    .current_sheet()
                    .and_then(|sh| hit::item_at(&lib, sh, frame.world(at)));
                match under {
                    Some(item) if !doc.items.contains(&item) => {
                        doc.set_items(std::iter::once(item).collect());
                    }
                    None => doc.set_items(Items::new()),
                    Some(_) => {}
                }
            }
        }
        let mut commands = Vec::new();
        response.context_menu(|ui| context_menu(ui, chrome, doc, &mut commands));
        out.commands.extend(commands);
    }

    // The cursor says what a press would do here.
    let pin_here = hover_world.and_then(|w| {
        doc.current_sheet()
            .and_then(|s| hit::pin_at(&lib, s, w, hit::PIN_SLACK))
    });
    if hover_world.is_some() && !dragged_in.is_some() {
        let icon = if panning {
            egui::CursorIcon::Grabbing
        } else if !matches!(doc.gesture, Gesture::Idle) {
            match doc.gesture {
                Gesture::Move { .. } => egui::CursorIcon::Move,
                _ => egui::CursorIcon::Crosshair,
            }
        } else if pin_here.is_some() || *pen.tool != Tool::Select {
            egui::CursorIcon::Crosshair
        } else if hover_world
            .and_then(|w| doc.current_sheet().and_then(|s| hit::item_at(&lib, s, w)))
            .is_some()
        {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Default
        };
        ui.ctx().set_cursor_icon(icon);
    }

    // Drawing, with the drawing as it now is.
    let Some(sheet_data) = doc.current_sheet() else {
        return out;
    };
    if settings.show_grid {
        draw_grid(&painter, rect, &frame, drawing::grid_ink(look), settings);
    }
    let ink = Ink::of(look);
    draw_selection(
        &painter,
        &lib,
        &frame,
        sheet_data,
        &doc.items,
        doc.selection,
        doc.finding.is_some(),
        look,
    );
    let hops = if settings.hop_wires && sheet_data.wires.len() <= HOP_WIRE_LIMIT {
        hops::hops(sheet_data)
    } else {
        Vec::new()
    };
    let mut taken = draw_sheet(
        &painter,
        &lib,
        &frame,
        sheet_data,
        &ink,
        &Build::of(doc, hops, look),
        settings,
    );

    draw_probes(&painter, &frame, doc, &mut taken, look);
    if pen.voltages {
        draw_voltages(
            &painter,
            &frame,
            &doc.node_voltages(),
            taken,
            look,
            settings,
        );
    }

    if geometry::sheet_bounds(&lib, sheet_data).is_none() && doc.gesture == Gesture::Idle {
        painter.text(
            clear_centre(rect, pen.clear),
            Align2::CENTER_CENTER,
            if *pen.tool == Tool::Select {
                tr("Drag a part from the list on the left, or write the circuit as code.")
            } else {
                tr("Click to place.")
            },
            eng::body(),
            color(p.text_secondary),
        );
    }

    let accent = color(p.accent_default);
    let snapped = hover_world.map(hit::snap);
    // A pin or wire end the pointer is about to use.
    if let Some(pin) = pin_here.filter(|_| matches!(pen.tool, Tool::Select | Tool::Wire)) {
        let at = frame.at((pin.x as f32, pin.y as f32));
        painter.circle_stroke(
            at,
            (frame.view.zoom * 0.6).clamp(5.0, 12.0),
            Stroke::new(2.0, accent),
        );
    }
    // What would be placed, drawn faintly where it would land.
    let placing = match (&dragged_in, pen.tool) {
        (Some(payload), _) => Some(payload_tool(payload)),
        (
            None,
            tool @ (Tool::Part(_) | Tool::Power(_) | Tool::Label | Tool::NoConnect | Tool::Probe),
        ) => Some(tool.clone()),
        _ => None,
    };
    if let (Some(tool), Some(at), true) = (placing, snapped, hover_world.is_some()) {
        if tool == Tool::Probe {
            let next = doc.probes.next;
            let ink = probe_ink(look, next).gamma_multiply(0.6);
            draw_probe(
                &painter,
                frame.at((at.x as f32, at.y as f32)),
                PROBE_AT[0],
                next,
                ink,
                look,
            );
        }
        draw_ghost(
            &painter, &lib, &frame, &tool, pen.ghost, at, &ink, look, settings,
        );
    }
    // The wire being drawn.
    if let Gesture::Wire { from, flip, .. } = &doc.gesture {
        let to = snapped.unwrap_or(*from);
        let points: Vec<Pos2> = edit::route(*from, to, !*flip)
            .iter()
            .map(|q| frame.at((q.x as f32, q.y as f32)))
            .collect();
        if points.len() >= 2 {
            painter.add(egui::Shape::line(points, Stroke::new(2.0, accent)));
        }
        let start = frame.at((from.x as f32, from.y as f32));
        painter.circle_filled(start, 4.0, accent);
        let end = frame.at((to.x as f32, to.y as f32));
        painter.circle_stroke(end, 5.0, Stroke::new(1.5, accent));
    }
    if let (Gesture::Band { from }, Some(at)) = (&doc.gesture, pointer) {
        let band = Rect::from_two_pos(frame.at(*from), at);
        painter.rect_filled(band, 2.0, accent.gamma_multiply(0.14));
        painter.rect_stroke(
            band,
            2.0,
            Stroke::new(1.0, accent),
            egui::StrokeKind::Inside,
        );
    }

    out
}

/// Keys that belong to the drawing itself.
fn keys(ui: &Ui, doc: &mut Open, pen: &Pen, out: &mut Out) {
    let (escape, space, arrows, released) = ui.input(|i| {
        let step = |k: Key| i.key_pressed(k);
        (
            i.key_pressed(Key::Escape),
            step(Key::Space),
            (
                i32::from(step(Key::ArrowRight)) - i32::from(step(Key::ArrowLeft)),
                i32::from(step(Key::ArrowDown)) - i32::from(step(Key::ArrowUp)),
            ),
            [
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
            ]
            .iter()
            .any(|k| i.key_released(*k)),
        )
    });
    if escape {
        if doc.gesture != Gesture::Idle {
            doc.gesture = Gesture::Idle;
        } else if *pen.tool != Tool::Select {
            out.tool = Some(Tool::Select);
        } else if !doc.items.is_empty() {
            doc.set_items(Items::new());
        }
    }
    if space {
        if let Gesture::Wire { flip, .. } = &mut doc.gesture {
            *flip = !*flip;
        }
    }
    if arrows != (0, 0) {
        if doc.items.is_empty() {
            // Nothing selected: the arrows move the view instead.
            doc.view = doc
                .view
                .panned((-arrows.0 as f32 * 40.0, -arrows.1 as f32 * 40.0));
        } else if matches!(doc.gesture, Gesture::Idle) {
            doc.move_selection(arrows.0, arrows.1);
        }
    }
    if released {
        doc.end_gesture();
    }
}

fn context_menu(ui: &mut Ui, look: &Look, doc: &Open, commands: &mut Vec<Cmd>) {
    let mac = cfg!(target_os = "macos");
    ui.set_min_width(menu::metric::MIN_WIDTH);
    let has = !doc.items.is_empty();
    let rows: [(Cmd, bool); 9] = [
        (Cmd::Cut, has),
        (Cmd::Copy, has),
        (Cmd::Paste, true),
        (Cmd::Duplicate, has),
        (Cmd::Delete, has),
        (Cmd::RotateRight, has),
        (Cmd::MirrorHorizontal, has),
        (Cmd::SelectAll, true),
        (Cmd::FitView, true),
    ];
    for (i, (cmd, enabled)) in rows.into_iter().enumerate() {
        if i == 5 || i == 7 {
            menu::separator(ui, look);
        }
        let mut row = menu::Item::new(cmd.translated()).gutter();
        if let Some(icon) = cmd.icon() {
            row = row.icon(icon);
        }
        let shortcut = cmd.shortcut_label(mac);
        if let Some(s) = &shortcut {
            row = row.shortcut(s);
        }
        if !enabled {
            row = row.enabled(false);
        }
        if menu::item(ui, look, &row).clicked() && enabled {
            commands.push(cmd);
            ui.close();
        }
    }
}

/// What is drawn inside the circle of a voltage source, in the part's own units: a wave for one
/// that swings, steps for one that switches, and its two signs for the others.
fn wave(value: &str) -> Vec<Vec<(f32, f32)>> {
    let starts = |word: &str| {
        value
            .trim_start()
            .get(..word.len())
            .is_some_and(|v| v.eq_ignore_ascii_case(word))
    };
    if starts("SIN") {
        let turn = |i: u8| {
            let t = f32::from(i) / 24.0;
            (-1.7 + 3.4 * t, -(t * std::f32::consts::TAU).sin())
        };
        return vec![(0..=24).map(turn).collect()];
    }
    if starts("PULSE") {
        return vec![vec![
            (-1.7, 0.9),
            (-0.8, 0.9),
            (-0.8, -0.9),
            (0.8, -0.9),
            (0.8, 0.9),
            (1.7, 0.9),
        ]];
    }
    vec![
        vec![(-0.7, -1.3), (0.7, -1.3)],
        vec![(0.0, -2.0), (0.0, -0.6)],
        vec![(-0.7, 1.4), (0.7, 1.4)],
    ]
}

/// The middle of what the islands leave free.
fn clear_centre(rect: Rect, clear: Insets) -> Pos2 {
    Rect::from_min_max(
        rect.min + vec2(clear.left, clear.top),
        rect.max - vec2(clear.right, clear.bottom),
    )
    .center()
}

/// Where the head of a probe goes from the point it touches, the first that is free.
const PROBE_AT: [(f32, f32); 6] = [
    (-14.0, -36.0),
    (14.0, -36.0),
    (-36.0, -14.0),
    (36.0, -14.0),
    (-14.0, 36.0),
    (14.0, 36.0),
];
const PROBE_R: f32 = 13.0;

/// The probes of the oscilloscope, each on the net it reads and off the parts and words there.
fn draw_probes(
    painter: &egui::Painter,
    frame: &Frame,
    doc: &Open,
    taken: &mut Vec<Rect>,
    look: &Look,
) {
    for channel in Channel::ALL {
        let Some((sheet, point)) = doc.probes.get(channel).and_then(|p| p.at) else {
            continue;
        };
        if sheet != doc.sheet {
            continue;
        }
        let at = frame.at((point.x as f32, point.y as f32));
        let head = |d: (f32, f32)| {
            Rect::from_center_size(at + vec2(d.0, d.1), vec2(1.0, 1.0) * PROBE_R * 2.2)
        };
        let free = PROBE_AT
            .into_iter()
            .find(|d| {
                let stem = [0.35, 0.5, 0.7]
                    .map(|f| Rect::from_center_size(at + vec2(d.0, d.1) * f, vec2(8.0, 8.0)));
                !taken
                    .iter()
                    .any(|t| t.intersects(head(*d)) || stem.iter().any(|s| t.intersects(*s)))
            })
            .unwrap_or(PROBE_AT[0]);
        draw_probe(painter, at, free, channel, probe_ink(look, channel), look);
        taken.push(head(free));
    }
}

/// A probe: a dot on the net, and its letter at the end of a stem.
fn draw_probe(
    painter: &egui::Painter,
    at: Pos2,
    head: (f32, f32),
    channel: Channel,
    ink: Color32,
    look: &Look,
) {
    let head = at + vec2(head.0, head.1);
    painter.line_segment([at, head], Stroke::new(2.4, ink));
    painter.circle_filled(at, 7.0, drawing::sheet(look));
    painter.circle_filled(at, 5.0, ink);
    painter.circle_filled(head, PROBE_R, ink);
    painter.text(
        head,
        Align2::CENTER_CENTER,
        channel.letter(),
        FontId::new(13.0, FontFamily::Name(eng::SEMIBOLD.into())),
        color(look.palette.text_on_accent),
    );
}

/// The operating point on the drawing: each net's voltage in small grey figures beside its wire.
fn draw_voltages(
    painter: &egui::Painter,
    frame: &Frame,
    nodes: &[NodeVoltage],
    mut taken: Vec<Rect>,
    look: &Look,
    settings: &Settings,
) {
    if frame.view.zoom < 5.0 {
        return;
    }
    let p = &look.palette;
    let size = drawing::font(settings, frame.view.zoom).size;
    let font = FontId::new((size * 0.92).max(9.0), FontFamily::Monospace);
    for node in nodes {
        let galley =
            painter.layout_no_wrap(node.text.clone(), font.clone(), color(p.text_tertiary));
        let size = galley.size() + vec2(4.0, 2.0);
        let runs: Vec<(Pos2, Pos2)> = node
            .runs
            .iter()
            .map(|(a, b)| (frame.at(*a), frame.at(*b)))
            .collect();
        // With no room for it the voltage is still in the table, and zooming in makes room.
        let Some(tag) = drawing::beside(&runs, size, &taken) else {
            continue;
        };
        painter.galley(tag.min + vec2(2.0, 1.0), galley, color(p.text_tertiary));
        taken.push(tag);
    }
}

/// What a tool would place, drawn faintly at `at`.
#[allow(clippy::too_many_arguments)]
fn draw_ghost(
    painter: &egui::Painter,
    lib: &Library,
    frame: &Frame,
    tool: &Tool,
    ghost: Ghost,
    at: Point,
    ink: &Ink,
    look: &Look,
    settings: &Settings,
) {
    let faint = |c: Color32| c.gamma_multiply(0.55);
    let ink = Ink {
        part: faint(ink.part),
        body: ink.body,
        wire: faint(ink.wire),
        pin: faint(ink.pin),
        chosen: faint(ink.chosen),
        label: faint(ink.label),
        power: faint(ink.power),
        refdes: faint(ink.refdes),
        value: faint(ink.value),
        mark: faint(ink.mark),
    };
    let zoom = frame.view.zoom;
    let hand = Hand::of(settings, zoom);
    let line = hand.line;
    match tool {
        Tool::Part(id) => {
            let Some(def) = lib.get(id) else {
                return;
            };
            let mut part = edit::new_part(def, &def.prefix, at);
            part.rotation = ghost.rotation();
            part.mirror = ghost.mirror;
            draw_part(painter, frame, &part, &part.value, def, &ink, &hand);
            for pin in edit::pin_points(lib, &part) {
                painter.circle_filled(
                    frame.at((pin.x as f32, pin.y as f32)),
                    (zoom * 0.2).clamp(2.0, 4.0),
                    color(look.palette.accent_default),
                );
            }
        }
        Tool::Power(name) => {
            let port = edit::new_power_port(name, at);
            draw_power(painter, frame, at.x, at.y, port.style, name, &ink, &hand);
        }
        Tool::Label => {
            let a = frame.at((at.x as f32, at.y as f32));
            painter.line_segment([a, a + vec2(zoom * 3.0, 0.0)], Stroke::new(line, ink.label));
        }
        Tool::NoConnect => {
            let a = frame.at((at.x as f32, at.y as f32));
            let d = (zoom * 0.45).clamp(3.0, 9.0);
            let stroke = Stroke::new(line, ink.mark);
            painter.line_segment([a + vec2(-d, -d), a + vec2(d, d)], stroke);
            painter.line_segment([a + vec2(-d, d), a + vec2(d, -d)], stroke);
        }
        Tool::Select | Tool::Wire | Tool::Probe => {}
    }
}

/// The first sheet of `schematic` with something on it, drawn to fill `rect`: a picture of the
/// file. Text is left out, since it could not be read at that size.
pub fn file_picture(painter: &egui::Painter, look: &Look, rect: Rect, schematic: &Schematic) {
    let lib = schematic.library();
    let Some((sheet, bounds)) = schematic
        .sheets
        .iter()
        .find_map(|s| Some((s, geometry::sheet_bounds(&lib, s)?)))
    else {
        return;
    };
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let frame = Frame {
        origin: rect.min,
        size,
        view: View::fit(bounds, size, 6.0),
    };
    draw_sheet(
        painter,
        &lib,
        &frame,
        sheet,
        &Ink::of(look),
        &Build::default(),
        &Settings::default(),
    );
}

/// The symbol of `part` drawn to fill `rect`, in the accent as in the palette.
pub fn symbol(
    painter: &egui::Painter,
    look: &Look,
    rect: Rect,
    lib: &Library,
    part: &Part,
    zigzag: bool,
) {
    let Some(def) = lib.get(&part.lib_id) else {
        return;
    };
    let mut part = part.clone();
    (part.rotation, part.mirror) = (Rotation::R0, false);
    part.position = Point::new(0, 0);
    let Some(bounds) = geometry::part_bounds(lib, &part) else {
        return;
    };
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let frame = Frame {
        origin: rect.min,
        size,
        view: View::fit(bounds, size, 1.0),
    };
    let mut ink = Ink::plain(color(look.palette.accent_default));
    ink.body = color(look.palette.accent_subtle);
    draw_part(
        painter,
        &frame,
        &part,
        &part.value,
        def,
        &ink,
        &Hand::thumbnail(zigzag),
    );
}

/// A part of the library as the palette shows it: lying down when it has two ends, its body in the
/// accent and a square where each wire goes.
pub fn tile(painter: &egui::Painter, look: &Look, rect: Rect, lib_id: &str, zigzag: bool) {
    let lib = Library::builtin();
    let Some(def) = lib.get(lib_id) else {
        return;
    };
    let mut part = edit::new_part(def, &def.prefix, Point::new(0, 0));
    let standing = geometry::part_bounds(lib, &part).is_some_and(|b| b.height() > b.width());
    let source = matches!(def.device, Device::VSource | Device::ISource);
    if def.pins.len() == 2 && standing && !source {
        part.rotation = Rotation::R90;
    }
    let Some(bounds) = geometry::part_bounds(lib, &part) else {
        return;
    };
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let mut view = View::fit(bounds, size, 3.0);
    // Parts of any size come out about as big as each other.
    view.zoom = view.zoom.min(7.0);
    let frame = Frame {
        origin: rect.min,
        size,
        view,
    };
    let p = &look.palette;
    let mut ink = Ink::plain(color(p.accent_default));
    ink.body = color(p.accent_subtle);
    draw_part(
        painter,
        &frame,
        &part,
        &part.value,
        def,
        &ink,
        &Hand::thumbnail(zigzag),
    );
    for q in edit::pin_points(lib, &part) {
        let at = frame.at((q.x as f32, q.y as f32));
        painter.rect_filled(
            Rect::from_center_size(at, egui::Vec2::splat(4.5)),
            0.5,
            color(p.status_info_fg),
        );
    }
}

/// A power port's symbol drawn to fill `rect`, for the palette.
pub fn thumbnail_power(painter: &egui::Painter, rect: Rect, name: &str, ink: Color32) {
    let port = edit::new_power_port(name, Point::new(0, 0));
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let zoom = (size.1 / 5.0).min(size.0 / 3.0).max(1.0);
    let centre = match port.style {
        PowerStyle::Ground => (0.0, 1.8),
        PowerStyle::Supply => (0.0, -0.8),
    };
    let frame = Frame {
        origin: rect.min,
        size,
        view: View { centre, zoom },
    };
    draw_power(
        painter,
        &frame,
        0,
        0,
        port.style,
        name,
        &Ink::plain(ink),
        &Hand::thumbnail(false),
    );
}

/// `sheet` drawn to fill `rect` the way `settings` would draw it, for Preferences.
pub fn preview(
    painter: &egui::Painter,
    rect: Rect,
    look: &Look,
    sheet: &Sheet,
    settings: &Settings,
) {
    let lib = Library::builtin();
    let paper = drawing::paper(look, settings);
    painter.rect_filled(rect, 6.0, drawing::sheet(&paper));
    let Some(bounds) = geometry::sheet_bounds(lib, sheet) else {
        return;
    };
    let size = (rect.width().max(1.0), rect.height().max(1.0));
    let frame = Frame {
        origin: rect.min,
        size,
        view: View::fit(bounds, size, 12.0),
    };
    if settings.show_grid {
        draw_grid(painter, rect, &frame, drawing::grid_ink(&paper), settings);
    }
    let build = Build {
        hops: if settings.hop_wires {
            hops::hops(sheet)
        } else {
            Vec::new()
        },
        ..Build::default()
    };
    draw_sheet(
        painter,
        lib,
        &frame,
        sheet,
        &Ink::of(&paper),
        &build,
        settings,
    );
}

fn draw_grid(
    painter: &egui::Painter,
    rect: Rect,
    frame: &Frame,
    ink: Color32,
    settings: &Settings,
) {
    let min_px = settings.grid_spacing.min_points();
    // Marks a grid unit apart, thinned out until they are at least `min_px` points apart.
    let mut step = 1.0_f32;
    while step * frame.view.zoom < min_px && step < 1000.0 {
        // 1, 2, 5, 10, 20, 50…
        step *= if step.log10().fract() > 0.2 && step.log10().fract() < 0.4 {
            2.5
        } else {
            2.0
        };
    }
    let (w0, w1) = (
        frame.view.to_world((0.0, 0.0), frame.size),
        frame.view.to_world(frame.size, frame.size),
    );
    let (x0, x1) = ((w0.0 / step).floor() as i32, (w1.0 / step).ceil() as i32);
    let (y0, y1) = ((w0.1 / step).floor() as i32, (w1.1 / step).ceil() as i32);
    // A zoomed-out view of a huge sheet would otherwise draw millions of dots.
    if (x1 - x0).saturating_mul(y1 - y0) > 40_000 {
        return;
    }
    let xs: Vec<f32> = (x0..=x1)
        .map(|x| frame.at((x as f32 * step, 0.0)).x)
        .collect();
    let ys: Vec<f32> = (y0..=y1)
        .map(|y| frame.at((0.0, y as f32 * step)).y)
        .collect();
    drawing::grid(painter, rect, &xs, &ys, settings.grid_style, ink);
}

#[allow(clippy::too_many_arguments)]
fn draw_selection(
    painter: &egui::Painter,
    lib: &Library,
    frame: &Frame,
    sheet: &Sheet,
    items: &Items,
    selection: Option<Selection>,
    from_finding: bool,
    look: &Look,
) {
    let p = &look.palette;
    let (stroke, fill) = if from_finding {
        (color(p.status_danger_fg), color(p.status_danger_bg))
    } else {
        (color(p.accent_default), color(p.accent_subtle))
    };
    let boxed = |b: geometry::Bounds| {
        let r = Rect::from_two_pos(frame.at(b.expanded(0.8).min), frame.at(b.expanded(0.8).max));
        painter.rect_filled(r, 8.0, fill);
        // The part itself is drawn in the accent; only what a finding points at needs a ring.
        if from_finding {
            painter.rect_stroke(r, 8.0, Stroke::new(1.5, stroke), egui::StrokeKind::Inside);
        }
    };
    for item in items {
        if let Item::Wire(i) = item {
            let Some(w) = sheet.wires.get(*i) else {
                continue;
            };
            let pts: Vec<Pos2> = w
                .points
                .iter()
                .map(|q| frame.at((q.x as f32, q.y as f32)))
                .collect();
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(5.0, stroke.gamma_multiply(0.5)),
                ));
            }
        } else if let Some(b) = hit::item_bounds(lib, sheet, *item) {
            boxed(b);
        }
    }
    // A finding points at a spot as well as at a part.
    if let Some(Selection::Spot { x, y, .. }) = selection {
        let at = frame.at((x as f32, y as f32));
        let r = (1.6 * frame.view.zoom).max(8.0);
        painter.circle_filled(at, r, fill);
        painter.circle_stroke(at, r, Stroke::new(1.5, stroke));
    }
}
/// Draws the sheet and returns where its parts and words are, so that what is written on top of it
/// can keep off them.
fn draw_sheet(
    painter: &egui::Painter,
    lib: &Library,
    frame: &Frame,
    sheet: &Sheet,
    ink: &Ink,
    build: &Build<'_>,
    settings: &Settings,
) -> Vec<Rect> {
    let mut taken = Vec::new();
    let zoom = frame.view.zoom;
    let hand = Hand::of(settings, zoom);
    let (line, text, font) = (hand.line, hand.names, &hand.font);
    let pt = |x: i32, y: i32| frame.at((x as f32, y as f32));

    for (wi, wire) in sheet.wires.iter().enumerate() {
        let points = hopped_wire(frame, wire, wi, &build.hops);
        if points.len() >= 2 {
            // A tag over another net's wire would seem to be about that net.
            taken.extend(
                points
                    .windows(2)
                    .map(|w| Rect::from_two_pos(w[0], w[1]).expand(1.0)),
            );
            let tone = build.probed.get(&wi).copied().unwrap_or(ink.wire);
            painter.add(egui::Shape::line(points, Stroke::new(line, tone)));
        }
    }
    for (k, part) in sheet.parts.iter().enumerate() {
        if let Some(def) = lib.get(&part.lib_id) {
            let chosen = build.chosen.contains(&k);
            let value = build
                .values
                .get(part.refdes.as_str())
                .copied()
                .unwrap_or(&part.value);
            if let Some(b) = geometry::def_bounds(def, part) {
                taken.push(Rect::from_two_pos(frame.at(b.min), frame.at(b.max)));
            }
            let tone = if chosen {
                Ink {
                    part: ink.chosen,
                    ..*ink
                }
            } else {
                *ink
            };
            taken.extend(draw_part(painter, frame, part, value, def, &tone, &hand));
            if chosen {
                let side = (zoom * 0.5).clamp(5.0, 9.0);
                for pin in edit::pin_points(lib, part) {
                    let end = Rect::from_center_size(pt(pin.x, pin.y), vec2(side, side));
                    painter.rect_filled(end, 1.0, ink.pin);
                }
            }
            if build.not_fitted.contains(&part.refdes.as_str()) {
                // A part that is not populated wears a cross over its body.
                if let Some(b) = geometry::def_bounds(def, part) {
                    let (a, c) = (frame.at((b.min.0, b.min.1)), frame.at((b.max.0, b.max.1)));
                    let stroke = Stroke::new(line, ink.mark);
                    painter.line_segment([a, c], stroke);
                    painter.line_segment([pos2(a.x, c.y), pos2(c.x, a.y)], stroke);
                }
            }
        } else {
            // A symbol the library does not have: a marked box, so it is not silently missing.
            let at = pt(part.position.x, part.position.y);
            let r = Rect::from_center_size(at, vec2(zoom * 4.0, zoom * 2.0));
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(line, ink.mark),
                egui::StrokeKind::Inside,
            );
            if text {
                painter.text(
                    at,
                    Align2::CENTER_CENTER,
                    &part.refdes,
                    font.clone(),
                    ink.mark,
                );
            }
        }
    }
    for j in &sheet.junctions {
        painter.circle_filled(
            pt(j.position.x, j.position.y),
            drawing::junction_radius(settings, zoom),
            build
                .probed
                .iter()
                .find(|(w, _)| probes::touches(sheet, **w, j.position))
                .map_or(ink.wire, |(_, tone)| *tone),
        );
    }
    for n in &sheet.no_connects {
        let at = pt(n.position.x, n.position.y);
        let d = (zoom * 0.45).clamp(3.0, 9.0);
        let stroke = Stroke::new(line, ink.mark);
        painter.line_segment([at + vec2(-d, -d), at + vec2(d, d)], stroke);
        painter.line_segment([at + vec2(-d, d), at + vec2(d, -d)], stroke);
    }
    for port in &sheet.power_ports {
        taken.push(draw_power(
            painter,
            frame,
            port.position.x,
            port.position.y,
            port.style,
            &port.name,
            ink,
            &hand,
        ));
    }
    for label in &sheet.labels {
        let at = pt(label.position.x, label.position.y);
        let galley = painter.layout_no_wrap(label.name.clone(), font.clone(), ink.label);
        let (w, galley_height) = (galley.size().x, galley.size().y);
        let inset = zoom * 0.4;
        if text {
            painter.galley(at + vec2(inset, -galley.size().y - 1.0), galley, ink.label);
        }
        let stroke = Stroke::new(line, ink.label);
        let end = if text {
            at.x + inset + w
        } else {
            at.x + zoom * 3.0
        };
        painter.line_segment([at, pos2(end, at.y)], stroke);
        taken.push(Rect::from_min_max(
            pos2(at.x, at.y - galley_height - 1.0),
            pos2(end, at.y + 1.0),
        ));
        if label.scope == LabelScope::Global {
            // A global label wears a small flag at the anchor.
            painter.circle_filled(at, (zoom * 0.22).clamp(2.0, 5.0), ink.label);
        }
    }
    taken
}

/// The corners of a wire in screen space, with a small arc over every crossing that is not joined.
/// `hops` is sorted by wire, segment and position, as [`hops::hops`] returns it.
fn hopped_wire(frame: &Frame, wire: &Wire, index: usize, hops: &[Hop]) -> Vec<Pos2> {
    const STEPS: usize = 10;
    let first = hops.partition_point(|h| h.wire < index);
    let mine: Vec<&Hop> = hops
        .get(first..)
        .unwrap_or_default()
        .iter()
        .take_while(|h| h.wire == index)
        .collect();
    let at = |x: f32, y: f32| frame.at((x, y));
    let mut out = Vec::with_capacity(wire.points.len() + mine.len() * (STEPS + 2));
    for (si, pair) in wire.points.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        if si == 0 {
            out.push(at(a.x as f32, a.y as f32));
        }
        let mut crossings: Vec<i32> = mine
            .iter()
            .filter(|h| h.segment == si)
            .map(|h| h.at.x)
            .collect();
        let dir = if b.x >= a.x { 1.0 } else { -1.0 };
        if dir < 0.0 {
            crossings.reverse();
        }
        let y = a.y as f32;
        for x in crossings {
            let x = x as f32;
            for k in 0..=STEPS {
                let t = std::f32::consts::PI * k as f32 / STEPS as f32;
                out.push(at(x - dir * HOP_RADIUS * t.cos(), y - HOP_RADIUS * t.sin()));
            }
        }
        out.push(at(b.x as f32, b.y as f32));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_part(
    painter: &egui::Painter,
    frame: &Frame,
    part: &Part,
    value: &str,
    def: &PartDef,
    ink: &Ink,
    hand: &Hand,
) -> [Rect; 2] {
    let stroke = Stroke::new(hand.line, ink.part);
    let zigzag = hand.zigzag && matches!(def.device, Device::Resistor | Device::Potentiometer);
    let at = |q: circuito_core::schematic::Point| frame.at(geometry::place(part, q));
    let source = def.device == Device::VSource;
    for shape in &def.shapes {
        match shape {
            // The marks inside the circle of a voltage source say what it gives: see `wave`.
            Shape::Polyline { points, .. } if source && points.iter().all(|q| q.y.abs() <= 2) => {}
            Shape::Polyline {
                points,
                closed,
                filled,
            } => {
                let pts: Vec<Pos2> = points.iter().map(|q| at(*q)).collect();
                if pts.len() < 2 {
                    continue;
                }
                if *closed && *filled {
                    painter.add(egui::Shape::convex_polygon(pts, ink.part, stroke));
                } else if *closed {
                    painter.add(egui::Shape::convex_polygon(pts, ink.body, stroke));
                } else {
                    painter.add(egui::Shape::line(pts, stroke));
                }
            }
            // The body of a resistor in the other of the two standard symbols.
            Shape::Rect { min, max } if zigzag => {
                let (x, top) = ((min.x + max.x) as f32 / 2.0, min.y as f32);
                let (half, step) = ((max.x - min.x) as f32 / 2.0, (max.y - min.y) as f32 / 12.0);
                let mut pts = vec![frame.at(geometry::place_f(part, (x, top)))];
                for i in 0..6 {
                    let side = if i % 2 == 0 { half } else { -half };
                    let y = top + step * (2 * i + 1) as f32;
                    pts.push(frame.at(geometry::place_f(part, (x + side, y))));
                }
                pts.push(frame.at(geometry::place_f(part, (x, max.y as f32))));
                painter.add(egui::Shape::line(pts, stroke));
            }
            Shape::Rect { min, max } => {
                let corners = vec![
                    at(*min),
                    at(circuito_core::schematic::Point::new(max.x, min.y)),
                    at(*max),
                    at(circuito_core::schematic::Point::new(min.x, max.y)),
                ];
                painter.add(egui::Shape::convex_polygon(corners, ink.body, stroke));
            }
            Shape::Circle { center, radius } => {
                painter.circle(
                    at(*center),
                    *radius as f32 * frame.view.zoom,
                    ink.body,
                    stroke,
                );
            }
            Shape::Arc {
                center,
                radius,
                start_deg,
                end_deg,
            } => {
                let (cx, cy) = (center.x as f32, center.y as f32);
                let r = *radius as f32;
                let start = *start_deg as f32;
                let mut end = *end_deg as f32;
                if end < start {
                    end += 360.0;
                }
                let steps = (((end - start) / 8.0).ceil() as usize).clamp(2, 90);
                let pts: Vec<Pos2> = (0..=steps)
                    .map(|i| {
                        let a = (start + (end - start) * i as f32 / steps as f32).to_radians();
                        frame.at(geometry::place_f(
                            part,
                            (cx + r * a.cos(), cy - r * a.sin()),
                        ))
                    })
                    .collect();
                painter.add(egui::Shape::line(pts, stroke));
            }
        }
    }
    if source {
        for pts in wave(value) {
            let pts = pts
                .into_iter()
                .map(|q| frame.at(geometry::place_f(part, q)))
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
        }
    }
    let mut words = [Rect::NOTHING; 2];
    if !hand.references && !hand.values {
        return words;
    }
    let Some(b) = geometry::def_bounds(def, part) else {
        return words;
    };
    let (cx, cy) = b.centre();
    let pad = 0.9;
    let (name_at, value_at) = if b.width() >= b.height() {
        (
            ((cx, b.min.1 - pad), Align2::CENTER_BOTTOM),
            ((cx, b.max.1 + pad), Align2::CENTER_TOP),
        )
    } else if hand.references && hand.values {
        (
            ((b.max.0 + pad, cy - 0.2), Align2::LEFT_BOTTOM),
            ((b.max.0 + pad, cy + 0.2), Align2::LEFT_TOP),
        )
    } else {
        // Alone beside the part, a word sits at its middle.
        let middle = ((b.max.0 + pad, cy), Align2::LEFT_CENTER);
        (middle, middle)
    };
    let write = |(at, align), text: &str, font: &FontId, ink| {
        painter.text(frame.at(at), align, text, font.clone(), ink)
    };
    if hand.references {
        words[0] = write(name_at, &part.refdes, &hand.strong, ink.refdes);
    }
    if hand.values {
        words[1] = write(
            value_at,
            &with_unit(value, def.device),
            &hand.font,
            ink.value,
        );
    }
    words
}

#[allow(clippy::too_many_arguments)]
fn draw_power(
    painter: &egui::Painter,
    frame: &Frame,
    x: i32,
    y: i32,
    style: PowerStyle,
    name: &str,
    ink: &Ink,
    hand: &Hand,
) -> Rect {
    let z = frame.view.zoom;
    let at = frame.at((x as f32, y as f32));
    let stroke = Stroke::new(hand.line, ink.power);
    match style {
        PowerStyle::Ground => {
            let bottom = at + vec2(0.0, z * 1.0);
            painter.line_segment([at, bottom], stroke);
            for (i, half) in [0.9_f32, 0.55, 0.2].into_iter().enumerate() {
                let yy = bottom.y + i as f32 * z * 0.4;
                painter.line_segment(
                    [pos2(at.x - half * z, yy), pos2(at.x + half * z, yy)],
                    stroke,
                );
            }
            Rect::from_min_max(at - vec2(z, 0.0), at + vec2(z, z * 2.0))
        }
        PowerStyle::Supply => {
            let top = at - vec2(0.0, z * 1.2);
            painter.line_segment([at, top], stroke);
            painter.line_segment([top - vec2(z * 0.9, 0.0), top + vec2(z * 0.9, 0.0)], stroke);
            let mark = Rect::from_min_max(top - vec2(z, 0.0), at + vec2(z, 0.0));
            if hand.names {
                mark.union(painter.text(
                    top - vec2(0.0, z * 0.3),
                    Align2::CENTER_BOTTOM,
                    name,
                    hand.font.clone(),
                    ink.power,
                ))
            } else {
                mark
            }
        }
    }
}
