# xedit-import

Генерирует схему записей `crates/openck-defs/src/generated/records.rs`, таблицу функций условий
`crates/openck-defs/src/generated/conditions.rs` и отчёт покрытия
`crates/openck-defs/COVERAGE.md` из определений xEdit ([ADR-0012](../../docs/decisions/0012-record-model-xedit.md)).

## Запуск

```
git clone https://github.com/TES5Edit/TES5Edit
git -C TES5Edit checkout ecda986cf3ecae0f5e8368dff8e4e4a7d2760906
cargo run --release -p xedit-import -- TES5Edit/Core
```

Потом обновить учёт на реальных данных (нужен `OPENCK_SKYRIM_DIR`):

```
cargo run --release -p openck-model --example coverage
```

Подзаписи, которые CK читает, а xEdit не знает (`XRTM` и `XTIM` у REFR), добавляет таблица `UNKNOWN_TO_XEDIT` в `src/emit.rs`.

Коммит xEdit задаёт константа `XEDIT_COMMIT` в `src/main.rs`. Чтобы обновить xEdit:
1. сменить коммит и перегенерировать;
2. просмотреть diff `records.rs` и обоих `COVERAGE.md`;
3. прогнать `cargo test --workspace` с `OPENCK_SKYRIM_DIR`.

Повторный запуск на тех же файлах даёт те же файлы байт в байт. Генерация занимает меньше секунды.

## Учёт: что разобрано, а что нет

| Файл | Кто пишет | Что в нём |
|---|---|---|
| `crates/openck-defs/COVERAGE.md` | этот импортёр | какие типы записей в схеме; что блокирует остальные (вид конструкции → типы); коллбэки разбора и какие из них переведены (по имени в `crates/openck-model/src/callbacks.rs`); `AfterLoad`; коллбэки показа |
| `crates/openck-model/COVERAGE.md` | `--example coverage` | на реальных файлах: по каждому типу — сколько подзаписей разобрано в значения, сколько осталось байтами и почему, сколько вне схемы |

Импортёр пробует все типы, зарегистрированные в `Define`. Тип попадает в схему, только если у него нет ни
одной проблемы. У отклонённых типов собираются все проблемы, а не только первая.

## Входные файлы

Читаются четыре файла из `Core`; в репозиторий они не кладутся.

| Файл | Зачем |
|---|---|
| `wbDefinitionsTES5.pas` | `TwbGameDefTES5.Define`: регистрации записей и переменные `wbX := ...`, помощники игры |
| `wbDefinitionsCommon.pas` | общие помощники (`wbByteRGBA`, `wbKeywords`, `wbModelInfo`…), фабрики deciders |
| `wbDefinitionsSignatures.pas` | константы сигнатур (`EDID : TwbSignature = 'EDID'`) |
| `wbInterface.pas` | заголовки конструкторов с параметрами по умолчанию, перечислимые типы, `property ... read` |

## Как работает

1. **Разбор** (`lex.rs`, `parse.rs`) — подмножество Delphi:
   - выражения, цепочки методов, `[...]`;
   - операторы `if`, `case`, `for`, `try`, `var` в блоке;
   - обобщения `wb<string>.Iff(...)`, экранированные имена `&TYPE`.

   Анонимная функция разбирается в замыкание, если тело поддержано (так работает
   `CreateFileEntry` в `wbModelInfo`). Иначе она остаётся непрозрачным коллбэком.
2. **Сбор объявлений** (`units.rs`) — заголовки функций (умолчания берутся и из объявления, и из
   реализации), константы, перечислимые типы, свойства, тело `Define`.
3. **Вычисление** (`eval.rs`) — лениво:
   - присваивания в `Define` запоминаются с местом, значение считается по требованию;
   - помощники из файлов определений подставляются с аргументами;
   - функция `wbInterface` подставляется, только если её тело — одно `Result := <вызов>` без `.Create`.
     Иначе это лист `Def`: имя конструктора и аргументы по именам параметров;
   - перегрузка выбирается по типам аргументов;
   - ошибка вычисления — это значение. Настоящей ошибкой оно становится там, где значение нужно.
