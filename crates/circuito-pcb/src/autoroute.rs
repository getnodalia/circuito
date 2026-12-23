// SPDX-License-Identifier: MIT OR Apache-2.0
//! Routing a whole board: every connection it still needs is laid with the walkaround router, on
//! one layer when a way exists there and through one or two vias when it does not.
//!
//! The nets that have a pour are joined by it: each of their pads that the pour does not reach
//! gets a via beside it. The rest go shortest first. A connection with no way left takes the place
//! of the ones in its way, which are laid again somewhere else; each time a net is moved it costs
//! more to move it, so the work ends, and the best board seen is kept.
//!
//! Nothing that breaks a design rule is laid: each connection is checked with the whole design
//! rules check before it is kept. Only what this call laid is moved. There is no length or
//! impedance control, and it says which connections it could not make.

use std::collections::{BTreeMap, BTreeSet};

use crate::board::{Board, Id, NetId, PadKind};
use crate::drc::{airwires, pad_islands, run_drc, Airwire, Rules, Severity, ViolationCode};
use crate::edit::{add_route, add_via, track_width_for, via_size_for};
use crate::error::{PcbError, Result};
use crate::fill::{fill_zones, FillOptions};
use crate::geom::point::Point;
use crate::geom::Shape;
use crate::layer::Layer;
use crate::transform::{pad_center, pad_copper_layers, pad_shape};
use crate::units::{Nm, MM};
use crate::walkaround::{Angles, Space, WalkOptions, WalkRequest};

/// The most connections one call takes on.
pub const MAX_CONNECTIONS: usize = 2_000;
/// What a via is worth in track: a way round this much longer is taken before one.
const VIA_COST: f64 = 6.0 * MM as f64;
/// The places tried for a via beside each end.
const VIA_PLACES: usize = 4;

/// What taking the place of a laid connection is worth in track, and again for each time its net
/// has been moved.
const RIP_COST: f64 = 8.0 * MM as f64;
/// The connections of one net tried before it is left.
const PAIRS: usize = 3;
/// The ways of one connection that are checked.
const WAYS: usize = 8;

/// What to route and until when.
pub struct AutoOptions<'a> {
    /// Only these nets (`None`: all).
    pub nets: Option<Vec<NetId>>,
    /// Asked before each connection: `false` ends the work with what is laid.
    pub keep_going: &'a dyn Fn() -> bool,
}

/// What was done.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoReport {
    /// Connections laid.
    pub laid: usize,
    /// Vias added.
    pub vias: usize,
    /// The connections that are still missing.
    pub left: Vec<Airwire>,
    /// The work was ended before it had tried everything.
    pub stopped: bool,
}

/// A connection laid by this call.
#[derive(Clone)]
struct Laid {
    net: NetId,
    tracks: Vec<Id>,
    vias: Vec<Id>,
}

/// Rules broken: errors first, as they weigh more than warnings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Broken {
    errors: usize,
    warnings: usize,
}

/// A board on the way.
#[derive(Clone)]
struct State {
    board: Board,
    /// How many rules it breaks, connections still missing aside: the errors and all of them.
    broken: Broken,
    laid: Vec<Laid>,
    /// The pours are filled again after each change.
    fill: bool,
}

impl State {
    /// The board without the laid connections at `gone`.
    fn without(&self, gone: &BTreeSet<usize>) -> State {
        let mut next = self.clone();
        let out: Vec<&Laid> = gone.iter().filter_map(|i| self.laid.get(*i)).collect();
        let is = |id: &Id, of: fn(&Laid) -> &Vec<Id>| out.iter().any(|l| of(l).contains(id));
        next.board.tracks.retain(|t| !is(&t.id, |l| &l.tracks));
        next.board.vias.retain(|v| !is(&v.id, |l| &l.vias));
        let mut i = 0;
        next.laid.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
        next
    }

