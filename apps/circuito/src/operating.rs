// SPDX-License-Identifier: MIT OR Apache-2.0
//! The operating point of one part: the voltage across it, the current through it and the power
//! it takes. The simulator gives the node voltages and the currents of its voltage sources and
//! inductors; the current of a resistor follows from Ohm's law, and that of a transistor or a
//! diode from Kirchhoff's: at a net where every other current is known, what is left is its own.
//! A current that cannot be told this way is left out, never guessed.

use std::collections::BTreeMap;

use circuito_core::netlist::{Element, ModelKind, Netlist, NodeId};
use circuito_sim::{AnalysisResult, Kind};

/// What a part's readings are called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Two terminals.
    Plain,
    Bipolar,
    Mosfet,
}

/// How a bipolar transistor is biased, by the sign of its two junctions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Active,
    Saturation,
    CutOff,
}

/// The operating point of a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub family: Family,
    /// Across a part of two terminals, collector to emitter, or drain to source.
    pub volts: f64,
    /// Into its first terminal, the collector or the drain.
    pub amps: Option<f64>,
    /// What it takes from the circuit (negative: what it gives).
    pub watts: Option<f64>,
    pub region: Option<Region>,
}

/// The terminals of an element that carry current, when their currents add up to zero.
fn terminals(e: &Element) -> Vec<NodeId> {
    match e {
        Element::Resistor { a, b, .. }
        | Element::Capacitor { a, b, .. }
        | Element::Inductor { a, b, .. } => vec![*a, *b],
        Element::VSource { p, n, .. }
        | Element::ISource { p, n, .. }
        | Element::Vcvs { p, n, .. }
        | Element::Vccs { p, n, .. }
        | Element::Cccs { p, n, .. }
        | Element::Ccvs { p, n, .. }
        | Element::Behavioral { p, n, .. }
        | Element::Switch { p, n, .. } => vec![*p, *n],
        Element::Diode { anode, cathode, .. } => vec![*anode, *cathode],
        Element::Bjt {
            c,
            b,
            e,
            substrate: None,
            ..
        } => vec![*c, *b, *e],
        Element::Mosfet { d, g, s, bulk, .. } => vec![*d, *g, *s, *bulk],
        Element::Mutual { .. } => Vec::new(),
        // What goes on inside is not known here.
        other => other.nodes(),
    }
}

/// Whether the currents of its terminals are known to add up to zero.
fn balanced(e: &Element) -> bool {
    !matches!(
        e,
        Element::OpAmp { .. }
            | Element::Instance { .. }
            | Element::Bjt {
                substrate: Some(_),
                ..
            }
    )
}

struct Solved<'a> {
    netlist: &'a Netlist,
    volts: BTreeMap<NodeId, f64>,
    /// The current into each terminal of each element.
    amps: Vec<Vec<Option<f64>>>,
}

