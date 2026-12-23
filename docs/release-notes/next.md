# Pendiente para la próxima versión · Pending for the next release

## Español

### Novedades

- **Asistente de IA.** Su botón está en la barra superior. Pídele un circuito y lo dibuja, lo simula, mide el resultado, revisa las reglas y lo corrige. Cada paso se puede deshacer, y no puede abrir, guardar ni exportar archivos. Necesita un proveedor de IA y tu propia clave, que eliges en Preferencias, Asistente de IA.
- **Placas de principio a fin.** El asistente hace la placa del circuito abierto: elige las huellas, coloca los componentes, rellena el plano de masa, traza las pistas y las vías que faltan y comprueba las reglas de diseño.
- **Programas de autómata.** Escribe un programa en texto estructurado o en escalera y lo prueba en simulación. No se conecta a ningún equipo.
- **Tus propios agentes.** Un agente compatible con MCP puede usar las mismas herramientas en la ventana abierta con `circuito-app --mcp`. Está desactivado hasta que lo permitas en Preferencias.
- **Nombres siempre legibles.** Al girar un componente de la placa, su nombre impreso ya no queda del revés.
- **Iconos propios.** La cinta y los paneles usan dibujos hechos por Nodalia: piezas sólidas y redondeadas, siempre con la misma separación entre ellas, y cada pieza tiene el color de lo que representa.
- **Un mismo lenguaje.** Todas las apps de ingeniería dibujan sus iconos con el mismo juego, así que una misma orden se ve igual en todas.
- **Nítidos en claro y en oscuro.** Los bordes se ajustan a los píxeles de la pantalla, y una orden desactivada se ve en un solo tono.
- **Icono de la aplicación nuevo.** Gustav Kirchhoff sigue siendo la cara de Circuito, ahora dibujado por Nodalia, entre pistas de cobre. Las apps de ingeniería comparten el fondo de grafito y una forma luminosa en su color, para reconocerlas juntas de un vistazo.

### Notas

- El trazado automático está pensado para placas pequeñas y, por ahora, solo se usa a través del asistente. Las asignaciones de patillas que propone son las habituales: compáralas con la hoja de datos de cada componente.
- Los circuitos sin guardar muestran su título en la pestaña.
- Las herramientas se han probado en la ventana real en Linux, pero no con un proveedor de IA real ni en macOS o Windows.

## English

### What's new

- **AI assistant.** Its button is in the top bar. Ask for a circuit and it draws it, simulates it, measures the result, checks the rules and corrects it. Each step can be undone, and it cannot open, save or export files. It needs an AI provider and a key of your own, chosen in Preferences, AI assistant.
- **Boards from start to finish.** The assistant makes the board of the open circuit: it picks the footprints, places the parts, fills the ground pour, lays the missing tracks and vias and checks the design rules.
- **Controller programs.** It writes a program in Structured Text or ladder and tests it in simulation. It is not connected to any equipment.
- **Your own agents.** An agent that speaks MCP can use the same tools in the open window with `circuito-app --mcp`. It is off until you allow it in Preferences.
- **Names you can always read.** When you turn a part of a board, its printed name no longer ends up upside down.
- **Our own icons.** The ribbon and the panels use drawings made by Nodalia: solid, rounded pieces with the same gap between them, and each piece has the colour of what it stands for.
- **One language.** All the Engineering apps draw their icons from the same set, so the same command looks the same in every one.
- **Sharp in light and dark.** Edges are fitted to the pixels of the screen, and a disabled command is drawn in a single tone.
- **A new app icon.** Gustav Kirchhoff is still the face of Circuito, now drawn by Nodalia, between copper tracks. The Engineering apps share the graphite ground and one luminous shape in their colour, so they are recognised together at a glance.

### Notes

- Automatic routing is meant for small boards and, for now, only works through the assistant. The pinouts it proposes are the usual ones: compare them with the datasheet of each part.
- Unsaved circuits show their title on their tab.
- The tools were tried in the real window on Linux, but not with a real AI provider, nor on macOS or Windows.