    /// This board with `plan` laid, whatever it breaks.
    fn with(&self, plan: &Plan, way: &Way) -> Result<State> {
        let mut next = self.clone();
        let mut new = Laid {
            net: way.net,
            tracks: Vec::new(),
            vias: Vec::new(),
        };
        for (layer, path) in &plan.legs {
            let ids = add_route(&mut next.board, Some(way.net), *layer, way.width, path)?;
            new.tracks.extend(ids);
        }
        for at in &plan.vias {
            let net = Some(way.net);
            let id = add_via(&mut next.board, net, *at, way.diameter, way.drill)?;
            new.vias.push(id);
        }
        next.laid.push(new);
        Ok(next)
    }

    /// Fills the pours when it is time and counts the broken rules.
    fn check(mut self, rules: &Rules) -> Result<State> {
        if self.fill {
            refill(&mut self.board, rules)?;
        }
        self.broken = broken(&self.board, rules)?;
        Ok(self)
    }
}

/// One way to make a connection.
struct Plan {
    legs: Vec<(Layer, Vec<Point>)>,
    vias: Vec<Point>,
    cost: f64,
}

/// Route what `board` still needs. The board only changes when this returns `Ok`.
///
/// # Errors
/// The board or the rules are not valid, or it has too many connections to make.
pub fn autoroute(board: &mut Board, rules: &Rules, opts: &AutoOptions) -> Result<AutoReport> {
    let mut start = board.clone();
    // A pour gives way to the tracks and is filled again round them.
    for z in &mut start.zones {
        z.filled.clear();
    }
    let need = missing(&start, rules, opts)?;
    if need > MAX_CONNECTIONS {
        return Err(PcbError::Invalid(format!(
            "the board needs {need} connections and at most {MAX_CONNECTIONS} are routed at once"
        )));
    }
    let mut poured: BTreeMap<NetId, Vec<Layer>> = BTreeMap::new();
    for z in &start.zones {
        if let Some(net) = z.net {
            poured.entry(net).or_default().push(z.layer);
        }
    }
    let vias_before = start.vias.len();
    let mut state = State {
        board: start,
        broken: Broken::default(),
        laid: Vec::new(),
        fill: false,
    }
    .check(rules)?;
    let mut finished = connect_all(&mut state, rules, opts, |net| !poured.contains_key(&net))?;
    if !state.board.zones.is_empty() {
        if finished {
            stitch(&mut state, rules, opts, &poured)?;
        }
        state.fill = true;
        state = state.check(rules)?;
        if finished {
            finished = connect_all(&mut state, rules, opts, |_| true)?;
        }
    }
    let left = left(&state.board, rules, opts)?;
    let report = AutoReport {
        laid: need.saturating_sub(left.len()),
        vias: state.board.vias.len().saturating_sub(vias_before),
        left,
        stopped: !finished,
    };
    *board = state.board;
    Ok(report)
}

/// The missing connections of the nets asked for.
fn left(board: &Board, rules: &Rules, opts: &AutoOptions) -> Result<Vec<Airwire>> {
    let mut all = airwires(board, rules)?;
    if let Some(nets) = &opts.nets {
        all.retain(|a| nets.contains(&a.net));
    }
    Ok(all)
}

fn missing(board: &Board, rules: &Rules, opts: &AutoOptions) -> Result<usize> {
    Ok(left(board, rules, opts)?.len())
}

fn refill(board: &mut Board, rules: &Rules) -> Result<()> {
    fill_zones(board, rules, &FillOptions::default()).map(|_| ())
}

/// Two pads of a net that copper does not join yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Pair {
    length2: u128,
    net: NetId,
    from: Point,
    to: Point,
}

/// The shortest connections that would join two islands of the nets `ours` picks, a few for each
/// net, shortest first.
fn pairs(
    board: &Board,
    rules: &Rules,
    opts: &AutoOptions,
    ours: &impl Fn(NetId) -> bool,
) -> Result<Vec<Pair>> {
    let mut all = Vec::new();
    for (net, islands) in pad_islands(board, rules)? {
        if !ours(net) || opts.nets.as_ref().is_some_and(|only| !only.contains(&net)) {
            continue;
        }
        let mut found: Vec<Pair> = Vec::new();
        for (i, a) in islands.iter().enumerate() {
            for b in islands.iter().skip(i + 1) {
                let shortest = a
                    .iter()
                    .flat_map(|p| b.iter().map(move |q| (p.dist2(*q), *p, *q)))
                    .min();
                if let Some((length2, from, to)) = shortest {
                    found.push(Pair {
                        length2,
                        net,
                        from,
                        to,
                    });
                }
            }
        }
        found.sort();
        found.truncate(PAIRS);
        all.extend(found);
    }
    all.sort();
    Ok(all)
}

