// SPDX-License-Identifier: MIT OR Apache-2.0
//! The two probes of the oscilloscope: the net each is on and where it touches the drawing. A
//! probe the person has not moved goes where a person would put it first: A on the source that
//! drives the circuit and B on its output.

use circuito_core::netlist::{Element, Netlist};
use circuito_core::schematic::{Point, Sheet};
use circuito_sim::{AnalysisResult, Kind};
use std::sync::Arc;

use crate::workspace::{Open, RunState};

/// One of the two probes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Channel {
    #[default]
    A,
    B,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::A, Channel::B];

    pub fn letter(self) -> &'static str {
        match self {
            Channel::A => "A",
            Channel::B => "B",
        }
    }

    pub fn other(self) -> Channel {
        match self {
            Channel::A => Channel::B,
            Channel::B => Channel::A,
        }
    }

    fn index(self) -> usize {
        match self {
            Channel::A => 0,
            Channel::B => 1,
        }
    }
}

/// Where a probe is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    /// The net, by its name in the netlist.
    pub net: String,
    /// The sheet and the point it touches; `None` in a netlist with no drawing.
    pub at: Option<(usize, Point)>,
    /// Put there by the person, so it stays while its net exists.
    pinned: bool,
}

/// The probes of a circuit.
#[derive(Clone, Debug, Default)]
pub struct Probes {
    list: [Option<Probe>; 2],
    /// The one the next click puts.
    pub next: Channel,
    /// The value of `derived_rev` they were placed for.
    seen: Option<u64>,
}

impl Probes {
    pub fn get(&self, channel: Channel) -> Option<&Probe> {
        self.list.get(channel.index())?.as_ref()
    }

    fn set(&mut self, channel: Channel, probe: Option<Probe>) {
        if let Some(slot) = self.list.get_mut(channel.index()) {
            *slot = probe;
        }
    }
}

/// Whether `p` is on the run of wire from `a` to `b`.
fn on_run(p: Point, a: Point, b: Point) -> bool {
    let within = |v: i32, x: i32, y: i32| v >= x.min(y) && v <= x.max(y);
    let cross = (i64::from(b.x) - i64::from(a.x)) * (i64::from(p.y) - i64::from(a.y))
        - (i64::from(b.y) - i64::from(a.y)) * (i64::from(p.x) - i64::from(a.x));
    cross == 0 && within(p.x, a.x, b.x) && within(p.y, a.y, b.y)
}

/// Whether the wire of that index passes through `p`.
pub fn touches(sheet: &Sheet, wire: usize, p: Point) -> bool {
    sheet.wires.get(wire).is_some_and(|w| {
        w.points
            .iter()
            .zip(w.points.iter().skip(1))
            .any(|(a, b)| on_run(p, *a, *b))
    })
}

fn is_ground(name: &str) -> bool {
    name == "0" || name.eq_ignore_ascii_case("gnd")
}

/// The net the circuit is driven at: that of a source with a signal, else of the first source.
fn driven(netlist: &Netlist) -> Option<String> {
    let mut first = None;
    for e in &netlist.elements {
        let Element::VSource { p, n, source, .. } = e else {
            continue;
        };
        let node = if p.is_ground() { *n } else { *p };
        if node.is_ground() {
            continue;
        }
        let name = netlist.nodes.name(node).to_owned();
        if source.wave.is_some() || source.ac.is_some() {
            return Some(name);
        }
        first = first.or(Some(name));
    }
    first
}

/// The net a person would call the output: one named so, else the last one that is not `driven`.
fn output<'a>(names: &[&'a str], labels: &[&str], driven: Option<&str>) -> Option<&'a str> {
    let free = |n: &str| !is_ground(n) && driven.is_none_or(|d| !d.eq_ignore_ascii_case(n));
    let named = |n: &str| {
        ["out", "vout", "output", "vo", "salida"]
            .iter()
            .any(|w| n.eq_ignore_ascii_case(w))
    };
    let labelled = |n: &str| labels.iter().any(|l| l.eq_ignore_ascii_case(n));
    names
        .iter()
        .find(|n| free(n) && named(n))
        .or_else(|| names.iter().rev().find(|n| free(n) && labelled(n)))
        .or_else(|| names.iter().rev().find(|n| free(n)))
        .copied()
}

