// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window: the title bar, and under it the sheet from edge to edge with everything else
//! floating over it: the workspace and its tools, the components, the instruments, the state.
//! Everything here only draws and collects what the person did; the app carries it out after the
//! frame, so no widget holds a borrow of the state it changes.

use circuito_app::commands::Cmd;
use circuito_app::editing::Tool;
use circuito_app::geometry::Insets;
use circuito_app::i18n::tr;
use circuito_app::settings::ResistorSymbol;
use circuito_app::workspace::{Bottom, Side, Tab};
use egui::{pos2, vec2, Id, Rect, Sense, Ui, UiBuilder};
use nodalia_theme::engineering::{
    self as eng, layout, menu, Document, Look, TitleAction, TitleBar, TitleLabels,
};
use nodalia_theme::for_egui::color;
use nodalia_theme::Mode;

use crate::app::{App, Overlay};
use crate::home::HomeAction;
use crate::widgets::icon_button;
use crate::{
    bench, canvas, chrome, codepane, frame, home, inspector, overlays, palette, panels, quick,
    tools,
};

const MIN_CENTER: f32 = 420.0;
/// The column of instruments.
const COLUMN_W: std::ops::RangeInclusive<f32> = 320.0..=400.0;
/// The left panel while it holds the circuit's text.
const CODE_W: f32 = 380.0;
/// The wide panel: how high it starts, the least it can be and what it leaves to the drawing.
const WIDE_H: f32 = 360.0;
const WIDE_MIN: f32 = 200.0;
const DRAWING_MIN: f32 = 180.0;

fn file_menu_id() -> Id {
    Id::unique("circuito-file-menu")
}

fn app_menu_id() -> Id {
    Id::unique("circuito-app-menu")
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let ctx = ui.ctx().clone();
    let (look, mode) = app.look(&ctx);
    let ndl = app.ndl_controls();
    let full = ui.max_rect();
    ui.painter()
        .rect_filled(full, 0.0, color(look.palette.surface_window));

    let mut cmds: Vec<Cmd> = Vec::new();
    let gap = layout::GAP;
    app.hover = None;

    let title = Rect::from_min_size(full.min, vec2(full.width(), layout::TITLE_BAR));
    title_bar(ui, title, app, &look, mode, ndl, &mut cmds);

    let window = full;
    let full = app.assistant_panel(ui, &look, window, title.bottom());

    if app.home || app.ws.active().is_none() {
        home_screen(ui, &look, app, full, title, &mut cmds);
        overlays::show(&ctx, app, &look);
        toasts(ui, app, &look);
        if ndl {
            chrome::resize_edges(ui, window);
        }
        for cmd in cmds {
            app.run(cmd);
        }
        return;
    }

    let row = Rect::from_min_max(
        pos2(full.left() + gap, title.bottom()),
        pos2(full.right() - gap, title.bottom() + frame::TOP),
    );
    let status = Rect::from_min_max(
        pos2(full.left() + gap, full.bottom() - gap - layout::STATUS_BAR),
        pos2(full.right() - gap, full.bottom() - gap),
    );
    let sheet = Rect::from_min_max(pos2(full.left(), title.bottom()), full.max);
    let body = Rect::from_min_max(
        pos2(row.left(), row.bottom() + gap),
        pos2(row.right(), status.top() - gap),
    );
    let place = place(app, body);

    // The sheet goes first and fills the window; everything else floats over it.
    sheet_content(ui, &look, app, sheet, body, &place, &ctx, &mut cmds);

    cover(ui, row, "row");
    let mut bar = frame::Asked::default();
    tools::show(ui, &look, app, row, &mut bar);
    cmds.append(&mut bar.cmds);
    if let Some(i) = bar.analysis {
        app.ws.choose_analysis(i);
        cmds.push(Cmd::Run);
    }
    if let Some(r) = place.left {
        left_panel(ui, &look, app, r);
    }
    if let Some(r) = place.right {
        right_column(ui, &look, app, r, &mut cmds);
    }
    if let Some(r) = place.wide {
        wide_panel(ui, &look, app, r, &mut cmds);
    }

    cover(ui, status, "status-cover");
    let info = panels::StatusInfo {
        busy: app.ws.busy(),
        lost: app.ws.runner_lost(),
        hover: app.hover,
        code: app.ws.active().is_some_and(|d| d.script_available()),
    };
    frame::status(ui, &look, status, |ui| {
        panels::status(ui, &look, app.ws.active(), &app.settings, info, &mut cmds);
    });

    overlays::show(&ctx, app, &look);
    toasts(ui, app, &look);
    if ndl {
        chrome::resize_edges(ui, window);
    }
    for cmd in cmds {
        app.run(cmd);
    }
}

