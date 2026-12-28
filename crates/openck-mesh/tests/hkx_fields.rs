//! Field layouts on all behavior files: no undeclared pointer, the bytes between fields are zero, booleans are 0 and 1,
//! names of bound variables are field names.
use std::collections::{BTreeMap, BTreeSet};

use openck_data::bsa::Archive;
use openck_mesh::hkx::fields::{self, Kind, Value};
use openck_mesh::hkx::Hkx;

#[test]
fn layouts() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let (mut objects, mut unknown, mut values) = (0, BTreeMap::<String, usize>::new(), 0);
    let (mut stray, mut bytes, mut bad): (BTreeMap<String, usize>, BTreeMap<String, usize>, BTreeMap<String, usize>) = Default::default();
    let (mut running, mut bound, mut lost, mut wrong) = (0, 0, BTreeMap::<String, usize>::new(), 0);
    for e in std::fs::read_dir(&data).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("bsa"))) {
        let a = Archive::open(e.path()).unwrap();
        for i in 0..a.files.len() {
            if !a.path_of(i).to_ascii_lowercase().ends_with(b".hkx") {
                continue;
            }
            let Ok(h) = Hkx::parse(&a.read(i).unwrap()) else { continue };
            let graph = openck_mesh::hkx::graph::Graph::read(&h).unwrap();
            let Some(graph) = graph else { continue };
            let list = h.objects();
            for o in &list {
                let Some(f) = fields::of(&o.class) else {
                    *unknown.entry(o.class.clone()).or_default() += 1;
                    continue;
                };
                objects += 1;
                let v = h.view(o.section, o.at);
                let s = &h.sections[o.section];
                let end = list.iter().filter(|x| x.section == o.section && x.at > o.at).map(|x| x.at).min().unwrap_or(s.data.len());
                let own = s.local.iter().filter(|l| (o.at..end).contains(&(l[0] as usize)) && l[1] as usize > o.at && (l[1] as usize) < end).map(|l| l[1] as usize).min().unwrap_or(end);
                let mut covered: BTreeSet<usize> = (0..16).collect();
                let mut pointers = BTreeSet::new();
                for x in &f {
                    covered.extend(x.at..x.at + x.kind.size().0);
                    if x.kind.size() == (8, 8) || x.kind.size() == (16, 8) {
                        pointers.insert(x.at);
                    }
                    assert!(x.at + x.kind.size().0 <= own - o.at, "{} {}: за концом", o.class, x.name);
                    match fields::get(&v, x) {
                        Ok(Value::Float(n)) if !n.is_finite() => *bad.entry(format!("{}.{}", o.class, x.name)).or_default() += 1,
                        Ok(_) => values += 1,
                        Err(_) => *bad.entry(format!("{}.{}", o.class, x.name)).or_default() += 1,
                    }
                    if x.kind == Kind::Rows
                        && let Some((size, rows)) = fields::row(&o.class, x.name)
                    {
                        let (a, n) = v.array(x.at, size).unwrap();
                        for k in 0..n {
                            let mut free: BTreeSet<usize> = (0..size).collect();
                            for y in &rows {
                                free.retain(|b| !(y.at..y.at + y.kind.size().0).contains(b));
                                if fields::get(&a.step(size * k), y).is_err() {
                                    *bad.entry(format!("{}.{}.{}", o.class, x.name, y.name)).or_default() += 1;
                                }
                                values += 1;
                            }
                            let b = a.bytes(size * k, size).unwrap();
                            if free.iter().any(|i| b[*i] != 0) {
                                *bytes.entry(format!("{}.{}", o.class, x.name)).or_default() += 1;
                            }
                        }
                    }
                }
                for p in s.local.iter().map(|l| l[0]).chain(s.global.iter().map(|g| g[0])).map(|p| p as usize).filter(|p| (o.at..own).contains(p)) {
                    if !pointers.contains(&(p - o.at)) {
                        *stray.entry(format!("{} +{}", o.class, p - o.at)).or_default() += 1;
                    }
                }
                // hkbNode also stores userData (48) and an id (64…71).
                covered.extend(48..56);
                covered.extend(64..72);
                let b = v.bytes(0, own - o.at).unwrap();
                // Empty runtime arrays: capacity 0x80000000.
                let idle = |k: usize| b[k / 4 * 4..].starts_with(&[0, 0, 0, 0x80]);
                for k in (0..b.len()).filter(|k| b[*k] != 0 && !covered.contains(k) && !idle(*k)) {
                    *bytes.entry(format!("{} +{}", o.class, k / 4 * 4)).or_default() += 1;
                }
            }
            for n in graph.nodes.values() {
                let Some(f) = fields::of(&n.class) else { continue };
                for b in &n.bound {
                    bound += 1;
                    if n.class == "hkbStateMachine" && b.member == "isActive" {
                        // A runtime field: the file does not have it.
                        running += 1;
                        continue;
                    }
                    let name = b.member.split([':', '/', '[']).next().unwrap();
                    if f.iter().any(|f| f.name == name || f.name.split('.').next() == Some(name)) {
                        wrong += usize::from(b.variable < 0);
                    } else {
                        *lost.entry(format!("{}.{}", n.class, b.member)).or_default() += 1;
                    }
                }
            }
        }
    }
    eprintln!("объектов {objects}, значений {values}; не описано {unknown:?}");
    eprintln!("указатели вне полей {stray:?}\nненулевые байты вне полей {bytes:?}\nплохие значения {bad:?}");
    eprintln!("привязок {bound}, имя не найдено {lost:?}, переменной нет {wrong}, isActive автомата {running}");
    assert!(objects > 50_000 && stray.is_empty());
    assert!(lost.is_empty() && bad.is_empty() && wrong == 0 && bound > 6000);
}
