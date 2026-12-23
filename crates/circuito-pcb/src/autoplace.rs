// SPDX-License-Identifier: MIT OR Apache-2.0
//! A first placement: parts put where their connections are short, connectors by the edge, none
//! over another. It is a start to improve by hand, not an optimum: each part goes to the best free
//! place given the ones before it, and is not moved again.

use std::collections::{BTreeMap, BTreeSet};

use crate::board::{Board, Footprint, Id, NetId};
use crate::error::{PcbError, Result};
use crate::geom::point::Point;
use crate::geom::{Rect, Region};
use crate::layer::Layer;
use crate::transform::{pad_center, pad_shape, place_region};
use crate::units::{Nm, MM};

/// The most places tried along one side of the board.
const STEPS: i64 = 70;
/// The finest step between places.
const STEP: Nm = MM / 2;
/// A net with more pads than this (a supply, a ground) hardly pulls its parts together.
const BUSY_NET: usize = 5;

/// The board a footprint takes: its courtyard or its pads, and the names printed beside it.
///
/// # Errors
/// The footprint is not valid.
pub fn footprint_box(fp: &Footprint) -> Result<Rect> {
    let mut all: Option<Rect> = match &fp.courtyard {
        Some(c) => Some(place_region(fp, c)?.bbox()),
        None => None,
    };
    for pad in &fp.pads {
        if let Some(shape) = pad_shape(fp, pad, 0)? {
            let b = shape.bbox();
            all = Some(all.map_or(b, |r| r.union(b)));
        }
    }
    for t in fp.texts.iter().filter(|t| t.layer == Layer::FSilk) {
        // A letter is about as wide as it is high.
        let letters = if t.text == "${REF}" {
            fp.reference.chars().count()
        } else {
            t.text.chars().count()
        };
        let half = t.height / 2 * i64::try_from(letters.clamp(1, 40)).unwrap_or(1);
        let (c, h) = (t.position, t.height / 2);
        let room = Region::polygon(vec![
            Point::new(c.x - half, c.y - h),
            Point::new(c.x + half, c.y - h),
            Point::new(c.x + half, c.y + h),
            Point::new(c.x - half, c.y + h),
        ])?;
        let b = place_region(fp, &room)?.bbox();
        all = Some(all.map_or(b, |r| r.union(b)));
    }
    Ok(all.unwrap_or(Rect::from_point(fp.position)))
}

/// Give a place to each of `parts`, `gap` apart, inside the outline. The other footprints stay.
///
/// # Errors
/// The board has no outline, a footprint does not exist, or there is no room for one of them (its
/// reference is in the message). The board does not change then.
pub fn place(board: &mut Board, parts: &[Id], gap: Nm) -> Result<()> {
    let outline = board
        .outline
        .as_ref()
        .ok_or_else(|| PcbError::Invalid("the board has no outline to place parts in".into()))?;
    let edge = board.design_rules().copper_to_edge.max(gap);
    let area = outline.to_region(MM / 10)?.bbox();
    let mut next = board.clone();
    let mut pads_of: BTreeMap<NetId, usize> = BTreeMap::new();
    for pad in next.footprints.iter().flat_map(|f| &f.pads) {
        if let Some(n) = pad.net {
            *pads_of.entry(n).or_default() += 1;
        }
    }
    let ours: BTreeSet<Id> = parts.iter().copied().collect();
    let mut order: Vec<Id> = Vec::new();
    for id in parts {
        if next.footprint(*id).is_none() {
            return Err(PcbError::Invalid(format!("there is no footprint {}", id.0)));
        }
        if !order.contains(id) {
            order.push(*id);
        }
    }
    let mut done: Vec<(Rect, Vec<(NetId, Point)>)> = Vec::new();
    for fp in next.footprints.iter().filter(|f| !ours.contains(&f.id)) {
        done.push((footprint_box(fp)?, net_pads(fp)?));
    }
    // The part with most pads first, then always the one most tied to what is placed.
    while !order.is_empty() {
        let tied = |id: &Id| -> (usize, usize) {
            let Some(fp) = next.footprint(*id) else {
                return (0, 0);
            };
            let shared = fp
                .pads
                .iter()
                .filter_map(|p| p.net)
                .filter(|n| pads_of.get(n).is_none_or(|k| *k <= BUSY_NET))
                .filter(|n| {
                    done.iter()
                        .any(|(_, pads)| pads.iter().any(|(m, _)| m == n))
                })
                .count();
            (shared, fp.pads.len())
        };
        let Some(k) = (0..order.len()).max_by_key(|k| {
            let score = order.get(*k).map(&tied).unwrap_or_default();
            (score, std::cmp::Reverse(*k))
        }) else {
            break;
        };
        let id = order.remove(k);
        let Some(fp) = next.footprints.iter_mut().find(|f| f.id == id) else {
            continue;
        };
        let (at, rotation) = best_place(fp, area, edge, gap, &done, &pads_of)?
            .ok_or_else(|| PcbError::Invalid(format!("there is no room for {}", fp.reference)))?;
        fp.position = at;
        fp.rotation = rotation;
        done.push((footprint_box(fp)?, net_pads(fp)?));
    }
    *board = next;
    Ok(())
}

