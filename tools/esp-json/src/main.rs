//! `esp-json export|import`: plugin ↔ JSON losslessly. Details are in the crate's README.md.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use openck_data::{DataFs, PluginStrings, Settings};
use openck_esp::{Plugin, RecordFlags, save_atomic};
use openck_json::{ExportOptions, INDEX, export, export_dir, import, import_dir};
use openck_lang::{pick, tr};

const USAGE: &str = "\
esp-json export [options] <Plugin.esp> <output.json | folder>
esp-json import [options] <input.json | folder> <Plugin.esp>

An output with the extension .json is one file, anything else is a folder for git (plugin.json + TYPE/Name.json).

export:
  --encoding NAME  encoding of strings (windows-1251, windows-1252, utf-8…); guessed by default
  --language LANG  language of the string tables for lstring texts (by default from the game ini)
  --no-text        do not write the lstring text next to the ID

import:
  --force           overwrite an existing plugin (the old one becomes .bak next to it)
  --refresh-header  recount HEDR/INCC/ONAM (if records were added or deleted)

--lang en|ru       language of messages (by default that of Windows)
";

const USAGE_RU: &str = "\
esp-json export [параметры] <Плагин.esp> <выход.json | папка>
esp-json import [параметры] <вход.json | папка> <Плагин.esp>

Выход с расширением .json — один файл, иначе — папка для git (plugin.json + ТИП/Имя.json).

export:
  --encoding ИМЯ   кодировка строк (windows-1251, windows-1252, utf-8…); по умолчанию угадывается
  --language ЯЗЫК  язык таблиц строк для текста lstring (по умолчанию — из ini игры)
  --no-text        не писать текст lstring рядом с ID

import:
  --force           перезаписать существующий плагин (старый уходит в .bak рядом)
  --refresh-header  пересчитать HEDR/INCC/ONAM (если записи добавлялись или удалялись)

--lang en|ru       язык сообщений (по умолчанию — язык Windows)
";

fn usage() -> &'static str {
    pick(USAGE, USAGE_RU)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", tr!("error: {e}\n\n{}", "ошибка: {e}\n\n{}", usage()));
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = openck_lang::from_args(std::env::args().skip(1))?.into_iter();
    let cmd = args.next().ok_or(pick("no command", "нет команды"))?;
    let mut files = Vec::new();
    let (mut encoding, mut language, mut no_text, mut force, mut refresh) =
        (None, None, false, false, false);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or(tr!("{name}: no value", "{name}: нет значения"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{}", usage());
                return Ok(());
            }
            "--encoding" => {
                let e = value("--encoding")?;
                encoding = Some(
                    encoding_rs::Encoding::for_label(e.as_bytes())
                        .ok_or(tr!("unknown encoding '{e}'", "неизвестная кодировка «{e}»"))?,
                );
            }
            "--language" => language = Some(value("--language")?),
            "--no-text" => no_text = true,
            "--force" => force = true,
            "--refresh-header" => refresh = true,
            s if s.starts_with('-') => return Err(tr!("unknown option {s}", "неизвестный параметр {s}")),
            _ => files.push(PathBuf::from(a)),
        }
    }
    let [from, to] = files.as_slice() else {
        return Err(pick("two paths are needed: from and to", "нужно два пути: откуда и куда").into());
    };
    match cmd.as_str() {
        "export" => run_export(from, to, encoding, language, no_text),
        "import" => run_import(from, to, force, refresh),
        "-h" | "--help" => {
            print!("{}", usage());
            Ok(())
        }
        c => Err(tr!("unknown command '{c}'", "неизвестная команда «{c}»")),
    }
}

fn is_json_file(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
}