/// Where each panel floats, and what they cover of the sheet between them.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    left: Option<Rect>,
    right: Option<Rect>,
    /// The wide panel: every signal of an analysis, under the drawing.
    wide: Option<Rect>,
}

/// Decide where the panels go in `body`. The side panels give way before the drawing does.
fn place(app: &App, body: Rect) -> Place {
    let gap = layout::GAP;
    let s = &app.settings;
    let coded = s.show_script && app.ws.active().is_some_and(|d| d.script_available());
    let left_w = if coded { CODE_W } else { layout::BROWSER_WIDTH };
    let right_w = (body.width() * 0.28).clamp(*COLUMN_W.start(), *COLUMN_W.end());
    let wide = app.ws.wide && !app.ws.active().is_some_and(|d| d.is_board());
    let mut left = s.show_navigator;
    let mut right = (s.show_results || s.show_properties) && !wide;
    let room = |l: bool, r: bool| {
        body.width() - if l { left_w + gap } else { 0.0 } - if r { right_w + gap } else { 0.0 }
    };
    if room(left, right) < MIN_CENTER {
        left = false;
    }
    if room(left, right) < MIN_CENTER {
        right = false;
    }
    let left = left.then(|| body.with_max_x(body.left() + left_w));
    let x0 = left.map_or(body.left(), |r| r.right() + gap);
    Place {
        left,
        right: right.then(|| body.with_min_x(body.right() - right_w)),
        wide: wide.then(|| Rect::from_min_max(pos2(x0, body.top()), body.max)),
    }
}

/// Keep what is under `rect` from getting the pointer.
fn cover(ui: &Ui, rect: Rect, id: &str) {
    ui.interact(
        rect,
        Id::unique(("circuito-cover", id)),
        Sense::click_and_drag(),
    )
    .on_hover_cursor(egui::CursorIcon::Default);
}

/// A panel over the sheet, as tall as what it holds and never taller than `room`.
fn floating(ui: &mut Ui, look: &Look, room: Rect, id: &str, add: impl FnOnce(&mut Ui)) -> Rect {
    let frame = eng::island(look);
    let key = Id::unique(("circuito-floating", id));
    let before: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
    let used = |h: f32| room.with_max_y((room.top() + h).min(room.bottom()));
    cover(ui, used(before), id);
    let back = ui.painter().add(egui::Shape::Noop);
    let inner = room - frame.inner_margin;
    let bottom = ui
        .scope_builder(UiBuilder::new().max_rect(inner).id_salt(id), |ui| {
            ui.shrink_clip_rect(room);
            add(ui);
            ui.min_rect().bottom()
        })
        .inner;
    let height = (bottom + f32::from(frame.inner_margin.bottom) - room.top()).max(0.0);
    let rect = used(height);
    ui.painter().set(
        back,
        egui::Shape::rect_filled(rect, frame.corner_radius, frame.fill),
    );
    if (height - before).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(key, height));
        ui.ctx().request_repaint();
    }
    rect
}

