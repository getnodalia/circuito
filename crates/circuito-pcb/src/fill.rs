// SPDX-License-Identifier: MIT OR Apache-2.0
//! Copper zone fill: the copper that remains of a zone outline after clearing everything else.
//!
//! For each zone, in priority order, the fill is
//!
//! ```text
//! (zone outline ∩ board) − (other-net copper + clearance)
//!                        − (board edge + copper-to-edge) − (keepouts) − (holes + clearance)
//!                        − (fills of zones filled earlier + clearance)
//!                        − (thermal relief gaps around the zone's own pads)
//!                        ∪ (thermal spokes ∩ everything but the relief gaps)
//! ```
//!
//! then narrow copper under `min_width` is removed (an opening: erode, then dilate, then keep only
//! what was already there), and, for a zone on a net, pieces that touch no copper of that net are
//! dropped as islands. Every step is the exact-integer polygon boolean of [`crate::geom::boolean`];
//! offsets are polygons that are circumscribed to the true clearance, so a fill never violates a
//! clearance the design rules check would measure (the polygon error is added to the clearance, at
//! most [`FillOptions::tolerance`] plus 2 nm).
//!
//! Limits: round corners of radius `min_width / 2` replace sharp convex corners when `min_width` is
//! set; thermal spokes are axis-aligned; arcs in the outline are the tolerance-bounded polylines the
//! DRC uses.

use crate::board::{Board, Id, PadKind, ThermalMode, Zone};
use crate::drc::items::{build_items, CopperKind, Item};
use crate::drc::Rules;
use crate::error::Result;
use crate::geom::boolean::{combine, combine_rings, oriented_rings, Op};
use crate::geom::offset::{region_rings, shape_rings, stadium_ring};
use crate::geom::point::{Point, Rect};
use crate::geom::region::Region;
use crate::geom::shape::Shape;
use crate::transform::pad_hole;
use crate::units::Nm;

/// Margin added to every clearance so that rounding to whole nanometres never costs clearance.
const MARGIN: Nm = 2;

/// Options of a fill.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FillOptions {
    /// Largest distance (nm) a polygon offset may be from the true circular offset.
    pub tolerance: Nm,
    /// Drop pieces that touch no copper of the zone's net (only for zones that have a net).
    pub remove_islands: bool,
}

impl Default for FillOptions {
    fn default() -> Self {
        FillOptions {
            tolerance: 5_000,
            remove_islands: true,
        }
    }
}

/// What a fill produced for one zone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneFill {
    pub zone: Id,
    /// Copper pieces kept.
    pub pieces: usize,
    /// Pieces dropped because they touch no copper of the zone's net.
    pub islands_removed: usize,
    /// Area kept in nm², exact.
    pub area: i128,
}

/// Fills every zone of the board and stores the result in each zone's `filled`.
pub fn fill_zones(board: &mut Board, rules: &Rules, opts: &FillOptions) -> Result<Vec<ZoneFill>> {
    board.validate()?;
    rules.validate()?;
    let items = build_items(board, rules)?;
    let mut order: Vec<usize> = (0..board.zones.len()).collect();
    order.sort_by_key(|&i| {
        board
            .zones
            .get(i)
            .map_or((0, 0), |z| (u32::MAX - z.priority, z.id.0))
    });
    let mut done: Vec<Done> = Vec::new();
    let mut results: Vec<(usize, Vec<Region>, ZoneFill)> = Vec::new();
    for &zi in &order {
        let Some(z) = board.zones.get(zi) else {
            continue;
        };
        let (fill, removed) = fill_one(board, rules, opts, &items, z, &done)?;
        let report = ZoneFill {
            zone: z.id,
            pieces: fill.len(),
            islands_removed: removed,
            area: fill.iter().map(Region::area2).sum::<i128>() / 2,
        };
        done.push(Done {
            layer: z.layer,
            net: z.net,
            clearance: z.clearance,
            fill: fill.clone(),
        });
        results.push((zi, fill, report));
    }
    let mut reports = Vec::with_capacity(results.len());
    for (zi, fill, report) in results {
        if let Some(z) = board.zones.get_mut(zi) {
            z.filled = fill;
        }
        reports.push(report);
    }
    reports.sort_by_key(|r| r.zone);
    Ok(reports)
}

