//! Navmeshes of the test set: NVNM and NVMI byte for byte, rebuilt NVMI against the written ones, checks.
//!
//! The set is given by the `OPENCK_NAVMESH_PLUGIN` variable (the plugin + its masters); without it, the whole
//! test set.

use std::collections::BTreeMap;

use openck_world::navmesh::navi::{NavmeshInfo, Rules, info_of};
use openck_world::navmesh::nvnm::Geometry;
use openck_world::navmesh::{NVMI, NVNM, check};
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_world::World;

fn load() -> Option<PluginSet> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let mut order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    if let Ok(only) = std::env::var("OPENCK_NAVMESH_PLUGIN") {
        order = order.with_masters_of(&only).unwrap();
    }
    Some(PluginSet::load(&data, &order).unwrap())
}

#[test]
fn navmeshes_of_set() {
    let Some(set) = load() else { return };
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    let mut inc = |k: String| *st.entry(k).or_default() += 1;
    let t = std::time::Instant::now();
    let mut navm = 0;
    for l in &set.plugins {
        for r in l.plugin.records() {
            if r.sig().0 != *b"NAVM" {
                continue;
            }
            let fields = r.fields().unwrap();
            let Some(f) = fields.iter().find(|f| f.sig == NVNM) else {
                let del = r.header.flags.has(openck_esp::RecordFlags::DELETED);
                inc(format!("NAVM без NVNM, удалена: {del}"));
                continue;
            };
            navm += 1;
            let g = Geometry::decode(&f.data)
                .unwrap_or_else(|e| panic!("{} {}: {e}", l.entry.name, r.form_id()));
            assert_eq!(g.encode(), f.data, "{} {}", l.entry.name, r.form_id());
            // Flag 0x800 by the CK rule on writing.
            let mut m = g.clone();
            m.mark_reachable();
            let same = m.triangles.iter().zip(&g.triangles).all(|(a, b)| a.flags == b.flags);
            inc(format!("0x800 как при записи CK: {same}"));
            inc(format!("версия {}", g.version));
            inc(format!("crc {}", g.crc));
            inc(format!("хвост {}", g.tail.len()));
            inc(format!(
                "сетка {}",
                g.grid.as_ref().map_or(0, |g| g.divisor)
            ));
            for e in &g.edge_links {
                inc(format!("edge link тип {}", e.kind));
            }
            for t in &g.triangles {
                for b in 0..16 {
                    if t.flags & (1 << b) != 0 {
                        inc(format!("бит треугольника {b:02}"));
                    }
                }
                for i in 0..3 {
                    let e = t.edges[i];
                    let ok = if t.is_link(i) {
                        e >= 0 && (e as usize) < g.edge_links.len()
                    } else {
                        e == -1 || (e >= 0 && (e as usize) < g.triangles.len())
                    };
                    if !ok {
                        inc(format!(
                            "ребро не сходится с битом связи (бит {})",
                            t.is_link(i)
                        ));
                    }
                }
            }
        }
    }
    eprintln!("NAVM: {navm}, разбор и сборка за {:?}", t.elapsed());
    for (k, v) in &st {
        eprintln!("{v:>10}  {k}");
    }
    assert!(!st.keys().any(|k| k.starts_with("ребро не сходится")));
    assert!(!st.contains_key("NAVM без NVNM, удалена: false"));
    let same = st.get("0x800 как при записи CK: true").copied().unwrap_or(0);
    assert!(same * 1000 >= navm * 993, "0x800: {same} из {navm}");
}

