// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ribbon: a tab for each task of the open document, the tools of the open one, and at the
//! right of the tabs the switches of the panels.

use circuito_app::commands::Cmd;
use circuito_app::document::Kind;
use circuito_app::editing::Tool;
use circuito_app::i18n::tr;
use circuito_app::pcbview::BoardTool;
use circuito_app::tasks::Task;
use circuito_app::workspace::Tab;
use egui::{pos2, vec2, Rect, Sense, Ui};
use nodalia_theme::engineering::{self as eng, Look};
use nodalia_theme::for_egui::color;

use crate::app::App;
use crate::widgets::panel_switch;

pub fn show(ui: &mut Ui, look: &Look, app: &App, cmds: &mut Vec<Cmd>) {
    let Some(doc) = app.ws.active() else {
        return;
    };
    let kind = doc.circuit.kind;
    let task = app.ws.task.within(kind);
    let tasks = Task::of(kind);
    let names: Vec<&str> = tasks.iter().map(|t| t.label(kind)).collect();
    let open = tasks.iter().position(|t| *t == task);
    let picked = eng::ribbon_tabs(ui, look, &names, open, |ui| panels(ui, look, app, cmds));
    if let Some(t) = picked.and_then(|i| tasks.get(i)) {
        cmds.push(t.command());
    }
    tools(ui, look, app, task, kind, cmds);
}

/// The switches of the panels, from the right.
fn panels(ui: &mut Ui, look: &Look, app: &App, cmds: &mut Vec<Cmd>) {
    ui.spacing_mut().item_spacing.x = 2.0;
    let s = &app.settings;
    let code = app.ws.active().is_some_and(|d| d.script_available());
    for (cmd, icon, on, shown) in [
        (
            Cmd::ToggleProperties,
            "panel-right",
            s.show_properties,
            true,
        ),
        (Cmd::ToggleBottomPanel, "panel-bottom", s.show_results, true),
        (Cmd::ToggleNavigator, "sidebar", s.show_navigator, true),
        (Cmd::ToggleScript, "code", s.show_script, code),
    ] {
        if shown && panel_switch(ui, look, icon, &hint(cmd), on).clicked() {
            cmds.push(cmd);
        }
    }
}

/// A command's name and its shortcut.
fn hint(cmd: Cmd) -> String {
    match cmd.shortcut_label(cfg!(target_os = "macos")) {
        Some(k) => format!("{}  {k}", cmd.translated()),
        None => cmd.translated().to_owned(),
    }
}

/// Whether `cmd` can run now, and whether it is the one in hand.
fn state(app: &App, cmd: Cmd) -> (bool, bool) {
    let Some(doc) = app.ws.active() else {
        return (false, false);
    };
    let board = doc.is_board();
    let drawing = doc.editable() && app.ws.tab() == Tab::Schematic;
    let picked = !doc.items.is_empty();
    let holding = matches!(app.ws.tool, Tool::Part(_) | Tool::Power(_));
    let pcb = &doc.pcb;
    let tool = &app.ws.tool;
    match cmd {
        Cmd::ToolSelect if board => (true, pcb.tool == BoardTool::Select),
        Cmd::ToolPlace => (board, pcb.tool == BoardTool::Place),
        Cmd::ToolRoute => (board, pcb.tool == BoardTool::Route),
        Cmd::RouteVia | Cmd::RouteFlip => (pcb.route.is_some(), false),
        Cmd::RouteWalk => (board, pcb.walk),
        Cmd::RouteWalkAngle => (pcb.walk, pcb.walk_any),
        Cmd::RouteShove => (pcb.walk, pcb.shove),
        Cmd::Delete | Cmd::RotateRight if board => {
            (pcb.footprint.is_some() || pcb.picked.is_some(), false)
        }
        Cmd::ToolSelect => (drawing, *tool == Tool::Select),
        Cmd::ToolWire => (drawing, *tool == Tool::Wire),
        Cmd::ToolLabel => (drawing, *tool == Tool::Label),
        Cmd::ToolPower => (drawing, matches!(tool, Tool::Power(_))),
        Cmd::ToolNoConnect => (drawing, *tool == Tool::NoConnect),
        Cmd::Copy | Cmd::Duplicate | Cmd::Delete => (drawing && picked, false),
        Cmd::RotateRight | Cmd::MirrorHorizontal => (drawing && (picked || holding), false),
        Cmd::Paste => (drawing && app.can_paste(), false),
        Cmd::Run | Cmd::RunAll => (
            doc.circuit.blocked.is_none() && !doc.runs.is_empty() && !app.ws.busy(),
            false,
        ),
        Cmd::Stop => (app.ws.busy(), false),
        Cmd::AddOp | Cmd::AddDc | Cmd::AddAc | Cmd::AddTran => (doc.editable(), false),
        Cmd::PreviousProblem | Cmd::NextProblem => {
            let (errors, warnings, notes) = doc.counts();
            (errors + warnings + notes > 0, false)
        }
        Cmd::SaveAs => (doc.editable() || board, false),
        Cmd::Reload => (doc.circuit.path.is_some(), false),
        _ => (true, false),
    }
}

