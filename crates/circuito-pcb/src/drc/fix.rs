// SPDX-License-Identifier: MIT OR Apache-2.0
//! Suggested fixes for the findings of the design rules check, and applying them.
//!
//! A fix is a small, checked edit that is meant to make one finding go away: widen a track, grow a
//! via, delete a stub, lay a track again round the copper in its way, or lower the rule to what the
//! board measures. [`suggest`] lists them for a finding; [`apply`] makes one and refuses it when it
//! would leave the board with more findings than it had, so a fix never trades one problem for
//! another. Lowering a rule is the only fix that loosens the checks; it says so
//! ([`Fix::weakens_rules`]) and is always the last one offered.

use crate::board::{Board, Id, TrackGeom};
use crate::drc::{run_drc, ObjKind, Rules, Violation, ViolationCode};
use crate::edit::{self, Target};
use crate::error::{PcbError, Result};
use crate::units::Nm;
use crate::walkaround::{is_octilinear, walkaround, Angles, WalkOptions, WalkRequest};

/// One edit that is meant to clear a finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Make a track wider.
    WidenTrack { track: Id, to: Nm },
    /// Make a via's pad larger (the drill stays).
    GrowVia { via: Id, to: Nm },
    /// Delete a track that leads nowhere.
    DeleteTrack { track: Id },
    /// Lay a straight track again, with the same ends, round the copper in its way.
    Reroute { track: Id },
    /// Lower the board's own rule to the value the board measures.
    RelaxRule { code: ViolationCode, to: Nm },
}

impl Fix {
    /// Whether the fix loosens the rules the board is checked against instead of changing copper.
    #[must_use]
    pub fn weakens_rules(&self) -> bool {
        matches!(self, Fix::RelaxRule { .. })
    }
}

/// The fixes that could clear `v`, the ones that change copper first. Nothing is changed.
#[must_use]
pub fn suggest(board: &Board, v: &Violation) -> Vec<Fix> {
    let tracks: Vec<Id> = v
        .objects
        .iter()
        .filter(|o| o.kind == ObjKind::Track)
        .map(|o| o.id)
        .collect();
    let vias: Vec<Id> = v
        .objects
        .iter()
        .filter(|o| o.kind == ObjKind::Via)
        .map(|o| o.id)
        .collect();
    let mut out = Vec::new();
    match v.code {
        ViolationCode::TrackWidth => {
            if let Some(req) = v.required {
                out.extend(
                    tracks
                        .iter()
                        .map(|&track| Fix::WidenTrack { track, to: req }),
                );
            }
        }
        ViolationCode::ViaDiameter => {
            if let Some(req) = v.required {
                out.extend(vias.iter().map(|&via| Fix::GrowVia { via, to: req }));
            }
        }
        ViolationCode::ViaAnnularRing => {
            if let Some(req) = v.required {
                for via in vias.iter().copied() {
                    if let Some(x) = board.vias.iter().find(|x| x.id == via) {
                        out.push(Fix::GrowVia {
                            via,
                            to: x.drill.saturating_add(req.saturating_mul(2)),
                        });
                    }
                }
            }
        }
        ViolationCode::TrackDangling => {
            out.extend(tracks.iter().map(|&track| Fix::DeleteTrack { track }));
        }
        ViolationCode::ClearanceTrackTrack
        | ViolationCode::ClearanceTrackPad
        | ViolationCode::ClearanceTrackVia
        | ViolationCode::ShortCircuit
        | ViolationCode::EdgeClearance
        | ViolationCode::KeepoutTrack => {
            for track in tracks.iter().copied() {
                let straight = board
                    .tracks
                    .iter()
                    .any(|t| t.id == track && matches!(t.geom, TrackGeom::Segment { .. }));
                if straight {
                    out.push(Fix::Reroute { track });
                }
            }
        }
        _ => {}
    }
    if let (Some(measured), Some(required)) = (v.measured, v.required) {
        if measured > 0 && measured < required && rule_field(&mut Rules::default(), v.code, 0) {
            out.push(Fix::RelaxRule {
                code: v.code,
                to: measured,
            });
        }
    }
    out
}