/// Home: the whole window under the title bar, with no ribbon or status bar (there is nothing
/// open to work on).
fn home_screen(
    ui: &mut Ui,
    look: &Look,
    app: &mut App,
    full: Rect,
    title: Rect,
    cmds: &mut Vec<Cmd>,
) {
    let area = Rect::from_min_max(pos2(full.left(), title.bottom()), full.max);
    let back = app.ws.active().is_some();
    let rows = app.settings.recent_rows;
    let asked = ui
        .scope_builder(UiBuilder::new().max_rect(area).id_salt("home"), |ui| {
            home::home(
                ui,
                look,
                &mut app.start,
                &mut app.settings,
                &mut app.thumbs,
                app.home_page,
                back,
            )
        })
        .inner;
    if rows != app.settings.recent_rows {
        app.save_settings();
    }
    match asked {
        Some(HomeAction::New) => cmds.push(Cmd::New),
        Some(HomeAction::Sample(s)) => app.open_sample(s),
        Some(HomeAction::SampleBoard) => app.open_sample_board(),
        Some(HomeAction::BlankBoard) => app.open_blank_board(),
        Some(HomeAction::SampleDeck) => app.open_sample_deck(),
        Some(HomeAction::Open) => cmds.push(Cmd::Open),
        Some(HomeAction::Recent(path)) => app.open_path(path),
        Some(HomeAction::Page(page)) => app.home_page = page,
        Some(HomeAction::Back) => app.home = false,
        Some(HomeAction::Show(cmd)) => cmds.push(cmd),
        Some(HomeAction::Failed(text)) => app.toast(text),
        None => {}
    }
}

/// How much of `room` the wide panel takes. Its top edge is dragged to give it more or less; a
/// double click puts it back.
fn wide_rect(ui: &mut Ui, look: &Look, room: Rect) -> Rect {
    let id = Id::unique("circuito-results-height");
    let gap = layout::GAP;
    let most = (room.height() - DRAWING_MIN - gap).max(WIDE_MIN);
    let wanted: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(WIDE_H);
    let height = wanted.clamp(WIDE_MIN, most);
    let top = room.bottom() - height;
    let bar = Rect::from_min_max(pos2(room.left(), top - gap), pos2(room.right(), top));
    let response = ui
        .interact(bar, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    if response.double_clicked() {
        ui.data_mut(|d| d.remove::<f32>(id));
    } else if response.dragged() {
        let next = (height - response.drag_delta().y).clamp(WIDE_MIN, most);
        ui.data_mut(|d| d.insert_temp(id, next));
    }
    if response.hovered() || response.dragged() {
        let grip = Rect::from_center_size(bar.center(), vec2(44.0, 4.0));
        ui.painter()
            .rect_filled(grip, 2.0, color(look.palette.accent_default));
    }
    room.with_min_y(top)
}

/// A rounded panel surface filling `rect` exactly: what does not fit is cut off at its edge, so
/// the panel never grows over the gap to its neighbours.
fn island(ui: &mut Ui, look: &Look, rect: Rect, id: &str, add: impl FnOnce(&mut Ui)) {
    let frame = eng::island(look);
    ui.painter()
        .rect_filled(rect, frame.corner_radius, frame.fill);
    let inner = rect - frame.inner_margin;
    ui.scope_builder(UiBuilder::new().max_rect(inner).id_salt(id), |ui| {
        ui.shrink_clip_rect(rect);
        add(ui);
    });
}

/// The left panel: the parts to draw with, what the circuit has, or its text; the layers, nets and
/// footprints of a board.
fn left_panel(ui: &mut Ui, look: &Look, app: &mut App, room: Rect) {
    if let Some(doc) = app.ws.active_mut().filter(|d| d.circuit.board.is_some()) {
        let mut said = None;
        floating(ui, look, room, "board-side", |ui| {
            said = crate::boardpanels::side(ui, look, doc);
        });
        if let Some(text) = said {
            app.toast(text);
        }
        return;
    }
    let drawable = app.ws.active().is_some_and(|d| d.editable());
    let coded = app.ws.active().is_some_and(|d| d.script_available());
    let zigzag = app.settings.resistor == ResistorSymbol::Zigzag;
    if !drawable {
        floating(ui, look, room, "circuit", |ui| {
            panels::navigator(ui, look, &mut app.ws, zigzag);
        });
        return;
    }
    let code = app.settings.show_script && coded;
    let side = app.ws.side;
    let mut code_asked = code;
    floating(ui, look, room, "side", |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (page, name) in [
                (Side::Parts, tr("Components")),
                (Side::Navigator, tr("Circuit")),
            ] {
                if eng::ribbon_tab(ui, look, name, !code && side == page).clicked() {
                    app.ws.side = page;
                    code_asked = false;
                }
            }
            if coded && eng::ribbon_tab(ui, look, tr("Code"), code).clicked() {
                code_asked = true;
            }
        });
        ui.add_space(6.0);
        match side {
            _ if code => {
                let now = ui.input(|i| i.time);
                if let Some(doc) = app.ws.active_mut() {
                    codepane::show(ui, look, doc, now);
                }
            }
            Side::Parts => palette::show(ui, look, &mut app.ws, &mut app.part_filter, zigzag),
            Side::Navigator => panels::navigator(ui, look, &mut app.ws, zigzag),
        }
    });
    if code_asked != code {
        app.run(Cmd::ToggleScript);
    }
}

