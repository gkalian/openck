//! The ADR-0012 invariant on real files: every record of a schema type parses and encodes
//! back byte for byte. What parsed into values and what stayed as bytes is in the report of
//! `cargo run -p openck-model --example coverage` (COVERAGE.md). Without `OPENCK_SKYRIM_DIR` the tests print
//! SKIP and pass.

use openck_esp::{FormId, Plugin, RecordFlags, Sig, encode_fields};
use openck_model::{Item, Options, Value, decode, decode_opts, sub_def};
use openck_plugins::{LoadOrder, PluginSet};

/// MVP types (docs/ROADMAP.md, stage 1).
const MVP: &[&[u8; 4]] = &[
    b"WEAP", b"ARMO", b"ARMA", b"AMMO", b"MISC", b"BOOK", b"KEYM", b"ALCH", b"INGR", b"SLGM",
    b"SCRL", b"CONT", b"LVLI", b"LVLN", b"LVSP", b"FLST", b"KYWD", b"GLOB", b"GMST", b"NPC_",
    b"SPEL", b"ENCH", b"MGEF", b"OTFT", b"COBJ", b"STAT", b"MSTT", b"FURN", b"DOOR", b"ACTI",
    b"LIGH", b"TREE", b"FLOR",
];

/// Game and DLC masters as one set: callbacks need the record type by FormID (COED).
fn game_set() -> Option<PluginSet> {
    let dir = openck_testdata::data_dir()?;
    let names: Vec<String> = openck_testdata::existing(&openck_testdata::PLUGINS[..5])
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let order = LoadOrder::from_names(&dir, &names).unwrap();
    Some(PluginSet::load(&dir, &order).unwrap())
}

/// No MVP record in the game masters has subrecords left as bytes: all callbacks MVP needs
/// are translated (accounting in COVERAGE.md).
#[test]
fn mvp_types_fully_decoded_in_game_masters() {
    let Some(set) = game_set() else { return };
    let mut checked = 0usize;
    for (p, l) in set.plugins.iter().enumerate() {
        let lookup = |id: u32| {
            set.winner(set.to_global(p, FormId(id)))
                .map(|(_, r)| r.sig().0)
        };
        let opts = Options {
            localized: l.plugin.flags().has(RecordFlags::LOCALIZED),
            lookup: Some(&lookup),
        };
        for rec in l.plugin.records() {
            if !MVP.contains(&&rec.sig().0) {
                continue;
            }
            let v = decode_opts(rec, &opts).unwrap().unwrap();
            for it in &v.items {
                assert!(
                    matches!(it, Item::Sub { .. }),
                    "{}: {} {} — не значение: {it:?}",
                    l.entry.name,
                    rec.sig(),
                    rec.form_id()
                );
            }
            checked += 1;
        }
    }
    eprintln!("записей MVP: {checked}");
}

/// Callbacks pick variants as xEdit does: GMST by the first letter of the Editor ID; CTDA with the
/// "Use Global" flag is a global FormID, parameter 1 of GetDistance is a reference.
#[test]
fn callbacks_pick_xedit_variants() {
    let Some(path) = openck_testdata::data_file("Skyrim.esm") else {
        return;
    };
    let plugin = Plugin::open(&path).unwrap();
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let (mut gmst, mut ctda, mut ctda_global, mut get_distance) = (0, 0, 0, 0);
    for rec in plugin.records() {
        let Some(v) = decode(rec, localized).unwrap() else {
            continue;
        };
        if rec.sig().0 == *b"GMST" {
            let Some(Value::Str(edid)) = v.get("Editor ID").unwrap() else {
                continue;
            };
            let want = match edid.first() {
                Some(b's') => 0,
                Some(b'f') => 2,
                Some(b'b') => 3,
                _ => 1,
            };
            match v.get("Value").unwrap() {
                Some(Value::Union(i, inner)) => {
                    assert_eq!(*i, want, "GMST {}", String::from_utf8_lossy(edid));
                    if want == 2 {
                        assert!(matches!(**inner, Value::Float(_)));
                    }
                    gmst += 1;
                }
                other => panic!("GMST Value: {other:?}"),
            }
            continue;
        }
        for it in &v.items {
            let Item::Sub {
                path,
                value: Value::Struct(f),
            } = it
            else {
                continue;
            };
            if sub_def(v.def, path).map(|s| s.sig) != Some(*b"CTDA") {
                continue;
            }
            // Type, Unused, Comparison Value, Function, Unused, Parameter #1, …
            let (Some(Value::Int(t)), Some(Value::Union(cmp, _)), Some(Value::Int(func))) =
                (f.first(), f.get(2), f.get(3))
            else {
                panic!("{} {} CTDA: {f:?}", rec.sig(), rec.form_id());
            };
            let global = t & 4 != 0;
            assert_eq!(*cmp, global as u16, "{} {} CTDA", rec.sig(), rec.form_id());
            ctda += 1;
            ctda_global += global as usize;
            if *func == 1 && t & 0x0A == 0 {
                // ptReference (ordinal 50) → variant 51 "Reference".
                assert!(matches!(f.get(5), Some(Value::Union(51, _))), "{f:?}");
                get_distance += 1;
            }
        }
    }
    assert!(gmst > 1000, "GMST разобрано: {gmst}");
    assert!(ctda > 10_000 && ctda_global > 0 && get_distance > 0);
    eprintln!("GMST: {gmst}; CTDA: {ctda}, с глобалом {ctda_global}, GetDistance {get_distance}");
}

