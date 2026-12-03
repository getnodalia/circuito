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
| egui app: open, view, rules check, simulate, plots | Partially functional; checked by hand under a virtual display on Linux only |
| Circuit code (`.circ`): text to drawing and back | Functional; round-trips and simulates like the drawn circuit in tests, random text never panics |
| Schematic editor: place, wire, move, rotate, mirror, edit, copy/paste, undo, save | Partially functional; the editing steps are unit-tested, the mouse interactions were checked by hand under a virtual display on Linux only; one sheet at a time |
| KiCad: `.kicad_pcb` import (`import-kicad`) | Experimental: tested on boards written by hand from the public format; not yet on boards made by KiCad; bottom-side footprints, footprint arcs and net classes are not imported |
| KiCad: `.kicad_sch` import (`import-kicad`) | Experimental: tested on schematics written by hand from the public format; not yet on files made by KiCad. Symbols travel inside the schematic and wiring is rebuilt from their pin geometry; the egui app opens `.kicad_sch` directly, draws the imported symbols and lets you select, move, rotate, mirror and wire them (the code pane is off for such drawings, and the parts palette does not list them yet); buses, text and graphics are not imported; off-grid points are moved to the 1.27 mm grid |
| KiCad: `.kicad_pcb` export (`export-kicad`) | Experimental: written from the public format and read back by our own importer; KiCad has not opened the output. Bottom-side footprints, net classes, tenting and zone fills with holes are not written (listed as warnings); custom-shaped pads come back as rectangles |
| KiCad: footprint files (`.kicad_mod`, `import-kicad`) | Experimental: one footprint becomes a board holding it; tested on a file written by hand; arcs in the drawing are not imported and there is no library browser or parts palette yet |
| KiCad: symbol libraries (`.kicad_sym`), `.kicad_sch` export, other EDA formats (LTspice `.asc`, Eagle, EasyEDA, Altium) | Planned |
| PCB view in the app: layers, nets, footprints, pours, rules-check findings | Partially functional; the scene builder and the pour triangulator are unit-tested, the interactions were checked by hand under a virtual display on Linux only |
| PCB editing engine (`circuito_pcb::edit`): move, rotate, delete, tracks, routes, vias, snap, pick | Functional; every step validates and is all-or-nothing; 15 tests, including the checks that bad input changes nothing |
| PCB editor in the app: select and drag, rotate, delete, route with corner flip and vias, grid, airwires, background rules check, undo/redo, save as `.circuito-pcb` or `.kicad_pcb` | Partially functional; the board-side logic has 10 tests, the mouse interactions were checked by hand under a virtual display on Linux only; no push-and-shove or walkaround, no placing new footprints, no bottom-side flip, the whole scene is rebuilt on every edit (not measured on a large board) |
| `.ic V(node)=` and `.nodeset V(node)=` | Functional for node voltages: checked against the RC charge and discharge closed forms; `.nodeset` only seeds Newton and is not a way to choose a state of a bistable circuit |
| `.noise`, `.step`, Monte Carlo | Planned |
| Zone fill, autorouting, differential-pair rules | Planned |
| Comparison with another simulator's output | Not done |
| PLC, industrial electrical, FPGA, embedded | Planned |

## Next

1. PCB editor: placing footprints from a library, push-and-shove routing, bottom-side flip, zones; sheet management and hierarchy in the schematic editor, wire dragging
   with live rerouting, and your own parts.
2. Validate Gerber output with an external viewer and publish the result here.
3. Simulation: `.step`, `.noise`, Gummel-Poon, temperature scaling.
4. Zone fill and routing aids.

## Known limitations

See the README of each crate; the important ones: convergence is judged on the solution vector
only; transient output is at the solver's accepted time points; the DRC approximates arcs to 1 µm;
no hierarchical sheets or buses.
