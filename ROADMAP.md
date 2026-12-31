# Circuito roadmap

Only what runs is described as existing. Levels: planned, experimental, partially functional,
functional, validated (against analytic or published references), production-mature.

| Area | State |
|---|---|
| Values, netlist, schematic model, part library | Functional |
| SPICE reader/writer | Functional for the supported cards; others are refused with a line number |
| DC operating point | Validated against closed forms (dividers, bridge, controlled sources, diode, BJT, MOSFET, op-amp) |
| AC analysis | Validated against transfer functions (RC, series RLC, transformer, small-signal gain) |
| Transient | Validated against closed forms (RC, RL, RLC, LC); measured order 2 (trapezoidal) and 1 (backward Euler) |
| ERC | Functional, 25 rules |
| PCB model and DRC | Functional; boundary-tested at the rule value and 1 nm below |
| Gerber and Excellon output | Experimental: round-trips through our own readers; not opened in an external CAM viewer |
| CLI: `sim`, `erc`, `netlist` | Functional on Linux |
| CLI: `drc`, `gerber` | Functional on Linux; the sample board is DRC-clean, its Gerber files were read back by our own reader only |
| egui app: instruments beside the schematic (two-probe oscilloscope, frequency response, operating point) | Functional; measurements unit-tested on known waves, no triggers or cursors |
| egui app: open, view, rules check, simulate, plots | Partially functional; checked by hand under a virtual display on Linux only |
| Circuit code (`.circ`): text to drawing and back | Functional; round-trips and simulates like the drawn circuit in tests, random text never panics |
| Schematic editor: place, wire, move, rotate, mirror, edit, copy/paste, undo, save | Partially functional; the editing steps are unit-tested, the mouse interactions were checked by hand under a virtual display on Linux only; one sheet at a time |
| KiCad: `.kicad_pcb` import (`import-kicad`) | Experimental: tested on boards written by hand from the public format; not yet on boards made by KiCad; bottom-side footprints, footprint arcs and net classes are not imported |
| KiCad: `.kicad_sch` import (`import-kicad`) | Experimental: tested on schematics written by hand from the public format; not yet on files made by KiCad. Symbols travel inside the schematic and wiring is rebuilt from their pin geometry; the egui app opens `.kicad_sch` directly, draws the imported symbols and lets you select, move, rotate, mirror and wire them (the code pane is off for such drawings, and the parts palette does not list them yet); buses, text and graphics are not imported; off-grid points are moved to the 1.27 mm grid |
| KiCad: `.kicad_pcb` export (`export-kicad`) | Experimental: written from the public format and read back by our own importer; KiCad has not opened the output. Bottom-side footprints, net classes, tenting and zone fills with holes are not written (listed as warnings); custom-shaped pads come back as rectangles |
| KiCad: footprint files (`.kicad_mod`, `import-kicad`) | Experimental: one footprint becomes a board holding it; tested on a file written by hand; arcs in the drawing are not imported and there is no library browser or parts palette yet |
| KiCad: symbol libraries (`.kicad_sym`), `.kicad_sch` export, other EDA formats (LTspice `.asc`, Eagle, EasyEDA, Altium) | Planned |
| PCB view in the app: layers, nets, footprints, pours, rules-check findings, and a realistic top view (mask colours, gold pads, part bodies inferred from footprints) | Partially functional; the scene builder and the pour triangulator are unit-tested, the interactions were checked by hand under a virtual display on Linux only |
| PCB editing engine (`circuito_pcb::edit`): move, rotate, delete, tracks, routes, vias, snap, pick, place a footprint, new nets, pad nets | Functional; every step validates and is all-or-nothing; 15 edit tests and 5 library tests, including the checks that bad input changes nothing |
| Footprint library (`circuito_pcb::library`) | Partially functional: 12 packages (chip R/C 0402 to 1206, SOT-23, SOIC-8, DIP-8, 1x02 and 1x04 headers); dimensions are nominal and were not compared with datasheets or IPC land patterns |
| PCB editor in the app: select and drag, rotate, delete, route with corner flip and vias or round the copper in the way (Walkaround), grid, airwires, background rules check, undo/redo, save as `.circuito-pcb` or `.kicad_pcb` | Partially functional; the board-side logic has 12 tests, the mouse interactions (including the Place tool and its ghost) were checked by hand under a virtual display on Linux only; no push-and-shove (the walkaround never moves existing copper), no bottom-side flip, the whole scene is rebuilt on every edit (not measured on a large board) |
| `.ic V(node)=` and `.nodeset V(node)=` | Functional for node voltages: checked against the RC charge and discharge closed forms; `.nodeset` only seeds Newton and is not a way to choose a state of a bistable circuit |
| `.step` | Functional: one card per netlist, linear/decade/octave sweeps or a list over R, C, L, a source value or `TEMP`, at most 1000 values; the analysis runs once per value (cancelable) and the app draws a family of curves. Stepped transients are resampled onto one axis (the result says so); elements inside subcircuits cannot be stepped by name |
| `.step param NAME` and subcircuit parameters | Validated against closed forms (divider, RC response, parameters in sources and expressions, instances with their own values and defaults, a global parameter stepped through an instance). A parameter is substituted as the cards are read, so each value reads the netlist again (bounded work); each distinct set of subcircuit values becomes an ordinary subcircuit. Not supported: `.param` or `.model` inside a subcircuit body, an instance of a parametrised subcircuit inside another subcircuit, a parametrised definition after its instances |
| `.noise` | Validated against closed forms: the thermal noise of a divider (4kT·R1‖R2), an RC low pass (4kTR/(1+(ωRC)²), 1e-9 relative), kT/C, diode shot noise and temperature scaling. Resistors, parasitic series resistances and diode shot noise only: transistor channel and flicker noise are not modelled and the result warns. Not compared with another simulator |
| `.meas` | Validated: max, min, pp, avg, rms, integ over a window, find at / when, when, trig/targ, on `.dc`, `.ac` and `.tran` results (also stepped runs). Checked against the RC step and low pass, the series RLC (resonance and bandwidth) and the rms of a sine; `sim` prints them and exits 1 when one cannot be taken. Linear interpolation between samples, so accuracy follows the sample density |
| `.tf` | Validated against closed forms: dividers, a finite-gain inverting amplifier (gain, input and output resistance), a diode's dynamic resistance; linearised at the operating point, one output node and one source. `sim` prints `V(OUT)/SRC`, `Rin(SRC)` and `Rout(V(OUT))` |
| `.pz` | Validated against closed forms: RC and RLC networks, a lead network's zero, a double zero at the origin, a ladder against its polynomial, a diode's small-signal pole; poles and zeros of one `V(out)/SRC` at the operating point, listed in the app and by `sim` |
| `.sens` | Validated against closed forms: a divider, a current source into a resistance, a bridge and a diode circuit's implicit derivative; central differences of the operating point for every resistor and independent source, listed in the app and by `sim`. Device model parameters are not perturbed |
| `.four` | Validated: Fourier components and THD of the last period of a transient, checked on the square wave (2/(nπ)), an RC filter's transfer function and a pure sine. Exact for the piecewise-linear curve through the samples; warns when there are fewer than 20 samples per harmonic and fails the run when the run is shorter than a period |
| Monte Carlo and corner runs | Validated: `mc(x,tol)`, `flat(x)`, `gauss(sigma)` and `wc(x,tol)` inside `{ }` with `.param run=0` and `.step param run 1 N 1` (N up to 1000); the draw is a hash of seed, run and the call's place in the netlist, so a netlist always draws the same circuits, and run 0 is the nominal one. Checked against the analytic spread of a divider, a Gaussian resistor and an RC time constant, and the four corners of two tolerances. `circuito sim` prints mean, sigma, min and max of every signal and `.meas` over the runs (`--summary` only those). Uniform and normal draws only; `wc` is the worst case only for results monotonic in each tolerance |
| Polygon boolean and offsets (own engine) | Validated against exact areas, the circle-lens formula, point sampling and an exact winding oracle (see `docs/parity.md`); integer nanometre geometry |
| Copper zone fill (`circuito fill`, "Fill the pours" in the app) | Functional: clearances, thermal relief, minimum width, islands, priorities; checked by closed-form areas and the rules check. Refilled in the background after each edit (a setting); not compared with another tool's fill |
| Walkaround routing (`circuito route`, "Walkaround" in the app) | Functional: the shortest clearance-keeping track, at 0/45/90° by default or at any angle (`--any-angle`, the "Any angle" toggle), checked against the closed-form length round a via and by the rules check on random obstacle fields and the demo board; the 45° legs come from a greedy pass over the any-angle path (about 3% longer round a via, not the optimum); never moves existing copper, avoids no pours, gives up above 2,500 corners |
| Push-and-shove routing (rip-up and re-route of a few straight tracks with cascade: `circuito route --shove` and the app's Shove toggle; not interactive, no vias or pads), differential-pair rules | Slice: Functional on synthetic channels; rest planned |
| Automatic placement and autorouting, through the assistant | Partial: small two-layer boards are placed, joined and pass the rules check; a greedy placement, no commands of its own in the menus or the CLI yet |
| AI assistant and MCP (`circuito-app --mcp`) | Partial: draws, simulates, checks, lays out boards and runs controller programs; not tried with a real AI provider yet |
| Comparison with another simulator's output | Not done |
| PLC: IEC 61131-3 Structured Text (with your own functions and function blocks) and ladder as text, run in a simulated scan cycle (`circuito plc run`) | Experimental: no graphical ladder editor, no FBD/SFC, no fieldbus; not compared with another runtime |
| Industrial electrical documentation, FPGA, embedded | Planned |

The row-by-row comparison with what engineers expect from the established tools is in
[`docs/parity.md`](docs/parity.md).

## Next

1. PCB editor: push-and-shove routing, bottom-side flip, a larger and verified footprint library; sheet management and hierarchy in the schematic editor, wire dragging
   with live rerouting, and your own parts.
2. Validate Gerber output with an external viewer and publish the result here.
3. Simulation: Gummel-Poon, transistor noise, device-parameter sensitivities.
4. Routing aids.

## Known limitations

See the README of each crate; the important ones: convergence is judged on the solution vector
only; transient output is at the solver's accepted time points; the DRC approximates arcs to 1 µm;
no hierarchical sheets or buses.
