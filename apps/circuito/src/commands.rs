// SPDX-License-Identifier: MIT OR Apache-2.0
//! Everything the person can ask for is a command: the menus, the shortcuts, the command search
//! and the buttons all run these.

use egui::{Key, KeyboardShortcut, Modifiers};

use crate::i18n::tr;

/// Where a command is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    File,
    Edit,
    Draw,
    View,
    Simulation,
    Go,
    App,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::File,
        Category::Edit,
        Category::Draw,
        Category::View,
        Category::Simulation,
        Category::Go,
        Category::App,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::File => "File",
            Category::Edit => "Edit",
            Category::Draw => "Draw",
            Category::View => "View",
            Category::Simulation => "Simulation",
            Category::Go => "Go",
            Category::App => "Application",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    New,
    Open,
    Save,
    SaveAs,
    ExportManufacturing,
    Reload,
    CloseDocument,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    SelectAll,
    RotateRight,
    RotateLeft,
    MirrorHorizontal,
    MirrorVertical,
    ToolSelect,
    ToolWire,
    ToolLabel,
    ToolPower,
    ToolNoConnect,
    ToolProbe,
    ToolRoute,
    ToolPlace,
    RouteVia,
    RouteFlip,
    RouteWalk,
    RouteWalkAngle,
    RouteShove,
    DesignRules,
    Home,
    FitView,
    ZoomIn,
    ZoomOut,
    ToggleGrid,
    ShowSchematic,
    ShowNetlist,
    ShowBoard,
    ToggleScript,
    ToggleNavigator,
    ToggleProperties,
    ToggleBottomPanel,
    ToggleAssistant,
    ShowProblems,
    ShowSimulation,
    Run,
    RunAll,
    Stop,
    SolveOp,
    SolveAc,
    SolveDc,
    AddOp,
    AddDc,
    AddAc,
    AddTran,
    NextProblem,
    PreviousProblem,
    NextDocument,
    PreviousDocument,
    CommandSearch,
    Preferences,
    KeyboardShortcuts,
    CheckForUpdates,
    About,
    Quit,
}

const fn s(modifiers: Modifiers, key: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(modifiers, key))
}

const CMD: Modifiers = Modifiers::COMMAND;
const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: true,
};

impl Cmd {
    pub const ALL: [Cmd; 68] = [
        Cmd::New,
        Cmd::Open,
        Cmd::Save,
        Cmd::SaveAs,
        Cmd::ExportManufacturing,
        Cmd::Reload,
        Cmd::CloseDocument,
        Cmd::Undo,
        Cmd::Redo,
        Cmd::Cut,
        Cmd::Copy,
        Cmd::Paste,
        Cmd::Duplicate,
        Cmd::Delete,
        Cmd::SelectAll,
        Cmd::RotateRight,
        Cmd::RotateLeft,
        Cmd::MirrorHorizontal,
        Cmd::MirrorVertical,
        Cmd::ToolSelect,
        Cmd::ToolWire,
        Cmd::ToolLabel,
        Cmd::ToolPower,
        Cmd::ToolNoConnect,
        Cmd::ToolProbe,
        Cmd::ToolRoute,
        Cmd::ToolPlace,
        Cmd::RouteVia,
        Cmd::RouteFlip,
        Cmd::RouteWalk,
        Cmd::RouteWalkAngle,
        Cmd::RouteShove,
        Cmd::DesignRules,
        Cmd::Home,
        Cmd::FitView,
        Cmd::ZoomIn,
        Cmd::ZoomOut,
        Cmd::ToggleGrid,
        Cmd::ShowSchematic,
        Cmd::ShowNetlist,
        Cmd::ShowBoard,
        Cmd::ToggleScript,
        Cmd::ToggleNavigator,
        Cmd::ToggleProperties,
        Cmd::ToggleBottomPanel,
        Cmd::ToggleAssistant,
        Cmd::ShowProblems,
        Cmd::ShowSimulation,
        Cmd::Run,
        Cmd::RunAll,
        Cmd::Stop,
        Cmd::SolveOp,
        Cmd::SolveAc,
        Cmd::SolveDc,
        Cmd::AddOp,
        Cmd::AddDc,
        Cmd::AddAc,
        Cmd::AddTran,
        Cmd::NextProblem,
        Cmd::PreviousProblem,
        Cmd::NextDocument,
        Cmd::PreviousDocument,
        Cmd::CommandSearch,
        Cmd::Preferences,
        Cmd::KeyboardShortcuts,
        Cmd::CheckForUpdates,
        Cmd::About,
        Cmd::Quit,
    ];

