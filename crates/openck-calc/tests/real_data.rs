//! Computations against finished records of the set.

use std::collections::{BTreeMap, HashMap};

use openck_calc::{cost, leveled, modt, npc};
use openck_data::DataFs;
use openck_mesh::nif::Nif;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn load() -> Option<(PluginSet, DataFs)> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = ["Dwarfsphere.esp", "legacyorsinium.esm"]
        .iter()
        .filter(|n| data.join(n).is_file())
        .map(|n| (n.to_string(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    Some((set, fs))
}

#[test]
fn stats_cost_leveled() {
    let Some((set, _)) = load() else { return };
    let settings = npc::Settings::from_set(&set).unwrap();
    assert_eq!(settings, npc::Settings::default());
    let mut t: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    for (p, l) in set.plugins.iter().enumerate() {
        let name = &l.entry.name;
        let mut count = |what: &str, ok: bool| {
            for key in [format!("{what} всего"), format!("{what} {name}")] {
                let e = t.entry(key).or_default();
                e[0] += ok as usize;
                e[1] += 1;
            }
        };
        for r in l.plugin.records() {
            match &r.sig().0 {
                b"NPC_" => {
                    let (Ok(Some(i)), Ok(have)) = (npc::input(&set, p, r), npc::stored(r)) else {
                        continue;
                    };
                    let want = npc::compute(&i, &settings);
                    // Four records of Dawnguard were not saved again after their class was edited: they are of an older format.
                    if r.header.form_version >= 44 {
                        count("NPC нынешнего формата", want == have);
                    }
                    if want != have {
                        eprintln!("{name} {}: {i:?}\n  хранится {have:?}\n  расчёт {want:?}", r.form_id());
                    }
                    count("NPC навыки", want.skills == have.skills);
                    count("NPC здоровье", want.health == have.health);
                    count("NPC магия", want.magicka == have.magicka);
                    count("NPC выносливость", want.stamina == have.stamina);
                }
                b"SPEL" | b"SCRL" | b"ENCH" | b"ALCH" | b"INGR" => {
                    if let Ok(Some(c)) = cost::record_cost(&set, p, r) {
                        count(&format!("стоимость {}", r.sig()), c.stored == c.computed);
                    }
                }
                b"LVLI" | b"LVLN" | b"LVSP" => count("LVLO", leveled::is_sorted(r).unwrap()),
                _ => {}
            }
        }
    }
    for (k, [ok, n]) in &t {
        eprintln!("{k}: {ok} из {n} ({:.1} %)", *ok as f64 * 100.0 / *n as f64);
    }
    let whole = openck_testdata::whole_set();
    // The rest are records the CK did not recompute after an MGEF, race or class edit.
    for (what, min) in [
        ("LVLO", 100),
        ("NPC нынешнего формата", 100),
        ("NPC навыки", 100),
        ("NPC здоровье", 99),
        ("NPC магия", 100),
        ("NPC выносливость", 99),
        ("стоимость SPEL", 92),
        // Curios has many of them, the other mods outweigh it.
        ("стоимость INGR", if whole { 91 } else { 0 }),
    ] {
        let [ok, n] = t[&format!("{what} всего")];
        assert!(ok * 100 >= n * min, "{what}: {ok} из {n}");
    }
    for k in ["стоимость SPEL Dwarfsphere.esp", "стоимость ALCH Dwarfsphere.esp", "стоимость INGR Dwarfsphere.esp"] {
        if let Some([ok, n]) = t.get(k) {
            assert_eq!(ok, n, "{k}");
        }
    }
}

/// Actors made in the CK 1.7.99 (`2026-12-31-edits`): Nords of three classes at levels 30, 46 and 50, skills at the cap.
#[test]
fn actors_made_in_the_ck() {
    let (Some(data), Some(dir)) = (openck_testdata::data_dir(), openck_testdata::ck_sample("2026-12-31-edits")) else { return };
    let mine = "EnchArmorResistShockBase.esp";
    if !data.join(mine).is_file() {
        return;
    }
    let mut order = LoadOrder::build(&data, &[(mine.to_string(), true)], &[]).unwrap();
    order.entries.retain(|e| e.name.eq_ignore_ascii_case("Skyrim.esm") || e.name == mine);
    let set = PluginSet::load_files(&order, |n| if n == mine { dir.join("npc-stats.esp") } else { data.join(n) }).unwrap();
    let p = set.position(mine).unwrap();
    let settings = npc::Settings::from_set(&set).unwrap();
    let (mut n, mut full) = (0, 0);
    for r in set.plugins[p].plugin.records().into_iter().filter(|r| r.sig().0 == *b"NPC_") {
        let Some(i) = npc::input(&set, p, r).unwrap() else { continue };
        let have = npc::stored(r).unwrap();
        assert_eq!(npc::compute(&i, &settings), have, "{} {i:?}", r.form_id());
        n += 1;
        full += have.skills.iter().filter(|x| **x == 100).count();
    }
    assert_eq!((n, full), (8, 9));
}

#[test]
fn modt_of_models() {
    let Some((set, fs)) = load() else { return };
    let mut cache: HashMap<String, Option<modt::Modt>> = HashMap::new();
    let mut t: BTreeMap<String, [usize; 4]> = BTreeMap::new();
    let (mut filled, mut filled_same) = (0, 0);
    for l in &set.plugins {
        for r in l.plugin.records() {
            if r.header.form_version < 40 || openck_esp::is_nested_type(r.sig()) {
                continue;
            }
            let Ok(fields) = r.fields() else { continue };
            for w in fields.windows(2) {
                if w[0].sig.0 != *b"MODL" || w[1].sig.0 != *b"MODT" {
                    continue;
                }
                let Some(have) = modt::Modt::decode(&w[1].data) else { continue };
                assert_eq!(have.encode(), w[1].data[..], "{}", r.form_id());
                let path = String::from_utf8_lossy(&w[0].data);
                let path = format!("meshes\\{}", path.trim_end_matches('\0').to_lowercase());
                let want = cache.entry(path.clone()).or_insert_with(|| {
                    let b = fs.read(&path).ok()??;
                    Some(modt::Modt::of_nif(&Nif::parse(&b).ok()?))
                });
                let Some(want) = want else { continue };
                for key in [format!("{} {}", l.entry.name, r.sig()), "всего".into()] {
                    let e = t.entry(key).or_default();
                    e[0] += 1;
                    e[1] += (want.encode() == w[1].data[..]) as usize;
                    e[2] += want.same_set(&have) as usize;
                    e[3] += (want.textures.len() >= have.textures.len()) as usize;
                }
                if !have.textures.is_empty() {
                    filled += 1;
                    filled_same += want.same_set(&have) as usize;
                }
            }
        }
    }
    for (k, v) in &t {
        eprintln!("{k}: всего {}, байт в байт {}, тот же состав {}, не меньше {}", v[0], v[1], v[2], v[3]);
    }
    eprintln!("заполненных {filled}, тот же состав {filled_same}");
    assert!(filled_same * 100 >= filled * 92);
}
