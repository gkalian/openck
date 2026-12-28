//! All VMAD of the test set: byte for byte, what the fields hold, checks against Data.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use openck_conditions::{EditorIds, SetNames};
use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_papyrus::vmad::*;

type Stats = BTreeMap<String, usize>;

fn add(m: &mut Stats, k: impl Into<String>) {
    *m.entry(k.into()).or_default() += 1;
}

fn walk(scripts: &[Script], st: &mut Stats) {
    for s in scripts {
        add(st, format!("флаги скрипта {}", s.flags));
        for p in &s.properties {
            add(st, format!("тип {}", p.value.type_name()));
            add(st, format!("флаги свойства {}", p.flags));
            if let Value::None(t) = p.value {
                add(st, format!("пустой тип {t}"));
            }
            if let Value::Bool(b) = p.value
                && b > 1
            {
                add(st, "bool > 1");
            }
            for o in p.value.objects() {
                if o.unused != 0 {
                    add(st, "объект: unused ≠ 0");
                }
                if o.is_alias() {
                    add(st, "объект: алиас");
                    if o.form == 0 {
                        add(st, "объект: алиас без квеста");
                    }
                } else if o.alias != -1 {
                    add(st, format!("объект: alias {}", o.alias));
                }
            }
        }
    }
}

#[test]
fn all_vmad() {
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
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let ids = EditorIds::build(&set);
    let lib = openck_papyrus::pex::Library::new(&fs);
    let pex: RefCell<HashMap<String, bool>> = RefCell::default();
    let exists = |n: &str| {
        *pex.borrow_mut()
            .entry(n.to_ascii_lowercase())
            .or_insert_with(|| fs.exists(&pex_path(n)))
    };

    let t = std::time::Instant::now();
    let mut total = 0usize;
    let mut bad = Vec::new();
    let mut st = Stats::new();
    let mut problems: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();

    for (p, l) in set.plugins.iter().enumerate() {
        let sn = SetNames {
            set: &set,
            plugin: p,
            ids: &ids,
        };
        let mut n = 0;
        l.plugin.visit(|_, rec| {
            let fields = rec.fields().unwrap();
            for f in fields.iter().filter(|f| f.sig == VMAD) {
                n += 1;
                let at = format!("{} {} {:08X}", l.entry.name, rec.sig(), rec.form_id().0);
                let v = match Vmad::decode(&f.data, rec.sig()) {
                    Ok(v) => v,
                    Err(e) => {
                        bad.push(format!("{at}: {e}"));
                        continue;
                    }
                };
                if v.encode() != f.data[..] {
                    bad.push(format!("{at}: байты"));
                }
                add(&mut st, format!("запись {}", rec.sig()));
                add(
                    &mut st,
                    format!(
                        "версия {} формат {}: {}",
                        v.version, v.object_format, l.entry.name
                    ),
                );
                if !v.tail.is_empty() {
                    add(&mut st, format!("хвост у {}", rec.sig()));
                }
                walk(&v.scripts, &mut st);
                match &v.fragments {
                    None => {}
                    Some(fr) => {
                        add(&mut st, format!("фрагменты {}", rec.sig()));
                        for (s, _) in fr.functions() {
                            if s.is_empty() {
                                add(&mut st, "фрагмент: скрипт пуст");
                            } else if !s.eq_ignore_ascii_case(fr.file()) {
                                add(&mut st, "фрагмент: скрипт ≠ файл");
                            }
                        }
                        match fr {
                            Fragments::Info(e) | Fragments::Pack(e) => {
                                add(&mut st, format!("версия фрагм. {}", e.version));
                                if e.flags >> 3 != 0 {
                                    add(&mut st, "лишние биты событий");
                                }
                                for f in &e.fragments {
                                    add(&mut st, format!("фрагмент: unknown {}", f.unknown));
                                }
                            }
                            Fragments::Scene(s) => {
                                for ph in &s.phases {
                                    add(&mut st, format!("фаза: флаги {}", ph.flags));
                                    if ph.phase > 0xFF {
                                        add(&mut st, "фаза: номер > 255");
                                    }
                                    add(&mut st, format!("фаза: unknown {}", ph.unknown));
                                }
                            }
                            Fragments::Perk(pk) => {
                                for f in &pk.fragments {
                                    if f.index > 0xFFFF {
                                        add(&mut st, "перк: индекс > 0xFFFF");
                                    }
                                    add(&mut st, format!("перк: unknown {}", f.unknown));
                                }
                            }
                            Fragments::Quest(q) => {
                                for f in &q.fragments {
                                    if f.stage > 0xFFFF {
                                        add(&mut st, "квест: стадия > 0xFFFF");
                                    }
                                    if f.log_entry != 0 {
                                        add(&mut st, "квест: log_entry ≠ 0");
                                    }
                                    add(&mut st, format!("квест: unknown {}", f.unknown));
                                }
                                match &q.aliases {
                                    None => add(&mut st, "квест: без массива алиасов"),
                                    Some(a) => {
                                        for a in a {
                                            add(&mut st, "алиас со скриптами");
                                            if a.object.form != rec.form_id().0 {
                                                add(&mut st, "алиас: форма ≠ свой квест");
                                            }
                                            if a.object.unused != 0 {
                                                add(&mut st, "алиас: unused ≠ 0");
                                            }
                                            if a.version != v.version
                                                || a.object_format != v.object_format
                                            {
                                                add(
                                                    &mut st,
                                                    format!(
                                                        "алиас: версия {} формат {}",
                                                        a.version, a.object_format
                                                    ),
                                                );
                                            }
                                            walk(&a.scripts, &mut st);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let mut all = check(&v, &sn, &exists);
                all.extend(check_properties(&v, &sn, &lib));
                for pr in all {
                    let key = match &pr {
                        Problem::MissingScript(_) => "MissingScript".to_string(),
                        Problem::MissingFragmentScript(_) => "MissingFragmentScript".into(),
                        Problem::MissingForm { .. } => "MissingForm".into(),
                        Problem::AliasNotQuest { sig, .. } => format!("AliasNotQuest {sig}"),
                        Problem::UnknownProperty { .. } => {
                            format!("UnknownProperty {}", l.entry.name)
                        }
                        Problem::PropertyType {
                            declared, stored, ..
                        } => format!("PropertyType {declared} ← {stored}"),
                        Problem::AliasType { alias, .. } => format!("AliasType alias={alias}"),
                        Problem::FormType { declared, sig, .. } => {
                            format!("FormType {declared} ← {sig}")
                        }
                        other => format!("{other:?}"),
                    };
                    let e = problems.entry(key).or_default();
                    e.0 += 1;
                    if e.1.len() < 8 {
                        e.1.push(format!("{at}: {pr}"));
                    }
                }
                total += 1;
            }
        });
        eprintln!("{}: VMAD {n}", l.entry.name);
    }
    eprintln!(
        "всего VMAD {total} за {:?}; PEX проверено {}",
        t.elapsed(),
        pex.borrow().len()
    );
    for (k, v) in &st {
        eprintln!("  {v:>7}  {k}");
    }
    eprintln!("проверки:");
    for (k, (n, ex)) in &problems {
        eprintln!("  {n:>6}  {k}");
        for e in ex {
            eprintln!("            {e}");
        }
    }
    for b in bad.iter().take(30) {
        eprintln!("ОШИБКА {b}");
    }
    assert!(bad.is_empty(), "ошибок: {}", bad.len());
    assert!(total > 10_000);
}
