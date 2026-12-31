//! Placement by RDOT on real ground. Against a map of free places made by the CK; besides, all constraints, repeatability, writing and undo are
//! checked.
use openck_esp::{FormId, Plugin};
use openck_history::History;
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_world::region::objects::{Avoid, Ground, NO_PARENT, Object, ROW, apply, flag, plan, scatter};
use openck_world::region::{Area, Data, Region};
use openck_world::{CellKind, World};

fn row() -> Object {
    Object {
        object: 0x0005_AD9D,
        parent: NO_PARENT,
        unknown: [1, 2],
        density: 60.0,
        clustering: 0,
        slope: [0, 35],
        flags: 0,
        parent_radius: 0,
        radius: 256,
        height: [-1e6, 1e6],
        sink: [10.0, 0.0],
        size: 0.0,
        angle: [0, 0, 360],
        tail: [3; 6],
    }
}

#[test]
fn rows() {
    let o = Object { parent: 7, flags: 0xA5, height: [-1.5, 2.5], size: 0.25, angle: [1, 2, 3], ..row() };
    assert_eq!(Object::decode(&o.encode()), Some(o));
    assert_eq!(Object::decode(&[0; ROW - 1]), None);
    let mut d = Data { kind: 2, flags: 0, priority: 0, pad: 0, fields: vec![] };
    assert_eq!(d.objects(), None);
    d.set_objects(&[o, row()]);
    assert_eq!(d.objects(), Some(vec![o, row()]));
    d.fields[0].data = vec![0; 53].into();
    assert_eq!(d.objects(), None);
}

