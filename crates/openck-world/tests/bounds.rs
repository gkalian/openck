//! OBND from the model against the OBND of plugin records.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_world::bounds::{ERROR_MODEL, FurnitureMarkers, marker_model, obnd_ammo, obnd_furniture, obnd_of, obnd_weapon, scene_bounds};

const TYPES: &[&str] = &[
    "STAT", "MISC", "WEAP", "ARMO", "FURN", "ACTI", "CONT", "DOOR", "MSTT", "TREE", "FLOR", "BOOK", "ALCH", "INGR",
    "LIGH", "SLGM", "KEYM", "AMMO", "SCRL", "IDLM", "PROJ", "ARTO", "TACT", "ADDN", "EXPL", "GRAS", "HAZD", "SOUN",
    "TXST",
];

/// Type → (matched, total, zero OBND) for one plugin's records; `rotated` counts models with rotated meshes.
/// `None` if the plugin is not in the data folder.
fn compare(plugin: &str, rotated: &mut (usize, usize)) -> Option<BTreeMap<String, (usize, usize, usize)>> {
    let data = openck_testdata::data_dir()?;
    if !data.join(plugin).exists() {
        return None;
    }
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[(plugin.to_string(), true)], &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.position(plugin).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    // The furniture marker models the CK puts at FURN markers.
    let mark = |m: &str| {
        let b = fs.read(&format!(r"meshes\furniture\furnituremarker{m}.nif")).unwrap().unwrap();
        scene_bounds(&openck_mesh::nif::scene::scene_from_root(&openck_mesh::nif::Nif::parse(&b).unwrap()).unwrap()).unwrap()
    };
    let marks = FurnitureMarkers { sit: mark("sit"), lay: mark("lay"), lean: mark("lean") };
    let mut stat: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for r in set.plugins[p].plugin.records() {
        let sig = String::from_utf8_lossy(&r.sig().0).into_owned();
        if !TYPES.contains(&sig.as_str()) {
            continue;
        }
        let Ok(f) = r.fields() else { continue };
        let Some(ob) = f.iter().find(|f| f.sig.0 == *b"OBND") else {
            continue;
        };
        let ob: Vec<i16> = ob.data.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        // For ARMO the "on the ground" model is MOD2.
        let want = if sig == "ARMO" { *b"MOD2" } else { *b"MODL" };
        let own = f
            .iter()
            .find(|f| f.sig.0 == want)
            .map(|m| String::from_utf8_lossy(m.data.strip_suffix(b"\0").unwrap_or(&m.data)).to_lowercase())
            .filter(|m| !m.is_empty());
        // No model of its own: the editor marker (LIGH picks it by the DATA flags).
        let light = f
            .iter()
            .find(|f| f.sig.0 == *b"DATA")
            .and_then(|d| d.data.get(12..16))
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        let path = match own {
            Some(m) => format!(r"meshes\{m}"),
            None => match marker_model(&r.sig().0, light) {
                Some(m) => m.to_string(),
                None => continue,
            },
        };
        // A model the CK cannot read is replaced with the error marker.
        let b = match fs.read(&path) {
            Ok(Some(b)) => b,
            _ => match fs.read(ERROR_MODEL) {
                Ok(Some(b)) => b,
                _ => continue,
            },
        };
        let Ok(nif) = openck_mesh::nif::Nif::parse(&b) else {
            continue;
        };
        let ours = match sig.as_str() {
            "FURN" => obnd_furniture(&nif, &marks),
            "WEAP" => obnd_weapon(&nif),
            "AMMO" => obnd_ammo(&nif),
            _ => obnd_of(&nif),
        };
        let Some(ours) = ours else { continue };
        let skew = openck_mesh::nif::scene::scene(&nif).is_ok_and(|sc| {
            sc.meshes.iter().any(|m| m.world.rotation.iter().flatten().any(|v| v.abs() > 0.05 && v.abs() < 0.95))
        });
        let e = stat.entry(sig).or_default();
        if ob.iter().all(|v| *v == 0) {
            e.2 += 1;
            continue;
        }
        e.1 += 1;
        if skew {
            rotated.1 += 1;
        }
        if ours[..] == ob[..] {
            e.0 += 1;
            if skew {
                rotated.0 += 1;
            }
        }
    }
    for (k, (ok, all, zero)) in &stat {
        eprintln!("{plugin} {k}: {ok}/{all} ({:.0} %), нулевых OBND {zero}", 100.0 * *ok as f64 / (*all).max(1) as f64);
    }
    Some(stat)
}

/// Skyrim.esm: the CK does not recompute set OBND, so many values are older than their models (2026-12-08).
#[test]
fn obnd_like_ck() {
    let mut rotated = (0usize, 0usize);
    let Some(stat) = compare("Skyrim.esm", &mut rotated) else {
        return;
    };
    // NIF matrix element order: row-major gives 94 of 930, column-major would give 46 (2026-11-30).
    eprintln!("с повёрнутыми мешами: {}/{}", rotated.0, rotated.1);
    let at_least = |t: &str, pct: usize| {
        let (ok, all, _) = stat[t];
        assert!(ok * 100 >= all * pct, "{t}: {ok}/{all}");
    };
    // The root's own transform is not applied (87 % → 92 %); the scale applies to the translation too (→ 93 %).
    at_least("STAT", 93);
    at_least("WEAP", 60);
    at_least("CONT", 97);
    at_least("FURN", 25);
    // Without the quiver (6 → 15 of 22).
    at_least("AMMO", 60);
    // Editor markers for forms without a model of their own.
    at_least("IDLM", 100);
    at_least("LIGH", 99);
    at_least("TXST", 97);
    at_least("SOUN", 90);
    at_least("ADDN", 100);
    at_least("SCRL", 100);
}

/// A recent mod (Dwarfsphere, if present): its OBND were computed by the CK for the current models, so nearly all
/// match. FURN is left out: entry points come from animation data.
#[test]
fn obnd_like_ck_fresh_mod() {
    let mut rotated = (0usize, 0usize);
    let Some(stat) = compare("Dwarfsphere.esp", &mut rotated) else {
        return;
    };
    let (ok, all) = stat
        .iter()
        .filter(|(k, _)| k.as_str() != "FURN")
        .fold((0, 0), |(a, b), (_, (ok, all, _))| (a + ok, b + all));
    eprintln!("Dwarfsphere без FURN: {ok}/{all}");
    assert!(ok * 100 >= all * 98, "Dwarfsphere: {ok}/{all}");
}

/// What the CK recomputes and when it gives up (from the CK code, 2026-12-08).
#[test]
fn recompute_rule() {
    use openck_world::bounds::{ck_recomputes, obnd_from};
    assert!(ck_recomputes(&[i16::MIN, 0, 0, 5, 5, 5]));
    assert!(ck_recomputes(&[0; 6]));
    // Degenerate but not zero: kept.
    assert!(!ck_recomputes(&[3, 3, 3, 3, 3, 3]));
    assert!(!ck_recomputes(&[-1, -2, -3, 4, 5, 6]));
    assert_eq!(obnd_from([-1.9, 0.5, -32768.0], [2.9, 3.0, 32767.0]), Some([-1, 0, -32768, 2, 3, 32767]));
    // Past the limits the CK keeps the old OBND.
    assert_eq!(obnd_from([0.0; 3], [32767.5, 0.0, 0.0]), None);
}
