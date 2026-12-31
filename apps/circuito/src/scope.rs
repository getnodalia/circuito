// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the instruments of the bench show, worked out from the results: the two traces of the
//! oscilloscope with their scales and what is read on them, and the gain of the frequency
//! response. The window only draws it.

use circuito_sim::{AnalysisResult, Kind};

use crate::measure::{self, Band, Reading};
use crate::probes::Channel;
use crate::workspace::Open;

/// How many divisions the screen has across and up.
pub const ACROSS: usize = 10;
pub const UP: usize = 8;

/// The most periods the screen holds before it shows only the last ones.
const PERIODS: f64 = 8.0;
/// How many points of a trace are drawn.
const COLUMNS: usize = 600;

/// One trace of the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub net: String,
    /// Time and volts, thinned for the screen.
    pub points: Vec<(f64, f64)>,
    pub reading: Reading,
    /// The volts of one division.
    pub division: f64,
    /// What is at the middle of the screen: zero, or the mean when only what changes is shown.
    pub zero: f64,
}

impl Trace {
    /// Whether the constant part is left out, so a small signal on a large one is seen.
    pub fn coupled(&self) -> bool {
        self.zero != 0.0
    }

    /// Where `volts` is on the screen, in divisions over its middle.
    pub fn height(&self, volts: f64) -> f64 {
        (volts - self.zero) / self.division
    }
}

/// The screen of the oscilloscope.
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub a: Option<Trace>,
    pub b: Option<Trace>,
    /// The first and the last instant on the screen.
    pub time: (f64, f64),
    /// The gain from A to B and by how many degrees B leads it.
    pub transfer: Option<(f64, f64)>,
}

impl Scope {
    pub fn trace(&self, channel: Channel) -> Option<&Trace> {
        match channel {
            Channel::A => self.a.as_ref(),
            Channel::B => self.b.as_ref(),
        }
    }

    /// The seconds of one division.
    pub fn division(&self) -> f64 {
        (self.time.1 - self.time.0) / ACROSS as f64
    }

    /// The traces of `result` on the nets the probes of `doc` are on.
    pub fn of(doc: &Open, result: &AnalysisResult) -> Option<Scope> {
        if result.kind != Kind::Tran {
            return None;
        }
        let t = &result.table.axis;
        let (first, last) = (*t.first()?, *t.last()?);
        let samples = |channel| {
            let net = &doc.probes.get(channel)?.net;
            Some((net.clone(), voltage(result, net)?))
        };
        let (a, b) = (samples(Channel::A), samples(Channel::B));
        let read =
            |s: &Option<(String, Vec<f64>)>| s.as_ref().and_then(|(_, y)| measure::reading(t, y));
        let readings = [read(&a), read(&b)];
        // A long run of a signal that repeats shows its last periods, where it has settled.
        let slowest = readings
            .iter()
            .flatten()
            .filter_map(|r| r.frequency)
            .fold(f64::INFINITY, f64::min);
        let time = if slowest.is_finite() && (last - first) * slowest > PERIODS {
            (last - PERIODS / 2.0 / slowest, last)
        } else {
            (first, last)
        };
        let from = t.partition_point(|x| *x < time.0).saturating_sub(1);
        let [ra, rb] = readings;
        let trace = |s: &Option<(String, Vec<f64>)>, reading: Option<Reading>| {
            let (net, y) = s.as_ref()?;
            Some(trace(net, t.get(from..)?, y.get(from..)?, reading?))
        };
        let transfer = match (&a, &b) {
            (Some((_, a)), Some((_, b))) => measure::transfer(t, a, b),
            _ => None,
        };
        Some(Scope {
            a: trace(&a, ra),
            b: trace(&b, rb),
            time,
            transfer,
        })
    }
}

fn trace(net: &str, t: &[f64], y: &[f64], reading: Reading) -> Trace {
    // A ripple a ten-thousandth of what it rides on is the solver's, not the circuit's.
    let small = reading.peak > reading.mean.abs() * 1e-4;
    let zero = if small && reading.mean.abs() > 2.0 * reading.peak {
        reading.mean
    } else {
        0.0
    };
    let reach = y.iter().fold(0.0_f64, |m, v| m.max((v - zero).abs()));
    Trace {
        net: net.to_owned(),
        points: measure::thin(t, y, COLUMNS),
        reading,
        division: measure::per_division(reach, UP as f64 / 2.0 * 0.95),
        zero,
    }
}

/// The voltage of `net` at each point of `result`.
fn voltage(result: &AnalysisResult, net: &str) -> Option<Vec<f64>> {
    let s = result.table.signal(&format!("v({net})"))?;
    (0..s.len()).map(|i| s.real(i)).collect()
}

/// The gain of the circuit over the frequency.
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    /// The net it is read on, and the one it is compared with when that one has a signal too.
    pub net: String,
    pub from: Option<String>,
    /// Hertz and decibels.
    pub points: Vec<(f64, f64)>,
    pub band: Option<Band>,
}

