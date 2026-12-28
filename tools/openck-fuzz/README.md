# openck-fuzz

Портит настоящие файлы игры и смотрит, что делают разборщики: паника, переполнение, выделение памяти намного больше входа,
зависание дольше 2 с, потеря байт при записи без правок. Новых зависимостей нет: свой генератор, порчи повторяемы.

```
set OPENCK_SKYRIM_DIR=ПАПКА ИГРЫ
cargo run --profile fuzz -p openck-fuzz -- 60            # 60 с на каждую цель
cargo run --profile fuzz -p openck-fuzz -- 300 nif dds   # только эти
```

Цели: `record` (запись), `field` (содержимое одной подзаписи), `plugin`, `nif`, `bsa`, `dds`, `pex`, `strings`, `small` (TRI, FUZ, звук, LOD,
LST, BTT, SEQ), `text` (PSC, XML, ini, JSON). Находки — в `%TEMP%\openck-fuzz`. Код выхода 1, если они есть. Профиль `fuzz` — release с
проверкой переполнений.
