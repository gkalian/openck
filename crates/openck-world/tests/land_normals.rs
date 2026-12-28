//! A plugin's LAND normals against those computed from heights: which kernel the CK uses.
//!
//! The plugin comes from `OPENCK_LAND_PLUGIN` (by default legacyorsinium.esm: its landscape was made in the CK). In
//! Skyrim.esm the normals were apparently taken from a more precise source heightmap: even on flat ground they are
//! sometimes not (0, 0, 127), so vanilla is no good for finding the rule.

use std::collections::{BTreeMap, HashMap, HashSet};

use openck_world::land::format::*;
use openck_world::land::normals::{Kernel, normal_for};
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_world::{CellKind, World};

#[test]
fn normals_like_ck() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let target = std::env::var("OPENCK_LAND_PLUGIN").unwrap_or("legacyorsinium.esm".into());
    let Ok(order) = LoadOrder::build(&data, &names, &parse_ccc(&ccc))
        .unwrap()
        .with_masters_of(&target)
    else {
        eprintln!("SKIP: нет {target}");
        return;
    };
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.position(&target).unwrap();
    let world = World::build(&set).unwrap();
    // Cells with the plugin's LAND and their neighbours.
    let mut want = HashSet::new();
    let mut mine = Vec::new();
    for part in world.lands.values() {
        if part.plugin != p || part.deleted {
            continue;
        }
        if let Some(CellKind::Exterior { world: w, x, y }) =
            world.cells.get(&part.cell).map(|c| c.kind)
        {
            mine.push((w, x, y));
            for a in -1..=1 {
                for b in -1..=1 {
                    want.insert((w, x + a, y + b));
                }
            }
        }
    }
    let mut zs: HashMap<(GlobalId, i32, i32), Vec<f32>> = HashMap::new();
    let mut nm: HashMap<(GlobalId, i32, i32), Vec<[u8; 3]>> = HashMap::new();
    for &(w, x, y) in &want {
        let Some(c) = world.cell_at(w, x, y) else {
            continue;
        };
        let Some(l) = world.land_of(c) else { continue };
        let (_, rec) = set.winner(l).unwrap();
        let land = Land::decode(&rec.fields().unwrap());
        if let Some(h) = land.heights {
            zs.insert((w, x, y), h.zs());
        }
        if mine.contains(&(w, x, y))
            && let Some(n) = land.normals
        {
            nm.insert((w, x, y), n);
        }
    }
    // Height of point (r, c) of a cell or (past the edge) of its neighbour.
    let z_at = |w: GlobalId, x: i32, y: i32, r: i32, c: i32| -> Option<f32> {
        let (x, c) = if (0..=32).contains(&c) {
            (x, c)
        } else {
            (x + c.div_euclid(32), c.rem_euclid(32))
        };
        let (y, r) = if (0..=32).contains(&r) {
            (y, r)
        } else {
            (y + r.div_euclid(32), r.rem_euclid(32))
        };
        zs.get(&(w, x, y))
            .map(|v| v[r as usize * SIDE + c as usize])
    };
    let kernels = [
        ("центральные разности", Kernel::Central),
        ("Собель", Kernel::Sobel),
        ("4 треугольника", Kernel::Faces4),
        ("как CK", Kernel::Ck),
    ];
    let mut st: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    for (&(w, x, y), n) in &nm {
        if !zs.contains_key(&(w, x, y)) {
            continue;
        }
        for r in 0..SIDE as i32 {
            for c in 0..SIDE as i32 {
                let stored = n[(r * 33 + c) as usize].map(|b| b as i8);
                for (name, k) in kernels {
                    let got = normal_for(k, c, r, |dr, dc| z_at(w, x, y, r + dr, c + dc));
                    let e = st.entry(name).or_default();
                    e.2 += 1;
                    e.0 += (got == stored) as usize;
                    e.1 += got
                        .iter()
                        .zip(&stored)
                        .all(|(a, b)| (*a as i32 - *b as i32).abs() <= 1)
                        as usize;
                }
            }
        }
    }
    eprintln!("{target}: ячеек {}", nm.len());
    for (k, (ok, near, all)) in &st {
        let pc = |v: usize| 100.0 * v as f64 / (*all).max(1) as f64;
        eprintln!(
            "{k}: точно {:.1} %, ±1 {:.1} % из {all}",
            pc(*ok),
            pc(*near)
        );
    }
    if target == "legacyorsinium.esm" {
        // From the CK code (2026-12-02): 98.9 %; without the fast root for faces 98.8 %, with the old seam 98.4 %.
        let (ok, _, all) = st["как CK"];
        assert!(ok * 1000 >= all * 989, "{ok}/{all}");
    }
    // legacyorsinium (2026-11-30): 4 triangles 81.6 %, central differences 77.5 %, Sobel 75.1 %.
    if target == "legacyorsinium.esm" {
        let (ok, _, all) = st["4 треугольника"];
        assert!(ok * 100 >= all * 80, "{ok}/{all}");
    }
}