struct Done {
    layer: crate::layer::Layer,
    net: Option<crate::board::NetId>,
    clearance: Nm,
    fill: Vec<Region>,
}

fn fill_one(
    board: &Board,
    rules: &Rules,
    opts: &FillOptions,
    items: &[Item],
    z: &Zone,
    done: &[Done],
) -> Result<(Vec<Region>, usize)> {
    let Some(layer_index) = z.layer.copper_index(board.copper_layers) else {
        return Ok((Vec::new(), 0));
    };
    let bit = 1u32 << layer_index;
    let tol = opts.tolerance.max(1);
    let class_clear = board
        .net_class(z.net)
        .and_then(|c| c.clearance)
        .unwrap_or(0);
    let zone_own = class_clear.max(z.clearance);
    let zbox = z.outline.bbox();

    let mut hard: Vec<Vec<Point>> = Vec::new();
    let mut relief: Vec<Vec<Point>> = Vec::new();
    let mut spokes: Vec<Vec<Point>> = Vec::new();
    let mut anchors: Vec<Shape> = Vec::new();

    for it in items {
        if it.kind == CopperKind::Zone || it.mask & bit == 0 {
            continue;
        }
        let required = rules
            .clearance
            .zone_copper
            .max(it.own_clearance)
            .max(zone_own)
            .saturating_add(MARGIN);
        let same_net = z.net.is_some() && it.net == z.net;
        let connect = same_net
            && match it.kind {
                CopperKind::Pad => z.thermal.mode != ThermalMode::None,
                _ => true,
            };
        let reach = if connect && it.kind == CopperKind::Pad {
            z.thermal.gap.saturating_add(z.thermal.spoke_width)
        } else if connect {
            0
        } else {
            required
        };
        if !it.bbox.inflate(reach).intersects(zbox) {
            // Far from the zone: no effect on its fill (anchors need to touch it anyway).
            continue;
        }
        if !connect {
            for s in &it.shapes {
                hard.extend(shape_rings(s, required, tol, true));
            }
            continue;
        }
        anchors.extend(it.shapes.iter().cloned());
        if it.kind == CopperKind::Pad && z.thermal.mode == ThermalMode::Relief {
            let gap = z.thermal.gap.saturating_add(MARGIN);
            for s in &it.shapes {
                relief.extend(shape_rings(s, gap, tol, true));
            }
            spokes.extend(spoke_rings(it, z));
        }
    }

    // Non-plated holes keep the zone clearance away.
    for fp in &board.footprints {
        for pad in &fp.pads {
            if pad.kind != PadKind::Npth {
                continue;
            }
            if let Some(h) = pad_hole(fp, pad)? {
                if h.bbox().inflate(zone_own).intersects(zbox) {
                    hard.extend(shape_rings(
                        &h,
                        rules
                            .clearance
                            .zone_copper
                            .max(zone_own)
                            .saturating_add(MARGIN),
                        tol,
                        true,
                    ));
                }
            }
        }
    }
    // Keepouts that forbid zones.
    for k in &board.keepouts {
        let on_layer = k.layers.is_empty() || k.layers.contains(&z.layer);
        if k.no_zones && on_layer {
            hard.extend(region_rings(&k.outline, MARGIN, tol, true));
        }
    }
    // Zones filled earlier (higher priority) on other nets.
    for d in done {
        if d.layer != z.layer || (z.net.is_some() && d.net == z.net) {
            continue;
        }
        let required = rules
            .clearance
            .zone_copper
            .max(zone_own)
            .max(d.clearance)
            .saturating_add(MARGIN);
        for f in &d.fill {
            if f.bbox().inflate(required).intersects(zbox) {
                hard.extend(region_rings(f, required, tol, true));
            }
        }
    }

    // Inside the board, away from its edge.
    let mut avail = vec![z.outline.clone()];
    if let Some(outline) = &board.outline {
        let region = outline.to_region(rules.arc_tolerance)?;
        avail = combine(&avail, std::slice::from_ref(&region), Op::Intersection)?;
        let r = rules.copper_to_edge.saturating_add(MARGIN);
        for (a, b) in region.edges() {
            let eb = Rect::from_point(a).include(b).inflate(r);
            if eb.intersects(zbox) {
                hard.push(stadium_ring(a, b, r, tol, true));
            }
        }
    }

    let base = combine_rings(&oriented_rings(&avail), &hard, Op::Difference)?;
    let mut fill = if relief.is_empty() {
        base.clone()
    } else {
        combine_rings(&oriented_rings(&base), &relief, Op::Difference)?
    };
    if !spokes.is_empty() {
        let sp = combine_rings(&oriented_rings(&base), &spokes, Op::Intersection)?;
        fill = combine(&fill, &sp, Op::Union)?;
    }
    if z.min_width > 0 {
        fill = open(&fill, z.min_width, tol.saturating_mul(2))?;
    }

    let mut removed = 0usize;
    if opts.remove_islands && z.net.is_some() {
        let before = fill.len();
        fill.retain(|piece| {
            let shape = Shape::region(piece.clone(), 0);
            let pb = shape.bbox();
            anchors
                .iter()
                .any(|a| a.bbox().intersects(pb) && shape.touches(a))
        });
        removed = before - fill.len();
    }
    Ok((fill, removed))
}

