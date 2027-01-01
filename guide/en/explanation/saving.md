# What happens on saving

## Only the active plugin changes

When you edit a form of `Skyrim.esm`, OpenCK copies it to the active plugin and changes the copy. The game takes the version from the plugin that
is loaded last. The files of the game and other people's mods stay as they were.

## What you did not touch is written byte for byte

The Creation Kit repacks the whole plugin on every save and writes some of the data in another order, even if you never opened it. OpenCK writes
untouched records with exactly the same bytes. So a comparison of two versions of a plugin shows only your edits.

## The order of steps

1. If navmeshes have changed, cut-off pieces go into navmeshes of their own and the common index is rebuilt.
2. The plugin is checked. With errors it is not written until you agree.
3. The previous file is copied to `OpenCK_backup`.
4. The new one is written to a temporary file and only then takes the place of the old one.

If the program crashes or the disk is full, the previous plugin stays whole. Where the backups are: [files and settings](../reference/files.md).
