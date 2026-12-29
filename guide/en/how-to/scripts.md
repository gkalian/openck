# Work with Papyrus scripts

There is no built-in script editor: a source opens in the program that Windows uses for `.psc` files.

## From the editor

- **Gameplay → Papyrus Script Manager** lists all scripts: whether they are compiled, have a source, and where they are used.
- **Gameplay → Compile Papyrus Scripts**: tick the ones you need and compile.

The editor runs Bethesda's PapyrusCompiler, which comes with the Creation Kit. Sources are looked for in `Data\Scripts\Source`, then in
`Data\Source\Scripts`; the compiled `.pex` files go to `Data\Scripts`.

## Without the Creation Kit

`openck.exe` has a compiler of its own:

```
openck.exe psc MyScript.psc
openck.exe psc MyScript.psc -o C:\MyMod\Scripts
```

The first command only checks the script, the second one also writes the `.pex`. You can give a whole folder.
