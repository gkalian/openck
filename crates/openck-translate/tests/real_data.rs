//! Translation on game data: all lstrings are found, another language's tables are built from the export, a mod's
//! translation is applied and rolled back byte for byte.

use std::collections::HashSet;

use encoding_rs::{UTF_8, WINDOWS_1252};
use openck_data::{DataFs, PluginStrings, StringsKind};
use openck_esp::{Plugin, RecordFlags};
use openck_history::History;
use openck_model::{Item, Value};
use openck_plugins::{LoadOrder, parse_ccc};
use openck_translate::*;

fn fs() -> Option<(std::path::PathBuf, DataFs)> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[], &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    Some((data, fs))
}

fn ids(v: &Value, out: &mut HashSet<u32>) {
    match v {
        Value::LStringId(i) if *i != 0 => drop(out.insert(*i)),
        Value::Struct(a) | Value::Array(a) => a.iter().for_each(|x| ids(x, out)),
        Value::Union(_, x) => ids(x, out),
        _ => {}
    }
}

#[test]
fn localized_masters() {
    let Some((data, fs)) = fs() else { return };
    for name in ["Skyrim.esm", "Update.esm", "Dawnguard.esm", "Dragonborn.esm", "ccBGSSSE001-Fish.esm"] {
        if !data.join(name).is_file() {
            continue;
        }
        let p = Plugin::open(data.join(name)).unwrap();
        assert!(p.flags().has(RecordFlags::LOCALIZED));
        let en = PluginStrings::load(&fs, name, "english").unwrap();
        let units = extract(&p, Some(&en), WINDOWS_1252).unwrap();
        // What the model considers an lstring by schema must be found by us too (with non-empty text).
        let mut model = HashSet::new();
        for r in p.records() {
            if r.header.flags.has(RecordFlags::DELETED) || matches!(&r.sig().0, b"LAND" | b"NAVM" | b"REFR") {
                continue;
            }
            let Ok(Some(v)) = openck_model::decode(r, true) else { continue };
            for it in &v.items {
                if let Item::Sub { value, .. } = it {
                    ids(value, &mut model);
                }
            }
        }
        let ours: HashSet<u32> = units.iter().filter_map(|u| u.id).collect();
        let text = |id: u32| {
            [StringsKind::Strings, StringsKind::DlStrings, StringsKind::IlStrings]
                .iter()
                .any(|k| en.get(*k, id).is_some_and(|t| !t.is_empty()))
        };
        let lost: Vec<u32> = model.difference(&ours).copied().filter(|i| text(*i)).collect();
        assert!(lost.is_empty(), "{name}: не нашли {} строк: {:?}", lost.len(), &lost[..lost.len().min(5)]);

        // Translation from another language's tables: the built tables give the same text for every ID.
        let ru = ["russian", "german", "french"]
            .iter()
            .map(|l| (l, PluginStrings::load(&fs, name, l).unwrap()))
            .find(|(_, s)| s.missing.is_empty());
        let Some((lang, ru)) = ru else {
            eprintln!("{name}: строк {}, другого языка нет", units.len());
            continue;
        };
        let other = extract(&p, Some(&ru), WINDOWS_1252).unwrap();
        let done = align(&units, &other);
        let translated = done.iter().filter(|u| !u.dest.is_empty()).count();
        let (tables, rep) = tables(&p, &en, &done, WINDOWS_1252).unwrap();
        assert_eq!((rep.stale.len(), rep.missing.len()), (0, 0), "{name}");
        let mut wrong = 0;
        for u in done.iter().filter(|u| !u.dest.is_empty()) {
            let kind = openck_data::table_for(u.place.sig.0, u.place.field.0);
            let t = &tables.iter().find(|t| t.0 == kind).unwrap().1;
            wrong += (t.get(u.id.unwrap()) != Some(u.dest.as_bytes())) as usize;
        }
        let tags = done
            .iter()
            .flat_map(|u| check(u, UTF_8))
            .filter(|p| matches!(p, Problem::Tags { .. }))
            .count();
        let mut mem = Memory::default();
        mem.add(&done);
        let mut blank = units.clone();
        let filled = mem.fill(&mut blank);
        eprintln!("{name}: строк {}, {lang} {translated}, не те {wrong}, с другими тегами {tags}, по памяти {filled}", units.len());
        assert_eq!(wrong, 0);
        for (kind, t) in &tables {
            let b = t.to_bytes();
            assert_eq!(openck_data::stringtable::StringTable::parse(*kind, &b).unwrap().len(), t.len());
        }
        assert!(apply(&mut p.clone(), &mut History::new(), &done, WINDOWS_1252, UTF_8).is_err());
    }
}

#[test]
fn mods_roundtrip() {
    let Some((data, _)) = fs() else { return };
    for name in ["Dwarfsphere.esp", "legacyorsinium.esm"] {
        if !data.join(name).is_file() {
            continue;
        }
        let mut p = Plugin::open(data.join(name)).unwrap();
        let before = p.to_bytes();
        let mut units = extract(&p, None, WINDOWS_1252).unwrap();
        let mut plain = units.clone();
        for u in &mut units {
            u.dest = format!("Ж{}", u.source);
        }
        let x = xml::write(name, "english", "russian", &units);
        let unknown = xml::read(&x, &mut plain).unwrap();
        assert!(unknown.is_empty(), "{name}: {} {:?}", unknown.len(), &unknown[..1]);
        let lost = plain.iter().filter(|u| u.dest.is_empty()).count();
        // Strings without an ID cannot be told apart only if they are entirely identical.
        assert!(lost * 200 < units.len(), "{name}: без перевода {lost}");
        let file = json::File {
            plugin: name.into(),
            strings: units.clone(),
            ..Default::default()
        };
        assert_eq!(json::read(&json::write(&file).unwrap()).unwrap(), file);

        let mut h = History::new();
        let r = apply(&mut p, &mut h, &units, WINDOWS_1252, UTF_8).unwrap();
        assert_eq!((r.changed, r.stale.len(), r.missing.len()), (units.len(), 0, 0), "{name}");
        let after = extract(&p, None, WINDOWS_1252).unwrap();
        assert!(after.iter().zip(&units).all(|(a, u)| a.source == u.dest && a.place == u.place));
        h.undo(&mut p);
        assert!(p.to_bytes() == before, "{name}: откат не вернул байты");
        eprintln!("{name}: строк {}, в XML не различить {lost}", units.len());
    }
}