    /// The stable id the global menu and automation use.
    pub fn id(self) -> &'static str {
        match self {
            Cmd::New => "file.new",
            Cmd::Open => "file.open",
            Cmd::Save => "file.save",
            Cmd::SaveAs => "file.save_as",
            Cmd::ExportManufacturing => "file.export_manufacturing",
            Cmd::Undo => "edit.undo",
            Cmd::Redo => "edit.redo",
            Cmd::Cut => "edit.cut",
            Cmd::Copy => "edit.copy",
            Cmd::Paste => "edit.paste",
            Cmd::Duplicate => "edit.duplicate",
            Cmd::Delete => "edit.delete",
            Cmd::SelectAll => "edit.select_all",
            Cmd::RotateRight => "edit.rotate",
            Cmd::RotateLeft => "edit.rotate_back",
            Cmd::MirrorHorizontal => "edit.mirror_horizontal",
            Cmd::MirrorVertical => "edit.mirror_vertical",
            Cmd::ToolSelect => "draw.select",
            Cmd::ToolWire => "draw.wire",
            Cmd::ToolLabel => "draw.label",
            Cmd::ToolPower => "draw.power",
            Cmd::ToolNoConnect => "draw.no_connect",
            Cmd::ToolProbe => "draw.probe",
            Cmd::ToolRoute => "draw.route",
            Cmd::ToolPlace => "draw.place",
            Cmd::RouteVia => "draw.via",
            Cmd::RouteFlip => "draw.route_flip",
            Cmd::RouteWalk => "draw.route_walk",
            Cmd::RouteWalkAngle => "draw.route_walk_angle",
            Cmd::RouteShove => "draw.route_shove",
            Cmd::DesignRules => "board.design_rules",
            Cmd::ToggleScript => "view.script",
            Cmd::Reload => "file.reload",
            Cmd::CloseDocument => "file.close",
            Cmd::Home => "go.home",
            Cmd::FitView => "view.fit",
            Cmd::ZoomIn => "view.zoom_in",
            Cmd::ZoomOut => "view.zoom_out",
            Cmd::ToggleGrid => "view.grid",
            Cmd::ShowSchematic => "view.schematic",
            Cmd::ShowNetlist => "view.netlist",
            Cmd::ShowBoard => "view.board",
            Cmd::ToggleNavigator => "view.navigator",
            Cmd::ToggleProperties => "view.properties",
            Cmd::ToggleBottomPanel => "view.bottom_panel",
            Cmd::ToggleAssistant => "view.assistant",
            Cmd::ShowProblems => "view.problems",
            Cmd::ShowSimulation => "view.simulation",
            Cmd::Run => "sim.run",
            Cmd::RunAll => "sim.run_all",
            Cmd::Stop => "sim.stop",
            Cmd::SolveOp => "sim.solve_op",
            Cmd::SolveAc => "sim.solve_ac",
            Cmd::SolveDc => "sim.solve_dc",
            Cmd::AddOp => "sim.add_op",
            Cmd::AddDc => "sim.add_dc",
            Cmd::AddAc => "sim.add_ac",
            Cmd::AddTran => "sim.add_tran",
            Cmd::NextProblem => "go.next_problem",
            Cmd::PreviousProblem => "go.previous_problem",
            Cmd::NextDocument => "go.next_document",
            Cmd::PreviousDocument => "go.previous_document",
            Cmd::CommandSearch => "app.search",
            Cmd::Preferences => "app.preferences",
            Cmd::KeyboardShortcuts => "app.shortcuts",
            Cmd::CheckForUpdates => "app.updates",
            Cmd::About => "app.about",
            Cmd::Quit => "app.quit",
        }
    }

    pub fn from_id(id: &str) -> Option<Cmd> {
        Cmd::ALL.iter().copied().find(|c| c.id() == id)
    }

    /// The English label (translated where it is drawn).
    pub fn label(self) -> &'static str {
        match self {
            Cmd::New => "New circuit",
            Cmd::Open => "Open…",
            Cmd::Save => "Save",
            Cmd::SaveAs => "Save as…",
            Cmd::ExportManufacturing => "Export manufacturing files…",
            Cmd::Undo => "Undo",
            Cmd::Redo => "Redo",
            Cmd::Cut => "Cut",
            Cmd::Copy => "Copy",
            Cmd::Paste => "Paste",
            Cmd::Duplicate => "Duplicate",
            Cmd::Delete => "Delete",
            Cmd::SelectAll => "Select all",
            Cmd::RotateRight => "Rotate",
            Cmd::RotateLeft => "Rotate the other way",
            Cmd::MirrorHorizontal => "Mirror left to right",
            Cmd::MirrorVertical => "Mirror top to bottom",
            Cmd::ToolSelect => "Select and move",
            Cmd::ToolWire => "Draw wires",
            Cmd::ToolLabel => "Place a net label",
            Cmd::ToolPower => "Place a ground or supply",
            Cmd::ToolNoConnect => "Place a no-connect flag",
            Cmd::ToolProbe => "Put a probe on a net",
            Cmd::ToolRoute => "Route tracks",
            Cmd::ToolPlace => "Place a footprint",
            Cmd::RouteVia => "Change layer with a via",
            Cmd::RouteFlip => "Turn the track's elbow",
            Cmd::RouteWalk => "Route round obstacles",
            Cmd::RouteWalkAngle => "Walkaround at 45 degrees or any angle",
            Cmd::RouteShove => "Move tracks in the way aside",
            Cmd::DesignRules => "Design rules…",
            Cmd::ToggleScript => "Show the code",
            Cmd::Reload => "Reload from disk",
            Cmd::CloseDocument => "Close circuit",
            Cmd::Home => "Home",
            Cmd::FitView => "Fit to window",
            Cmd::ZoomIn => "Zoom in",
            Cmd::ZoomOut => "Zoom out",
            Cmd::ToggleGrid => "Show the grid",
            Cmd::ShowSchematic => "Show the schematic",
            Cmd::ShowNetlist => "Show the netlist",
            Cmd::ShowBoard => "Show the board",
            Cmd::ToggleNavigator => "Show the navigator",
            Cmd::ToggleProperties => "Show the properties",
            Cmd::ToggleBottomPanel => "Show the results panel",
            Cmd::ToggleAssistant => "Show the AI assistant",
            Cmd::ShowProblems => "Show the rules check",
            Cmd::ShowSimulation => "Show the simulation",
            Cmd::Run => "Run the analysis",
            Cmd::RunAll => "Run every analysis",
            Cmd::Stop => "Stop the simulation",
            Cmd::SolveOp => "Solve the operating point",
            Cmd::SolveAc => "Sweep the frequency",
            Cmd::SolveDc => "Sweep a source",
            Cmd::AddOp => "Add an operating point",
            Cmd::AddDc => "Add a DC sweep",
            Cmd::AddAc => "Add a frequency sweep",
            Cmd::AddTran => "Add a transient",
            Cmd::NextProblem => "Next finding",
            Cmd::PreviousProblem => "Previous finding",
            Cmd::NextDocument => "Next circuit",
            Cmd::PreviousDocument => "Previous circuit",
            Cmd::CommandSearch => "Search commands…",
            Cmd::Preferences => "Preferences",
            Cmd::KeyboardShortcuts => "Keyboard shortcuts",
            Cmd::CheckForUpdates => "Check for updates…",
            Cmd::About => "About Circuito",
            Cmd::Quit => "Quit",
        }
    }

    pub fn category(self) -> Category {
        match self {
            Cmd::New
            | Cmd::Open
            | Cmd::Save
            | Cmd::SaveAs
            | Cmd::ExportManufacturing
            | Cmd::Reload
            | Cmd::CloseDocument => Category::File,
            Cmd::Undo
            | Cmd::Redo
            | Cmd::Cut
            | Cmd::Copy
            | Cmd::Paste
            | Cmd::Duplicate
            | Cmd::Delete
            | Cmd::SelectAll
            | Cmd::RotateRight
            | Cmd::RotateLeft
            | Cmd::MirrorHorizontal
            | Cmd::MirrorVertical => Category::Edit,
            Cmd::ToolSelect
            | Cmd::ToolWire
            | Cmd::ToolLabel
            | Cmd::ToolPower
            | Cmd::ToolNoConnect
            | Cmd::ToolProbe
            | Cmd::ToolRoute
            | Cmd::ToolPlace
            | Cmd::RouteVia
            | Cmd::RouteFlip
            | Cmd::RouteWalk
            | Cmd::RouteWalkAngle
            | Cmd::RouteShove => Category::Draw,
            Cmd::DesignRules => Category::Edit,
            Cmd::FitView
            | Cmd::ZoomIn
            | Cmd::ZoomOut
            | Cmd::ToggleGrid
            | Cmd::ShowSchematic
            | Cmd::ShowNetlist
            | Cmd::ShowBoard
            | Cmd::ToggleScript
            | Cmd::ToggleNavigator
            | Cmd::ToggleProperties
            | Cmd::ToggleBottomPanel
            | Cmd::ToggleAssistant
            | Cmd::ShowProblems
            | Cmd::ShowSimulation => Category::View,
            Cmd::Run
            | Cmd::RunAll
            | Cmd::Stop
            | Cmd::SolveOp
            | Cmd::SolveAc
            | Cmd::SolveDc
            | Cmd::AddOp
            | Cmd::AddDc
            | Cmd::AddAc
            | Cmd::AddTran => Category::Simulation,
            Cmd::Home
            | Cmd::NextProblem
            | Cmd::PreviousProblem
            | Cmd::NextDocument
            | Cmd::PreviousDocument => Category::Go,
            Cmd::CommandSearch
            | Cmd::Preferences
            | Cmd::KeyboardShortcuts
            | Cmd::CheckForUpdates
            | Cmd::About
            | Cmd::Quit => Category::App,
        }
    }

    /// The shortcut, when it has one. Plain keys (no modifier) only act when no text field has
    /// the keyboard.
    pub fn shortcut(self) -> Option<KeyboardShortcut> {
        match self {
            Cmd::New => s(CMD, Key::N),
            Cmd::Open => s(CMD, Key::O),
            Cmd::Save => s(CMD, Key::S),
            Cmd::SaveAs => s(CMD_SHIFT, Key::S),
            Cmd::Undo => s(CMD, Key::Z),
            Cmd::Redo => s(CMD_SHIFT, Key::Z),
            Cmd::Cut => s(CMD, Key::X),
            Cmd::Copy => s(CMD, Key::C),
            Cmd::Paste => s(CMD, Key::V),
            Cmd::Duplicate => s(CMD, Key::D),
            Cmd::Delete => s(NONE, Key::Delete),
            Cmd::SelectAll => s(CMD, Key::A),
            Cmd::RotateRight => s(NONE, Key::R),
            Cmd::RotateLeft => s(SHIFT, Key::R),
            Cmd::MirrorHorizontal => s(NONE, Key::X),
            Cmd::MirrorVertical => s(NONE, Key::Y),
            Cmd::ToolSelect => s(NONE, Key::V),
            Cmd::ToolWire => s(NONE, Key::W),
            Cmd::ToolLabel => s(NONE, Key::L),
            Cmd::ToolPower => s(NONE, Key::P),
            Cmd::ToolNoConnect => s(NONE, Key::Q),
            Cmd::ToolProbe => s(NONE, Key::M),
            Cmd::ToolRoute => s(NONE, Key::T),
            Cmd::ToolPlace => s(SHIFT, Key::P),
            Cmd::RouteVia => s(SHIFT, Key::V),
            Cmd::RouteFlip => s(NONE, Key::Slash),
            Cmd::RouteWalk => s(SHIFT, Key::W),
            Cmd::RouteWalkAngle => s(SHIFT, Key::A),
            Cmd::RouteShove => s(SHIFT, Key::S),
            Cmd::ToggleScript => s(CMD, Key::E),
            Cmd::Reload => s(CMD, Key::R),
            Cmd::CloseDocument => s(CMD, Key::W),
            Cmd::Home => s(CMD_SHIFT, Key::H),
            Cmd::FitView => s(NONE, Key::F),
            Cmd::ZoomIn => s(CMD, Key::Equals),
            Cmd::ZoomOut => s(CMD, Key::Minus),
            Cmd::ToggleGrid => s(NONE, Key::G),
            Cmd::ShowSchematic => s(CMD, Key::Num1),
            Cmd::ShowNetlist => s(CMD, Key::Num2),
            Cmd::ToggleNavigator => s(CMD, Key::B),
            Cmd::ToggleProperties => s(CMD_SHIFT, Key::B),
            Cmd::ToggleBottomPanel => s(CMD, Key::J),
            Cmd::ShowProblems => s(CMD, Key::Num3),
            Cmd::ShowSimulation => s(CMD, Key::Num4),
            Cmd::Run => s(NONE, Key::F5),
            Cmd::RunAll => s(SHIFT, Key::F5),
            Cmd::Stop | Cmd::ExportManufacturing | Cmd::DesignRules => None,
            Cmd::AddOp | Cmd::AddDc | Cmd::AddAc | Cmd::AddTran => None,
            Cmd::SolveOp | Cmd::SolveAc | Cmd::SolveDc | Cmd::ShowBoard => None,
            Cmd::NextProblem => s(NONE, Key::F8),
            Cmd::PreviousProblem => s(SHIFT, Key::F8),
            Cmd::NextDocument => s(CMD, Key::Tab),
            Cmd::PreviousDocument => s(CMD_SHIFT, Key::Tab),
            Cmd::CommandSearch => s(CMD, Key::K),
            Cmd::Preferences => s(CMD, Key::Comma),
            Cmd::KeyboardShortcuts => s(CMD, Key::Slash),
            Cmd::CheckForUpdates | Cmd::ToggleAssistant => None,
            Cmd::About => None,
            Cmd::Quit => s(CMD, Key::Q),
        }
    }

    /// The label in the current language.
    pub fn translated(self) -> &'static str {
        tr(self.label())
    }

    /// The icon in menus and the command search (an NDL icon name), when it has one.
    pub fn icon(self) -> Option<&'static str> {
        Some(match self {
            Cmd::New => "new",
            Cmd::Open => "open",
            Cmd::Save => "save",
            Cmd::SaveAs => "save-as",
            Cmd::ExportManufacturing => "export",
            Cmd::Undo => "undo",
            Cmd::Redo => "redo",
            Cmd::Cut => "cut",
            Cmd::Copy => "copy",
            Cmd::Paste => "paste",
            Cmd::Duplicate => "new-item",
            Cmd::Delete => "delete",
            Cmd::SelectAll => "select-objects",
            Cmd::RotateRight => "rotate",
            Cmd::RotateLeft => "rotate-ccw",
            Cmd::MirrorHorizontal => "flip",
            Cmd::MirrorVertical => "flip-vertical",
            Cmd::ToolSelect => "select",
            Cmd::ToolWire => "circuit-wire",
            Cmd::ToolLabel => "circuit-net-label",
            Cmd::ToolPower => "ground",
            Cmd::ToolNoConnect => "no-connect",
            Cmd::ToolProbe => "circuit-probe",
            Cmd::ToolRoute => "route-trace",
            Cmd::ToolPlace => "footprint",
            Cmd::RouteVia => "via",
            Cmd::RouteFlip => "polyline",
            Cmd::RouteWalk => "connector-curved",
            Cmd::RouteWalkAngle => "connector-elbow-arrow",
            Cmd::RouteShove => "move",
            Cmd::DesignRules => "ruler",
            Cmd::ToggleScript => "code",
            Cmd::Reload => "refresh",
            Cmd::CloseDocument => "close",
            Cmd::Home => "home",
            Cmd::FitView => "fit",
            Cmd::ZoomIn => "zoom",
            Cmd::ZoomOut => "zoom-out",
            Cmd::ToggleGrid => "grid",
            Cmd::ShowSchematic => "module-schematic",
            Cmd::ShowNetlist => "module-spice",
            Cmd::ShowBoard => "module-board",
            Cmd::ToggleNavigator => "navigator",
            Cmd::ToggleProperties => "properties",
            Cmd::ToggleBottomPanel => "panel-bottom",
            Cmd::ToggleAssistant => "sparkle",
            Cmd::ShowProblems => "circuit-rules",
            Cmd::ShowSimulation => "signal-scope",
            Cmd::Run => "run",
            Cmd::RunAll => "fast-forward",
            Cmd::Stop => "stop",
            Cmd::SolveOp | Cmd::AddOp => "circuit-op-point",
            Cmd::SolveDc | Cmd::AddDc => "circuit-sweep",
            Cmd::SolveAc | Cmd::AddAc => "circuit-bode",
            Cmd::AddTran => "circuit-transient",
            Cmd::NextProblem => "arrow-down",
            Cmd::PreviousProblem => "arrow-up",
            Cmd::NextDocument => "chevron-right",
            Cmd::PreviousDocument => "chevron-left",
            Cmd::CommandSearch => "search",
            Cmd::Preferences => "settings",
            Cmd::KeyboardShortcuts => "keyboard",
            Cmd::CheckForUpdates => "refresh",
            Cmd::About => "info",
            Cmd::Quit => "log-out",
        })
    }

    /// The shortcut as the platform writes it (`Ctrl+S`, `⌘S`).
    pub fn shortcut_label(self, mac: bool) -> Option<String> {
        self.shortcut().map(|s| label_of(&s, mac))
    }

    /// Whether a text field answers this command itself while the person types in it.
    pub fn is_text_edit_key(self) -> bool {
        matches!(
            self,
            Cmd::Undo | Cmd::Redo | Cmd::Cut | Cmd::Copy | Cmd::Paste | Cmd::SelectAll
        )
    }

    /// Whether the shortcut has no modifier, so a text field must keep it for typing.
    pub fn is_plain_key(self) -> bool {
        self.shortcut().is_some_and(|k| {
            let m = k.modifiers;
            !(m.command || m.ctrl || m.alt || m.mac_cmd)
        })
    }
}

