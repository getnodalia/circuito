// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shove: lay a track by moving the straight tracks of other nets that are in its way.
//!
//! [`walkaround`] never moves anything, so it fails when other nets' tracks fill the gap the new
//! track needs. Here those tracks are *soft*: when the plain walkaround finds no way, the soft
//! tracks near the straight line from the start to the end are lifted, the new track is laid with
//! the rest of the board as the obstacle, and each lifted track is laid again between its own two
//! ends, going round what is there now (the new track included). The result is rejected unless the
//! rules check finds nothing wrong with any of the tracks it laid.
//!
//! This is rip-up and re-route of a few tracks, not push-and-shove in the sense of a router that
//! pushes a bundle along as the cursor moves. What it does not do: move vias, pads, arcs or a
//! track that crosses the new one's way end to end (a track cannot be pushed out of a crossing);
//! choose the cheapest set of tracks to move; or keep a moved track's ends anywhere but where they
//! were (they do stay, since each is laid between its own ends). It does cascade, in rounds: when
//! a lifted track cannot be laid again, the straight tracks near *its* line are lifted too and
//! the attempt starts over, up to [`MAX_ROUNDS`] times and [`MAX_SOFT`] tracks in all. It only
//! runs when the plain walkaround has failed.

use crate::board::{Board, Id, Track, TrackGeom};
use crate::drc::{run_drc, Rules, Severity};
use crate::error::{PcbError, Result};
use crate::geom::dist::segment_segment_dist2;
use crate::geom::Point;
use crate::walkaround::{walkaround, WalkOptions, WalkRequest};

/// The most tracks one shove may lift, all rounds together.
pub const MAX_SOFT: usize = 10;

/// How many times the set of lifted tracks may grow when one of them cannot be laid again.
pub const MAX_ROUNDS: usize = 3;

/// The most tracks one round adds to the set.
const PER_ROUND: usize = 4;

/// A moved track may be this many times as long as it was, plus a millimetre.
const MAX_STRETCH: f64 = 3.0;

/// Length of a polyline in nm.
fn length(path: &[Point]) -> f64 {
    path.windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .map(|(a, b)| (a.dist2(b) as f64).sqrt())
        .sum()
}

/// A track that was laid again: the track `id` is replaced by a run along `path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relaid {
    pub id: Id,
    pub path: Vec<Point>,
}

/// What a shove did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shove {
    /// The corner points of the new track.
    pub path: Vec<Point>,
    /// The tracks that were moved, empty when the plain walkaround found a way.
    pub relaid: Vec<Relaid>,
}

/// Lay a track from `req.from` to `req.to`, moving other nets' straight tracks if the walkaround
/// alone finds no way. See the module documentation for what that means and does not mean.
///
/// # Errors
/// The request is invalid, or neither the walkaround nor the shove found a way that passes the
/// rules check; the message of the walkaround's own failure is kept.
pub fn shove(board: &Board, rules: &Rules, req: &WalkRequest, opts: &WalkOptions) -> Result<Shove> {
    shove_rounds(board, rules, req, opts, MAX_ROUNDS)
}

/// [`shove`] with the number of cascade rounds chosen (`0`: the tracks near the new one are the
/// only ones that may move).
///
/// # Errors
/// As [`shove`].
pub fn shove_rounds(
    board: &Board,
    rules: &Rules,
    req: &WalkRequest,
    opts: &WalkOptions,
    rounds: usize,
) -> Result<Shove> {
    let first = match walkaround(board, rules, req, opts) {
        Ok(path) => {
            return Ok(Shove {
                path,
                relaid: Vec::new(),
            })
        }
        Err(e) => e,
    };
    // Only a "no way" is worth a shove; a bad request or an end that is not free is not.
    let mut soft = soft_tracks(board, rules, req, &[], MAX_SOFT.min(PER_ROUND + 2), 0);
    if soft.is_empty() {
        return Err(first);
    }
    let mut round = 0;
    loop {
        let failed = match attempt(board, rules, req, opts, &soft) {
            Ok(done) => return Ok(done),
            Err(f) => f,
        };
        // The track that could not be laid again may be in the way of others: lift those too.
        let more = match (&failed.again, round < rounds && soft.len() < MAX_SOFT) {
            (Some(again), true) => soft_tracks(
                board,
                rules,
                again,
                &soft,
                PER_ROUND.min(MAX_SOFT - soft.len()),
                // A track that has to move over needs a lane beside the one it was in.
                again.width.saturating_add(rules.clearance.track_track),
            ),
            _ => Vec::new(),
        };
        if more.is_empty() {
            return Err(PcbError::Invalid(format!(
                "{first}; moving {} track(s) did not help either: {}",
                soft.len(),
                failed.error
            )));
        }
        soft.extend(more);
        round += 1;
    }
}

/// A shove attempt that failed, and the lifted track whose laying again was the failure.
struct Failed {
    error: PcbError,
    again: Option<WalkRequest>,
}

impl From<PcbError> for Failed {
    fn from(error: PcbError) -> Self {
        Self { error, again: None }
    }
}

/// Apply a shove to `board`: the moved tracks are replaced and the new track is added. Returns the
/// ids of the new track's pieces. The board is left as it was when anything is refused.
///
/// # Errors
/// A track to move is not on the board, or a piece is refused by the board's checks.
pub fn apply(board: &mut Board, req: &WalkRequest, result: &Shove) -> Result<Vec<Id>> {
    let mut trial = board.clone();
    for r in &result.relaid {
        let Some(old) = trial.tracks.iter().find(|t| t.id == r.id).cloned() else {
            return Err(PcbError::Invalid(format!(
                "track {} is no longer on the board",
                r.id.0
            )));
        };
        trial.tracks.retain(|t| t.id != r.id);
        crate::edit::add_route(&mut trial, old.net, old.layer, old.width, &r.path)?;
    }
    let ids = crate::edit::add_route(&mut trial, req.net, req.layer, req.width, &result.path)?;
    *board = trial;
    Ok(ids)
}

