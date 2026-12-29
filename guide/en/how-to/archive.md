# Pack a mod into an archive

1. Make the plugin active and save it.
2. Choose **File → Create Archive**. OpenCK collects the files the plugin needs: models, textures, sounds, scripts, voice.
3. Look through the list; add or remove files if you need to.
4. Press **Pack files**.

You get up to two archives: `MyMod - Textures.bsa` with the textures and `MyMod.bsa` with everything else.

- Only the files that lie loose in `Data` get into the list, not those in other archives.
- A file that replaces one from someone else's archive is shown apart and is not added by itself: most often it belongs to another mod.
- OpenCK will not make an archive larger than 2 GB: the game crashes with one.

!!! note

    The loose files stay where they are, and the game takes them instead of the packed ones. To test the archive itself, move them out of `Data`
    for a while.

The same from the command line: `openck.exe pack <mod folder> MyMod.esp -o <folder>`.