4. **Перевод в схему** (`emit.rs`):
   - листья превращаются в Rust-таблицы;
   - неизвестный конструктор, метод или флаг — проблема с местом в файле xEdit;
   - пропускаются без проблемы только методы и флаги показа и правки из списков `DISPLAY_METHODS`,
     `DISPLAY_FLAGS` и всё, что начинается с `SetSummary`;
   - одинаковые enum, флаги и длинные списки членов и полей выносятся в общие `static`. Без этого
     файл занимал 2,5 МБ, и rustfmt обрабатывал его 3 минуты.

## Режим SSE и настройки xEdit

- `IsSSE(a, b)` и `IsTES5(a, b)` → `a`. Остальные `Is<Игра>(a, b)` → `b`.
- `GameMode` → `gmSSE`. `IsSkyrim` и `IsSkyrimSE` → истина, свойства других игр → ложь.
- `Capabilities` вычисляются из тела `TwbGameDef.ComputeCapabilities` (`src/caps.rs`) для gmSSE без
  настроек пользователя (`aInputs.*` — ложь). Список пишется в конец `crates/openck-defs/COVERAGE.md`.
  От них зависит, например, `NAM0`/`FNAM` в WTHR (`gcWeather*`) и bool-настройки GMST
  (`gcBoolGameSettings`).
- `DefineOptions` — `TwbGameDefineOptions.Defaults`:
  - `SimpleRecords`, `HideLargeSubrecords`, `DecodeTextureHashes` → истина;
  - `AllowEditHEDRVersion` → ложь;
  - `Collapse` → пусто, это влияет только на показ.

  `SimpleRecords = True`, как у xEdit по умолчанию: крупные непрозрачные данные (FaceGen и т. п.)
  описаны байтами. Подробный разбор можно включить позже.
- `FileExists(...)` → ложь. Внешние файлы рядом с xEdit (например, `...MapMarkers.txt`) не читаются,
  иначе результат зависел бы от машины.
- Фабрики `wbFormVersionDecider(...)` и `wbRecordSizeDecider(...)` попадают в схему как `Decider::FormVersion*`
  и `Decider::SubrecordSizeAtLeast`. Их `openck-model` вычисляет сам.
- Остальные deciders и счётчики — `Decider::Callback` и `ArrayCount::Callback` по имени. Их перевод —
  вручную, в `crates/openck-model/src/callbacks.rs`. Пока коллбэк не переведён, такие подзаписи хранятся
  байтами.
- `SetCountPath(path, True)` (число элементов из поля) → `ArrayCount::Path(path)`. Без `True` путь только
  запоминается (`count_path`): его надо обновлять при правке массива.
- Члены `nil` структуры выбрасываются до `SetOptionalFrom`, как в `TwbStructDef.Create`.
- `wbConditionFunctions` и `TConditionParameterType` из `wbDefinitionsTES5.pas` → `CONDITION_FUNCTIONS`
  и `CONDITION_PARAM_TYPES` (`src/conditions.rs`). По ним коллбэки выбирают тип параметров CTDA.
- Вызов метода игры, тело которого — одна регистрация записи (`ReferenceRecord(PGRE, ...)`),
  разворачивается в эту регистрацию с аргументами вызова. `Assert(...)` в помощниках проверяется:
  ложь — ошибка. `wbMakeVarRecs([...])` — массив как есть.
- `aSkipSigs` у `wbRStruct` → `RStructDef::skip`: такая подзапись группу не закрывает, её разбирает
  верхний уровень записи (`TwbSubRecordStruct.Create` в wbImplementation).
- Имена флагов заголовка через `wbFormaterUnion` (REFR — по типу базового объекта) — в схеме вариант 0;
  выбор по базе — дело показа. `dfArrayStaticSize` — только запрет растить массив при правке.
- `Define` не выполняет 120 операторов `AddGroupOrder`. Это не присваивания и не регистрации записей. Список печатается при `XEDIT_IMPORT_VERBOSE=1`, вместе со всеми
  проблемами отклонённых типов.
