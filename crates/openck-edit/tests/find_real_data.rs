//! Text Finder on the test set: an index of all strings, search by editor ID, text and scripts.

use openck_data::DataFs;
use openck_esp::Sig;
use openck_edit::find::*;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

#[test]
fn find_in_set() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    let t = std::time::Instant::now();
    let idx = TextIndex::build(&set, Some(&fs), &settings.language).unwrap();
    eprintln!("индекс: {} строк за {:?}, язык {}", idx.entries.len(), t.elapsed(), settings.language);
    eprintln!("нет таблиц строк: {:?}", idx.missing_strings);
    let mut by: std::collections::BTreeMap<(Kind, String), usize> = Default::default();
    for e in &idx.entries {
        *by.entry((e.kind, e.name.to_string())).or_default() += 1;
    }
    let mut top: Vec<_> = by.into_iter().collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.1));
    for ((k, n), c) in top.iter().take(15) {
        eprintln!("  {k:?} {n}: {c}");
    }

    // Editor ID: the iron sword of Skyrim.esm.
    let mut q = Query::new("ironsword");
    q.kinds = vec![Kind::EditorId];
    q.whole_word = true;
    let r = idx.find(&q);
    assert!(r.iter().any(|e| e.sig == Sig(*b"WEAP") && e.form.0 == 0x0001_2EB7), "{r:?}");

    // The name of the same sword, from the string tables; searched by its text in a different case.
    let full = idx
        .entries
        .iter()
        .find(|e| e.form.0 == 0x0001_2EB7 && e.plugin == 0 && e.field == Sig(*b"FULL"))
        .expect("FULL меча");
    eprintln!("FULL IronSword: {:?}", full.text);
    let t = std::time::Instant::now();
    let mut q = Query::new(&full.text.to_uppercase());
    q.kinds = vec![Kind::Text];
    let r = idx.find(&q);
    eprintln!("«{}»: {} совпадений за {:?}", q.text, r.len(), t.elapsed());
    assert!(r.iter().any(|e| e.form.0 == 0x0001_2EB7));
    q.match_case = true;
    assert!(idx.find(&q).len() <= r.len());

    // Responses: INFO texts contain strings.
    assert!(idx.entries.iter().any(|e| e.sig == Sig(*b"INFO") && e.field == Sig(*b"NAM1")));

    // Strings inside composite subrecords: 3D names of alternate textures (MODS), ATKE in RACE is whole.
    let nested = idx.entries.iter().filter(|e| e.field == Sig(*b"MODS") && e.name == "3D Name").count();
    eprintln!("MODS 3D Name: {nested}");
    assert!(nested > 1000);
    assert!(!idx.entries.iter().any(|e| e.name == "Extension"), "коды MODT не в индексе");

    // Script: who uses a quest script.
    let mut q = Query::new("DB04Script");
    q.kinds = vec![Kind::Script];
    q.whole_word = true;
    let r = idx.find(&q);
    eprintln!("скрипт DB04Script: {} записей", r.len());
    assert!(!r.is_empty());

    // Winners only: a form edited by a mod has one winner.
    let mut q = Query::new("Tamriel");
    q.kinds = vec![Kind::EditorId];
    q.whole_word = true;
    q.sigs = vec![Sig(*b"WRLD")];
    let all = idx.find(&q).len();
    q.winners_only = true;
    let win = idx.find(&q);
    eprintln!("WRLD Tamriel: версий {all}, победитель {}", set.plugins[win[0].plugin].entry.name);
    assert_eq!(win.len(), 1);
    assert!(all > 1);
}