/// The straight tracks of other nets on the layer that come within reach of the straight line
/// from the start to the end (plus `spare` of room to move over), nearest first, at most `most`,
/// leaving out the ones in `skip`.
fn soft_tracks(
    board: &Board,
    rules: &Rules,
    req: &WalkRequest,
    skip: &[Id],
    most: usize,
    spare: i64,
) -> Vec<Id> {
    let mut found: Vec<(u128, Id)> = Vec::new();
    for t in &board.tracks {
        let TrackGeom::Segment { start, end } = t.geom else {
            continue;
        };
        if skip.contains(&t.id) || t.layer != req.layer || (req.net.is_some() && t.net == req.net) {
            continue;
        }
        let reach = rules
            .clearance
            .track_track
            .saturating_add(req.width / 2 + t.width / 2)
            .saturating_add(spare)
            .saturating_add(1);
        let d = segment_segment_dist2(req.from, req.to, start, end).floor_double_dist();
        if d < (reach as u128).saturating_mul(2) {
            found.push((d, t.id));
        }
    }
    found.sort();
    found.truncate(most);
    found.into_iter().map(|(_, id)| id).collect()
}

fn attempt(
    board: &Board,
    rules: &Rules,
    req: &WalkRequest,
    opts: &WalkOptions,
    soft: &[Id],
) -> std::result::Result<Shove, Failed> {
    let lifted: Vec<Track> = board
        .tracks
        .iter()
        .filter(|t| soft.contains(&t.id))
        .cloned()
        .collect();
    // The working board has the soft tracks replaced by a 1 nm stub at each end, so the places
    // they are joined to stay out of the way of the new track.
    let mut work = board.clone();
    work.tracks.retain(|t| !soft.contains(&t.id));
    for t in &lifted {
        let (a, b) = t.endpoints();
        for p in [a, b] {
            let id = work.next_id();
            work.tracks.push(Track {
                id,
                net: t.net,
                layer: t.layer,
                width: t.width,
                geom: TrackGeom::Segment {
                    start: p,
                    end: Point::new(p.x.saturating_add(1), p.y),
                },
            });
        }
    }
    let path = walkaround(&work, rules, req, opts)?;
    let mut result = Shove {
        path,
        relaid: Vec::new(),
    };
    // The stubs of each lifted track come off once it is laid again; the new track goes on first.
    crate::edit::add_route(&mut work, req.net, req.layer, req.width, &result.path)?;
    for t in &lifted {
        let (a, b) = t.endpoints();
        work.tracks.retain(|w| {
            !(w.net == t.net
                && w.width == t.width
                && matches!(w.geom, TrackGeom::Segment { start, end }
                    if end.y == start.y && end.x == start.x.saturating_add(1)
                        && (start == a || start == b)))
        });
        let again = WalkRequest {
            net: t.net,
            layer: t.layer,
            width: t.width,
            from: a,
            to: b,
        };
        let path = walkaround(&work, rules, &again, opts).map_err(|error| Failed {
            error,
            again: Some(again),
        })?;
        if length(&path) > MAX_STRETCH * length(&[a, b]) + 1_000_000.0 {
            return Err(Failed {
                error: PcbError::Invalid(
                    "a moved track would have to go a long way round (a track cannot be pushed out of a crossing)"
                        .into(),
                ),
                again: None,
            });
        }
        crate::edit::add_route(&mut work, t.net, t.layer, t.width, &path)?;
        // A lifted track that went back as it was (a wall that only had to be looked at) is not
        // a change.
        if path != [a, b] {
            result.relaid.push(Relaid { id: t.id, path });
        }
    }
    verify(board, rules, req, &result)?;
    Ok(result)
}

/// The rules check must find nothing new on the board with the shove applied.
fn verify(board: &Board, rules: &Rules, req: &WalkRequest, result: &Shove) -> Result<()> {
    let before = run_drc(board, rules)?;
    let mut after = board.clone();
    apply(&mut after, req, result)?;
    let now = run_drc(&after, rules)?;
    let fresh = |b: &Board, id: Id| !b.tracks.iter().any(|t| t.id == id);
    let new_ids: Vec<Id> = after
        .tracks
        .iter()
        .filter(|t| fresh(board, t.id))
        .map(|t| t.id)
        .collect();
    let bad: Vec<&str> = now
        .violations
        .iter()
        .filter(|v| v.severity == Severity::Error)
        .filter(|v| v.objects.iter().any(|o| new_ids.contains(&o.id)))
        .map(|v| v.message.as_str())
        .collect();
    if let Some(first) = bad.first() {
        return Err(PcbError::Invalid(format!(
            "the moved tracks would break a rule: {first}"
        )));
    }
    // Moving tracks must not add errors that touch nothing new either (a connection cut).
    let errors = |r: &crate::drc::DrcReport| {
        r.violations
            .iter()
            .filter(|v| v.severity == Severity::Error)
            .count()
    };
    if errors(&now) > errors(&before) {
        return Err(PcbError::Invalid(
            "the moved tracks would add rule violations".into(),
        ));
    }
    Ok(())
}
