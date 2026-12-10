// SPDX-License-Identifier: MIT OR Apache-2.0
//! Editing a board in the app: the steps behind the mouse and the keys, as methods on [`Open`]
//! so they can be tested without a window.
//!
//! Every change goes through [`Open::edit_board`]: the engine checks it, the board before it is
//! kept for undo, the drawing and the air wires are made again at once and the rules check is
//! asked for (it runs on a thread of its own, see [`Open::drc_wanted`]).

use std::sync::Arc;

use circuito_pcb::board::{Board, Id, NetId};
use circuito_pcb::drc::{self, DrcReport};
use circuito_pcb::edit::{self, Target};
use circuito_pcb::geom::Point;
use circuito_pcb::layer::Layer;
use circuito_pcb::route::{connector_points, ConnectorShape};
use circuito_pcb::units::MAX_COORD;

use crate::i18n::tr;
use crate::pcbview::{BoardTool, Drag, Route, WalkKey};
use crate::workspace::Open;

/// A point of the canvas (millimetres, Y down) as a board point (nanometres, Y up). `None` for a
/// point that is not finite or is off the board's range.
pub fn to_board(world: (f32, f32)) -> Option<Point> {
    if !(world.0.is_finite() && world.1.is_finite()) {
        return None;
    }
    let (x, y) = (f64::from(world.0) * 1e6, -f64::from(world.1) * 1e6);
    let lim = (MAX_COORD / 2) as f64;
    if x.abs() > lim || y.abs() > lim {
        return None;
    }
    Some(Point::new(x.round() as i64, y.round() as i64))
}

/// What a click with the route tool did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteStep {
    /// A track was started.
    Started,
    /// Legs were laid and the track goes on.
    Laid,
    /// The track reached copper of its own net and is done.
    Finished,
}

/// A change made from the properties panel or the lists, applied after the frame is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoardAction {
    /// A footprint's reference and value.
    Fields {
        footprint: Id,
        reference: String,
        value: String,
    },
    /// The net of one pad (`None` disconnects it).
    PadNet {
        footprint: Id,
        pad: Id,
        net: Option<NetId>,
    },
    /// A new net, by name.
    NewNet(String),
    /// Fill every pour of the board (on a thread of its own, see [`Open::fill_wanted`]).
    FillZones,
    /// Make a suggested fix for a finding of the rules check.
    Fix(circuito_pcb::drc::fix::Fix),
    /// The board's own design rules (`None` goes back to the manufacturer profile's).
    SetRules(Option<Box<circuito_pcb::drc::Rules>>),
}

fn shape(flip: bool) -> ConnectorShape {
    if flip {
        ConnectorShape::DiagonalThenStraight
    } else {
        ConnectorShape::StraightThenDiagonal
    }
}

impl Open {
    /// Whether this is a board.
    pub fn is_board(&self) -> bool {
        self.circuit.board.is_some()
    }

    /// Work out the air wires again (the connections the board still needs).
    pub fn refresh_airwires(&mut self) {
        self.airwires = match self.circuit.board.as_deref() {
            Some(b) => drc::airwires(b, &b.design_rules()).unwrap_or_default(),
            None => Vec::new(),
        };
    }

    /// Change the board with `f` as one step that can be undone. The engine's refusal comes back
    /// as the message to show, and leaves the board and its history as they were. A change that
    /// leaves the board as it was leaves no step. `merge` joins a run of the same kind of change
    /// (dragging, a track laid in several clicks) into one step. Returns whether it changed.
    ///
    /// # Errors
    /// The engine refused the change, or this is not a board.
    pub fn edit_board(
        &mut self,
        label: &str,
        merge: Option<&str>,
        f: impl FnOnce(&mut Board) -> circuito_pcb::Result<()>,
    ) -> Result<bool, String> {
        let current = self
            .circuit
            .board
            .clone()
            .ok_or_else(|| tr("This is not a board.").to_owned())?;
        let mut next = (*current).clone();
        f(&mut next).map_err(|e| e.to_string())?;
        if next == *current {
            return Ok(false);
        }
        next.validate().map_err(|e| e.to_string())?;
        match merge {
            Some(key) => self.board_history.record_merging(key, current, label),
            None => self.board_history.record(current, label),
        }
        self.install_board(Arc::new(next));
        Ok(true)
    }

    fn install_board(&mut self, board: Arc<Board>) {
        self.circuit.replace_board(board);
        self.rev += 1;
        self.refresh_airwires();
        let Some(board) = self.circuit.board.clone() else {
            return;
        };
        if self
            .pcb
            .footprint
            .is_some_and(|i| i >= board.footprints.len())
        {
            self.pcb.footprint = None;
        }
        let gone = match self.pcb.picked {
            Some(Target::Track(id)) => !board.tracks.iter().any(|t| t.id == id),
            Some(Target::Via(id)) => !board.vias.iter().any(|v| v.id == id),
            Some(Target::Footprint(_)) | None => false,
        };
        if gone {
            self.pcb.picked = None;
        }
    }

    /// Whether the board has something to undo.
    pub fn can_undo_board(&self) -> bool {
        self.board_history.can_undo()
    }

    /// Go back one step of the board. Returns what was undone.
    pub fn undo_board(&mut self) -> Option<String> {
        let current = self.circuit.board.clone()?;
        let (board, label) = self.board_history.undo(current)?;
        self.install_board(board);
        self.pcb.route = None;
        self.pcb.drag = None;
        Some(label)
    }

    /// Go forward one step of the board. Returns what was redone.
    pub fn redo_board(&mut self) -> Option<String> {
        let current = self.circuit.board.clone()?;
        let (board, label) = self.board_history.redo(current)?;
        self.install_board(board);
        self.pcb.route = None;
        self.pcb.drag = None;
        Some(label)
    }

