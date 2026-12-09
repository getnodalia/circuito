# circuito-sim

Circuito's circuit simulator. It takes a `circuito_core::Netlist` and runs its analysis cards
(`.op`, `.dc`, `.ac`, `.tran`) with modified nodal analysis and Newton-Raphson iteration. The dense
LU factorisation (real and complex) comes from the shared `nodalia-numerics`; nothing else in the
solver is borrowed. No UI, no I/O.

## API

```rust
use circuito_sim::{simulate, simulate_all, Options, Control};

let results = simulate_all(&netlist, &Control::new())?; // one Result per analysis card
```

- `simulate(netlist, analysis, options, control)` runs one analysis; `simulate_all` runs every card.
- `AnalysisResult` carries a `Table` of `Signal`s (`V(node)`, `I(V1)`, `I(L1)`, ...), real or
  complex (`magnitude`, `phase_deg`, `db`), plus `RunInfo`: engine version, method, tolerances,
  Newton iterations, accepted and rejected steps, which DC strategy converged (`newton`,
  `gmin stepping`, `source stepping`, `uic`) and warnings (for example unknown model parameters).
- `Control` carries a cancel flag and a progress callback; both are honoured inside the solver loops.
- Errors (`SimError`) name the problem: the elements of a voltage-source/inductor loop, the node with
  no DC path to ground, the unknown behind a singular pivot, where Newton failed and what was tried,
  the time where the step became too small. Nothing returns a plausible wrong number: a non-finite
  result is an error.

## Modelled

R, C, L, mutual inductors (`K`), independent V and I sources (DC, SIN, PULSE, PWL, EXP, AC spec),
E/G/F/H controlled sources, diode (Shockley, series resistance, depletion and diffusion charge,
breakdown), BJT (Ebers-Moll with Early effect, junction charges, RB/RC/RE), MOSFET (Shichman-Hodges
level 1 with body effect, LAMBDA, overlap and bulk capacitances), hysteretic switch, op-amp
(finite gain with output resistance and smooth saturation, or ideal). `.options` cards: RELTOL,
ABSTOL, VNTOL, GMIN, TEMP, TRTOL, CHGTOL, ITL1, ITL4, METHOD.

## Method

- Unknowns: node voltages, branch currents of V/L/E/H, internal nodes of devices with series
  resistance. System `(G + alpha*C) x = b`; alpha is 0 at DC, 1/h (backward Euler) or 2/h
  (trapezoidal).
- DC: plain Newton with junction limiting, then gmin stepping, then source stepping.
- Transient: backward Euler on the first step and after breakpoints and switch events, then
  trapezoidal; step size from the local truncation error (charge divided differences, TRTOL 7);
  source breakpoints are hit exactly; switch events are bisected. `uic` starts from the stated
  initial conditions.
- AC: DC operating point, linearisation, one complex solve per frequency. Needs a source with an
  AC value.
- Topology is checked before solving (voltage loops, floating nodes, missing ground).
- Limits: at most 2500 unknowns, at most `max_points` (2,000,000) transient points and 40 M samples
  per run; larger runs are refused with `TooLarge` instead of attempted.

## Verified

All tests run with no network or display; `cargo test -p circuito-sim` runs the unit, DC, AC, transient, step, noise and robustness tests (see the files in `tests/`). Tolerances are in the tests and are tight (`reltol 1e-9`,
`gmin 1e-15`) where a closed form exists.

- DC against closed forms: dividers, a Wheatstone bridge, the four controlled sources, a diode with
  series resistance against the Shockley equation solved by bisection, a zener clamp, Ebers-Moll with
  Early effect (active, saturation and the PNP mirror), the MOSFET square law and triode region,
  PMOS and the body effect, a finite-gain op-amp including its output resistance, switch hysteresis,
  diode temperature coefficient (about -2 mV/K).
- AC against transfer functions: RC low-pass, series RLC resonance and Q, a transformer with mutual
  inductance (two-port equations), the diode and BJT small-signal gain derived from the model
  equations, and the pole added by a junction capacitance.
- Transient against closed forms: RC step, RL step, underdamped series RLC, LC tank amplitude, a sine
  through an RC filter against the AC analysis, varactor charge balance, breakpoint hits. Measured
  order of accuracy with fixed steps: trapezoidal error ratio 3.2 to 4.8 per halving (second order),
  backward Euler 1.7 to 2.3 (first order). Default tolerances give an RC step error under 1e-3 of the
  step; RELTOL 1e-6 gives under 1e-4 and more steps.
