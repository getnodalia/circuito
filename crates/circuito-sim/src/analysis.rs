// SPDX-License-Identifier: MIT OR Apache-2.0
//! The analyses: `.op`, `.dc`, `.ac` and `.tran`.

use nodalia_numerics::Complex64;

use circuito_core::netlist::{Analysis, Netlist, Sweep};
use circuito_core::value::format_value;

use crate::compile::{Circuit, Dev, Sig, NONE};
use crate::devices::{bjt_eval, bjt_rbb, diode_iv};
use crate::engine::{v, Ctx, Mode, Solver, State, Stats};
use crate::error::SimError;
use crate::linear::Factors;
use crate::options::{Control, Integration, Options};
use crate::result::{AnalysisResult, Kind, RunInfo, Signal, Table, Unit, Values};
use crate::sparse::Pattern;

/// Most samples (points times signals) a result may hold.
pub const MAX_SAMPLES: usize = 40_000_000;

/// Newton iterations per time point in the second attempt at a failed analysis.
const CAREFUL_ITL4: usize = 100;

const ENGINE: &str = concat!("circuito-sim ", env!("CARGO_PKG_VERSION"));

/// Run one analysis of `netlist`.
///
/// # Errors
/// An invalid request, a netlist the simulator cannot build, a topology that has no solution, a
/// failure to converge, or cancellation. The message names the element or node involved.
pub fn simulate(
    netlist: &Netlist,
    analysis: &Analysis,
    options: &Options,
    control: &Control,
) -> Result<AnalysisResult, SimError> {
    options.validate()?;
    analysis.validate()?;
    match attempt(netlist, analysis, options, control) {
        // A hard circuit can defeat the plain pivoting or the iteration limit: try once more,
        // carefully, and keep the first error if that fails too.
        Err(first @ (SimError::StepTooSmall { .. } | SimError::NoConvergence { .. })) => {
            // ngspice never allows fewer than this per time point, whatever ITL4 says.
            let patient = Options {
                itl4: options.itl4.max(CAREFUL_ITL4),
                ..options.clone()
            };
            match attempt(netlist, analysis, &patient, &control.careful()) {
                Ok(mut result) => {
                    result.info.warnings.push(format!(
                        "solved with equilibrated equations and at least {CAREFUL_ITL4} iterations per time point, after a first attempt failed: {first}"
                    ));
                    Ok(result)
                }
                Err(SimError::Cancelled) => Err(SimError::Cancelled),
                Err(_) => Err(first),
            }
        }
        done => done,
    }
}

/// One attempt at an analysis.
fn attempt(
    netlist: &Netlist,
    analysis: &Analysis,
    options: &Options,
    control: &Control,
) -> Result<AnalysisResult, SimError> {
    match analysis {
        Analysis::Op => run_op(netlist, options, control),
        Analysis::Dc {
            source,
            start,
            stop,
            step,
        } => run_dc(netlist, source, *start, *stop, *step, options, control),
        Analysis::Ac {
            sweep,
            points,
            fstart,
            fstop,
        } => run_ac(netlist, *sweep, *points, *fstart, *fstop, options, control),
        Analysis::Tran {
            tstep,
            tstop,
            tstart,
            tmax,
            uic,
        } => run_tran(
            netlist, *tstep, *tstop, *tstart, *tmax, *uic, options, control,
        ),
        Analysis::Tf { output, source } => run_tf(netlist, output, source, options, control),
        Analysis::Pz { output, source } => run_pz(netlist, output, source, options, control),
        Analysis::Sens { output } => run_sens(netlist, output, options, control),
        Analysis::Noise {
            output,
            reference,
            source,
            sweep,
            points,
            fstart,
            fstop,
        } => run_noise(
            netlist,
            &NoiseRequest {
                card: analysis.to_string(),
                output,
                reference: reference.as_deref(),
                source,
                sweep: *sweep,
                points: *points,
                fstart: *fstart,
                fstop: *fstop,
            },
            options,
            control,
        ),
    }
}

/// Run every analysis the netlist asks for, with the options its `.options` cards set. Each
/// analysis succeeds or fails on its own.
///
/// # Errors
/// An `.options` value out of range.
pub fn simulate_all(
    netlist: &Netlist,
    control: &Control,
) -> Result<Vec<Result<AnalysisResult, SimError>>, SimError> {
    let opts = Options::from_netlist(netlist)?;
    Ok(netlist
        .analyses
        .iter()
        .map(|a| simulate(netlist, a, &opts, control))
        .collect())
}

/// One run of a `.step`: the value the target had, and what the analysis made of it.
#[derive(Debug, Clone, PartialEq)]
pub struct StepRun {
    /// The element (or `TEMP`) that was stepped.
    pub target: String,
    /// Its value in this run.
    pub value: f64,
    /// The analysis with that value. Each value succeeds or fails on its own.
    pub result: Result<AnalysisResult, SimError>,
}

/// Run `analysis` once per value of the netlist's `.step`.
///
/// The runs are in the order the `.step` card gives. A value the circuit cannot be simulated
/// with (a singular matrix, no convergence) fails its own run and the others still go ahead. The
/// total number of samples over all the runs is capped at [`MAX_SAMPLES`]: runs past it fail
/// with a message saying so.
///
/// # Errors
/// The netlist has no `.step`, or an option or the analysis request is out of range.
pub fn simulate_steps(
    netlist: &Netlist,
    analysis: &Analysis,
    control: &Control,
) -> Result<Vec<StepRun>, SimError> {
    let Some(step) = &netlist.step else {
        return Err(SimError::Invalid("the netlist has no .step card".into()));
    };
    analysis.validate()?;
    let mut samples = 0usize;
    let mut runs = Vec::with_capacity(step.values.len());
    let total = step.values.len();
    for (index, &value) in step.values.iter().enumerate() {
        let part = control.slice(index, total);
        let result = if samples > MAX_SAMPLES {
            Err(SimError::Invalid(format!(
                "the runs of the .step hold more than {MAX_SAMPLES} samples between them; use fewer values or a coarser analysis"
            )))
        } else {
            netlist
                .step_run(index)
                .map_err(|e| SimError::Netlist(e.to_string()))
                .and_then(|n| {
                    let options = Options::from_netlist(&n)?;
                    simulate(&n, analysis, &options, &part)
                })
        };
        if let Ok(r) = &result {
            samples = samples.saturating_add(
                r.table
                    .axis
                    .len()
                    .saturating_mul(r.table.signals.len().max(1)),
            );
        }
        runs.push(StepRun {
            target: step.target.clone(),
            value,
            result,
        });
        if control.check().is_err() {
            break;
        }
    }
    Ok(runs)
}

/// Most points a combined `.step` result puts on a shared axis when the runs' own axes differ.
const COMBINED_POINTS: usize = 4000;