/// Lays the connections of the nets `ours` picks, one at a time: each one laid changes which
/// are missing. False when it was told to end.
fn connect_all(
    state: &mut State,
    rules: &Rules,
    opts: &AutoOptions,
    ours: impl Fn(NetId) -> bool,
) -> Result<bool> {
    let mut best: Option<(usize, State)> = None;
    let mut moved: BTreeMap<NetId, usize> = BTreeMap::new();
    let mut hopeless: BTreeSet<Pair> = BTreeSet::new();
    let mut moves = 20 + 4 * missing(&state.board, rules, opts)?;
    let finished = loop {
        let now = missing(&state.board, rules, opts)?;
        if best.as_ref().is_none_or(|(n, _)| now < *n) {
            best = Some((now, state.clone()));
        }
        let mut open = pairs(&state.board, rules, opts, &ours)?;
        open.retain(|p| !hopeless.contains(p));
        let Some(next) = open.first() else {
            break true;
        };
        if !(opts.keep_going)() {
            break false;
        }
        if connect(state, rules, next)? {
            continue;
        }
        if moves > 0 && make_way(state, rules, next, &mut moved)? {
            moves -= 1;
            continue;
        }
        hopeless.insert(*next);
    };
    if let Some((_, b)) = best {
        *state = b;
    }
    Ok(finished)
}

fn broken(board: &Board, rules: &Rules) -> Result<Broken> {
    let mut found = Broken::default();
    for v in run_drc(board, rules)?.violations {
        if v.severity == Severity::Error {
            found.errors += usize::from(v.code != ViolationCode::Unconnected);
        } else {
            found.warnings += 1;
        }
    }
    Ok(found)
}

/// The copper layers a pad or a via of `net` centred at `p` is on.
fn layers_at(board: &Board, net: NetId, p: Point) -> Vec<Layer> {
    for fp in &board.footprints {
        for pad in fp.pads.iter().filter(|pad| pad.net == Some(net)) {
            if pad_center(fp, pad).is_ok_and(|at| at == p) {
                return pad_copper_layers(fp, pad, board.copper_layers);
            }
        }
    }
    if board
        .vias
        .iter()
        .any(|v| v.net == Some(net) && v.position == p)
    {
        return board.copper_stack();
    }
    board
        .tracks
        .iter()
        .filter(|t| t.net == Some(net) && <[Point; 2]>::from(t.endpoints()).contains(&p))
        .map(|t| t.layer)
        .collect()
}

fn length(path: &[Point]) -> f64 {
    path.windows(2)
        .map(|w| match (w.first(), w.get(1)) {
            (Some(a), Some(b)) => (a.dist2(*b) as f64).sqrt(),
            _ => 0.0,
        })
        .sum()
}

/// What laying one net needs over and over.
struct Way<'a> {
    board: &'a Board,
    rules: &'a Rules,
    net: NetId,
    width: Nm,
    diameter: Nm,
    drill: Nm,
    /// Where the centre of a via of this net may be, layer by layer.
    open: Vec<Space>,
    /// Where the middle of its tracks may be.
    space: Vec<(Layer, Space)>,
}

