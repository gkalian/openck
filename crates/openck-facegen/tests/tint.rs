//! FaceTint of the test set: our images against CK and Bethesda files.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_mesh::dds::Dds;
use openck_facegen::Generator;
use openck_facegen::check::{self, File};
use openck_facegen::tint::{Baker, difference, is_raw, layers, to_dds};
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};

fn load() -> Option<(PluginSet, DataFs)> {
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
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    Some((PluginSet::load(&data, &order).unwrap(), fs))
}

#[test]
fn bake_all() {
    let Some((mut set, fs)) = load() else { return };
    let mut ids: Vec<GlobalId> = set.forms().collect();
    ids.sort();
    let t = std::time::Instant::now();
    let mut baking = std::time::Duration::ZERO;
    // Per plugin: block average color difference → how many files.
    let mut st: BTreeMap<(String, &str), usize> = BTreeMap::new();
    let (mut exact, mut raw, mut pixels, mut pixels_same) = (0, 0, 0usize, 0usize);
    let mut far = Vec::new();
    let mut sample = None;
    {
        let mut baker = Baker::new(&set, &fs);
        for &id in &ids {
            let Some((_, r)) = set.winner(id) else {
                continue;
            };
            if r.sig().0 != *b"NPC_" {
                continue;
            }
            let path = check::path_of(&set, id, File::Tint).unwrap();
            let Some(b) = fs.read(&path).unwrap() else {
                continue;
            };
            let plugin = path.rsplit('/').nth(1).unwrap().to_string();
            let t = std::time::Instant::now();
            let ours = baker.bake(id).unwrap_or_else(|e| panic!("{path}: {e}"));
            baking += t.elapsed();
            let dds = Dds::parse(&b).unwrap();
            let file = dds.decode(&b, 0, 0).unwrap();
            if is_raw(&dds) {
                raw += 1;
                let bytes = to_dds(&ours);
                assert_eq!(bytes[..128], b[..128], "{path}: заголовок");
                exact += (bytes == b) as usize;
                let pairs = ours
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(file.rgba.as_chunks::<4>().0);
                pixels += (ours.width * ours.height) as usize;
                pixels_same += pairs.filter(|(x, y)| x == y).count();
            }
            let d = difference(&ours, &file).unwrap();
            let k = match d {
                d if d <= 4.0 => "≤ 04",
                d if d <= 8.0 => "≤ 08",
                d if d <= 16.0 => "≤ 16",
                d if d <= 24.0 => "≤ 24",
                _ => {
                    far.push(format!("{path} {d:.0}"));
                    "> 24"
                }
            };
            if k == "≤ 04" && plugin == "dwarfsphere.esp" {
                sample.get_or_insert(id);
            }
            *st.entry((plugin, k)).or_default() += 1;
        }
    }
    // Both files of one NPC.
    let id = sample.unwrap();
    let files = Generator::new(&set, &fs).files(id).unwrap();
    assert!(files.iter().all(|f| fs.exists(&f.0) && !f.1.is_empty()));
    eprintln!("всего {:?}, из них запекание {baking:?}", t.elapsed());
    eprintln!("несжатых {raw}, байт в байт {exact}, пикселей равно {pixels_same} из {pixels}");
    for ((p, k), n) in &st {
        eprintln!("{p:28} {k} {n}");
    }
    eprintln!("далеко {}: {far:#?}", far.len());

    let total: usize = st.values().sum();
    assert!(total > if openck_testdata::whole_set() { 3300 } else { 3000 }, "{total}");
    // The FaceTint of ccBGSSSE001_MiscMarkarthFishingStudent was not rebuilt: it lacks the dirt layer from the record.
    assert_eq!(far.len(), 1);
    assert_eq!((raw, exact), (46, 12));
    assert!(pixels_same * 1000 > pixels * 991);

    // An injected edit: a different skin color.
    assert_eq!(Baker::new(&set, &fs).mismatch(id).unwrap(), None);
    let skin = layers(&set, id).unwrap()[0].index;
    let p = *set.chain(id).last().unwrap();
    let path = set.plugins[p].index.by_id[&set.to_local(p, id).unwrap()];
    let rec = set.plugins[p].plugin.record_at_mut(&path).unwrap();
    let mut f = rec.fields().unwrap();
    f.retain(|x| !x.sig.0.starts_with(b"TI"));
    let field = |sig, data: &[u8]| openck_esp::Field::new(openck_esp::Sig(sig), data.to_vec());
    f.push(field(*b"TINI", &skin.to_le_bytes()));
    f.push(field(*b"TINC", &[255, 0, 0, 0]));
    f.push(field(*b"TINV", &100u32.to_le_bytes()));
    rec.set_fields(f);
    let d = Baker::new(&set, &fs).mismatch(id).unwrap();
    eprintln!("подброшено: {d:?}");
    assert!(d.is_some());
}

