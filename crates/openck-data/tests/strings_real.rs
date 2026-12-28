//! Strings of localized masters: every lstring field ID in all records is found in the table
//! that `table_for` picks. IDs of a plugin's three tables almost never overlap (one match in vanilla,
//! in Dragonborn), so a wrong rule would cause misses.

use std::collections::BTreeMap;

use openck_data::{DataFs, PluginStrings};
use openck_esp::{Plugin, RecordFlags};
use openck_model::{Item, Value, decode, sub_def};
use openck_plugins::{LoadOrder, parse_ccc};

fn lstring_ids(v: &Value, out: &mut Vec<u32>) {
    match v {
        Value::LStringId(id) => out.push(*id),
        Value::Struct(vs) | Value::Array(vs) => vs.iter().for_each(|x| lstring_ids(x, out)),
        Value::Union(_, x) => lstring_ids(x, out),
        _ => {}
    }
}

#[test]
fn every_lstring_resolves() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[], &parse_ccc(&ccc)).unwrap();
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    for e in &order.entries {
        let plugin = Plugin::open(data.join(&e.name)).unwrap();
        if !plugin.flags().has(RecordFlags::LOCALIZED) {
            continue;
        }
        let strings = PluginStrings::load(&fs, &e.name, &settings.language).unwrap();
        assert!(
            strings.missing.is_empty() || e.name.ends_with(".esl"),
            "{}: {:?}",
            e.name,
            strings.missing
        );
        let mut found = 0usize;
        let mut missing: BTreeMap<String, usize> = BTreeMap::new();
        for rec in plugin.records() {
            let Some(v) = decode(rec, true).unwrap() else {
                continue;
            };
            for it in &v.items {
                let Item::Sub { path, value } = it else {
                    continue;
                };
                let mut ids = Vec::new();
                lstring_ids(value, &mut ids);
                let sub = sub_def(v.def, path).unwrap().sig;
                for id in ids {
                    if strings.lookup(rec.sig().0, sub, id).is_some() {
                        found += 1;
                    } else {
                        let k = format!("{} {}", rec.sig(), String::from_utf8_lossy(&sub));
                        *missing.entry(k).or_default() += 1;
                    }
                }
            }
        }
        let lost: usize = missing.values().sum();
        eprintln!("{}: найдено {found}, не найдено {lost} {missing:?}", e.name);
        assert_eq!(lost, 0, "{}: не найдено {lost} из {}", e.name, found + lost);
    }
}