impl<'a> Solved<'a> {
    fn new(netlist: &'a Netlist, result: &AnalysisResult) -> Solved<'a> {
        let read = |name: String| result.table.signal(&name).and_then(|s| s.real(0));
        let mut volts = BTreeMap::new();
        for e in &netlist.elements {
            for node in e.nodes() {
                let v = if node.is_ground() {
                    Some(0.0)
                } else {
                    read(format!("V({})", netlist.nodes.name(node)))
                };
                if let Some(v) = v {
                    volts.insert(node, v);
                }
            }
        }
        let across = |a: &NodeId, b: &NodeId| Some(volts.get(a)? - volts.get(b)?);
        let amps = netlist
            .elements
            .iter()
            .map(|e| {
                let known = match e {
                    Element::Resistor { a, b, value, .. } if *value != 0.0 => {
                        across(a, b).map(|v| v / value)
                    }
                    Element::Capacitor { .. } => Some(0.0),
                    Element::ISource { source, .. } => Some(source.dc_value()),
                    other => read(format!("I({})", other.name())),
                };
                let n = terminals(e).len();
                match known {
                    Some(i) if n == 2 && i.is_finite() => vec![Some(i), Some(-i)],
                    // An insulated gate takes none.
                    _ if matches!(e, Element::Mosfet { .. }) => vec![None, Some(0.0), None, None],
                    _ => vec![None; n],
                }
            })
            .collect();
        let mut solved = Solved {
            netlist,
            volts,
            amps,
        };
        solved.balance();
        solved
    }

    /// Finds what is left at each net, and in each part, with only one current unknown.
    fn balance(&mut self) {
        // Each pass that goes on finds a current, so there are at most as many as currents.
        let most = self.amps.iter().map(Vec::len).sum::<usize>().min(512);
        for _ in 0..=most {
            let mut found = false;
            let mut nets: BTreeMap<NodeId, (f64, Vec<(usize, usize)>)> = BTreeMap::new();
            for (i, e) in self.netlist.elements.iter().enumerate() {
                for (t, node) in terminals(e).into_iter().enumerate() {
                    let net = nets.entry(node).or_default();
                    match self.amps.get(i).and_then(|a| *a.get(t)?) {
                        Some(amps) => net.0 += amps,
                        None => net.1.push((i, t)),
                    }
                }
            }
            for (_, (sum, unknown)) in nets.iter().filter(|(n, _)| !n.is_ground()) {
                if let [(i, t)] = unknown.as_slice() {
                    found |= self.set(*i, *t, -sum);
                }
            }
            for (i, e) in self.netlist.elements.iter().enumerate() {
                let Some(own) = self.amps.get(i).filter(|_| balanced(e)) else {
                    continue;
                };
                let mut unknown = own.iter().enumerate().filter(|(_, a)| a.is_none());
                if let (Some((t, _)), None) = (unknown.next(), unknown.next()) {
                    let sum: f64 = own.iter().flatten().sum();
                    found |= self.set(i, t, -sum);
                }
            }
            if !found {
                break;
            }
        }
    }

    fn set(&mut self, element: usize, terminal: usize, amps: f64) -> bool {
        match self.amps.get_mut(element).and_then(|a| a.get_mut(terminal)) {
            Some(slot) if slot.is_none() && amps.is_finite() => {
                *slot = Some(amps);
                true
            }
            _ => false,
        }
    }
}

/// The operating point of the part called `refdes`, from the result of an `.op`.
pub fn point_of(netlist: &Netlist, result: &AnalysisResult, refdes: &str) -> Option<Point> {
    if result.kind != Kind::Op {
        return None;
    }
    let index = netlist
        .elements
        .iter()
        .position(|e| e.name().eq_ignore_ascii_case(refdes))?;
    let element = netlist.elements.get(index)?;
    let solved = Solved::new(netlist, result);
    let v = |n: &NodeId| solved.volts.get(n).copied();
    let nodes = terminals(element);
    let own = solved.amps.get(index)?;
    let (family, high, low) = match element {
        Element::Bjt { c, e, .. } => (Family::Bipolar, c, e),
        Element::Mosfet { d, s, .. } => (Family::Mosfet, d, s),
        Element::OpAmp { .. } | Element::Instance { .. } | Element::Mutual { .. } => return None,
        _ => (Family::Plain, nodes.first()?, nodes.get(1)?),
    };
    let watts = nodes
        .iter()
        .zip(own)
        .map(|(n, i)| Some(v(n)? * (*i)?))
        .sum::<Option<f64>>();
    let region = match element {
        Element::Bjt { c, b, e, model, .. } => {
            let pnp = netlist
                .models
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(model))
                .is_some_and(|(_, m)| m.kind == ModelKind::Pnp);
            let sign = if pnp { -1.0 } else { 1.0 };
            let emitter = sign * (v(b)? - v(e)?) > 0.0;
            let collector = sign * (v(b)? - v(c)?) > 0.0;
            match (emitter, collector) {
                (true, false) => Some(Region::Active),
                (true, true) => Some(Region::Saturation),
                (false, false) => Some(Region::CutOff),
                // Run backwards: none of the names a person expects.
                (false, true) => None,
            }
        }
        _ => None,
    };
    Some(Point {
        family,
        volts: v(high)? - v(low)?,
        amps: *own.first()?,
        watts: watts.filter(|w| w.is_finite()),
        region,
    })
}

