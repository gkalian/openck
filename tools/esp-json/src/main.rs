//! `esp-json export|import`: plugin ↔ JSON losslessly. Details are in the crate's README.md.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use openck_data::{DataFs, PluginStrings, Settings};
use openck_esp::{Plugin, RecordFlags, save_atomic};
use openck_json::{ExportOptions, INDEX, export, export_dir, import, import_dir};

const USAGE: &str = "\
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
";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ошибка: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().ok_or("нет команды")?;
    let mut files = Vec::new();
    let (mut encoding, mut language, mut no_text, mut force, mut refresh) =
        (None, None, false, false, false);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name}: нет значения"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "--encoding" => {
                let e = value("--encoding")?;
                encoding = Some(
                    encoding_rs::Encoding::for_label(e.as_bytes())
                        .ok_or(format!("неизвестная кодировка «{e}»"))?,
                );
            }
            "--language" => language = Some(value("--language")?),
            "--no-text" => no_text = true,
            "--force" => force = true,
            "--refresh-header" => refresh = true,
            s if s.starts_with('-') => return Err(format!("неизвестный параметр {s}")),
            _ => files.push(PathBuf::from(a)),
        }
    }
    let [from, to] = files.as_slice() else {
        return Err("нужно два пути: откуда и куда".into());
    };
    match cmd.as_str() {
        "export" => run_export(from, to, encoding, language, no_text),
        "import" => run_import(from, to, force, refresh),
        "-h" | "--help" => {
            print!("{USAGE}");
            Ok(())
        }
        c => Err(format!("неизвестная команда «{c}»")),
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
        .ok_or("у плагина нет имени файла")?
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
            "файлов: записано {}, без изменений {}, удалено {}",
            d.written, d.unchanged, d.removed
        );
        d.report
    };
    let s = rep.stats;
    eprintln!(
        "{}: записей {}, кодировка {}; байтами: записей {}, подзаписей {}",
        to.display(),
        s.records,
        rep.encoding.name(),
        s.raw_bodies,
        s.raw_fields
    );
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
            eprintln!("таблицы строк {name} ({lang}) не нашлись — пишу только ID lstring");
            None
        }
    }
}

fn run_import(from: &Path, to: &Path, force: bool, refresh: bool) -> Result<(), String> {
    if to.exists() && !force {
        return Err(format!(
            "{} уже есть — добавьте --force, чтобы перезаписать",
            to.display()
        ));
    }
    let mut plugin = if from.is_dir() || !is_json_file(from) {
        if !from.join(INDEX).is_file() {
            return Err(format!("{}: нет {INDEX}", from.display()));
        }
        let d = import_dir(from).map_err(|e| e.to_string())?;
        for a in &d.added {
            eprintln!("добавлена запись не из {INDEX}: {a}");
        }
        if !d.added.is_empty() && !refresh {
            eprintln!("записи добавлялись — заголовок можно пересчитать: --refresh-header");
        }
        d.plugin
    } else {
        let f = std::fs::File::open(from).map_err(|e| format!("{}: {e}", from.display()))?;
        import(f).map_err(|e| format!("{}: {e}", from.display()))?
    };
    if refresh {
        let ch = plugin.refresh_header(|_| true);
        if ch.any() {
            eprintln!("заголовок пересчитан: {ch:?}");
        }
    }
    let backups = to.parent().map(|d| openck_esp::Backups {
        dir: d.to_path_buf(),
        keep: 1,
    });
    save_atomic(to, &plugin.to_bytes(), backups.as_ref()).map_err(|e| e.to_string())?;
    eprintln!("{}: записей {}", to.display(), plugin.records().len());
    Ok(())
}
