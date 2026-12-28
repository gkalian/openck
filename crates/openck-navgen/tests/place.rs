//! A built navmesh in a plugin: the mod's cells lose their navmesh and ours is built.
use openck_world::collision::Collider;
use openck_data::DataFs;
use openck_esp::{FormId, Plugin};
use openck_history::History;
use openck_navgen::{Params, build, cell, place};
use openck_world::navmesh::check::check_geometry;
use openck_world::navmesh::edit::{Editor, apply};
use openck_world::navmesh::{geometry_of, rebuild};
use openck_plugins::{GlobalId, LoadOrder, PluginSet};
use openck_world::{CellKind, World};

#[test]
fn place_interiors() {
    run("Dwarfsphere.esp", 3, false);
}

#[test]
fn place_exteriors() {
    run("legacyorsinium.esm", 0, true);
}

fn run(name: &str, rooms: usize, outside: bool) {
    if openck_testdata::data_file(name).is_none() {
        return;
    }
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let ccc =
        std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let all = LoadOrder::build(
        &data,
        &[(name.into(), true)],
        &openck_plugins::parse_ccc(&ccc),
    )
    .unwrap();
    let order = all.with_masters_of(name).unwrap();
    let (fs, _) = DataFs::for_game(data.parent().unwrap(), &order).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.position(name).unwrap();
    let world = World::build(&set).unwrap();
    let own = |c: &GlobalId| {
        set.to_local(p, *c)
            .is_some_and(|l| l.master_index() as usize == set.plugins[p].masters.len())
    };
    let mut mine: Vec<_> = world
        .cells
        .values()
        .filter(|c| own(&c.id) && !c.deleted && !world.navmeshes_in(c.id).is_empty())
        .collect();
    mine.sort_by_key(|c| c.id);
    let inside: Vec<GlobalId> = mine
        .iter()
        .filter(|c| c.kind == CellKind::Interior)
        .map(|c| c.id)
        .take(rooms)
        .collect();
    // Two neighbouring exterior cells.
    let pair = mine.iter().filter(|_| outside).find_map(|c| match c.kind {
        CellKind::Exterior { world: w, x, y } => {
            let n = world.cell_at(w, x + 1, y)?;
            (own(&n) && !world.navmeshes_in(n).is_empty()).then_some([c.id, n])
        }
        _ => None,
    });
    let cells: Vec<GlobalId> = inside
        .iter()
        .copied()
        .chain(pair.into_iter().flatten())
        .collect();
    assert_eq!(cells.len(), rooms + if outside { 2 } else { 0 });

    // Remove the navmeshes and reread the set.
    let mut bare = set.plugins[p].plugin.clone();
    for c in &cells {
        for n in world.navmeshes_in(*c) {
            assert!(bare.remove_record(set.to_local(p, *n).unwrap()).is_some());
        }
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("navgen-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, bare.to_bytes()).unwrap();
    let mut set = PluginSet::load_files(&order, |n| {
        if n == name {
            file.clone()
        } else {
            data.join(n)
        }
    })
    .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let world = World::build(&set).unwrap();
    let col = Collider::new(&set, &fs, &world);

    let mut ed = Editor::new(&world, &set, p, None);
    let (mut made, mut steps) = (Vec::new(), 0);
    for c in &cells {
        let (soup, area, start) = cell(&col, &world, &set, *c).unwrap();
        let m = build(&soup, area, &start, &Params::default()).unwrap();
        let b = place(
            &mut ed,
            &world,
            &set,
            *c,
            &m,
            openck_navgen::Extras {
                soup: Some(&soup),
                ledges: true,
                ..Default::default()
            },
        )
        .unwrap();
        eprintln!("{c} {}: {b:?}", world.cells[c].edid);
        let mut bad = Vec::new();
        check_geometry(ed.geometry(b.navmesh).unwrap(), &mut bad);
        assert!(bad.is_empty(), "{bad:?}");
        if let CellKind::Exterior { x, y, .. } = world.cells[c].kind {
            let o = [x as f32 * 4096.0, y as f32 * 4096.0];
            assert!(
                m.vertices
                    .iter()
                    .all(|v| (0..2).all(|k| v[k] >= o[k] - 1.0 && v[k] <= o[k] + 4097.0))
            );
        }
        let g = ed.geometry(b.navmesh).unwrap();
        assert_eq!(g.cover_triangles.len(), b.cover);
        assert_eq!(
            g.edge_links.iter().filter(|l| l.kind == 2).count(),
            b.ledges
        );
        assert_eq!(
            g.edge_links.iter().filter(|l| l.kind == 1).count(),
            b.ledges
        );
        // Preferred path: a connected chain, the flag is set and cleared.
        let (from, to) = (
            g.vertices[usize::from(g.triangles[0].vertices[0])],
            g.vertices[usize::from(g.triangles[g.triangles.len() - 1].vertices[0])],
        );
        let before = g.triangles.clone();
        let path = ed.prefer(b.navmesh, from, to, true).unwrap();
        let g = ed.geometry(b.navmesh).unwrap();
        assert!(
            path.windows(2).all(|w| (0..3).any(
                |e| !g.triangles[w[0]].is_link(e) && g.triangles[w[0]].edges[e] == w[1] as i16
            ))
        );
        assert_eq!(
            g.triangles
                .iter()
                .filter(|t| t.flags & openck_world::navmesh::nvnm::tri_flags::PREFERRED != 0)
                .count(),
            path.len()
        );
        assert_eq!(ed.prefer(b.navmesh, from, to, false).unwrap(), path);
        assert_eq!(ed.geometry(b.navmesh).unwrap().triangles, before);
        steps += path.len();
        made.push(b);
    }
    assert!(
        made[..rooms].iter().all(|b| b.doors > 0),
        "двери интерьеров"
    );
    if outside {
        assert!(made[1].portals > 0, "портал между двумя новыми навмешами");
    }
    eprintln!("треугольников предпочтительных путей {steps}");
    assert!(steps > 1);
    let edits = ed.edits().unwrap();
    let mut plugin = set.plugins[p].plugin.clone();
    let before = plugin.to_bytes();
    let mut h = History::new();
    h.begin("Генерация навмеша");
    apply(&mut h, &mut plugin, edits).unwrap();
    let source = std::mem::replace(&mut set.plugins[p].plugin, plugin.clone());
    let navi = rebuild::rebuild_navi(&set, p, Default::default()).unwrap();
    set.plugins[p].plugin = source;
    for b in &made {
        let id = set.to_local(p, b.navmesh).unwrap();
        let has = |f: &openck_esp::Field| f.sig.0 == *b"NVMI" && f.data[..4] == id.0.to_le_bytes();
        assert!(navi.fields().unwrap().iter().any(has), "NVMI {id}");
    }
    rebuild::apply(&mut h, &mut plugin, navi).unwrap();
    h.commit();
    let bytes = plugin.to_bytes();
    let again = Plugin::parse(bytes.clone().into()).unwrap();
    assert_eq!(again.to_bytes(), bytes);
    for b in &made {
        let id: FormId = set.to_local(p, b.navmesh).unwrap();
        let r = again
            .records()
            .into_iter()
            .find(|r| r.form_id() == id)
            .unwrap();
        assert_eq!(
            geometry_of(r).unwrap().unwrap().triangles.len(),
            b.triangles
        );
    }
    assert!(h.undo(&mut plugin).is_some());
    assert!(plugin.to_bytes() == before, "откат байт в байт");
}

#[test]
fn refuses_existing() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let order = LoadOrder::build(&data, &[], &[])
        .unwrap()
        .with_masters_of("Skyrim.esm")
        .unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let world = World::build(&set).unwrap();
    let c = world
        .interiors()
        .into_iter()
        .find(|c| !world.navmeshes_in(c.id).is_empty())
        .unwrap()
        .id;
    let mut ed = Editor::new(&world, &set, 0, None);
    let m = openck_navgen::Mesh {
        vertices: vec![[0.0; 3], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]],
        triangles: vec![[0, 1, 2]],
    };
    assert!(matches!(
        place(
            &mut ed,
            &world,
            &set,
            c,
            &m,
            openck_navgen::Extras::default()
        ),
        Err(openck_navgen::Error::Exists(_))
    ));
    assert!(ed.dirty().is_empty());
}

/// Water level: the Bethesda navmesh flag is set where all vertices are below it.
#[test]
fn water_like_bethesda() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let order = LoadOrder::build(&data, &[], &[])
        .unwrap()
        .with_masters_of("Skyrim.esm")
        .unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let world = World::build(&set).unwrap();
    let (mut same, mut all, mut wet) = (0, 0, 0);
    for c in world
        .cells
        .values()
        .filter(|c| matches!(c.kind, CellKind::Exterior { .. }) && !c.deleted)
    {
        let level = openck_navgen::water(&world, &set, c.id);
        for n in world.navmeshes_in(c.id) {
            let Some(Ok(Some(g))) = set.winner(*n).map(|(_, r)| geometry_of(r)) else {
                continue;
            };
            for t in &g.triangles {
                let ours = level
                    .is_some_and(|w| t.vertices.iter().all(|v| g.vertices[*v as usize][2] < w));
                let theirs = t.flags & openck_world::navmesh::nvnm::tri_flags::WATER != 0;
                all += 1;
                wet += usize::from(theirs);
                same += usize::from(ours == theirs);
            }
        }
    }
    eprintln!("треугольников {all}, под водой {wet}, флаг тот же {same}");
    assert!(wet > 100_000 && same * 100 > all * 97);
}
