# Parity matrix

What Circuito does today against what an engineer expects from the established tools in each
area, one row per capability. It is the work list for the next releases and is updated in the same
pull request that changes a row.

**Revision 43, 2026-12-31, on the `next` branch (unreleased, after 0.27.0).** MOSFET level 3 without its short-channel terms, `M`, `LD` and the diffusion resistances and capacitances; TI's TLC555 model runs with the period ngspice gives. `LIMIT` takes its bounds in either order. Revision 42, 2026-12-30, released in 0.27.0. Vendor model forms (POLY, VSWITCH, resistor models, PSpice TABLE/VALUE and booleans, `AKO:` models, local models, nested parametrised subcircuits) and MOSFET bulk junctions; three real vendor op-amp models simulate. Revision 41, 2026-12-30, against Circuito 0.26.1: the MOSFET bulk junctions, which were missing. Revision 40, 2026-12-23, against Circuito 0.25.0. (0.25.0 adds the AI assistant with its MCP connection, a first automatic placement and an autorouter; numbers follow the decimal mark of the system's region. 0.24.2 fills a real four-layer board whose pours were refused and reads KiCad's stored fills with holes. 0.24.1 keeps the "do not populate" mark of KiCad boards and leaves those parts out of the assembly files. 0.24.0 redrew the navigator with each part's own symbol and the state of each run, and made the screen fit small windows; the bill of materials and the pick-and-place file list every part, with notices for repeated or missing designators. 0.23.0 added a minimum time on screen and a safe start to the loading banner. 0.22.0 shows a picture of each schematic and board in the recent files. 0.20.0 redesigned the working screen: a ribbon per task, operating point voltages on the schematic, one-click analyses. 0.19.0 rebuilt Preferences with pictures and added drawing options: resistor symbol standard, line weights, grid styles, sheet paper, wheel zoom, board look, routing mode and snap grid defaults, plot traces. 0.18.0 added a loading banner and the choice of what to start with. 0.17.0 widened Preferences: interface size, grid spacing, recent-file limit, results on run. 0.16.0 redesigned the window: workspace tabs, shared Preferences, flat controls. 0.15.0 added: user `FUNCTION` and `FUNCTION_BLOCK` and ladder diagrams as text in the PLC engine. 0.14.0 added: a PLC engine for IEC 61131-3 Structured Text; behavioural `B` sources, `E`/`G` `VALUE=` and `TABLE`, `.func`, with exact derivatives. 0.13.0 added: graphical design rules editor and suggested DRC fixes, jumpers and net ties, hop-over wire crossings, design variants, shove with cascade and the app toggle, `.include`/`.lib`, `.global`, `.model` and `.param` inside `.subckt`, two-source `.dc`, quoted expressions. 0.12.0 added the 45° walkaround, real KiCad boards and schematics, the first shove slice and the ngspice-driven fixes; 0.11.0 added automatic pour refill and walkaround routing; 0.9.0 added `.pz` and `.sens`; 0.8.0 added `.meas`, `.tf`, `.four`, `.step param`, subcircuit parameters and Monte Carlo and corner runs.) Every row is graded by what runs
and is tested here, not by whether a menu exists. Grades are our own estimates unless the evidence
column cites a test.

Reference tools by area: schematic and board (KiCad, Altium Designer, OrCAD), simulation (LTspice,
ngspice, OrCAD PSpice, Proteus), electrical documentation (EPLAN), control and PLC (EPLAN,
Proteus). They are named only to say which behaviour a row is measured against. Nothing from them
is read, copied or run; the references used are the public file-format and model documentation and
the textbooks cited in each crate README.

## Grades

| Grade | Meaning |
|---|---|
| Not started | Nothing exists |
| Planned | Designed or listed, no code |
| Experimental | Runs, tested on hand-written inputs only; do not rely on it |
| Partial | Useful for part of the job; the missing part is named |
| Functional | Does the job for the supported scope, with tests |
| Validated | Functional, and checked against analytic or published reference values |

No row is graded above Validated: nothing here is production-mature, certified or fit for
safety-critical use, and no output has been compared with another simulator's.

## Schematic capture