/// The right column: the instruments; or the properties, or what the rules check found.
fn right_column(ui: &mut Ui, look: &Look, app: &mut App, room: Rect, cmds: &mut Vec<Cmd>) {
    let board = app.ws.active().is_some_and(|d| d.is_board());
    if board {
        // The findings take half of the column only when there are some.
        let found = app
            .ws
            .active()
            .and_then(|d| d.circuit.drc.as_ref())
            .is_some_and(|r| !r.violations.is_empty());
        let below = if found { room.height() * 0.5 } else { 160.0 };
        let half = room.with_max_y(room.bottom() - below);
        let above = properties(ui, look, app, half, false, cmds);
        let below = room.with_min_y(above.bottom() + layout::GAP);
        floating(ui, look, below, "findings", |ui| {
            eng::panel_header(ui, look, tr("Design rules check"), |_| {});
            crate::boardpanels::rules(ui, look, &mut app.ws, cmds);
        });
        return;
    }
    if app.settings.show_properties {
        properties(ui, look, app, room, true, cmds);
        return;
    }
    if app.ws.bottom == Bottom::Rules
        && app
            .ws
            .active()
            .is_some_and(|d| d.circuit.schematic.is_some())
    {
        floating(ui, look, room, "findings", |ui| {
            eng::panel_header(ui, look, tr("Rules check"), |ui| {
                if icon_button(
                    ui,
                    look,
                    "close",
                    tr("Back to the instruments"),
                    26.0,
                    false,
                )
                .clicked()
                {
                    cmds.push(Cmd::ShowSimulation);
                }
            });
            panels::rules(ui, look, &mut app.ws, cmds);
        });
        return;
    }
    // Each instrument is an island of its own, one under another.
    let key = Id::unique("circuito-bench-height");
    let before: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
    cover(
        ui,
        room.with_max_y((room.top() + before).min(room.bottom())),
        "bench",
    );
    let (asked, height) = ui
        .scope_builder(UiBuilder::new().max_rect(room).id_salt("bench"), |ui| {
            ui.shrink_clip_rect(room);
            let asked = bench::show(ui, look, &mut app.bench, &app.ws, &app.settings);
            (asked, ui.min_rect().height())
        })
        .inner;
    if (height - before).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(key, height));
        ui.ctx().request_repaint();
    }
    cmds.extend(asked.cmds);
    if let Some((channel, net)) = asked.probe {
        if let Some(doc) = app.ws.active_mut() {
            doc.put_probe(channel, &net);
        }
    }
    if let Some(i) = asked.open {
        app.ws.choose_analysis(i);
        app.ws.wide = true;
    }
}

