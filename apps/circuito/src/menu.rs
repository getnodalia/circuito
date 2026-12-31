// SPDX-License-Identifier: MIT OR Apache-2.0
//! The menus Circuito shows in the desktop's top bar (the Linux global menu), as (label, id)
//! pairs built from the command table. `-` is a separator. Every id is a command id.

use circuito_app::commands::Cmd;
use circuito_app::i18n::tr;

pub type Entry = (&'static str, &'static str);

const SEP: Entry = ("-", "");

fn items(cmds: &[Option<Cmd>]) -> Vec<Entry> {
    cmds.iter()
        .map(|c| match c {
            Some(c) => (c.translated(), c.id()),
            None => SEP,
        })
        .collect()
}

pub fn tree() -> Vec<(&'static str, Vec<Entry>)> {
    use Cmd::*;
    let some = Some;
    vec![
        (
            circuito_app::NAME,
            items(&[
                some(About),
                None,
                some(Preferences),
                some(KeyboardShortcuts),
                some(CheckForUpdates),
                None,
                some(Quit),
            ]),
        ),
        (
            tr("File"),
            items(&[
                some(New),
                some(Open),
                None,
                some(Save),
                some(SaveAs),
                some(ExportManufacturing),
                some(Reload),
                None,
                some(CloseDocument),
            ]),
        ),
        (
            tr("Edit"),
            items(&[
                some(Undo),
                some(Redo),
                None,
                some(Cut),
                some(Copy),
                some(Paste),
                some(Duplicate),
                some(Delete),
                None,
                some(SelectAll),
                None,
                some(RotateRight),
                some(RotateLeft),
                some(MirrorHorizontal),
                some(MirrorVertical),
                None,
                some(DesignRules),
            ]),
        ),
        (
            tr("Draw"),
            items(&[
                some(ToolSelect),
                some(ToolWire),
                some(ToolLabel),
                some(ToolPower),
                some(ToolNoConnect),
                some(ToolProbe),
                None,
                some(ToolPlace),
                some(ToolRoute),
                some(RouteVia),
                some(RouteFlip),
                some(RouteWalk),
                some(RouteWalkAngle),
                some(RouteShove),
            ]),
        ),
        (
            tr("View"),
            items(&[
                some(FitView),
                some(ZoomIn),
                some(ZoomOut),
                some(ToggleGrid),
                None,
                some(ShowSchematic),
                some(ShowBoard),
                some(ShowNetlist),
                some(ToggleScript),
                None,
                some(ToggleNavigator),
                some(ToggleProperties),
                some(ToggleBottomPanel),
                some(ShowProblems),
                some(ShowSimulation),
                None,
                some(ToggleAssistant),
            ]),
        ),
        (
            tr("Simulation"),
            items(&[
                some(Run),
                some(RunAll),
                some(Stop),
                None,
                some(SolveOp),
                some(SolveAc),
                some(SolveDc),
                None,
                some(AddOp),
                some(AddDc),
                some(AddAc),
                some(AddTran),
            ]),
        ),
        (
            tr("Go"),
            items(&[
                some(Home),
                None,
                some(NextProblem),
                some(PreviousProblem),
                None,
                some(NextDocument),
                some(PreviousDocument),
                None,
                some(CommandSearch),
            ]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_id_is_a_command_and_every_command_is_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for (_, entries) in tree() {
            for (label, id) in entries {
                if label != "-" {
                    assert!(Cmd::from_id(id).is_some(), "{id}");
                    assert!(seen.insert(id), "{id} appears twice");
                }
            }
        }
        for cmd in Cmd::ALL {
            assert!(seen.contains(cmd.id()), "{} is in no menu", cmd.id());
        }
    }
}