/// Merge the runs of a `.step` into one result, so a plot can draw the family of curves: every
/// signal of every run, named `V(out) [R2=1k]`.
///
/// When the runs share one axis (`.op`, `.dc`, `.ac`) the samples are the solver's own. A
/// transient picks its own time points for each value, so then the runs are resampled by linear
/// interpolation onto one uniform axis over the time they all cover, and the result says so in
/// its warnings. A run that failed is left out and named in the warnings.
///
/// # Errors
/// Every run failed (the first failure is returned), or the runs' axes differ and a signal is a
/// phasor.
pub fn combine_steps(runs: &[StepRun]) -> Result<AnalysisResult, SimError> {
    let ok: Vec<(&StepRun, &AnalysisResult)> = runs
        .iter()
        .filter_map(|r| r.result.as_ref().ok().map(|x| (r, x)))
        .collect();
    let Some((_, first)) = ok.first() else {
        return Err(runs
            .iter()
            .find_map(|r| r.result.as_ref().err().cloned())
            .unwrap_or_else(|| SimError::Invalid("the .step has no runs".into())));
    };
    let mut info = first.info.clone();
    info.analysis = format!(
        "{} over {} values of {}",
        info.analysis,
        runs.len(),
        runs.first().map_or("", |r| r.target.as_str())
    );
    info.newton_iterations = ok.iter().map(|(_, r)| r.info.newton_iterations).sum();
    info.factorizations = ok.iter().map(|(_, r)| r.info.factorizations).sum();
    info.accepted_steps = ok.iter().map(|(_, r)| r.info.accepted_steps).sum();
    info.rejected_steps = ok.iter().map(|(_, r)| r.info.rejected_steps).sum();
    info.warnings = Vec::new();
    for r in runs {
        if let Err(e) = &r.result {
            info.warnings.push(format!(
                "{} = {} was left out: {e}",
                r.target,
                format_value(r.value)
            ));
        }
    }
    let shared = ok.iter().all(|(_, r)| r.table.axis == first.table.axis);
    let axis: Vec<f64> = if shared {
        first.table.axis.clone()
    } else {
        let lo = ok
            .iter()
            .filter_map(|(_, r)| r.table.axis.first().copied())
            .fold(f64::NEG_INFINITY, f64::max);
        let hi = ok
            .iter()
            .filter_map(|(_, r)| r.table.axis.last().copied())
            .fold(f64::INFINITY, f64::min);
        let longest = ok
            .iter()
            .map(|(_, r)| r.table.axis.len())
            .max()
            .unwrap_or(2);
        let n = longest.clamp(2, COMBINED_POINTS);
        if !(lo.is_finite() && hi.is_finite() && hi > lo) {
            return Err(SimError::Invalid(
                "the runs of the .step have no stretch of the axis in common".into(),
            ));
        }
        info.warnings.push(format!(
            "each value picks its own time points, so the runs are shown on {n} evenly spaced points from {} to {} (linear interpolation)",
            format_value(lo),
            format_value(hi)
        ));
        (0..n)
            .map(|i| lo + (hi - lo) * i as f64 / (n - 1) as f64)
            .collect()
    };
    let mut signals = Vec::new();
    for (run, r) in &ok {
        let tag = format!("[{}={}]", run.target, format_value(run.value));
        for sig in &r.table.signals {
            let values = match (&sig.values, shared) {
                (v, true) => v.clone(),
                (Values::Real(v), false) => Values::Real(
                    axis.iter()
                        .map(|&x| interpolate(&r.table.axis, v, x))
                        .collect(),
                ),
                (Values::Complex(_), false) => {
                    return Err(SimError::Invalid(
                        "the runs of the .step have different axes and complex signals".into(),
                    ))
                }
            };
            signals.push(Signal {
                name: format!("{} {tag}", sig.name),
                unit: sig.unit,
                values,
            });
        }
    }
    Ok(AnalysisResult {
        kind: first.kind,
        table: Table {
            axis_name: first.table.axis_name.clone(),
            axis,
            signals,
        },
        info,
    })
}

/// `y` at `x` by linear interpolation over a non-decreasing `xs`, clamped at the ends.
fn interpolate(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    let i = xs.partition_point(|&a| a <= x);
    match (
        i.checked_sub(1).and_then(|k| xs.get(k).zip(ys.get(k))),
        xs.get(i).zip(ys.get(i)),
    ) {
        (Some((&x0, &y0)), Some((&x1, &y1))) if x1 > x0 => y0 + (y1 - y0) * (x - x0) / (x1 - x0),
        (Some((_, &y0)), _) => y0,
        (None, Some((_, &y1))) => y1,
        (None, None) => 0.0,
    }
}

/// The frequencies of an `.ac` sweep: `points` per decade or octave (inclusive of `fstart`,
/// stopping at the last value not above `fstop`), or `points` evenly spaced values.
#[must_use]
pub fn ac_frequencies(sweep: Sweep, points: u32, fstart: f64, fstop: f64) -> Vec<f64> {
    let np = f64::from(points.max(1));
    match sweep {
        Sweep::Lin => {
            if points <= 1 {
                vec![fstart]
            } else {
                (0..points)
                    .map(|i| fstart + (fstop - fstart) * f64::from(i) / (np - 1.0))
                    .collect()
            }
        }
        Sweep::Dec | Sweep::Oct => {
            let base: f64 = if sweep == Sweep::Dec { 10.0 } else { 2.0 };
            let span = (fstop / fstart).ln() / base.ln();
            let n = (span * np + 1e-9).floor().max(0.0) as usize;
            (0..=n).map(|i| fstart * base.powf(i as f64 / np)).collect()
        }
    }
}

/// Boltzmann's constant, J/K (exact since 2019).
const K_B: f64 = 1.380_649e-23;
/// The elementary charge, C (exact since 2019).
const Q_E: f64 = 1.602_176_634e-19;

struct NoiseRequest<'a> {
    /// The card as written back.
    card: String,
    output: &'a str,
    reference: Option<&'a str>,
    source: &'a str,
    sweep: Sweep,
    points: u32,
    fstart: f64,
    fstop: f64,
}

/// One independent noise current: between unknowns `a` and `b` with a one-sided power spectral
/// density `psd` in A^2/Hz, belonging to the element `owner`.
struct NoiseSource {
    a: usize,
    b: usize,
    psd: f64,
    owner: String,
}

/// The unknown of a node by name, ignoring case; ground is `NONE`.
fn node_unknown(ckt: &Circuit, name: &str) -> Result<usize, SimError> {
    if name == "0" || name.eq_ignore_ascii_case("gnd") {
        return Ok(NONE);
    }
    ckt.node_plain
        .iter()
        .position(|n| n.eq_ignore_ascii_case(name))
        .ok_or_else(|| SimError::Invalid(format!(".noise: there is no node `{name}`")))
}

/// Thermal noise of every resistance and shot noise of every diode at the operating point `x`,
/// at `temp_c` degrees Celsius. Transistor channels are not modelled: they are named in the
/// second value so the result can say what it leaves out.
fn noise_sources(ckt: &Circuit, x: &[f64], temp_c: f64) -> (Vec<NoiseSource>, Vec<String>) {
    let four_kt = 4.0 * K_B * (temp_c + 273.15);
    let mut out = Vec::new();
    let mut left_out = Vec::new();
    let thermal = |out: &mut Vec<NoiseSource>, a: usize, b: usize, g: f64, owner: &str| {
        if g.is_finite() && g > 0.0 {
            out.push(NoiseSource {
                a,
                b,
                psd: four_kt * g,
                owner: owner.to_string(),
            });
        }
    };
    for (i, d) in ckt.devs.iter().enumerate() {
        let name = ckt.dev_names.get(i).map_or("", String::as_str);
        match d {
            Dev::R { a, b, g } => thermal(&mut out, *a, *b, *g, name),
            // A PSpice switch is a resistance: its conductance is how its current moves with
            // the voltage across it.
            Dev::B {
                p,
                n,
                expr,
                cols,
                temp,
                ..
            } if ckt.resistive.contains(&i) => {
                let at: Vec<f64> = cols.iter().map(|c| v(x, *c)).collect();
                if let Ok(d) = expr.eval(&at, 0.0, *temp) {
                    thermal(&mut out, *p, *n, d.g.first().copied().unwrap_or(0.0), name);
                }
            }
            Dev::D {
                a, ai, c, rs_g, p, ..
            } => {
                thermal(&mut out, *a, *ai, *rs_g, name);
                let vd = x.get(*ai).copied().unwrap_or(0.0) - x.get(*c).copied().unwrap_or(0.0);
                let (id, _) = diode_iv(p, vd);
                if id.is_finite() {
                    out.push(NoiseSource {
                        a: *ai,
                        b: *c,
                        psd: 2.0 * Q_E * id.abs(),
                        owner: name.to_string(),
                    });
                }
            }
            Dev::Q {
                c,
                cx,
                b,
                bx,
                e,
                ex,
                rc_g,
                re_g,
                p,
                pol,
                ..
            } => {
                thermal(&mut out, *c, *cx, *rc_g, name);
                if p.rb > 0.0 {
                    // The base resistance at this operating point.
                    let at = |i: &usize| x.get(*i).copied().unwrap_or(0.0);
                    let ev = bjt_eval(p, pol * (at(bx) - at(ex)), pol * (at(bx) - at(cx)));
                    thermal(&mut out, *b, *bx, 1.0 / bjt_rbb(p, &ev), name);
                }
                thermal(&mut out, *e, *ex, *re_g, name);
                left_out.push(name.to_string());
            }
            Dev::M {
                d,
                dx,
                s,
                sx,
                rd_g,
                rs_g,
                ..
            } => {
                thermal(&mut out, *d, *dx, *rd_g, name);
                thermal(&mut out, *s, *sx, *rs_g, name);
                left_out.push(name.to_string());
            }
            _ => {}
        }
    }
    (out, left_out)
}

