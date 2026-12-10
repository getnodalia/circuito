// SPDX-License-Identifier: MIT OR Apache-2.0
//! Where two wires cross without joining, so a drawing can hop one over the other.
//!
//! Wires that cross are not connected unless a junction sits on the crossing (see the net rules
//! in [`super::resolve_nets`]); a hop is only how that is drawn, it changes no connectivity. A
//! hop is reported on the horizontal wire, where a vertical wire passes through the interior of
//! both segments. Segments that are not horizontal or vertical are not hopped.

use super::{Point, Sheet};
use std::collections::{BTreeMap, BTreeSet};

/// Most hops reported for one sheet.
pub const MAX_HOPS: usize = 100_000;

/// A horizontal wire segment that a vertical wire crosses without joining.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hop {
    /// Index of the horizontal wire on the sheet.
    pub wire: usize,
    /// Index of its segment (the one that starts at vertex `segment`).
    pub segment: usize,
    /// The crossing.
    pub at: Point,
}

/// Every crossing of `sheet` that is not joined by a junction, sorted by wire, segment and then
/// position along the sheet. At most [`MAX_HOPS`] are returned.
#[must_use]
pub fn hops(sheet: &Sheet) -> Vec<Hop> {
    // Horizontal segments by row: (x1, x2, wire, segment) with x1 < x2.
    let mut rows: BTreeMap<i32, Vec<(i32, i32, usize, usize)>> = BTreeMap::new();
    let mut verticals: Vec<(i32, i32, i32)> = Vec::new();
    for (wi, w) in sheet.wires.iter().enumerate() {
        for (si, pair) in w.points.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            if a.y == b.y && a.x != b.x {
                rows.entry(a.y)
                    .or_default()
                    .push((a.x.min(b.x), a.x.max(b.x), wi, si));
            } else if a.x == b.x && a.y != b.y {
                verticals.push((a.x, a.y.min(b.y), a.y.max(b.y)));
            }
        }
    }
    let joined: BTreeSet<Point> = sheet.junctions.iter().map(|j| j.position).collect();
    let mut found: BTreeSet<Hop> = BTreeSet::new();
    for (x, y1, y2) in verticals {
        let from = y1.saturating_add(1);
        if from >= y2 {
            continue;
        }
        for (&y, segs) in rows.range(from..y2) {
            for &(x1, x2, wire, segment) in segs {
                let at = Point::new(x, y);
                if x1 < x && x < x2 && !joined.contains(&at) {
                    found.insert(Hop { wire, segment, at });
                    if found.len() >= MAX_HOPS {
                        return found.into_iter().collect();
                    }
                }
            }
        }
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schematic::{Junction, Wire};

    fn wire(pts: &[(i32, i32)]) -> Wire {
        Wire {
            points: pts.iter().map(|&(x, y)| Point::new(x, y)).collect(),
        }
    }

    fn cross() -> Sheet {
        Sheet {
            wires: vec![wire(&[(-5, 0), (5, 0)]), wire(&[(0, -5), (0, 5)])],
            ..Sheet::default()
        }
    }

    #[test]
    fn a_vertical_wire_through_a_horizontal_one_makes_one_hop_on_the_horizontal() {
        let h = hops(&cross());
        assert_eq!(
            h,
            [Hop {
                wire: 0,
                segment: 0,
                at: Point::new(0, 0)
            }]
        );
    }

    #[test]
    fn a_junction_joins_so_there_is_no_hop() {
        let mut s = cross();
        s.junctions.push(Junction {
            position: Point::new(0, 0),
        });
        assert!(hops(&s).is_empty());
    }

    #[test]
    fn touching_ends_corners_and_parallel_wires_do_not_hop() {
        let tee = Sheet {
            wires: vec![wire(&[(-5, 0), (5, 0)]), wire(&[(0, 0), (0, 5)])],
            ..Sheet::default()
        };
        assert!(
            hops(&tee).is_empty(),
            "an end on the interior is not a crossing"
        );
        let corner = Sheet {
            wires: vec![wire(&[(0, 0), (5, 0), (5, 5)])],
            ..Sheet::default()
        };
        assert!(hops(&corner).is_empty());
        let parallel = Sheet {
            wires: vec![wire(&[(-5, 0), (5, 0)]), wire(&[(-5, 1), (5, 1)])],
            ..Sheet::default()
        };
        assert!(hops(&parallel).is_empty());
        let diagonal = Sheet {
            wires: vec![wire(&[(-5, -5), (5, 5)]), wire(&[(-5, 0), (5, 0)])],
            ..Sheet::default()
        };
        assert!(
            hops(&diagonal).is_empty(),
            "only horizontal and vertical segments hop"
        );
    }

    #[test]
    fn a_bent_wire_hops_on_the_segment_that_crosses_and_a_wire_may_cross_itself() {
        let s = Sheet {
            // The second wire runs up through the first wire's horizontal run twice.
            wires: vec![
                wire(&[(-5, 0), (5, 0)]),
                wire(&[(-2, -3), (-2, 3), (2, 3), (2, -3)]),
            ],
            ..Sheet::default()
        };
        let h = hops(&s);
        assert_eq!(h.len(), 2, "{h:?}");
        assert!(h.iter().all(|x| x.wire == 0 && x.segment == 0));
        assert_eq!(h[0].at, Point::new(-2, 0));
        assert_eq!(h[1].at, Point::new(2, 0));
    }

    #[test]
    fn hops_never_panic_on_extreme_coordinates() {
        let s = Sheet {
            wires: vec![
                wire(&[(i32::MIN, 0), (i32::MAX, 0)]),
                wire(&[(0, i32::MIN), (0, i32::MAX)]),
            ],
            ..Sheet::default()
        };
        assert_eq!(hops(&s).len(), 1);
    }
}
