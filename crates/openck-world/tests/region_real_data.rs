//! Regions of the test set: byte for byte, XCLR against areas, editing a Skyrim.esm region through a mod.

use std::collections::{BTreeMap, BTreeSet};

use openck_esp::{Field, FormId, Plugin, Sig};
use openck_history::History;
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_world::region::{Area, Region, check, data_kind, edit};
use openck_world::{CellKind, World};

fn load(target: Option<&str>) -> Option<PluginSet> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let mut order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    if let Some(t) = target {
        order = order.with_masters_of(t).ok()?;
    }
    Some(PluginSet::load(&data, &order).unwrap())
}

#[test]
fn regions_of_set() {
    let Some(set) = load(None) else { return };
    let (mut n, mut areas, mut tails) = (0, 0, 0);
    for l in &set.plugins {
        for r in l.plugin.records().iter().filter(|r| r.sig().0 == *b"REGN") {
            let f = r.fields().unwrap();
            let x = Region::decode(&f);
            assert_eq!(x.encode(), f, "{} {}", l.entry.name, r.form_id());
            n += 1;
            areas += x.areas.len();
            tails += x.tail.len();
            for d in &x.data {
                for (kind, sig, ok) in [
                    (data_kind::WEATHER, *b"RDWT", d.weathers().is_some()),
                    (data_kind::SOUND, *b"RDSA", d.sounds().is_some()),
                ] {
                    let has = d.fields.iter().any(|f| f.sig.0 == sig);
                    assert_eq!(has, ok, "{} {}", l.entry.name, r.form_id());
                    assert!(!has || d.kind == kind);
                }
            }
        }
    }
    eprintln!("REGN {n} байт в байт, областей {areas}, не разобрано подзаписей {tails}");
    assert!(n > 350);
    assert_eq!(tails, 0);
}

#[test]
fn checks_of_set() {
    let Some(set) = load(None) else { return };
    let world = World::build(&set).unwrap();
    let t = std::time::Instant::now();
    let problems = check::check(&world, &set, None).unwrap();
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    let mut regions: BTreeMap<String, BTreeSet<GlobalId>> = BTreeMap::new();
    for p in &problems {
        let k = format!("{:?}", p.kind);
        let k = k.split([' ', '(', '{']).next().unwrap().to_string();
        regions.entry(k.clone()).or_default().insert(p.form);
        *st.entry(k).or_default() += 1;
    }
    // Total exterior memberships, for comparison.
    let mut total = 0;
    for c in world.cells.values() {
        if matches!(c.kind, CellKind::Exterior { .. }) && !c.deleted {
            let f = set.record(c.plugin, c.id).unwrap().fields().unwrap();
            total += f
                .iter()
                .filter(|f| f.sig.0 == *b"XCLR")
                .map(|f| f.data.len() / 4)
                .sum::<usize>();
        }
    }
    eprintln!("принадлежностей {total}, проверка {:?}", t.elapsed());
    for (k, v) in &st {
        eprintln!("{v:>8}  {k}, форм {}", regions[k].len());
    }
    let off = st.get("MissingInCell").unwrap_or(&0) + st.get("ExtraInCell").unwrap_or(&0);
    assert!(off * 100 < total * 5, "{off} из {total}");
}

/// XCLR of the plugin's exterior cells by coordinates.
fn xclr(
    plugin: &Plugin,
    set: &PluginSet,
    p: usize,
    world: &World,
    r: GlobalId,
) -> BTreeSet<GlobalId> {
    plugin
        .records()
        .iter()
        .filter(|c| c.sig().0 == *b"CELL")
        .filter(|c| {
            c.fields().unwrap().iter().any(|f| {
                f.sig.0 == *b"XCLR"
                    && f.data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|b| set.to_global(p, FormId(u32::from_le_bytes(*b))) == r)
            })
        })
        .map(|c| set.to_global(p, c.form_id()))
        .filter(|c| world.cells.contains_key(c))
        .collect()
}