fn run_noise(
    netlist: &Netlist,
    req: &NoiseRequest<'_>,
    opts: &Options,
    ctl: &Control,
) -> Result<AnalysisResult, SimError> {
    let ckt = Circuit::compile(netlist, opts, false)?;
    ckt.check_topology(true)?;
    let out_i = node_unknown(&ckt, req.output)?;
    let ref_i = match req.reference {
        Some(r) => node_unknown(&ckt, r)?,
        None => NONE,
    };
    if out_i == ref_i {
        return Err(SimError::Invalid(
            ".noise: the output and its reference are the same node".into(),
        ));
    }
    let src_dev = ckt
        .sources
        .get(&req.source.to_uppercase())
        .and_then(|&i| ckt.devs.get(i))
        .ok_or_else(|| {
            SimError::Invalid(format!(
                ".noise: `{}` is not a voltage or current source of the circuit",
                req.source
            ))
        })?;
    let n = ckt.n;
    // The unit stimulus of the input source: its noise is referred to this.
    let mut stim = vec![Complex64::new(0.0, 0.0); n];
    let current_input = match src_dev {
        Dev::V { br, .. } => {
            if let Some(slot) = stim.get_mut(*br) {
                *slot = Complex64::new(1.0, 0.0);
            }
            false
        }
        Dev::I { p, n: nn, .. } => {
            if *p != NONE {
                if let Some(slot) = stim.get_mut(*p) {
                    *slot -= Complex64::new(1.0, 0.0);
                }
            }
            if *nn != NONE {
                if let Some(slot) = stim.get_mut(*nn) {
                    *slot += Complex64::new(1.0, 0.0);
                }
            }
            true
        }
        _ => {
            return Err(SimError::Invalid(format!(
                ".noise: `{}` is not a voltage or current source",
                req.source
            )))
        }
    };
    let freqs = ac_frequencies(req.sweep, req.points, req.fstart, req.fstop);
    let mut s = Solver::new(&ckt, opts, ctl);
    let mut st = State::new(&ckt);
    let base = Ctx::dc(opts.gmin);
    s.dc_op(&mut st, &base, ".noise (operating point)")?;
    s.asm.clear();
    let mut lim = st.lim.clone();
    let lin = Ctx {
        limit: false,
        ..base
    };
    ckt.assemble(&st.x, &mut lim, &st.sw_on, &lin, &mut s.asm);
    let (pattern, g, c) = Pattern::union(&s.asm.g, &s.asm.c);
    let order = pattern.minimum_degree();
    let (sources, left_out) = noise_sources(&ckt, &st.x, opts.temp);
    let mut owners: Vec<String> = Vec::new();
    for src in &sources {
        if !owners.contains(&src.owner) {
            owners.push(src.owner.clone());
        }
    }
    if freqs.len().saturating_mul(owners.len() + 2) > MAX_SAMPLES {
        return Err(SimError::TooLarge(format!(
            "the sweep would store {} points of {} signals",
            freqs.len(),
            owners.len() + 2
        )));
    }
    let mut onoise = Vec::with_capacity(freqs.len());
    let mut inoise = Vec::with_capacity(freqs.len());
    let mut per_owner: Vec<Vec<f64>> = vec![Vec::with_capacity(freqs.len()); owners.len()];
    for (fi, &f) in freqs.iter().enumerate() {
        ctl.check()?;
        let w = std::f64::consts::TAU * f;
        let data: Vec<Complex64> = g
            .iter()
            .zip(&c)
            .map(|(&gi, &ci)| Complex64::new(gi, w * ci))
            .collect();
        let lu = Factors::assembled(&pattern, data, &order, ctl.careful).map_err(|e| match e {
            nodalia_numerics::NumError::Singular { column } => ckt.singular_error(column),
            other => SimError::Invalid(other.to_string()),
        })?;
        s.stats.factorizations += 1;
        let transfer = |rhs: &[Complex64]| -> Result<Complex64, SimError> {
            let x = lu
                .solve(rhs)
                .map_err(|e| SimError::Invalid(e.to_string()))?;
            let at = |i: usize| {
                if i == NONE {
                    Complex64::new(0.0, 0.0)
                } else {
                    x.get(i).copied().unwrap_or(Complex64::new(0.0, 0.0))
                }
            };
            Ok(at(out_i) - at(ref_i))
        };
        let gain = transfer(&stim)?.norm();
        let mut total = 0.0;
        let mut by_owner = vec![0.0; owners.len()];
        for src in &sources {
            let mut rhs = vec![Complex64::new(0.0, 0.0); n];
            if src.a != NONE {
                if let Some(slot) = rhs.get_mut(src.a) {
                    *slot += Complex64::new(1.0, 0.0);
                }
            }
            if src.b != NONE {
                if let Some(slot) = rhs.get_mut(src.b) {
                    *slot -= Complex64::new(1.0, 0.0);
                }
            }
            let h = transfer(&rhs)?.norm();
            let power = src.psd * h * h;
            total += power;
            if let Some(k) = owners.iter().position(|o| *o == src.owner) {
                if let Some(slot) = by_owner.get_mut(k) {
                    *slot += power;
                }
            }
        }
        if !total.is_finite() {
            return Err(SimError::NonFinite(format!("the noise at {f} Hz")));
        }
        onoise.push(total.sqrt());
        inoise.push(if gain > 0.0 {
            total.sqrt() / gain
        } else {
            f64::INFINITY
        });
        for (col, p) in per_owner.iter_mut().zip(by_owner) {
            col.push(p.sqrt());
        }
        ctl.report((fi + 1) as f64 / freqs.len() as f64);
    }
    let density = if current_input {
        Unit::AmpPerRootHz
    } else {
        Unit::VoltPerRootHz
    };
    let mut signals = vec![
        Signal {
            name: "onoise".into(),
            unit: Unit::VoltPerRootHz,
            values: Values::Real(onoise),
        },
        Signal {
            name: "inoise".into(),
            unit: density,
            values: Values::Real(inoise),
        },
    ];
    for (owner, vals) in owners.iter().zip(per_owner) {
        signals.push(Signal {
            name: format!("onoise({owner})"),
            unit: Unit::VoltPerRootHz,
            values: Values::Real(vals),
        });
    }
    let mut warnings = model_warnings(netlist);
    if !left_out.is_empty() {
        warnings.push(format!(
            "the noise of the transistor channel and junctions of {} is not modelled; only their series resistances count",
            left_out.join(", ")
        ));
    }
    let info = make_info(
        opts,
        req.card.clone(),
        &s.stats,
        dc_method_name(s.stats.dc_rank).into(),
        None,
        None,
        warnings,
    );
    Ok(AnalysisResult {
        kind: Kind::Noise,
        table: Table {
            axis_name: "frequency".into(),
            axis: freqs,
            signals,
        },
        info,
    })
}

