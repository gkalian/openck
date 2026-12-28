//! All conditions of the test set: byte-exact, text round trip, checks.

use std::collections::BTreeMap;

use openck_conditions::*;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

#[test]
fn all_conditions() {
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
    let set = PluginSet::load(&data, &order).unwrap();
    let t = std::time::Instant::now();
    let ids = EditorIds::build(&set);
    eprintln!("editor ID: {} за {:?}", ids.len(), t.elapsed());

    let mut total = 0usize;
    let mut lists_n = 0usize;
    let mut short = 0usize;
    let mut bad = Vec::new();
    let mut not_canonical: BTreeMap<&str, usize> = BTreeMap::new();
    let mut run_ons: BTreeMap<u32, usize> = BTreeMap::new();
    let mut flags: BTreeMap<&str, usize> = BTreeMap::new();
    let mut problems: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut by_record: BTreeMap<String, usize> = BTreeMap::new();
    let mut unknown_fn: BTreeMap<u16, usize> = BTreeMap::new();
    let mut sample: Vec<String> = Vec::new();
    let mut junk_params: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();

    for (p, l) in set.plugins.iter().enumerate() {
        let sn = SetNames {
            set: &set,
            plugin: p,
            ids: &ids,
        };
        let mut n = 0;
        l.plugin.visit(|_, rec| {
            let fields = rec.fields().unwrap();
            let ls = match lists(&fields) {
                Ok(ls) => ls,
                Err(e) => {
                    bad.push(format!(
                        "{} {} {:08X}: {e}",
                        l.entry.name,
                        rec.sig(),
                        rec.form_id().0
                    ));
                    return;
                }
            };
            for list in &ls {
                lists_n += 1;
                // Byte-exact.
                let back = encode_list(&list.conditions);
                let orig = &fields[list.fields.clone()];
                if back.len() != orig.len()
                    || back
                        .iter()
                        .zip(orig)
                        .any(|(a, b)| a.sig != b.sig || a.data != b.data)
                {
                    bad.push(format!(
                        "{} {} {:08X}: байты списка",
                        l.entry.name,
                        rec.sig(),
                        rec.form_id().0
                    ));
                }
                for c in &list.conditions {
                    n += 1;
                    *by_record.entry(rec.sig().to_string()).or_default() += 1;
                    short += c.param3.is_none() as usize;
                    *run_ons.entry(c.run_on).or_default() += 1;
                    for (f, name) in [
                        (flag::OR, "OR"),
                        (flag::ALIASES, "aliases"),
                        (flag::GLOBAL, "global"),
                        (flag::PACKDATA, "packdata"),
                        (flag::SWAP, "swap"),
                    ] {
                        if c.has(f) {
                            *flags.entry(name).or_default() += 1;
                        }
                    }
                    if c.function_def().is_none() {
                        *unknown_fn.entry(c.function).or_default() += 1;
                    }
                    // What the text loses: bytes that do not affect the meaning.
                    let k = c.canonical();
                    if k.unused != c.unused {
                        *not_canonical.entry("unused-байты").or_default() += 1;
                    }
                    if k.reference != c.reference {
                        *not_canonical
                            .entry("reference при Run On ≠ Reference")
                            .or_default() += 1;
                    }
                    if k.params != c.params {
                        *not_canonical
                            .entry("число под отсутствующим/строковым параметром")
                            .or_default() += 1;
                        let e = junk_params
                            .entry(c.function_name())
                            .or_insert((0, Vec::new()));
                        e.0 += 1;
                        if e.1.len() < 4 {
                            e.1.push(format!("{:08X}/{:08X}", c.params[0], c.params[1]));
                        }
                    }
                    if k.strings != c.strings {
                        *not_canonical
                            .entry("CIS у нестрокового параметра")
                            .or_default() += 1;
                    }
                    // Text round trip: with names and without.
                    for nm in [&sn as &dyn Names, &NoNames] {
                        let text = c.to_text(nm);
                        match Condition::parse(&text, nm) {
                            Ok(back) if back == k => {}
                            Ok(back) => bad.push(format!(
                                "{} {} {:08X}: «{text}» → {back:?}, ждали {k:?}",
                                l.entry.name,
                                rec.sig(),
                                rec.form_id().0
                            )),
                            Err(e) => bad.push(format!(
                                "{} {} {:08X}: «{text}»: {e}",
                                l.entry.name,
                                rec.sig(),
                                rec.form_id().0
                            )),
                        }
                    }
                    for pr in check(c, &sn) {
                        let key = match &pr {
                            Problem::WrongFormType { slot, sig, .. } => {
                                format!("WrongFormType {} {slot:?} → {sig}", c.function_name())
                            }
                            Problem::MissingForm { slot, .. } => {
                                format!("MissingForm {} {slot:?}", c.function_name())
                            }
                            other => format!("{other:?}"),
                        };
                        let e = problems.entry(key).or_insert((0, String::new()));
                        if e.0 == 0 {
                            e.1 = format!(
                                "{} {} {:08X}: {}",
                                l.entry.name,
                                rec.sig(),
                                rec.form_id().0,
                                c.to_text(&sn)
                            );
                        }
                        e.0 += 1;
                    }
                    if sample.len() < 12 && total.is_multiple_of(9973) {
                        sample.push(c.to_text(&sn));
                    }
                    total += 1;
                }
                if lists_n.is_multiple_of(20011) && list.conditions.len() > 2 {
                    sample.push(format!("  {}", expression(&list.conditions, &sn)));
                }
            }
        });
        eprintln!("{}: условий {n}", l.entry.name);
    }

    eprintln!("всего условий {total}, списков {lists_n}, CTDA в 28 байт {short}");
    eprintln!("по записям: {by_record:?}");
    eprintln!("Run On: {run_ons:?}");
    eprintln!("флаги: {flags:?}");
    eprintln!("неизвестные функции: {unknown_fn:?}");
    eprintln!("текст не сохраняет: {not_canonical:?}");
    let mut jp: Vec<_> = junk_params.into_iter().collect();
    jp.sort_by_key(|x| std::cmp::Reverse(x.1.0));
    eprintln!(
        "мусор в параметрах по функциям (первые 15): {:?}",
        &jp[..jp.len().min(15)]
    );
    eprintln!("примеры:");
    for s in &sample {
        eprintln!("  {s}");
    }
    eprintln!("проверки:");
    let mut ps: Vec<_> = problems.into_iter().collect();
    ps.sort_by_key(|x| std::cmp::Reverse(x.1.0));
    for (k, (n, ex)) in ps.iter().take(40) {
        eprintln!("  {n:>6}  {k}  — напр. {ex}");
    }
    for b in bad.iter().take(30) {
        eprintln!("ОШИБКА {b}");
    }
    assert!(bad.is_empty(), "ошибок: {}", bad.len());
    assert!(total > 100_000);
}
