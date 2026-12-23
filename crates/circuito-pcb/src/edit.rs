// SPDX-License-Identifier: MIT OR Apache-2.0
//! Editing a board: the small, checked steps an interactive editor is made of.
//!
//! Every function takes the board and one thing to change, validates what it was given (finite
//! sizes, coordinates in range, ids that exist, copper layers the board has) and either changes the
//! board completely or leaves it as it was and returns an error. Nothing here draws anything and
//! nothing runs the design rules: a front end calls [`crate::drc::run_drc`] after an edit.

use crate::board::{
    Board, Footprint, Id, Justify, Net, NetId, Track, TrackGeom, Via, ViaKind, DEFAULT_CLASS,
};
use crate::error::{PcbError, Result};
use crate::geom::point::Point;
use crate::geom::shape::Shape;
use crate::layer::Layer;
use crate::library;
use crate::transform::{pad_center, pad_copper_layers, pad_shape, rotate_point, Placement};
use crate::units::{check_coord, check_positive, Nm, MM};

/// Track width used when neither the net's class nor the board says otherwise: 0.25 mm.
pub const FALLBACK_TRACK_WIDTH: Nm = 250_000;
/// Via pad diameter used when the net's class does not say: 0.8 mm.
pub const FALLBACK_VIA_DIAMETER: Nm = 800_000;
/// Via drill used when the net's class does not say: 0.4 mm.
pub const FALLBACK_VIA_DRILL: Nm = 400_000;

/// Something on a board that can be picked, moved or deleted.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Footprint(Id),
    Track(Id),
    Via(Id),
}

fn footprint_mut(board: &mut Board, id: Id) -> Result<&mut Footprint> {
    board
        .footprints
        .iter_mut()
        .find(|f| f.id == id)
        .ok_or_else(|| PcbError::Invalid(format!("there is no footprint {}", id.0)))
}

/// Put footprint `id` with its origin at `to`. Its pads, drawing and text travel with it.
pub fn move_footprint(board: &mut Board, id: Id, to: Point) -> Result<()> {
    check_coord(to.x, "footprint position")?;
    check_coord(to.y, "footprint position")?;
    footprint_mut(board, id)?.position = to;
    Ok(())
}

/// Turn footprint `id` about its origin by `delta` millidegrees (counter-clockwise, Y up). The
/// angle stays in `0..360_000`, and its texts stay readable ([`keep_texts_readable`]).
pub fn rotate_footprint(board: &mut Board, id: Id, delta: i32) -> Result<()> {
    let fp = footprint_mut(board, id)?;
    let turned = i64::from(fp.rotation) + i64::from(delta);
    fp.rotation = i32::try_from(turned.rem_euclid(360_000))
        .map_err(|_| PcbError::Overflow("footprint rotation"))?;
    keep_texts_readable(fp)
}

/// Turn over, in the place it takes, each text of the footprint that would be read upside down:
/// what is printed on a board is read from below or from the right.
///
/// # Errors
/// A text is out of the range of coordinates.
pub fn keep_texts_readable(fp: &mut Footprint) -> Result<()> {
    let place = Placement {
        position: Point::ORIGIN,
        ..Placement::of(fp)
    };
    let turned = || PcbError::Overflow("text rotation");
    for t in &mut fp.texts {
        // Where the top of the letters points on the board, seen from the side it is printed on.
        let top = rotate_point(Point::new(0, MM), t.rotation).ok_or_else(turned)?;
        let seen = place.apply(top)?;
        let x = if place.mirror { -seen.x } else { seen.x };
        // The thousandth of a degree that an angle can be off by is not upside down.
        let level = MM / 10_000;
        if seen.y > level || (seen.y >= -level && x < 0) {
            continue;
        }
        // The anchor is on the base line: the letters turn about the middle of their height.
        let up = rotate_point(Point::new(0, t.height), t.rotation).ok_or_else(turned)?;
        t.position = t
            .position
            .checked_add(up.x, up.y)
            .ok_or(PcbError::Overflow("text position"))?;
        t.rotation = (t.rotation.rem_euclid(360_000) + 180_000) % 360_000;
        t.justify = match t.justify {
            Justify::Left => Justify::Right,
            Justify::Center => Justify::Center,
            Justify::Right => Justify::Left,
        };
    }
    Ok(())
}