/// `.tf`: the DC small-signal gain from `source` to V(`output`), the resistance the source sees
/// and the resistance at the output, all linearised at the operating point.
///
/// The conductance matrix of the linearised circuit is the one the AC analysis uses at ω = 0, so
/// capacitors are open and inductors are short. Independent sources are zero for the output
/// resistance (voltage sources short, current sources open), as in the definition.
fn run_tf(
    netlist: &Netlist,
    output: &str,
    source: &str,
    opts: &Options,
    ctl: &Control,
) -> Result<AnalysisResult, SimError> {
    let ckt = Circuit::compile(netlist, opts, false)?;
    ckt.check_topology(true)?;
    let out_i = node_unknown(&ckt, output)
        .map_err(|_| SimError::Invalid(format!(".tf: there is no node `{output}`")))?;
    if out_i == NONE {
        return Err(SimError::Invalid(
            ".tf: the output node is ground, which is always 0 V".into(),
        ));
    }
    let src_dev = ckt
        .sources
        .get(&source.to_uppercase())
        .and_then(|&i| ckt.devs.get(i))
        .ok_or_else(|| {
            SimError::Invalid(format!(
                ".tf: `{source}` is not a voltage or current source of the circuit"
            ))
        })?;
    let n = ckt.n;
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let mut stim = vec![zero; n];
    // Where to read the input resistance from the unit response: a voltage source reports it
    // through its branch current, a current source through the voltage across it.
    enum Input {
        Voltage { br: usize },
        Current { p: usize, n: usize },
    }
    let input = match src_dev {
        Dev::V { br, .. } => {
            if let Some(slot) = stim.get_mut(*br) {
                *slot = one;
            }
            Input::Voltage { br: *br }
        }
        Dev::I { p, n: nn, .. } => {
            if *p != NONE {
                if let Some(slot) = stim.get_mut(*p) {
                    *slot -= one;
                }
            }
            if *nn != NONE {
                if let Some(slot) = stim.get_mut(*nn) {
                    *slot += one;
                }
            }
            Input::Current { p: *p, n: *nn }
        }
        _ => {
            return Err(SimError::Invalid(format!(
                ".tf: `{source}` is not a voltage or current source"
            )))
        }
    };
    let mut s = Solver::new(&ckt, opts, ctl);
    let mut st = State::new(&ckt);
    let base = Ctx::dc(opts.gmin);
    s.dc_op(&mut st, &base, ".tf (operating point)")?;
    s.asm.clear();
    let mut lim = st.lim.clone();
    let lin = Ctx {
        limit: false,
        ..base
    };
    ckt.assemble(&st.x, &mut lim, &st.sw_on, &lin, &mut s.asm);
    let (pattern, g, _) = Pattern::union(&s.asm.g, &s.asm.c);
    let order = pattern.minimum_degree();
    let data: Vec<Complex64> = g.iter().map(|&gi| Complex64::new(gi, 0.0)).collect();
    let lu = Factors::assembled(&pattern, data, &order, ctl.careful).map_err(|e| match e {
        nodalia_numerics::NumError::Singular { column } => ckt.singular_error(column),
        other => SimError::Invalid(other.to_string()),
    })?;
    s.stats.factorizations += 1;
    let at = |x: &[Complex64], i: usize| -> f64 {
        if i == NONE {
            0.0
        } else {
            x.get(i).map_or(0.0, |z| z.re)
        }
    };
    let solve = |rhs: &[Complex64]| -> Result<Vec<Complex64>, SimError> {
        let x = lu
            .solve(rhs)
            .map_err(|e| SimError::Invalid(e.to_string()))?;
        if x.iter().any(|z| !z.re.is_finite()) {
            return Err(SimError::NonFinite("the .tf solution".into()));
        }
        Ok(x)
    };
    let x_in = solve(&stim)?;
    let gain = at(&x_in, out_i);
    let mut warnings = model_warnings(netlist);
    // A source that no current leaves or no voltage appears across has an infinite input
    // resistance; report the largest finite number, say so, and never a non-finite value.
    let open = 1.0e20;
    let rin = match input {
        Input::Voltage { br } => {
            let i = -at(&x_in, br);
            if i.abs() < 1.0e-30 {
                warnings.push(format!(
                    "{source} supplies no current: its input resistance is infinite and is reported as {open:e}"
                ));
                open
            } else {
                1.0 / i
            }
        }
        Input::Current { p, n: nn } => {
            let v = at(&x_in, nn) - at(&x_in, p);
            if v.abs() < 1.0e-30 {
                warnings.push(format!(
                    "no voltage appears across {source}: its input resistance is zero"
                ));
                0.0
            } else {
                v
            }
        }
    };
    let mut probe = vec![zero; n];
    if let Some(slot) = probe.get_mut(out_i) {
        *slot = one;
    }
    let x_out = solve(&probe)?;
    let rout = at(&x_out, out_i);
    let info = make_info(
        opts,
        format!(".tf V({output}) {}", source.to_uppercase()),
        &s.stats,
        dc_method_name(s.stats.dc_rank).into(),
        None,
        None,
        warnings,
    );
    let upper = source.to_uppercase();
    let out_name = format!("V({})", output.to_uppercase());
    let signal = |name: String, unit: Unit, value: f64| Signal {
        name,
        unit,
        values: Values::Real(vec![value]),
    };
    Ok(AnalysisResult {
        kind: Kind::Tf,
        table: Table {
            axis_name: "tf".into(),
            axis: vec![0.0],
            signals: vec![
                signal(format!("{out_name}/{upper}"), Unit::Ratio, gain),
                signal(format!("Rin({upper})"), Unit::Ohm, rin),
                signal(format!("Rout({out_name})"), Unit::Ohm, rout),
            ],
        },
        info,
    })
}

/// The most parameters `.sens` perturbs: each costs two operating-point solutions.
const MAX_SENS_PARAMS: usize = 500;
/// The relative perturbation of a parameter in `.sens`.
const SENS_STEP: f64 = 1.0e-4;

/// `.sens V(out)`: the DC sensitivity of a node voltage to the value of every resistor and every
/// independent source.
///
/// Each parameter is moved by `±SENS_STEP` of its value (an absolute 1e-4 V or 1e-7 A step for a
/// source that is zero) and the operating point solved again with tightened tolerances; the
/// sensitivity is the central difference. That is the derivative of the full nonlinear solution,
/// not of a linearisation, and it needs no knowledge of the device models. The truncation error
/// of a central difference is of order `SENS_STEP²`. Capacitors and inductors have no effect at
/// DC and semiconductor model parameters are not perturbed.
fn run_sens(
    netlist: &Netlist,
    output: &str,
    opts: &Options,
    ctl: &Control,
) -> Result<AnalysisResult, SimError> {
    use circuito_core::netlist::Element;
    let tight = Options {
        reltol: opts.reltol.min(1.0e-9),
        vntol: opts.vntol.min(1.0e-12),
        abstol: opts.abstol.min(1.0e-15),
        ..opts.clone()
    };
    let work = std::cell::Cell::new((0_usize, 0_usize));
    let read = |n: &Netlist| -> Result<f64, SimError> {
        let r = simulate(n, &Analysis::Op, &tight, ctl)?;
        let (it, fa) = work.get();
        work.set((it + r.info.newton_iterations, fa + r.info.factorizations));
        let want = format!("V({output})");
        r.table
            .signal(&want)
            .and_then(|s| s.real(0))
            .ok_or_else(|| SimError::Invalid(format!(".sens: there is no node `{output}`")))
    };
    let base_netlist = Netlist {
        step: None,
        ..netlist.clone()
    };
    let base_value = read(&base_netlist)?;
    // The parameters: name, value, unit of the sensitivity.
    let mut params: Vec<(String, f64, Unit)> = Vec::new();
    for e in &netlist.elements {
        match e {
            Element::Resistor { name, value, .. } => {
                params.push((name.clone(), *value, Unit::VoltPerOhm));
            }
            Element::VSource { name, source, .. } => {
                params.push((name.clone(), source.dc_value(), Unit::Ratio));
            }
            Element::ISource { name, source, .. } => {
                params.push((name.clone(), source.dc_value(), Unit::Ohm));
            }
            _ => {}
        }
    }
    if params.len() > MAX_SENS_PARAMS {
        return Err(SimError::TooLarge(format!(
            ".sens perturbs up to {MAX_SENS_PARAMS} resistors and sources; this circuit has {}",
            params.len()
        )));
    }
    let out_name = format!("V({})", output.to_uppercase());
    let mut signals = vec![Signal {
        name: out_name.clone(),
        unit: Unit::Volt,
        values: Values::Real(vec![base_value]),
    }];
    let mut warnings = model_warnings(netlist);
    for (name, value, unit) in &params {
        ctl.check()?;
        let h = if *value != 0.0 {
            SENS_STEP * value.abs()
        } else if *unit == Unit::Ohm {
            1.0e-7
        } else {
            1.0e-4
        };
        let vary = |v: f64| -> Result<f64, SimError> {
            let n = base_netlist
                .with_step_value(name, v)
                .map_err(|e| SimError::Invalid(format!(".sens: {name}: {e}")))?;
            read(&n)
        };
        let d = (vary(value + h)? - vary(value - h)?) / (2.0 * h);
        if !d.is_finite() {
            return Err(SimError::NonFinite(format!("the sensitivity to {name}")));
        }
        signals.push(Signal {
            name: format!("d{out_name}/d{name}"),
            unit: *unit,
            values: Values::Real(vec![d]),
        });
        signals.push(Signal {
            name: format!("{name}*d{out_name}/d{name}"),
            unit: Unit::Volt,
            values: Values::Real(vec![d * value]),
        });
    }
    if params.is_empty() {
        warnings.push("the circuit has no resistors or independent sources to perturb".into());
    }
    let (newton_iterations, factorizations) = work.get();
    let stats = Stats {
        newton_iterations,
        factorizations,
        ..Stats::default()
    };
    let info = make_info(
        opts,
        format!(".sens V({output})"),
        &stats,
        "newton".into(),
        None,
        None,
        warnings,
    );
    Ok(AnalysisResult {
        kind: Kind::Sens,
        table: Table {
            axis_name: "sens".into(),
            axis: vec![0.0],
            signals,
        },
        info,
    })
}

