//! All perks, packages and conditions of masters and mods: parsing and writing give the same subrecords; the rules
//! agree with the data.

use std::collections::{BTreeMap, HashMap};

use openck_conditions::lists;
use openck_logic::package::{Package, Value};
use openck_logic::procedures::{Body, COMPOSITE, UNBOUND, params};
use openck_logic::perk::{Effect, Perk, Problem, point_name};
use openck_logic::{conditions, perk};
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn set() -> Option<PluginSet> {
    let data = openck_testdata::data_dir()?;
    let ccc = std::fs::read_to_string(data.parent()?.join("Skyrim.ccc")).unwrap_or_default();
    let mods = ["Dwarfsphere.esp", "legacyorsinium.esm"].map(|n| (n.to_string(), true));
    let order = LoadOrder::build(&data, &mods, &parse_ccc(&ccc)).unwrap();
    Some(PluginSet::load(&data, &order).unwrap())
}

#[test]
fn perks() {
    let Some(set) = set() else { return };
    let (mut n, mut effects, mut entries) = (0, 0, 0);
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut problems: BTreeMap<String, usize> = BTreeMap::new();
    for l in &set.plugins {
        for r in l.plugin.records().into_iter().filter(|r| r.sig().0 == *b"PERK") {
            let f = r.fields().unwrap();
            let at = format!("{} {}", l.entry.name, r.form_id());
            let p = Perk::read(&f).unwrap_or_else(|e| panic!("{at}: {e}"));
            assert_eq!(p.encode(), f, "{at}");
            n += 1;
            effects += p.effects.len();
            for e in &p.effects {
                if let Effect::Entry(x) = &e.effect {
                    entries += 1;
                    assert!(point_name(x.point).is_some(), "{at}: точка {}", x.point);
                }
                let v = e.value();
                let name = format!("{v:?}");
                *kinds.entry(name.split('(').next().unwrap().into()).or_default() += 1;
                // Setting the same value changes nothing.
                let mut same = e.clone();
                if e.function.iter().any(|f| f.sig.0 == *b"EPFD") {
                    same.set_value(&v);
                    assert_eq!(&same, e, "{at}");
                }
            }
            for (i, x) in p.check() {
                let key = match &x {
                    Problem::Kind { function, have, want } => format!("функция {function}: вид {have}, нужен {want}"),
                    x => format!("{x:?}"),
                };
                *problems.entry(key).or_default() += 1;
                eprintln!("  {at} эффект {i}: {x:?}");
            }
        }
    }
    eprintln!("перков {n}, эффектов {effects}, точек входа {entries}, значения {kinds:?}, замечания {problems:?}");
    assert!(n > 400 && perk::function_name(3).is_some());
    assert!(problems.values().sum::<usize>() <= 3, "{problems:?}");
}

