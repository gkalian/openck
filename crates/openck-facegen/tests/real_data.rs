//! FaceGen of the test set: TRI byte-exact, head composition against FaceGeom, checks.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_facegen::check::{self, File, GeomInfo, Kind};
use openck_facegen::head::*;
use openck_facegen::morph::{Parts, weights};
use openck_facegen::tri::Tri;
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};

/// The whole set and the CC mods that have FaceGen.
fn order() -> Option<(LoadOrder, std::path::PathBuf)> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let mut list = openck_testdata::PLUGINS.to_vec();
    list.extend(["ccBGSSSE001-Fish.esm", "ccBGSSSE025-AdvDSGS.esm"]);
    let names: Vec<(String, bool)> = openck_testdata::existing(&list)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    Some((order, data))
}

fn files(order: &LoadOrder, data: &std::path::Path) -> DataFs {
    DataFs::for_game(data.parent().unwrap(), order).unwrap().0
}

#[test]
fn tri_round_trip() {
    let Some((order, data)) = order() else { return };
    let fs = files(&order, &data);
    let (mut n, mut morphs, mut modifiers) = (0, 0, 0);
    for p in fs.paths().filter(|p| p.ends_with(b".tri")) {
        let path = String::from_utf8_lossy(p);
        let b = fs.read(&path).unwrap().unwrap();
        let t = Tri::decode(&b).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(t.encode().unwrap() == b, "{path}");
        n += 1;
        morphs += t.morphs.len();
        modifiers += t.modifiers.len();
        let nv = t.vertices.len() as u32;
        let inside = |v: &u32| *v < nv;
        assert!(t.triangles.iter().flatten().all(inside), "{path}");
        assert!(
            t.modifiers.iter().flat_map(|m| &m.vertices).all(inside),
            "{path}"
        );
        assert!(t.vertices.iter().flatten().all(|v| v.is_finite()), "{path}");
        for m in &t.morphs {
            assert!(m.scale.is_finite() && m.name.0.ends_with(&[0]), "{path}");
        }
    }
    eprintln!("TRI: {n} байт в байт, морфов {morphs}, modifier {modifiers}");
    assert!(n > 500);
}

fn edid(set: &PluginSet, id: Option<GlobalId>) -> String {
    id.and_then(|g| set.winner(g))
        .and_then(|(p, r)| NpcHead::read(set, p, r).ok())
        .map(|n| n.edid)
        .unwrap_or_default()
}

/// The enum variant name, for the summary.
fn variant(k: &impl std::fmt::Debug) -> String {
    let s = format!("{k:?}");
    s.split([' ', '(', '{']).next().unwrap().to_string()
}

#[test]
fn heads_and_checks() {
    let Some((order, data)) = order() else { return };
    let mut set = PluginSet::load(&data, &order).unwrap();
    let fs = files(&order, &data);
    // The composition of each head against its file.
    let (mut same, mut other, mut missing, mut needless) = (0, 0, 0, 0);
    for id in set.forms() {
        let Some((p, r)) = set.winner(id) else {
            continue; // master index beyond MAST
        };
        if r.sig().0 != *b"NPC_" {
            continue;
        }
        let npc = NpcHead::read(&set, p, r).unwrap();
        let race = npc
            .race
            .and_then(|x| RaceHead::load(&set, x))
            .unwrap_or_default();
        let head = head_of(&set, &npc, &race);
        let path = check::path_of(&set, id, File::Geom).unwrap();
        match (npc.needs_facegen(&race, &head), fs.read(&path).unwrap()) {
            (true, Some(b)) if GeomInfo::read(&b).unwrap().shapes == head.shape_names() => {
                same += 1;
            }
            (true, Some(_)) => other += 1,
            (true, None) => missing += 1,
            (false, Some(_)) => needless += 1,
            (false, None) => {}
        }
    }
    eprintln!(
        "головы: состав совпал {same}, другой {other}, нет файла {missing}, без нужды {needless}"
    );
    let whole = openck_testdata::whole_set();
    assert!(same > if whole { 3300 } else { 3000 } && other <= 2, "{same} {other}");
    assert_eq!(needless, 0);

    let t = std::time::Instant::now();
    let problems = check::check(&set, &fs, None);
    eprintln!("проверка {:?}", t.elapsed());
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    for p in &problems {
        let n = st.entry(variant(&p.kind)).or_default();
        *n += 1;
        if *n <= 12 {
            eprintln!("   {:?} {} {:?}", p.npc, edid(&set, p.npc), p.kind);
        }
    }
    eprintln!("{st:#?}");

    // Skyrim.esm and the DLC have only two extra files without NPCs; the rest are Legacy of Orsinium, duplicate
    // Fish files in the .esp folder and one NPC with two hairstyles (2026-11-30).
    let count = |k: &str| st.get(k).copied().unwrap_or(0);
    if whole {
        assert_eq!(count("Missing"), 16);
        assert_eq!(count("Parts"), 2);
        assert_eq!(count("Vertices"), 1);
    }
    for k in ["NotRegenerated", "TintPath", "PartMissing", "Unreadable"] {
        assert_eq!(count(k), 0, "{k}");
    }

    // An injected edit: head parts removed from a Dwarfsphere NPC.
    let Some(pi) = set.position("Dwarfsphere.esp") else { return };
    let before = check::check(&set, &fs, Some(pi));
    let victim = set
        .forms()
        .filter(|g| {
            let Some((p, r)) = set.winner(*g) else {
                return false;
            };
            p == pi
                && r.sig().0 == *b"NPC_"
                && NpcHead::read(&set, p, r).unwrap().parts.len() > 2
                && fs.exists(&check::path_of(&set, *g, File::Geom).unwrap())
        })
        .min()
        .unwrap();
    let path = set.plugins[pi].index.by_id[&set.to_local(pi, victim).unwrap()];
    let rec = set.plugins[pi].plugin.record_at_mut(&path).unwrap();
    let mut f = rec.fields().unwrap();
    f.retain(|x| x.sig.0 != *b"PNAM");
    rec.set_fields(f);
    let after = check::check(&set, &fs, Some(pi));
    let new: Vec<_> = after.iter().filter(|p| !before.contains(p)).collect();
    eprintln!("подброшено: {new:?}");
    assert!(!new.is_empty() && new.iter().all(|p| p.npc == Some(victim)));
    assert!(matches!(&new[0].kind, Kind::Parts { extra, .. } if !extra.is_empty()));

    // An Orsinium override changes face morphs, while the FaceGen stayed in the game archives.
    let Some(pi) = set.position("legacyorsinium.esm") else { return };
    let victim = GlobalId(0x13B79); // Burguk
    let path = set.plugins[pi].index.by_id[&set.to_local(pi, victim).unwrap()];
    let rec = set.plugins[pi].plugin.record_at_mut(&path).unwrap();
    let mut f = rec.fields().unwrap();
    let nam9 = f.iter_mut().find(|x| x.sig.0 == *b"NAM9").unwrap();
    let mut d = nam9.data.to_vec();
    d[..4].copy_from_slice(&0.75f32.to_le_bytes());
    nam9.data = d.into();
    rec.set_fields(f);
    let found = check::check(&set, &fs, Some(pi));
    let sources: Vec<_> = found
        .iter()
        .filter(|p| p.npc == Some(victim))
        .filter_map(|p| match &p.kind {
            Kind::NotRegenerated { source, .. } => Some(&source[..]),
            _ => None,
        })
        .collect();
    eprintln!("подброшено: не пересобран, файлы из {sources:?}");
    assert_eq!(sources, ["Skyrim - Textures0.bsa", "Skyrim - Meshes0.bsa"]);
    assert!(
        found
            .iter()
            .any(|p| p.npc == Some(victim) && matches!(p.kind, Kind::Vertices { .. }))
    );
}

