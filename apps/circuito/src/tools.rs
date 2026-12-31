// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the bar over the sheet holds in each workspace: what people do most there, the tools of
//! the drawing, what can be measured, and how the circuit is doing.

use circuito_app::commands::Cmd;
use circuito_app::document::Kind;
use circuito_app::editing::Tool as Pen;
use circuito_app::i18n::{tr, trf};
use circuito_app::pcbview::BoardTool;
use circuito_app::workspace::{analysis_kind, describe, short_names, span_text, Open, Tab};
use nodalia_theme::engineering::Look;

use crate::app::App;
use crate::frame::{self, Bar, Item, Mood, Picker, State, Tool};

/// The workspace the window shows, as the mode island counts them.
pub fn workspace(app: &App) -> usize {
    match app.ws.tab() {
        Tab::Schematic => 0,
        Tab::Board => 1,
        Tab::Netlist => 2,
    }
}

/// The mode island and the bar of the open workspace.
pub fn show(ui: &mut egui::Ui, look: &Look, app: &App, rect: egui::Rect, asked: &mut frame::Asked) {
    let Some(doc) = app.ws.active() else {
        return;
    };
    let current = workspace(app);
    let tool = |cmd: Cmd| {
        let (enabled, on) = state(app, cmd);
        Item::Tool(Tool::named(cmd, short_label(cmd)).on(on).enabled(enabled))
    };
    let bare = |cmd: Cmd| {
        let (enabled, on) = state(app, cmd);
        Item::Tool(Tool::new(cmd).on(on).enabled(enabled))
    };
    let items = match current {
        0 if doc.editable() => vec![
            bare(Cmd::ToolSelect),
            tool(Cmd::ToolWire),
            tool(Cmd::ToolLabel),
            tool(Cmd::ToolProbe),
            bare(Cmd::ToolPower),
            bare(Cmd::ToolNoConnect),
            Item::Rule,
            tool(Cmd::SolveOp),
            tool(Cmd::SolveAc),
            tool(Cmd::SolveDc),
        ],
        1 => vec![
            bare(Cmd::ToolSelect),
            tool(Cmd::ToolPlace),
            tool(Cmd::ToolRoute),
            tool(Cmd::RouteVia),
            bare(Cmd::RouteFlip),
            Item::Rule,
            tool(Cmd::RouteWalk),
            bare(Cmd::RouteWalkAngle),
            bare(Cmd::RouteShove),
            Item::Rule,
            bare(Cmd::RotateRight),
            bare(Cmd::Delete),
            tool(Cmd::DesignRules),
        ],
        _ => vec![tool(Cmd::Open), tool(Cmd::Reload), tool(Cmd::SaveAs)],
    };
    let board = doc.circuit.kind == Kind::Board;
    let primary = if board {
        (Cmd::ExportManufacturing, tr("Export"), true)
    } else if app.ws.busy() {
        (Cmd::Stop, tr("Stop"), true)
    } else {
        (Cmd::Run, tr("Simulate"), state(app, Cmd::Run).0)
    };
    let bar = Bar {
        items: &items,
        state: health(doc),
        primary: Some(primary),
        picker: if board { None } else { picker(app, doc) },
    };
    frame::top(ui, look, rect, current, &bar, asked);
}

/// Which analysis runs, and the others the circuit asks for.
fn picker(app: &App, doc: &Open) -> Option<Picker> {
    let analyses = doc.circuit.analyses();
    let names = short_names(analyses);
    let entries: Vec<_> = analyses
        .iter()
        .zip(&names)
        .map(|(a, name)| (analysis_kind(a).0, name.clone(), describe(a)))
        .collect();
    let mut more = Vec::new();
    if entries.len() > 1 {
        more.push(Cmd::RunAll);
    }
    if doc.editable() {
        more.extend([Cmd::AddTran, Cmd::AddAc, Cmd::AddOp, Cmd::AddDc]);
    }
    if entries.is_empty() && more.is_empty() {
        return None;
    }
    let chosen = analyses.get(doc.analysis);
    Some(Picker {
        name: names
            .get(doc.analysis)
            .cloned()
            .unwrap_or_else(|| tr("No analysis").to_owned()),
        detail: chosen.map(span_text).unwrap_or_default(),
        entries,
        chosen: doc.analysis,
        more: more
            .into_iter()
            .map(|cmd| Tool::new(cmd).enabled(state(app, cmd).0))
            .collect(),
    })
}

/// How the rules check went, when there was one.
fn health(doc: &Open) -> Option<State> {
    if doc.circuit.report.is_none() && doc.circuit.drc.is_none() {
        return None;
    }
    let (errors, warnings, _) = doc.counts();
    let counted = |n: usize, one: &'static str, many: &'static str| {
        if n == 1 {
            tr(one).to_owned()
        } else {
            trf(many, &[&n.to_string()])
        }
    };
    let (mood, text) = if errors > 0 {
        (Mood::Bad, counted(errors, "1 error", "{} errors"))
    } else if warnings > 0 {
        (Mood::Warning, counted(warnings, "1 warning", "{} warnings"))
    } else {
        (Mood::Good, tr("No errors").to_owned())
    };
    Some(State {
        mood,
        icon: "circuit-rules",
        text,
        cmd: Cmd::ShowProblems,
    })
}

/// Whether `cmd` can run now, and whether it is the one in hand.
pub fn state(app: &App, cmd: Cmd) -> (bool, bool) {
    let Some(doc) = app.ws.active() else {
        return (false, false);
    };
    let board = doc.is_board();
    let drawing = doc.editable() && app.ws.tab() == Tab::Schematic;
    let picked = !doc.items.is_empty();
    let holding = matches!(app.ws.tool, Pen::Part(_) | Pen::Power(_));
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
        Cmd::ToolSelect => (drawing, *tool == Pen::Select),
        Cmd::ToolWire => (drawing, *tool == Pen::Wire),
        Cmd::ToolLabel => (drawing, *tool == Pen::Label),
        Cmd::ToolPower => (drawing, matches!(tool, Pen::Power(_))),
        Cmd::ToolNoConnect => (drawing, *tool == Pen::NoConnect),
        Cmd::ToolProbe => (drawing, *tool == Pen::Probe),
        Cmd::SolveOp | Cmd::SolveAc | Cmd::SolveDc => (
            doc.circuit.blocked.is_none() && doc.editable() && !app.ws.busy(),
            false,
        ),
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

/// A command's label in one or two words, as it goes beside its icon.
fn short_label(cmd: Cmd) -> &'static str {
    match cmd {
        Cmd::Duplicate => tr("Duplicate"),
        Cmd::Delete => tr("Delete"),
        Cmd::ToolSelect => tr("Select"),
        Cmd::ToolWire => tr("Wire"),
        Cmd::ToolLabel => tr("Label"),
        Cmd::ToolPower => tr("Ground"),
        Cmd::ToolProbe => tr("Probe"),
        Cmd::SolveOp => tr("Operating point"),
        Cmd::SolveAc => tr("Frequency"),
        Cmd::SolveDc => tr("Sweep"),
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