| Capability | Grade | Evidence and gaps |
|---|---|---|
| Place, wire, move, rotate, mirror, copy, undo | Partial | Editing steps unit-tested; mouse interaction checked by hand on Linux only |
| Net labels, power ports, no-connect flags | Functional | ERC and extraction tests |
| Hierarchical sheets and buses | Not started | One sheet at a time; KiCad hierarchical sheets are read on import only |
| Symbol library | Partial | Built-in parts only; no library editor, no user parts |
| Symbol libraries from other tools (`.kicad_sym`) | Planned | |
| Electrical rules check | Functional | 25 rules with stable codes |
| Annotation, cross-probing to the board | Not started | |
| Circuit as code (`.circ`) | Functional | Round trip and simulation tests |
| Design rules per board and suggested fixes | Functional | A board can hold its own rules (`Board.rules`, validated; the profile's rules are the default), edited in Edit, Design rules (every spacing, size and check, and the rules switched off). Selecting a finding lists fixes that are tested to remove it: widen a track, grow a via or its ring, delete a stub, reroute with walkaround, or lower the rule (marked as loosening the check). A fix is refused when it would add findings, and each is one undo step. CLI `circuito fix` applies them and only lowers a rule with `--relax`. Tests: `crates/circuito-pcb/tests/fixes.rs` (8), CLI, app undo, KiCad export warning. Not covered: KiCad files do not hold per-board rules (export says so); no fix for every rule (silkscreen, mask and drill findings only offer the rule change); a reroute fails when the track ends sit inside another item's clearance |
| Jumpers and net ties (parts that join their own pins) | Functional | A library part can name groups of pins it joins inside itself: the schematic `JUMPER` and `NETTIE` put their two pins on one net (and stay out of the netlist), and the board footprints `SolderJumper_2_Bridged` and `NetTie_2` join their pads, so the rules check sees the net connected through the part and does not report the overlap of a tie's pads. KiCad `net_tie_pad_groups` is read and written (names of missing pads are dropped with a warning). Tests: nets, extraction, DRC (connected, short between a tie's two nets, unknown pad refused), KiCad round trip. Not covered: a track of another net touching a tie's pad is still a short, and no real KiCad file with a tie was run (the corpus here has none) |
| Hop-over at wire crossings | Functional | Where two wires cross without a junction the horizontal one is drawn with a small arc (`schematic::hops`, found per row in O(n log n), capped at 100,000); a preference turns it off, and sheets with more than 5,000 wires skip it. Drawing only: the netlist never changes (a crossing without a junction was never a connection). Tests: crossing, junction, end-on, collinear and cap cases; app screenshot in light and dark |
| Design variants (one schematic, several builds) | Functional | A variant leaves parts off (`fitted`), changes values or models by designator; `sim`, `erc` and `netlist` take `--variant`; the app picks one in the Circuit panel and sets what it does to a selected part, undoable, parts left off wear a cross; a change that names a missing part is a warning. Tests: `schematic::variant`, `circuito-erc` extraction, CLI (the divider's output moves from 6.875 V to 9.09 V), app editing. Not covered: the rules check still sees a part left off as a driver or a load, and variants are not carried through a KiCad import or export |
| Numbers in the system's region | Functional | Results, plot axes, positions and board sizes use the system's decimal mark; values typed in the app are accepted with a comma too (`4,7k`). Files, netlists and circuit code keep the point. Unit tests, and checked on screen on Linux in Spanish (Spain); not on macOS or Windows |

## Simulation

| Capability | Grade | Evidence and gaps |
|---|---|---|
| DC operating point, DC sweep | Validated | Dividers, bridge, controlled sources, diode, BJT, MOSFET, op-amp (`tests/dc.rs`) |
| AC small-signal | Validated | RC, series RLC, transformer, small-signal gain (`tests/ac.rs`) |
| Transient | Validated | RC, RL, RLC, LC closed forms; measured order 2 and 1 (`tests/tran.rs`) |
| Noise | Validated for resistors and diodes | Thermal, kT/C, shot; transistor and flicker noise not modelled |
| `.step` parametric sweeps | Functional | One card, one target (an element, a source, `TEMP`) |
| `.step param NAME` over a `.param` | Validated | Divider, a parameter in a source and in expressions, the AC response of an RC against H(jω) (`tests/step_param.rs`); the circuit is read again for each value, so the work is bounded (values × netlist size) and an invalid value refuses the whole netlist naming it |
| Subcircuit parameters (`.subckt NAME ports PARAMS: K=V`, `X... NAME K=V`) | Validated | Instances with different values and defaults, values from a global `.param`, stepped through a global parameter (`tests/subckt_params.rs`); each distinct value set becomes an ordinary subcircuit (`NAME_1`, ...). No `.param` or `.model` inside a body, no instance of a parametrised subcircuit inside another subcircuit, definition before use |
| `.meas` measurements (max, min, pp, avg, rms, integ, find/at, find/when, when, trig/targ) | Validated | RC step, RC low pass and series RLC closed forms, sine rms (`tests/measure.rs`); no `FROM/TO` on trig/targ, no `LAST`, no expressions of several signals |
| `.tf` (gain, input and output resistance) | Validated | Divider, current-source input, capacitor open / inductor short, finite-gain inverting amplifier against its feedback formulas, a diode's dynamic resistance (`tests/tf.rs`); linearised at the DC operating point, one output node and one source |
| `.four` (Fourier components and THD of the last period) | Validated | Square wave 2/(nπ) harmonics, an RC filter scaling each harmonic by its transfer function, a pure sine (`tests/four.rs`); exact for the piecewise-linear curve through the samples, so accuracy follows the time step, and a warning appears under 20 samples per harmonic; needs a run of at least one period |
| `.pz` (poles and zeros) | Validated | RC low and high pass, series RLC complex pair, a lead network's finite zero, a double zero at the origin, a buffered lead into a low pass (relative degree 1), a three-stage ladder against the roots of its polynomial, a diode shunt's small-signal pole (`tests/pz.rs`); one output node and one source, at most 400 unknowns, linearised at the operating point; a circuit with a loop of voltage sources and capacitors (impulsive response) is an error, and a multiple root at the origin is found to about 1e-6 of the pole scale |
| `.sens` (DC sensitivity of a node voltage) | Validated for resistors and independent sources | Divider, current source into a resistance, a bridge, and a diode circuit against its implicit derivative (`tests/sens.rs`); central differences of re-solved operating points (1e-4 of each value, tightened tolerances), so it also differentiates nonlinear circuits; capacitors and inductors have no DC effect and device model parameters, temperature and controlled-source gains are not perturbed; at most 500 parameters |
| `.disto` | Not started | Parsed as errors, never skipped |
| Monte Carlo (`mc`, `flat`, `gauss` with `.step param run`) | Validated | Divider of two 5 % resistors against the linearised sigma (0.102 V), a Gaussian resistor against its slope, the spread of an RC time constant read with `.meas` (`tests/monte_carlo.rs`, each with its statistical bound); reproducible by seed and run, run 0 is the nominal circuit, at most 1000 runs, `circuito sim` prints mean, sigma, min and max per signal and `.meas` (`--summary` prints only those). Uniform and normal draws only; no correlated parameters, no per-instance draws inside a shared subcircuit |
| Corner runs (`wc` with `.step param run`) | Validated | All four corners of two tolerances (`tests/monte_carlo.rs`); it visits the extremes of the listed tolerances, which is the worst case only when the result is monotonic in each of them |
| `.include`, `.lib` (with `.endl`, sections), `.global` | Functional | `circuito sim` reads the files from the netlist's folder (and sub-folders), or from the folder given with `--include-root`; never from anywhere else and never from standard input. Nested up to 8 levels, at most 1000 files, a file that includes itself is an error, every error names the file and line it came from (`tests/spice.rs` `includes`, `tests/cli.rs`). `.global` nodes are shared by every instance and survive write and read. The app still opens a netlist without following includes |
| Devices: R C L K V I E G F H, D, BJT, MOSFET levels 1 and 3, switch, op-amp | Functional | MOSFET level 3 with `THETA`, `ETA`, body effect and `KP`/`TOX`/`U0`, but no short-channel or process terms (`NSUB`, `XJ`, `VMAX`, `NFS`, `DELTA` are refused), the parallel multiplier `M`, `LD`, `RSH` with `NRD`/`NRS`, and bulk junction capacitances from `CJ`/`CJSW` with `AD`/`PD` (or `CBD`/`CBS`) that follow the voltage: closed forms and ngspice 42 currents to 1e-6 (`tests/mos_level3.rs`). MOSFET bulk junctions (the body diode of a part with its bulk on its source) with `IS`, 1e-14 A by default, on the voltages of ngspice 42 to 1e-6 (`tests/mos_body_diode.rs`). PSpice `VSWITCH`, a resistance that moves smoothly from `ROFF` to `RON`, checked against ngspice 42 in its PSpice mode and against the formula of the reference, noise included (`tests/vendor_models.rs`). Gummel-Poon extras, the Meyer (oxide) gate capacitances, `JS` junction current densities, `WD`, level 2 and BSIM not modelled |
| Behavioural sources: `B` `V=`/`I=`, `E`/`G` `VALUE=` and `TABLE`, `.func`, `tc1`/`tc2` | Functional | Expressions with `V(a,b)`, `I(Vsource)`, `time`, `temper`, `.param` names, conditions, `table()` and about forty functions are parsed into a tree and evaluated with forward-mode automatic differentiation, so Newton and `.ac` use the exact Jacobian (`behav.rs` tests; `tests/behavioral.rs`). Checked against closed forms: linear map, a quadratic current (golden-ratio root), AC gain of `V(in)^2` (4, to 1e-9), a behavioural transconductance into an RC against H(jw), a time-dependent source in `.tran`, and the non-linear RC ODE `V=1/sqrt(1+2t/RC)`. Against ngspice 42 on its `roessler-attractor` example (three coupled behavioural integrators): within 1e-6 over the first 10 s, 4e-5 by 40 s; the system is chaotic, so the trajectories part later and the 300 s run is not compared point by point. Of the 32 ngspice examples that use `B` sources or `.func`, 2 now simulate; the rest are refused for something else they need: XSPICE `A` devices, `ddt()`, `pwl()` and bitwise operators in expressions, `.control` scripts that loop or redefine, `.pss`, memristor/VDMOS/mesa models, files not in the folder. SPICE2 `POLY(n)` sources (E, F, G, H) are read into these expressions, with the terms in SPICE2 order, checked by closed forms and against ngspice 42; the only difference is a lone `POLY(1)` coefficient, read as the gain as SPICE2 does (ngspice reads it as a constant) and named in a warning (`tests/poly.rs`). `IF(c, a, b)`, `\|`, `&` and, in `.param`, `PWR`, `PWRS` and `LIMIT` are read. `.if`, and expressions in `.param` that call a `.func`, are not supported (refused, never approximated). `I(B...)` is available for any source; AC outputs of a current-type behavioural source are not. `tc1`/`tc2` scale the source from 27 °C; `.options tnom` is not read for it |
| Vendor SPICE model files | Partial | Level-1 diodes and BJTs, level 1 and 3 MOSFETs and subcircuits made of the supported elements are read through `.include`/`.lib`; `.model` and `.param` inside a `.subckt` are read and are local to it. PSpice forms read: `TABLE {x} ((...))` and `VALUE {...}` without `=`, `POLY`, `VSWITCH`, resistor models `RES(R TC1 TC2 TCE T_ABS)` (temperature coefficients only at 27 degrees, refused at any other), `.model ... AKO:`, the older parameter names (`VA`, `VB`, `PE`, `CJ0`...), subcircuit ports called `GND`, parametrised subcircuits used inside others or above their definition, `PARAMS:` on instances, `IF`, comparisons and booleans in `.param`, global `.param`s used above their definition, and `VT` (not defined when the temperature is swept). Three real vendor op-amp models from ngspice's examples run and match ngspice 42: Microchip MCP6041 (AC within 1e-5 of a dB of its values, DC sweep within 1 uV), TI OPA171 (transient within a few mV, DC within 0.3 mV) and ADI AD22057N (DC sweep within 2 uV; its transient rings under the trapezoidal rule, as ngspice's does at the same time step). TI's TLC555 (level 3 MOSFETs) oscillates in the astable circuit of ngspice's examples with the same period as ngspice 42 to 0.01 % at a 0.5 us step. Not yet: negative capacitances (an ADI macromodel in ngspice's examples has one), BSIM, VBIC, HICUM, PSP, VDMOS, `.if` |
| Digital and mixed-signal simulation | Not started | |
| Power electronics (switched converters, magnetics, losses) | Partial | Switch and diode models exist; no converter library, no loss analysis, not checked against a converter reference |
| Signal and power integrity | Not started | |
| Comparison with another simulator's output | Not done | |

## PCB design

| Capability | Grade | Evidence and gaps |
|---|---|---|
| Board model, layers, footprints, tracks, vias | Functional | `circuito_pcb` tests |
| Design rules check | Functional | Boundary-tested at the rule value and 1 nm below |
| Interactive routing | Partial | Corner flip and vias, and a walkaround mode (`circuito route`, "Walkaround" in the app): the shortest track round other nets' copper, at 0/45/90° by default (a toggle gives any angle), holes, keepouts and the board edge, kept at the rule clearance. Checked against the closed-form length round a via, a wall with a gap just wide enough and one just too narrow, and by the rules check on 30 random obstacle fields and on the demo board (no new clearance or short finding). The 45° mode turns the shortest any-angle path into 0/45/90° legs greedily, so it is not the shortest octilinear path (about 3% longer round a via) and a path that cannot be made octilinear says so on the command line and stays any-angle; not push-and-shove in the walkaround itself (it never moves existing copper); `circuito route --shove` is a first slice of it: when no way is found, the straight tracks of other nets on the layer that lie near the straight line (at most 6, nearest first) are lifted and laid again round the new track, and when one of them cannot be laid again the straight tracks near *its* line are lifted too and the attempt starts over (up to 3 rounds and 10 tracks in all); the result is kept only if the rules check finds nothing new (a lifted track keeps both ends, may grow to at most 3 times its length plus 1 mm, and a crossing track is never pushed). The app has it as the "Shove" toggle (Shift+S, needs Walkaround): the preview draws the tracks that would move, and one click lays them and the new track as one undo step. It is rip-up and re-route of a few tracks, not interactive push-and-shove as the pointer moves: no vias, pads or arcs moved, checked on synthetic channels (a three-track cascade among them) with the rules check as the oracle and in the running app; pours of other nets are not avoided; pours of other nets are not avoided; gives up above 2,500 corners to go round; the search runs on a thread and is about 15 to 130 ms on the demo board in a release build, longer in a debug build |
| Automatic placement | Partial | `circuito_pcb::autoplace`: each part goes, one after another, to the free place where its connections are shortest, connectors by the side edges, names printed the right way up and never over another part. A greedy start to improve by hand, not an optimum; parts are not moved again. Tested for no overlaps and for what is said when a part does not fit. Reached through the assistant and MCP only: no command in the menus or the CLI yet |
| Autorouter | Partial | `circuito_pcb::autoroute`: a grid search over the copper layers with vias, rip-up and retry, net class widths and clearances, and a final design rules check. Whole small boards are joined with no finding: a common-emitter stage, an op-amp amplifier with a ground pour, and a crowded board of two amplifiers and a driver. What cannot be laid is said and nothing is forced. No differential pairs, no length matching, no arcs, not compared with another router. Reached through the assistant and MCP only: no command in the menus or the CLI yet |
| Polygon boolean and offsets (own engine) | Validated | `circuito_pcb::geom::boolean` and `offset`, integer nanometre geometry with exact predicates: union, intersection, difference and xor of regions with holes. Checked against exact grid areas on random rectangle sets (all four operations), the circle-lens area formula, point sampling of random star polygons with holes, and an exact winding-number oracle on self-intersecting rings. Offsets are polygon approximations of the round shape, within the stated tolerance; a crossing is rounded to the nearest nanometre (at most 0.71 nm) |
| Copper zones | Functional | `circuito fill` and the app's "Fill the pours": a pour is the outline minus other nets' copper plus clearance, the board edge, keepouts, holes and higher-priority pours of other nets, with thermal relief on its own net's pads, minimum width and island removal. Checked against closed-form hole and relief areas and by the rules check on a busy random board and the demo board (no zone findings). A real 4-layer KiCad board with 11 zones (Zenodo 7474569, CC-BY), refused until 0.24.2, fills in 0.4 s on 4 cores; its areas are within 7 % of the fill KiCad stored in the file, which used its own rules and not ours. Spokes are axis-aligned and minimum-width corners are rounded to the tool radius; pours are refilled in the background after each edit (a setting, on by default; the fill is derived data and is not an undo step; a board that was only opened keeps its file's fills), about 1.3 s for the 64 × 44 mm demo board in a release build, longer in a debug build; no hatched pours, no per-pad relief settings |
| Footprint library | Partial | 12 packages, dimensions nominal and not compared with datasheets or IPC |
| Bottom-side placement and flip | Not started | |
| 3D models and 3D view | Not started | The realistic top view is inferred bodies, not 3D |
| Differential pairs, length matching, impedance control | Not started | |
| Forward and back annotation from the schematic | Not started | |