#[test]
fn schema_records_roundtrip_byte_exact() {
    let mut records = 0usize;
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let plugin = Plugin::open(&path).unwrap();
        let localized = plugin.flags().has(RecordFlags::LOCALIZED);
        for rec in plugin.records() {
            let Some(v) = decode(rec, localized).unwrap() else {
                continue;
            };
            records += 1;
            let mut again = Vec::new();
            encode_fields(&v.fields().unwrap(), &mut again);
            assert_eq!(
                again,
                rec.decompressed().unwrap().as_ref(),
                "{name}: {} {} кодируется не байт в байт",
                rec.sig(),
                rec.form_id()
            );
        }
    }
    eprintln!("записей по схеме: {records}");
}

/// Editing a value changes only its own subrecord; the rest of the file stays as the original bytes.
#[test]
fn edit_global_value_in_real_plugin() {
    let Some(path) = openck_testdata::data_file("Skyrim.esm") else {
        return;
    };
    let mut plugin = Plugin::open(&path).unwrap();
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let before = plugin.to_bytes();
    let mut done = false;
    plugin.for_each_record_mut(|rec| {
        if done || rec.sig() != Sig(*b"GLOB") || rec.is_compressed() {
            return;
        }
        let mut v = decode(rec, localized).unwrap().unwrap();
        let Some(Value::Float(x)) = v.get("Value").unwrap().cloned() else {
            return;
        };
        v.set("Value", Value::Float(x + 1.0)).unwrap();
        assert!(v.write_to(rec).unwrap());
        let again = decode(rec, localized).unwrap().unwrap();
        assert_eq!(again.get("Value").unwrap(), Some(&Value::Float(x + 1.0)));
        done = true;
    });
    assert!(done, "в Skyrim.esm нет GLOB с FLTV");
    let after = plugin.to_bytes();
    assert_eq!(
        after.len(),
        before.len(),
        "размер не меняется: float на float"
    );
    let diff = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert!(
        (1..=4).contains(&diff),
        "изменились только байты значения: {diff}"
    );
}

/// Adding every member the schema offers and removing every subrecord, on MVP records of the game masters: what is
/// written parses back to the same tree (insertion places, seeds and counters agree with the parser).
#[test]
fn composition_edits_parse_back() {
    use openck_model::{Addable, is_element};
    let Some(set) = game_set() else { return };
    let (mut tried, mut bad) = (0usize, Vec::new());
    for (p, l) in set.plugins.iter().enumerate() {
        let lookup = |id: u32| set.winner(set.to_global(p, FormId(id))).map(|(_, r)| r.sig().0);
        let opts = Options {
            localized: l.plugin.flags().has(RecordFlags::LOCALIZED),
            lookup: Some(&lookup),
        };
        let mut per_type = std::collections::HashMap::new();
        for rec in l.plugin.records() {
            if !MVP.contains(&&rec.sig().0) {
                continue;
            }
            let n = per_type.entry(rec.sig()).or_insert(0);
            *n += 1;
            if *n > 25 {
                continue;
            }
            let v = decode_opts(rec, &opts).unwrap().unwrap();
            let check = |what: String, w: &openck_model::RecordValue, bad: &mut Vec<String>| {
                let mut r = rec.clone();
                r.set_fields(w.fields().unwrap());
                let back = decode_opts(&r, &opts).unwrap().unwrap();
                if back.items != w.items {
                    let k = back.items.iter().zip(&w.items).position(|(a, b)| a != b).unwrap_or(back.items.len().min(w.items.len()));
                    bad.push(format!(
                        "{} {what}\t{} {}\n      было {:?}\n      стало {:?}",
                        rec.sig(),
                        l.entry.name,
                        rec.form_id(),
                        w.items.get(k),
                        back.items.get(k)
                    ));
                }
            };
            let mut scopes = vec![Vec::new()];
            for it in &v.items {
                let Some(path) = it.path() else { continue };
                for n in 2..=path.len() {
                    if is_element(v.def, &path[..n]) && !scopes.contains(&path[..n].to_vec()) {
                        scopes.push(path[..n].to_vec());
                    }
                }
            }
            for scope in &scopes {
                for a in v.addable(scope) {
                    let mut w = v.clone();
                    tried += 1;
                    match w.add(&a) {
                        Ok(_) => check(format!("add {a:?}"), &w, &mut bad),
                        Err(e) if matches!(a, Addable::Element(_)) => bad.push(format!("{} {}: {a:?} — {e}", rec.sig(), rec.form_id())),
                        Err(_) => {}
                    }
                }
            }
            for i in 0..v.items.len() {
                let mut w = v.clone();
                tried += 1;
                match w.remove_item(i) {
                    Ok(()) => check(format!("remove {:?}", v.items[i].path()), &w, &mut bad),
                    Err(openck_model::Error::Required { .. }) => assert_eq!(w.items, v.items),
                    Err(e) => panic!("{} {}: {e}", rec.sig(), rec.form_id()),
                }
            }
        }
    }
    eprintln!("{tried} правок, расхождений {}", bad.len());
    let mut groups: std::collections::BTreeMap<String, (usize, String)> = Default::default();
    for b in &bad {
        let key = b.split('\t').next().unwrap().to_string();
        let e = groups.entry(key).or_insert((0, b.clone()));
        e.0 += 1;
    }
    for (n, example) in groups.values() {
        eprintln!("  ×{n} {example}");
    }
    assert!(bad.is_empty());
}
