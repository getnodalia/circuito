# Built-in part library

Every symbol in `crates/circuito-core/src/library.rs` is **original work** drawn for Circuito.
The shapes follow textbook schematic conventions (a box for a resistor, two plates for a
capacitor, a triangle and a bar for a diode, a circle with a line for a transistor); no other
tool's symbol files, libraries or artwork were opened, traced or copied. The geometry is data
(`Shape` values on an integer grid of 1.27 mm), so it is also what the application draws.

Parts: R, C, C_POL, L, V, I, D, LED, ZENER, NPN, PNP, NMOS, PMOS, OPAMP, OPAMP_PWR, SWITCH, POT,
TRANSFORMER, FUSE, and the power symbols GND and VCC.

The default simulation models (`D`, `LED`, `DZ`, `NPN`, `PNP`, `NMOS`, `PMOS`, `SW`, `OPAMP`) are
generic, textbook-typical parameter sets chosen for plausible behaviour (for example the LED model
gives about 1.9 V at 10 mA). They are not the parameters of any manufacturer's part; replace them
with a `.model` card for the real device.

The part list in the editor (`apps/circuito/src/parts.rs`) groups these by use; a test checks that
every part of the library is offered and every entry exists.

## Symbols a schematic carries itself

A schematic can hold symbols of its own (`Schematic::symbols`, saved in the `.circuito` file under
`symbols`) for parts the built-in list does not have. `Schematic::library()` is the built-in list
plus those, and every consumer that resolves connectivity (`resolve_nets`, the netlist extractor,
the rules check) uses it. A symbol id may not repeat a built-in id or another symbol's id; pins,
shapes and text are bounded like the rest of the file.

A symbol's `device` says how it simulates. `generic` (an integrated circuit, a connector, a flag)
takes part in connectivity and the rules check and is left out of the netlist; the other devices
use the pin order of the built-in part of the same kind (a diode is anode then cathode, a
bipolar transistor collector, base, emitter, a MOSFET drain, gate, source). Parts that share a
reference (the units of a quad op-amp) carry a `unit` field so the duplicate-reference rule lets
them be.

The `.kicad_sch` importer fills this section; see `crates/circuito-kicad`. The app draws these
symbols and lets you select, move, rotate, mirror and wire them. It does not list them in the
parts palette, and the code pane is turned off for a drawing that carries them, because the text
form cannot describe them.
