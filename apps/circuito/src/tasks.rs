// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ribbon as data: the tasks a kind of document has, in the order they are done, and the
//! commands each task keeps at hand. The window draws it; nothing here draws.

use crate::commands::Cmd;
use crate::document::Kind;
use crate::i18n::tr;

/// What the person is doing with the document: one ribbon tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Task {
    /// Draw the schematic, or lay out the board.
    #[default]
    Draw,
    Simulate,
    Check,
    /// Read the netlist.
    Netlist,
}

/// A named group of ribbon tools.
pub struct Group {
    label: &'static str,
    pub tools: &'static [Cmd],
}

impl Group {
    pub fn label(&self) -> &'static str {
        tr(self.label)
    }
}

const fn group(label: &'static str, tools: &'static [Cmd]) -> Group {
    Group { label, tools }
}

const SCHEMATIC: &[Group] = &[
    group(
        "Edit",
        &[Cmd::Copy, Cmd::Paste, Cmd::Duplicate, Cmd::Delete],
    ),
    group(
        "Draw",
        &[
            Cmd::ToolSelect,
            Cmd::ToolWire,
            Cmd::ToolLabel,
            Cmd::ToolPower,
            Cmd::ToolNoConnect,
        ],
    ),
    group("Arrange", &[Cmd::RotateRight, Cmd::MirrorHorizontal]),
    group("Simulation", &[Cmd::Run]),
];

const BOARD: &[Group] = &[
    group("Edit", &[Cmd::Delete, Cmd::RotateRight]),
    group("Board", &[Cmd::ToolSelect, Cmd::ToolPlace]),
    group(
        "Tracks",
        &[
            Cmd::ToolRoute,
            Cmd::RouteVia,
            Cmd::RouteFlip,
            Cmd::RouteWalk,
            Cmd::RouteWalkAngle,
            Cmd::RouteShove,
        ],
    ),
];

const RUN: Group = group("Simulation", &[Cmd::Run, Cmd::RunAll, Cmd::Stop]);

const SIMULATE: &[Group] = &[
    RUN,
    group(
        "Add an analysis",
        &[Cmd::AddOp, Cmd::AddDc, Cmd::AddAc, Cmd::AddTran],
    ),
];

const SIMULATE_DECK: &[Group] = &[RUN];

const FINDINGS: Group = group("Findings", &[Cmd::PreviousProblem, Cmd::NextProblem]);

const CHECK: &[Group] = &[FINDINGS];

const CHECK_BOARD: &[Group] = &[
    FINDINGS,
    group("Rules", &[Cmd::DesignRules]),
    group("Manufacturing", &[Cmd::ExportManufacturing]),
];

const NETLIST: &[Group] = &[
    group("Circuit", &[Cmd::Open, Cmd::Reload, Cmd::SaveAs]),
    RUN,
];

impl Task {
    /// The tasks of a kind of document, in the order of the work.
    pub fn of(kind: Kind) -> &'static [Task] {
        match kind {
            Kind::Schematic => &[Task::Draw, Task::Simulate, Task::Check, Task::Netlist],
            Kind::Board => &[Task::Draw, Task::Check],
            Kind::Spice => &[Task::Netlist, Task::Simulate],
        }
    }

    /// This task when `kind` has it, else the first one it has.
    pub fn within(self, kind: Kind) -> Task {
        let tasks = Task::of(kind);
        if tasks.contains(&self) {
            self
        } else {
            tasks.first().copied().unwrap_or_default()
        }
    }

    pub fn label(self, kind: Kind) -> &'static str {
        match (self, kind) {
            (Task::Draw, Kind::Board) => tr("Board"),
            (Task::Draw, _) => tr("Schematic"),
            (Task::Simulate, _) => tr("Simulation"),
            (Task::Check, _) => tr("Rules check"),
            (Task::Netlist, _) => tr("Netlist"),
        }
    }

    /// The command that opens the task (its tab runs it, and so does its shortcut).
    pub fn command(self) -> Cmd {
        match self {
            Task::Draw => Cmd::ShowSchematic,
            Task::Simulate => Cmd::ShowSimulation,
            Task::Check => Cmd::ShowProblems,
            Task::Netlist => Cmd::ShowNetlist,
        }
    }

    /// The task a command opens, if it opens one.
    pub fn opened_by(cmd: Cmd) -> Option<Task> {
        [Task::Draw, Task::Simulate, Task::Check, Task::Netlist]
            .into_iter()
            .find(|t| t.command() == cmd)
    }

    /// The groups of tools the ribbon shows.
    pub fn groups(self, kind: Kind) -> &'static [Group] {
        match (self, kind) {
            (Task::Draw, Kind::Board) => BOARD,
            (Task::Draw, _) => SCHEMATIC,
            (Task::Simulate, Kind::Spice) => SIMULATE_DECK,
            (Task::Simulate, _) => SIMULATE,
            (Task::Check, Kind::Board) => CHECK_BOARD,
            (Task::Check, _) => CHECK,
            (Task::Netlist, _) => NETLIST,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 3] = [Kind::Schematic, Kind::Board, Kind::Spice];

    #[test]
    fn every_tab_opens_its_own_task() {
        for kind in KINDS {
            for t in Task::of(kind) {
                assert_eq!(Task::opened_by(t.command()), Some(*t));
                assert_eq!(t.within(kind), *t);
            }
        }
        assert_eq!(Task::opened_by(Cmd::Run), None);
    }

    #[test]
    fn a_task_the_document_does_not_have_falls_back_to_its_first() {
        assert_eq!(Task::Simulate.within(Kind::Board), Task::Draw);
        assert_eq!(Task::Draw.within(Kind::Spice), Task::Netlist);
    }

    #[test]
    fn every_tool_has_an_icon_and_no_task_repeats_one() {
        for kind in KINDS {
            for t in Task::of(kind) {
                let mut seen = Vec::new();
                for g in t.groups(kind) {
                    assert!(!g.tools.is_empty() && !g.label().is_empty());
                    for c in g.tools {
                        assert!(c.icon().is_some(), "{c:?}");
                        assert!(!seen.contains(c), "{c:?} twice in {t:?}");
                        seen.push(*c);
                    }
                }
            }
        }
    }

    /// At 1440 points wide every tool is on the row: a tool is at least 60 points and a group
    /// ends with 11.
    #[test]
    fn no_ribbon_is_wider_than_a_laptop_window() {
        for kind in KINDS {
            for t in Task::of(kind) {
                let width: usize = t.groups(kind).iter().map(|g| g.tools.len() * 74 + 11).sum();
                assert!(width < 1240, "{t:?} of {kind:?}: {width}");
            }
        }
    }
}
