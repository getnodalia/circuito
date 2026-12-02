# circuito-kicad

KiCad file formats for Circuito, written from KiCad's public file-format documentation.

| Module | Reads | Into |
|---|---|---|
| `sexpr` | the S-expression syntax every KiCad file shares | a bounded tree |
| `pcb` | `.kicad_pcb` (KiCad 7 and 8) | a `circuito-pcb` board |
| `sch` | `.kicad_sch` (KiCad 6 to 9), with sub-sheets through a loader | a `circuito-core` schematic |

Every reader is bounded (size, nesting depth, node count) and never panics on hostile input; what
is not imported is returned as warnings, not dropped silently.

## Schematic import

* Symbols come from the file's own `lib_symbols`: each placed symbol becomes a part whose symbol is
  stored in the schematic with its pin numbers, names, electrical types and positions, and an
  outline. Connectivity is rebuilt by Circuito's net resolver from the same geometry KiCad uses.
* KiCad coordinates are millimetres; Circuito's grid unit is 1.27 mm. A point more than 0.01 mm off
  that grid is moved to the nearest grid point and counted in one warning.
* Library coordinates point up and schematic coordinates point down; rotation turns
  counter-clockwise and `(mirror x)` / `(mirror y)` act before it. A test places a symbol in all
  twelve orientations and compares every pin with an independent calculation of KiCad's rule.
* Plain `Device` symbols (`R`, `C`, `CP`, `L`, `D`, `LED`, `D_Zener`, `Q_NPN_BCE`-style
  transistors) simulate; their pins are reordered to the netlist extractor's convention. All other
  symbols are generic: connectivity and rules only.
* Power symbols become power ports (the net name is the symbol's value); `PWR_FLAG` stays a part so
  the rules check still sees a power output. Sheet pins and hierarchical labels meet through a
  global label named `<sheet path>/<pin>`.
* Not imported: buses and bus entries, text, graphics outside symbols, images, simulation
  settings. Symbol outlines are snapped to the grid.

## What this was checked against

Hand-written fixtures from the public documentation only. No file made by KiCad was available to
read or to compare with, so the orientation rule and the library conventions are the documented
ones, not confirmed against the program.
