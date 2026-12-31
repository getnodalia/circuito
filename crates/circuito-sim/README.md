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
value, and the diode's temperature coefficient. `.step param NAME` (checked in
`tests/step_param.rs`) reads the netlist again for each value, because a parameter is substituted as
the cards are read; subcircuit parameters work the same way (`tests/subckt_params.rs`). Stepping an
element inside a subcircuit and several `.step` cards are not supported.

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

## Transfer function (`.tf`)

`.tf V(out) SRC` linearises the circuit at its DC operating point and returns three numbers:
the gain `V(out)/SRC`, the resistance seen by the source `Rin(SRC)` and the resistance seen at
the output `Rout(V(out))`. Capacitors are open and inductors short, as at DC. A singular
system, a source that is not a V or I source, or an output node that does not exist is an
error. A source that supplies no current has an infinite input resistance: it is reported as 1e20
with a warning, never as a non-finite number, and a non-finite solution is an error.
Checked in `tests/tf.rs` against a divider, a current-source input (transresistance), the
feedback formulas of a finite-gain inverting amplifier and a diode's dynamic resistance.

## Poles and zeros (`.pz`)

`.pz V(out) SRC` linearises the circuit at its DC operating point and lists the poles (natural
frequencies) and the transmission zeros of `V(out)/SRC` in rad/s, with each one's `|s|/2π` in Hz.
The linearised circuit `(G + sC) x = b u` is not a state-space model, because rows and unknowns
without capacitance or inductance are algebraic. A full-pivot elimination of `C` separates the
`r` energy-storing states, the algebraic block is eliminated exactly and the poles are the
eigenvalues of the resulting `r × r` matrix, so no roots at infinity appear. The zeros are those of
`C (sI − A)⁻¹ B + D`: when `D ≠ 0` the eigenvalues of `A − B C/D`; otherwise, with relative
degree `k`, the eigenvalues of the closed loop that cancels the integrator chain, less the `k`
that sit at the origin. A circuit without reactive parts has none and says so; a loop of voltage
sources and capacitors or a cut set of current sources and inductors (an impulsive response) is an
error; more than 400 unknowns is `TooLarge`. Checked in `tests/pz.rs` against first- and
second-order networks, a finite zero, a double zero at the origin, relative degree 1, a
three-stage ladder (the roots of its polynomial, solved by an independent routine) and a diode's
small-signal pole. A multiple root is found to about the square root of the rounding error.

## DC sensitivity (`.sens`)

`.sens V(out)` reports the derivative of a node voltage with respect to the value of every
resistor and every independent source, in volts per ohm, per volt (a pure ratio) or per ampere
(ohms), and the same times the value (volts for a 100 % change). Each parameter is moved by
±1e-4 of its value (an absolute 1e-4 V or 1e-7 A for a source that is zero), the operating point
is solved again with the tolerances tightened to at most 1e-9 relative, 1e-12 V and 1e-15 A, and
the sensitivity is the central difference. It therefore differentiates the full nonlinear
solution, with truncation error of order 1e-8 relative, at the cost of two solutions per
parameter (at most 500 parameters). Capacitors and inductors have no DC effect; device model
parameters, the temperature and controlled-source gains are not perturbed. Checked in
`tests/sens.rs` against a divider, a current source into a resistance, a bridge and the implicit
derivative of a diode circuit.

## Fourier analysis (`.four`)

`.four freq [harmonics] V(node) [I(elem) ...]` analyses the last full period
`[tstop - 1/f, tstop]` of a transient: the DC term, each harmonic's magnitude and phase
(cosine-based from the start of the window, with the fundamental-normalised values) and the
THD of the requested harmonics (default 9, at most 100). The signal is the piecewise-linear
curve through the samples and the integrals are exact for it, so the error is the time step's;
fewer than 20 samples per harmonic gets a warning. A run shorter than a period, a missing
signal or a signal with no fundamental is an error for that signal and `circuito sim` exits 1.
Checked in `tests/four.rs`: a square wave's 2/(nπ) harmonics and phases (including the offset
from the 1 ns edges), an RC filter scaling each harmonic by its transfer function and a pure
sine's lone component. Not compared with another simulator.

## Monte Carlo and corner runs

Tolerances are written in the netlist as `{mc(1k, 0.05)}` (1 kΩ ± 5 %, uniform), `{1k + gauss(10)}`
(normal, σ = 10 Ω), `{flat(x)}` (uniform in ± x) and `{wc(1k, 0.05)}` (a corner: 950 Ω or 1050 Ω).
They read the parameter `run` and the optional `seed`; with `.param run=0` and `.step param run 1 N 1`
(N up to 1000) every run is a different, reproducible circuit, and run 0 is the nominal one. For
`wc`, run k visits the corner k - 1 of the n `wc` calls, so `run` from 1 to 2^n covers every corner.
`statistics` (`point_statistics`, `measure_statistics`) reduce the runs to the mean, sample
standard deviation, extremes and the count of failed runs per signal at an operating point and per
`.meas`; `circuito sim` prints them after the runs (`--summary`: only them). Checked in
`tests/monte_carlo.rs` against the linearised spread of a divider of two 5 % resistors (σ = 0.102 V),
a Gaussian resistor (σ = 0.025 V through the divider slope), the spread of an RC's 63 % time read with
`.meas`, and the four corners of two tolerances, each with the statistical bound it was compared
with; the generator itself against the mean and spread of `flat` and `gauss` over 20 000 runs.
Only uniform and normal draws, no correlation between parameters, and an instance of a parametrised
subcircuit shares its draws with every instance given the same values. `wc` is the worst case only
when the result is monotonic in each tolerance.

## Not implemented

`.disto`; the excess phase `PTF` and the substrate junction `CJS` of the bipolar transistor; the
short-channel terms of MOSFET level 3, level 2 and BSIM; temperature scaling of junction capacitances
and potentials, and of `VTO` and `PHI` in the MOSFET. Meyer's MOSFET gate capacitances are not charge
conserving, as in SPICE. Convergence is judged on the solution vector only. Transient output is at the
solver's own accepted time points, not resampled to `tstep`. The references are analytic solutions,
the model equations of Nagel (SPICE2, ERL-M520), Vladimirescu (*The SPICE Book*), Kundert (*The
Designer's Guide to SPICE and Spectre*), Shichman-Hodges (1968) and Meyer (1971), and, where a test
says so, numbers from ngspice 42.

## Dependency note

`nodalia-numerics` is a git dependency on getnodalia/abaco, pinned by revision.
