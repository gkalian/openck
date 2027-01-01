//! Manual navmesh editing on real data: the grid and portals against the CK, editing a Skyrim.esm navmesh
//! through a mod plugin, rebuilding NAVI and undo.

use std::collections::BTreeMap;

use openck_esp::{FormId, Plugin};
use openck_history::History;
use openck_world::navmesh::edit::{Edge, Editor, apply, border_line, match_border};
use openck_world::navmesh::navi::{NavmeshInfo, Rules};
use openck_world::navmesh::nvnm::{Geometry, tri_flags};
use openck_world::navmesh::{NVMI, check, geometry_of, grid, rebuild};
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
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

/// The grid we built against the written one.
#[test]
fn grids_of_set() {
    let Some(set) = load(None) else { return };
    let t = std::time::Instant::now();
    for l in &set.plugins {
        let (mut n, mut divisor, mut size, mut bounds) = (0, 0, 0, 0);
        let (mut cells, mut same, mut full) = (0usize, 0usize, 0);
        for r in l.plugin.records().iter().filter(|r| r.sig().0 == *b"NAVM") {
            let Some(g) = geometry_of(r).unwrap() else {
                continue;
            };
            let Some(old) = &g.grid else { continue };
            let new = grid::build(&g).unwrap();
            n += 1;
            divisor += (new.divisor == old.divisor) as usize;
            bounds += ((new.min, new.max) == (old.min, old.max)) as usize;
            size += (new.size == old.size) as usize;
            if new.divisor == old.divisor {
                let k = new
                    .cells
                    .iter()
                    .zip(&old.cells)
                    .filter(|(a, b)| a == b)
                    .count();
                cells += new.cells.len();
                same += k;
                full += (k == new.cells.len()) as usize;
            }
        }
        if n == 0 {
            continue;
        }
        eprintln!(
            "{}: {n}; делитель {divisor}, границы {bounds}, шаг {size}; клетки {same} из {cells} ({:.2} %), сеток целиком {full}",
            l.entry.name,
            same as f64 * 100.0 / cells as f64
        );
        assert!(same * 100 >= cells * 95, "{}", l.entry.name);
        assert!(divisor * 1000 >= n * 995, "{}", l.entry.name);
    }
    eprintln!("{:?}", t.elapsed());
}

/// Portals on cell edges: the rule against the written ones (only pairs of navmeshes of one plugin).
#[test]
fn portals_of_set() {
    let Some(set) = load(None) else { return };
    let mut total = [0usize; 3];
    for l in &set.plugins {
        let mut meshes: BTreeMap<u32, Geometry> = BTreeMap::new();
        let mut at: BTreeMap<(u32, i32, i32), Vec<u32>> = BTreeMap::new();
        for r in l.plugin.records().iter().filter(|r| r.sig().0 == *b"NAVM") {
            if let Some(g) = geometry_of(r).unwrap()
                && let openck_world::navmesh::nvnm::Parent::Grid { world, x, y } = g.parent
            {
                at.entry((world, x as i32, y as i32))
                    .or_default()
                    .push(r.form_id().0);
                meshes.insert(r.form_id().0, g);
            }
        }
        // Correct, extra (the edges are free), not found.
        let mut st = [0usize; 3];
        for (&(w, x, y), here) in &at {
            for (dx, dy) in [(1, 0), (0, 1)] {
                let Some(there) = at.get(&(w, x + dx, y + dy)) else {
                    continue;
                };
                let (axis, line) = border_line(x, y, dx, dy);
                for a in here {
                    for b in there {
                        let (ga, gb) = (&meshes[a], &meshes[b]);
                        let links = |g: &Geometry, t: usize, e: usize, to: u32| {
                            g.link_of(t, e).filter(|l| l.kind == 0 && l.navmesh == to)
                        };
                        // Edges connected to a third navmesh are taken.
                        let found = match_border(ga, gb, axis, line, |second, t, e| {
                            let (g, to) = if second { (gb, *a) } else { (ga, *b) };
                            g.is_free(t, e) || links(g, t, e, to).is_some()
                        });
                        let mut hit = 0;
                        for ((t, e), (tt, _)) in found {
                            match links(ga, t, e, *b) {
                                Some(l) if l.triangle as usize == tt => hit += 1,
                                _ => st[1] += 1,
                            }
                        }
                        let all = (0..ga.triangles.len())
                            .flat_map(|t| (0..3).map(move |e| (t, e)))
                            .filter(|&(t, e)| {
                                links(ga, t, e, *b).is_some_and(|l| {
                                    (0..3).any(|k| {
                                        links(gb, l.triangle as usize, k, *a)
                                            .is_some_and(|b| b.triangle as usize == t)
                                    })
                                })
                            })
                            .count();
                        st[0] += hit;
                        st[2] += all.saturating_sub(hit);
                    }
                }
            }
        }
        if st != [0; 3] {
            eprintln!(
                "{}: верно {}, лишних {}, не найдено {}",
                l.entry.name, st[0], st[1], st[2]
            );
        }
        for k in 0..3 {
            total[k] += st[k];
        }
    }
    eprintln!("всего: {total:?}");
    assert!(total[0] > 80_000);
    assert!(total[2] * 1000 < total[0] && total[1] * 100 < total[0] * 2);
}