/// Uncompressed FaceTints by another author (the Staff of Shalidor mod, mods folder from `OPENCK_MODS_DIR`): NPCs
/// without layers.
#[test]
fn shalidor() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let Some(mods) = std::env::var_os("OPENCK_MODS_DIR") else {
        eprintln!("SKIP: нет OPENCK_MODS_DIR");
        return;
    };
    let dir = std::path::Path::new(&mods).join("Staff of Shalidor");
    let name = "Haem Projects Shalidor.esp";
    if !dir.join(name).is_file() {
        eprintln!("SKIP: нет {}", dir.display());
        return;
    }
    let root = data.parent().unwrap();
    let layers = [data.clone(), dir.clone()];
    let order = LoadOrder::build_layers(&layers, &[(name.to_string(), true)], &[]).unwrap();
    let place = |n: &str| openck_plugins::find_file(&layers, n).unwrap();
    let set = PluginSet::load_files(&order, place).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let bsa = openck_data::bsa::Archive::open(dir.join("Haem Projects Shalidor - Textures.bsa")).unwrap();
    let p = set.position(name).unwrap();
    let mut baker = Baker::new(&set, &fs);
    let mut n = 0;
    for r in set.plugins[p].plugin.records().iter().filter(|r| r.sig().0 == *b"NPC_") {
        let id = set.to_global(p, r.form_id());
        let path = check::path_of(&set, id, File::Tint).unwrap().replace('/', "\\");
        let Some(i) = bsa.find(&path) else { continue };
        assert!(to_dds(&baker.bake(id).unwrap()) == bsa.read(i).unwrap(), "{path}");
        n += 1;
    }
    assert_eq!(n, 2);
}

/// QNAM of the game's NPCs against the rule of «Update NPC Body Tint Colors».
#[test]
fn body_tints() {
    let Some((set, _)) = load() else { return };
    let mut st: BTreeMap<(String, &str), usize> = BTreeMap::new();
    let mut odd = Vec::new();
    for id in set.forms() {
        let Some((p, r)) = set.winner(id).filter(|(_, r)| r.sig().0 == *b"NPC_") else { continue };
        let f = r.fields().unwrap();
        let get = |s: &[u8; 4]| f.iter().find(|x| x.sig.0 == *s).map(|x| &x.data);
        let Some(q) = get(b"QNAM").filter(|q| q.len() >= 12) else { continue };
        let theirs = [0, 4, 8].map(|k| f32::from_le_bytes(q[k..k + 4].try_into().unwrap()));
        // Traits of a template: the CK leaves the colour be.
        let traits = get(b"ACBS").and_then(|b| b.get(18..20)).is_some_and(|b| b[0] & 1 != 0) && get(b"TPLT").is_some();
        let Ok(ours) = openck_facegen::tint::body_tint(&set, id) else { continue };
        let far = (0..3).map(|k| (theirs[k] - ours[k]).abs() * 255.0).fold(0.0, f32::max);
        let kind = if traits { "по шаблону" } else if far < 0.01 { "точно" } else if far < 1.5 { "до 1" } else { "иначе" };
        *st.entry((set.plugins[p].entry.name.clone(), kind)).or_default() += 1;
        if kind == "иначе" && odd.len() < 12 {
            odd.push(format!("{id}: {:?} у нас {:?}", theirs.map(|v| v * 255.0), ours.map(|v| v * 255.0)));
        }
    }
    eprintln!("{st:?}\n{}", odd.join("\n"));
    let n = |k| st.get(&("Skyrim.esm".to_string(), k)).copied().unwrap_or(0);
    assert!(n("точно") > 2700 && n("иначе") == 0);
}

/// FaceTints fresh from the CK (sample `2027-01-01-facetint`, not compressed): five NPCs, four of them with half
/// transparent war paint over the game's uncompressed masks. One of them is the same byte for byte, in the others 402
/// bytes of 4 million differ by one; the reason is not known.
#[test]
fn fresh_ck() {
    let Some(dir) = openck_testdata::ck_sample("2027-01-01-facetint") else { return };
    let Some((set, fs)) = load() else { return };
    let dir = dir.join("Textures/Actors/Character/FaceGenData/FaceTint");
    let mut baker = Baker::new(&set, &fs);
    for (plugin, folder, form) in [("Skyrim.esm", "Skyrim.esm", 0x1A6D5u32), ("Skyrim.esm", "Skyrim.esm", 0x6C868), ("Skyrim.esm", "Skyrim.esm", 0x1092F5), ("Dwarfsphere.esp", "OpenCK_ExtE.esp", 0x515F92), ("Dwarfsphere.esp", "OpenCK_ExtE.esp", 0x51B0A2)] {
        let Some(p) = set.plugins.iter().position(|l| l.entry.name.eq_ignore_ascii_case(plugin)) else { continue };
        let own = set.plugins[p].plugin.masters().len() as u32;
        let id = set.to_global(p, openck_esp::FormId(own << 24 | form));
        let ck = std::fs::read(dir.join(folder).join(format!("{form:08X}.dds"))).unwrap();
        let ours = to_dds(&baker.bake(id).unwrap());
        assert_eq!((ours.len(), &ours[..128]), (ck.len(), &ck[..128]));
        let other = ours.iter().zip(&ck).filter(|(a, b)| a != b).count();
        assert!(ours.iter().zip(&ck).all(|(a, b)| a.abs_diff(*b) <= 1), "{form:08X}");
        assert!(other <= if form == 0x515F92 { 0 } else { 360 }, "{form:08X}: {other}");
    }
}
