**English** | [Русский](README.ru.md)

# OpenCK

An open-source plugin editor for Skyrim Special Edition / Anniversary Edition, meant as a replacement for the
Creation Kit. Written in Rust, runs on Windows x64. 

**Status: early version (0.1).** The code is tested against the game's own files, keep backups of your mods.

## What works

- **Plugins:** opening a load order, editing with undo, saving with checks and backups. Records you did not touch are written
  byte for byte.
- **Forms:** Object Window, edit windows for 112 form types laid out as in the Creation Kit, Use Info, text search, batch actions.
- **World:** Cell View and Render Window (place, move, rotate and scale references), landscape, Heightmap Editor, water flow, regions.
- **Navmesh:** editing and generation, with Recast or from collision.
- **Quests and dialogue:** quests, aliases, scenes, packages, conditions, dialogue branches and views, Story Manager.
- **Previews:** models, actors, animations, particles, weather, existing distant LOD.
- **Tools:** BSA packing, cleaning (ITM and UDR), ESL conversion, JSON export, reports.
- **Command line:** `openck.exe` checks, cleans and merges plugins, compiles Papyrus, exports and imports translations, builds navmeshes and
  more, without the editor.

## What needs other programs

These are not included. The Bethesda tools come with the Creation Kit, so for these tasks it still has to be installed.

| Task | Program |
|---|---|
| Lip sync (`.lip`) | LipGenerator (Bethesda) |
| Compiling scripts from the editor window | PapyrusCompiler (Bethesda); `openck.exe psc` does without it |
| Playing xWMA sounds and voice files | xWMAEncode (Bethesda) |
| Generating LOD | AnvilLOD, or xLODGen, TexGen and DynDOLOD |

## What does not work yet

- Recording voice, and packing `.fuz` files from the editor window.
- Havok simulation in the Render Window.
- Creating local maps.
- Joining and breaking occlusion planes.
- A built-in script editor: sources open in the program you have set for `.psc`.
- An English command line: the help and messages of `openck.exe`, and some messages of the editor, are only in Russian. The editor's
  interface is in English and Russian.

## Building

You need Rust (stable) and MSVC Build Tools (a C compiler for zlib and lz4).

```
cargo build --release --workspace
target\release\openck-editor.exe
target\release\openck.exe --help
```

The editor finds the game through the registry or `OPENCK_SKYRIM_DIR` and keeps its settings in `OpenCK.ini` next to
the exe.

## Tests

```
cargo test --workspace
```

Tests that need real game files are skipped unless you point to the game folder:
`set OPENCK_SKYRIM_DIR=<Skyrim Special Edition folder>`.

## Documentation

The [user guide](https://gkalian.github.io/openck/) describes the latest release; its source is in `guide/`.

The design documentation (file formats, design decisions, roadmap) will be published later; until then, comments that refer to
`docs/` lead nowhere. Libraries are in `crates/`, command-line tools in `tools/`; each crate starts with a module comment describing it.

Comments in code and GitHub workflows must be in English.

## Credits

OpenCK builds on the work of many people: xEdit, CKPE, NifTools, UESP and others. The full list,
with what was used and under which license, is in [CREDITS.md](CREDITS.md).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The `openck-defs` crate
and `crates/openck-model/src/callbacks.rs` are derived from the [xEdit](https://github.com/TES5Edit/TES5Edit) record
definitions and are distributed under [MPL-2.0](https://mozilla.org/MPL/2.0/).

The icons in `crates/openck-editor/assets/ck` are from the Creation Kit, belong to Bethesda Softworks / ZeniMax Media and
are used under fair use; the licenses above do not cover them (see [CREDITS.md](CREDITS.md#creation-kit-icons)).

Skyrim and Creation Kit are trademarks of Bethesda Softworks / ZeniMax Media. This project is not affiliated with or
endorsed by them.
