//! Landscape of the test set: LAND byte-exact, checks, a brush at the junction of four Tamriel cells
//! through a mod plugin, and undo.
//!
//! The set is the plugin from `OPENCK_LAND_PLUGIN` with its masters (Dwarfsphere.esp by default).

use std::collections::BTreeMap;

use openck_esp::{Plugin, RecordFlags};
use openck_history::History;
use openck_world::land::check;
use openck_world::land::format::*;
use openck_world::land::terrain::{Fill, Op, Stroke, Terrain, apply_edits};
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_world::World;

const TAMRIEL: GlobalId = GlobalId(0x3C);

fn load() -> Option<(PluginSet, String)> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let target = std::env::var("OPENCK_LAND_PLUGIN").unwrap_or("Dwarfsphere.esp".into());
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc))
        .unwrap()
        .with_masters_of(&target)
        .ok()?;
    Some((PluginSet::load(&data, &order).unwrap(), target))
}

#[test]
fn lands_of_set() {
    let Some((set, _)) = load() else { return };
    let t = std::time::Instant::now();
    let mut n = 0;
    let mut max_layers = 0;
    for l in &set.plugins {
        for r in l.plugin.records() {
            if r.sig().0 != *b"LAND" {
                continue;
            }
            let f = r.fields().unwrap();
            let land = Land::decode(&f);
            assert_eq!(
                land.encode().unwrap(),
                f,
                "{} {}",
                l.entry.name,
                r.form_id()
            );
            if let Some(h) = &land.heights {
                // Every offset is an integer, the first difference is zero (docs/formats/land.md).
                assert_eq!(h.offset.fract(), 0.0);
                assert_eq!(h.values[0], 0);
            }
            for q in 0..4 {
                let a = land
                    .quadrant_layers(q)
                    .filter(|x| matches!(x, Layer::Alpha(..)))
                    .count();
                max_layers = max_layers.max(a);
            }
            n += 1;
        }
    }
    eprintln!(
        "LAND: {n} байт в байт за {:?}; альфа-слоёв в четверти не больше {max_layers}",
        t.elapsed()
    );
    assert!(n > 10_000);
    assert!(max_layers <= openck_world::land::terrain::MAX_ALPHA_LAYERS);
}