/// The part whose operating point says most about the circuit when none is picked: its first
/// transistor.
pub fn first_transistor(netlist: &Netlist) -> Option<&str> {
    netlist
        .elements
        .iter()
        .find(|e| matches!(e, Element::Bjt { .. } | Element::Mosfet { .. }))
        .map(Element::name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use circuito_core::netlist::Analysis;

    fn solve(deck: &str) -> (Netlist, AnalysisResult) {
        let netlist = circuito_spice::parse(deck).unwrap().netlist;
        let result = circuito_sim::simulate(
            &netlist,
            &Analysis::Op,
            &circuito_sim::Options::default(),
            &circuito_sim::Control::default(),
        )
        .unwrap();
        (netlist, result)
    }

    fn near(a: f64, b: f64, tolerance: f64) {
        assert!((a - b).abs() <= tolerance, "{a} is not {b} ± {tolerance}");
    }

    #[test]
    fn a_divider_reads_as_ohm_says() {
        let (n, r) = solve("divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 3k\n.op\n.end\n");
        let r1 = point_of(&n, &r, "R1").unwrap();
        near(r1.volts, 2.5, 1e-9);
        near(r1.amps.unwrap(), 2.5e-3, 1e-12);
        near(r1.watts.unwrap(), 6.25e-3, 1e-11);
        // The source gives what the two take.
        let v1 = point_of(&n, &r, "v1").unwrap();
        near(v1.watts.unwrap(), -25e-3, 1e-10);
        assert_eq!(point_of(&n, &r, "R9"), None);
    }

    #[test]
    fn a_transistor_reads_from_what_is_around_it() {
        let (n, r) = solve(
            "common emitter\nV1 vcc 0 12\nR1 vcc base 47k\nR2 base 0 10k\nRC vcc out 2.2k\n\
             RE emit 0 470\nQ1 out base emit QN\n.model QN NPN(IS=1e-14 BF=100)\n.op\n.end\n",
        );
        let q = point_of(&n, &r, "Q1").unwrap();
        let volts = |name: &str| r.table.signal(name).unwrap().real(0).unwrap();
        near(q.volts, volts("V(out)") - volts("V(emit)"), 1e-12);
        near(q.amps.unwrap(), (12.0 - volts("V(out)")) / 2200.0, 1e-12);
        assert_eq!(q.region, Some(Region::Active));
        // All the power the source gives is taken by the four resistors and the transistor.
        let total: f64 = ["V1", "R1", "R2", "RC", "RE", "Q1"]
            .iter()
            .map(|p| point_of(&n, &r, p).unwrap().watts.unwrap())
            .sum();
        // The solver stops at a relative tolerance of 1e-3 on the junction currents; the power
        // that leaves unaccounted is far under that part of the 40 mW in the circuit.
        near(total, 0.0, 40e-3 * 1e-3);
        assert_eq!(first_transistor(&n), Some("Q1"));
    }

    #[test]
    fn a_transistor_driven_hard_is_saturated_and_one_not_driven_is_cut_off() {
        let deck = |bias: &str| {
            format!(
                "switch\nV1 vcc 0 5\nVB b 0 {bias}\nRB b base 10k\nRC vcc out 1k\n\
                 Q1 out base 0 QN\n.model QN NPN(IS=1e-14 BF=100)\n.op\n.end\n"
            )
        };
        let region = |bias| {
            let (n, r) = solve(&deck(bias));
            point_of(&n, &r, "Q1").unwrap().region
        };
        assert_eq!(region("5"), Some(Region::Saturation));
        assert_eq!(region("-1"), Some(Region::CutOff));
    }

    #[test]
    fn a_diode_reads_its_share_of_the_current() {
        // Two alike in parallel take half of it each.
        let (n, r) = solve(
            "two diodes\nV1 a 0 5\nR1 a k 1k\nD1 k 0 DX\nD2 k 0 DX\n.model DX D\n.op\n.end\n",
        );
        let d = point_of(&n, &r, "D1").unwrap();
        near(d.amps.unwrap(), (5.0 - d.volts) / 2000.0, 1e-6);
        near(d.watts.unwrap(), d.volts * d.amps.unwrap(), 1e-9);
        assert!(d.volts > 0.4 && d.volts < 0.9);
        // Alone, it takes what the resistor brings.
        let (n, r) = solve("one\nV1 a 0 5\nR1 a k 1k\nD1 k 0 DX\n.model DX D\n.op\n.end\n");
        let d = point_of(&n, &r, "D1").unwrap();
        // To the tolerance of the solver.
        near(d.amps.unwrap(), (5.0 - d.volts) / 1000.0, 1e-8);
    }
}