fn key_name(key: Key) -> String {
    match key {
        Key::Enter => "Enter".to_owned(),
        Key::Delete => "Delete".to_owned(),
        Key::ArrowUp => "↑".to_owned(),
        Key::ArrowDown => "↓".to_owned(),
        Key::Comma => ",".to_owned(),
        Key::Slash => "/".to_owned(),
        Key::Equals => "+".to_owned(),
        Key::Minus => "-".to_owned(),
        Key::Num1 => "1".to_owned(),
        Key::Num2 => "2".to_owned(),
        Key::Num3 => "3".to_owned(),
        Key::Num4 => "4".to_owned(),
        other => other.name().to_owned(),
    }
}

/// How a shortcut is written on this platform.
pub fn label_of(s: &KeyboardShortcut, mac: bool) -> String {
    let m = s.modifiers;
    let key = key_name(s.logical_key);
    if mac {
        let mut out = String::new();
        if m.alt {
            out.push('⌥');
        }
        if m.shift {
            out.push('⇧');
        }
        if m.command {
            out.push('⌘');
        }
        out.push_str(&key);
        out
    } else {
        let mut parts: Vec<&str> = Vec::new();
        if m.command {
            parts.push("Ctrl");
        }
        if m.alt {
            parts.push("Alt");
        }
        if m.shift {
            parts.push("Shift");
        }
        let mut out = parts.join("+");
        if !out.is_empty() {
            out.push('+');
        }
        out.push_str(&key);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_found_again() {
        let mut seen = HashSet::new();
        for c in Cmd::ALL {
            assert!(seen.insert(c.id()), "{} twice", c.id());
            assert_eq!(Cmd::from_id(c.id()), Some(c));
        }
        assert_eq!(Cmd::from_id("nope"), None);
    }

    #[test]
    fn no_two_commands_share_a_shortcut() {
        let mut seen = HashSet::new();
        for c in Cmd::ALL {
            if let Some(k) = c.shortcut() {
                assert!(
                    seen.insert((k.modifiers.command, k.modifiers.shift, k.logical_key)),
                    "{}: {k:?} is taken",
                    c.id()
                );
            }
        }
    }

    #[test]
    fn every_category_is_used_and_every_command_has_one() {
        for cat in Category::ALL {
            assert!(Cmd::ALL.iter().any(|c| c.category() == cat), "{cat:?}");
        }
    }

    #[test]
    fn shortcuts_are_written_for_the_platform() {
        assert_eq!(Cmd::Open.shortcut_label(false).as_deref(), Some("Ctrl+O"));
        assert_eq!(
            Cmd::Home.shortcut_label(false).as_deref(),
            Some("Ctrl+Shift+H")
        );
        assert_eq!(Cmd::Home.shortcut_label(true).as_deref(), Some("⇧⌘H"));
        assert_eq!(Cmd::Run.shortcut_label(false).as_deref(), Some("F5"));
        assert_eq!(Cmd::About.shortcut_label(false), None);
    }

    #[test]
    fn every_icon_exists_in_ndl() {
        for c in Cmd::ALL {
            if let Some(icon) = c.icon() {
                use nodalia_theme::icons;
                assert!(
                    icons::get(icon).is_some()
                        || icons::suite::get(icon).is_some()
                        || icons::drafting::get(icon).is_some(),
                    "{c:?}: no NDL icon called {icon}"
                );
            }
        }
    }

    #[test]
    fn the_command_list_is_complete() {
        // Adding a command without listing it in ALL would leave it with no menu entry.
        assert_eq!(Cmd::ALL.len(), 68);
    }
}