## Manufacturing outputs

| Capability | Grade | Evidence and gaps |
|---|---|---|
| Gerber RS-274X/X2, Excellon, pick-and-place, BOM CSV | Experimental | Round-trips through our own readers; never opened in an external CAM viewer |
| Bill of materials and pick-and-place per variant | Functional | `circuito bom` and `circuito gerber` take `--schematic <file> --variant <name>`: parts left off leave the bill, the positions and the solder paste, new values show in both; copper, mask and drills are the bare board's in every variant. `Fitting` tests and CLI tests; a name the board lacks is a warning |
| IPC-2581, ODB++, assembly drawings, fabrication notes | Not started | |

## Interchange

| Capability | Grade | Evidence and gaps |
|---|---|---|
| KiCad `.kicad_pcb` import and export, `.kicad_sch` import, `.kicad_mod` import | Partial (boards), Experimental (schematics) | Boards: checked on 16 real KiCad demo boards (up to 85 MB, 1,500 footprints) downloaded from KiCad's own repository, with `CIRCUITO_REAL_FILES` and `crates/circuito-kicad/tests/real_files.rs`: every footprint, pad with copper, track and via is imported, every pad is where the file puts it (worked out from the file with KiCad's own rotation formula, on both sides of the board), and an export read back keeps pads, tracks and vias in place. KiCad itself has not opened our output. Still not carried: zero-length tracks, pads with no copper (paste or mask openings), drill offsets, `dimension`, `group`, `generated` (teardrops) and `embedded_files` items, `gr_curve`, 3D models and board-level rules. Schematics: checked on the 15 KiCad simulation demos (`CIRCUITO_REAL_SCHEMATICS`, same test file): every placed part, power port and wire is imported. `Sim.*` properties of KiCad's own and of a project's own symbols are honoured for R, C, L, V, I (DC, SIN, PULSE, PWL), D, NPN, PNP, NMOS and PMOS with the `.model` of their library file, and the `.tran`/`.ac`/`.dc`/`.op` cards written on the sheet are kept; three demos (rectifier, amplifier-ac and laser driver) now run end to end; the others stop at a part listed below. Not simulated, and reported by the netlist instead of left out: sub-circuits (13 parts in the demos), raw SPICE devices, IBIS, digital drivers, behavioural expressions (`R='TIME>…'`), VDMOS models, `.options`/`.control` blocks, KiCad's simulator settings that live in the project file. Values such as `100R` and `5k6;1W` are read. The demo outputs were not compared with another simulator, except the rectifier's source against its closed form |
| LTspice `.asc`, Eagle, EasyEDA, Altium formats | Planned | |
| SPICE netlist read and write | Functional | Round-trip tests. Checked on the 444 netlists of ngspice's own `examples/` (BSD-licensed, fetched, never committed): 13 now simulate (with `--include-root` on the examples folder), the rest are refused with the reason (ngspice-only features: XSPICE and code models, transmission lines, BSIM/VBIC/HICUM/VDMOS/numerical device models, `ddt()`, `.if`, `.control` loops, digital devices) and one is slow (a 2 min transient). A two-source `.dc` runs as the first source swept inside and the second as a `.step`, and `'expr'` means `{expr}`. Against ngspice 42 as an external oracle on the 9 that run and have a comparable result: AC to 1e-10 of the peak, a diode DC sweep to 1e-7, linear transient with PWL sources to 3e-10, a BJT amplifier from a KiCad demo to 3e-4 and a switching converter to 2e-4; the fast CMOS inverter edges differ by up to 14% of the swing only at the points between ngspice's coarse steps (the waveforms overlay). A `.control` script is read for its analyses and `.meas` only (of an `if $?batchmode` the batch branch), the display commands are named in a warning, anything that changes the circuit or runs it again is refused; `.csparam` is ignored with a warning; a PULSE longer than its period is cut at the period and says so; models of another `LEVEL` (VBIC, HICUM, BSIM, ...) are refused instead of being run as level 1 |