/// Vertices of all parts of all heads: the f32 bits are the same as the CK's.
#[test]
fn morphs_bit_exact() {
    let Some((order, data)) = order() else { return };
    let set = PluginSet::load(&data, &order).unwrap();
    let fs = files(&order, &data);
    let mut parts = Parts::new(&fs);
    let (mut exact, mut near, mut vertices) = (0, 0, 0usize);
    let mut bad: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut near_list: BTreeMap<String, usize> = BTreeMap::new();
    let mut not_one = 0;
    for id in set.forms() {
        let Some((p, r)) = set.winner(id) else {
            continue;
        };
        if r.sig().0 != *b"NPC_" {
            continue;
        }
        let npc = NpcHead::read(&set, p, r).unwrap();
        let Some(race) = npc.race.and_then(|x| RaceHead::load(&set, x)) else {
            continue;
        };
        let Some(b) = fs
            .read(&check::path_of(&set, id, File::Geom).unwrap())
            .unwrap()
        else {
            continue;
        };
        let file = GeomInfo::read(&b).unwrap().vertices;
        let w = weights(&set, p, r).unwrap();
        for h in head_of(&set, &npc, &race).parts {
            let Some(v) = file.get(&h.edid) else { continue };
            let Some(want) = parts.vertices(&h, &w) else {
                not_one += 1;
                continue;
            };
            let bits = |v: &[[f32; 3]]| v.iter().flatten().map(|x| x + 0.0).collect::<Vec<f32>>();
            let (a, b) = (bits(v), bits(&want));
            vertices += v.len();
            if a == b {
                exact += 1;
            } else if a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4) {
                near += 1;
                *near_list
                    .entry(format!("{} {}", h.edid, w.len()))
                    .or_default() += 1;
            } else {
                bad.entry(npc.edid.clone()).or_default().push(h.edid);
            }
        }
    }
    eprintln!(
        "части: биты равны {exact}, до 1e-4 {near}, иначе {bad:?}; вершин {vertices}; не один меш {not_one}"
    );
    eprintln!("{:?}", near_list.iter().take(15).collect::<Vec<_>>());
    let whole = openck_testdata::whole_set();
    assert!(exact > if whole { 21_700 } else { 20_000 }, "{exact}");
    // The one other head is of Legacy of Orsinium.
    assert_eq!(bad.keys().collect::<Vec<_>>(), if whole { vec!["LO_LB01GuardYorrik"] } else { vec![] });
}

#[test]
fn head_parts() {
    let Some((order, data)) = order() else { return };
    let set = PluginSet::load(&data, &order).unwrap();
    let fs = files(&order, &data);
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    let mut n = 0;
    let mut ids: Vec<GlobalId> = set.forms().collect();
    ids.sort();
    for id in ids {
        let Some(h) = HeadPart::load(&set, id) else {
            continue;
        };
        n += 1;
        for k in check::check_part(&fs, &h) {
            *st.entry(variant(&k)).or_default() += 1;
            eprintln!("   {id} {} {k:?}", h.edid);
        }
    }
    eprintln!("HDPT {n}: {st:?}");
    assert!(n > 800);
}