/// Take `target` off the board. A footprint's own pads go with it; copper that was joined to them
/// stays, as it does in other editors.
pub fn remove(board: &mut Board, target: Target) -> Result<()> {
    let (before, after) = match target {
        Target::Footprint(id) => {
            let n = board.footprints.len();
            board.footprints.retain(|f| f.id != id);
            (n, board.footprints.len())
        }
        Target::Track(id) => {
            let n = board.tracks.len();
            board.tracks.retain(|t| t.id != id);
            (n, board.tracks.len())
        }
        Target::Via(id) => {
            let n = board.vias.len();
            board.vias.retain(|v| v.id != id);
            (n, board.vias.len())
        }
    };
    if before == after {
        return Err(PcbError::Invalid("there is nothing to delete there".into()));
    }
    Ok(())
}

fn check_copper(board: &Board, layer: Layer) -> Result<()> {
    if layer.copper_index(board.copper_layers).is_none() {
        return Err(PcbError::Invalid(format!(
            "the board has no copper layer {}",
            layer.name()
        )));
    }
    Ok(())
}

fn check_net(board: &Board, net: Option<NetId>) -> Result<()> {
    match net {
        Some(n) if board.net(n).is_none() => Err(PcbError::Invalid(format!("unknown net {}", n.0))),
        _ => Ok(()),
    }
}

/// One straight track from `a` to `b`. Returns its id.
pub fn add_track(
    board: &mut Board,
    net: Option<NetId>,
    layer: Layer,
    width: Nm,
    a: Point,
    b: Point,
) -> Result<Id> {
    check_positive(width, "track width")?;
    for p in [a, b] {
        check_coord(p.x, "track point")?;
        check_coord(p.y, "track point")?;
    }
    if a == b {
        return Err(PcbError::Invalid(
            "a track needs two different points".into(),
        ));
    }
    check_copper(board, layer)?;
    check_net(board, net)?;
    let id = board.next_id();
    board.tracks.push(Track {
        id,
        net,
        layer,
        width,
        geom: TrackGeom::Segment { start: a, end: b },
    });
    Ok(id)
}

/// A run of tracks along `points` (corners included). Repeated points are skipped. Returns the
/// ids in order, or an error and no change when the run has no segment or a segment is refused.
pub fn add_route(
    board: &mut Board,
    net: Option<NetId>,
    layer: Layer,
    width: Nm,
    points: &[Point],
) -> Result<Vec<Id>> {
    let mut trial = board.clone();
    let mut ids = Vec::new();
    for pair in points.windows(2) {
        let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        if a != b {
            ids.push(add_track(&mut trial, net, layer, width, *a, *b)?);
        }
    }
    if ids.is_empty() {
        return Err(PcbError::Invalid("the route has no length".into()));
    }
    *board = trial;
    Ok(ids)
}

/// A through via (front to back) at `at`.
pub fn add_via(
    board: &mut Board,
    net: Option<NetId>,
    at: Point,
    diameter: Nm,
    drill: Nm,
) -> Result<Id> {
    check_coord(at.x, "via position")?;
    check_coord(at.y, "via position")?;
    check_positive(diameter, "via diameter")?;
    check_positive(drill, "via drill")?;
    if drill >= diameter {
        return Err(PcbError::Invalid(
            "a via's drill must be smaller than its pad".into(),
        ));
    }
    if board.copper_layers < 2 {
        return Err(PcbError::Invalid(
            "a one-layer board has nowhere for a via to go".into(),
        ));
    }
    check_net(board, net)?;
    let id = board.next_id();
    board.vias.push(Via {
        id,
        net,
        position: at,
        diameter,
        drill,
        kind: ViaKind::Through,
        from: Layer::FCu,
        to: Layer::BCu,
        tented: true,
    });
    Ok(id)
}

/// The track width for `net`: its class's, else [`FALLBACK_TRACK_WIDTH`].
pub fn track_width_for(board: &Board, net: Option<NetId>) -> Nm {
    board
        .net_class(net)
        .and_then(|c| c.track_width)
        .filter(|w| *w > 0)
        .unwrap_or(FALLBACK_TRACK_WIDTH)
}

