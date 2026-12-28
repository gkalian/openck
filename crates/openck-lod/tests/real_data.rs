//! LOD of the test set: files byte-exact, checks, block fingerprints, plugins.txt. The generators are not
//! run. DynDOLOD/xLODGen logs come from the `OPENCK_LOD_TOOLS` folder, if set.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_lod::check::{self, Kind};
use openck_lod::files::*;
use openck_lod::state::{Part, State};
use openck_lod::tools::{Tool, log_result, plugins_text};
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc, parse_plugins_txt};
use openck_world::World;

struct Env {
    set: PluginSet,
    fs: DataFs,
    order: LoadOrder,
    ccc: Vec<String>,
    data: std::path::PathBuf,
}

fn load() -> Option<Env> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap().to_owned();
    let ccc = parse_ccc(&std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default());
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &ccc).unwrap();
    let (fs, _) = DataFs::for_game(&root, &order).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    Some(Env {
        set,
        fs,
        order,
        ccc,
        data,
    })
}

fn settings(fs: &DataFs, w: &str) -> Option<LodSettings> {
    LodSettings::decode(&fs.read(&settings_path(w)).unwrap()?).ok()
}

#[test]
fn files_of_set() {
    let Some(e) = load() else { return };
    let mut n: BTreeMap<&str, usize> = BTreeMap::new();
    for prefix in ["lodsettings\\", "meshes\\terrain\\"] {
        let paths: Vec<String> =
            e.fs.paths_under(prefix)
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .collect();
        for p in paths {
            let ext = p.rsplit('.').next().unwrap();
            let b = || e.fs.read(&p).unwrap().unwrap();
            let (k, out, b) = match ext {
                "lod" => {
                    let b = b();
                    ("lod", LodSettings::decode(&b).unwrap().encode(), b)
                }
                "lst" => {
                    let b = b();
                    ("lst", encode_lst(&decode_lst(&b).unwrap()), b)
                }
                "btt" => {
                    let b = b();
                    ("btt", encode_btt(&decode_btt(&b).unwrap()), b)
                }
                _ => continue,
            };
            assert_eq!(out, b, "{p}");
            *n.entry(k).or_default() += 1;
        }
    }
    eprintln!("байт в байт: {n:?}");
    if openck_testdata::whole_set() {
        assert!(n["btt"] > 380 && n["lod"] >= 14 && n["lst"] >= 9);
    }
    // Suggested settings against the finished ones.
    let world = World::build(&e.set).unwrap();
    let (mut same, mut all) = (0, 0);
    for w in world.worlds.values() {
        let Some(s) = settings(&e.fs, &w.edid) else {
            continue;
        };
        let got = LodSettings::suggest(e.set.record(w.plugin, w.id).unwrap()).unwrap();
        all += 1;
        same += (got == Some(s)) as usize;
        eprintln!(
            "{:24} {s:?}{}",
            w.edid,
            if got == Some(s) {
                String::new()
            } else {
                format!("\n   предложено {got:?}")
            }
        );
    }
    eprintln!("настройки совпали {same} из {all}");
    assert!(same >= 8);
}