/// The most unknowns `.pz` accepts: it forms and solves dense eigenproblems of that order.
const MAX_PZ_ORDER: usize = 400;

/// `.pz V(out) source`: the poles and zeros of the small-signal transfer function from `source`
/// to `V(out)` at the DC operating point, reduced to its energy-storing states by [`crate::pz`].
fn run_pz(
    netlist: &Netlist,
    output: &str,
    source: &str,
    opts: &Options,
    ctl: &Control,
) -> Result<AnalysisResult, SimError> {
    let ckt = Circuit::compile(netlist, opts, false)?;
    ckt.check_topology(true)?;
    let out_i = node_unknown(&ckt, output)
        .map_err(|_| SimError::Invalid(format!(".pz: there is no node `{output}`")))?;
    if out_i == NONE {
        return Err(SimError::Invalid(
            ".pz: the output node is ground, which is always 0 V".into(),
        ));
    }
    let src_dev = ckt
        .sources
        .get(&source.to_uppercase())
        .and_then(|&i| ckt.devs.get(i))
        .ok_or_else(|| {
            SimError::Invalid(format!(
                ".pz: `{source}` is not a voltage or current source of the circuit"
            ))
        })?;
    let n = ckt.n;
    if n > MAX_PZ_ORDER {
        return Err(SimError::TooLarge(format!(
            ".pz works on circuits of up to {MAX_PZ_ORDER} unknowns; this one has {n}"
        )));
    }
    let mut stim = vec![0.0; n];
    match src_dev {
        Dev::V { br, .. } => {
            if let Some(slot) = stim.get_mut(*br) {
                *slot = 1.0;
            }
        }
        Dev::I { p, n: nn, .. } => {
            if *p != NONE {
                if let Some(slot) = stim.get_mut(*p) {
                    *slot -= 1.0;
                }
            }
            if *nn != NONE {
                if let Some(slot) = stim.get_mut(*nn) {
                    *slot += 1.0;
                }
            }
        }
        _ => {
            return Err(SimError::Invalid(format!(
                ".pz: `{source}` is not a voltage or current source"
            )))
        }
    }
    let mut s = Solver::new(&ckt, opts, ctl);
    let mut st = State::new(&ckt);
    let base = Ctx::dc(opts.gmin);
    s.dc_op(&mut st, &base, ".pz (operating point)")?;
    s.asm.clear();
    let mut lim = st.lim.clone();
    let lin = Ctx {
        limit: false,
        ..base
    };
    ckt.assemble(&st.x, &mut lim, &st.sw_on, &lin, &mut s.asm);
    let (g, c) = (s.asm.g.to_dense(), s.asm.c.to_dense());
    let mut warnings = model_warnings(netlist);
    let roots = crate::pz::poles_zeros(&g, &c, n, &stim, out_i)
        .map_err(|e| SimError::Invalid(format!(".pz: {e}")))?;
    if roots.order == 0 {
        warnings
            .push("the circuit has no reactive elements: it has no finite poles or zeros".into());
    }
    if roots.null_transfer {
        warnings.push(format!(
            "no signal passes from {source} to V({output}): the transfer function is zero"
        ));
    }
    if ckt.devs.iter().any(|d| {
        !matches!(
            d,
            Dev::R { .. } | Dev::V { .. } | Dev::I { .. } | Dev::C { .. } | Dev::L { .. }
        )
    }) {
        warnings.push(
            "nonlinear devices are replaced by their small-signal model at the operating point"
                .into(),
        );
    }
    let (mut poles, mut zeros) = (roots.poles, roots.zeros);
    let key = |z: &Complex64| (z.norm(), -z.re);
    let order = |a: &Complex64, b: &Complex64| {
        let (ka, kb) = (key(a), key(b));
        ka.0.total_cmp(&kb.0).then(ka.1.total_cmp(&kb.1))
    };
    poles.sort_by(order);
    zeros.sort_by(order);
    let total = poles.len() + zeros.len();
    let mut axis = Vec::with_capacity(total);
    let (mut re, mut im, mut hz, mut kind) = (
        Vec::with_capacity(total),
        Vec::with_capacity(total),
        Vec::with_capacity(total),
        Vec::with_capacity(total),
    );
    for (i, (z, is_zero)) in poles
        .iter()
        .map(|z| (z, 0.0))
        .chain(zeros.iter().map(|z| (z, 1.0)))
        .enumerate()
    {
        axis.push((i + 1) as f64);
        re.push(z.re);
        im.push(z.im);
        hz.push(z.norm() / std::f64::consts::TAU);
        kind.push(is_zero);
    }
    let info = make_info(
        opts,
        format!(".pz V({output}) {}", source.to_uppercase()),
        &s.stats,
        dc_method_name(s.stats.dc_rank).into(),
        None,
        None,
        warnings,
    );
    let signal = |name: &str, unit: Unit, values: Vec<f64>| Signal {
        name: name.into(),
        unit,
        values: Values::Real(values),
    };
    Ok(AnalysisResult {
        kind: Kind::Pz,
        table: Table {
            axis_name: "pz".into(),
            axis,
            signals: vec![
                signal("Re(s)", Unit::RadPerSecond, re),
                signal("Im(s)", Unit::RadPerSecond, im),
                signal("|s|/2pi", Unit::Hertz, hz),
                signal("zero", Unit::Ratio, kind),
            ],
        },
        info,
    })
}

fn dc_method_name(rank: u8) -> &'static str {
    match rank {
        0 => "newton",
        1 => "gmin stepping",
        _ => "source stepping",
    }
}

fn make_info(
    opts: &Options,
    analysis: String,
    stats: &Stats,
    dc_method: String,
    integration: Option<String>,
    rcond: Option<f64>,
    warnings: Vec<String>,
) -> RunInfo {
    let mut w = warnings;
    w.extend(stats.warnings.iter().cloned());
    RunInfo {
        engine: ENGINE.to_string(),
        analysis,
        dc_method,
        integration,
        reltol: opts.reltol,
        abstol: opts.abstol,
        vntol: opts.vntol,
        gmin: opts.gmin,
        temp: opts.temp,
        newton_iterations: stats.newton_iterations,
        factorizations: stats.factorizations,
        accepted_steps: stats.accepted,
        rejected_steps: stats.rejected,
        rcond,
        warnings: w,
    }
}

fn model_warnings(n: &Netlist) -> Vec<String> {
    let mut out = Vec::new();
    for m in n.models.values() {
        for p in m.unknown_params() {
            out.push(format!(
                "model {}: parameter {p} is not used by the simulator and was ignored",
                m.name
            ));
        }
    }
    out
}

