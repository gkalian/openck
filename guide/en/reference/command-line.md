# Command line

```
openck.exe <command> [options] <plugin>…
```

A plugin is the name of a file in `Data` or a path. `openck.exe --help` prints the full help.

Without `-o` the commands write nothing. The original plugin is never overwritten.

## Checks

| Command | What it does |
|---|---|
| `release <plugin> [-o report.md]` | all the checks before a release |
| `info <plugin>` | header, masters, number of records by type |
| `check <plugin>` | the checks before saving; `--verbose` for details |
| `quests <plugin>` | links between quests, dialogue, scenes and packages |
| `voice <plugin>` | missing and unneeded voice files |
| `assets <plugin>` | missing files; `--unused` for unneeded ones, `--dups` for duplicates |
| `uses <plugin> <form>` | what refers to a form |
| `find <plugin> <text>` | text search; `--all` for the whole set |
| `psc <script or folder>… [-o folder]` | check scripts; with `-o` compile them |
| `diff <A> <B>` | how two plugins differ |

## Edits

| Command | What it does |
|---|---|
| `clean <plugin> -o file` | remove ITM, fix UDR |
| `esl <plugin> -o file` | make it light, renumber the forms |
| `upgrade <plugin> -o file` | raise the version of all records to 44 |
| `masters <plugin> -o file` | remove unused masters |
| `replace <plugin> … [-o file]` | replace texts, forms and values of fields in bulk |
| `navgen <plugin> [cell…] [-o file]` | build navmeshes; without cells, show where there are none |
| `region <plugin> <region> [-o file]` | place the objects of a region |
| `merge <plugin>… -o file` | merge plugins with their voice files, FaceGen and strings |
| `seq <plugin> -o folder` | write the SEQ file |
| `pack <mod folder> <plugin> -o folder` | make BSA archives |
| `tr-export <plugin> -o file` | export strings for translation |
| `tr-import <plugin> <file> -o file` | put a translation in |
| `dialogue <plugin> -o file` | export dialogue as the Creation Kit does |

## Common options

| Option | Meaning |
|---|---|
| `--game FOLDER` | the game folder |
| `--plugins FILE` | take the load order from `plugins.txt` |
| `--mo2 FOLDER` | the folder of Mod Organizer 2: files are taken as the profile sees them |
| `--profile NAME` | the MO2 profile, `Default` if not given |
| `--full` | the whole load order, not only the masters of the plugin |
| `--language LANGUAGE` | the language of the string tables |
| `--encoding NAME` | the encoding of the strings in the plugin, if it is not UTF-8 |
| `--lang en` or `ru` | the language of the messages; the language of Windows if not given |
| `--force` | overwrite an existing `-o` file; the old one goes to `openck_backup` beside it |
| `--limit N` | rows in lists, 50 if not given; `0` for all |

The exit code of the checks: `0` all is well, `1` there are findings, `2` an error.

## Options of the editor

| Option | What it does |
|---|---|
| `--game FOLDER` | the game folder |
| `--plugins A.esm,B.esp` | the plugins to open |
| `--active NAME` | which of them is active |
| `--new NAME` | a new active plugin |
| `--form HEX` | open a form by its Form ID |
| `--cell HEX` | show a cell in Cell View |
| `--render HEX` | show a cell in the Render Window |
| `--lang en` or `ru` | the language of the windows |
| `--strings LANGUAGE` | the language of the game strings |

For example, to open your plugin right at the tavern:

```
openck-editor.exe --plugins Skyrim.esm,MyFirstMod.esp --active MyFirstMod.esp --render 0001605E
```