/// The via pad and drill for `net`: its class's, else the fallbacks.
pub fn via_size_for(board: &Board, net: Option<NetId>) -> (Nm, Nm) {
    let class = board.net_class(net);
    let diameter = class
        .and_then(|c| c.via_diameter)
        .filter(|d| *d > 0)
        .unwrap_or(FALLBACK_VIA_DIAMETER);
    let drill = class
        .and_then(|c| c.via_drill)
        .filter(|d| *d > 0 && *d < diameter)
        .unwrap_or_else(|| FALLBACK_VIA_DRILL.min(diameter - 1));
    (diameter, drill)
}

/// Round `p` to the nearest multiple of `grid` (ties away from zero). A grid of zero or less
/// leaves the point alone.
pub fn snap(p: Point, grid: Nm) -> Point {
    if grid <= 0 {
        return p;
    }
    let one = |v: Nm| -> Nm {
        let half = grid / 2;
        let shifted = if v >= 0 {
            v.saturating_add(half)
        } else {
            v.saturating_sub(half)
        };
        (shifted / grid).saturating_mul(grid)
    };
    Point::new(one(p.x), one(p.y))
}

/// What a point on the copper is: where a new track should start so it joins what is there, and
/// the net it joins.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub at: Point,
    pub net: Option<NetId>,
}

/// The copper of `layer` under `p` (give or take `slack` nm): a pad's centre, a via's centre, the
/// end of a track when `p` is near it, else `p` itself on a track. Pads win over vias and vias over
/// tracks, which is what is on top when you are about to route.
pub fn anchor_at(board: &Board, p: Point, layer: Layer, slack: Nm) -> Option<Anchor> {
    let probe = Shape::point(p, slack.max(1).saturating_mul(2));
    for fp in &board.footprints {
        for pad in &fp.pads {
            if !pad_copper_layers(fp, pad, board.copper_layers).contains(&layer) {
                continue;
            }
            let Ok(Some(shape)) = pad_shape(fp, pad, 0) else {
                continue;
            };
            if shape.touches(&probe) {
                if let Ok(at) = pad_center(fp, pad) {
                    return Some(Anchor { at, net: pad.net });
                }
            }
        }
    }
    for via in &board.vias {
        let spans = via.from.copper_index(board.copper_layers);
        let to = via.to.copper_index(board.copper_layers);
        let here = layer.copper_index(board.copper_layers);
        let inside = match (spans, to, here) {
            (Some(a), Some(b), Some(h)) => a.min(b) <= h && h <= a.max(b),
            _ => false,
        };
        if inside && Shape::point(via.position, via.diameter).touches(&probe) {
            return Some(Anchor {
                at: via.position,
                net: via.net,
            });
        }
    }
    for track in board.tracks.iter().rev() {
        if track.layer != layer {
            continue;
        }
        let TrackGeom::Segment { start, end } = &track.geom else {
            continue;
        };
        if Shape::segment(*start, *end, track.width).touches(&probe) {
            let reach = track.width / 2 + slack;
            let near = |q: Point| q.dist2(p) <= (reach as u128) * (reach as u128);
            let at = if near(*start) {
                *start
            } else if near(*end) {
                *end
            } else {
                p
            };
            return Some(Anchor { at, net: track.net });
        }
    }
    None
}

/// What is under `p` for picking: a via, else the footprint whose pad is there, else a track
/// of `layer`. `slack` is how far off still counts, in nm.
pub fn pick(board: &Board, p: Point, layer: Layer, slack: Nm) -> Option<Target> {
    let probe = Shape::point(p, slack.max(1).saturating_mul(2));
    for via in board.vias.iter().rev() {
        if Shape::point(via.position, via.diameter).touches(&probe) {
            return Some(Target::Via(via.id));
        }
    }
    let mut best: Option<(u128, Id)> = None;
    for fp in &board.footprints {
        let inside = fp
            .pads
            .iter()
            .any(|pad| matches!(pad_shape(fp, pad, 0), Ok(Some(s)) if s.touches(&probe)));
        if inside {
            let d = fp.position.dist2(p);
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, fp.id));
            }
        }
    }
    if let Some((_, id)) = best {
        return Some(Target::Footprint(id));
    }
    for track in board.tracks.iter().rev() {
        if track.layer != layer {
            continue;
        }
        if let TrackGeom::Segment { start, end } = &track.geom {
            if Shape::segment(*start, *end, track.width).touches(&probe) {
                return Some(Target::Track(track.id));
            }
        }
    }
    None
}