    /// Carry out a change from a panel. Returns whether the board changed.
    ///
    /// # Errors
    /// The engine refused it; the board is as it was.
    pub fn apply_board(&mut self, action: BoardAction) -> Result<bool, String> {
        match action {
            BoardAction::Fields {
                footprint,
                reference,
                value,
            } => self.edit_board("Edit footprint", None, |b| {
                edit::set_footprint_fields(b, footprint, &reference, &value)
            }),
            BoardAction::PadNet {
                footprint,
                pad,
                net,
            } => self.edit_board("Connect pad", None, |b| {
                edit::set_pad_net(b, footprint, pad, net)
            }),
            BoardAction::NewNet(name) => {
                self.edit_board("Add net", None, |b| edit::add_net(b, &name).map(|_| ()))
            }
            BoardAction::Fix(fix) => self.edit_board("Fix finding", None, |b| {
                circuito_pcb::drc::fix::apply(b, &fix)
            }),
            BoardAction::SetRules(rules) => {
                let same =
                    rules.as_deref() == self.circuit.board.as_ref().and_then(|b| b.rules.as_ref());
                if same {
                    return Ok(false);
                }
                self.edit_board("Edit design rules", None, |b| {
                    b.rules = rules.map(|r| *r);
                    Ok(())
                })
            }
            BoardAction::FillZones => {
                if self
                    .circuit
                    .board
                    .as_ref()
                    .is_none_or(|b| b.zones.is_empty())
                {
                    return Err(tr("The board has no pours to fill.").to_owned());
                }
                self.fill_asked = true;
                Ok(false)
            }
        }
    }

    /// Put the current library package down with its origin at `world` (snapped to the grid) and
    /// pick it. The place tool stays on, for the next one.
    ///
    /// # Errors
    /// The point is off the board's range or the engine refused the part.
    pub fn place_press(&mut self, world: (f32, f32)) -> Result<(), String> {
        let raw = to_board(world).ok_or_else(|| tr("That point is off the board.").to_owned())?;
        let at = edit::snap(raw, self.pcb.grid);
        let package = self.pcb.package.clone();
        self.edit_board("Place footprint", None, |b| {
            edit::place_footprint(b, &package, at).map(|_| ())
        })?;
        let last = self
            .circuit
            .board
            .as_ref()
            .and_then(|b| b.footprints.len().checked_sub(1));
        self.pcb.footprint = last;
        self.pcb.picked = None;
        self.pcb.net = None;
        Ok(())
    }

    /// Where the footprint of the current package would land with the pointer at `world`.
    #[must_use]
    pub fn place_preview(&self, world: (f32, f32)) -> Option<circuito_pcb::board::Footprint> {
        let at = edit::snap(to_board(world)?, self.pcb.grid);
        circuito_pcb::library::build(&self.pcb.package, 1, "?", "", at).ok()
    }

    /// Choose what the pointer does. Whatever was half done is let go.
    pub fn set_board_tool(&mut self, tool: BoardTool) {
        self.pcb.route = None;
        self.pcb.drag = None;
        self.board_history.close_run();
        self.pcb.tool = tool;
    }

    /// The end of a gesture: the next change starts a step of its own.
    pub fn end_board_gesture(&mut self) {
        self.pcb.drag = None;
        self.board_history.close_run();
    }

    // --- Select ----------------------------------------------------------------------------

    /// Pick up the footprint `index` with the pointer at `world`.
    pub fn start_drag(&mut self, index: usize, world: (f32, f32)) {
        let (Some(board), Some(at)) = (self.circuit.board.as_ref(), to_board(world)) else {
            return;
        };
        let Some(fp) = board.footprints.get(index) else {
            return;
        };
        self.pcb.drag = Some(Drag {
            id: fp.id,
            grab: Point::new(at.x - fp.position.x, at.y - fp.position.y),
        });
        self.pcb.footprint = Some(index);
        self.pcb.picked = None;
    }

    /// Carry the dragged footprint to the pointer at `world`, snapped to the grid. Dragging is one
    /// step however long it goes on.
    ///
    /// # Errors
    /// The engine refused the position.
    pub fn drag_to(&mut self, world: (f32, f32)) -> Result<bool, String> {
        let (Some(drag), Some(at)) = (self.pcb.drag, to_board(world)) else {
            return Ok(false);
        };
        let target = edit::snap(
            Point::new(at.x - drag.grab.x, at.y - drag.grab.y),
            self.pcb.grid,
        );
        self.edit_board("Move footprint", Some("move"), |b| {
            edit::move_footprint(b, drag.id, target)
        })
    }

    /// What is under `world`, looking at the layer tracks are laid on first and then at the other
    /// copper layers that are shown.
    pub fn target_at(&self, world: (f32, f32), slack: i64) -> Option<Target> {
        let (board, at) = (self.circuit.board.as_ref()?, to_board(world)?);
        let mut layers = vec![self.pcb.layer];
        layers.extend(
            Layer::copper_stack(board.copper_layers)
                .into_iter()
                .filter(|l| *l != self.pcb.layer && !self.pcb.hidden.contains(l)),
        );
        layers
            .into_iter()
            .find_map(|layer| edit::pick(board, at, layer, slack))
    }

    /// Pick what is under `world`: a via, a footprint, a track. Returns whether something was.
    pub fn pick_at(&mut self, world: (f32, f32), slack: i64) -> bool {
        let Some(board) = self.circuit.board.clone() else {
            return false;
        };
        let target = self.target_at(world, slack);
        self.pcb.picked = None;
        self.pcb.footprint = None;
        match target {
            Some(Target::Footprint(id)) => {
                self.pcb.footprint = board.footprints.iter().position(|f| f.id == id);
            }
            Some(t @ (Target::Track(_) | Target::Via(_))) => {
                self.pcb.picked = Some(t);
            }
            None => {}
        }
        target.is_some()
    }

    /// The footprint that is picked, by id.
    pub fn picked_footprint(&self) -> Option<Id> {
        let board = self.circuit.board.as_ref()?;
        board.footprints.get(self.pcb.footprint?).map(|f| f.id)
    }

    /// Turn the picked footprint a quarter turn: counter-clockwise when `left`.
    ///
    /// # Errors
    /// Nothing is picked, or the engine refused.
    pub fn rotate_picked(&mut self, left: bool) -> Result<(), String> {
        let id = self
            .picked_footprint()
            .ok_or_else(|| tr("Pick a footprint to turn first.").to_owned())?;
        let delta = if left { 90_000 } else { -90_000 };
        self.edit_board("Rotate footprint", None, |b| {
            edit::rotate_footprint(b, id, delta)
        })
        .map(|_| ())
    }

    /// Delete what is picked.
    ///
    /// # Errors
    /// Nothing is picked, or the engine refused.
    pub fn delete_picked(&mut self) -> Result<(), String> {
        let target = match (self.pcb.picked, self.picked_footprint()) {
            (Some(t), _) => t,
            (None, Some(id)) => Target::Footprint(id),
            (None, None) => return Err(tr("Pick something to delete first.").to_owned()),
        };
        self.edit_board("Delete", None, |b| edit::remove(b, target))?;
        self.pcb.picked = None;
        self.pcb.footprint = None;
        Ok(())
    }

