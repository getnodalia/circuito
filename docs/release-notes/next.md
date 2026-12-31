# Next version (not released)

Notes gathered on `next`; they move into `vX.Y.Z.md` when a version is cut.

## Español

### Novedades

- Interfaz nueva, pensada como un banco de laboratorio. El esquema ocupa toda la ventana, con las herramientas en una barra flotante, y los instrumentos quedan siempre a la vista: osciloscopio con dos sondas, respuesta en frecuencia y punto de trabajo.
- Las sondas se ponen sobre un cable. El osciloscopio mide pico, frecuencia, ganancia y fase entre las dos, y la respuesta en frecuencia marca el punto de -3 dB.
- El punto de trabajo muestra la corriente, la tensión y la potencia del componente elegido y, en un transistor, la zona en la que trabaja.
- Al elegir un componente aparecen a su lado su valor, girar, reflejar y borrar.
- Un selector arriba a la izquierda cambia entre Esquema, Placa y Lista de red, y cada uno tiene sus propias herramientas.
- Inicio y Preferencias nuevos, como los del resto de la suite de Ingeniería, con los iconos nuevos de Nodalia. Preferencias ya no cambia de tamaño entre secciones.
- La simulación lee MOSFET de nivel 3 (sin los efectos de canal corto), con el multiplicador `M`, la difusión lateral `LD` y las resistencias y capacidades de drenador y fuente. El TLC555 de Texas Instruments ya se simula.
- Los transistores bipolares usan el modelo Gummel-Poon completo: alta inyección, fugas, temperatura, resistencia de base y tiempo de tránsito que dependen de la polarización. Antes esos parámetros se ignoraban con un aviso, así que los resultados de modelos de fabricante cambian.
- Los ficheros de ngspice que preguntan `if $?batchmode` en su `.control` se abren.
- Los MOSFET cuyo modelo da `TOX` (y los de nivel 3) tienen las capacidades de puerta del canal (modelo de Meyer), que antes faltaban. Las conmutaciones de estos circuitos cambian: ahora tardan lo que deben, como en ngspice.
- Los transistores bipolares tienen la capacidad de sustrato (`CJS`) y se conecta el nodo de sustrato, que antes se ignoraba.
- Se aceptan condensadores negativos, que usan algunos modelos de fabricante.
- Integración Gear de segundo orden (`.options method=gear`), que antes se ignoraba.
- La simulación de circuitos grandes es mucho más rápida, con un solver disperso propio. Un amplificador de 175 nodos pasa de 7 s a 0,24 s.
- Cuando un análisis no converge, se intenta otra vez con las ecuaciones equilibradas y más iteraciones, y el resultado lo avisa.

### Correcciones

- Los MOSFET con `M=` se simulaban como uno solo (con un aviso).

## English

### What's new

- A new interface, laid out like a lab bench. The schematic fills the window, with its tools on a floating bar, and the instruments stay in view: an oscilloscope with two probes, the frequency response and the operating point.
- Probes go on a wire. The oscilloscope measures peak, frequency, and the gain and phase between the two, and the frequency response marks the -3 dB point.
- The operating point shows the current, voltage and power of the selected part and, for a transistor, the region it works in.
- Selecting a part shows its value, rotate, mirror and delete next to it.
- A selector at the top left switches between Schematic, Board and Netlist, each with its own tools.
- New Home and Preferences, like the rest of the Engineering suite, with Nodalia's new icons. Preferences no longer changes size between sections.
- The simulator reads level 3 MOSFETs (without short-channel effects), with the multiplier `M`, the lateral diffusion `LD` and the drain and source resistances and capacitances. Texas Instruments' TLC555 now simulates.
- Bipolar transistors use the full Gummel-Poon model: high injection, leakage, temperature, and base resistance and transit time that depend on bias. Those parameters used to be ignored with a warning, so results with vendor models change.
- ngspice files whose `.control` asks `if $?batchmode` open.
- MOSFETs whose model gives `TOX` (and level 3 ones) have the gate capacitances of the channel (Meyer's model), which were missing. Switching in those circuits changes: it now takes the time it should, as in ngspice.
- Bipolar transistors have the substrate capacitance (`CJS`), and the substrate node, which used to be ignored, is connected.
- Negative capacitances, which some vendor models use, are accepted.
- Second-order Gear integration (`.options method=gear`), which used to be ignored.
- Large circuits simulate much faster, with our own sparse solver. A 175-node amplifier goes from 7 s to 0.24 s.
- An analysis that does not converge is tried again with equilibrated equations and more iterations, and the result says so.

### Fixes

- MOSFETs with `M=` were simulated as a single one (with a warning).