fn tools(ui: &mut Ui, look: &Look, app: &App, task: Task, kind: Kind, cmds: &mut Vec<Cmd>) {
    let offset_id = ui.scope_id().with(("ribbon-offset", task as u8));
    let offset: f32 = ui.ctx().data(|d| d.get_temp(offset_id)).unwrap_or(0.0);
    let scrolled = egui::ScrollArea::horizontal()
        .id_salt("ribbon-scroll")
        .horizontal_scroll_offset(offset)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for group in task.groups(kind) {
                    eng::ribbon_group(ui, look, group.label(), |ui| {
                        for &cmd in group.tools {
                            let (enabled, active) = state(app, cmd);
                            let icon = cmd.icon().unwrap_or("more-horizontal");
                            let response = ui
                                .add_enabled_ui(enabled, |ui| {
                                    eng::ribbon_tool(ui, look, icon, short_label(cmd), active)
                                })
                                .inner;
                            if response.on_hover_text(hint(cmd)).clicked() && enabled {
                                cmds.push(cmd);
                            }
                        }
                    });
                }
            });
        });
    arrows(ui, look, offset_id, &scrolled);
}

/// When the ribbon is wider than the window, an arrow at each end that has more to show, so a
/// tool is never cut off with no way to know there is another one behind it.
fn arrows(
    ui: &mut Ui,
    look: &Look,
    offset_id: egui::Id,
    scrolled: &egui::scroll_area::ScrollAreaOutput<()>,
) {
    let view = scrolled.inner_rect;
    let max = (scrolled.content_size.x - view.width()).max(0.0);
    let at = scrolled.state.clamped_offset().x.clamp(0.0, max);
    ui.ctx().data_mut(|d| d.insert_temp(offset_id, at));
    if max < 1.0 {
        return;
    }
    for (side, enabled) in [(-1.0_f32, at > 1.0), (1.0, at < max - 1.0)] {
        if !enabled {
            continue;
        }
        let w = 22.0;
        let rect = if side < 0.0 {
            Rect::from_min_size(view.left_top(), vec2(w, view.height()))
        } else {
            Rect::from_min_size(pos2(view.right() - w, view.top()), vec2(w, view.height()))
        };
        let response = ui
            .interact(rect, offset_id.with(side as i32), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if response.hovered() {
            color(look.palette.control_bg_hover)
        } else {
            color(look.palette.surface_panel)
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 8.0, fill);
        let c = rect.center();
        let (dx, dy) = (3.0 * -side, 5.5);
        painter.line_segment(
            [pos2(c.x + dx, c.y - dy), pos2(c.x - dx, c.y)],
            egui::Stroke::new(1.8, color(look.palette.text_primary)),
        );
        painter.line_segment(
            [pos2(c.x - dx, c.y), pos2(c.x + dx, c.y + dy)],
            egui::Stroke::new(1.8, color(look.palette.text_primary)),
        );
        if response.clicked() {
            let next = (at + side * 260.0).clamp(0.0, max);
            ui.ctx().data_mut(|d| d.insert_temp(offset_id, next));
            ui.ctx().request_repaint();
        }
    }
}

/// A command's label as it fits under a ribbon icon.
fn short_label(cmd: Cmd) -> &'static str {
    match cmd {
        Cmd::Duplicate => tr("Duplicate"),
        Cmd::Delete => tr("Delete"),
        Cmd::ToolSelect => tr("Select"),
        Cmd::ToolWire => tr("Wire"),
        Cmd::ToolLabel => tr("Label"),
        Cmd::ToolPower => tr("Ground"),
        Cmd::ToolNoConnect => tr("No-connect"),
        Cmd::ToolRoute => tr("Route"),
        Cmd::ToolPlace => tr("Place"),
        Cmd::RouteVia => tr("Via"),
        Cmd::RouteFlip => tr("Elbow"),
        Cmd::RouteWalk => tr("Walkaround"),
        Cmd::RouteWalkAngle => tr("Any angle"),
        Cmd::RouteShove => tr("Shove"),
        Cmd::RotateRight => tr("Rotate"),
        Cmd::MirrorHorizontal => tr("Mirror"),
        Cmd::Open => tr("Open"),
        Cmd::ExportManufacturing => tr("Export"),
        Cmd::Reload => tr("Reload"),
        Cmd::Run => tr("Run"),
        Cmd::RunAll => tr("Run all"),
        Cmd::Stop => tr("Stop"),
        Cmd::PreviousProblem => tr("Previous"),
        Cmd::NextProblem => tr("Next"),
        Cmd::DesignRules => tr("Limits"),
        Cmd::AddOp => tr("DC point"),
        Cmd::AddDc => tr("DC sweep"),
        Cmd::AddAc => tr("AC sweep"),
        Cmd::AddTran => tr("Transient"),
        other => other.translated(),
    }
}