    // --- Route -----------------------------------------------------------------------------

    /// A click at `world` with the route tool: start a track on copper, or lay the next leg.
    ///
    /// # Errors
    /// There is no copper to start from, the click is on another net, or the engine refused.
    pub fn route_press(&mut self, world: (f32, f32), slack: i64) -> Result<RouteStep, String> {
        let (Some(board), Some(raw)) = (self.circuit.board.clone(), to_board(world)) else {
            return Err(tr("That point is off the board.").to_owned());
        };
        let Some(route) = self.pcb.route else {
            let layer = self.pcb.layer;
            let anchor = edit::anchor_at(&board, raw, layer, slack)
                .ok_or_else(|| tr("Start a track on a pad, a via or a track.").to_owned())?;
            self.pcb.route = Some(Route {
                net: anchor.net,
                layer,
                width: edit::track_width_for(&board, anchor.net),
                tail: anchor.at,
                flip: false,
            });
            self.pcb.picked = None;
            self.pcb.footprint = None;
            return Ok(RouteStep::Started);
        };
        let anchor = edit::anchor_at(&board, raw, route.layer, slack);
        if let Some(a) = anchor {
            if let (Some(mine), Some(theirs)) = (route.net, a.net) {
                if mine != theirs {
                    return Err(tr("That copper belongs to another net.").to_owned());
                }
            }
        }
        let end = anchor.map_or_else(|| edit::snap(raw, self.pcb.grid), |a| a.at);
        let finishing = anchor.is_some_and(|a| a.net.is_some() && a.net == route.net);
        if end != route.tail {
            if self.pcb.walk {
                let key = self.walk_key(&route, end);
                let found = match &self.pcb.walk_found {
                    Some((k, Ok(found))) if *k == key => found.clone(),
                    Some((k, Err(e))) if *k == key => return Err(e.clone()),
                    _ => {
                        return Err(tr("Still finding the way; click again in a moment.").to_owned())
                    }
                };
                let req = circuito_pcb::walkaround::WalkRequest {
                    net: route.net,
                    layer: route.layer,
                    width: route.width,
                    from: route.tail,
                    to: end,
                };
                // Moved tracks and the new one are one step, so one undo puts all back.
                self.edit_board("Route", Some("route"), |b| {
                    circuito_pcb::shove::apply(b, &req, &found).map(|_| ())
                })?;
            } else {
                let points = connector_points(route.tail, end, shape(route.flip))
                    .map_err(|e| e.to_string())?;
                self.edit_board("Route", Some("route"), |b| {
                    edit::add_route(b, route.net, route.layer, route.width, &points).map(|_| ())
                })?;
            }
        }
        if finishing {
            self.finish_route();
            Ok(RouteStep::Finished)
        } else {
            if let Some(r) = self.pcb.route.as_mut() {
                r.tail = end;
            }
            Ok(RouteStep::Laid)
        }
    }

    /// The legs the next click would lay, from the end of the track to the pointer, and whether
    /// the pointer is on copper it would join. `None` with no track going, or no length to it.
    pub fn route_preview(&self, world: (f32, f32), slack: i64) -> Option<(Vec<Point>, bool)> {
        let route = self.pcb.route?;
        let board = self.circuit.board.as_ref()?;
        let raw = to_board(world)?;
        let anchor = edit::anchor_at(board, raw, route.layer, slack);
        let joins = anchor.is_some_and(|a| a.net.is_some() && a.net == route.net);
        let end = anchor.map_or_else(|| edit::snap(raw, self.pcb.grid), |a| a.at);
        if self.pcb.walk {
            let key = self.walk_key(&route, end);
            return match &self.pcb.walk_found {
                Some((k, Ok(found))) if *k == key => Some((found.path.clone(), joins)),
                _ => None,
            };
        }
        let points = connector_points(route.tail, end, shape(route.flip)).ok()?;
        Some((points, joins))
    }

    // --- Walkaround, off the window's thread ----------------------------------------------

    fn walk_key(&self, route: &Route, end: Point) -> WalkKey {
        WalkKey {
            rev: self.rev,
            net: route.net,
            layer: route.layer,
            width: route.width,
            any_angle: self.pcb.walk_any,
            shove: self.pcb.shove,
            from: route.tail,
            to: end,
        }
    }

    /// Switch laying tracks round obstacles on or off.
    pub fn toggle_walk(&mut self) -> bool {
        self.pcb.walk = !self.pcb.walk;
        self.pcb.walk_want = None;
        self.pcb.walk_found = None;
        self.pcb.walk
    }

    /// Switch moving other nets' tracks aside when walkaround finds no way.
    pub fn toggle_shove(&mut self) -> bool {
        self.pcb.shove = !self.pcb.shove;
        self.pcb.walk_want = None;
        self.pcb.walk_found = None;
        self.pcb.shove
    }

