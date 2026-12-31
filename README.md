<div align="center">
  <a href="https://getnodalia.com">
    <img src="https://raw.githubusercontent.com/getnodalia/nodalia-web/main/assets/brand/nodalia-wordmark-badge.svg" width="150" alt="Nodalia">
  </a>
  <br><br>
  <img src="assets/icons/hicolor/512x512/apps/dev.danielmiguelt.Circuito.png" width="192" alt="Circuito">
  <h1>Circuito</h1>
  <p><strong>The electronics application of the Nodalia suite.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/status-early%20stage-orange" alt="Early stage">
    <img src="https://img.shields.io/badge/Rust-native-dea584?logo=rust&logoColor=black" alt="Native Rust">
    <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-2ea44f" alt="MIT OR Apache-2.0">
  </p>

  <p>
    <a href="#overview">Overview</a> ·
    <a href="#screenshots">Screenshots</a> ·
    <a href="#what-it-does">What it does</a> ·
    <a href="#download">Download</a> ·
    <a href="#build-and-run">Build</a> ·
    <a href="#command-line">Command line</a> ·
    <a href="#project-status">Status</a> ·
    <a href="#the-nodalia-suite">Suite</a> ·
    <a href="#license">License</a>
  </p>
</div>

<p align="center">
  <img src="docs/images/circuito-editor-dark.png" width="100%" alt="Circuito in the dark theme with a common-emitter amplifier open: the navigator with its parts and analyses on the left, the schematic beside its circuit code, the properties of the selected transistor on the right and the operating point at the bottom">
</p>

---

## Overview