/// Sets the number a rule checks against, when the finding's code is a plain size or distance.
fn rule_field(rules: &mut Rules, code: ViolationCode, to: Nm) -> bool {
    use ViolationCode as C;
    let slot = match code {
        C::TrackWidth => &mut rules.min_track_width,
        C::ClearanceTrackTrack => &mut rules.clearance.track_track,
        C::ClearanceTrackPad => &mut rules.clearance.track_pad,
        C::ClearanceTrackVia => &mut rules.clearance.track_via,
        C::ClearancePadPad => &mut rules.clearance.pad_pad,
        C::ClearancePadVia => &mut rules.clearance.pad_via,
        C::ClearanceViaVia => &mut rules.clearance.via_via,
        C::ClearanceZoneCopper => &mut rules.clearance.zone_copper,
        C::ViaDiameter => &mut rules.min_via_diameter,
        C::ViaAnnularRing | C::PadAnnularRing => &mut rules.min_annular_ring,
        C::DrillMin => &mut rules.min_drill,
        C::HoleToHole => &mut rules.hole_to_hole,
        C::SilkOverPad => &mut rules.silk_to_pad,
        C::SilkWidth => &mut rules.min_silk_width,
        C::MaskSliver => &mut rules.min_mask_web,
        C::EdgeClearance => &mut rules.copper_to_edge,
        _ => return false,
    };
    *slot = to;
    true
}

/// Makes `fix` on `board`. The board is changed completely or not at all, and a fix that would
/// leave more findings than the board has now is refused (except lowering a rule, which leaves
/// fewer by definition).
///
/// # Errors
/// The object the fix names is gone or is not what the fix expects, the edit is not valid, no way
/// round exists for a reroute, or the result has more findings than the board had.
pub fn apply(board: &mut Board, fix: &Fix) -> Result<()> {
    let rules = board.design_rules();
    let before = run_drc(board, &rules)?.violations.len();
    let mut trial = board.clone();
    match fix {
        Fix::WidenTrack { track, to } => {
            let t = trial
                .tracks
                .iter_mut()
                .find(|t| t.id == *track)
                .ok_or_else(|| PcbError::Invalid(format!("there is no track {}", track.0)))?;
            if *to <= t.width {
                return Err(PcbError::Invalid(
                    "the track is already at least that wide".into(),
                ));
            }
            t.width = *to;
        }
        Fix::GrowVia { via, to } => {
            let v = trial
                .vias
                .iter_mut()
                .find(|v| v.id == *via)
                .ok_or_else(|| PcbError::Invalid(format!("there is no via {}", via.0)))?;
            if *to <= v.diameter {
                return Err(PcbError::Invalid(
                    "the via is already at least that large".into(),
                ));
            }
            v.diameter = *to;
        }
        Fix::DeleteTrack { track } => edit::remove(&mut trial, Target::Track(*track))?,
        Fix::Reroute { track } => reroute(&mut trial, &rules, *track)?,
        Fix::RelaxRule { code, to } => {
            let mut r = rules.clone();
            if !rule_field(&mut r, *code, *to) {
                return Err(PcbError::Invalid(format!(
                    "{} is not a rule with a number to lower",
                    code.as_str()
                )));
            }
            trial.rules = Some(r);
        }
    }
    trial.validate()?;
    let after_rules = trial.design_rules();
    let after = run_drc(&trial, &after_rules)?.violations.len();
    if !fix.weakens_rules() && after > before {
        return Err(PcbError::Invalid(format!(
            "the fix would leave {after} findings where the board has {before}"
        )));
    }
    *board = trial;
    Ok(())
}

fn reroute(board: &mut Board, rules: &Rules, id: Id) -> Result<()> {
    let old = board
        .tracks
        .iter()
        .find(|t| t.id == id)
        .cloned()
        .ok_or_else(|| PcbError::Invalid(format!("there is no track {}", id.0)))?;
    let TrackGeom::Segment { start, end } = old.geom else {
        return Err(PcbError::Invalid(
            "only a straight track can be laid again".into(),
        ));
    };
    edit::remove(board, Target::Track(id))?;
    let req = WalkRequest {
        net: old.net,
        layer: old.layer,
        width: old.width,
        from: start,
        to: end,
    };
    let opts = WalkOptions {
        angles: if is_octilinear(&[start, end]) {
            Angles::Octilinear
        } else {
            Angles::Any
        },
        ..WalkOptions::default()
    };
    let path = walkaround(board, rules, &req, &opts)?;
    edit::add_route(board, old.net, old.layer, old.width, &path)?;
    Ok(())
}