    /// The tracks the track under the pointer would move aside, each as the corner points it
    /// would take. Empty with no preview or when nothing has to move.
    pub fn route_moves(&self, world: (f32, f32), slack: i64) -> Vec<Vec<Point>> {
        let (Some(route), Some(board), Some(raw)) =
            (self.pcb.route, self.circuit.board.as_ref(), to_board(world))
        else {
            return Vec::new();
        };
        let anchor = edit::anchor_at(board, raw, route.layer, slack);
        let end = anchor.map_or_else(|| edit::snap(raw, self.pcb.grid), |a| a.at);
        let key = self.walk_key(&route, end);
        match &self.pcb.walk_found {
            Some((k, Ok(found))) if *k == key => {
                found.relaid.iter().map(|r| r.path.clone()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Switch walkaround between 0/45/90 degrees and any angle.
    pub fn toggle_walk_angle(&mut self) -> bool {
        self.pcb.walk_any = !self.pcb.walk_any;
        self.pcb.walk_want = None;
        self.pcb.walk_found = None;
        self.pcb.walk_any
    }

    /// The pointer is at `world`: note the search it needs (none with the mode off, no track going
    /// or the answer already known).
    pub fn walk_hover(&mut self, world: (f32, f32), slack: i64) {
        self.pcb.walk_want = None;
        if !self.pcb.walk {
            return;
        }
        let (Some(route), Some(board), Some(raw)) =
            (self.pcb.route, self.circuit.board.as_ref(), to_board(world))
        else {
            return;
        };
        let anchor = edit::anchor_at(board, raw, route.layer, slack);
        let end = anchor.map_or_else(|| edit::snap(raw, self.pcb.grid), |a| a.at);
        if end == route.tail {
            return;
        }
        let key = self.walk_key(&route, end);
        if self.pcb.walk_found.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        self.pcb.walk_want = Some(key);
    }

    /// The board and the search to make, when the pointer asks for one and none is running. The
    /// caller runs [`walk_route`] on a thread and hands the result to
    /// [`walk_done`](Self::walk_done).
    pub fn walk_wanted(&mut self) -> Option<(Arc<Board>, WalkKey)> {
        if self.pcb.walk_busy {
            return None;
        }
        let key = self.pcb.walk_want?;
        if key.rev != self.rev {
            return None;
        }
        let board = self.circuit.board.clone()?;
        self.pcb.walk_busy = true;
        Some((board, key))
    }

    /// A search finished; it only matters while the pointer and the board are still where it
    /// was made for.
    pub fn walk_done(&mut self, key: WalkKey, result: Result<circuito_pcb::shove::Shove, String>) {
        self.pcb.walk_busy = false;
        self.pcb.walk_found = Some((key, result));
    }

    /// The copper a track would start from at `world`, to ring while the pointer is over it.
    pub fn route_start_at(&self, world: (f32, f32), slack: i64) -> Option<Point> {
        let board = self.circuit.board.as_ref()?;
        edit::anchor_at(board, to_board(world)?, self.pcb.layer, slack).map(|a| a.at)
    }

    /// Turn the elbow of the track going the other way.
    pub fn flip_route(&mut self) {
        if let Some(r) = self.pcb.route.as_mut() {
            r.flip = !r.flip;
        }
    }

    /// Let go of the track going: what was laid stays, as one step.
    pub fn finish_route(&mut self) {
        self.pcb.route = None;
        self.board_history.close_run();
    }

    /// Change layer here through a via, and go on from it on the other outer layer.
    ///
    /// # Errors
    /// No track is going, or the engine refused the via.
    pub fn route_via(&mut self) -> Result<Layer, String> {
        let route = self
            .pcb
            .route
            .ok_or_else(|| tr("Start a track first; a via joins its two layers.").to_owned())?;
        let board = self
            .circuit
            .board
            .clone()
            .ok_or_else(|| tr("This is not a board.").to_owned())?;
        let (diameter, drill) = edit::via_size_for(&board, route.net);
        let other = if route.layer == Layer::FCu {
            Layer::BCu
        } else {
            Layer::FCu
        };
        self.edit_board("Route", Some("route"), |b| {
            edit::add_via(b, route.net, route.tail, diameter, drill).map(|_| ())
        })?;
        if let Some(r) = self.pcb.route.as_mut() {
            r.layer = other;
        }
        self.pcb.layer = other;
        Ok(other)
    }

    /// Lay tracks on `layer` from now on (not while a track is going).
    pub fn set_route_layer(&mut self, layer: Layer) {
        if self.pcb.route.is_none() && layer.is_copper() {
            self.pcb.layer = layer;
        }
    }

    // --- The rules check, off the window's thread -----------------------------------------

    /// The board and its revision, when its rules check is behind the board and none is running.
    /// The caller runs [`check`](crate::document::check_board) on a thread and hands the result to
    /// [`drc_done`](Self::drc_done).
    pub fn drc_wanted(&mut self) -> Option<(Arc<Board>, u64)> {
        if self.drc_busy || self.drc_rev == self.rev {
            return None;
        }
        let board = self.circuit.board.clone()?;
        self.drc_busy = true;
        Some((board, self.rev))
    }

    // --- Filling the pours, off the window's thread ----------------------------------------

    /// The board and its revision, when the person asked for the pours to be filled and no fill
    /// is running. The caller runs [`fill_board`] on a thread and hands the result to
    /// [`fill_done`](Self::fill_done).
    ///
    /// With `auto`, a board whose pours were not filled since its last edit is also filled, with no
    /// step to undo and no message. A board that was only opened is left as it came: its fills
    /// are the file's until the person edits it or asks.
    pub fn fill_wanted(&mut self, auto: bool) -> Option<(Arc<Board>, u64)> {
        if self.fill_busy {
            return None;
        }
        let board = self.circuit.board.clone()?;
        if self.fill_asked {
            self.fill_asked = false;
            self.fill_auto = false;
        } else if auto && self.fill_rev != self.rev && !board.zones.is_empty() {
            self.fill_auto = true;
        } else {
            return None;
        }
        self.fill_busy = true;
        Some((board, self.rev))
    }

    /// A fill finished. One that was asked for replaces the board as a step that can be undone;
    /// one an edit started replaces it quietly (the fill is derived from the board, not an edit of
    /// it). Either only counts if the board is still the one it was made for.
    ///
    /// # Errors
    /// The fill failed, or the board changed while a fill that was asked for ran (nothing is
    /// changed). A fill an edit started that went stale is dropped without a message: the edit
    /// that made it stale starts another.
    pub fn fill_done(
        &mut self,
        rev: u64,
        result: Result<Board, String>,
    ) -> Result<FillOutcome, String> {
        self.fill_busy = false;
        let auto = std::mem::take(&mut self.fill_auto);
        if auto {
            // Whatever happens, this revision is not tried again: a failure must not loop.
            self.fill_rev = rev;
        }
        let filled = match result {
            Ok(filled) => filled,
            Err(e) if auto && e.is_empty() => return Ok(FillOutcome::Quiet),
            Err(e) => return Err(e),
        };
        if rev != self.rev {
            if auto {
                return Ok(FillOutcome::Quiet);
            }
            return Err(tr(
                "The board changed while its pours were being filled; fill them again.",
            )
            .to_owned());
        }
        if auto {
            if self.circuit.board.as_deref() == Some(&filled) {
                return Ok(FillOutcome::Quiet);
            }
            self.install_board(Arc::new(filled));
            self.fill_rev = self.rev;
            return Ok(FillOutcome::Quiet);
        }
        let changed = self.edit_board("Fill pours", None, |b| {
            *b = filled;
            Ok(())
        })?;
        self.fill_rev = self.rev;
        Ok(if changed {
            FillOutcome::Filled
        } else {
            FillOutcome::Unchanged
        })
    }

    /// A rules check finished. It counts only if the board is still the one it was made for;
    /// otherwise another is asked for.
    pub fn drc_done(&mut self, rev: u64, report: Option<DrcReport>) {
        self.drc_busy = false;
        if rev == self.rev {
            self.drc_rev = rev;
            self.circuit.drc = report.map(Arc::new);
            self.pcb.finding = None;
        }
    }
}

/// What a finished fill did, for the message the person sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillOutcome {
    /// The pours were filled and the board changed (a step that can be undone).
    Filled,
    /// The pours were already as the fill makes them.
    Unchanged,
    /// A fill an edit started: nothing to say.
    Quiet,
}

/// The shortest track round the copper in the way (the engine's walkaround, with the rules of
/// the board's manufacturer profile). Run it on a thread.
///
/// # Errors
/// An end is too close to other copper, no way exists, or the board is too crowded to search.
pub fn walk_route(board: &Board, key: &WalkKey) -> Result<circuito_pcb::shove::Shove, String> {
    let rules = board.design_rules();
    let req = circuito_pcb::walkaround::WalkRequest {
        net: key.net,
        layer: key.layer,
        width: key.width,
        from: key.from,
        to: key.to,
    };
    let opts = circuito_pcb::walkaround::WalkOptions {
        angles: if key.any_angle {
            circuito_pcb::walkaround::Angles::Any
        } else {
            circuito_pcb::walkaround::Angles::Octilinear
        },
        ..circuito_pcb::walkaround::WalkOptions::default()
    };
    if key.shove {
        circuito_pcb::shove::shove(board, &rules, &req, &opts)
    } else {
        circuito_pcb::walkaround::walkaround(board, &rules, &req, &opts).map(|path| {
            circuito_pcb::shove::Shove {
                path,
                relaid: Vec::new(),
            }
        })
    }
    .map_err(|e| e.to_string())
}

/// The board with every pour filled by the rules of its manufacturer profile (what the fill
/// thread runs).
///
/// # Errors
/// The engine refused the board or the fill, in its own words.
pub fn fill_board(board: &Board) -> Result<Board, String> {
    let mut next = board.clone();
    let rules = board.design_rules();
    circuito_pcb::fill::fill_zones(
        &mut next,
        &rules,
        &circuito_pcb::fill::FillOptions::default(),
    )
    .map_err(|e| e.to_string())?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Circuit;
    use crate::workspace::Workspace;
    use circuito_pcb::units::MM;

    /// The sample board, open: J1 (index 0), R1 (1) and C1 (2); R1's pad 2 is on SIG at 15, 8.73.
    fn ws() -> Workspace {
        let mut ws = Workspace::new(None);
        ws.open(Circuit::sample_board().unwrap());
        ws
    }

    fn board(d: &Open) -> Board {
        (**d.circuit.board.as_ref().unwrap()).clone()
    }

    #[test]
    fn filling_the_pours_is_one_step_that_can_be_undone_and_is_dropped_when_stale() {
        use circuito_pcb::board::{Id, Thermal, Zone};
        use circuito_pcb::geom::Region;
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        assert!(
            d.apply_board(BoardAction::FillZones).is_err(),
            "no pours, nothing to fill"
        );
        let outline = Region::polygon(vec![
            Point::new(MM, MM),
            Point::new(29 * MM, MM),
            Point::new(29 * MM, 19 * MM),
            Point::new(MM, 19 * MM),
        ])
        .unwrap();
        d.edit_board("Add pour", None, |b| {
            b.zones.push(Zone {
                id: Id(9_000),
                net: Some(NetId(2)),
                layer: Layer::FCu,
                outline,
                clearance: 300_000,
                min_width: 200_000,
                thermal: Thermal::default(),
                priority: 0,
                filled: vec![],
            });
            Ok(())
        })
        .unwrap();
        assert_eq!(d.apply_board(BoardAction::FillZones), Ok(false));
        let (board, rev) = d.fill_wanted(false).unwrap();
        assert!(d.fill_wanted(false).is_none(), "one at a time");
        let filled = fill_board(&board).unwrap();
        assert!(!filled.zones[0].filled.is_empty());
        assert_eq!(d.fill_done(rev, Ok(filled)), Ok(FillOutcome::Filled));
        assert!(!d.circuit.board.as_ref().unwrap().zones[0].filled.is_empty());
        assert_eq!(d.undo_board().as_deref(), Some("Fill pours"));
        assert!(d.circuit.board.as_ref().unwrap().zones[0].filled.is_empty());

        // A fill made for an older revision is thrown away.
        assert_eq!(d.apply_board(BoardAction::FillZones), Ok(false));
        let (board, rev) = d.fill_wanted(false).unwrap();
        let filled = fill_board(&board).unwrap();
        d.edit_board("Move", None, |b| {
            edit::move_footprint(b, b.footprints[0].id, Point::new(6 * MM, 10 * MM))
        })
        .unwrap();
        assert!(d.fill_done(rev, Ok(filled)).is_err());
        assert!(d.circuit.board.as_ref().unwrap().zones[0].filled.is_empty());
        assert!(!d.fill_busy);
    }

    /// Adds a pour on the front copper to the board of `d`, as an edit.
    fn add_pour(d: &mut Open) {
        use circuito_pcb::board::{Id, Thermal, Zone};
        use circuito_pcb::geom::Region;
        let outline = Region::polygon(vec![
            Point::new(MM, MM),
            Point::new(29 * MM, MM),
            Point::new(29 * MM, 19 * MM),
            Point::new(MM, 19 * MM),
        ])
        .unwrap();
        d.edit_board("Add pour", None, |b| {
            b.zones.push(Zone {
                id: Id(9_000),
                net: Some(NetId(2)),
                layer: Layer::FCu,
                outline,
                clearance: 300_000,
                min_width: 200_000,
                thermal: Thermal::default(),
                priority: 0,
                filled: vec![],
            });
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn an_edit_fills_the_pours_again_quietly_and_a_board_that_was_only_opened_is_left_alone() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        assert!(d.fill_wanted(true).is_none(), "opening fills nothing");
        add_pour(d);
        assert!(
            d.fill_wanted(false).is_none(),
            "off: nothing runs by itself"
        );
        let (board, rev) = d.fill_wanted(true).unwrap();
        assert!(d.fill_wanted(true).is_none(), "one at a time");
        let filled = fill_board(&board).unwrap();
        assert_eq!(d.fill_done(rev, Ok(filled)), Ok(FillOutcome::Quiet));
        assert!(!d.circuit.board.as_ref().unwrap().zones[0].filled.is_empty());
        assert_eq!(
            d.board_history.undo_label(),
            Some("Add pour"),
            "a derived fill is no step to undo"
        );
        assert_eq!(d.fill_rev, d.rev);
        assert!(d.fill_wanted(true).is_none(), "filled: nothing more to do");
        assert_ne!(
            d.drc_rev, d.rev,
            "the new fill is checked by the rules again"
        );

        // An edit while a fill runs: the stale result is dropped without a message and the
        // edit's own fill follows.
        d.edit_board("Move", None, |b| {
            edit::move_footprint(b, b.footprints[0].id, Point::new(6 * MM, 10 * MM))
        })
        .unwrap();
        let (board, rev) = d.fill_wanted(true).unwrap();
        let filled = fill_board(&board).unwrap();
        d.edit_board("Move again", None, |b| {
            edit::move_footprint(b, b.footprints[0].id, Point::new(7 * MM, 10 * MM))
        })
        .unwrap();
        assert_eq!(d.fill_done(rev, Ok(filled)), Ok(FillOutcome::Quiet));
        assert!(
            d.fill_wanted(true).is_some(),
            "the newer edit is filled next"
        );
    }

    #[test]
    fn a_fill_an_edit_started_that_fails_is_not_tried_again_for_the_same_board() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        add_pour(d);
        let (_, rev) = d.fill_wanted(true).unwrap();
        assert!(d.fill_done(rev, Err("boom".into())).is_err());
        assert!(d.fill_wanted(true).is_none(), "no retry loop");
    }

    #[test]
    fn a_world_point_is_a_board_point_with_y_flipped_and_junk_is_refused() {
        assert_eq!(
            to_board((1.5, -2.0)),
            Some(Point::new(1_500_000, 2_000_000))
        );
        assert_eq!(to_board((f32::NAN, 0.0)), None);
        assert_eq!(to_board((1e9, 0.0)), None);
    }

    #[test]
    fn a_whole_drag_is_one_step_that_undo_and_redo_carry_exactly() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let before = board(d);
        d.start_drag(1, (14.0, -8.73));
        assert!(d.drag_to((18.0, -10.0)).unwrap());
        assert!(d.drag_to((21.03, -13.02)).unwrap());
        d.end_board_gesture();
        let moved = board(d);
        // Snapped to the 0.1 mm grid, however the pointer wandered on the way.
        assert_eq!(moved.footprints[1].position, Point::new(21 * MM, 13 * MM));
        assert_eq!(d.undo_board().as_deref(), Some("Move footprint"));
        assert_eq!(board(d), before);
        assert!(d.undo_board().is_none(), "the drag was a single step");
        assert_eq!(d.redo_board().as_deref(), Some("Move footprint"));
        assert_eq!(board(d), moved);
        assert!(d.dirty());
    }

    #[test]
    fn a_drag_off_the_board_or_a_junk_point_changes_nothing() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let before = board(d);
        d.start_drag(1, (14.0, -8.73));
        assert_eq!(d.drag_to((f32::NAN, 0.0)), Ok(false));
        assert_eq!(d.drag_to((1e12, 0.0)), Ok(false));
        d.end_board_gesture();
        assert_eq!(board(d), before);
        assert!(!d.can_undo_board());
        assert!(!d.dirty());
    }

    #[test]
    fn turning_and_deleting_need_something_picked_and_say_so() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        assert!(d.rotate_picked(true).is_err());
        assert!(d.delete_picked().is_err());
        assert!(!d.can_undo_board());
        // R1's pad 1.
        d.pick_at((13.0, -8.73), 100_000);
        assert_eq!(d.pcb.footprint, Some(1));
        d.rotate_picked(true).unwrap();
        assert_eq!(board(d).footprints[1].rotation, 90_000);
        d.rotate_picked(false).unwrap();
        assert_eq!(board(d).footprints[1].rotation, 0);
        d.delete_picked().unwrap();
        assert_eq!(board(d).footprints.len(), 2);
        assert!(d.pcb.footprint.is_none());
        assert!(d.undo_board().is_some());
        assert_eq!(board(d).footprints.len(), 3);
    }

    #[test]
    fn a_track_is_picked_by_its_middle_and_deleted_and_brought_back_by_undo() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let before = board(d);
        assert!(d.pick_at((9.0, -8.73), 100_000));
        assert!(matches!(d.pcb.picked, Some(Target::Track(_))));
        d.delete_picked().unwrap();
        assert_eq!(board(d).tracks.len(), before.tracks.len() - 1);
        assert!(d.pcb.picked.is_none());
        d.undo_board();
        assert_eq!(board(d), before);
    }

