//! Debugging: how the OBND of one plugin's records differs from ours, by kind of difference —
//! `cargo run --release -p openck-world --example obnd_diag -- <plugin> [type] [count]` with OPENCK_SKYRIM_DIR.
//! Without a type, a summary for all types; with one, also the first `count` differing records.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_world::bounds::{ERROR_MODEL, marker_model, FurnitureMarkers, obnd_ammo, obnd_furniture, obnd_of, obnd_weapon, scene_bounds};

/// Types whose models and markers give OBND (ASPC: the box the user sets, not a model).
const TYPES: &[&str] = &[
    "STAT", "MISC", "WEAP", "ARMO", "FURN", "ACTI", "CONT", "DOOR", "MSTT", "TREE", "FLOR", "BOOK", "ALCH", "INGR",
    "LIGH", "SLGM", "KEYM", "AMMO", "SCRL", "IDLM", "PROJ", "ARTO", "TACT", "ADDN", "EXPL", "GRAS", "HAZD", "SOUN",
    "TXST",
];

/// The kind of a difference between the CK's OBND and ours.
fn kind(ck: &[i16], ours: &[i16]) -> &'static str {
    let d = (0..6).map(|i| (ck[i] - ours[i]).abs()).max().unwrap_or(0);
    let ck_wider = (0..3).all(|i| ck[i] <= ours[i]) && (3..6).all(|i| ck[i] >= ours[i]);
    let ours_wider = (0..3).all(|i| ck[i] >= ours[i]) && (3..6).all(|i| ck[i] <= ours[i]);
    if d <= 1 {
        "±1"
    } else if ck_wider {
        "у CK шире"
    } else if ours_wider {
        "у нас шире"
    } else {
        "другое"
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let plugin = args.first().cloned().unwrap_or_else(|| "Skyrim.esm".into());
    let want = args.get(1).cloned();
    let count: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[(plugin.clone(), true)], &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.position(&plugin).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let mark = |m: &str| {
        let b = fs.read(&format!(r"meshes\furniture\furnituremarker{m}.nif")).unwrap().unwrap();
        scene_bounds(&openck_mesh::nif::scene::scene_from_root(&openck_mesh::nif::Nif::parse(&b).unwrap()).unwrap()).unwrap()
    };
    let marks = FurnitureMarkers { sit: mark("sit"), lay: mark("lay"), lean: mark("lean") };
    // Type → kind → count; "=" for matches.
    let mut sum: BTreeMap<String, BTreeMap<&str, usize>> = BTreeMap::new();
    // Model → distinct OBND of its records (the same model with different OBND: stale values).
    let mut per_model: BTreeMap<String, Vec<Vec<i16>>> = BTreeMap::new();
    let mut shown = 0;
    for r in set.plugins[p].plugin.records() {
        let sig = String::from_utf8_lossy(&r.sig().0).into_owned();
        if !TYPES.contains(&sig.as_str()) || want.as_ref().is_some_and(|w| *w != sig) {
            continue;
        }
        let Ok(f) = r.fields() else { continue };
        let Some(ob) = f.iter().find(|f| f.sig.0 == *b"OBND") else { continue };
        let ob: Vec<i16> = ob.data.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        if ob.iter().all(|v| *v == 0) {
            continue;
        }
        let tag = if sig == "ARMO" { *b"MOD2" } else { *b"MODL" };
        let own = f
            .iter()
            .find(|f| f.sig.0 == tag)
            .map(|m| String::from_utf8_lossy(m.data.strip_suffix(b"\0").unwrap_or(&m.data)).to_lowercase())
            .filter(|m| !m.is_empty());
        let light = f
            .iter()
            .find(|f| f.sig.0 == *b"DATA")
            .and_then(|d| d.data.get(12..16))
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        let path = match &own {
            Some(m) => format!(r"meshes\{m}"),
            None => match marker_model(&r.sig().0, light) {
                Some(m) => m.to_string(),
                None => continue,
            },
        };
        let model = path.clone();
        let b = match fs.read(&path) {
            Ok(Some(b)) => b,
            _ => match fs.read(ERROR_MODEL) {
                Ok(Some(b)) => b,
                _ => continue,
            },
        };
        let Ok(nif) = openck_mesh::nif::Nif::parse(&b) else { continue };
        let ours = match sig.as_str() {
            "FURN" => obnd_furniture(&nif, &marks),
            "WEAP" => obnd_weapon(&nif),
            "AMMO" => obnd_ammo(&nif),
            _ => obnd_of(&nif),
        };
        let Some(ours) = ours else { continue };
        let k = if ours[..] == ob[..] { "=" } else { kind(&ob, &ours) };
        *sum.entry(sig.clone()).or_default().entry(k).or_default() += 1;
        let seen = per_model.entry(format!("{sig} {model}")).or_default();
        if !seen.contains(&ob) {
            seen.push(ob.clone());
        }
        if k != "=" && want.is_some() && shown < count {
            shown += 1;
            println!("{:08X} {model}: CK {ob:?} мы {ours:?} — {k}", r.form_id().0);
        }
    }
    for (t, m) in &sum {
        let all: usize = m.values().sum();
        let multi = per_model.iter().filter(|(k, v)| k.starts_with(t.as_str()) && v.len() > 1).count();
        println!("{t}: {all} — {m:?}; моделей с разными OBND у записей: {multi}");
    }
}