#[test]
fn edit_regions() {
    let Some(set) = load(Some("Dwarfsphere.esp")) else {
        return;
    };
    let p = set.position("Dwarfsphere.esp").unwrap();
    let world = World::build(&set).unwrap();
    let tamriel = GlobalId(0x3C);
    // A new region over 2 × 1 cells near Whiterun; 1 unit inside: in the CK a boundary along a cell side touches the
    // neighbour
    // too.
    let (x, y) = (4.0 * 4096.0 + 1.0, -3.0 * 4096.0 + 1.0);
    let rect = |w: f32| {
        Area::new(vec![
            [x, y],
            [x + w * 4096.0 - 2.0, y],
            [x + w * 4096.0 - 2.0, y + 4094.0],
            [x, y + 4094.0],
        ])
    };
    let mut region = Region {
        head: vec![
            Field::new(Sig(*b"EDID"), b"OpenCKTest\0".to_vec()),
            Field::new(Sig(*b"RCLR"), vec![255, 0, 0, 0]),
        ],
        world: Some(set.to_local(p, tamriel).unwrap().0),
        areas: vec![rect(2.0)],
        ..Region::default()
    };
    let cell = |x, y| world.cell_at(tamriel, x, y).unwrap();
    let e = edit::plan_new(&world, &set, p, &region, None).unwrap();
    let cells: BTreeSet<_> = e.cells.iter().map(|c| c.cell).collect();
    assert_eq!(cells, BTreeSet::from([cell(4, -3), cell(5, -3)]));
    assert!(e.cells.iter().all(|c| c.added));
    let id = e.region;
    let mut plugin = set.plugins[p].plugin.clone();
    let original = plugin.to_bytes();
    let mut h = History::new();
    edit::apply(&mut h, &mut plugin, e).unwrap();
    let back = Plugin::parse(plugin.to_bytes().into()).unwrap();
    assert_eq!(xclr(&back, &set, p, &world, id), cells);
    let fid = set.to_local(p, id).unwrap();
    assert!(back.hedr().unwrap().next_object_id & 0xFF_FFFF > fid.object_id());
    assert_eq!(
        Region::decode(&back.find_record(fid).unwrap().fields().unwrap()),
        region
    );
    // Checking the new set: the region has no errors; an injected area edit that bypasses this does.
    let rebuilt = |plugin: Plugin| {
        let list = set.plugins.iter().enumerate().map(|(i, l)| {
            (
                l.entry.clone(),
                if i == p {
                    plugin.clone()
                } else {
                    l.plugin.clone()
                },
            )
        });
        PluginSet::from_plugins(list.collect()).unwrap()
    };
    let problems = |set: &PluginSet| {
        let w = World::build(set).unwrap();
        check::check(&w, set, Some(p))
            .unwrap()
            .into_iter()
            .filter(|x| x.form == id)
            .map(|x| x.kind)
            .collect::<Vec<_>>()
    };
    let set2 = rebuilt(back.clone());
    assert!(problems(&set2).is_empty());
    let mut broken = back.clone();
    let path = set2.plugins[p].index.by_id[&fid];
    let mut r2 = region.clone();
    r2.areas[0] = rect(1.0);
    broken.record_at_mut(&path).unwrap().set_fields(r2.encode());
    assert_eq!(
        problems(&rebuilt(broken)),
        [check::Kind::ExtraInCell(cell(5, -3))]
    );
    // Shrink the area: the second cell loses the region. The cell's other regions stay.
    let world2 = World::build(&set2).unwrap();
    region.areas[0] = rect(1.0);
    let e = edit::plan(&world2, &set2, p, id, &region, None).unwrap();
    assert_eq!(e.cells.len(), 1);
    assert!(!e.cells[0].added && e.cells[0].cell == cell(5, -3));
    edit::apply(&mut h, &mut plugin, e).unwrap();
    assert_eq!(
        xclr(&plugin, &set, p, &world, id),
        BTreeSet::from([cell(4, -3)])
    );
    let list = |rec: &openck_esp::Record, q: usize| -> Vec<GlobalId> {
        let f = rec.fields().unwrap();
        f.iter()
            .filter(|f| f.sig.0 == *b"XCLR")
            .flat_map(|f| f.data.as_chunks::<4>().0.to_vec())
            .map(|b| set.to_global(q, FormId(u32::from_le_bytes(b))))
            .collect()
    };
    let mine = plugin
        .find_record(set.to_local(p, cell(5, -3)).unwrap())
        .unwrap();
    let (q, theirs) = set.winner(cell(5, -3)).unwrap();
    assert_eq!(list(mine, p), list(theirs, q));
    h.undo(&mut plugin);
    h.undo(&mut plugin);
    assert_eq!(plugin.to_bytes(), original);
    // An area beyond the edge of the map where there are no cells: the CK creates them (DATA 0x2, XCLC, LTMP 0, XCLW
    // FLT_MAX,
    // XCLR).
    let far = 80;
    assert!(world.cell_at(tamriel, far, 0).is_none() && world.cell_at(tamriel, far + 1, 0).is_none());
    let x0 = far as f32 * 4096.0 + 1.0;
    let empty = Region {
        areas: vec![Area::new(vec![[x0, 1.0], [x0 + 8190.0, 1.0], [x0 + 8190.0, 4095.0], [x0, 4095.0]])],
        ..region.clone()
    };
    let e = edit::plan_new(&world, &set, p, &empty, None).unwrap();
    assert_eq!(e.cells.len(), 2);
    assert!(e.cells.iter().all(|c| c.added && c.created));
    let (rid, made): (GlobalId, Vec<GlobalId>) = (e.region, e.cells.iter().map(|c| c.cell).collect());
    edit::apply(&mut h, &mut plugin, e).unwrap();
    let back = Plugin::parse(plugin.to_bytes().into()).unwrap();
    let rl = set.to_local(p, rid).unwrap();
    for (i, g) in made.iter().enumerate() {
        let c = back.find_record(set.to_local(p, *g).unwrap()).unwrap();
        assert!(c.header.flags.has(openck_esp::RecordFlags::COMPRESSED));
        let f = c.fields().unwrap();
        let sigs: Vec<_> = f.iter().map(|x| x.sig.0).collect();
        assert_eq!(sigs, [*b"DATA", *b"XCLC", *b"LTMP", *b"XCLW", *b"XCLR"]);
        assert_eq!(&f[1].data[..8], [(far + i as i32).to_le_bytes(), 0i32.to_le_bytes()].concat());
        assert_eq!(&f[4].data[..], rl.0.to_le_bytes());
        assert!(back.hedr().unwrap().next_object_id & 0xFF_FFFF > set.to_local(p, *g).unwrap().object_id());
    }
    let set3 = rebuilt(back);
    let w3 = World::build(&set3).unwrap();
    assert_eq!(w3.cell_at(tamriel, far, 0), Some(made[0]));
    h.undo(&mut plugin);
    assert_eq!(plugin.to_bytes(), original);
    // A master's region: move the boundary one cell outwards: copies of the region and the touched cells.
    let master = set.plugins[0]
        .plugin
        .records()
        .iter()
        .filter(|r| r.sig().0 == *b"REGN")
        .map(|r| set.to_global(0, r.form_id()))
        .find(|g| {
            set.record(p, *g).is_none()
                && edit::region(&set, p, *g, None).is_ok_and(|r| {
                    r.areas.len() == 1 && r.world == region.world && r.areas[0].points().len() > 4
                })
        })
        .unwrap();
    let mut r = edit::region(&set, p, master, None).unwrap();
    let same = edit::plan(&world, &set, p, master, &r, None).unwrap();
    assert!(same.cells.is_empty(), "без правки ячейки не меняются");
    let pts = r.areas[0].points.as_mut().unwrap();
    for v in pts.iter_mut() {
        v[0] += 4096.0;
    }
    let e = edit::plan(&world, &set, p, master, &r, None).unwrap();
    let added = e.cells.iter().filter(|c| c.added).count();
    eprintln!(
        "регион {} {master}: ячеек добавлено {added}, убрано {}",
        r.edid(),
        e.cells.len() - added
    );
    assert!(added > 0 && added < e.cells.len());
    edit::apply(&mut h, &mut plugin, e).unwrap();
    let bytes = plugin.to_bytes();
    assert_eq!(
        Plugin::parse(bytes.clone().into()).unwrap().to_bytes(),
        bytes
    );
    h.undo(&mut plugin);
    assert_eq!(plugin.to_bytes(), original);
    // A bad area.
    r.areas[0].points = Some(vec![[0.0, 0.0], [1.0, 1.0]]);
    assert!(edit::plan(&world, &set, p, master, &r, None).is_err());
}