fn run_export(
    from: &Path,
    to: &Path,
    encoding: Option<&'static encoding_rs::Encoding>,
    language: Option<String>,
    no_text: bool,
) -> Result<(), String> {
    let plugin = Plugin::open(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let name = from
        .file_name()
        .ok_or(pick("the plugin has no file name", "у плагина нет имени файла"))?
        .to_string_lossy()
        .into_owned();
    let strings = if plugin.flags().has(RecordFlags::LOCALIZED) && !no_text {
        load_strings(from, &name, language)
    } else {
        None
    };
    let lookup = |rec: [u8; 4], sub: [u8; 4], id: u32| {
        let s = strings.as_ref()?.lookup(rec, sub, id)?;
        Some(String::from_utf8_lossy(s).into_owned())
    };
    let mut opts = ExportOptions::new(&name);
    opts.encoding = encoding;
    if strings.is_some() {
        opts.lstrings = Some(&lookup);
    }
    let rep = if is_json_file(to) {
        let mut f = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
        export(&plugin, &opts, &mut f).map_err(|e| e.to_string())?
    } else {
        let d = export_dir(&plugin, &opts, to).map_err(|e| e.to_string())?;
        eprintln!(
            "{}", tr!("files: {} written, {} unchanged, {} deleted", "файлов: записано {}, без изменений {}, удалено {}",
            d.written, d.unchanged, d.removed
        ));
        d.report
    };
    let s = rep.stats;
    eprintln!(
        "{}", tr!("{}: {} records, encoding {}; as bytes: {} records, {} subrecords",
            "{}: записей {}, кодировка {}; байтами: записей {}, подзаписей {}",
        to.display(),
        s.records,
        rep.encoding.name(),
        s.raw_bodies,
        s.raw_fields
    ));
    Ok(())
}

/// String tables from the Data next to the plugin (archives from the game ini). If not found, the text is not written.
fn load_strings(plugin: &Path, name: &str, language: Option<String>) -> Option<PluginStrings> {
    let data = plugin.parent()?;
    let settings = Settings::from_game(data.parent()?);
    let lang = language.unwrap_or(settings.language);
    // Strings of CC and mods are in the plugin's own archive.
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let mut archives = settings.archives;
    archives.extend([format!("{stem}.bsa"), format!("{stem} - Textures.bsa")]);
    let fs = DataFs::open(data, &archives).ok()?;
    match PluginStrings::load(&fs, name, &lang) {
        Ok(s) if s.missing.len() < 3 => Some(s),
        _ => {
            eprintln!("{}", tr!("string tables {name} ({lang}) are not found: only the lstring IDs are written",
                "таблицы строк {name} ({lang}) не нашлись — пишу только ID lstring"));
            None
        }
    }
}

fn run_import(from: &Path, to: &Path, force: bool, refresh: bool) -> Result<(), String> {
    if to.exists() && !force {
        return Err(tr!(
            "{} already exists: add --force to overwrite it", "{} уже есть — добавьте --force, чтобы перезаписать",
            to.display()
        ));
    }
    let mut plugin = if from.is_dir() || !is_json_file(from) {
        if !from.join(INDEX).is_file() {
            return Err(tr!("{}: no {INDEX}", "{}: нет {INDEX}", from.display()));
        }
        let d = import_dir(from).map_err(|e| e.to_string())?;
        for a in &d.added {
            eprintln!("{}", tr!("added a record that is not in {INDEX}: {a}", "добавлена запись не из {INDEX}: {a}"));
        }
        if !d.added.is_empty() && !refresh {
            eprintln!("{}", tr!("records were added; the header can be recounted: --refresh-header",
                "записи добавлялись — заголовок можно пересчитать: --refresh-header"));
        }
        d.plugin
    } else {
        let f = std::fs::File::open(from).map_err(|e| format!("{}: {e}", from.display()))?;
        import(f).map_err(|e| format!("{}: {e}", from.display()))?
    };
    if refresh {
        let ch = plugin.refresh_header(|_| true);
        if ch.any() {
            eprintln!("{}", tr!("the header is recounted: {ch:?}", "заголовок пересчитан: {ch:?}"));
        }
    }
    let backups = to.parent().map(|d| openck_esp::Backups {
        dir: d.to_path_buf(),
        keep: 1,
    });
    save_atomic(to, &plugin.to_bytes(), backups.as_ref()).map_err(|e| e.to_string())?;
    eprintln!("{}", tr!("{}: {} records", "{}: записей {}", to.display(), plugin.records().len()));
    Ok(())
}