/// The first reference of the form `{prefix}{n}` that no footprint on the board has yet.
#[must_use]
pub fn next_reference(board: &Board, prefix: &str) -> String {
    let mut n = 1u32;
    loop {
        let candidate = format!("{prefix}{n}");
        if !board.footprints.iter().any(|f| f.reference == candidate) {
            return candidate;
        }
        n = n.saturating_add(1);
        if n == u32::MAX {
            return candidate;
        }
    }
}

/// Place a new footprint of library package `package` with its origin at `at`. It gets the next
/// free reference of its kind (`R3`), a typical value, and pads without nets. Returns its id.
///
/// # Errors
/// For a package the library does not have or a position out of range; nothing changes.
pub fn place_footprint(board: &mut Board, package: &str, at: Point) -> Result<Id> {
    check_coord(at.x, "footprint position")?;
    check_coord(at.y, "footprint position")?;
    let info = library::package(package)
        .ok_or_else(|| PcbError::Invalid(format!("there is no footprint named {package}")))?;
    let reference = next_reference(board, info.prefix);
    let value = match info.prefix {
        "R" => "10k",
        "C" => "100n",
        _ => "",
    };
    let fp = library::build(package, board.next_id().0, &reference, value, at)?;
    let id = fp.id;
    board.footprints.push(fp);
    Ok(id)
}

/// Add a net called `name` (trimmed) to the default class, or return the one that already has the
/// name. Returns its id.
///
/// # Errors
/// For an empty name or one longer than 64 characters.
pub fn add_net(board: &mut Board, name: &str) -> Result<NetId> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(PcbError::Invalid(
            "a net name is 1 to 64 characters without control characters".into(),
        ));
    }
    if let Some(n) = board.nets.iter().find(|n| n.name == name) {
        return Ok(n.id);
    }
    let id = NetId(
        board
            .nets
            .iter()
            .map(|n| n.id.0)
            .max()
            .unwrap_or(0)
            .saturating_add(1),
    );
    board.nets.push(Net {
        id,
        name: name.to_string(),
        class: DEFAULT_CLASS.to_string(),
    });
    Ok(id)
}

/// Connect pad `pad` of footprint `footprint` to `net` (or to none).
///
/// # Errors
/// For a footprint, pad or net that does not exist; nothing changes.
pub fn set_pad_net(board: &mut Board, footprint: Id, pad: Id, net: Option<NetId>) -> Result<()> {
    check_net(board, net)?;
    let fp = footprint_mut(board, footprint)?;
    let p = fp
        .pads
        .iter_mut()
        .find(|p| p.id == pad)
        .ok_or_else(|| PcbError::Invalid(format!("there is no pad {}", pad.0)))?;
    p.net = net;
    Ok(())
}

/// Change a footprint's reference and value. The reference must be new on the board.
///
/// # Errors
/// For an empty or repeated reference, or text that is too long; nothing changes.
pub fn set_footprint_fields(board: &mut Board, id: Id, reference: &str, value: &str) -> Result<()> {
    let (reference, value) = (reference.trim(), value.trim());
    if reference.is_empty() || reference.chars().count() > 32 || value.chars().count() > 64 {
        return Err(PcbError::Invalid(
            "a reference is 1 to 32 characters and a value at most 64".into(),
        ));
    }
    if reference.chars().any(char::is_control) || value.chars().any(char::is_control) {
        return Err(PcbError::Invalid(
            "text cannot hold control characters".into(),
        ));
    }
    if board
        .footprints
        .iter()
        .any(|f| f.id != id && f.reference == reference)
    {
        return Err(PcbError::Invalid(format!(
            "another footprint is already called {reference}"
        )));
    }
    let fp = footprint_mut(board, id)?;
    fp.reference = reference.to_string();
    fp.value = value.to_string();
    Ok(())
}

/// Grid steps an editor offers, in nm: 0.01, 0.05, 0.1, 0.25, 0.5, 1 and 1.27 mm.
pub const GRIDS: [Nm; 7] = [10_000, 50_000, 100_000, 250_000, 500_000, MM, 1_270_000];

/// The default class name, re-exported for front ends that list nets.
pub const DEFAULT_NET_CLASS: &str = DEFAULT_CLASS;