/// Navmesh errors against the errors before the edit.
fn problems(set: &PluginSet, p: usize) -> Vec<String> {
    let world = World::build(set).unwrap();
    let mut v: Vec<String> = check::check(&world, set, Some(p))
        .into_iter()
        .map(|p| format!("{} {:?}", p.navmesh, p.kind))
        .collect();
    v.sort();
    v
}

fn replace_plugin(set: &PluginSet, p: usize, plugin: Plugin) -> PluginSet {
    let list = set
        .plugins
        .iter()
        .enumerate()
        .map(|(i, l)| {
            (
                l.entry.clone(),
                if i == p {
                    plugin.clone()
                } else {
                    l.plugin.clone()
                },
            )
        })
        .collect();
    PluginSet::from_plugins(list).unwrap()
}

#[test]
fn edit_master_navmesh() {
    let Some(mut set) = load(Some("Dwarfsphere.esp")) else {
        return;
    };
    let p = set.position("Dwarfsphere.esp").unwrap();
    let world = World::build(&set).unwrap();
    // A Skyrim.esm navmesh in Tamriel with a portal on the edge that the mod does not have: the portal's vertex inside
    // the cell (the triangle's third vertex) and the portal itself.
    let before = problems(&set, p);
    let mut ids: Vec<GlobalId> = world.navmeshes.keys().copied().collect();
    ids.sort();
    let mut found = None;
    'all: for id in ids {
        let part = world.navmeshes[&id];
        if part.plugin != 0 || part.deleted || set.record(p, id).is_some() {
            continue;
        }
        let Some(CellKind::Exterior { world: w, .. }) = world.cells.get(&part.cell).map(|c| c.kind)
        else {
            continue;
        };
        if w != GlobalId(0x3C) {
            continue;
        }
        let g = geometry_of(set.record(0, id).unwrap()).unwrap().unwrap();
        for t in 0..g.triangles.len() {
            for e in 0..3 {
                if let Some(l) = g.link_of(t, e)
                    && l.kind == 0
                    && world
                        .navmeshes
                        .get(&GlobalId(l.navmesh))
                        .is_some_and(|n| n.plugin == 0 && n.cell != part.cell)
                    && set.record(p, GlobalId(l.navmesh)).is_none()
                    && (0..3).all(|k| k == e || !g.triangles[t].is_link(k))
                {
                    found = Some((id, t, e, GlobalId(l.navmesh), l.triangle as usize));
                    break 'all;
                }
            }
        }
    }
    let (id, t, e, other, tt) = found.unwrap();
    eprintln!("навмеш {id}, треугольник {t}, ребро {e} → {other} {tt}");
    let mut ed = Editor::new(&world, &set, p, None);
    // Delete the portal's triangle and add an identical one: finalize restores the portal.
    let tri = ed.geometry(id).unwrap().triangles[t];
    ed.remove_triangle(id, t).unwrap();
    let after = ed.geometry(other).unwrap();
    assert!((0..3).all(|k| {
        after
            .link_of(tt, k)
            .is_none_or(|l| l.triangle as usize != t)
    }));
    assert_eq!(ed.dirty().into_iter().collect::<Vec<_>>(), {
        let mut v = vec![id, other];
        v.sort();
        v
    });
    let new = ed.add_triangle(id, tri.vertices).unwrap();
    let f = ed.finalize(id).unwrap();
    assert_eq!((f.linked, f.unlinked), (1, 0), "{f:?}");
    let l = ed.geometry(id).unwrap().link_of(new, e).unwrap();
    assert_eq!((l.triangle as usize, l.kind), (tt, 0));
    let back = ed.geometry(other).unwrap();
    assert!((0..3).any(|k| {
        back.link_of(tt, k)
            .is_some_and(|l| l.triangle as usize == new)
    }));
    // Flags, a vertex inside the cell, a door.
    ed.set_flags(id, new, tri_flags::PREFERRED, true).unwrap();
    let inner = tri.vertices[(e + 2) % 3] as usize;
    let pos = ed.geometry(id).unwrap().vertices[inner];
    ed.move_vertex(id, inner, [pos[0] + 1.0, pos[1], pos[2] + 8.0])
        .unwrap();
    assert_eq!(
        ed.finalize(id).unwrap(),
        Default::default(),
        "портал не сдвинулся"
    );
    let door = *world
        .refs
        .keys()
        .find(|r| r.0 >> 24 == 0 && world.refs[*r].sig.0 == *b"REFR")
        .unwrap();
    ed.add_door(id, new, door).unwrap();
    assert!(ed.add_door(id, new, id).is_err());
    // Move a portal end far in height: the edges no longer match, finalize removes the portal on both
    // sides; moving it back adds it again.
    let mut ed2 = Editor::new(&world, &set, p, None);
    let end = tri.vertices[e] as usize;
    let pos = ed2.geometry(id).unwrap().vertices[end];
    let other_end = tri.vertices[(e + 1) % 3] as usize;
    let pos2 = ed2.geometry(id).unwrap().vertices[other_end];
    let up = |v: [f32; 3], d: f32| [v[0], v[1], v[2] + d];
    let shared = ed2.geometry(id).unwrap().around(end).len();
    ed2.move_vertex(id, end, up(pos, 500.0)).unwrap();
    ed2.move_vertex(id, other_end, up(pos2, 500.0)).unwrap();
    let f = ed2.finalize(id).unwrap();
    eprintln!("конец портала у {shared} треугольников: {f:?}");
    assert!(f.unlinked >= 1 && f.linked == 0);
    assert!(ed2.geometry(id).unwrap().is_free(t, e));
    let g = ed2.geometry(other).unwrap();
    assert!((0..3).all(|k| g.link_of(tt, k).is_none_or(|l| l.triangle as usize != t)));
    ed2.move_vertex(id, end, pos).unwrap();
    ed2.move_vertex(id, other_end, pos2).unwrap();
    let f2 = ed2.finalize(id).unwrap();
    assert_eq!((f2.linked, f2.unlinked), (f.unlinked, 0));
    assert_eq!(
        ed2.geometry(id).unwrap().link_of(t, e).unwrap().triangle as usize,
        tt
    );
    let edits = ed.edits().unwrap();
    assert_eq!(edits.len(), 2);
    let mut plugin = set.plugins[p].plugin.clone();
    let original = plugin.to_bytes();
    let mut h = History::new();
    h.begin("Навмеш и NAVI");
    apply(&mut h, &mut plugin, edits).unwrap();
    // NAVI: the NVMI of both navmeshes are new, the island and flags come from Skyrim.esm.
    let source = std::mem::replace(&mut set.plugins[p].plugin, plugin.clone());
    let navi = rebuild::rebuild_navi(&set, p, Rules::default()).unwrap();
    set.plugins[p].plugin = source;
    let info = |navi: &openck_esp::Record, id: FormId| {
        navi.fields()
            .unwrap()
            .iter()
            .filter(|f| f.sig == NVMI)
            .map(|f| NavmeshInfo::decode(&f.data).unwrap())
            .find(|i| i.navmesh == id.0)
    };
    let master = rebuild::navi_of(&set.plugins[0].plugin).unwrap().clone();
    for n in [id, other] {
        let i = info(&navi, set.to_local(p, n).unwrap()).unwrap();
        let m = info(&master, set.to_local(0, n).unwrap()).unwrap();
        assert_eq!((i.flags, &i.island), (m.flags, &m.island));
        let set_of = |v: &[u32], q: usize| -> std::collections::BTreeSet<GlobalId> {
            v.iter().map(|x| set.to_global(q, FormId(*x))).collect()
        };
        let all = |i: &NavmeshInfo, q| &set_of(&i.edge_links, q) | &set_of(&i.preferred_links, q);
        assert_eq!(all(&i, p), all(&m, 0), "соседи те же");
    }
    assert!(
        info(&navi, set.to_local(p, id).unwrap())
            .unwrap()
            .doors
            .iter()
            .any(|d| set.to_global(p, FormId(d.1)) == door)
    );
    rebuild::apply(&mut h, &mut plugin, navi).unwrap();
    h.commit();
    let bytes = plugin.to_bytes();
    let parsed = Plugin::parse(bytes.clone().into()).unwrap();
    assert_eq!(parsed.to_bytes(), bytes);
    // Checks: the edit adds no new errors (the master's navmeshes themselves may have had their own).
    let own: Vec<String> = {
        let w = World::build(&set).unwrap();
        check::check(&w, &set, Some(0))
            .into_iter()
            .filter(|x| x.navmesh == id || x.navmesh == other)
            .map(|x| format!("{} {:?}", x.navmesh, x.kind))
            .collect()
    };
    let changed = replace_plugin(&set, p, parsed);
    let now: Vec<String> = problems(&changed, p)
        .into_iter()
        .filter(|x| !before.contains(x) && !own.contains(x))
        .collect();
    assert!(now.is_empty(), "{now:#?}");
    h.undo(&mut plugin);
    assert_eq!(plugin.to_bytes(), original);
}

