# circuito-spice

A SPICE netlist reader and writer for `circuito_core::netlist::Netlist`.

## API

- `parse(&str) -> Result<Parsed, ParseError>`: `Parsed` has the netlist and `warnings`; a
  `ParseError` carries the 1-based line and a message that says what to do.
- `write(&Netlist) -> Result<String, NetlistError>`: deterministic SPICE text that `parse` reads
  back to an equal netlist.
- `expr`: the `{expression}` evaluator for `.param` (arithmetic, parameters, common functions).

## Supported

Title line, comments (`*`, inline `;` and ` $`), continuation lines (`+`), case-insensitive input,
SI suffixes, `.param` with `{expr}` (including `mc`, `flat`, `gauss`, `wc` for Monte Carlo and corner runs with `.param run=0` and `.step param run`), `.model` (D, NPN, PNP, NMOS, PMOS, SW, OPAMP), `.subckt` /
`.ends` (with `PARAMS: K=V` parameters, no nesting), `.options`, `.temp`, `.op`, `.dc`, `.ac`, `.tran`, `.noise`, `.step` (also `.step param`), `.end`
(text after it is ignored), elements R C L V I D E G F H K S Q M U X, sources with DC, AC, SIN,
PULSE, PWL and EXP.

`.meas` (`.measure`) is read: `MAX MIN PP AVG RMS INTEG`, `FIND ... AT`, `FIND ... WHEN`, `WHEN` and `TRIG/TARG`, for `.dc`, `.ac` and `.tran`
(see `circuito_core::measure`). `.print .plot .probe .save .width` are ignored with a warning. `.ic V(node)=value`
and `.nodeset V(node)=value` are read (node voltages only, top level only).
`.tf V(node) SRC`, `.pz V(node) SRC`, `.sens V(node)` and `.four freq [harmonics] V(node) ...` are read (see
`circuito_core::fourier`). `.include .lib .global` and anything else are errors, never silently
skipped. A netlist can never make the reader open a file. Input is limited to 16 MiB and 64 KiB per
logical line.

## Verified

`cargo test -p circuito-spice`: 3 unit and 13 integration tests. A netlist using every card parses
to the expected structure; write-then-parse is the identity (also for flattened netlists and for
generated simple netlists); line numbers on errors; `.include` refused without reading anything;
ignored commands warn; arbitrary text, random cards, truncations and byte mutations of a full
netlist never panic.

## Not done

Nested `.subckt` definitions, `.param` or `.model` inside a subcircuit, instances of a parametrised subcircuit inside another subcircuit, more than one `.step`, behavioural
sources (`B`), transmission lines, and vendor model dialects. A deck that uses them fails with the
line and the reason.