#[test]
fn scatter_on_land() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let name = "Dwarfsphere.esp";
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let all = LoadOrder::build(&data, &[(name.into(), true)], &parse_ccc(&ccc)).unwrap();
    let order = all.with_masters_of(name).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let world = World::build(&set).unwrap();
    let p = set.position(name).unwrap();
    // A hilly place in Tamriel: cells (4…6, −8…−6), near the bridge and without it.
    let space = GlobalId(0x3C);
    let (x0, y0, x1, y1) = (16384.0, -32768.0, 28672.0, -20480.0);
    let region = Region {
        world: Some(set.to_local(p, space).unwrap().0),
        areas: vec![Area { falloff: 0, ..Area::new(vec![[x0, y0], [x1, y0], [x1, y1], [x0 + 4000.0, y1]]) }],
        ..Region::default()
    };
    let mut ground = Ground::new(&set, &world, space);
    let rows = [
        Object { flags: flag::CONFORM | flag::Z_BOTH, ..row() },
        Object { density: 50.0, radius: 128, slope: [10, 60], size: 0.3, sink: [0.0, 5.0], clustering: 80, ..row() },
        Object { parent: 0, parent_radius: 300, radius: 64, density: 90.0, ..row() },
    ];
    let made = scatter(&set, &world, p, &region, &rows, 1, Avoid::default()).unwrap();
    // Without clustering, the exact CK distance rule: no closer than the sum of the radii with scale.
    let plain = openck_world::region::objects::scatter_with(&set, &world, p, &region, &rows, 1, Avoid::default(), openck_world::region::objects::Tuning { cluster_passes: 0, ..Default::default() }).unwrap();
    for (n, a) in plain.iter().enumerate() {
        for b in &plain[..n] {
            let d = (a.transform.pos[0] - b.transform.pos[0]).hypot(a.transform.pos[1] - b.transform.pos[1]);
            let need = f32::from(rows[b.row].radius) * b.transform.scale + f32::from(rows[a.row].radius) * a.transform.scale;
            assert!(d >= need - 0.5, "{d} < {need}");
        }
    }
    // The generator is MT19937: the first number from seed 5489 is 3499211612.
    assert_eq!(openck_world::region::objects::Random::new(5489).draw(), 3_499_211_612);
    assert_eq!(made, scatter(&set, &world, p, &region, &rows, 1, Avoid::default()).unwrap(), "повтор даёт то же");
    assert_ne!(made, scatter(&set, &world, p, &region, &rows, 2, Avoid::default()).unwrap());
    let count = |r: usize| made.iter().filter(|m| m.row == r).count();
    eprintln!("поставлено {}: {} {} {}", made.len(), count(0), count(1), count(2));
    assert!((0..3).all(|r| count(r) > 25));
    let mut tilt = 0;
    for (n, m) in made.iter().enumerate() {
        let (o, t) = (&rows[m.row], &m.transform);
        let q = [t.pos[0], t.pos[1]];
        assert!(region.areas[0].contains(q));
        let CellKind::Exterior { world: w, x, y } = world.cells[&m.cell].kind else { panic!() };
        assert!(w == space && q[0] >= x as f32 * 4096.0 && q[0] < (x + 1) as f32 * 4096.0 && q[1] >= y as f32 * 4096.0 && q[1] < (y + 1) as f32 * 4096.0);
        let (z, normal) = ground.at(q).unwrap();
        let slope = normal[2].acos().to_degrees();
        assert!(slope >= o.slope[0] as f32 - 0.01 && slope <= o.slope[1] as f32 + 0.01);
        assert!((z - o.sink[0] - t.pos[2]).abs() <= o.sink[1] + 0.01);
        assert!(t.scale >= 1.0 && t.scale <= 1.0 + o.size + 1e-4);
        assert!(t.rot.iter().all(|r| (0.0..=std::f32::consts::TAU).contains(r)));
        // Conformed to the ground: the model's Z axis points along the normal.
        if o.flags & flag::CONFORM != 0 {
            let m = t.rotation();
            let up = [m[0][2], m[1][2], m[2][2]];
            let cos: f32 = up.iter().zip(&normal).map(|(a, b)| a * b).sum();
            tilt += usize::from(slope > 5.0);
            assert!(cos > 0.999, "ось {up:?}, нормаль {normal:?}");
        }
        match (o.parent, m.parent) {
            (NO_PARENT, None) => {}
            (r, Some(k)) => {
                assert_eq!(made[k].row, usize::from(r));
                // Within "the parent's radius + radius to the parent", no closer than the parent's radius with scale plus
                // its own.
                let (dx, dy) = (made[k].transform.pos[0] - q[0], made[k].transform.pos[1] - q[1]);
                let half = f32::from(rows[usize::from(r)].radius) + f32::from(o.parent_radius);
                assert!(dx.abs() <= half + 0.5 && dy.abs() <= half + 0.5);
                assert!(dx.hypot(dy) >= f32::from(rows[made[k].row].radius) * made[k].transform.scale + f32::from(o.radius) - 0.5);
            }
            _ => panic!("родитель"),
        }
        for b in &made[..n] {
            let d = (b.transform.pos[0] - q[0]).hypot(b.transform.pos[1] - q[1]);
            // Clustering moves already placed objects: the check is done before it, here only roughly.
            assert!(d >= f32::from(rows[b.row].radius.min(o.radius)) * 0.5, "ближе радиуса: {d}");
        }
    }
    assert!(tilt > 20, "проверка наклона не пустая");

    // Density: twice as high gives noticeably more objects; zero gives none.
    let n = |d: f32| scatter(&set, &world, p, &region, &[Object { density: d, radius: 64, slope: [0, 90], ..row() }], 5, Avoid::default()).unwrap().len();
    let (a, b) = (n(20.0), n(40.0));
    eprintln!("плотность 0,2: {a}; 0,4: {b}");
    assert!(b * 10 > a * 14 && n(0.0) == 0);

    // Invalid rows and world.
    for bad in [
        Object { density: f32::NAN, ..row() },
        Object { density: 150.0, ..row() },
        Object { slope: [40, 10], ..row() },
        Object { height: [5.0, 1.0], ..row() },
        Object { parent: 0, ..row() },
        Object { size: 1.0, ..row() },
    ] {
        assert!(scatter(&set, &world, p, &region, &[bad], 1, Avoid::default()).is_err(), "{bad:?}");
    }
    assert!(scatter(&set, &world, p, &Region { world: None, ..region.clone() }, &rows, 1, Avoid::default()).is_err());
    let wide = Region { areas: vec![Area::new(vec![[f32::NAN, 0.0], [1e30, 0.0], [0.0, 1e30]])], ..region.clone() };
    assert!(scatter(&set, &world, p, &wide, &rows, 1, Avoid::default()).is_err());

    // Edge falloff: fewer places in the strip near the boundary, the same number deeper inside.
    let dense = [Object { density: 100.0, radius: 128, slope: [0, 90], ..row() }];
    let soft = Region { areas: vec![Area { falloff: 2048, ..region.areas[0].clone() }], ..region.clone() };
    let rim = |m: &[openck_world::region::objects::Placed]| m.iter().filter(|m| m.transform.pos[0] < x0 + 4000.0 && m.transform.pos[1] < y0 + 2000.0).count();
    let full = scatter(&set, &world, p, &region, &dense, 3, Avoid::default()).unwrap();
    let faded = scatter(&set, &world, p, &soft, &dense, 3, Avoid::default()).unwrap();
    eprintln!("всего {} и со спадом {}; у края {} и {}", full.len(), faded.len(), rim(&full), rim(&faded));
    assert!(rim(&faded) * 2 < rim(&full) && faded.len() * 10 > full.len() * 3);
    // A zero radius is 32.
    let tiny = Region { areas: vec![Area { falloff: 0, ..Area::new(vec![[x0, y0], [x0 + 1500.0, y0], [x0 + 1500.0, y0 + 1500.0], [x0, y0 + 1500.0]]) }], ..region.clone() };
    let zero = scatter(&set, &world, p, &tiny, &[Object { radius: 0, slope: [0, 90], ..dense[0] }], 3, Avoid::default()).unwrap();
    eprintln!("нулевой радиус: {}", zero.len());
    let gap = |a: &openck_world::region::objects::Placed, b: &openck_world::region::objects::Placed| (a.transform.pos[0] - b.transform.pos[0]).hypot(a.transform.pos[1] - b.transform.pos[1]);
    assert!(zero.iter().enumerate().any(|(i, a)| zero[..i].iter().any(|b| gap(a, b) == 32.0)));
    assert!(scatter(&set, &world, p, &Region { areas: vec![Area::new(vec![[-9e6, -9e6], [9e6, -9e6], [9e6, 9e6]])], ..region.clone() }, &[Object { radius: 1, ..row() }], 1, Avoid::default()).is_err());
    // Avoidance: no violations, and without avoidance there would be some.
    for (name, avoid) in [("дороги", Avoid { roads: Some(300.0), ..Avoid::default() }), ("ссылки", Avoid { refs: true, ..Avoid::default() })] {
        let m = scatter(&set, &world, p, &region, &dense, 3, avoid).unwrap();
        eprintln!("{name}: {} из {}", m.len(), full.len());
        assert!(m.len() < full.len() && !m.is_empty(), "{name}");
        if avoid.refs {
            for m in &m {
                for r in world.refs_in(m.cell) {
                    let Some(i) = world.refs.get(&r).filter(|i| !i.deleted && i.sig.0 == *b"REFR") else { continue };
                    let d = (i.transform.pos[0] - m.transform.pos[0]).hypot(i.transform.pos[1] - m.transform.pos[1]);
                    let solid = i.base.and_then(|b| set.winner(b)).and_then(|(_, b)| b.fields().ok()).is_some_and(|f| f.iter().any(|f| f.sig.0 == *b"OBND" && f.data.iter().any(|b| *b != 0)));
                    assert!(!solid || d >= 128.0, "{name}: {d}");
                }
            }
        }
    }
    // Water: a cell where the ground goes below the level.
    let mut shore = world.cells.values().filter_map(|c| match c.kind {
        CellKind::Exterior { world: w, x, y } if w == space => {
            let level = openck_world::water::level(&world, &set, c.id)?;
            let under = (0..64).filter(|k| ground.at([x as f32 * 4096.0 + 256.0 + (k % 8) as f32 * 512.0, y as f32 * 4096.0 + 256.0 + (k / 8) as f32 * 512.0]).is_some_and(|g| g.0 < level)).count();
            (20..44).contains(&under).then_some((c.id, x, y, level))
        }
        _ => None,
    }).collect::<Vec<_>>();
    shore.sort_by_key(|s| s.0);
    let (_, x, y, level) = shore[0];
    let q = [x as f32 * 4096.0, y as f32 * 4096.0];
    let lake = Region { areas: vec![Area { falloff: 0, ..Area::new(vec![q, [q[0] + 4096.0, q[1]], [q[0] + 4096.0, q[1] + 4096.0], [q[0], q[1] + 4096.0]]) }], ..region.clone() };
    let all = scatter(&set, &world, p, &lake, &dense, 3, Avoid::default()).unwrap();
    let dry = scatter(&set, &world, p, &lake, &dense, 3, Avoid { water: true, ..Avoid::default() }).unwrap();
    let mut wet = |m: &[openck_world::region::objects::Placed]| m.iter().filter(|m| ground.at([m.transform.pos[0], m.transform.pos[1]]).unwrap().0 < level).count();
    eprintln!("берег ({x}, {y}): всего {}, под водой {}; с обходом {}", all.len(), wet(&all), dry.len());
    assert!(wet(&all) > 50 && wet(&dry) == 0 && dry.len() > 50);
    assert!(scatter(&set, &world, p, &region, &dense, 3, Avoid { roads: Some(f32::NAN), ..Avoid::default() }).is_err());

    // Writing to the plugin and undo.
    let some = &made[..200];
    let e = plan(&set, &world, p, &rows, some, None).unwrap();
    let ids: Vec<FormId> = e.refs().collect();
    let mut plugin = set.plugins[p].plugin.clone();
    let before = plugin.to_bytes();
    let mut h = History::new();
    apply(&mut h, &mut plugin, e).unwrap();
    let bytes = plugin.to_bytes();
    let again = Plugin::parse(bytes.clone().into()).unwrap();
    assert_eq!(again.to_bytes(), bytes);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rdot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), &bytes).unwrap();
    let set2 = PluginSet::load_files(&order, |n| if n == name { dir.join(n) } else { data.join(n) }).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let world2 = World::build(&set2).unwrap();
    for (id, m) in ids.iter().zip(some) {
        let r = &world2.refs[&set2.to_global(p, *id)];
        assert_eq!((r.cell, r.base), (m.cell, Some(GlobalId(rows[m.row].object))));
        assert!(r.transform.pos == m.transform.pos && (r.transform.scale - m.transform.scale).abs() < 1e-4);
    }
    let bad = openck_world::check::check(&world2, &set2, &[p]);
    assert!(bad.iter().all(|x| !ids.iter().any(|i| set2.to_global(p, *i) == x.reference())), "{bad:?}");
    assert!(h.undo(&mut plugin).is_some());
    assert!(plugin.to_bytes() == before, "откат байт в байт");
}