impl<'a> Way<'a> {
    fn new(board: &'a Board, rules: &'a Rules, net: NetId, around: (Point, Point)) -> Result<Self> {
        let width = track_width_for(board, Some(net)).max(rules.min_track_width);
        let (diameter, drill) = via_size_for(board, Some(net));
        let look = |layer: Layer, width: Nm| {
            let probe = WalkRequest {
                net: Some(net),
                layer,
                width,
                from: around.0,
                to: around.1,
            };
            let opts = WalkOptions {
                angles: Angles::Octilinear,
                tolerance: 20_000,
            };
            Space::new(board, rules, &probe, opts)
        };
        let mut open = Vec::new();
        let mut space = Vec::new();
        for layer in board.copper_stack() {
            if board.copper_layers > 1 {
                open.push(look(layer, diameter)?);
            }
            space.push((layer, look(layer, width)?));
        }
        Ok(Way {
            board,
            rules,
            net,
            width,
            diameter,
            drill,
            open,
            space,
        })
    }

    fn walk(&self, layer: Layer, from: Point, to: Point) -> Option<Vec<Point>> {
        let (_, space) = self.space.iter().find(|(l, _)| *l == layer)?;
        space.walk(from, to).ok()
    }

    /// Whether a via fits at `p` on every layer, clear of the pads and of the other holes.
    fn via_fits(&self, p: Point) -> bool {
        let open = !self.open.is_empty() && self.open.iter().all(|layer| layer.holds(p));
        if !open {
            return false;
        }
        let ring = Shape::point(p, self.diameter);
        let on_pad = self.board.footprints.iter().any(|fp| {
            fp.pads.iter().any(|pad| {
                matches!(pad_shape(fp, pad, 0), Ok(Some(s)) if s.touches(&ring))
                    || pad.drill.as_ref().is_some_and(|d| {
                        pad_center(fp, pad).is_ok_and(|at| {
                            let hole = d.slot_length.unwrap_or(d.diameter);
                            near(at, p, (hole + self.drill) / 2 + self.rules.hole_to_hole)
                        })
                    })
            })
        });
        let on_via = self.board.vias.iter().any(|v| {
            near(
                v.position,
                p,
                (v.drill + self.drill) / 2 + self.rules.hole_to_hole,
            )
        });
        !on_pad && !on_via
    }

    /// The best places for a via beside `end`, going towards `other`.
    fn via_places(&self, end: Point, other: Point) -> Vec<Point> {
        let mut places: Vec<(f64, Point)> = Vec::new();
        for ring in 1..=6_i64 {
            let r = self.diameter + ring * self.diameter / 2;
            for p in around(end, r) {
                if self.via_fits(p) {
                    places.push((length(&[end, p, other]), p));
                }
            }
        }
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        places
            .into_iter()
            .map(|(_, p)| p)
            .take(VIA_PLACES)
            .collect()
    }

    fn plan(&self, legs: Vec<(Layer, Vec<Point>)>, vias: Vec<Point>) -> Plan {
        let cost = legs.iter().map(|(_, l)| length(l)).sum::<f64>() + VIA_COST * vias.len() as f64;
        Plan { legs, vias, cost }
    }

    /// The ways to join `from` to `to`, best first.
    fn plans(&self, from: Point, to: Point) -> Vec<Plan> {
        let near = layers_at(self.board, self.net, from);
        let far = layers_at(self.board, self.net, to);
        let mut plans = Vec::new();
        for layer in near.iter().filter(|l| far.contains(l)) {
            if let Some(path) = self.walk(*layer, from, to) {
                plans.push(self.plan(vec![(*layer, path)], Vec::new()));
            }
        }
        let straight = (from.dist2(to) as f64).sqrt();
        let good = plans
            .iter()
            .any(|p: &Plan| p.cost <= straight * 1.5 + VIA_COST);
        if !good && !self.open.is_empty() {
            let here = self.via_places(from, to);
            let there = self.via_places(to, from);
            for a in &near {
                for b in &far {
                    if a != b {
                        // One via, beside either end.
                        for v in here.iter().chain(&there) {
                            if let (Some(one), Some(two)) =
                                (self.walk(*a, from, *v), self.walk(*b, *v, to))
                            {
                                plans.push(self.plan(vec![(*a, one), (*b, two)], vec![*v]));
                            }
                        }
                    }
                    for middle in self.board.copper_stack() {
                        if middle == *a || middle == *b {
                            continue;
                        }
                        self.dive(&mut plans, (*a, from, &here), middle, (*b, to, &there));
                    }
                }
            }
        }
        plans.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        plans
    }

