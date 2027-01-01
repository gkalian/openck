//! FaceGeom against fresh CK 1.7.99 files (`-ExportFaceGenData:Dwarfsphere.esp`). The sample is
//! `2026-11-30-cli/facegen` in the `OPENCK_CK_SAMPLES` folder; without it the test is skipped.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_facegen::geom::Builder;
use openck_mesh::nif::Nif;
use openck_plugins::{GlobalId, LoadOrder, PluginSet};

#[test]
fn geom_like_fresh_ck() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let Some(dir) = openck_testdata::ck_sample("2026-11-30-cli") else { return };
    let dir = dir.join("facegen/Meshes/Actors/Character/FaceGenData/FaceGeom/Dwarfsphere.esp");
    let Ok(files) = std::fs::read_dir(&dir) else {
        eprintln!("SKIP: нет образца");
        return;
    };
    let root = data.parent().unwrap();
    let all = LoadOrder::build(&data, &[("Dwarfsphere.esp".into(), true)], &[]).unwrap();
    let order = all.with_masters_of("Dwarfsphere.esp").unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let me = (order.entries.len() - 1) as u32;
    let mut b = Builder::new(&set, &fs);
    let (mut n, mut exact, mut old, mut unnamed) = (0, 0, 0, 0);
    let mut diffs: BTreeMap<String, usize> = BTreeMap::new();
    for e in files {
        let p = e.unwrap().path();
        let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
        let id = GlobalId(me << 24 | u32::from_str_radix(&stem, 16).unwrap());
        let ck = std::fs::read(&p).unwrap();
        let ours = b.build(id).unwrap_or_else(|e| panic!("{stem}: {e}"));
        n += 1;
        exact += (ours.to_bytes() == ck) as usize;
        let arch = format!("meshes\\actors\\character\\facegendata\\facegeom\\dwarfsphere.esp\\{stem}.nif");
        old += (fs.read(&arch).unwrap().as_deref() == Some(&ck[..])) as usize;
        if ours.to_bytes() == ck {
            continue;
        }
        let ours = nameless(&ours);
        if ours.to_bytes() == ck {
            unnamed += 1;
            continue;
        }
        let f = Nif::parse(&ck).unwrap();
        let mut add = |k: String| *diffs.entry(k).or_default() += 1;
        if ours.header.block_types != f.header.block_types || ours.blocks.len() != f.blocks.len() {
            add(format!("блоки {} / {}", ours.blocks.len(), f.blocks.len()));
            continue;
        }
        if (&ours.header.author, &ours.header.process_script, &ours.header.export_script)
            != (&f.header.author, &f.header.process_script, &f.header.export_script)
        {
            add("поля экспорта".into());
        }
        for (x, y) in ours.blocks.iter().zip(&f.blocks) {
            if x.data == y.data {
                continue;
            }
            let at = x.data.iter().zip(&y.data).position(|(a, b)| a != b).unwrap_or(x.data.len().min(y.data.len()));
            let count = x.data.iter().zip(&y.data).filter(|(a, b)| a != b).count();
            add(format!("{} с {at}, байт {count}, длины {}", x.type_name, if x.data.len() == y.data.len() { "равны" } else { "разные" }));
        }
    }
    eprintln!("файлов {n}, байт в байт {exact}, байт в байт без имени корня {unnamed}, равны файлам из архива мода {old}");
    let mut v: Vec<_> = diffs.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.iter().take(20).for_each(|(k, c)| eprintln!("{c:5} {k}"));
    // Root without a name; Argonian female hair is a regular mesh, as in Bethesda files.
    assert_eq!((n, unnamed), (46, 46));
}

/// Our file as CK 1.7.99 writes it: a root without a name.
fn nameless(n: &Nif) -> Nif {
    let mut n = n.clone();
    n.header.strings.remove(0);
    n.header.max_string_length = n.header.strings.iter().map(Vec::len).max().unwrap() as u32;
    for x in &mut n.blocks {
        if x.type_name.ends_with("Node") || x.type_name.ends_with("TriShape") {
            let i = i32::from_le_bytes(x.data[..4].try_into().unwrap());
            x.data[..4].copy_from_slice(&(i - 1).to_le_bytes());
        }
    }
    n
}

/// The same by Ctrl+F4 in the object window (sample `2027-01-01-facetint`).
#[test]
fn geom_by_hotkey() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let Some(dir) = openck_testdata::ck_sample("2027-01-01-facetint") else { return };
    let dir = dir.join("Meshes/Actors/Character/FaceGenData/FaceGeom");
    let root = data.parent().unwrap();
    let Some(order) = LoadOrder::build(&data, &[("Dwarfsphere.esp".into(), true)], &[]).unwrap().with_masters_of("Dwarfsphere.esp").ok() else { return };
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let me = (order.entries.len() - 1) as u32;
    let mut b = Builder::new(&set, &fs);
    for (file, id) in [("Skyrim.esm/0001A6D5", 0x1A6D5), ("Skyrim.esm/0006C868", 0x6C868), ("Skyrim.esm/001092F5", 0x1092F5), ("OpenCK_ExtE.esp/00515F92", me << 24 | 0x515F92), ("OpenCK_ExtE.esp/0051B0A2", me << 24 | 0x51B0A2)] {
        let ck = std::fs::read(dir.join(format!("{file}.NIF"))).unwrap();
        let ours = nameless(&b.build(GlobalId(id)).unwrap());
        let f = Nif::parse(&ck).unwrap();
        assert_eq!((&ours.header.strings, ours.blocks.len()), (&f.header.strings, f.blocks.len()), "{file}");
        for (x, y) in ours.blocks.iter().zip(&f.blocks) {
            // The sample's plugin is a copy of the mod under a name of the same length.
            let same = String::from_utf8_lossy(&x.data).replace("Dwarfsphere.esp", "OpenCK_ExtE.esp") == String::from_utf8_lossy(&y.data);
            assert!(x.data == y.data || x.type_name == "BSShaderTextureSet" && same, "{file} {}", x.type_name);
        }
    }
}
