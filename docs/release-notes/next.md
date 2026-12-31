# Next version (not released)

Notes gathered on `next`; they move into `vX.Y.Z.md` when a version is cut.

## Español

### Novedades

- La simulación lee MOSFET de nivel 3 (sin los efectos de canal corto), con el multiplicador `M`, la difusión lateral `LD` y las resistencias y capacidades de drenador y fuente. El TLC555 de Texas Instruments ya se simula.
- Los transistores bipolares usan el modelo Gummel-Poon completo: alta inyección, fugas, temperatura, resistencia de base y tiempo de tránsito que dependen de la polarización. Antes esos parámetros se ignoraban con un aviso, así que los resultados de modelos de fabricante cambian.
- Los ficheros de ngspice que preguntan `if $?batchmode` en su `.control` se abren.

### Correcciones

- `LIMIT` admite sus límites en cualquier orden. Antes, en una fuente de comportamiento, con los límites al revés daba un valor erróneo sin avisar.
- Los MOSFET con `M=` se simulaban como uno solo (con un aviso).

## English

### What's new

- The simulator reads level 3 MOSFETs (without short-channel effects), with the multiplier `M`, the lateral diffusion `LD` and the drain and source resistances and capacitances. Texas Instruments' TLC555 now simulates.
- Bipolar transistors use the full Gummel-Poon model: high injection, leakage, temperature, and base resistance and transit time that depend on bias. Those parameters used to be ignored with a warning, so results with vendor models change.
- ngspice files whose `.control` asks `if $?batchmode` open.

### Fixes

- `LIMIT` takes its bounds in either order. Before, in a behavioural source, reversed bounds gave a wrong value without warning.
- MOSFETs with `M=` were simulated as a single one (with a warning).
