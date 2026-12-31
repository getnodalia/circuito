# Next version (not released)

Notes gathered on `next`; they move into `vX.Y.Z.md` when a version is cut.

## Español

### Novedades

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

- `LIMIT` admite sus límites en cualquier orden. Antes, en una fuente de comportamiento, con los límites al revés daba un valor erróneo sin avisar.
- Los MOSFET con `M=` se simulaban como uno solo (con un aviso).
- `.temp` con varias temperaturas simulaba solo la primera sin avisar. Ahora ejecuta cada análisis a cada temperatura.
- A temperaturas distintas de 27 °C, la tensión umbral de los MOSFET y las capacidades de unión no cambiaban. Ahora siguen las leyes de SPICE.

## English

### What's new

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

- `LIMIT` takes its bounds in either order. Before, in a behavioural source, reversed bounds gave a wrong value without warning.
- MOSFETs with `M=` were simulated as a single one (with a warning).
- `.temp` with several temperatures simulated only the first one, without saying so. Every analysis now runs at each temperature.
- Away from 27 °C, the MOSFET threshold voltage and the junction capacitances did not change. They now follow SPICE's laws.
