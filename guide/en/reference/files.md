# Files and settings

## Next to `openck-editor.exe`

| File | What is in it |
|---|---|
| `OpenCK.ini` | all the settings: the game folder, language, layout of windows, keys, the last set of plugins |
| `OpenCK_crash.log` | the details of a crash |
| `OpenCK_last_step.log` | the last action before a crash |

To go back to the initial settings, close the editor and delete `OpenCK.ini`.

When you report a crash, attach both logs.

## In the game folder

| Path | What is there |
|---|---|
| `Data\<plugin>` | the active plugin itself |
| `OpenCK_backup\` | the previous versions of the plugin, the last 20 |
| `OpenCK_backup\Scripts`, `OpenCK_backup\Voice` | the same for script sources and voice files |
| `OPAL\*.opl` | object palettes: the Creation Kit opens them only from here |

A backup is called `<plugin>.<date-time>Z.bak`, the time is UTC. To restore it, copy the file to `Data` and remove everything after `.esp` from
its name.

## Where OpenCK looks for the game

1. The `--game` option.
2. `OpenCK.ini`.
3. The environment variable `OPENCK_SKYRIM_DIR`.
4. The Windows registry.