    #[test]
    fn routing_from_a_pad_lays_tracks_on_its_net_as_one_step() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let before = board(d);
        d.set_board_tool(BoardTool::Route);
        assert_eq!(
            d.route_press((15.0, -8.73), 100_000),
            Ok(RouteStep::Started)
        );
        let net = d.pcb.route.unwrap().net;
        assert!(net.is_some());
        assert_eq!(d.route_press((15.0, -15.02), 100_000), Ok(RouteStep::Laid));
        assert_eq!(d.route_press((20.0, -15.0), 100_000), Ok(RouteStep::Laid));
        d.finish_route();
        let after = board(d);
        assert!(after.tracks.len() >= before.tracks.len() + 2);
        for t in &after.tracks[before.tracks.len()..] {
            assert_eq!(t.net, net);
            assert_eq!(t.layer, Layer::FCu);
        }
        assert!(d.pcb.route.is_none());
        assert!(d.undo_board().is_some());
        assert_eq!(board(d), before, "the whole track is one step");
    }

    #[test]
    fn walkaround_routing_waits_for_the_search_and_lays_what_it_found_as_one_step() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let before = board(d);
        d.set_board_tool(BoardTool::Route);
        assert!(d.toggle_walk());
        assert_eq!(
            d.route_press((15.0, -8.73), 100_000),
            Ok(RouteStep::Started)
        );
        let end = (20.0, -15.0);
        // The pointer asks for a search, and a click before it is back is told to wait.
        d.walk_hover(end, 100_000);
        assert!(d.route_preview(end, 100_000).is_none());
        assert!(d.route_press(end, 100_000).is_err());
        assert!(d
            .pcb
            .route
            .is_some_and(|r| r.tail != Point::new(20_000_000, 15_000_000)));
        let (b, key) = d.walk_wanted().expect("a search is wanted");
        assert!(d.walk_wanted().is_none(), "one search at a time");
        d.walk_done(key, walk_route(&b, &key));
        d.walk_hover(end, 100_000);
        assert!(d.pcb.walk_want.is_none(), "the answer is known");
        let (points, _) = d.route_preview(end, 100_000).expect("a preview");
        assert!(points.len() >= 2);
        assert_eq!(d.route_press(end, 100_000), Ok(RouteStep::Laid));
        d.finish_route();
        let after = board(d);
        assert!(after.tracks.len() > before.tracks.len());
        let clearance = |b: &Board| {
            let r = drc::run_drc(b, &b.design_rules()).unwrap();
            [
                drc::ViolationCode::ShortCircuit,
                drc::ViolationCode::ClearanceTrackTrack,
                drc::ViolationCode::ClearanceTrackPad,
                drc::ViolationCode::ClearanceTrackVia,
            ]
            .iter()
            .map(|c| r.count(*c))
            .sum::<usize>()
        };
        assert_eq!(
            clearance(&after),
            clearance(&before),
            "no new clearance problem"
        );
        assert!(d.undo_board().is_some());
        assert_eq!(board(d), before, "the whole track is one step");
    }

    /// A board with a wall of GND tracks across it at x = 25 mm, a gap from y = 24.4 to 25.6 mm in
    /// it, a track of net B running through the gap, and a short stub of net A to start from.
    fn channel_board() -> Board {
        use circuito_pcb::board::{Net, NetId, Outline, DEFAULT_CLASS};
        let mut b = Board::new("shove", 2).expect("a board");
        b.outline = Some(Outline::rectangle(0, 0, 50_000_000, 50_000_000));
        for (i, n) in ["A", "B", "GND"].iter().enumerate() {
            b.nets.push(Net {
                id: NetId(u32::try_from(i).unwrap_or(0) + 1),
                name: (*n).to_owned(),
                class: DEFAULT_CLASS.to_owned(),
            });
        }
        let mm = 1_000_000;
        for (net, a, z) in [
            (3, (25 * mm, 600_000), (25 * mm, 24_400_000)),
            (3, (25 * mm, 25_600_000), (25 * mm, 49_400_000)),
            (2, (15 * mm, 25 * mm), (35 * mm, 25 * mm)),
            (1, (5 * mm, 25 * mm), (5 * mm + 400_000, 25 * mm)),
        ] {
            edit::add_route(
                &mut b,
                Some(circuito_pcb::board::NetId(net)),
                Layer::FCu,
                200_000,
                &[Point::new(a.0, a.1), Point::new(z.0, z.1)],
            )
            .expect("a track");
        }
        b
    }

    #[test]
    fn shove_moves_the_track_in_the_way_and_lays_both_as_one_step() {
        let mut ws = Workspace::new(None);
        ws.open(Circuit::from_board(channel_board()));
        let d = ws.active_mut().unwrap();
        let before = board(d);
        d.set_board_tool(BoardTool::Route);
        assert!(d.toggle_walk());
        assert_eq!(d.route_press((5.0, -25.0), 100_000), Ok(RouteStep::Started));
        let end = (45.0, -25.0);
        let search = |d: &mut crate::workspace::Open| {
            d.walk_hover(end, 100_000);
            let (b, key) = d.walk_wanted().expect("a search is wanted");
            d.walk_done(key, walk_route(&b, &key));
        };
        // Round the copper alone there is no way: the wall has one gap and B is in it.
        search(d);
        assert!(d.route_preview(end, 100_000).is_none());
        assert!(d.route_press(end, 100_000).is_err());
        // With the shove on, B is laid again and the new track passes.
        assert!(d.toggle_shove());
        search(d);
        let (points, _) = d.route_preview(end, 100_000).expect("a preview");
        assert!(points.len() >= 2);
        assert_eq!(d.route_moves(end, 100_000).len(), 1, "B moves aside");
        assert_eq!(d.route_press(end, 100_000), Ok(RouteStep::Laid));
        d.finish_route();
        let after = board(d);
        let clean = |b: &Board| {
            let r = drc::run_drc(b, &b.design_rules()).unwrap();
            [
                drc::ViolationCode::ShortCircuit,
                drc::ViolationCode::ClearanceTrackTrack,
            ]
            .iter()
            .map(|c| r.count(*c))
            .sum::<usize>()
        };
        assert_eq!(clean(&after), clean(&before), "no new clearance problem");
        assert!(d.undo_board().is_some());
        assert_eq!(
            board(d),
            before,
            "the new track and the moved one are one step"
        );
        // Turning it off forgets the answer.
        assert!(!d.toggle_shove());
        assert!(d.pcb.walk_found.is_none());
    }

    #[test]
    fn walkaround_goes_at_45_degrees_unless_told_otherwise() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        d.set_board_tool(BoardTool::Route);
        d.toggle_walk();
        assert_eq!(
            d.route_press((15.0, -8.73), 100_000),
            Ok(RouteStep::Started)
        );
        let end = (24.0, -13.0);
        let found = |d: &mut crate::workspace::Open| {
            d.walk_hover(end, 100_000);
            let (b, key) = d.walk_wanted().expect("a search is wanted");
            let path = walk_route(&b, &key);
            d.walk_done(key, path.clone());
            path.unwrap().path
        };
        let at_45 = found(d);
        assert!(circuito_pcb::walkaround::is_octilinear(&at_45), "{at_45:?}");
        assert!(d.toggle_walk_angle());
        let any = found(d);
        assert!(!circuito_pcb::walkaround::is_octilinear(&any), "{any:?}");
        assert!(!d.toggle_walk_angle());
        assert!(
            d.pcb.walk_found.is_none(),
            "the answer of the other mode is forgotten"
        );
    }

    #[test]
    fn walkaround_off_asks_for_nothing_and_switching_it_forgets_the_answer() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        d.set_board_tool(BoardTool::Route);
        assert_eq!(
            d.route_press((15.0, -8.73), 100_000),
            Ok(RouteStep::Started)
        );
        d.walk_hover((20.0, -15.0), 100_000);
        assert!(d.walk_wanted().is_none());
        assert!(d.toggle_walk());
        d.walk_hover((20.0, -15.0), 100_000);
        assert!(d.pcb.walk_want.is_some());
        assert!(!d.toggle_walk());
        assert!(d.pcb.walk_want.is_none() && d.pcb.walk_found.is_none());
    }

    #[test]
    fn a_track_cannot_start_on_nothing_or_end_on_another_net() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let before = board(d);
        assert!(d.route_press((30.0, -30.0), 100_000).is_err());
        assert!(d.pcb.route.is_none());
        d.route_press((15.0, -8.73), 100_000).unwrap();
        // J1's pin 1 is on VCC, and the track going is SIG.
        let err = d.route_press((5.0, -8.73), 100_000).unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(board(d), before);
        assert!(!d.can_undo_board());
    }

    #[test]
    fn a_via_changes_layer_and_what_follows_is_laid_on_the_other_side() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let vias = board(d).vias.len();
        assert!(d.route_via().is_err(), "no track is going");
        d.route_press((15.0, -8.73), 100_000).unwrap();
        d.route_press((15.0, -14.0), 100_000).unwrap();
        assert_eq!(d.route_via(), Ok(Layer::BCu));
        assert_eq!(d.pcb.layer, Layer::BCu);
        d.route_press((20.0, -14.0), 100_000).unwrap();
        d.finish_route();
        let after = board(d);
        assert_eq!(after.vias.len(), vias + 1);
        assert_eq!(after.tracks.last().unwrap().layer, Layer::BCu);
        assert!(d.undo_board().is_some());
        assert_eq!(board(d).vias.len(), vias);
    }

    #[test]
    fn the_rules_check_of_an_old_board_does_not_count_and_another_is_asked_for() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        assert!(d.drc_wanted().is_none(), "a board just opened is checked");
        d.start_drag(1, (14.0, -8.73));
        d.drag_to((20.0, -12.0)).unwrap();
        let (_, first) = d.drc_wanted().unwrap();
        assert!(d.drc_wanted().is_none(), "one at a time");
        d.drag_to((22.0, -12.0)).unwrap();
        // The answer for the older board arrives: it is dropped.
        d.drc_done(first, None);
        assert_ne!(d.drc_rev, d.rev);
        let (board, second) = d.drc_wanted().unwrap();
        assert_eq!(second, d.rev);
        let (report, _) = crate::document::check_board(&board);
        d.drc_done(second, report);
        assert_eq!(d.drc_rev, d.rev);
        assert!(d.circuit.drc.is_some());
        assert!(d.drc_wanted().is_none());
    }

    #[test]
    fn air_wires_follow_the_copper_when_a_track_goes() {
        let mut ws = ws();
        let d = ws.active_mut().unwrap();
        let open = d.airwires.len();
        d.pick_at((9.0, -8.73), 100_000);
        d.delete_picked().unwrap();
        assert!(d.airwires.len() > open, "VCC lost its track");
        d.undo_board();
        assert_eq!(d.airwires.len(), open);
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;
    use crate::document::Circuit;
    use crate::workspace::Workspace;

    fn open() -> Workspace {
        let mut ws = Workspace::new(None);
        ws.open(Circuit::sample_board().unwrap());
        ws
    }

    #[test]
    fn placing_picks_the_part_and_undo_takes_it_back() {
        let mut ws = open();
        let d = ws.active_mut().unwrap();
        let before = d.circuit.board.clone().unwrap();
        d.pcb.package = "SOT-23".into();
        d.set_board_tool(BoardTool::Place);
        d.place_press((10.04, -5.02)).unwrap();
        let after = d.circuit.board.clone().unwrap();
        assert_eq!(after.footprints.len(), before.footprints.len() + 1);
        let fp = after.footprints.last().unwrap();
        assert_eq!(fp.package, "SOT-23");
        assert_eq!(fp.reference, "Q1");
        // Snapped to the 0.1 mm grid.
        assert_eq!((fp.position.x, fp.position.y), (10_000_000, 5_000_000));
        assert_eq!(d.pcb.footprint, Some(after.footprints.len() - 1));
        assert!(d.undo_board().is_some());
        assert_eq!(d.circuit.board.clone().unwrap(), before);
        assert!(d.place_press((f32::NAN, 0.0)).is_err());
    }

    #[test]
    fn panel_actions_connect_pads_and_make_nets() {
        let mut ws = open();
        let d = ws.active_mut().unwrap();
        d.pcb.package = "R_0805".into();
        d.place_press((10.0, -5.0)).unwrap();
        let board = d.circuit.board.clone().unwrap();
        let fp = board.footprints.last().unwrap();
        let (fid, pad) = (fp.id, fp.pads[0].id);
        assert_eq!(d.apply_board(BoardAction::NewNet("CLK".into())), Ok(true));
        let net = d
            .circuit
            .board
            .as_ref()
            .unwrap()
            .nets
            .iter()
            .find(|n| n.name == "CLK")
            .unwrap()
            .id;
        assert_eq!(
            d.apply_board(BoardAction::PadNet {
                footprint: fid,
                pad,
                net: Some(net)
            }),
            Ok(true)
        );
        let now = d.circuit.board.clone().unwrap();
        assert_eq!(now.footprints.last().unwrap().pads[0].net, Some(net));
        // The same name again changes nothing and leaves no step.
        assert_eq!(d.apply_board(BoardAction::NewNet("CLK".into())), Ok(false));
        assert!(d
            .apply_board(BoardAction::Fields {
                footprint: fid,
                reference: "R1".into(),
                value: "1k".into()
            })
            .is_err());
        assert_eq!(d.circuit.board.clone().unwrap(), now);
    }

    #[test]
    fn a_fix_and_a_rules_change_are_steps_that_undo_takes_back() {
        use circuito_pcb::drc::fix::Fix;
        let board = |d: &Open| (**d.circuit.board.as_ref().unwrap()).clone();
        let mut ws = open();
        let d = ws.active_mut().unwrap();
        let before = board(d);
        // a fix for a track that is not there is refused and leaves nothing to undo
        assert!(d
            .apply_board(BoardAction::Fix(Fix::DeleteTrack {
                track: circuito_pcb::board::Id(999_999)
            }))
            .is_err());
        assert_eq!(board(d), before);
        // a board's own rules are one step; the same rules again are none
        let mut rules = before.design_rules();
        rules.min_track_width = 123_000;
        let ask = BoardAction::SetRules(Some(Box::new(rules.clone())));
        assert_eq!(d.apply_board(ask.clone()), Ok(true));
        assert_eq!(board(d).rules.as_ref(), Some(&rules));
        assert_eq!(d.apply_board(ask), Ok(false));
        assert_eq!(d.apply_board(BoardAction::SetRules(None)), Ok(true));
        assert!(board(d).rules.is_none());
        assert!(d.undo_board().is_some());
        assert_eq!(board(d).rules.as_ref(), Some(&rules));
        assert!(d.undo_board().is_some());
        assert_eq!(board(d), before);
    }
}
