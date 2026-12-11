// SPDX-License-Identifier: MIT OR Apache-2.0
//! The standard function blocks of IEC 61131-3 clause 2.5: timers, edge detectors, counters and
//! bistables. Time is the simulated clock of the scan cycle, never the wall clock.

use crate::ast::FbKind;
use crate::value::{Ty, Value};
use std::collections::BTreeMap;

/// Largest and smallest counter values (the INT range, as in the standard's `PVmax`/`PVmin`).
const CMAX: i64 = i16::MAX as i64;
const CMIN: i64 = i16::MIN as i64;

/// `(name, type)` of the inputs of a block.
pub(crate) fn inputs(k: FbKind) -> &'static [(&'static str, Ty)] {
    use Ty::*;
    match k {
        FbKind::Ton | FbKind::Tof | FbKind::Tp => &[("IN", Bool), ("PT", Time)],
        FbKind::RTrig | FbKind::FTrig => &[("CLK", Bool)],
        FbKind::Ctu => &[("CU", Bool), ("R", Bool), ("PV", Int)],
        FbKind::Ctd => &[("CD", Bool), ("LD", Bool), ("PV", Int)],
        FbKind::Ctud => &[
            ("CU", Bool),
            ("CD", Bool),
            ("R", Bool),
            ("LD", Bool),
            ("PV", Int),
        ],
        FbKind::Sr => &[("S1", Bool), ("R", Bool)],
        FbKind::Rs => &[("S", Bool), ("R1", Bool)],
    }
}

pub(crate) fn outputs(k: FbKind) -> &'static [(&'static str, Ty)] {
    use Ty::*;
    match k {
        FbKind::Ton | FbKind::Tof | FbKind::Tp => &[("Q", Bool), ("ET", Time)],
        FbKind::RTrig | FbKind::FTrig => &[("Q", Bool)],
        FbKind::Ctu | FbKind::Ctd => &[("Q", Bool), ("CV", Int)],
        FbKind::Ctud => &[("QU", Bool), ("QD", Bool), ("CV", Int)],
        FbKind::Sr | FbKind::Rs => &[("Q1", Bool)],
    }
}

pub(crate) fn field_ty(k: FbKind, name: &str) -> Option<(Ty, bool)> {
    inputs(k)
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, t)| (*t, true))
        .or_else(|| {
            outputs(k)
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, t)| (*t, false))
        })
}

/// A block instance: its inputs, outputs and hidden state, all by upper-case name.
#[derive(Debug, Clone)]
pub(crate) struct Fb {
    pub kind: FbKind,
    pub f: BTreeMap<String, Value>,
}

impl Fb {
    pub fn new(kind: FbKind) -> Fb {
        let mut f = BTreeMap::new();
        for (n, t) in inputs(kind).iter().chain(outputs(kind)) {
            f.insert((*n).to_string(), t.default_value());
        }
        for h in ["_M", "_RUN"] {
            f.insert(h.into(), Value::Bool(false));
        }
        f.insert("_T0".into(), Value::Time(0));
        Fb { kind, f }
    }

    fn b(&self, n: &str) -> bool {
        matches!(self.f.get(n), Some(Value::Bool(true)))
    }

    fn t(&self, n: &str) -> i64 {
        match self.f.get(n) {
            Some(Value::Time(t)) => *t,
            _ => 0,
        }
    }

    fn i(&self, n: &str) -> i64 {
        match self.f.get(n) {
            Some(Value::Int(v)) => *v,
            _ => 0,
        }
    }

    fn set(&mut self, n: &str, v: Value) {
        self.f.insert(n.to_string(), v);
    }