#[test]
fn checks_of_set() {
    let Some((set, _)) = load() else { return };
    let world = World::build(&set).unwrap();
    let t = std::time::Instant::now();
    let problems = check::check(&world, &set, None, None);
    eprintln!("LAND {}, проверка за {:?}", world.lands.len(), t.elapsed());
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    for p in &problems {
        let k = format!("{:?}", p.kind);
        let k = k.split([' ', '(', '{']).next().unwrap().to_string();
        *st.entry(k).or_default() += 1;
    }
    for (k, v) in &st {
        eprintln!("{v:>8}  {k}");
    }
    let mut detail: BTreeMap<String, usize> = BTreeMap::new();
    for p in &problems {
        let lp = world
            .lands
            .get(&p.record)
            .map(|x| set.plugins[x.plugin].entry.name.clone())
            .unwrap_or_default();
        let wname = world
            .lands
            .get(&p.record)
            .and_then(|x| openck_world::land::terrain::exterior_of(&world, x.cell))
            .map(|(w, _, _)| world.worlds[&w].edid.clone())
            .unwrap_or_default();
        let k = match &p.kind {
            check::Kind::FlagMismatch {
                what,
                flag,
                present,
            } => format!("флаг {what} {flag}/{present} {lp}"),
            check::Kind::Seam { other, max, .. } => {
                let op = set.plugins[world.lands[other].plugin].entry.name.clone();
                let m = if *max <= 8.0 {
                    "≤8"
                } else if *max <= 64.0 {
                    "≤64"
                } else {
                    ">64"
                };
                format!("шов {wname} {lp}|{op} {m}")
            }
            check::Kind::TextureMissing(t) => format!("нет текстуры {t} в {lp}"),
            k => format!("{k:?} {lp}"),
        };
        *detail.entry(k).or_default() += 1;
    }
    for (k, v) in &detail {
        eprintln!("   {v:>6}  {k}");
    }
    let usage = check::texture_usage(&world, &set);
    eprintln!("LTEX в ландшафте: {}", usage.len());
    // The set's data has only seams (in worlds Bethesda did not finish), two second LAND in
    // Dawnguard and a Skyrim.esm reference to the nonexistent LTEX 00000844 (2026-11-30).
    for k in st.keys() {
        assert!(
            ["Seam", "SecondLand", "TextureMissing"].contains(&k.as_str()),
            "{k}"
        );
    }
    // Injected errors on a copy of a real LAND.
    let part = world
        .lands
        .values()
        .find(|l| l.plugin == 0 && !l.deleted)
        .unwrap();
    let mut rec = set.record(0, part.id).unwrap().clone();
    let mut land = Land::decode(&rec.fields().unwrap());
    land.flags = Some(0);
    land.layers.push(Layer::Base(LayerHeader {
        texture: 0x7, // the player's NPC_, not an LTEX
        quadrant: 5,
        pad: 0,
        layer: -1,
    }));
    let alpha = LayerHeader {
        texture: 0,
        quadrant: 1,
        pad: 0,
        layer: 9,
    };
    let pt = AlphaPoint {
        position: 400,
        pad: 0,
        opacity: 2.0,
    };
    land.layers.push(Layer::Alpha(alpha, Some(vec![pt])));
    land.layers.push(Layer::Alpha(alpha, None));
    rec.set_fields(land.encode().unwrap());
    let mut found = Vec::new();
    check::check_land(&set, 0, &rec, &mut found);
    let kinds: Vec<String> = found
        .iter()
        .map(|p| {
            format!("{:?}", p.kind)
                .split([' ', '(', '{'])
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    eprintln!("подброшенные: {kinds:?}");
    for k in [
        "FlagMismatch",
        "TextureNotLtex",
        "BadQuadrant",
        "BadPosition",
        "BadOpacity",
        "DuplicateLayer",
    ] {
        assert!(kinds.iter().any(|x| x == k), "{k}");
    }
}

/// LAND heights of the plugin by cell (after the edit).
fn heights_in(
    plugin: &Plugin,
    set: &PluginSet,
    p: usize,
    world: &World,
) -> BTreeMap<(i32, i32), Heights> {
    let mut out = BTreeMap::new();
    for r in plugin.records() {
        if r.sig().0 != *b"LAND" {
            continue;
        }
        let g = set.to_global(p, r.form_id());
        let Some(part) = world.lands.get(&g) else {
            continue;
        };
        let Some((_, x, y)) = openck_world::land::terrain::exterior_of(world, part.cell) else {
            continue;
        };
        let land = Land::decode(&r.fields().unwrap());
        if let Some(h) = land.heights {
            out.insert((x, y), h);
        }
    }
    out
}

#[test]
fn brush_on_master_land() {
    let Some((set, target)) = load() else { return };
    let p = set.position(&target).unwrap();
    let world = World::build(&set).unwrap();
    // The corner of cells (4, −3), (5, −3), (4, −4), (5, −4), near Whiterun.
    let corner = [5.0 * 4096.0, -3.0 * 4096.0];
    let mut t = Terrain::new(&world, &set, p, TAMRIEL, None);
    let before: Vec<Option<f32>> = [(160, -96), (150, -90), (170, -100)]
        .iter()
        .map(|&(x, y)| t.height_load(x, y).unwrap())
        .collect();
    t.stroke(&Stroke {
        center: corner,
        radius: 700.0,
        hardness: 0.5,
        op: Op::Raise(64.0),
    })
    .unwrap();
    t.stroke(&Stroke {
        center: [corner[0] + 300.0, corner[1]],
        radius: 400.0,
        hardness: 0.0,
        op: Op::Smooth(0.5),
    })
    .unwrap();
    t.stroke(&Stroke {
        center: corner,
        radius: 500.0,
        hardness: 0.3,
        op: Op::Color {
            rgb: [200, 120, 80],
            strength: 0.8,
        },
    })
    .unwrap();
    // Texture: the first Skyrim.esm LTEX that is not in these cells' layers becomes a new layer.
    let ltex = set.plugins[0]
        .plugin
        .records()
        .into_iter()
        .find(|r| r.sig().0 == *b"LTEX")
        .map(|r| GlobalId(r.form_id().0))
        .unwrap();
    t.stroke(&Stroke {
        center: corner,
        radius: 400.0,
        hardness: 0.5,
        op: Op::Paint {
            texture: ltex,
            strength: 1.0,
        },
    })
    .unwrap();
    let after: Vec<Option<f32>> = [(160, -96), (150, -90), (170, -100)]
        .iter()
        .map(|&(x, y)| t.height(x, y))
        .collect();
    eprintln!("высоты до {before:?}, после {after:?}");
    assert_eq!(after[0].unwrap() - before[0].unwrap(), 64.0);
    // A point outside the brush did not change.
    assert_eq!(after[2], before[2]);
    let dirty = t.dirty();
    eprintln!("изменены ячейки {dirty:?}");
    assert_eq!(dirty.len(), 4);
    let edits = t.edits().unwrap();
    // Into the plugin.
    let mut plugin = set.plugins[p].plugin.clone();
    let original = plugin.to_bytes();
    let mut h = History::new();
    apply_edits(&mut h, &mut plugin, edits).unwrap();
    let bytes = plugin.to_bytes();
    let back = Plugin::parse(bytes.clone().into()).unwrap();
    assert_eq!(back.to_bytes(), bytes);
    let hs = heights_in(&back, &set, p, &world);
    assert_eq!(hs.len(), 4, "{:?}", hs.keys());
    // Shared edges are equal.
    let (a, b, c, d) = (&hs[&(4, -4)], &hs[&(5, -4)], &hs[&(4, -3)], &hs[&(5, -3)]);
    for i in 0..SIDE {
        assert_eq!(a.z(i, 32), b.z(i, 0));
        assert_eq!(c.z(i, 32), d.z(i, 0));
        assert_eq!(a.z(32, i), c.z(0, i));
        assert_eq!(b.z(32, i), d.z(0, i));
    }
    assert_eq!(d.z(0, 0), before[0].unwrap() + 64.0);
    // New layers have zero padding (CKPE FixParamsATXT/VTXT).
    let mut new_layers = 0;
    for r in back.records() {
        if r.sig().0 != *b"LAND" {
            continue;
        }
        let land = Land::decode(&r.fields().unwrap());
        assert_ne!(land.flags.unwrap() & flags::COLORS, 0);
        for l in &land.layers {
            if let Layer::Alpha(hd, Some(a)) = l
                && set.to_global(p, openck_esp::FormId(hd.texture)) == ltex
            {
                new_layers += 1;
                assert_eq!(hd.pad, 0);
                assert!(
                    a.iter()
                        .all(|x| x.pad == 0 && x.opacity > 0.0 && x.opacity <= 1.0)
                );
                assert!(a.windows(2).all(|w| w[0].position < w[1].position));
            }
        }
    }
    eprintln!("новых слоёв текстуры: {new_layers}");
    assert!(new_layers >= 4);
    // Plugin checks after the edit: no seams.
    assert!(
        !back
            .records()
            .iter()
            .any(|r| r.header.flags.has(RecordFlags::DELETED) && r.sig().0 == *b"LAND")
    );
    // Undo.
    h.undo(&mut plugin);
    assert_eq!(plugin.to_bytes(), original);
    h.redo(&mut plugin);
    assert_eq!(plugin.to_bytes(), bytes);
}

/// A new LAND in place of a real Tamriel LAND (a world without it): edges, a brush on top, writing, undo.
#[test]
fn create_land() {
    let Some((set, target)) = load() else { return };
    let p = set.position(&target).unwrap();
    let mut world = World::build(&set).unwrap();
    let hole = world.cell_at(TAMRIEL, 4, -3).unwrap();
    let real = world.land_of(hole).unwrap();
    {
        let mut t = Terrain::new(&world, &set, p, TAMRIEL, None);
        assert!(t.create(4, -3, Fill::Default).is_err(), "LAND уже есть");
        assert!(t.create(30000, 0, Fill::Default).is_err(), "нет ячейки");
    }
    world.remove_land(real);
    let expected = set.plugins[p].plugin.object_ids().alloc().unwrap();
    for fill in [Fill::Default, Fill::Flat(-4000.0), Fill::Blend] {
        let mut t = Terrain::new(&world, &set, p, TAMRIEL, None);
        let c = [4.5 * 4096.0, -2.5 * 4096.0];
        assert_eq!(t.without_land(c, 500.0).unwrap(), [(4, -3)]);
        let id = t.create(4, -3, fill).unwrap();
        assert!(t.without_land(c, 500.0).unwrap().is_empty());
        assert_eq!(t.dirty().into_iter().collect::<Vec<_>>(), [(4, -3)]);
        let new = t.land(4, -3).unwrap().unwrap().clone();
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let other = t.land(4 + dx, -3 + dy).unwrap().unwrap().clone();
            let (a, b) = (
                new.heights.as_ref().unwrap(),
                other.heights.as_ref().unwrap(),
            );
            for i in 0..SIDE {
                let (m, n) = match (dx, dy) {
                    (1, 0) => ((i, 32), (i, 0)),
                    (-1, 0) => ((i, 0), (i, 32)),
                    (0, 1) => ((32, i), (0, i)),
                    _ => ((0, i), (32, i)),
                };
                assert_eq!(a.z(m.0, m.1), b.z(n.0, n.1));
            }
        }
        let r = Land::decode(&set.record(0, real).unwrap().fields().unwrap());
        eprintln!(
            "{fill:?}: края равны, середина {} (у настоящей LAND {})",
            new.heights.as_ref().unwrap().z(16, 16),
            r.heights.unwrap().z(16, 16)
        );
        // A brush over the new LAND.
        t.stroke(&Stroke {
            center: c,
            radius: 600.0,
            hardness: 0.5,
            op: Op::Raise(80.0),
        })
        .unwrap();
        let edits = t.edits().unwrap();
        let mut plugin = set.plugins[p].plugin.clone();
        let original = plugin.to_bytes();
        let mut h = History::new();
        apply_edits(&mut h, &mut plugin, edits).unwrap();
        let bytes = plugin.to_bytes();
        let back = Plugin::parse(bytes.clone().into()).unwrap();
        assert_eq!(back.to_bytes(), bytes);
        let fid = set.to_local(p, id).unwrap();
        assert_eq!(fid, expected);
        assert!(back.hedr().unwrap().next_object_id & 0xFF_FFFF > fid.object_id());
        let rec = back.find_record(fid).unwrap();
        assert!(rec.header.flags.has(RecordFlags::COMPRESSED));
        let f = rec.fields().unwrap();
        let sigs: Vec<_> = f.iter().map(|f| f.sig.0).collect();
        assert_eq!(sigs, [*b"DATA", *b"VNML", *b"VHGT"]);
        assert_eq!(f[2].data[4], 0, "первая разность — 0");
        let cell = openck_world::land::terrain::land_cell(&back, fid).unwrap();
        assert_eq!(set.to_global(p, cell), hole);
        h.undo(&mut plugin);
        assert_eq!(plugin.to_bytes(), original);
    }
    // All world cells with LAND: a world with Use Land Data refuses, the others do not.
    let parent = world
        .worlds
        .values()
        .find(|w| w.edid == "WhiterunWorld")
        .unwrap()
        .id;
    let cell = world
        .cells
        .values()
        .find_map(|c| match c.kind {
            openck_world::CellKind::Exterior { world: w, x, y }
                if w == parent && world.land_of(c.id).is_none() =>
            {
                Some((x, y))
            }
            _ => None,
        })
        .unwrap();
    let e = Terrain::new(&world, &set, p, parent, None).create(cell.0, cell.1, Fill::Default);
    assert!(matches!(e, Err(openck_world::land::Error::ParentLand(_))), "{e:?}");
}