## Electrical, control and embedded

| Capability | Grade | Evidence and gaps |
|---|---|---|
| Electrical installation design, single-line and multi-line diagrams | Not started | |
| Cable and wiring documentation, terminal plans | Not started | |
| Aircraft electrical systems | Not started | |
| Control systems design | Not started | Lives in Ábaco (block diagrams, state space); not linked to Circuito |
| PLC programming and simulation (IEC 61131-3) | Experimental | Structured Text and ladder written as text, both compiled to one tree and run by one engine (`circuito-plc`, `circuito plc run`): one `PROGRAM` plus user `FUNCTION`s and `FUNCTION_BLOCK`s (instances keep their own state, locals are hidden, recursion and over-deep nesting refused), the elementary types, IF/CASE/FOR/WHILE/REPEAT, the standard timers, edge detectors, counters and bistables, run in a deterministic simulated scan cycle. Timers checked against the standard's timing diagrams (TON released early never fires, TOF holds Q for PT, TP gives one pulse) and a motor start/stop example (`examples/plc/`) whose contactor pulls in exactly 3 s after the start, a ladder version of that motor that matches the Structured Text one scan by scan on the same inputs, and a tank example with a user function and block whose pump and alarm match an independent model written in the test; arbitrary and damaged text and over-deep or over-long expressions never panic. Integer overflow, range and division by zero are errors, never wrapped. Ladder has contacts (normally open and closed, edges, expressions), parallel branches, coils (plain, negated, set, reset) and the standard blocks as boxes. Not supported: a graphical ladder editor, FBD, SFC, IL, user blocks as boxes, arithmetic boxes, named arguments in function calls, block methods and inheritance, arrays, structures, strings, located variables, tasks, any fieldbus or OPC UA, and no connection to the circuit simulator yet. Not compared with another IEC 61131-3 runtime, so no conformance is claimed |
| Embedded and FPGA workflows | Not started | |