    /// Ways on one layer that leave an end in another direction: a track that leaves a pad beside
    /// another one of its net at a sharp angle can go round instead.
    fn turned(&self, from: Point, to: Point) -> Vec<Plan> {
        let far = layers_at(self.board, self.net, to);
        let mut plans = Vec::new();
        for layer in layers_at(self.board, self.net, from) {
            if !far.contains(&layer) {
                continue;
            }
            for (end, other) in [(from, to), (to, from)] {
                {
                    for p in around(end, MM + MM / 2) {
                        let out = self.walk(layer, end, p).filter(|path| path.len() == 2);
                        let (Some(mut path), Some(rest)) = (out, self.walk(layer, p, other)) else {
                            continue;
                        };
                        path.extend(rest.into_iter().skip(1));
                        plans.push(self.plan(vec![(layer, path)], Vec::new()));
                    }
                }
            }
        }
        plans.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        plans
    }

    /// Down beside one end, across on `middle` and up beside the other.
    fn dive(
        &self,
        plans: &mut Vec<Plan>,
        (a, from, here): (Layer, Point, &[Point]),
        middle: Layer,
        (b, to, there): (Layer, Point, &[Point]),
    ) {
        let down: Vec<_> = here
            .iter()
            .filter_map(|v| Some((*v, self.walk(a, from, *v)?)))
            .collect();
        let up: Vec<_> = there
            .iter()
            .filter_map(|v| Some((*v, self.walk(b, *v, to)?)))
            .collect();
        for (v, one) in down.iter().take(2) {
            for (w, three) in up.iter().take(2) {
                if near(*v, *w, self.diameter + self.rules.hole_to_hole) {
                    continue;
                }
                if let Some(two) = self.walk(middle, *v, *w) {
                    let legs = vec![(a, one.clone()), (middle, two), (b, three.clone())];
                    plans.push(self.plan(legs, vec![*v, *w]));
                }
            }
        }
    }
}

/// Eight points round `p`, `r` away.
fn around(p: Point, r: Nm) -> impl Iterator<Item = Point> {
    let d = r * 707 / 1000;
    [
        (r, 0),
        (d, d),
        (0, r),
        (-d, d),
        (-r, 0),
        (-d, -d),
        (0, -r),
        (d, -d),
    ]
    .into_iter()
    .map(move |(dx, dy)| Point::new(p.x.saturating_add(dx), p.y.saturating_add(dy)))
}

fn near(a: Point, b: Point, by: Nm) -> bool {
    let by = by.max(0) as u128;
    a.dist2(b) < by.saturating_mul(by)
}

/// Lays the first of `laid` that breaks no more rules than before. With `warned`, one that adds
/// only warnings (an acute angle, say) will do when there is no better. True when one was laid.
fn keep_first(state: &mut State, rules: &Rules, laid: Vec<State>, warned: bool) -> Result<bool> {
    let mut second: Option<State> = None;
    for next in laid {
        let next = next.check(rules)?;
        if next.broken.errors > state.broken.errors {
            continue;
        }
        if next.broken.warnings <= state.broken.warnings {
            *state = next;
            return Ok(true);
        }
        if warned && second.is_none() {
            second = Some(next);
        }
    }
    let found = second.is_some();
    if let Some(next) = second {
        *state = next;
    }
    Ok(found)
}

fn connect(state: &mut State, rules: &Rules, pair: &Pair) -> Result<bool> {
    let before = state.clone();
    let way = Way::new(&before.board, rules, pair.net, (pair.from, pair.to))?;
    let lay = |plans: Vec<Plan>| -> Vec<State> {
        plans
            .iter()
            .take(WAYS)
            .filter_map(|p| before.with(p, &way).ok())
            .collect()
    };
    let direct = lay(way.plans(pair.from, pair.to));
    if direct.is_empty() {
        return Ok(false);
    }
    Ok(keep_first(state, rules, direct.clone(), false)?
        || keep_first(state, rules, lay(way.turned(pair.from, pair.to)), false)?
        || keep_first(state, rules, direct, true)?)
}