/// What is selected, with everything about it that can be changed.
fn properties(
    ui: &mut Ui,
    look: &Look,
    app: &mut App,
    room: Rect,
    closes: bool,
    cmds: &mut Vec<Cmd>,
) -> Rect {
    let mut asked = inspector::Asked::default();
    let rect = floating(ui, look, room, "properties", |ui| {
        asked = inspector::show(ui, look, app.ws.active());
    });
    if closes {
        let at = Rect::from_min_size(
            pos2(rect.right() - 36.0, rect.top() + 6.0),
            vec2(26.0, 26.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(at).id_salt("close"), |ui| {
            if icon_button(
                ui,
                look,
                "close",
                tr("Back to the instruments"),
                26.0,
                false,
            )
            .clicked()
            {
                cmds.push(Cmd::ToggleProperties);
            }
        });
    }
    cmds.extend(asked.commands);
    for action in asked.actions {
        app.apply(action);
    }
    for action in asked.board {
        app.apply_board(action);
    }
    rect
}

/// Every signal of an analysis, under the drawing and as wide as there is room for.
fn wide_panel(ui: &mut Ui, look: &Look, app: &mut App, room: Rect, cmds: &mut Vec<Cmd>) {
    let rect = wide_rect(ui, look, room);
    cover(ui, rect, "wide");
    let mut close = false;
    island(ui, look, rect, "results", |ui| {
        eng::panel_header(ui, look, tr("Simulation"), |ui| {
            close = icon_button(
                ui,
                look,
                "close",
                tr("Back to the instruments"),
                26.0,
                false,
            )
            .clicked();
        });
        panels::simulation(ui, look, &mut app.ws, &app.settings, cmds);
    });
    if close {
        app.ws.wide = false;
    }
}

/// What fills the window under the panels: the drawing, the board, or the netlist on a page of its
/// own.
#[allow(clippy::too_many_arguments)]
fn sheet_content(
    ui: &mut Ui,
    look: &Look,
    app: &mut App,
    sheet: Rect,
    body: Rect,
    place: &Place,
    ctx: &egui::Context,
    cmds: &mut Vec<Cmd>,
) {
    let gap = layout::GAP;
    let free = Rect::from_min_max(
        pos2(
            place.left.map_or(body.left(), |r| r.right() + gap),
            body.top(),
        ),
        pos2(
            place.right.map_or(body.right(), |r| r.left() - gap),
            if place.wide.is_some() {
                body.bottom() - WIDE_H - gap
            } else {
                body.bottom()
            },
        ),
    );
    let clear = Insets {
        left: free.left() - sheet.left(),
        right: sheet.right() - free.right(),
        top: free.top() - sheet.top(),
        bottom: sheet.bottom() - free.bottom(),
    };
    match app.ws.tab() {
        Tab::Schematic => schematic(ui, look, app, sheet, clear, ctx, cmds),
        Tab::Netlist => island(ui, look, free, "document", |ui| {
            if let Some(doc) = app.ws.active() {
                panels::netlist(ui, look, doc);
            }
        }),
        Tab::Board => {
            let Some(doc) = app.ws.active_mut() else {
                return;
            };
            let out = ui
                .scope_builder(UiBuilder::new().max_rect(sheet).id_salt("document"), |ui| {
                    crate::boardcanvas::show(ui, look, doc, &app.settings, clear)
                })
                .inner;
            app.hover = out.hover;
            cmds.extend(out.commands);
            if let Some(message) = out.message {
                app.toast(message);
            }
        }
    }
}

fn schematic(
    ui: &mut Ui,
    look: &Look,
    app: &mut App,
    sheet: Rect,
    clear: Insets,
    ctx: &egui::Context,
    cmds: &mut Vec<Cmd>,
) {
    let tool = app.ws.tool.clone();
    let pen = canvas::Pen {
        tool: &tool,
        ghost: app.ws.ghost,
        keys: app.overlay == Overlay::None && !ctx.egui_wants_keyboard_input(),
        clear,
        voltages: app.ws.bottom == Bottom::Simulation,
    };
    let Some(doc) = app.ws.active_mut() else {
        return;
    };
    let out = ui
        .scope_builder(UiBuilder::new().max_rect(sheet).id_salt("document"), |ui| {
            canvas::show(ui, look, doc, &app.settings, &pen)
        })
        .inner;
    app.hover = out.hover;
    cmds.extend(out.commands);
    if let Some(tool) = out.tool {
        app.ws.tool = tool;
    }
    if out.no_net {
        app.toast(tr(
            "There is no net there to measure. Put the probe on a wire or a pin.",
        ));
    }
    // With every property open there is nothing more to offer over the part.
    if app.settings.show_properties || app.ws.tool != Tool::Select {
        return;
    }
    let asked = app
        .ws
        .active()
        .map(|doc| quick::show(ui, look, doc, sheet, clear))
        .unwrap_or_default();
    cmds.extend(asked.cmds);
    for action in asked.actions {
        app.apply(action);
    }
}

fn title_bar(
    ui: &mut Ui,
    bar: Rect,
    app: &mut App,
    look: &Look,
    mode: Mode,
    ndl: bool,
    cmds: &mut Vec<Cmd>,
) {
    let ctx = ui.ctx().clone();
    let controls_left = ndl && chrome::side() == nodalia_theme::titlebar::Side::Left;
    let controls_width = if ndl && !controls_left {
        chrome::CONTROLS_WIDTH
    } else {
        0.0
    };
    let leading_width = if controls_left {
        chrome::CONTROLS_WIDTH
    } else {
        chrome::leading_inset()
    };
    let names: Vec<String> = app.ws.docs().iter().map(|d| d.circuit.name()).collect();
    let documents: Vec<Document> = names
        .iter()
        .map(|name| Document {
            name,
            modified: false,
        })
        .collect();
    let dirty: Vec<bool> = app.ws.docs().iter().map(|d| d.dirty()).collect();
    let documents: Vec<Document> = documents
        .into_iter()
        .zip(dirty)
        .map(|(d, modified)| Document { modified, ..d })
        .collect();
    let icon = App::icon(&ctx, 24.0);
    // A deck is read only here, so only what can be edited has these.
    let editable = app
        .ws
        .active()
        .is_some_and(|d| d.editable() || d.is_board());
    let quick: &[TitleAction] = if app.home || !editable {
        &[]
    } else {
        &[TitleAction::Save, TitleAction::Undo, TitleAction::Redo]
    };
    let title = TitleBar {
        app: circuito_app::NAME,
        icon,
        documents: &documents,
        active: if app.home {
            None
        } else {
            app.ws.active_index()
        },
        labels: TitleLabels {
            home: tr("Home"),
            file: tr("File"),
            save: tr("Save"),
            undo: tr("Undo"),
            redo: tr("Redo"),
            new_document: tr("New circuit"),
            close_document: tr("Close"),
            search: tr("Search commands"),
            menu: tr("Main menu"),
        },
        quick_access: quick,
        controls_width,
        leading_width,
    };
    let out = ui
        .scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            eng::title_bar_trailing(
                ui,
                look,
                &title,
                |ui, rect| {
                    if chrome::drags_window(ndl) {
                        chrome::drag_area(ui, rect.with_max_x(rect.right() - controls_width))
                    } else {
                        ui.interact(rect, ui.scope_id().with("circuito_title"), Sense::hover())
                    }
                },
                |ui| app.assistant_button(ui, look),
            )
        })
        .inner;
    if ndl {
        chrome::controls(
            ui,
            if controls_left || chrome::WINDOWS_CAPTION {
                bar
            } else {
                out.controls
            },
            &look.palette,
            mode,
        );
    }
    let anchor = |x: f32| pos2(x, bar.bottom() - 4.0);
    let at = |ui: &Ui, fallback: f32| ui.ctx().pointer_interact_pos().map_or(fallback, |p| p.x);
    match out.action {
        Some(TitleAction::Home) => app.home = true,
        Some(TitleAction::File) => {
            let x = at(ui, bar.left()) - 20.0;
            ui.data_mut(|d| d.insert_temp(file_menu_id().with("at"), anchor(x)));
            egui::Popup::toggle_id(&ctx, file_menu_id());
        }
        Some(TitleAction::Menu) => {
            let x = at(ui, bar.right());
            ui.data_mut(|d| d.insert_temp(app_menu_id().with("at"), anchor(x)));
            egui::Popup::toggle_id(&ctx, app_menu_id());
        }
        Some(TitleAction::NewDocument) => cmds.push(Cmd::New),
        Some(TitleAction::CloseDocument(i)) => {
            if let Some(id) = app.ws.docs().get(i).map(|d| d.id) {
                app.request_close(id);
            }
        }
        Some(TitleAction::Document(i)) => {
            app.ws.activate(i);
            app.home = false;
        }
        Some(TitleAction::Search) => cmds.push(Cmd::CommandSearch),
        Some(TitleAction::Save) => cmds.push(Cmd::Save),
        Some(TitleAction::Undo) => cmds.push(Cmd::Undo),
        Some(TitleAction::Redo) => cmds.push(Cmd::Redo),
        None => {}
    }
    title_menus(ui, look, cmds);
}

