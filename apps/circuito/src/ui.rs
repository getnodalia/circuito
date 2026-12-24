// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window: title bar, ribbon, navigator, drawing, properties, results panel and status bar.
//! Everything here only draws and collects what the person did; the app carries it out after the
//! frame, so no widget holds a borrow of the state it changes.

use circuito_app::commands::Cmd;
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
use crate::{canvas, chrome, codepane, home, inspector, overlays, palette, panels, ribbon};

const RIBBON_H: f32 = 84.0 + layout::RIBBON_TABS + 4.0;
const MIN_CENTER: f32 = 440.0;
/// The results panel: how high it starts, the least it can be and how much of the column it leaves
/// to the drawing.
const RESULTS_H: f32 = 250.0;
/// The same with plots in it: a gain and a phase, one over the other.
const PLOTS_H: f32 = 340.0;
const RESULTS_MIN: f32 = 160.0;
const DRAWING_MIN: f32 = 180.0;
/// The code pane beside the drawing.
const CODE_WIDTH: std::ops::RangeInclusive<f32> = 260.0..=380.0;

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

    let ribbon = Rect::from_min_max(
        pos2(full.left() + gap, title.bottom()),
        pos2(full.right() - gap, title.bottom() + RIBBON_H),
    );
    island(ui, &look, ribbon, "ribbon", |ui| {
        ribbon::show(ui, &look, app, &mut cmds);
    });

    let status = Rect::from_min_max(
        pos2(full.left() + gap, full.bottom() - layout::STATUS_BAR),
        pos2(full.right() - gap, full.bottom()),
    );
    let body = Rect::from_min_max(
        pos2(full.left() + gap, ribbon.bottom() + gap),
        pos2(full.right() - gap, status.top()),
    );

    let has_doc = !app.home && app.ws.active().is_some();
    // Side panels give way before the drawing does.
    let mut left = app.settings.show_navigator && has_doc;
    let mut right = app.settings.show_properties && has_doc;
    let room = |l: bool, r: bool| {
        body.width()
            - if l { layout::BROWSER_WIDTH + gap } else { 0.0 }
            - if r {
                layout::PROPERTIES_WIDTH + gap
            } else {
                0.0
            }
    };
    if room(left, right) < MIN_CENTER {
        right = false;
    }
    if room(left, right) < MIN_CENTER {
        left = false;
    }
    let mut x0 = body.left();
    let mut x1 = body.right();
    if left {
        let r = Rect::from_min_max(
            body.min,
            pos2(body.left() + layout::BROWSER_WIDTH, body.bottom()),
        );
        island(ui, &look, r, "navigator", |ui| left_panel(ui, &look, app));
        x0 = r.right() + gap;
    }
    if right {
        let r = Rect::from_min_max(
            pos2(body.right() - layout::PROPERTIES_WIDTH, body.top()),
            body.max,
        );
        let mut asked = inspector::Asked::default();
        island(ui, &look, r, "properties", |ui| {
            asked = inspector::show(ui, &look, app.ws.active());
        });
        cmds.extend(asked.commands);
        for action in asked.actions {
            app.apply(action);
        }
        for action in asked.board {
            app.apply_board(action);
        }
        x1 = r.left() - gap;
    }
    let column = Rect::from_min_max(pos2(x0, body.top()), pos2(x1, body.bottom()));
    let show_results = app.settings.show_results && has_doc;
    let plots = app.ws.bottom == Bottom::Simulation
        && app
            .ws
            .active()
            .and_then(|d| d.result())
            .is_some_and(|r| r.table.axis.len() > 1);
    let start = if plots { PLOTS_H } else { RESULTS_H };
    let centre = if show_results {
        let (above, below) = split_results(ui, &look, column, start);
        island(ui, &look, below, "results", |ui| {
            results(ui, &look, app, &mut cmds)
        });
        above
    } else {
        column
    };
    centre_content(ui, &look, app, centre, &ctx, &mut cmds);

    ui.scope_builder(UiBuilder::new().max_rect(status), |ui| {
        let busy = app.ws.busy();
        let lost = app.ws.runner_lost();
        panels::status(
            ui,
            &look,
            app.ws.active(),
            &app.settings,
            panels::StatusInfo {
                busy,
                lost,
                hover: app.hover,
            },
            &mut cmds,
        );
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
    let icon = App::icon(ui.ctx(), 52.0);
    let has_doc = app.ws.active().is_some();
    let asked = ui
        .scope_builder(UiBuilder::new().max_rect(area).id_salt("home"), |ui| {
            app.thumbs.set_enabled(app.settings.recent_thumbnails);
            home::show(
                ui,
                look,
                icon,
                &app.settings,
                &mut app.thumbs,
                app.home_page,
                has_doc,
            )
        })
        .inner;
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
        Some(HomeAction::Preferences) => cmds.push(Cmd::Preferences),
        None => {}
    }
}

