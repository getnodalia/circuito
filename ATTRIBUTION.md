# Attribution

Every asset in this repository, with its author, source and licence. Code is `MIT OR Apache-2.0`
(`LICENSE-MIT`, `LICENSE-APACHE`); third-party Rust crates keep their own licences.

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `assets/icons/circuito-portrait-1024.png`, `assets/icons/circuito*.svg`, `assets/icons/circuito-1024.png` | App icon artwork: Gustav Kirchhoff (1824–1887), whose circuit laws underlie every simulator here: the face in flat shapes; the beard ends in circuit traces. Drawn in code by Nodalia | Nodalia | made with nodalia-design `packages/app-icon` | `MIT OR Apache-2.0` |
| `assets/icons/hicolor/*/apps/dev.danielmiguelt.Circuito.*` | App icon at each size, on the Colloid application grid | Nodalia | made from the artwork above with nodalia-design `packages/app-icon` | `MIT OR Apache-2.0` |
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
Interface text uses Nodalia Arco Técnica, and values Nodalia Arco Mono, both by Nodalia contributors
([OFL-1.1](https://openfontlicense.org), inside `nodalia-theme`), with egui's default fonts behind
them (Ubuntu Light, Hack, Noto Emoji and emoji-icon-font, under their own open licences, inside the
`epaint` crate).

## Nodalia Arco licence

Interface typefaces by The Nodalia Project Authors. [Foundation](https://github.com/getnodalia/foundation/tree/0c41421d1a217f16a18f9a32880b49d112cf9420/fonts) supplies the static UI and monospace fonts under SIL OFL 1.1. Include the following licence with redistributed application assets.

Copyright 2026 The Nodalia Project Authors (https://github.com/getnodalia/foundation)

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL

-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION AND CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.


## Nodalia Emoji 1.0

Nodalia Emoji 1.0 by The Nodalia Project Authors uses the same SIL OFL 1.1 licence as Arco. The [Nodalia Design adapter](https://github.com/getnodalia/nodalia-design/tree/e115cb22e4e54606663efa1d3e023f11930dbf6b/packages/gtk/crate/fonts/nodalia-emoji) bundles the Foundation colour font. Keep the OFL and Unicode data notices with the distributed fonts.

UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2001-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0