fn net_pads(fp: &Footprint) -> Result<Vec<(NetId, Point)>> {
    fp.pads
        .iter()
        .filter_map(|p| Some((p.net?, p)))
        .map(|(net, p)| Ok((net, pad_center(fp, p)?)))
        .collect()
}

fn best_place(
    fp: &Footprint,
    area: Rect,
    edge: Nm,
    gap: Nm,
    done: &[(Rect, Vec<(NetId, Point)>)],
    pads_of: &BTreeMap<NetId, usize>,
) -> Result<Option<(Point, i32)>> {
    let connector = fp.reference.starts_with(['J', 'P', 'X']);
    let mut best: Option<(f64, Point, i32)> = None;
    for turn in 0..4 {
        let mut trial = fp.clone();
        trial.position = Point::ORIGIN;
        trial.rotation = turn * 90_000;
        let body = footprint_box(&trial)?;
        let pads = net_pads(&trial)?;
        let (x0, x1) = (
            area.min.x + edge - body.min.x,
            area.max.x - edge - body.max.x,
        );
        let (y0, y1) = (
            area.min.y + edge - body.min.y,
            area.max.y - edge - body.max.y,
        );
        if x1 < x0 || y1 < y0 {
            continue;
        }
        let step = |lo: Nm, hi: Nm| ((hi - lo) / STEPS).max(STEP);
        let (dx, dy) = (step(x0, x1), step(y0, y1));
        for i in 0..=(x1 - x0) / dx {
            for j in 0..=(y1 - y0) / dy {
                let at = Point::new(x0 + i * dx, y0 + j * dy);
                let here = Rect {
                    min: Point::new(body.min.x + at.x - gap, body.min.y + at.y - gap),
                    max: Point::new(body.max.x + at.x + gap, body.max.y + at.y + gap),
                };
                if done.iter().any(|(r, _)| r.intersects(here)) {
                    continue;
                }
                let mut cost = 0.0;
                for (net, p) in &pads {
                    let p = Point::new(p.x + at.x, p.y + at.y);
                    let nearest = done
                        .iter()
                        .flat_map(|(_, pads)| pads)
                        .filter(|(n, _)| n == net)
                        .map(|(_, q)| q.dist2(p))
                        .min();
                    if let Some(d) = nearest {
                        let busy = pads_of.get(net).is_some_and(|k| *k > BUSY_NET);
                        cost += (d as f64).sqrt() * if busy { 0.1 } else { 1.0 };
                    }
                }
                let middle = here.center();
                if connector {
                    let to_edge = (here.min.x - area.min.x)
                        .min(area.max.x - here.max.x)
                        .max(0);
                    cost += 3.0 * to_edge as f64
                        + 0.05 * (middle.y - area.center().y).unsigned_abs() as f64;
                } else {
                    cost += 0.15 * (middle.dist2(area.center()) as f64).sqrt();
                }
                if best.as_ref().is_none_or(|(c, _, _)| cost < *c) {
                    best = Some((cost, at, turn * 90_000));
                }
            }
        }
    }
    Ok(best.map(|(_, at, rotation)| (at, rotation)))
}
