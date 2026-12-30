# Work with Papyrus scripts

## Edit a source

1. Choose **Gameplay → Papyrus Script Manager** and double-click a script. **Script Properties** of a form also has **Edit Source**.
2. Edit the text. Errors are underlined as you type and listed below; click one to go to its place.
3. Press ++ctrl+s++ to save, or ++f7++ to save and compile.

- ++f12++, or ++ctrl++ and a click on a name, opens its definition, in another script too. ++alt+left++ goes back.
- Names are offered as you type: ++up++ and ++down++ choose, ++tab++ or ++enter++ takes, ++esc++ closes the list. ++ctrl+space++ opens it at any place.
  After `Event` the list has the events of the parent scripts, with their parameters.
- ++shift+f12++ lists all uses of a name in all scripts; click one to open it. The first search takes a few seconds.
- ++ctrl+f++ searches, ++f3++ and ++shift+f3++ go to the next and the previous match.
- ++ctrl+h++ goes to **Replace with**. **Replace** changes the match that is selected, **Replace All** every match in this script. With
  **Whole word** a name inside a longer one is left alone. ++ctrl+z++ takes the replacement back.
- Tabs with `*` are not saved.

The old text goes to `OpenCK_backup\Scripts` in the game folder. If another program has changed the file, OpenCK asks before it overwrites it.

To check a script, OpenCK needs the sources of the game's own scripts. They come with the Creation Kit: unpack `Data\Scripts.zip`. Without them
the names from those scripts are shown as errors.

To use a different editor, right-click a script in the manager and choose **Open the source**.

## Compile

- **Gameplay → Papyrus Script Manager** lists all scripts: whether they are compiled, have a source, and where they are used.
- **Gameplay → Compile Papyrus Scripts**: tick the ones you need and compile.

The editor runs Bethesda's PapyrusCompiler, which comes with the Creation Kit. If it is not installed, OpenCK compiles with its own compiler
and says so in the compilation window. The sources of the scripts yours uses are needed either way. Sources are looked for in `Data\Scripts\Source`, then in
`Data\Source\Scripts`; the compiled `.pex` files go to `Data\Scripts`.

## From the command line

`openck.exe` compiles with OpenCK's own compiler:

```
openck.exe psc MyScript.psc
openck.exe psc MyScript.psc -o C:\MyMod\Scripts
```

The first command only checks the script, the second one also writes the `.pex`. You can give a whole folder.