/// The File menu and the hamburger menu, opened from the title bar.
fn title_menus(ui: &mut Ui, look: &Look, cmds: &mut Vec<Cmd>) {
    let ctx = ui.ctx().clone();
    let at = |id: Id| {
        ctx.data(|d| d.get_temp::<egui::Pos2>(id.with("at")))
            .unwrap_or_default()
    };
    let popup = |id: Id| {
        menu::popup(
            egui::Popup::new(id, ctx.clone(), at(id), ui.layer_id())
                .kind(egui::PopupKind::Menu)
                .open_memory(None),
            look,
        )
    };
    let mac = cfg!(target_os = "macos");
    let item = |ui: &mut Ui, cmd: Cmd, cmds: &mut Vec<Cmd>| {
        let shortcut = cmd.shortcut_label(mac);
        let mut row = menu::Item::new(cmd.translated()).gutter();
        if let Some(icon) = cmd.icon() {
            row = row.icon(icon);
        }
        if let Some(s) = &shortcut {
            row = row.shortcut(s);
        }
        if menu::item(ui, look, &row).clicked() {
            cmds.push(cmd);
            ui.close();
        }
    };
    popup(file_menu_id()).show(|ui| {
        ui.set_min_width(menu::metric::MIN_WIDTH + 40.0);
        for cmd in [Cmd::New, Cmd::Open] {
            item(ui, cmd, cmds);
        }
        menu::separator(ui, look);
        for cmd in [
            Cmd::Save,
            Cmd::SaveAs,
            Cmd::ExportManufacturing,
            Cmd::Reload,
            Cmd::CloseDocument,
        ] {
            item(ui, cmd, cmds);
        }
        menu::separator(ui, look);
        item(ui, Cmd::Quit, cmds);
    });
    popup(app_menu_id()).show(|ui| {
        ui.set_min_width(menu::metric::MIN_WIDTH);
        for cmd in [
            Cmd::Preferences,
            Cmd::KeyboardShortcuts,
            Cmd::CheckForUpdates,
            Cmd::About,
        ] {
            item(ui, cmd, cmds);
        }
    });
}