/// NVMI byte for byte; NVMI built from the navmesh geometry against those written by the CK, field by field.
#[test]
fn navi_rebuild() {
    let Some(set) = load() else { return };
    // Field → (matched, total).
    let mut st: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut n = 0;
    for l in &set.plugins {
        let navm: std::collections::HashMap<u32, Geometry> = l
            .plugin
            .records()
            .into_iter()
            .filter(|r| r.sig().0 == *b"NAVM")
            .filter_map(|r| Some((r.form_id().0, openck_world::navmesh::geometry_of(r).ok()??)))
            .collect();
        let Some(navi) = openck_world::navmesh::rebuild::navi_of(&l.plugin) else {
            continue;
        };
        let mut prev: Option<u32> = None;
        for f in navi.fields().unwrap().iter().filter(|f| f.sig == NVMI) {
            let i =
                NavmeshInfo::decode(&f.data).unwrap_or_else(|e| panic!("{}: {e}", l.entry.name));
            assert_eq!(i.encode(), f.data, "{}", l.entry.name);
            assert!(i.tail.is_empty());
            n += 1;
            let mut cmp = |name: &'static str, ok: bool| {
                let e = st.entry(name).or_default();
                e.1 += 1;
                e.0 += ok as usize;
            };
            cmp(
                "NVMI по возрастанию FormID",
                prev.is_none_or(|p| p < i.navmesh),
            );
            prev = Some(i.navmesh);
            let Some(g) = navm.get(&i.navmesh) else {
                continue;
            };
            let b = info_of(i.navmesh, g, Rules::default());
            let c = info_of(
                i.navmesh,
                g,
                Rules {
                    location_center: true,
                },
            );
            let near = |a: [f32; 3]| (0..3).all(|k| (a[k] - i.location[k]).abs() < 0.01);
            let same = |a: &[u32], b: &[u32]| {
                let (mut a, mut b) = (a.to_vec(), b.to_vec());
                a.sort();
                b.sort();
                a == b
            };
            cmp("место = среднее вершин (±0,01)", near(b.location));
            cmp("место = центр границ (±0,01)", near(c.location));
            cmp("доля preferred", (b.preferred - i.preferred).abs() < 1e-6);
            cmp("соседи (как множество)", same(&b.edge_links, &i.edge_links));
            cmp("соседи (в том же порядке)", b.edge_links == i.edge_links);
            cmp(
                "соседи ∩ preferred-соседи = ∅",
                !i.edge_links.iter().any(|x| i.preferred_links.contains(x)),
            );
            cmp(
                "preferred-соседи (как множество)",
                same(&b.preferred_links, &i.preferred_links),
            );
            cmp("двери (как множество)", {
                let (mut x, mut y) = (b.doors.clone(), i.doors.clone());
                x.sort();
                y.sort();
                x == y
            });
            cmp(
                "соседи и preferred-соседи в том же порядке",
                b.edge_links == i.edge_links && b.preferred_links == i.preferred_links,
            );
            cmp("двери в том же порядке", b.doors == i.doors);
            cmp("crc и ячейка", b.crc == i.crc && b.parent == i.parent);
            cmp("есть остров", i.has_island == 1);
        }
    }
    eprintln!("NVMI: {n}");
    let pc = |k: &str| {
        let (ok, all) = st[k];
        100.0 * ok as f64 / all.max(1) as f64
    };
    for (k, (ok, all)) in &st {
        eprintln!(
            "{k}: {ok}/{all} ({:.1} %)",
            100.0 * *ok as f64 / (*all).max(1) as f64
        );
    }
    // The test set (2026-12-04): position 93.3 %, share 99.9 %; neighbours and their order per the CK code, 100 %;
    // doors 99.99 %.
    assert!(pc("место = среднее вершин (±0,01)") > 92.0);
    assert!(pc("доля preferred") > 99.0);
    assert_eq!(pc("соседи и preferred-соседи в том же порядке"), 100.0);
    assert_eq!(pc("соседи ∩ preferred-соседи = ∅"), 100.0);
    assert!(pc("двери в том же порядке") > 99.9);
    assert!(pc("crc и ячейка") > 99.0);
}