impl Response {
    /// The gain of `result` at the probe B, from the probe A.
    pub fn of(doc: &Open, result: &AnalysisResult) -> Option<Response> {
        if result.kind != Kind::Ac {
            return None;
        }
        let size = |net: &str| -> Option<Vec<f64>> {
            let s = result.table.signal(&format!("v({net})"))?;
            (0..s.len()).map(|i| s.magnitude(i)).collect()
        };
        let net = |c| doc.probes.get(c).map(|p| p.net.clone());
        let b = net(Channel::B).or_else(|| net(Channel::A))?;
        let out = size(&b)?;
        let a = net(Channel::A).filter(|a| *a != b);
        let into = a
            .as_deref()
            .and_then(size)
            .filter(|y| y.iter().all(|v| *v > 0.0));
        let from = a.filter(|_| into.is_some());
        let points: Vec<(f64, f64)> = result
            .table
            .axis
            .iter()
            .zip(&out)
            .enumerate()
            .filter_map(|(i, (f, v))| {
                let base = match &into {
                    Some(y) => *y.get(i)?,
                    None => 1.0,
                };
                let db = 20.0 * (v / base).log10();
                (*f > 0.0 && db.is_finite()).then_some((*f, db))
            })
            .collect();
        let (f, db): (Vec<f64>, Vec<f64>) = points.iter().copied().unzip();
        Some(Response {
            net: b,
            from,
            band: measure::band(&f, &db),
            points,
        })
    }

    /// The lowest and the highest decibels of the axis: whole tens that hold every point.
    pub fn range(&self) -> (f64, f64) {
        let (lo, hi) = self
            .points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (_, y)| {
                (lo.min(*y), hi.max(*y))
            });
        if !(lo.is_finite() && hi.is_finite()) {
            return (-20.0, 20.0);
        }
        // What is far under the band is not worth the room it takes.
        let lo = lo.max(hi - 80.0);
        let step = if hi - lo > 40.0 { 20.0 } else { 10.0 };
        let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
        if hi - lo < 2.0 * step {
            (lo - step, hi + step)
        } else {
            (lo, hi)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Circuit, Sample};
    use crate::workspace::Workspace;
    use circuito_sim::{simulate, Control, Options};

    fn emitter() -> Open {
        let mut ws = Workspace::new(None);
        ws.open(Circuit::sample(Sample::Amplifier));
        let mut doc = ws.take_active_for_test();
        doc.follow_probes();
        doc
    }

    fn run(doc: &Open, line: &str) -> AnalysisResult {
        let deck =
            circuito_spice::parse(&format!("t\nV1 a 0 1\nR1 a 0 1k\n{line}\n.end\n")).unwrap();
        let analysis = deck.netlist.analyses.first().unwrap().clone();
        let netlist = doc.circuit.netlist.clone().unwrap();
        simulate(
            &netlist,
            &analysis,
            &Options::default(),
            &Control::default(),
        )
        .unwrap()
    }

    #[test]
    fn a_signal_on_a_large_constant_is_shown_without_it() {
        let doc = emitter();
        let result = run(&doc, ".tran 5u 3m");
        let s = Scope::of(&doc, &result).unwrap();
        let (a, b) = (s.a.clone().unwrap(), s.b.clone().unwrap());
        assert!(!a.coupled(), "{a:?}");
        assert!(b.coupled());
        for t in [&a, &b] {
            let top = t
                .points
                .iter()
                .fold(0.0_f64, |m, (_, v)| m.max(t.height(*v).abs()));
            assert!(top <= UP as f64 / 2.0 && top > 1.0, "{} {top}", t.net);
        }
        // An inverting stage: the output is upside down.
        let (gain, phase) = s.transfer.unwrap();
        assert!(gain > 1.0 && phase.abs() > 150.0, "{gain} {phase}");
        assert!((s.division() - 3e-4).abs() < 1e-9);
    }

    #[test]
    fn a_long_run_shows_its_last_periods() {
        let doc = emitter();
        let result = run(&doc, ".tran 20u 20m");
        let s = Scope::of(&doc, &result).unwrap();
        assert!((s.time.1 - 20e-3).abs() < 1e-9);
        assert!((s.time.1 - s.time.0 - 4e-3).abs() < 1e-4, "{:?}", s.time);
    }

    #[test]
    fn the_response_is_the_gain_from_one_probe_to_the_other() {
        let doc = emitter();
        let result = run(&doc, ".ac dec 20 1 1meg");
        let r = Response::of(&doc, &result).unwrap();
        assert!(r.from.is_some());
        let band = r.band.unwrap();
        assert!(band.top > 0.0 && band.low.is_some(), "{band:?}");
        let (lo, hi) = r.range();
        assert!(lo % 10.0 == 0.0 && hi >= band.top && hi - lo >= 20.0);
        assert!(Scope::of(&doc, &result).is_none());
    }
}