#[test]
fn packages() {
    let Some(set) = set() else { return };
    let (mut n, mut inputs, mut raw, mut count_bad, mut current, mut same, mut stale) = (0, 0, 0, 0, 0, 0, 0);
    let (mut lost, mut templates, mut named, mut only_pkdt, mut values) = (0, 0, 0, 0, 0);
    let mut cache: HashMap<u32, Package> = HashMap::new();
    for (pi, l) in set.plugins.iter().enumerate() {
        for r in l.plugin.records().into_iter().filter(|r| r.sig().0 == *b"PACK") {
            let f = r.fields().unwrap();
            let at = format!("{} {}", l.entry.name, r.form_id());
            let p = Package::read(&f).unwrap_or_else(|e| panic!("{at}: {e}"));
            assert_eq!(p.encode(), f, "{at}");
            n += 1;
            count_bad += usize::from(!p.count_ok());
            for i in &p.inputs {
                inputs += 1;
                match i.value() {
                    Value::Raw => raw += 1,
                    v => {
                        let mut q = p.clone();
                        if let Some(id) = i.id {
                            q.set_value(id, &v).unwrap();
                        }
                        assert_eq!(q.encode().len(), f.len(), "{at}");
                    }
                }
            }
            if p.is_template() {
                templates += 1;
                let names = p.names();
                let t = p.tree().unwrap_or_else(|e| panic!("{at}: {e}"));
                assert_eq!(t.encode(), p.tail, "{at}");
                for b in &t.branches {
                    match &b.body {
                        Body::Composite { .. } => assert!(COMPOSITE.contains(&&b.kind[..]), "{at}: {}", b.kind),
                        Body::Procedure { name, inputs, .. } => {
                            let want = params(name);
                            assert!(inputs.len() <= want.len() && !want.is_empty(), "{at}: {name}");
                            for (w, id) in want.iter().zip(inputs) {
                                match p.input(*id) {
                                    Some(i) => assert!(w.takes(&i.kind), "{at}: {name} {} {}", w.name, i.kind),
                                    None => assert!(*id == UNBOUND && w.optional, "{at}: {name} {} {id}", w.name),
                                }
                            }
                        }
                    }
                }
                named += p.inputs.iter().filter(|i| names.iter().any(|n| Some(n.0) == i.id)).count();
                continue;
            }
            let g = set.to_global(pi, p.template);
            let Some((_, tr)) = set.winner(g) else { continue };
            let t = cache.entry(g.0).or_insert_with(|| Package::read(&tr.fields().unwrap()).unwrap());
            let mut s = p.clone();
            let gone = s.sync(t);
            if !p.needs_sync(t) {
                // The CK does not sync these; count how much a sync would change: values of non-public inputs and
                // Interrupt Override.
                current += 1;
                same += usize::from(s.encode() == f);
                let pkdt = |p: &Package| p.head.iter().find(|f| f.sig.0 == *b"PKDT").map(|f| f.data.clone());
                only_pkdt += usize::from(s.encode() != f && s.inputs == p.inputs && pkdt(&s) != pkdt(&p));
                values += gone.len();
            } else {
                stale += 1;
                lost += gone.len();
            }
        }
    }
    eprintln!(
        "пакетов {n} (шаблонов {templates}, имён их данных {named}), данных {inputs}, из них байтами {raw}, число в PKCU неверно у {count_bad}"
    );
    eprintln!(
        "версия шаблона та же: {current}, сверка не изменила бы {same} (только Interrupt Override — {only_pkdt}, значений непубличных данных — {values}); старая: {stale}, потеряно значений {lost}"
    );
    assert!(n > 6000);
    assert_eq!(lost, 0, "сверка старых пакетов не теряет значений");
}

#[test]
fn condition_lists() {
    let Some(set) = set() else { return };
    let (mut n, mut citc, mut bad) = (0, 0, BTreeMap::<String, usize>::new());
    for l in &set.plugins {
        for r in l.plugin.records() {
            let Ok(f) = r.fields() else { continue };
            let counted = f.iter().any(|x| x.sig == conditions::CITC);
            let Ok(ls) = lists(&f) else { continue };
            if ls.is_empty() && !counted {
                continue;
            }
            let mut q = f.clone();
            for (i, x) in ls.iter().enumerate() {
                n += 1;
                conditions::set_list(&mut q, i, &x.conditions).unwrap();
            }
            assert_eq!(q, f, "{} {}", l.entry.name, r.form_id());
            citc += f.iter().filter(|x| x.sig == conditions::CITC).count();
            for (_, says, have) in conditions::bad_counts(&f).unwrap() {
                *bad.entry(format!("{} {} {}: {says} вместо {have}", l.entry.name, r.sig(), r.form_id())).or_default() += 1;
            }
        }
    }
    eprintln!("списков условий {n}, счётчиков CITC {citc}, неверных {}: {:?}", bad.len(), bad.iter().take(5).collect::<Vec<_>>());
    assert!(n > 50_000 && bad.len() * 100 < citc);
}