#[test]
fn checks_of_set() {
    let Some(e) = load() else { return };
    let world = World::build(&e.set).unwrap();
    let t = std::time::Instant::now();
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    let name = |k: &Kind| {
        format!("{k:?}")
            .split([' ', '(', '{'])
            .next()
            .unwrap()
            .to_owned()
    };
    for p in check::check_statics(&e.set, &e.fs, None).unwrap() {
        if matches!(p.kind, Kind::MissingModel { .. })
            && st.get("STAT MissingModel").copied().unwrap_or(0) < 4
        {
            eprintln!("  {p:?}");
        }
        *st.entry(format!("STAT {}", name(&p.kind))).or_default() += 1;
    }
    eprintln!("STAT за {:?}", t.elapsed());
    let inv = check::inventory(&e.fs);
    let mut worlds: Vec<_> = inv.keys().cloned().collect();
    worlds.sort();
    for w in worlds {
        let t = std::time::Instant::now();
        let i = &inv[&w];
        let problems = check::check_world(&e.fs, &world, &w, i, true).unwrap();
        let mut here: BTreeMap<String, usize> = BTreeMap::new();
        for p in &problems {
            let k = match &p.kind {
                Kind::GoneTrees(v) => {
                    *here.entry("деревьев".into()).or_default() += v.len();
                    "GoneTrees".to_owned()
                }
                k => name(k),
            };
            if matches!(p.kind, Kind::Unreadable(_)) {
                eprintln!("  {p:?}");
            }
            *here.entry(k).or_default() += 1;
        }
        eprintln!(
            "{w:24} btr {} bto {} btt {}: {here:?} {:?}",
            i.terrain.len(),
            i.objects.len(),
            i.trees.len(),
            t.elapsed()
        );
        for (k, v) in here {
            *st.entry(format!("файлы {k}")).or_default() += v;
        }
    }
    eprintln!("{st:#?}");
    assert!(!st.contains_key("файлы Unreadable") && !st.contains_key("файлы UnknownTreeType"));
}

#[test]
fn state_of_set() {
    let Some(mut e) = load() else { return };
    let world = World::build(&e.set).unwrap();
    let fs = &e.fs;
    let t = std::time::Instant::now();
    let a = State::take(&e.set, &world, |w| settings(fs, w)).unwrap();
    let text = a.to_text();
    eprintln!(
        "блоков {} за {:?}, файл {} КБ",
        a.blocks.len(),
        t.elapsed(),
        text.len() / 1024
    );
    assert_eq!(State::from_text(&text).unwrap(), a);
    assert!(
        a.changed(&State::take(&e.set, &world, |w| settings(fs, w)).unwrap())
            .is_empty()
    );
    // Without Dwarfsphere: only the blocks where it places something change; the load order of others does not matter.
    let names: Vec<String> = e.order.entries.iter().map(|x| x.name.clone()).collect();
    let target = "Dwarfsphere.esp";
    let without: Vec<String> = names.iter().filter(|n| *n != target).cloned().collect();
    let order = LoadOrder::from_names(&e.data, &without).unwrap();
    let set2 = PluginSet::load(&e.data, &order).unwrap();
    let world2 = World::build(&set2).unwrap();
    let b = State::take(&set2, &world2, |w| settings(fs, w)).unwrap();
    let d = b.changed(&a);
    eprintln!(
        "Dwarfsphere меняет блоков: {}, из них ландшафт {}",
        d.len(),
        d.iter().filter(|k| k.1 == Part::Terrain).count()
    );
    assert!(!d.is_empty() && d.len() < a.blocks.len() / 2);
    assert!(
        d.iter().all(|k| k.1 == Part::Objects),
        "LAND в Dwarfsphere нет"
    );
    // Without legacyorsinium the other slots shift, but this does not change the fingerprints of other blocks.
    let less: Vec<String> = without
        .iter()
        .filter(|n| *n != "legacyorsinium.esm")
        .cloned()
        .collect();
    let order3 = LoadOrder::from_names(&e.data, &less).unwrap();
    let set3 = PluginSet::load(&e.data, &order3).unwrap();
    let c = State::take(&set3, &World::build(&set3).unwrap(), |w| settings(fs, w)).unwrap();
    let d3 = c.changed(&b);
    let dlc = d3.iter().filter(|k| k.0.starts_with("dlc2")).count();
    eprintln!(
        "legacyorsinium меняет блоков {}, в Солстхейме {dlc}",
        d3.len()
    );
    assert_eq!(dlc, 0);
    // Move one reference with LOD: exactly its block changes.
    let block = settings(fs, "Tamriel").unwrap();
    let mut refs: Vec<_> = world
        .refs
        .values()
        .filter(|r| !r.deleted && r.sig.0 == *b"REFR")
        .collect();
    refs.sort_by_key(|r| r.id);
    let r = refs
        .into_iter()
        .find(|r| {
            let w = world.cells.get(&r.cell).and_then(|c| c.kind.world());
            let stat = r.base.and_then(|b| e.set.winner(b)).is_some_and(|(_, b)| {
                b.sig().0 == *b"STAT" && b.header.flags.has(check::HAS_DISTANT_LOD)
            });
            let m = |v: f32| v.rem_euclid(4096.0);
            w == Some(GlobalId(0x3C))
                && stat
                && m(r.transform.pos[0]) < 4000.0
                && m(r.transform.pos[1]) < 4000.0
        })
        .unwrap()
        .clone();
    let mut world4 = World::build(&e.set).unwrap();
    let mut moved = r.clone();
    moved.transform.pos[0] += 8.0;
    world4.put_ref(moved);
    let d4 = a.changed(&State::take(&e.set, &world4, |w| settings(fs, w)).unwrap());
    let (x, y) = openck_world::grid_of(r.transform.pos[0], r.transform.pos[1]);
    let (bx, by) = block.block_of(4, x, y).unwrap();
    assert_eq!(d4, [("tamriel".to_owned(), Part::Objects, bx, by)]);
    // Change a LAND height: exactly the terrain block changes.
    let cell = world.cell_at(GlobalId(0x3C), 4, -4).unwrap();
    let part = world.lands[&world.land_of(cell).unwrap()];
    let local = e.set.to_local(part.plugin, part.id).unwrap();
    let path = e.set.plugins[part.plugin].index.by_id[&local];
    let rec = e.set.plugins[part.plugin]
        .plugin
        .record_at_mut(&path)
        .unwrap();
    let mut f = rec.fields().unwrap();
    let h = f.iter_mut().find(|f| f.sig.0 == *b"VHGT").unwrap();
    let mut d = h.data.to_vec();
    let n = d.len();
    d[n - 1] ^= 1; // the tail is garbage and is not counted
    *h = openck_esp::Field::new(h.sig, d.clone());
    rec.set_fields(f.clone());
    let same = State::take(&e.set, &world, |w| settings(fs, w)).unwrap();
    assert!(a.changed(&same).is_empty());
    d[500] = d[500].wrapping_add(1);
    let h = f.iter_mut().find(|f| f.sig.0 == *b"VHGT").unwrap();
    *h = openck_esp::Field::new(h.sig, d);
    e.set.plugins[part.plugin]
        .plugin
        .record_at_mut(&path)
        .unwrap()
        .set_fields(f);
    let d5 = a.changed(&State::take(&e.set, &world, |w| settings(fs, w)).unwrap());
    assert_eq!(d5, [("tamriel".to_owned(), Part::Terrain, 4, -4)]);
}