**Circuito** is the electronics application of [Nodalia](https://getnodalia.com): schematic
capture, circuit simulation, PCB design and manufacturing outputs. It is a native app written in
Rust with engines of its own (no wrapper around SPICE, KiCad or anything else), with no account and
no cloud, and it wears Nodalia Design: rounded islands, the suite's line icons in Circuito's
copper, and the suite's own window controls on Linux.

You draw and edit a circuit with the mouse, or write it as code. The two stay in step: edit the
drawing and the code changes, edit the code and the drawing changes.

> [!IMPORTANT]
> **Circuito is at an early stage.** The board editor is basic (routing can go round obstacles or move a few tracks aside, but it is not interactive push-and-shove, the
> autorouter is for small boards and works through the assistant, and a pour takes about a second to refill after an edit), and nothing here is certified or fit for safety-critical use. Keep a copy of
> circuits that matter.

## Screenshots

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/circuito-editor-light-es.png" alt="The same amplifier in the light theme, with the interface in Spanish" width="100%"><p align="center"><sub><b>Light theme, in Spanish.</b> 30 interface languages, light and dark.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/circuito-context-menu-es.png" alt="The schematic's context menu with cut, copy, paste, duplicate, delete, rotate, mirror, select all and fit to window" width="100%"><p align="center"><sub><b>The editor.</b> Select, move, rotate, mirror, copy and paste, with unlimited undo and redo.</sub></p></td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/circuito-board-realistic-dark.png" alt="A two-layer amplifier board drawn like a finished one: green solder mask, copper under it, gold pads, chip bodies, ground pour and silkscreen" width="100%"><p align="center"><sub><b>The board as a finished one.</b> Solder mask, copper, gold pads, part bodies and silkscreen.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/circuito-board-realistic-white-light.png" alt="The same board with a white solder mask in the light theme" width="100%"><p align="center"><sub><b>Six mask colours,</b> light and dark.</sub></p></td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/circuito-board-dark.png" alt="A two-layer board with one net lit up, the layers panel on the left and the net's properties on the right" width="100%"><p align="center"><sub><b>The board view.</b> Click copper to light up its net.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/circuito-board-route-dark.png" alt="A board with a track being routed from a pad, the preview leg following the pointer and the design rules check listed below it" width="100%"><p align="center"><sub><b>The board editor.</b> Drag footprints, route tracks and vias; the rules check runs as you edit.</sub></p></td>
</tr>
</table>

## What it does

- **A schematic editor.** Drag parts from the list onto the sheet, draw wires that snap to pins and
  to other wires, add net labels, power ports and no-connect flags, and edit references, values and
  models beside the part or in the properties panel. A solved operating point writes each net's
  voltage beside its wire.
- **Instruments on the bench.** Beside the schematic there is an oscilloscope with two probes you put
  on any wire (peak, frequency, gain and phase), the frequency response with its -3 dB point, and
  the current, voltage, power and working region of the part you select. Two channels, with no
  triggers or cursors yet.
- **Circuit code** (`circuito-script`): a short text form of a schematic, one line per part
  (`R1 1k in out`), drawn with automatic placement and routing and written back from a drawing.
  Applying a text to a drawing keeps what you placed. See [`docs/script.md`](docs/script.md).
- **A circuit simulator** (`circuito-sim`): modified nodal analysis with Newton–Raphson, gmin and
  source stepping; DC operating point, AC small-signal and transient analysis. Models: R, C, L,
  mutual inductors, independent and controlled sources, diode, BJT, MOSFET levels 1 and 3, switch and
  op-amp. Analyses run on a worker thread with progress and cancel, and the results are plotted
  with engineering units. `.step` repeats an analysis over a list or a sweep of one resistor,
  capacitor, inductor, source value or the temperature and draws a family of curves; `.noise`
  gives the output and input-referred noise density of resistors and diodes, with each source's
  share. Transistor channel and flicker noise are not modelled (the result says so).
- **A PLC simulator** (`circuito-plc`): IEC 61131-3 Structured Text with functions and function
  blocks of your own, and ladder diagrams written as text, with the standard timers, counters, edge
  detectors and bistables, run in a deterministic scan cycle from the command line
  (`circuito plc run`). Experimental: no graphical ladder editor, FBD or SFC yet, and nothing is
  connected to real equipment. See [`crates/circuito-plc/README.md`](crates/circuito-plc/README.md).
- **SPICE files** (`circuito-spice`): reads and writes R, C, L, V, I, D, E, G, F, H, K, Q, M and S
  cards, `.model`, `.op`, `.dc`, `.ac`, `.tran`, `.noise`, `.step` (also over parameters, with Monte Carlo and corner runs), `.tf`, `.pz`, `.sens`, `.four` and `.meas` (peaks, averages, rms, delays and the frequency where a gain falls to -3 dB, printed by `circuito sim`). `.include` and `.lib` (from the netlist's folder, or the one named with
  `--include-root`), `.global`, and `.model`/`.param` inside a subcircuit. Unsupported cards are errors, never skipped.
- **An electrical rules check** (`circuito-erc`): 25 rules with stable codes, listed in the app and
  available as JSON.
- **PCB outputs** (`circuito-pcb`): a board model, an exact-geometry design-rules check, Gerber
  RS-274X/X2, Excellon drill, pick-and-place and BOM CSV, all built in one go
  (`package::manufacturing`); the app writes them from **File ▸ Export manufacturing files…**.
- **KiCad files** (`circuito-kicad`, experimental): imports a `.kicad_pcb` (KiCad 7 and 8
  syntax) into a board: nets, footprints on both sides and their pads (including custom-shaped
  ones), tracks, vias, zones, outline, graphics and user layers; and a `.kicad_sch` (KiCad 6 to 9)
  into a schematic: every placed symbol with its pins and outline, wires, junctions, labels, power
  ports, no-connect flags and hierarchical sheets. The wiring is rebuilt from KiCad's own
  geometry, so the imported design checks and extracts like a drawn one. Parts simulate from
  KiCad's `Sim.*` properties: resistors, capacitors, inductors, voltage and current sources (DC,
  sine, pulse, piece-wise linear), diodes and transistors with the `.model` card they name in
  their library file, in KiCad's own `Device` library or in a project's own, and the `.tran`,
  `.ac`, `.dc` and `.op` cards written on the sheet. A part whose model Circuito cannot run
  (sub-circuits, IBIS, digital drivers, behavioural expressions) stays in the wiring and makes
  the netlist report why instead of leaving it out. What is not imported (buses, graphics,
  symbol libraries outside the file) is listed, never dropped silently. Boards were checked on 16
  real KiCad boards and schematics on 15 real simulation demos (see `docs/parity.md`), not on
  files KiCad opened after us. The app opens a `.kicad_sch` directly and draws and edits its
  symbols, and opens a `.kicad_pcb` or a `.circuito-pcb` board to look at it. A board also goes
  the other way: `export-kicad` writes a KiCad 8 `.kicad_pcb` (nets, footprints on both sides
  and pads, tracks and arcs, vias, zones, keepouts, outline and graphics) and lists what the
  file cannot hold: net classes, tenting and fills with holes. The writer follows KiCad's public
  format and is tested by reading its own output back; KiCad has not opened these files yet.
  `import-kicad` also reads a library footprint (`.kicad_mod`, KiCad 6 and later) into a board
  holding just that footprint.
