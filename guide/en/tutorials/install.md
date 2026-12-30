# Installation

## What you need

- Windows x64;
- Skyrim Special Edition or Anniversary Edition, installed.

The Creation Kit is not required. You will want it if you make lip sync, record voice or listen to voice files: OpenCK runs
[Bethesda's tools](../reference/limits.md#other-programs) for that. The sources of the game's scripts, needed to edit and compile scripts, come with it too.

## Download and run

1. Open the [releases page](https://github.com/gkalian/openck/releases) and download `openck-<version>-windows-x64.zip`.
2. Unpack it into a folder of its own, for example `C:\Tools\OpenCK`. The settings are kept next to the program, so the folder must be
   writable: `Program Files` will not do.
3. Run `openck-editor.exe`.

There are four programs in the archive:

| File | What it is |
|---|---|
| `openck-editor.exe` | the editor with windows |
| `openck.exe` | the [command line](../reference/command-line.md): checks, cleaning, merging, translation |
| `esp-diff.exe` | compares two plugins |
| `esp-json.exe` | turns a plugin into JSON and back |

## Language

On the first start the editor takes the language of Windows: Russian on a Russian Windows, English on any other. To change it, open
**Extensions → Language**. The choice is remembered.

**Extensions → Language of strings** is a different setting: it chooses the language of the names and texts of the game itself.

## The game folder

OpenCK finds the game by itself, from the Windows registry. If it does not, open **File → Data**, press **Browse…** and choose the folder with
`SkyrimSE.exe`.

Next: [your first plugin](first-plugin.md).
