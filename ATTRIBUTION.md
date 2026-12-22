# Attribution

Every asset in this repository, with its author, source and licence. Code is `MIT OR Apache-2.0`
(`LICENSE-MIT`, `LICENSE-APACHE`); third-party Rust crates keep their own licences.

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `assets/icons/circuito-portrait-1024.png`, `assets/icons/circuito*.svg`, `assets/icons/circuito-1024.png` | App icon artwork: Gustav Kirchhoff (1824–1887), whose circuit laws underlie every simulator here, cut out in black and white on Circuito's rose copper | Nodalia, from a 19th-century portrait photograph (author unknown) | [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Gustav_Robert_Kirchhoff.jpg), from the Smithsonian Libraries; made with nodalia-design `tools/app-portrait` | Portrait: public domain. Artwork: `MIT OR Apache-2.0` |
| `assets/icons/hicolor/*/apps/dev.danielmiguelt.Circuito.*` | App icon at each size, on the Colloid application grid | Nodalia | made from the artwork above with nodalia-design `tools/app-portrait/icon-set.py` | `MIT OR Apache-2.0` |
| `assets/app-icon/circuito.ico`, `assets/app-icon/circuito.icns` | The same icon as a Windows icon and a macOS icon, rendered by `packaging/icons.sh` | Nodalia | made from `assets/icons/circuito-1024.png` | `MIT OR Apache-2.0` |
| `packaging/macos/dmg/background.svg`, `packaging/macos/dmg/background.tiff` | The Finder window of the macOS DMG: an RC low-pass schematic and its step response on Circuito's accent, laid out like the other Nodalia DMGs. The lettering is outlined from Sora | Nodalia | original work, drawn by `packaging/macos/dmg/draw_background.py`; Sora from [nodalia-design](https://github.com/getnodalia/nodalia-design) | `MIT OR Apache-2.0`; Sora `OFL-1.1` |
| `packaging/macos/dmg/dmg-layout.DS_Store` | Finder's view settings for that window, written by `packaging/macos/dmg/generate.py` | Nodalia | original work | `MIT OR Apache-2.0` |
| `docs/images/circuito-editor-dark.png` | README screenshot: the schematic editor with a common-emitter amplifier, its circuit code and the operating point, dark theme | Nodalia contributors | Screenshot of the running app on an original sample document, taken for this README | `MIT OR Apache-2.0`; no third-party content |
| `docs/images/circuito-board-dark.png` | README screenshot: the board view with one net lit up on the sample board, dark theme | Nodalia contributors | Screenshot of the running app on an original sample board, taken for this README | `MIT OR Apache-2.0`; no third-party content |
| `docs/images/circuito-editor-light-es.png` | README screenshot: the same circuit in the light theme, in Spanish | Nodalia contributors | Screenshot of the running app on an original sample document, taken for this README | `MIT OR Apache-2.0`; no third-party content |
| `docs/images/circuito-context-menu-es.png` | README screenshot: the schematic context menu, light theme, in Spanish | Nodalia contributors | Screenshot of the running app on an original sample document, taken for this README | `MIT OR Apache-2.0`; no third-party content |
| `assets/splash/circuito.jpg` | Loading banner background: changing a tube in ENIAC, caption cropped, recompressed. SHA-256 `f18ba07212c0e99e60ebd702a420a0d79389a571ce64befa52ac8688b2e3245d` | U.S. Army photograph, from the archives of M. Weik | [Wikimedia Commons: ENIAC-changing a tube.jpg](https://commons.wikimedia.org/wiki/File:ENIAC-changing_a_tube.jpg) | Public domain |

No other asset files are committed. Interface icons, colours and the window controls are drawn by
`nodalia-theme`, from [nodalia-design](https://github.com/getnodalia/nodalia-design) (MIT).
Interface text uses egui's default fonts (Ubuntu Light, Hack, Noto Emoji and emoji-icon-font,
under their own open licences, inside the `epaint` crate).