/// The four thermal spokes of a pad: bars from its centre past the relief gap.
fn spoke_rings(it: &Item, z: &Zone) -> Vec<Vec<Point>> {
    let c = it.at;
    let half = ((it.bbox.max.x as i128 - it.bbox.min.x as i128)
        .max(it.bbox.max.y as i128 - it.bbox.min.y as i128)
        / 2) as i64;
    let len = half
        .saturating_add(z.thermal.gap)
        .saturating_add(z.thermal.spoke_width)
        .saturating_add(MARGIN);
    let w = (z.thermal.spoke_width.saturating_add(1) / 2).max(1);
    let pt = |dx: i64, dy: i64| Point::new(c.x.saturating_add(dx), c.y.saturating_add(dy));
    vec![
        vec![pt(0, -w), pt(len, -w), pt(len, w), pt(0, w)],
        vec![pt(-w, 0), pt(w, 0), pt(w, len), pt(-w, len)],
        vec![pt(-len, -w), pt(0, -w), pt(0, w), pt(-len, w)],
        vec![pt(-w, -len), pt(w, -len), pt(w, 0), pt(-w, 0)],
    ]
}

/// Removes copper narrower than `width`: erodes by half the width, grows it back, and keeps only
/// what was there before. Convex corners come back rounded to a radius of half the width.
fn open(fill: &[Region], width: Nm, tol: Nm) -> Result<Vec<Region>> {
    let r = width.saturating_add(1) / 2;
    let erode: Vec<Vec<Point>> = fill
        .iter()
        .flat_map(|reg| reg.edges())
        .map(|(a, b)| stadium_ring(a, b, r, tol, true))
        .collect();
    let eroded = combine_rings(&oriented_rings(fill), &erode, Op::Difference)?;
    let grow: Vec<Vec<Point>> = eroded
        .iter()
        .flat_map(|reg| reg.edges())
        .map(|(a, b)| stadium_ring(a, b, r, tol, false))
        .collect();
    let opened = combine_rings(&oriented_rings(&eroded), &grow, Op::Union)?;
    combine(&opened, fill, Op::Intersection)
}