#[test]
fn create_navmesh() {
    let Some(set) = load(Some("Dwarfsphere.esp")) else {
        return;
    };
    let p = set.position("Dwarfsphere.esp").unwrap();
    let mut world = World::build(&set).unwrap();
    let cell = world.cell_at(GlobalId(0x3C), 4, -3).unwrap();
    let mut ed = Editor::new(&world, &set, p, None);
    let a = ed.create(cell).unwrap();
    let b = ed.create(cell).unwrap();
    assert_ne!(a, b);
    assert!(matches!(ed.edits(), Err(openck_world::navmesh::Error::Empty(_))));
    let (x, y) = (4.0 * 4096.0, -3.0 * 4096.0);
    for (n, dx) in [(a, 0.0), (b, 512.0)] {
        let v: Vec<u16> = [[0.0, 0.0], [256.0, 0.0], [0.0, 256.0], [256.0, 256.0]]
            .map(|d: [f32; 2]| {
                ed.add_vertex(n, [x + 1000.0 + dx + d[0], y + 1000.0 + d[1], 0.0])
                    .unwrap()
            })
            .to_vec();
        ed.add_triangle(n, [v[0], v[1], v[2]]).unwrap();
        ed.add_triangle(n, [v[1], v[2], v[3]]).unwrap();
    }
    // A ledge: the reverse end is the opposite one.
    let edge = |navmesh, triangle, edge| Edge {
        navmesh,
        triangle,
        edge,
    };
    ed.link(edge(a, 1, 0), edge(b, 0, 2), 1).unwrap();
    assert!(ed.link(edge(a, 1, 0), edge(b, 0, 0), 1).is_err());
    assert_eq!(ed.geometry(b).unwrap().link_of(0, 2).unwrap().kind, 2);
    let edits = ed.edits().unwrap();
    let mut plugin = set.plugins[p].plugin.clone();
    let original = plugin.to_bytes();
    let mut h = History::new();
    apply(&mut h, &mut plugin, edits).unwrap();
    let bytes = plugin.to_bytes();
    let back = Plugin::parse(bytes.clone().into()).unwrap();
    assert_eq!(back.to_bytes(), bytes);
    let fid = set.to_local(p, b).unwrap();
    let g = geometry_of(back.find_record(fid).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        (g.version, g.triangles.len(), g.grid.unwrap().divisor),
        (12, 2, 1)
    );
    assert!(back.hedr().unwrap().next_object_id & 0xFF_FFFF > fid.object_id());
    let cell_of = |id| openck_world::edit::container_cell(&back, id).unwrap().0;
    assert_eq!(set.to_global(p, cell_of(fid)), cell);
    let changed = replace_plugin(&set, p, back.clone());
    let bad: Vec<_> = problems(&changed, p)
        .into_iter()
        .filter(|x| x.starts_with(&format!("{a} ")) || x.starts_with(&format!("{b} ")))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
    world.put_navmesh(openck_world::CellPart {
        id: a,
        plugin: p,
        cell,
        deleted: false,
    });
    assert!(world.navmeshes_in(cell).contains(&a));
    h.undo(&mut plugin);
    assert_eq!(plugin.to_bytes(), original);
}

/// Deletion by the CK (samples 2027-01-01): `nav-A.esp` before, `nav-B.esp` after triangle 20 of 078DEB was deleted.
#[test]
fn delete_as_the_ck() {
    let Some(dir) = openck_testdata::ck_sample("2027-01-01-edits") else { return };
    let read = |n: &str| {
        let p = openck_esp::Plugin::open(dir.join(n)).unwrap();
        openck_world::navmesh::geometry_of(p.find_record(openck_esp::FormId(0x78DEB)).unwrap()).unwrap().unwrap()
    };
    let (mut ours, ck) = (read("nav-A.esp"), read("nav-B.esp"));
    ours.remove_triangle(20).unwrap();
    assert_eq!(ours.take_triangle(20), Some(64));
    ours.mark_reachable();
    ours.grid = openck_world::navmesh::grid::build(&ours);
    assert_eq!(ours.triangles, ck.triangles);
    assert_eq!(ours.cover_triangles, ck.cover_triangles);
    assert_eq!(ours.encode(), ck.encode(), "the whole NVNM, with the grid");
}
