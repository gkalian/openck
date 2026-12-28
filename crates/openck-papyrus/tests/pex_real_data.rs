//! All PEX in the test set's Data (loose files and archives): byte for byte, contents, summaries.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_papyrus::pex::*;
use openck_plugins::{LoadOrder, parse_ccc};

fn add(m: &mut BTreeMap<String, usize>, k: impl Into<String>) {
    *m.entry(k.into()).or_default() += 1;
}

#[test]
fn all_pex() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let mut paths: Vec<String> = fs
        .paths_under("scripts\\")
        .filter(|p| p.ends_with(b".pex"))
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    paths.sort();

    let t = std::time::Instant::now();
    let mut st = BTreeMap::new();
    let mut bad = Vec::new();
    let mut bytes_total = 0usize;
    for path in &paths {
        let src = fs.source(path).unwrap();
        add(&mut st, format!("источник {}", fs.describe(src)));
        let b = fs.read(path).unwrap().unwrap();
        bytes_total += b.len();
        let p = match Pex::decode(&b) {
            Ok(p) => p,
            Err(e) => {
                bad.push(format!("{path}: {e}"));
                continue;
            }
        };
        if p.encode() != b {
            bad.push(format!("{path}: байты"));
        }
        add(
            &mut st,
            format!("версия {}.{} игра {}", p.major, p.minor, p.game),
        );
        add(&mut st, format!("отладка {}", p.has_debug));
        add(&mut st, format!("объектов {}", p.objects.len()));
        for f in &p.user_flags {
            add(&mut st, format!("флаг {} = бит {}", p.text(f.name), f.bit));
        }
        let Some(info) = ScriptInfo::from_pex(&p) else {
            continue;
        };
        let file = path
            .trim_start_matches("scripts\\")
            .trim_end_matches(".pex");
        if !info.name.eq_ignore_ascii_case(file) {
            add(&mut st, "имя объекта ≠ имя файла");
            if bad.len() < 5 {
                eprintln!("  {path}: объект {}", info.name);
            }
        }
        for o in &p.objects {
            for pr in &o.properties {
                add(&mut st, format!("свойство: флаги {}", pr.flags));
            }
        }
        for pr in &info.properties {
            for f in &pr.flags {
                add(&mut st, format!("свойство: {f}"));
            }
        }
        for f in &info.flags {
            add(&mut st, format!("скрипт: {f}"));
        }
    }
    eprintln!(
        "PEX {} ({} МБ) за {:?}",
        paths.len(),
        bytes_total / 1_000_000,
        t.elapsed()
    );
    for (k, v) in &st {
        eprintln!("  {v:>7}  {k}");
    }

    // Inheritance and properties on known scripts.
    let lib = Library::new(&fs);
    let (chain, complete) = lib.chain("Actor");
    let names: Vec<&str> = chain.iter().map(|s| s.name.as_str()).collect();
    eprintln!("Actor: {names:?}, полная {complete}");
    assert_eq!(lib.extends("Actor", "Form"), Some(true));
    assert_eq!(lib.extends("Quest", "ObjectReference"), Some(false));
    let (owner, p) = lib.property("QF_MQ101_0003372B", "Alias_Hadvar").unwrap();
    eprintln!("QF_MQ101: {} {} в {}", p.ty, p.name, owner.name);
    for (n, e) in lib.errors() {
        bad.push(format!("{n}: {e}"));
    }

    for b in bad.iter().take(30) {
        eprintln!("ОШИБКА {b}");
    }
    assert!(bad.is_empty(), "ошибок: {}", bad.len());
    assert!(paths.len() > 10_000);
}