impl Open {
    /// The net at a point of the shown sheet, by its name.
    pub fn net_at(&self, at: Point) -> Option<&str> {
        let x = self.circuit.extraction.as_deref()?;
        let sheet = self.current_sheet()?;
        let r = &x.resolution;
        let index = r.nets.iter().position(|net| {
            net.wires
                .iter()
                .any(|(s, w)| *s == self.sheet && touches(sheet, *w, at))
                || net
                    .pins
                    .iter()
                    .any(|p| p.sheet == self.sheet && r.pin_points.get(p) == Some(&at))
                || net.labels.iter().any(|l| {
                    l.sheet == self.sheet
                        && sheet.labels.get(l.index).is_some_and(|l| l.position == at)
                })
        })?;
        x.net_names.get(index).map(String::as_str)
    }

    /// Where a probe on the net called `name` touches the drawing: at its label, else at one of
    /// its pins. The shown sheet goes first.
    fn place_of_net(&self, name: &str) -> Option<(usize, Point)> {
        let x = self.circuit.extraction.as_deref()?;
        let index = x
            .net_names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))?;
        let net = x.resolution.nets.get(index)?;
        let sheets = &self.circuit.schematic.as_ref()?.sheets;
        let labels = net.labels.iter().filter_map(|l| {
            let label = sheets.get(l.sheet)?.labels.get(l.index)?;
            Some((l.sheet, label.position))
        });
        let pins = net
            .pins
            .iter()
            .filter_map(|p| Some((p.sheet, *x.resolution.pin_points.get(p)?)));
        let all: Vec<(usize, Point)> = labels.chain(pins).collect();
        all.iter()
            .find(|(s, _)| *s == self.sheet)
            .or_else(|| all.first())
            .copied()
    }

    /// The wires of the shown sheet that are on the net called `name`.
    pub fn wires_of_net(&self, name: &str) -> Vec<usize> {
        let Some(x) = self.circuit.extraction.as_deref() else {
            return Vec::new();
        };
        x.net_names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
            .and_then(|i| x.resolution.nets.get(i))
            .map(|net| {
                net.wires
                    .iter()
                    .filter(|(s, _)| *s == self.sheet)
                    .map(|(_, w)| *w)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The nets a probe can be put on, ground left out.
    pub fn probe_nets(&self) -> Vec<String> {
        self.circuit
            .netlist
            .iter()
            .flat_map(|n| n.nodes.names())
            .filter(|n| !is_ground(n))
            .map(str::to_owned)
            .collect()
    }

    /// Puts `channel` on the net called `net`.
    pub fn put_probe(&mut self, channel: Channel, net: &str) {
        let at = self.place_of_net(net);
        self.probes.set(
            channel,
            Some(Probe {
                net: net.to_owned(),
                at,
                pinned: true,
            }),
        );
        self.probes.next = channel.other();
    }

    /// Puts the next probe where the person clicked. False when there is no net there, or it is
    /// ground, which is what both are measured against.
    pub fn probe_at(&mut self, at: Point) -> bool {
        let Some(net) = self.net_at(at).filter(|n| !is_ground(n)) else {
            return false;
        };
        let probe = Probe {
            net: net.to_owned(),
            at: Some((self.sheet, at)),
            pinned: true,
        };
        let channel = self.probes.next;
        self.probes.set(channel, Some(probe));
        self.probes.next = channel.other();
        true
    }

    /// Keeps the probes on the drawing as it now is: one the person put follows its net, or the
    /// net now under it, and one whose net is gone goes back to where it would start.
    pub fn follow_probes(&mut self) {
        if self.probes.seen == Some(self.derived_rev) || self.derived_rev != self.rev {
            return;
        }
        self.probes.seen = Some(self.derived_rev);
        let names = self.probe_nets();
        let known = |n: &str| names.iter().find(|k| k.eq_ignore_ascii_case(n)).cloned();
        for channel in Channel::ALL {
            let Some(old) = self.probes.get(channel).filter(|p| p.pinned).cloned() else {
                self.probes.set(channel, None);
                continue;
            };
            // Under the probe there may be a net with a new name now.
            let here = old
                .at
                .filter(|(s, _)| *s == self.sheet)
                .and_then(|(_, p)| self.net_at(p))
                .and_then(known);
            let kept = match (here, known(&old.net)) {
                (Some(net), _) => Some(Probe { net, ..old }),
                (None, Some(net)) => Some(Probe {
                    at: self.place_of_net(&net),
                    net,
                    ..old
                }),
                (None, None) => None,
            };
            self.probes.set(channel, kept);
        }
        let driven = self.circuit.netlist.as_deref().and_then(driven);
        let taken = |s: &Open, c: Channel, n: &str| {
            s.probes
                .get(c)
                .is_some_and(|p| p.net.eq_ignore_ascii_case(n))
        };
        let put = |s: &mut Open, channel: Channel, net: &str| {
            if s.probes.get(channel).is_none() && !taken(s, channel.other(), net) {
                let at = s.place_of_net(net);
                let probe = Probe {
                    net: net.to_owned(),
                    at,
                    pinned: false,
                };
                s.probes.set(channel, Some(probe));
            }
        };
        if let Some(net) = &driven {
            put(self, Channel::A, net);
        }
        let labels: Vec<String> = self
            .current_sheet()
            .map(|s| s.labels.iter().map(|l| l.name.clone()).collect())
            .unwrap_or_default();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let all: Vec<&str> = names.iter().map(String::as_str).collect();
        let on_a = self.probes.get(Channel::A).map(|p| p.net.clone());
        if let Some(net) = output(&all, &labels, on_a.as_deref().or(driven.as_deref())) {
            put(self, Channel::B, net);
        }
    }

    /// The result of an analysis of this kind: the chosen one, else the first that has run.
    pub fn result_of(&self, kind: Kind) -> Option<&Arc<AnalysisResult>> {
        let done =
            |r: &'_ RunState| matches!(r, RunState::Done { result, .. } if result.kind == kind);
        let run = self
            .runs
            .get(self.analysis)
            .filter(|r| done(r))
            .or_else(|| self.runs.iter().find(|r| done(r)))?;
        match run {
            RunState::Done { result, .. } => Some(result),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Circuit, Sample};
    use crate::workspace::Workspace;

    fn open(sample: Sample) -> Open {
        let mut ws = Workspace::new(None);
        ws.open(Circuit::sample(sample));
        let mut doc = ws.take_active_for_test();
        doc.follow_probes();
        doc
    }

    #[test]
    fn the_probes_start_on_the_source_and_on_the_output() {
        let doc = open(Sample::RcLowPass);
        let net = |c| doc.probes.get(c).map(|p| p.net.to_lowercase());
        assert_eq!(net(Channel::A).as_deref(), Some("in"));
        assert_eq!(net(Channel::B).as_deref(), Some("out"));
        for c in Channel::ALL {
            let (sheet, at) = doc.probes.get(c).unwrap().at.unwrap();
            assert_eq!(sheet, 0);
            assert_eq!(doc.net_at(at).map(str::to_lowercase), net(c), "{c:?}");
        }
    }

    #[test]
    fn a_click_moves_one_probe_and_then_the_other() {
        let mut doc = open(Sample::RcLowPass);
        let place = |doc: &Open, net: &str| doc.place_of_net(net).unwrap().1;
        let (a, b) = (place(&doc, "in"), place(&doc, "out"));
        assert!(doc.probe_at(b));
        assert!(doc.probe_at(a));
        assert_eq!(doc.probes.get(Channel::A).unwrap().at, Some((0, b)));
        assert_eq!(doc.probes.get(Channel::B).unwrap().at, Some((0, a)));
        // Nothing there, and ground.
        assert!(!doc.probe_at(Point::new(9_000, 9_000)));
        let ground = doc.place_of_net("0").unwrap().1;
        assert!(!doc.probe_at(ground));
        assert_eq!(doc.probes.get(Channel::A).unwrap().at, Some((0, b)));
    }

    #[test]
    fn a_probe_follows_its_net_and_goes_back_when_the_net_is_gone() {
        let mut doc = open(Sample::RcLowPass);
        doc.put_probe(Channel::A, "out");
        doc.put_probe(Channel::B, "in");
        doc.edit("probe test", None, |s, _, _| {
            for l in &mut s.sheets[0].labels {
                if l.name.eq_ignore_ascii_case("out") {
                    l.name = "load".to_owned();
                }
            }
        });
        doc.refresh();
        doc.follow_probes();
        assert_eq!(doc.probes.get(Channel::A).unwrap().net, "load");
        doc.select_all();
        doc.delete_selection();
        doc.refresh();
        doc.follow_probes();
        assert_eq!(doc.probes.get(Channel::A), None);
        assert_eq!(doc.probes.get(Channel::B), None);
    }

    #[test]
    fn a_point_is_on_a_run_only_between_its_ends() {
        let p = Point::new;
        assert!(on_run(p(3, 0), p(0, 0), p(5, 0)));
        assert!(on_run(p(2, 2), p(4, 4), p(0, 0)));
        assert!(!on_run(p(6, 0), p(0, 0), p(5, 0)));
        assert!(!on_run(p(3, 1), p(0, 0), p(5, 0)));
    }
}