## Automation and agents

| Capability | Grade | Evidence and gaps |
|---|---|---|
| AI assistant in the window | Partial | `circuito_app::agent`, 13 tools: circuits drawn from code, changed, simulated, measured and checked, SPICE decks, boards made, edited and routed, controller programs run, and pictures of the window. One undo step per call, and what the person changed since is not taken back. Tests make a circuit and its board end to end, and feed every tool with nonsense. Works with the person's own provider and key; not tried with a real provider |
| Agents of the person over MCP | Partial | `circuito-app --mcp` connects an agent to the open window with the same tools. Off by default, on the loopback only, with a secret per launch; no opening, saving or exporting of files. Checked on Linux in the real window with a scripted client, not with a third party's |

## What the next releases target

Ranked by how many engineers each unblocks:

1. Simulation completeness that LTspice users rely on: device-parameter sensitivities, a loss-aware power-converter example validated against its textbook
   averages.
2. Board editing: push-and-shove beyond rip-up and re-route (moving vias and pads, live while the pointer moves), bottom side, a datasheet-checked footprint library.
3. Opening a Gerber set in an external viewer and recording the result, then a comparison table
   against another simulator's output on the same netlists.
4. Hierarchical sheets, buses, user parts and a symbol library editor.
5. The electrical-documentation and PLC rows: designed with Ábaco's control engines before any
   code is written.