    /// Run one scan of the block at simulated time `now` (microseconds).
    pub fn run(&mut self, now: i64) {
        match self.kind {
            FbKind::Ton => self.ton(now),
            FbKind::Tof => self.tof(now),
            FbKind::Tp => self.tp(now),
            FbKind::RTrig => {
                let clk = self.b("CLK");
                self.set("Q", Value::Bool(clk && !self.b("_M")));
                self.set("_M", Value::Bool(clk));
            }
            FbKind::FTrig => {
                let clk = self.b("CLK");
                self.set("Q", Value::Bool(!clk && self.b("_M")));
                self.set("_M", Value::Bool(clk));
            }
            FbKind::Ctu => {
                let cu = self.b("CU");
                let mut cv = self.i("CV");
                if self.b("R") {
                    cv = 0;
                } else if cu && !self.b("_M") && cv < CMAX {
                    cv += 1;
                }
                self.set("CV", Value::Int(cv));
                self.set("Q", Value::Bool(cv >= self.i("PV")));
                self.set("_M", Value::Bool(cu));
            }
            FbKind::Ctd => {
                let cd = self.b("CD");
                let mut cv = self.i("CV");
                if self.b("LD") {
                    cv = self.i("PV");
                } else if cd && !self.b("_M") && cv > CMIN {
                    cv -= 1;
                }
                self.set("CV", Value::Int(cv));
                self.set("Q", Value::Bool(cv <= 0));
                self.set("_M", Value::Bool(cd));
            }
            FbKind::Ctud => self.ctud(),
            FbKind::Sr => {
                let q = self.b("S1") || (self.b("Q1") && !self.b("R"));
                self.set("Q1", Value::Bool(q));
            }
            FbKind::Rs => {
                let q = !self.b("R1") && (self.b("S") || self.b("Q1"));
                self.set("Q1", Value::Bool(q));
            }
        }
    }

    fn ctud(&mut self) {
        let (cu, cd) = (self.b("CU"), self.b("CD"));
        let up = cu && !self.b("_M");
        let down = cd && !self.b("_RUN");
        let mut cv = self.i("CV");
        if self.b("R") {
            cv = 0;
        } else if self.b("LD") {
            cv = self.i("PV");
        } else if !(up && down) {
            if up && cv < CMAX {
                cv += 1;
            } else if down && cv > CMIN {
                cv -= 1;
            }
        }
        self.set("CV", Value::Int(cv));
        self.set("QU", Value::Bool(cv >= self.i("PV")));
        self.set("QD", Value::Bool(cv <= 0));
        self.set("_M", Value::Bool(cu));
        self.set("_RUN", Value::Bool(cd));
    }

    fn ton(&mut self, now: i64) {
        let (inp, pt) = (self.b("IN"), self.t("PT"));
        if !inp {
            self.set("Q", Value::Bool(false));
            self.set("ET", Value::Time(0));
            self.set("_RUN", Value::Bool(false));
        } else {
            if !self.b("_RUN") {
                self.set("_RUN", Value::Bool(true));
                self.set("_T0", Value::Time(now));
            }
            let et = (now - self.t("_T0")).clamp(0, pt.max(0));
            self.set("ET", Value::Time(et));
            self.set("Q", Value::Bool(et >= pt));
        }
    }

    fn tof(&mut self, now: i64) {
        let (inp, pt) = (self.b("IN"), self.t("PT"));
        if inp {
            self.set("Q", Value::Bool(true));
            self.set("ET", Value::Time(0));
            self.set("_RUN", Value::Bool(false));
        } else {
            if self.b("_M") {
                self.set("_RUN", Value::Bool(true));
                self.set("_T0", Value::Time(now));
            }
            if self.b("_RUN") {
                let et = (now - self.t("_T0")).clamp(0, pt.max(0));
                self.set("ET", Value::Time(et));
                self.set("Q", Value::Bool(et < pt));
                if et >= pt {
                    self.set("_RUN", Value::Bool(false));
                }
            }
        }
        self.set("_M", Value::Bool(inp));
    }

    fn tp(&mut self, now: i64) {
        let (inp, pt) = (self.b("IN"), self.t("PT"));
        if !self.b("_RUN") && inp && !self.b("_M") {
            self.set("_RUN", Value::Bool(true));
            self.set("_T0", Value::Time(now));
        }
        if self.b("_RUN") {
            let el = (now - self.t("_T0")).max(0);
            self.set("ET", Value::Time(el.min(pt.max(0))));
            self.set("Q", Value::Bool(el < pt));
            if el >= pt {
                self.set("_RUN", Value::Bool(false));
            }
        } else {
            self.set("Q", Value::Bool(false));
            if !inp {
                self.set("ET", Value::Time(0));
            }
        }
        self.set("_M", Value::Bool(inp));
    }
}

/// The standard block with this (upper-case) name.
pub(crate) fn kind_of(name: &str) -> Option<FbKind> {
    Some(match name {
        "TON" => FbKind::Ton,
        "TOF" => FbKind::Tof,
        "TP" => FbKind::Tp,
        "R_TRIG" => FbKind::RTrig,
        "F_TRIG" => FbKind::FTrig,
        "CTU" => FbKind::Ctu,
        "CTD" => FbKind::Ctd,
        "CTUD" => FbKind::Ctud,
        "SR" => FbKind::Sr,
        "RS" => FbKind::Rs,
        _ => return None,
    })
}