/// Share `column` between the drawing and the results below it. The gap between them is dragged to
/// give one or the other more room; a double click puts it back.
fn split_results(ui: &mut Ui, look: &Look, column: Rect, start: f32) -> (Rect, Rect) {
    let id = Id::unique("circuito-results-height");
    let gap = layout::GAP;
    let most = (column.height() - DRAWING_MIN - gap).max(RESULTS_MIN);
    let wanted: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(start);
    let height = wanted.clamp(RESULTS_MIN, most);
    let top = column.bottom() - height;
    let bar = Rect::from_min_max(pos2(column.left(), top - gap), pos2(column.right(), top));
    let response = ui
        .interact(bar, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    if response.double_clicked() {
        ui.data_mut(|d| d.remove::<f32>(id));
    } else if response.dragged() {
        let next = (height - response.drag_delta().y).clamp(RESULTS_MIN, most);
        ui.data_mut(|d| d.insert_temp(id, next));
    }
    if response.hovered() || response.dragged() {
        let grip = Rect::from_center_size(bar.center(), vec2(44.0, 4.0));
        ui.painter()
            .rect_filled(grip, 2.0, color(look.palette.accent_default));
    }
    (
        Rect::from_min_max(column.min, pos2(column.right(), bar.top())),
        Rect::from_min_max(pos2(column.left(), top), column.max),
    )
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

/// The left panel: the parts to draw with, or the sheets and analyses of the circuit.
fn left_panel(ui: &mut Ui, look: &Look, app: &mut App) {
    if let Some(doc) = app.ws.active_mut().filter(|d| d.circuit.board.is_some()) {
        let said = crate::boardpanels::side(ui, look, doc);
        if let Some(text) = said {
            app.toast(text);
        }
        return;
    }
    let drawable = app.ws.active().is_some_and(|d| d.editable());
    let side = if drawable {
        app.ws.side
    } else {
        Side::Navigator
    };
    if drawable {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if eng::ribbon_tab(ui, look, tr("Parts"), side == Side::Parts).clicked() {
                app.ws.side = Side::Parts;
            }
            if eng::ribbon_tab(ui, look, tr("Navigator"), side == Side::Navigator).clicked() {
                app.ws.side = Side::Navigator;
            }
        });
        ui.add_space(4.0);
    }
    let zigzag = app.settings.resistor == ResistorSymbol::Zigzag;
    match side {
        Side::Parts => {
            palette::show(ui, look, &mut app.ws, &mut app.part_filter, zigzag);
        }
        Side::Navigator => panels::navigator(ui, look, &mut app.ws, zigzag),
    }
}

/// The middle of the window: the drawing on the whole of `rect` with the code beside it, the board,
/// or the netlist.
fn centre_content(
    ui: &mut Ui,
    look: &Look,
    app: &mut App,
    rect: Rect,
    ctx: &egui::Context,
    cmds: &mut Vec<Cmd>,
) {
    match app.ws.tab() {
        Tab::Schematic => schematic_content(ui, look, app, rect, ctx, cmds),
        Tab::Netlist => island(ui, look, rect, "document", |ui| {
            if let Some(doc) = app.ws.active() {
                panels::netlist(ui, look, doc);
            }
        }),
        Tab::Board => {
            let Some(doc) = app.ws.active_mut() else {
                return;
            };
            let out = ui
                .scope_builder(UiBuilder::new().max_rect(rect).id_salt("document"), |ui| {
                    crate::boardcanvas::show(ui, look, doc, &app.settings)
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

fn schematic_content(
    ui: &mut Ui,
    look: &Look,
    app: &mut App,
    rect: Rect,
    ctx: &egui::Context,
    cmds: &mut Vec<Cmd>,
) {
    let tool = app.ws.tool.clone();
    let pen = canvas::Pen {
        tool: &tool,
        ghost: app.ws.ghost,
        keys: app.overlay == Overlay::None && !ctx.egui_wants_keyboard_input(),
        voltages: app.settings.show_results && app.ws.bottom == Bottom::Simulation,
    };
    let Some(doc) = app.ws.active_mut() else {
        return;
    };
    let show_code = app.settings.show_script && doc.script_available() && rect.width() > 640.0;
    let mut sheet = rect;
    if show_code {
        let width = (rect.width() * 0.32).clamp(*CODE_WIDTH.start(), *CODE_WIDTH.end());
        let code = rect.with_min_x(rect.right() - width);
        sheet.set_right(code.left() - layout::GAP);
        let now = ctx.input(|i| i.time);
        island(ui, look, code, "code", |ui| {
            codepane::show(ui, look, doc, now)
        });
    }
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
}

fn results(ui: &mut Ui, look: &Look, app: &mut App, cmds: &mut Vec<Cmd>) {
    let board = app.ws.active().is_some_and(|d| d.circuit.board.is_some());
    let (errors, warnings, _) = app.ws.active().map_or((0, 0, 0), |d| d.counts());
    let findings = errors + warnings;
    let deck = app.ws.tab() == Tab::Netlist
        && app
            .ws
            .active()
            .is_some_and(|d| d.circuit.schematic.is_none());
    let bottom = if deck {
        Bottom::Simulation
    } else {
        app.ws.bottom
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let title = if board {
            tr("Design rules check")
        } else {
            tr("Rules check")
        };
        let rules = if findings > 0 {
            format!("{title} ({findings})")
        } else {
            title.to_owned()
        };
        // A SPICE deck has no drawing for the rules check to read.
        if !deck && eng::ribbon_tab(ui, look, &rules, board || bottom == Bottom::Rules).clicked() {
            cmds.push(Cmd::ShowProblems);
        }
        if !board
            && eng::ribbon_tab(ui, look, tr("Simulation"), bottom == Bottom::Simulation).clicked()
        {
            cmds.push(Cmd::ShowSimulation);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, look, "close", tr("Hide the results panel"), 26.0, false).clicked() {
                cmds.push(Cmd::ToggleBottomPanel);
            }
        });
    });
    ui.add_space(4.0);
    match bottom {
        _ if board => crate::boardpanels::rules(ui, look, &mut app.ws, cmds),
        Bottom::Rules => panels::rules(ui, look, &mut app.ws, cmds),
        Bottom::Simulation => panels::simulation(ui, look, &mut app.ws, &app.settings, cmds),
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
    let mut y = full.bottom() - layout::STATUS_BAR - 12.0;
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
