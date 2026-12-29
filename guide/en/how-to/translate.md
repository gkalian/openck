# Translate a mod

Translation is done by `openck.exe`: it exports the strings to a file and puts them back.

1. Export the strings:

    ```
    openck.exe tr-export MyMod.esp -o MyMod.json
    ```

2. Translate them in `MyMod.json`.
3. Put the translation into a new file:

    ```
    openck.exe tr-import MyMod.esp MyMod.json -o C:\Translated\MyMod.esp
    ```

A string whose original text has changed since then is not translated and is listed in the report.

**A localized plugin** keeps its texts in separate tables. For such a plugin give a folder in `-o`: the string tables are written there.

**XML for xTranslator.** With the `.xml` extension the strings are exported in the format of xTranslator. This has not been tested with the
program itself yet, so JSON is safer.
