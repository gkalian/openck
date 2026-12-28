# esp-json

Переводит плагин в JSON и обратно без потерь. Формат описан в `docs/decisions/0013-json-format.md`, код — в
крейте `openck-json`.

```
cargo run --release -p esp-json -- export [параметры] <Плагин.esp> <выход.json | папка>
cargo run --release -p esp-json -- import [параметры] <вход.json | папка> <Плагин.esp>
```

Если выход оканчивается на `.json`, получится один документ. Иначе — папка для git: `plugin.json` с деревом
групп и по файлу на запись (`WEAP/IronSword.json`).

| Параметр | Команда | Что делает |
|---|---|---|
| `--encoding ИМЯ` | export | кодировка строк (`windows-1251`, `windows-1252`, `utf-8`…); по умолчанию угадывается |
| `--language ЯЗЫК` | export | язык таблиц строк для текста lstring (по умолчанию — `sLanguage` из ini игры) |
| `--no-text` | export | не писать текст lstring рядом с ID |
| `--force` | import | перезаписать существующий плагин (копия старого — `.bak` рядом) |
| `--refresh-header` | import | пересчитать HEDR/INCC/ONAM, если записи добавлялись или удалялись |

Текст lstring берётся из таблиц строк рядом с плагином: папка `Data`, архивы из ini игры и BSA самого
плагина. ONAM при `--refresh-header` считается без загруженных мастеров. Точный ONAM для мастера строит
`openck_plugins::PluginSet::refresh_header`.

Пример работы с git:

```powershell
esp-json export "$data\MyMod.esp" D:\mods\MyMod-src     # первый раз и после правок в CK
cd D:\mods\MyMod-src; git diff                           # видно, какие поля поменялись
esp-json import D:\mods\MyMod-src "$data\MyMod.esp" --force
```

Повторный экспорт в ту же папку перезаписывает только изменившиеся файлы и удаляет файлы исчезнувших записей.
Остальное в папке (`.git`, README) не трогается. Новую запись верхнего уровня (WEAP, KYWD…) можно добавить
файлом в папку типа: при импорте она встанет в конец своей группы.

Пример записи:

```json
{
  "type": "SPEL",
  "formId": "Dragonborn.esm:0285C1",
  "formVersion": 44,
  "fields": [
    { "EDID": "DLC2DiseaseDroops" },
    { "FULL": { "$id": 369, "$text": "Droops" } },
    { "ETYP": "Skyrim.esm:013F44" },
    { "EFID": "Dragonborn.esm:0285C0" },
    { "EFIT": { "Magnitude": 15.0, "Area": 0, "Duration": 0 } }
  ]
}
```

Код выхода: 0 — успех, 2 — ошибка. Ошибка указывает запись, подзапись и поле, например
`SPEL Skyrim.esm:0B877C: fields[5]: SPIT: «Data»: «Charge Time»: ждём число, а не "fast"`.