impl Circuit {
    fn sig_real(&self, s: &Sig, x: &[f64], gmin: f64, t: f64) -> f64 {
        match s {
            Sig::Node(i) | Sig::Branch(i) => v(x, *i),
            Sig::Res { a, b, g } => (v(x, *a) - v(x, *b)) * g,
            Sig::Diode { dev } => match self.devs.get(*dev) {
                Some(Dev::D { ai, c, p, .. }) => {
                    let vd = v(x, *ai) - v(x, *c);
                    diode_iv(p, vd).0 + gmin * vd
                }
                _ => 0.0,
            },
            Sig::Behav { dev } => match self.devs.get(*dev) {
                Some(Dev::B {
                    expr, cols, temp, ..
                }) => {
                    let xs: Vec<f64> = cols.iter().map(|c| v(x, *c)).collect();
                    expr.eval(&xs, t, *temp).map_or(f64::NAN, |d| d.v)
                }
                _ => 0.0,
            },
        }
    }

    fn sig_complex(&self, s: &Sig, x: &[Complex64]) -> Option<Complex64> {
        let at = |i: usize| {
            if i == NONE {
                Complex64::new(0.0, 0.0)
            } else {
                x.get(i).copied().unwrap_or(Complex64::new(0.0, 0.0))
            }
        };
        match s {
            Sig::Node(i) | Sig::Branch(i) => Some(at(*i)),
            Sig::Res { a, b, g } => Some((at(*a) - at(*b)) * *g),
            Sig::Diode { .. } | Sig::Behav { .. } => None,
        }
    }

    /// The charge of every storage slot at `st.x`, written into `st.store[..].q`.
    fn load_charges(&self, s: &mut Solver<'_>, st: &mut State, base: &Ctx) {
        s.asm.clear();
        let ctx = Ctx {
            limit: false,
            alpha: 0.0,
            beta: &[],
            ..*base
        };
        let mut lim = st.lim.clone();
        self.assemble(&st.x, &mut lim, &st.sw_on, &ctx, &mut s.asm);
        for ((slot, q), (volts, cap)) in st.store.iter_mut().zip(&s.asm.q).zip(&s.asm.path) {
            slot.q = *q;
            slot.v = *volts;
            slot.cap = *cap;
        }
    }
}

fn real_table(ckt: &Circuit, axis_name: &str, axis: Vec<f64>, cols: Vec<Vec<f64>>) -> Table {
    let signals = ckt
        .sigs
        .iter()
        .zip(cols)
        .map(|((name, unit, _), vals)| Signal {
            name: name.clone(),
            unit: *unit,
            values: Values::Real(vals),
        })
        .collect();
    Table {
        axis_name: axis_name.to_string(),
        axis,
        signals,
    }
}

fn run_op(netlist: &Netlist, opts: &Options, ctl: &Control) -> Result<AnalysisResult, SimError> {
    let ckt = Circuit::compile(netlist, opts, false)?;
    ckt.check_topology(true)?;
    let mut s = Solver::new(&ckt, opts, ctl);
    let mut st = State::new(&ckt);
    let base = Ctx::dc(opts.gmin);
    s.dc_op(&mut st, &base, ".op")?;
    let rcond = s.rcond_at(&mut st, &base);
    let mut warnings = model_warnings(netlist);
    if let Some(r) = rcond {
        if r < 1e-16 {
            warnings.push(format!(
                "the operating-point matrix is badly conditioned (reciprocal condition estimate {r:.1e}); the result may carry few correct digits"
            ));
        }
    }
    let cols = ckt
        .sigs
        .iter()
        .map(|(_, _, sig)| vec![ckt.sig_real(sig, &st.x, opts.gmin, 0.0)])
        .collect();
    let info = make_info(
        opts,
        ".op".into(),
        &s.stats,
        dc_method_name(s.stats.dc_rank).into(),
        None,
        rcond,
        warnings,
    );
    Ok(AnalysisResult {
        kind: Kind::Op,
        table: real_table(&ckt, "op", vec![0.0], cols),
        info,
    })
}

fn run_dc(
    netlist: &Netlist,
    source: &str,
    start: f64,
    stop: f64,
    step: f64,
    opts: &Options,
    ctl: &Control,
) -> Result<AnalysisResult, SimError> {
    let ckt = Circuit::compile(netlist, opts, false)?;
    let dev = *ckt
        .sources
        .get(&source.to_uppercase())
        .ok_or_else(|| SimError::UnknownSource(source.to_string()))?;
    ckt.check_topology(true)?;
    let count = ((stop - start).abs() / step + 1e-9).floor() as usize + 1;
    if count.saturating_mul(ckt.sigs.len().max(1)) > MAX_SAMPLES {
        return Err(SimError::TooLarge(format!(
            "the sweep would store {count} points of {} signals",
            ckt.sigs.len()
        )));
    }
    let dir = if stop >= start { 1.0 } else { -1.0 };
    let mut s = Solver::new(&ckt, opts, ctl);
    let mut st = State::new(&ckt);
    let mut axis = Vec::with_capacity(count);
    let mut cols: Vec<Vec<f64>> = vec![Vec::with_capacity(count); ckt.sigs.len()];
    for i in 0..count {
        ctl.check()?;
        let val = start + dir * step * i as f64;
        let base = Ctx {
            sweep: Some((dev, val)),
            ..Ctx::dc(opts.gmin)
        };
        s.dc_op(&mut st, &base, ".dc")?;
        axis.push(val);
        for (col, (_, _, sig)) in cols.iter_mut().zip(&ckt.sigs) {
            col.push(ckt.sig_real(sig, &st.x, opts.gmin, 0.0));
        }
        ctl.report((i + 1) as f64 / count as f64);
    }
    let info = make_info(
        opts,
        format!(".dc {source}"),
        &s.stats,
        dc_method_name(s.stats.dc_rank).into(),
        None,
        None,
        model_warnings(netlist),
    );
    Ok(AnalysisResult {
        kind: Kind::Dc,
        table: real_table(&ckt, &source.to_uppercase(), axis, cols),
        info,
    })
}