- **A board that looks like a board** (egui app): the default view draws the board from above as
  it would be built: solder mask in green, blue, red, black, white or purple, copper showing
  through it, gold pads with plated holes, vias, the cut edge of the board with a soft shadow, the
  silkscreen, and a body for each part (chip resistors and capacitors with end caps, ICs with a
  pin-1 dot, headers, LEDs, transistors). The bodies are inferred blocks of the right size from
  the footprint, not 3D models, and there is no bottom-side or 3D view yet. The **Layers**
  appearance keeps one colour per layer. `examples/demo-board.circuito-pcb` is a board to try it on.
- **A board view** (egui app): layers you can show, hide or see alone, nets you click to light up,
  footprints you can find and pick, copper pours, drill holes, the outline, and the design rules
  check listed with next and previous finding.
- **A board editor** (egui app): drag a footprint, rotate or delete what you picked, route tracks
  from a pad, a via or a track end (click to lay a corner, double-click to finish, `/` flips the
  corner, `Shift+V` drops a via and changes layer), a grid you can change, airwires for what is
  still unconnected, copper pours filled with one button (clearances, thermal relief, minimum width,
  islands removed; filled again in the background as you edit, if you leave that on), undo and redo that merge a drag or a route into one step, the rules check
  running in the background after each edit, and Save as `.circuito-pcb` or `.kicad_pcb`. The Place
  tool (`Shift+P`) drops a footprint from a small library of twelve packages (0402 to 1206 chips,
  SOT-23, SOIC-8, DIP-8, pin headers) with a ghost under the pointer, and the panels create nets
  and assign them to pads. The package dimensions are nominal, not checked against any datasheet.
  Routing does not push or walk around other copper (the rules check tells you when you hit it), footprints
  cannot be flipped to the bottom side yet, and boards saved as `.kicad_pcb` lose what that file
  cannot hold (the app says how many items).
- **An AI assistant**, if you want one: with your own provider and key it draws a circuit, simulates
  and measures it, corrects it, places and routes its board and tests a controller program. Each
  step can be undone, and it cannot open, save or export files. The same tools are there for your
  own agents over MCP (`circuito-app --mcp`), off until you allow it in Preferences.
- **Engineering values** such as `4.7k` and `100n`, source waveforms and a 19-part library
  (`circuito-core`).

What the engines were checked against is written in each crate's README. Simulation results were
compared with analytic solutions and the published model equations, not with another simulator, and
the Gerber and Excellon files were read back by our own readers, not opened in an external viewer.
What does not exist yet is in [`ROADMAP.md`](ROADMAP.md): interactive push-and-shove routing (tracks can already go round obstacles or move a few others aside), hierarchical sheets in
the editor, editing the symbols an import brings, a library of your own parts, KiCad schematic export, a
3D board, a graphical ladder editor, FBD and SFC, and FPGA tools.

## Download