- Robustness: truncated and random netlists (property tests) never panic and never return
  non-finite numbers; extreme but legal values; oversized circuits refused; cancellation and
  monotonic progress; forced fallbacks (ITL1=5 makes Newton fail and gmin or source stepping take
  over).

## Initial conditions

`.ic V(node)=value` holds a node while the starting point of a `.tran` is solved (a branch unknown
stamps it like a voltage source) and then lets it go, so the capacitors start charged to what the
node held. A capacitor with its own `ic=` keeps it; with `uic`, the pins and the element
`ic=` values are solved together. `.nodeset V(node)=value` only sets where Newton starts; it never
changes the answer of a circuit with one solution, and it is not a way to pick a stable state of a
bistable circuit: gmin or source stepping, when they are needed, start again from zero. Checked
against the RC discharge and charge closed forms in `tests/tran.rs`; `.ic` of a branch current
(`I(L1)=`) is refused, use the inductor's `ic=`.

## Parameter steps (`.step`)

One `.step` card per netlist: `.step [lin|dec|oct] NAME start stop inc` or `.step NAME list v1 v2 ...`,
where NAME is a resistor, capacitor or inductor (its value), a V or I source (its DC value) or
`TEMP`; at most 1000 values, and the values are fixed when the card is read. `simulate_steps` runs the
chosen analysis once per value (each run reports progress as a slice of the whole and can be
cancelled; a failed run is kept as a warning, not hidden), and `combine_steps` folds the runs into one
result with signals named like `V(out) [R2=1k]`. Transients of different runs end up on different
time axes, so they are resampled linearly onto one axis of at most 4000 points and the result says
so. Checked in `tests/step.rs` against the divider formula, the RC corner and time constant for each
value, and the diode's temperature coefficient. `.step param`, stepping inside a subcircuit and
several `.step` cards are not supported.

## Noise (`.noise`)

`.noise V(out[,ref]) SRC dec|oct|lin points fstart fstop`. At every frequency the small-signal
matrix is factored once and solved once per noise source (resistor thermal noise 4kT/R and the same
for parasitic series resistances of diodes and transistors; diode shot noise 2q|Id|, with the
operating point from the DC solution at the circuit's temperature). Output signals: `onoise` (V/√Hz or
A/√Hz), `inoise` (referred to the input source, infinite when the gain is zero rather than a wrong
number) and `onoise(ELEM)` for each source's share; the parts add in power. Checked in
`tests/noise.rs`: the divider's 4kT(R1‖R2) (about 9.1 nV/√Hz for 5 kΩ), the RC low pass
4kTR/(1+(ωRC)²) to 1e-9, the integral kT/C to 0.5 %, diode shot noise with its dynamic resistance, and
temperature scaling. **Not modelled:** BJT and MOSFET channel and base shot noise, flicker (1/f)
noise; a netlist with such a device gets a warning that names it. Not compared with another
simulator.

## Measurements (`.meas`)

`measure(&netlist, &result)` evaluates the netlist's `.meas` cards on a `.dc`, `.ac` or `.tran`
result: MAX, MIN, PP, AVG, RMS and INTEG over `FROM`/`TO`, FIND at a position, FIND/WHEN and WHEN at
the n-th RISE, FALL or CROSS of a level, and TRIG/TARG for a delay or a width. Signals are read as
piecewise linear between samples; the integrals (and the square under RMS) are exact for that
curve, so the error is the sample density's. A measurement that cannot be taken (no such signal,
no n-th crossing, a window outside the sweep) says so and never returns a number. Checked in
`tests/measure.rs` against the RC step (63.2 % time, 10-90 % rise time, windowed integral, mean and
RMS), the RC low pass (-3 dB and -45 degree frequencies, gain at the corner), the series RLC
(resonance from the zero phase, bandwidth R/2πL) and the RMS of a sine, with each tolerance stated.

## Not implemented

`.tf`, `.four`, Monte Carlo, the Gummel-Poon extras (high
injection, Kirk effect), Meyer gate capacitances and bulk junction diodes in the MOSFET, temperature
scaling of capacitances and junction potentials. Convergence is judged on the solution vector only.
Transient output is at the solver's own accepted time points, not resampled to `tstep`. Not compared
against another simulator's output; the references are analytic solutions and the model equations
of Nagel (SPICE2, ERL-M520), Vladimirescu (*The SPICE Book*), Kundert (*The Designer's Guide to
SPICE and Spectre*) and Shichman-Hodges (1968).

## Dependency note

`nodalia-numerics` is a git dependency on getnodalia/abaco, pinned by revision.