/// plugins.txt read back gives the same load order.
#[test]
fn plugins_txt() {
    let Some(e) = load() else { return };
    let text = String::from_utf8(plugins_text(&e.order, &e.ccc).unwrap()).unwrap();
    eprintln!("{text}");
    let back = LoadOrder::build(&e.data, &parse_plugins_txt(&text), &e.ccc).unwrap();
    let names = |o: &LoadOrder| o.entries.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&back), names(&e.order));
}

#[test]
fn real_logs() {
    let Some(root) = std::env::var_os("OPENCK_LOD_TOOLS") else {
        eprintln!("SKIP: OPENCK_LOD_TOOLS не задана");
        return;
    };
    let root = std::path::PathBuf::from(root);
    for (tool, dir) in [
        (Tool::XLodGen, "xLODGen"),
        (Tool::TexGen, "DynDOLOD"),
        (Tool::DynDolod, "DynDOLOD"),
    ] {
        let Some(exe) = tool.find(&root.join(dir)) else {
            continue;
        };
        let Ok(b) = std::fs::read(tool.log(&exe).unwrap()) else {
            continue;
        };
        let r = log_result(tool, &String::from_utf8_lossy(&b));
        eprintln!(
            "{tool:?} {}: закончен {}, ошибок {} {:?}",
            exe.display(),
            r.complete,
            r.errors.len(),
            r.errors.first()
        );
        // The last TexGen run in this log was closed without generating.
        assert_eq!(r.complete, tool != Tool::TexGen, "{tool:?}");
    }
}