/// "Generate Now" of the CK at density 100: a rock of radius 64 in two cells of Tamriel stands wherever it may, so what is
/// left out shows which places the standing objects take.
#[test]
fn free_places_of_the_ck() {
    let (Some(data), Some(dir)) = (openck_testdata::data_dir(), std::env::var_os("OPENCK_CK_SAMPLES")) else { return };
    let Ok(bytes) = std::fs::read(std::path::Path::new(&dir).join("2026-12-31-region/e5.esp")) else { return };
    let order = LoadOrder::build(&data, &[], &[]).unwrap().with_masters_of("Skyrim.esm").unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let world = World::build(&set).unwrap();
    let (x0, y0) = (41.0 * 4096.0, 14.0 * 4096.0);
    let place = |x: f32, y: f32| (((x - x0) / 128.0).round() as i32, ((y - y0) / 128.0).round() as i32);
    let mut theirs = std::collections::BTreeSet::new();
    let ck = Plugin::parse(bytes.into()).unwrap();
    for r in ck.records() {
        if r.sig().0 == *b"REFR"
            && let Some(d) = r.fields().unwrap().iter().find(|f| f.sig.0 == *b"DATA")
        {
            let at = |k: usize| f32::from_le_bytes(d.data[k..k + 4].try_into().unwrap());
            theirs.insert(place(at(0), at(4)));
        }
    }
    // A little wider than the cells: the CK does not look at the border here.
    let region = Region {
        world: Some(0x3C),
        areas: vec![Area { falloff: 0, ..Area::new(vec![[x0 - 1.0, y0 - 1.0], [x0 + 8191.0, y0 - 1.0], [x0 + 8191.0, y0 + 4097.0], [x0 - 1.0, y0 + 4097.0]]) }],
        ..Region::default()
    };
    let rows = [Object { object: 0x0001_8195, density: 100.0, radius: 64, slope: [0, 90], ..row() }];
    let ours = scatter(&set, &world, 0, &region, &rows, 1, Avoid::default()).unwrap();
    let ours: std::collections::BTreeSet<_> = ours.iter().map(|m| place(m.transform.pos[0], m.transform.pos[1])).collect();
    // The far borders belong to the next cells, where rocks of the former tries stood.
    let inside = |s: &std::collections::BTreeSet<(i32, i32)>| s.iter().copied().filter(|p| p.0 < 64 && p.1 < 32).collect::<Vec<_>>();
    assert!(inside(&theirs).len() > 500);
    assert_eq!(inside(&ours), inside(&theirs));
}