fn toasts(ui: &mut Ui, app: &App, look: &Look) {
    let p = &look.palette;
    let full = ui.max_rect();
    let mut y = full.bottom() - layout::STATUS_BAR - layout::GAP - 12.0;
    for toast in app.toasts.iter().rev() {
        let galley = ui.painter().layout(
            toast.text.clone(),
            eng::body(),
            color(p.text_primary),
            380.0,
        );
        let size = galley.size() + vec2(28.0, 18.0);
        let rect = Rect::from_min_size(pos2(full.right() - size.x - 16.0, y - size.y), size);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::unique(("circuito-toast", toast.text.len())),
        ));
        painter.rect_filled(rect, eng::layout::ISLAND_RADIUS, color(p.surface_overlay));
        painter.galley(rect.min + vec2(14.0, 9.0), galley, color(p.text_primary));
        y = rect.top() - 8.0;
    }
}

#[cfg(test)]
mod island_tests {
    use super::*;
    use eframe::egui;
    use nodalia_theme::{Accent, Mode};

    #[test]
    fn a_panel_keeps_its_place_when_its_content_does_not_fit() {
        let ctx = egui::Context::default();
        let look = Look::new(eng::palette(Mode::Light, Accent::Circuito));
        let place = Rect::from_min_size(pos2(20.0, 20.0), vec2(120.0, 80.0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            island(ui, &look, place, "crowded", |ui| {
                ui.allocate_space(vec2(400.0, 300.0));
                ui.painter()
                    .rect_filled(ui.min_rect(), 0.0, egui::Color32::RED);
            });
        });
        out.textures_delta.clear();
        let fill = eng::island(&look).fill;
        let panel = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.fill == fill => Some(r.rect),
            _ => None,
        });
        assert_eq!(panel, Some(place), "the panel grew with its content");
        let content = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.fill == egui::Color32::RED => Some(s.clip_rect),
            _ => None,
        });
        assert!(
            content.is_some_and(|clip| place.contains_rect(clip)),
            "the content is drawn over the gap: {content:?}"
        );
    }
}
