# Credits

OpenCK would not exist without the work of the modding community. This file lists the projects we build on, what we
took from each, and under which license. "Knowledge only" means we read the source or documentation to learn facts
(formats, flags, limits, known bugs) and wrote our own code; nothing was copied.

## Code derived from other projects

- **xEdit** (TES5Edit / SSEEdit) by ElminsterAU and the xEdit team — <https://github.com/TES5Edit/TES5Edit>.
  The record model in `openck-defs` is generated from the Pascal record definitions (`Core/wbDefinitionsTES5.pas`,
  `Core/wbDefinitionsCommon.pas`) by `tools/xedit-import`; `crates/openck-model/src/callbacks.rs` follows xEdit's
  field deciders. These files stay under **MPL-2.0**. xEdit was also the reference for record flags, group order,
  string table rules and ITM/UDR cleaning.

- **MFR Construction Set** (MFRCS) by aL — MIT License, © 2026 aL. OpenCK is a fork of it for Skyrim. The window
  (`openck-editor`) follows its approaches: string translation, crash log, settings next to the exe, theme, release
  layout. `vendor/egui` and `vendor/egui-winit` are its copies of [egui](https://github.com/emilk/egui) 0.31
  (MIT OR Apache-2.0, by Emil Ernerfeldt and contributors) with the author's patches; `vendor/epaint` is our copy.

## Knowledge sources

- **Creation Kit Platform Extended (CKPE)** by perchik71 and contributors —
  <https://github.com/Perchik71/Creation-Kit-Platform-Extended> (LGPL-3.0, knowledge only): Creation Kit bugs, limits and
  how the editor writes data.
- **NifTools** `nif.xml` — <https://github.com/niftools/nifxml> (knowledge only): NIF block layout and version
  conditions.
- **libloadorder** by Ortham, the core of LOOT — <https://github.com/Ortham/libloadorder> (GPL-3.0, knowledge only and
  behaviour comparison): load order and early-loading Creation Club plugins.
- **UESP** — <https://en.uesp.net/wiki/Skyrim_Mod:Mod_File_Format> (CC BY-SA 2.5): plugin, archive, string table and
  compiled script formats; record fields.
- **Creation Kit wiki** — <https://ck.uesp.net>: condition evaluation rules.
- **Champollion** (Papyrus decompiler): PEX layout reference.
- **xTranslator** by McGuffin: the XML translation format, so OpenCK can exchange translations with it.
- **Howard Hinnant**'s date algorithms (`days_from_civil`): timestamps in backup file names.
- **Spriggit** by Noggog: the idea of storing a plugin as a folder of per-record files for git.

## Third-party libraries

Direct Rust dependencies, built into OpenCK:

| Crate | Used for | License |
|---|---|---|
| [rerecast](https://github.com/janhohenheim/rerecast) — Rust port of [Recast](https://github.com/recastnavigation/recastnavigation) by Mikko Mononen | navmesh generation | MIT OR Apache-2.0 |
| [glam](https://github.com/bitshifter/glam-rs) | math types for navmesh generation | MIT OR Apache-2.0 |
| [flate2](https://github.com/rust-lang/flate2-rs) with [zlib](https://zlib.net) | zlib compression, byte-identical with the Creation Kit | MIT OR Apache-2.0; zlib — Zlib |
| [lz4-sys](https://github.com/10xGenomics/lz4-rs) with [LZ4](https://github.com/lz4/lz4) | LZ4 HC compression for BSA archives | MIT; LZ4 — BSD-2-Clause |
| [lz4_flex](https://github.com/pseitz/lz4_flex) | reading LZ4 frames in BSA archives | MIT |
| [bcdec_rs](https://github.com/ScanMountGoat/image_dds) — port of [bcdec](https://github.com/iOrange/bcdec) by iOrange | BC1–BC7 texture decoding for previews | MIT |
| [bytes](https://github.com/tokio-rs/bytes) | zero-copy record data | MIT |
| [encoding_rs](https://github.com/hsivonen/encoding_rs) | plugin string encodings | (MIT OR Apache-2.0) AND BSD-3-Clause |
| [chardetng](https://github.com/hsivonen/chardetng) | guessing the encoding of non-localized plugins | MIT OR Apache-2.0 |
| [serde](https://github.com/serde-rs/serde), [serde_json](https://github.com/serde-rs/json) | JSON export and import | MIT OR Apache-2.0 |
| [thiserror](https://github.com/dtolnay/thiserror) | error types | MIT OR Apache-2.0 |
| [eframe, egui, egui_extras](https://github.com/emilk/egui) | the editor window | MIT OR Apache-2.0 |
| [skrifa](https://github.com/googlefonts/fontations) | fitting the letters of the interface to the pixels | MIT OR Apache-2.0 |
| [rfd](https://github.com/PolyMeilie/rfd) | file and folder dialogs, messages | MIT |
| [image](https://github.com/image-rs/image) | saving window screenshots | MIT OR Apache-2.0 |

Their own dependencies are under MIT, Apache-2.0, Zlib, BSD-3-Clause, Unicode-3.0 or Unlicense (`cargo metadata`).

## External tools

OpenCK can run these programs as separate processes. They are not part of OpenCK and are not distributed with it.

- **AnvilLOD** by CageTV — <https://github.com/CageTV/AnvilLOD> (GPL-3.0): LOD generation.
- **xLODGen**, **TexGen** and **DynDOLOD** by sheson — <https://dyndolod.info>: LOD generation.
- **NifSkope** by NifTools — <https://github.com/niftools/nifskope>: opening models.
- **Bethesda tools** shipped with the Creation Kit (Papyrus Compiler, LipGenerator, LIPFuzer, xWMAEncode, Archive):
  script compilation, lip sync, voice files and archives. Their behaviour was studied by running them.

## Creation Kit icons

The pictures in `crates/openck-editor/assets/ck` (toolbar buttons and form type icons, 16×16) are taken from
`CreationKit.exe` 1.7.99. They belong to **Bethesda Softworks LLC / ZeniMax Media Inc.**; all rights stay with them, and
the MIT and Apache-2.0 licenses of OpenCK **do not cover these files**.

We rely on fair use: OpenCK is a free, non-commercial tool for making Skyrim mods, and the icons are there only so that
people who know the Creation Kit recognise the same commands. No permission was given by Bethesda, and OpenCK is not
affiliated with or endorsed by Bethesda or ZeniMax. If the rights holder objects, the pictures will be removed.

## Game data

Skyrim and the Creation Kit belong to Bethesda Softworks / ZeniMax Media. Tests read game files from the user's own
installation; apart from the icons above, nothing from the game or the Creation Kit is included in this repository.