/// Makes a connection in the place of laid ones, the cheapest to move. They are missing again.
fn make_way(
    state: &mut State,
    rules: &Rules,
    pair: &Pair,
    moved: &mut BTreeMap<NetId, usize>,
) -> Result<bool> {
    let others: BTreeSet<usize> = (0..state.laid.len())
        .filter(|i| state.laid.get(*i).is_some_and(|l| l.net != pair.net))
        .collect();
    if others.is_empty() {
        return Ok(false);
    }
    let bare = state.without(&others);
    let way = Way::new(&bare.board, rules, pair.net, (pair.from, pair.to))?;
    let mut ways: Vec<(f64, BTreeSet<usize>, State)> = Vec::new();
    for plan in way.plans(pair.from, pair.to).iter().take(2 * WAYS) {
        let Ok(over) = state.with(plan, &way) else {
            continue;
        };
        // What it touches of what this call laid has to go.
        let touched: BTreeSet<Id> = run_drc(&over.board, rules)?
            .violations
            .iter()
            .flat_map(|v| v.objects.iter().map(|o| o.id))
            .collect();
        let gone: BTreeSet<usize> = others
            .iter()
            .copied()
            .filter(|i| {
                state.laid.get(*i).is_some_and(|l| {
                    l.tracks
                        .iter()
                        .chain(&l.vias)
                        .any(|id| touched.contains(id))
                })
            })
            .collect();
        let price: f64 = gone
            .iter()
            .filter_map(|i| state.laid.get(*i))
            .map(|l| RIP_COST * (1 + moved.get(&l.net).copied().unwrap_or(0)) as f64)
            .sum();
        ways.push((plan.cost + price, gone, over));
    }
    ways.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, gone, over) in ways {
        let next = over.without(&gone).check(rules)?;
        if next.broken.errors <= state.broken.errors {
            for l in gone.iter().filter_map(|i| state.laid.get(*i)) {
                *moved.entry(l.net).or_default() += 1;
            }
            *state = next;
            return Ok(true);
        }
    }
    Ok(false)
}

/// A via beside each surface pad of a poured net that is not on the layer of its pour.
fn stitch(
    state: &mut State,
    rules: &Rules,
    opts: &AutoOptions,
    poured: &BTreeMap<NetId, Vec<Layer>>,
) -> Result<()> {
    let mut pads: Vec<(NetId, Layer, Point)> = Vec::new();
    for fp in &state.board.footprints {
        for pad in fp.pads.iter().filter(|p| p.kind == PadKind::Smd) {
            let layer = fp.side.copper();
            let Some(net) = pad.net.filter(|n| {
                poured.get(n).is_some_and(|layers| !layers.contains(&layer))
                    && opts.nets.as_ref().is_none_or(|only| only.contains(n))
            }) else {
                continue;
            };
            pads.push((net, layer, pad_center(fp, pad)?));
        }
    }
    let middle = state
        .board
        .outline
        .as_ref()
        .and_then(|o| o.to_region(MM / 10).ok())
        .map_or(Point::new(0, 0), |r| r.bbox().center());
    for (net, layer, at) in pads {
        if !(opts.keep_going)() {
            return Ok(());
        }
        let joined = state
            .board
            .tracks
            .iter()
            .any(|t| t.net == Some(net) && <[Point; 2]>::from(t.endpoints()).contains(&at));
        if joined {
            continue;
        }
        let laid = {
            let way = Way::new(&state.board, rules, net, (at, middle))?;
            // Away from the middle of the board there is more room; towards it, less edge.
            way.via_places(at, at)
                .into_iter()
                .filter_map(|v| {
                    let path = way.walk(layer, at, v)?;
                    state
                        .with(&way.plan(vec![(layer, path)], vec![v]), &way)
                        .ok()
                })
                .collect()
        };
        keep_first(state, rules, laid, true)?;
    }
    Ok(())
}