## Revision history

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-12-09 | First matrix; `.meas` added to simulation |
| 2 | 2026-12-09 | `.tf` and `.four` added and validated |
| 3 | 2026-12-09 | `.step param` and subcircuit parameters added and validated |
| 4 | 2026-12-09 | Monte Carlo and corner runs added and validated |
| 5 | 2026-12-09 | `.pz` poles and zeros added and validated |
| 6 | 2026-12-09 | `.sens` DC sensitivity added and validated |
| 7 | 2026-12-09 | Matrix re-based on 0.9.0 (`.pz` and `.sens` released); no row changed |
| 8 | 2026-12-09 | Own polygon boolean and offsets added and validated; copper zone fill added (Functional), with `circuito fill` and the app action |
| 9 | 2026-12-09 | Pours refill in the background after each edit (a setting); no grade changed |
| 10 | 2026-12-09 | Walkaround routing added (engine, `circuito route`, app mode); interactive routing stays Partial |
| 11 | 2026-12-09 | Walkaround at 0/45/90° by default, any angle optional (engine, `--any-angle`, app toggle); no grade changed |
| 12 | 2026-12-09 | KiCad boards checked on 16 real files; bottom-side footprints, footprint arcs, custom pads, self-crossing polygons and user layers added; KiCad row regraded Partial for boards |
| 13 | 2026-12-10 | KiCad schematics checked on 15 real simulation demos: `Sim.*` properties, analysis cards on the sheet, European values, unsimulated parts reported |
| 14 | 2026-12-10 | First push-and-shove slice: `circuito route --shove` re-lays straight tracks in the way, verified by the rules check; interactive routing stays Partial |
| 15 | 2026-12-10 | Checked against ngspice's 444 example netlists with ngspice itself as the oracle; found and fixed that `.tran` started from a source's `DC` value instead of its waveform at t = 0, that a KiCad `VDC` lost its Value (supply read as 0 V) and that a VBIC/HICUM model was run as Gummel-Poon; `.control`, `.csparam`, `DC=`, `20um`, cut PULSE read |
| 16 | 2026-12-10 | Release 0.12.0: no grade changed |
| 17 | 2026-12-10 | `.include`/`.lib`/`.global`, `.model`/`.param` inside `.subckt`, two-source `.dc`, quoted expressions, `METHOD=GEAR` named, `--include-root`; includes regraded Functional and vendor model files Partial |
| 18 | 2026-12-10 | Shove cascades (a track that cannot be laid again lifts its neighbours, 3 rounds) and is in the app as the Shove toggle; interactive routing stays Partial |
| 19 | 2026-12-10 | Design variants added (core, extraction, CLI `--variant`, app selector and per-part changes), with the variant bill of materials, positions and paste (`circuito bom`, `gerber --schematic --variant`) |
| 20 | 2026-12-10 | Hop-over drawn where wires cross without a junction (a preference, drawing only; the netlist does not change) |
| 21 | 2026-12-10 | Jumpers and net ties: parts that join pins/pads inside themselves, schematic and board, KiCad `net_tie_pad_groups` |
| 22 | 2026-12-10 | Design rules editor per board, suggested DRC fixes (app and `circuito fix`) |
| 23 | 2026-12-10 | Behavioural sources (`B`, `E`/`G` `VALUE`/`TABLE`), `.func`, automatic derivatives, `tc1`/`tc2`; ngspice example census with the reasons the rest are still refused |
| 24 | 2026-12-10 | PLC engine: IEC 61131-3 Structured Text with the standard function blocks in a simulated scan cycle (`circuito-plc`, `circuito plc run`); graded Experimental |
| 25 | 2026-12-10 | Release 0.14.0: no grade changed |
| 26 | 2026-12-10 | PLC: user `FUNCTION` and `FUNCTION_BLOCK` (per-instance state, hidden locals, recursion refused); still Experimental |
| 27 | 2026-12-10 | PLC: ladder diagrams as text compiled to the same engine; still Experimental |
| 28 | 2026-12-10 | Release 0.15.0: no grade changed |
| 29 | 2026-12-11 | Release 0.16.0 (window redesign): no grade changed |
| 30 | 2026-12-19 | Release 0.17.0 (more Preferences: interface size, grid spacing, recent files, results on run): no grade changed |
| 31 | 2026-12-21 | Release 0.18.0 (loading banner while the window gets ready, choice of what to start with): no grade changed |
| 32 | 2026-12-22 | Release 0.19.0 (illustrated Preferences; IEC or IEEE resistor symbols, line weights, grid styles, paper, zoom, board and plot defaults): no grade changed |
| 33 | 2026-12-22 | Release 0.20.0 (working screen redesigned: ribbon per task, operating point voltages beside the wires, analyses added from the ribbon, adjustable results panel): no grade changed |
| 34 | 2026-12-22 | Release 0.22.0 (pictures of schematics and boards in the recent files): no grade changed |
| 35 | 2026-12-22 | Release 0.23.0 (loading banner: a minimum time on screen in Preferences and an offer to open with the default settings after two starts that never finished): no grade changed |
| 36 | 2026-12-23 | Release 0.24.0 (navigator with part symbols and run states, analyses named in words, the screen fits small windows; bill of materials and pick-and-place of boards with repeated or missing designators, checked on two public KiCad boards): no grade changed |
| 37 | 2026-12-23 | Release 0.24.1 ("do not populate" mark of KiCad boards kept, and honoured in the bill of materials, the positions and the solder paste; checked on a public KiCad board with 11 such parts): no grade changed |
| 38 | 2026-12-23 | Release 0.24.2 (pours: rounded crossings no longer run out of passes, a strip an edge and a sector a corner instead of a stadium an edge, the sweep looks only at nearby edges; KiCad's stored fills with holes are read): no grade changed (revision 37 is taken by 0.24.1, still open) |
| 39 | 2026-12-23 | Numbers follow the system's region (decimal comma) |
| 40 | 2026-12-23 | Release 0.25.0: autorouter from Planned to Partial, new row for automatic placement (Partial), new row for the AI assistant and MCP (Partial) |
| 41 | 2026-12-30 | Release 0.26.1: MOSFET bulk junctions (body diode), which were missing |
| 42 | 2026-12-30 | On `next`: SPICE2 `POLY`, PSpice `VSWITCH`, resistor models, `TABLE`/`VALUE` without `=`, `IF`, `\|`, `&`, `PWR`/`PWRS`/`LIMIT` in `.param`, `AKO:` models, models local to their subcircuit, `GND` ports, nested and forward parametrised subcircuits, `VT`; TI OPA171, Microchip MCP6041 and ADI AD22057N models checked against ngspice 42 |
| 43 | 2026-12-31 | On `next`: MOSFET level 3 (no short-channel terms), `M`, `LD`, diffusion resistance and capacitance, `LIMIT` bounds in either order, `if $?batchmode`; TI's TLC555 compared with ngspice 42 |