fn run_ac(
    netlist: &Netlist,
    sweep: Sweep,
    points: u32,
    fstart: f64,
    fstop: f64,
    opts: &Options,
    ctl: &Control,
) -> Result<AnalysisResult, SimError> {
    let ckt = Circuit::compile(netlist, opts, false)?;
    let mut have_ac = false;
    for d in &ckt.devs {
        if let Dev::V { source, .. } | Dev::I { source, .. } = d {
            if source.ac.is_some() {
                have_ac = true;
            }
        }
    }
    if !have_ac {
        return Err(SimError::Invalid("no source has an AC value: give one `ac <magnitude> [phase]` so there is a stimulus to analyse".into()));
    }
    ckt.check_topology(true)?;
    let freqs = ac_frequencies(sweep, points, fstart, fstop);
    let sig_idx: Vec<usize> = ckt
        .sigs
        .iter()
        .enumerate()
        .filter(|(_, (_, _, s))| !matches!(s, Sig::Diode { .. } | Sig::Behav { .. }))
        .map(|(i, _)| i)
        .collect();
    if freqs.len().saturating_mul(sig_idx.len().max(1)) > MAX_SAMPLES {
        return Err(SimError::TooLarge(format!(
            "the sweep would store {} points of {} signals",
            freqs.len(),
            sig_idx.len()
        )));
    }
    let mut s = Solver::new(&ckt, opts, ctl);
    let mut st = State::new(&ckt);
    let base = Ctx::dc(opts.gmin);
    s.dc_op(&mut st, &base, ".ac (operating point)")?;
    // Linearise at the operating point.
    s.asm.clear();
    let mut lim = st.lim.clone();
    let lin = Ctx {
        limit: false,
        ..base
    };
    ckt.assemble(&st.x, &mut lim, &st.sw_on, &lin, &mut s.asm);
    let (pattern, g, c) = Pattern::union(&s.asm.g, &s.asm.c);
    let order = pattern.minimum_degree();
    let n = ckt.n;
    let mut rhs = vec![Complex64::new(0.0, 0.0); n];
    for d in &ckt.devs {
        match d {
            Dev::V { br, source, .. } => {
                if let (Some(ac), Some(slot)) = (&source.ac, rhs.get_mut(*br)) {
                    *slot += Complex64::from_polar(ac.magnitude, ac.phase_deg.to_radians());
                }
            }
            Dev::I { p, n: nn, source } => {
                if let Some(ac) = &source.ac {
                    let ph = Complex64::from_polar(ac.magnitude, ac.phase_deg.to_radians());
                    if *p != NONE {
                        if let Some(slot) = rhs.get_mut(*p) {
                            *slot -= ph;
                        }
                    }
                    if *nn != NONE {
                        if let Some(slot) = rhs.get_mut(*nn) {
                            *slot += ph;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut cols: Vec<Vec<Complex64>> = vec![Vec::with_capacity(freqs.len()); sig_idx.len()];
    for (fi, &f) in freqs.iter().enumerate() {
        ctl.check()?;
        let w = std::f64::consts::TAU * f;
        let data: Vec<Complex64> = g
            .iter()
            .zip(&c)
            .map(|(&gi, &ci)| Complex64::new(gi, w * ci))
            .collect();
        let lu = Factors::assembled(&pattern, data, &order, ctl.careful).map_err(|e| match e {
            nodalia_numerics::NumError::Singular { column } => ckt.singular_error(column),
            other => SimError::Invalid(other.to_string()),
        })?;
        s.stats.factorizations += 1;
        let x = lu
            .solve(&rhs)
            .map_err(|e| SimError::Invalid(e.to_string()))?;
        if x.iter().any(|z| !z.re.is_finite() || !z.im.is_finite()) {
            return Err(SimError::NonFinite(format!("the AC solution at {f} Hz")));
        }
        for (col, &si) in cols.iter_mut().zip(&sig_idx) {
            let sig = ckt.sigs.get(si).map(|(_, _, s)| s);
            col.push(
                sig.and_then(|s| ckt.sig_complex(s, &x))
                    .unwrap_or(Complex64::new(0.0, 0.0)),
            );
        }
        ctl.report((fi + 1) as f64 / freqs.len() as f64);
    }
    let signals = sig_idx
        .iter()
        .zip(cols)
        .filter_map(|(&si, vals)| {
            ckt.sigs.get(si).map(|(name, unit, _)| Signal {
                name: name.clone(),
                unit: *unit,
                values: Values::Complex(vals),
            })
        })
        .collect();
    let table = Table {
        axis_name: "frequency".into(),
        axis: freqs,
        signals,
    };
    let info = make_info(
        opts,
        format!(".ac {} {points} {fstart} {fstop}", sweep.keyword()),
        &s.stats,
        dc_method_name(s.stats.dc_rank).into(),
        None,
        None,
        model_warnings(netlist),
    );
    Ok(AnalysisResult {
        kind: Kind::Ac,
        table,
        info,
    })
}

/// Divided differences over (t, q) points.
fn dd1(a: (f64, f64), b: (f64, f64)) -> f64 {
    (b.1 - a.1) / (b.0 - a.0)
}

#[allow(clippy::too_many_arguments)]
fn run_tran(
    netlist: &Netlist,
    tstep: f64,
    tstop: f64,
    tstart: f64,
    tmax: Option<f64>,
    uic: bool,
    opts: &Options,
    ctl: &Control,
) -> Result<AnalysisResult, SimError> {
    let ckt = Circuit::compile(netlist, opts, uic)?;
    ckt.check_topology(!uic)?;
    let hmax = tmax
        .unwrap_or(f64::INFINITY)
        .min(tstep)
        .min((tstop - tstart) / 50.0)
        .max(tstop * 1e-12);
    let hmin = (tstop * 1e-12).max(1e-21);
    let est = tstop / hmax;
    if est > opts.max_points as f64 {
        return Err(SimError::TooLarge(format!(
            "the transient needs at least {est:.0} time points (tstop / min(tstep, tmax)); the limit is {}. Raise tstep or tmax",
            opts.max_points
        )));
    }
    if (opts.max_points as f64).min(est * 4.0) * ckt.sigs.len().max(1) as f64 > MAX_SAMPLES as f64 {
        return Err(SimError::TooLarge(format!(
            "the result could hold more than {MAX_SAMPLES} samples; raise tstep or tmax"
        )));
    }
    let mut s = Solver::new(&ckt, opts, ctl);
    let mut st = State::new(&ckt);
    // Initial state.
    let dc_method: String;
    if uic {
        let base = Ctx {
            mode: Mode::Uic,
            pin_ic: true,
            ..Ctx::dc(opts.gmin)
        };
        s.dc_op(&mut st, &base, ".tran (initial conditions)")?;
        dc_method = "uic (initial conditions)".to_string();
        ckt.load_charges(&mut s, &mut st, &base);
        for d in &ckt.devs {
            match d {
                Dev::C { k, ubr, .. } => {
                    if let Some(slot) = st.store.get_mut(*k) {
                        slot.qdot = v(&st.x, *ubr);
                    }
                }
                Dev::L { a, b, k, .. } => {
                    let vl = v(&st.x, *a) - v(&st.x, *b);
                    if let Some(slot) = st.store.get_mut(*k) {
                        slot.qdot = vl;
                    }
                }
                _ => {}
            }
        }
    } else {
        // `.ic` holds its nodes while the starting point is solved, then lets go of them.
        let base = Ctx {
            pin_ic: true,
            tran_start: true,
            ..Ctx::dc(opts.gmin)
        };
        s.dc_op(&mut st, &base, ".tran (operating point)")?;
        dc_method = dc_method_name(s.stats.dc_rank).into();
        ckt.load_charges(&mut s, &mut st, &base);
    }
    let tran_base = Ctx {
        mode: Mode::Tran,
        ..Ctx::dc(opts.gmin)
    };
    // Breakpoints.
    let mut bps: Vec<f64> = Vec::new();
    for d in &ckt.devs {
        if let Dev::V { source, .. } | Dev::I { source, .. } = d {
            if let Some(w) = &source.wave {
                bps.extend(w.breakpoints(tstop, 200_000));
            }
        }
    }
    if tstart > 0.0 {
        bps.push(tstart);
    }
    bps.push(tstop);
    bps.sort_by(f64::total_cmp);
    bps.dedup_by(|a, b| (*a - *b).abs() <= hmin);
    let mut bp_idx = 0usize;

    let nst = ckt.n_store;
    let mut axis: Vec<f64> = Vec::new();
    let mut cols: Vec<Vec<f64>> = vec![Vec::new(); ckt.sigs.len()];
    let record = |t: f64, x: &[f64], axis: &mut Vec<f64>, cols: &mut Vec<Vec<f64>>| {
        axis.push(t);
        for (col, (_, _, sig)) in cols.iter_mut().zip(&ckt.sigs) {
            col.push(ckt.sig_real(sig, x, opts.gmin, t));
        }
    };
    if tstart <= 0.0 {
        record(0.0, &st.x, &mut axis, &mut cols);
    }

    let mut t = 0.0f64;
    let mut h = (tstep.min(tstop / 100.0) / 10.0).clamp(hmin, hmax);
    let mut times = [0.0f64; 3];
    let mut qh: Vec<[f64; 3]> = st.store.iter().map(|s| [s.q, 0.0, 0.0]).collect();
    let mut qpeak: Vec<f64> = st.store.iter().map(|s| s.q.abs()).collect();
    let mut nh = 1usize;
    let mut restart = true;
    let mut beta = vec![0.0f64; nst];
    let mut bisects = 0usize;
    let mut last_report = 0usize;
    while t < tstop * (1.0 - 1e-14) {
        ctl.check()?;
        if s.stats.accepted + s.stats.rejected > opts.max_points.saturating_mul(10) {
            return Err(SimError::TooLarge(format!(
                "the transient needed more than {} step attempts by t = {t:e} s; the circuit may be stiff or oscillating beyond what the step control can follow",
                opts.max_points.saturating_mul(10)
            )));
        }
        // Skip breakpoints already behind us.
        while bps.get(bp_idx).is_some_and(|&b| b <= t + hmin * 0.5) {
            bp_idx += 1;
        }
        h = h.clamp(hmin, hmax);
        let mut hit_bp = false;
        let mut t_new = t + h;
        if let Some(&b) = bps.get(bp_idx) {
            if t_new >= b - 0.02 * h {
                t_new = b;
                h = b - t;
                hit_bp = true;
            }
        }
        let be = restart || opts.method == Integration::BackwardEuler;
        let gear = !be && opts.method == Integration::Gear && nh >= 2;
        // The previous step, which the two-step formula needs.
        let h1 = times[0] - times[1];
        let alpha = if be {
            1.0 / h
        } else if gear {
            (2.0 * h + h1) / (h * (h + h1))
        } else {
            2.0 / h
        };
        for (k, (bk, sk)) in beta.iter_mut().zip(&st.store).enumerate() {
            *bk = if be {
                -sk.q / h
            } else if gear {
                let older = qh.get(k).map_or(sk.q, |q| q[1]);
                -(h + h1) / (h * h1) * sk.q + h / (h1 * (h + h1)) * older
            } else {
                -(2.0 / h) * sk.q - sk.qdot
            };
        }
        let mut ctx = Ctx {
            alpha,
            beta: &beta,
            prev: &st.store,
            t: t_new,
            ..tran_base
        };
        let mut trial = st.clone();
        match s.newton(&mut trial, &ctx, opts.itl4)? {
            crate::engine::Newton::Converged => {}
            crate::engine::Newton::Failed { .. } => {
                s.stats.rejected += 1;
                h /= 8.0;
                if h < hmin {
                    if let Some(m) = s.eval_error.take() {
                        return Err(SimError::NonFinite(format!(
                            "a behavioural expression at t = {t:e} s ({m})"
                        )));
                    }
                    return Err(SimError::StepTooSmall { time: t, step: h });
                }
                continue;
            }
        }
        // Switch events.
        let mut flipped = false;
        if ckt.has_switch {
            let mut sw = trial.sw_on.clone();
            if ckt.update_switches(&trial.x, &mut sw) {
                let mut frac = 1.0f64;
                for (i, d) in ckt.devs.iter().enumerate() {
                    if let Dev::S { cp, cn, vt, vh, .. } = d {
                        let was = trial.sw_on.get(i).copied().unwrap_or(false);
                        let now = sw.get(i).copied().unwrap_or(false);
                        if was != now {
                            let thr = if now { vt + vh } else { vt - vh };
                            let vc_old = v(&st.x, *cp) - v(&st.x, *cn);
                            let vc_new = v(&trial.x, *cp) - v(&trial.x, *cn);
                            let f = if vc_new != vc_old {
                                ((thr - vc_old) / (vc_new - vc_old)).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            frac = frac.min(f);
                        }
                    }
                }
                let h_event = (hmin * 100.0).max(1e-9 * tstop);
                if h * frac > h_event && bisects < 14 {
                    bisects += 1;
                    s.stats.rejected += 1;
                    h = (h * frac).max(h_event);
                    continue;
                }
                // Take the event: switch, and re-solve this step in the new state.
                let mut rounds = 0;
                loop {
                    trial.sw_on = sw.clone();
                    match s.newton(&mut trial, &ctx, opts.itl4)? {
                        crate::engine::Newton::Converged => {}
                        crate::engine::Newton::Failed { .. } => {
                            s.stats.rejected += 1;
                            h /= 8.0;
                            if h < hmin {
                                if let Some(m) = s.eval_error.take() {
                                    return Err(SimError::NonFinite(format!(
                                        "a behavioural expression at t = {t:e} s ({m})"
                                    )));
                                }
                                return Err(SimError::StepTooSmall { time: t, step: h });
                            }
                            break;
                        }
                    }
                    rounds += 1;
                    if rounds >= 5 || !ckt.update_switches(&trial.x, &mut sw) {
                        break;
                    }
                }
                if h < hmin * 8.0 && rounds == 0 {
                    continue;
                }
                flipped = true;
            }
        }
        bisects = 0;
        ctx.limit = false;
        // Charges at the accepted point and the truncation-error test.
        ckt.load_charges(&mut s, &mut trial, &ctx);
        let (order_exp, need) = if be { (0.5, 2) } else { (1.0 / 3.0, 3) };
        let mut ratio = f64::INFINITY;
        if nh >= need && !flipped {
            for k in 0..nst {
                let q_new = trial.store.get(k).map_or(0.0, |s| s.q);
                let hist = qh.get(k).copied().unwrap_or([0.0; 3]);
                let q_old = hist[0];
                let tol = opts.reltol
                    * q_new
                        .abs()
                        .max(q_old.abs())
                        .max(0.1 * qpeak.get(k).copied().unwrap_or(0.0))
                    + opts.chgtol;
                let lte = if be {
                    let p1 = (times[1], hist[1]);
                    let p0 = (times[0], hist[0]);
                    let pn = (t_new, q_new);
                    let d2 = (dd1(p0, pn) - dd1(p1, p0)) / (t_new - times[1]);
                    h * h * d2.abs()
                } else {
                    let p2 = (times[2], hist[2]);
                    let p1 = (times[1], hist[1]);
                    let p0 = (times[0], hist[0]);
                    let pn = (t_new, q_new);
                    let d2a = (dd1(p1, p0) - dd1(p2, p1)) / (times[0] - times[2]);
                    let d2b = (dd1(p0, pn) - dd1(p1, p0)) / (t_new - times[1]);
                    let d3 = (d2b - d2a) / (t_new - times[2]);
                    if gear {
                        h * h * (h + h1) * (h + h1) / (2.0 * h + h1) * d3.abs()
                    } else {
                        h * h * h * d3.abs() / 2.0
                    }
                };
                if lte > 0.0 && lte.is_finite() {
                    ratio = ratio.min((opts.trtol * tol / lte).powf(order_exp));
                }
            }
        }
        if ratio < 1.0 && h > hmin * 1.5 {
            s.stats.rejected += 1;
            h *= (0.9 * ratio).clamp(0.1, 0.9);
            continue;
        }
        // Accept.
        for k in 0..nst {
            let q_new = trial.store.get(k).map_or(0.0, |s| s.q);
            let b = beta.get(k).copied().unwrap_or(0.0);
            if let Some(slot) = trial.store.get_mut(k) {
                slot.qdot = alpha * q_new + b;
            }
            if let Some(hist) = qh.get_mut(k) {
                *hist = [q_new, hist[0], hist[1]];
            }
            if let Some(p) = qpeak.get_mut(k) {
                *p = p.max(q_new.abs());
            }
        }
        times = [t_new, times[0], times[1]];
        nh = (nh + 1).min(3);
        t = t_new;
        st = trial;
        s.stats.accepted += 1;
        if t >= tstart - hmin {
            record(t, &st.x, &mut axis, &mut cols);
        }
        if axis.len() > opts.max_points {
            return Err(SimError::TooLarge(format!(
                "the transient stored more than {} time points; raise tstep or tmax",
                opts.max_points
            )));
        }
        restart = hit_bp || flipped;
        if restart {
            nh = 1;
            h = h.min(hmax / 10.0).max(hmin);
        } else if ratio.is_finite() {
            h *= (0.9 * ratio).clamp(0.9, 2.0);
        } else {
            h *= 1.5;
        }
        if s.stats.accepted - last_report >= 32 {
            last_report = s.stats.accepted;
            ctl.report(t / tstop);
        }
    }
    ctl.report(1.0);
    let integ = match opts.method {
        Integration::Trapezoidal => {
            "trapezoidal (backward Euler for the first step and after breakpoints)"
        }
        Integration::BackwardEuler => "backward Euler",
        Integration::Gear => {
            "Gear, second order (backward Euler for the first step and after breakpoints)"
        }
    };
    let info = make_info(
        opts,
        format!(".tran {tstep} {tstop}"),
        &s.stats,
        dc_method,
        Some(integ.into()),
        None,
        model_warnings(netlist),
    );
    Ok(AnalysisResult {
        kind: Kind::Tran,
        table: real_table(&ckt, "time", axis, cols),
        info,
    })
}
