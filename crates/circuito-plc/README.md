# circuito-plc

Circuito's PLC engine: IEC 61131-3 **Structured Text** and ladder (as text) run in a deterministic scan cycle.

It is a simulator for controller logic. It drives no hardware, speaks no fieldbus and **makes no
claim of conformance** with IEC 61131-3 or with any vendor's runtime; what is and is not
supported is listed here, and every other construct is refused with a message that names the line.

```rust
let mut plc = circuito_plc::Plc::new(circuito_plc::parse(source)?)?;
plc.set_input("start_pb", circuito_plc::Value::Bool(true))?;
plc.scan(10_000)?; // 10 ms
let on = plc.get("contactor");
```

From the command line: `circuito plc run program.st --inputs table.csv --csv` (see
`examples/plc/`).

## Time

The first scan is at t = 0 and each later scan is one fixed period after the last. Timers and
counters read that simulated clock, never the wall clock, so a run is reproducible to the bit and
does not depend on the speed of the machine. A real controller's jitter, task priorities and I/O
update times are not modelled.

## Supported

- One `PROGRAM` per file, plus any number of user `FUNCTION`s and `FUNCTION_BLOCK`s in any order
  (see below), with `VAR_INPUT`, `VAR_OUTPUT`, `VAR` (and `CONSTANT`, `RETAIN` accepted; no power
  cycle is simulated), initial values.
- Types BOOL, SINT, INT, DINT, LINT, USINT, UINT, UDINT, REAL/LREAL (64-bit), TIME.
- Statements: `:=`, IF/ELSIF/ELSE, CASE (lists, ranges, ELSE), FOR (with BY), WHILE, REPEAT,
  EXIT, RETURN, function block calls with `:=` inputs and `=>` outputs.
- Operators with the standard's precedence (`**` above unary minus and NOT, then `* / MOD`, `+ -`,
  comparisons, `= <>`, `AND &`, `XOR`, `OR`), time literals (`T#1h2m3s4ms`, `T#1.5s`), based
  integers (`16#FF`), and the functions ABS SQRT LN LOG EXP SIN COS TAN ASIN ACOS ATAN TRUNC MIN MAX
  LIMIT SEL and `X_TO_Y` conversions.
- Standard blocks: TON, TOF, TP, R_TRIG, F_TRIG, CTU, CTD, CTUD, SR, RS.
- User `FUNCTION name : TYPE`: inputs in declaration order, called in expressions with positional
  arguments, result assigned to the function's own name, fresh variables on every call (a function
  keeps nothing and cannot hold a block instance).
- User `FUNCTION_BLOCK`: `VAR_INPUT`, `VAR_OUTPUT` and `VAR`; every instance keeps its own
  variables between scans; called as `inst(in := x, out => y)`; from outside, only inputs (written)
  and outputs (read as `inst.out`, also a CSV column) are visible, locals are hidden. Blocks may
  hold standard blocks and other user blocks and call functions.
- Recursion, direct or through other units, is refused (the standard forbids it), as are chains of
  units more than 32 deep and programs that allocate more than 100,000 variables with instances
  counted.

## Ladder as text

A file may hold a `LADDER` instead of a `PROGRAM`; it declares variables the same way and is
compiled to the same tree as Structured Text, so both run in the same scan cycle and can use the
same functions and blocks. Each `RUNG ... END_RUNG` is a chain read left to right, power flowing
from the left:

```text
RUNG [ start_pb | run ] /stop_pb BOX TON delay ( PT := T#3s ) -> ( run ) ( S started ) END_RUNG
```

- `x` is a normally open contact, `/x` a normally closed one, `RISING x` / `FALLING x` conduct for
  one scan on an edge, `{ expression }` conducts when a BOOL expression is true.
- `[ chain | chain ]` is a parallel branch; an empty branch (`[ a | ]`) is a plain wire.
- `BOX TYPE name ( arg := value, out => variable )` runs a standard block (TON TOF TP R_TRIG F_TRIG
  CTU CTD SR RS) declared in `VAR`; the power flow feeds its main input (`IN`, `CLK`, `CU`, `CD`,
  `S1`, `S`) and its main output (`Q` or `Q1`) is the power flow afterwards.
- After `->` come the coils: `( y )`, `( /y )` negated, `( S y )` set, `( R y )` reset.
- Each rung's power is a variable `RUNG_n` (a column in a run), edge contacts hold hidden
  `EDGE_n` blocks and a parallel group after a long chain holds `NODE_n`. A rung may hold 500
  elements. The words `BOX`, `RISING` and `FALLING` cannot be used as contact names.

## Choices where the standard leaves room, or where we are stricter

- Integers are never wrapped: a value outside the range of the variable it is stored in, an
  overflow, a division by zero, a non-finite REAL and a function outside its domain are errors
  naming the line, and the run stops there. Intermediate integer results are 64-bit.
- `MOD` by zero is zero, as the standard defines it. `REAL_TO_INT` rounds halves away from zero;
  `TRUNC` cuts.
- An INT is never converted to or from REAL silently, except that an integer widens to REAL in
  arithmetic and when stored in a REAL.
- A scan that executes more than 5,000,000 statements is stopped as a runaway loop.
- Mistakes (unknown names, writing an input or a constant, an output of a block written to, a
  literal that cannot fit) are found when the program loads, even in branches that never run.

## Not supported yet

A graphical ladder editor, FBD, SFC and IL; user blocks and arithmetic as ladder boxes (use
Structured Text, which a ladder can call from a `{ expression }` contact); several programs per file; named arguments when calling a function,
`VAR_OUTPUT` of a function, block inheritance and methods; arrays,
structures, strings and enumerations; located variables (`AT %IX0.0`); tasks and priorities;
`VAR_GLOBAL`, `VAR_IN_OUT`; the bit-string types (BYTE, WORD...); the time-of-day and date types;
retention across a power cycle; online change. No OPC UA, Modbus or any other connection.

## Tests

`tests/st.rs` checks the timers against the standard's timing diagrams (a TON released early never
fires, a TOF holds Q for PT after the fall, a TP gives one pulse), the edge detectors, counters and
bistables, the statements, the arithmetic rules and the error messages. `tests/ladder.rs` checks ladder logic against Boolean formulas over every input combination, set
and reset coils, edge contacts and boxes, and runs the ladder motor of `examples/plc/` against its
Structured Text twin scan by scan. `tests/pou.rs` checks user functions and blocks (fresh locals, per-instance state, nesting,
use before definition, recursion and depth limits, hidden locals). `tests/robust.rs` feeds
arbitrary and damaged text to the parser and the input-table reader and checks that deep nesting and
very long expressions are refused instead of overflowing the stack. Nothing here has been compared
with another IEC 61131-3 runtime.