Packages for Linux, macOS and Windows are on the
[releases page](https://github.com/getnodalia/circuito/releases/latest) and at
[getnodalia.com/circuito](https://getnodalia.com/circuito). None is signed with a developer
certificate, so the first start asks you to confirm.

[Nodalia Launcher](https://getnodalia.com/launcher) installs it and keeps it up to date too.

| System | File | Notes |
|---|---|---|
| Linux x86_64 | `circuito-<version>-linux-x86_64.AppImage` | Make it executable and run it. |
| | `.deb`, `.rpm`, `.tar.gz` of the same name | `sudo apt install ./circuito-<version>-linux-x86_64.deb`, `sudo dnf install ./circuito-<version>-linux-x86_64.rpm`, or unpack the tarball. |
| macOS | `circuito-<version>-macos-universal.dmg` | Intel and Apple silicon. Ad hoc signed, not notarized: open the app with right click, Open. |
| Windows x64 | `circuito-<version>-windows-x64.msi` | For your account or for everyone. SmartScreen warns on the first start (More info, Run anyway). |
| | `circuito-<version>-windows-x64-portable.zip` | Unpack anywhere. |

Each package has the desktop app (`circuito-app`) and the `circuito` command. Checksums are in
`SHA256SUMS` (Linux), `SHA256SUMS-macos` and `SHA256SUMS-windows`. The release pipeline is described
in [`docs/release-notes/README.md`](docs/release-notes/README.md) and the packaging scripts are in
[`packaging/`](packaging/).

## Build and run

You need a recent stable Rust toolchain. On Linux, the app also needs `libxkbcommon-x11-0` and
`libegl1` at run time.

```bash
git clone https://github.com/getnodalia/circuito.git
cd circuito
cargo run --release -p circuito-app -- examples/divider.circ
```

The gate that CI runs:

```bash
cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked
```

## Command line

`circuito` runs the same engines without the interface: `sim`, `erc`, `netlist`, `drc`, `fill`,
`gerber`, `import-kicad` and `export-kicad`, with table, CSV or JSON output.

```console
$ circuito sim examples/divider.circuito
* .op  [circuito-sim 0.1.0-dev; dc: newton]
V(IN)   1.000000000e1 V
V(OUT)  6.875000000e0 V
$ circuito erc examples/divider.circuito
examples/divider.circuito: 0 error(s), 0 warning(s), 0 note(s)
$ circuito gerber examples/sample-board.circuito-pcb --out out/
```

## Project status

| Area | State |
|---|---|
| Engines (core, SPICE, simulator, rules check, PCB outputs) | Working, checked against analytic solutions and read back by our own readers |
| Schematic editor and circuit code | Working: one sheet at a time |
| PCB view (layers, nets, footprints, rules check) | Working |
| PCB editor (move, rotate, delete, route, vias, undo, save) | Partially working: basic routing only, checked by hand on Linux |
| In-app updates | Working: the shared Nodalia updater checks GitHub Releases at start (can be turned off in Preferences) and from the menu; checked by hand on Linux only, replacing a running AppImage or app bundle was not tried here |
| App icon | Done: the face of Gustav Kirchhoff, with two more drawings to choose in Preferences |
| Nodalia interface | Done: Nodalia theme and icons, rounded islands, main menu, Nodalia window controls on Linux |
| Installable packages | Linux, macOS (DMG) and Windows, built by CI for every release |

## App icon

Nodalia app icons are drawings of historical figures, each suite with its own treatment.
Circuito's is Gustav Kirchhoff, whose circuit laws underlie every simulator here. Provenance and
licence are in [`ATTRIBUTION.md`](ATTRIBUTION.md).

## The Nodalia suite

Circuito is one of the applications of [Nodalia](https://getnodalia.com), an independent software
project developed in public by [Daniel Miguel Tejedor](https://danielmigueltejedor.com). It belongs
to the Engineering suite, with Forja, Torno, Vortia, Ábaco and Código.

Contributing and agent rules are in [`AGENTS.md`](AGENTS.md); security is in
[`SECURITY.md`](SECURITY.md).

## License

`MIT OR Apache-2.0`. See [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE).