#[test]
fn checks_of_set() {
    let Some(set) = load() else { return };
    let world = World::build(&set).unwrap();
    let t = std::time::Instant::now();
    let problems = check::check(&world, &set, None);
    eprintln!(
        "навмешей {}, проверка за {:?}",
        world.navmeshes.len(),
        t.elapsed()
    );
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    for p in &problems {
        let k = format!("{:?}", p.kind);
        let k = k.split([' ', '(', '{']).next().unwrap().to_string();
        *st.entry(k).or_default() += 1;
    }
    for (k, v) in &st {
        eprintln!("{v:>8}  {k}");
    }
    for p in problems.iter().take(12) {
        eprintln!("  {} {:?}", p.navmesh, p.kind);
    }
    // There are no structural errors in the set's data; one-sided edges and transitions, transitions into a
    // nonexistent triangle and a foreign cell in NVNM do occur (docs/formats/navmesh.md#проверки).
    for k in [
        "Unreadable",
        "NoGeometry",
        "BadVertex",
        "BadEdge",
        "BadLinkIndex",
        "DoorTriangle",
        "DoorRef",
        "OutOfCell",
        "BadCover",
        "BadGrid",
        "FarLink",
        "LinkTarget",
    ] {
        assert!(!st.contains_key(k), "{k}: {}", st[k]);
    }
}

/// Rebuilding NAVI without navmesh edits does not change records (except NVMI whose rule does not match); with
/// history, undo is byte for byte.
#[test]
fn navi_rebuild_record() {
    let Some(set) = load() else { return };
    for (p, l) in set.plugins.iter().enumerate() {
        let Some(old) = openck_world::navmesh::rebuild::navi_of(&l.plugin) else {
            continue;
        };
        let new = openck_world::navmesh::rebuild::rebuild_navi(&set, p, Rules::default()).unwrap();
        let (a, b) = (old.fields().unwrap(), new.fields().unwrap());
        let same = a.iter().zip(&b).filter(|(x, y)| x == y).count();
        eprintln!(
            "{}: подзаписей {} → {}, без изменений {same}",
            l.entry.name,
            a.len(),
            b.len()
        );
        // The plugin's navmeshes without NVMI: where they are.
        let have: std::collections::HashSet<u32> = a
            .iter()
            .filter(|f| f.sig == NVMI)
            .map(|f| u32::from_le_bytes(f.data[..4].try_into().unwrap()))
            .collect();
        let mut why: BTreeMap<String, usize> = BTreeMap::new();
        for r in l.plugin.records() {
            if r.sig().0 != *b"NAVM" || have.contains(&r.form_id().0) {
                continue;
            }
            let g = openck_world::navmesh::geometry_of(r).ok().flatten();
            let k = format!(
                "удалена {}, флаги {:08x}, ячейка {}, треугольников {}",
                r.header.flags.has(openck_esp::RecordFlags::DELETED),
                r.header.flags.0 & !0x40000,
                match g.as_ref().map(|g| g.parent) {
                    Some(openck_world::navmesh::nvnm::Parent::Cell(_)) => "интерьер",
                    Some(_) => "экстерьер",
                    None => "-",
                },
                g.as_ref().map_or(0, |g| g.triangles.len().min(1))
            );
            *why.entry(k).or_default() += 1;
        }
        for (k, v) in &why {
            eprintln!("   без NVMI: {v:>5}  {k}");
        }
        assert_eq!(a.len(), b.len(), "{}", l.entry.name);
        assert!(same * 100 >= a.len() * 90, "{}", l.entry.name);
        // Through history and back (Skyrim.esm is not copied: hundreds of megabytes).
        if p == 0 {
            continue;
        }
        let mut plugin = l.plugin.clone();
        let before = plugin.to_bytes();
        let mut h = openck_history::History::new();
        openck_world::navmesh::rebuild::apply(&mut h, &mut plugin, new).unwrap();
        h.undo(&mut plugin);
        assert_eq!(plugin.to_bytes(), before, "{}", l.entry.name);
    }
}
