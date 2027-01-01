//! Cut-off pieces of a navmesh go into navmeshes of their own as in the CK (samples 2027-01-01, `2027-01-01-edits`). The
//! samples are saved over each other: each is the state before the next one.

use std::collections::{BTreeMap, BTreeSet};

use openck_esp::{FormId, Plugin};
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_world::World;
use openck_world::navmesh::edit::Editor;
use openck_world::navmesh::navi::Rules;
use openck_world::navmesh::nvnm::Geometry;
use openck_world::navmesh::{NVMI, geometry_of, rebuild};

/// The game's files and a sample as the plugin after them.
fn load(sample: &str) -> Option<(PluginSet, usize)> {
    let sample = openck_testdata::ck_sample("2027-01-01-edits")?.join(sample);
    let data = openck_testdata::data_dir()?;
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS).iter().map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true)).collect();
    let name = "Dwarfsphere.esp";
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap().with_masters_of(name).ok()?;
    let set = PluginSet::load_files(&order, |n| if n.eq_ignore_ascii_case(name) { sample.clone() } else { data.join(n) }).unwrap();
    let p = set.plugins.iter().position(|l| l.entry.name.eq_ignore_ascii_case(name)).unwrap();
    Some((set, p))
}

fn meshes(p: &Plugin) -> BTreeMap<u32, Geometry> {
    p.records().into_iter().filter(|r| r.sig().0 == *b"NAVM").filter_map(|r| Some((r.form_id().0, geometry_of(r).unwrap()?))).collect()
}

fn sample(name: &str) -> BTreeMap<u32, Geometry> {
    meshes(&Plugin::open(openck_testdata::ck_sample("2027-01-01-edits").unwrap().join(name)).unwrap())
}

/// Delete triangles and save: the navmeshes that have changed, by local FormID, and the new ones in order.
fn cut(before: &str, navmesh: u32, triangles: &[usize]) -> Option<(BTreeMap<u32, Geometry>, Vec<u32>)> {
    let (set, p) = load(before)?;
    let world = World::build(&set).unwrap();
    let id = set.to_global(p, FormId(navmesh));
    let mut ed = Editor::new(&world, &set, p, None);
    let loose = ed.geometry(id).unwrap().loose();
    for t in triangles {
        ed.remove_triangle(id, *t).unwrap();
    }
    ed.compact().unwrap();
    ed.drop_loose(id, &loose).unwrap();
    let new: Vec<GlobalId> = ed.split(id).unwrap();
    let edits = ed.edits().unwrap();
    assert!(edits.iter().all(|e| e.unreached.is_empty()));
    let out = edits.iter().map(|e| (e.navmesh.0, geometry_of(&e.record).unwrap().unwrap())).collect();
    Some((out, new.into_iter().map(|g| set.to_local(p, g).unwrap().0).collect()))
}

/// Eleven pieces of an interior navmesh with doors: everything as the CK has written it, byte for byte.
#[test]
fn many_pieces_as_the_ck() {
    let Some((ours, new)) = cut("split-0.esp", 0x5A545E4, &[115, 107, 98, 92, 73, 60, 9, 6]) else { return };
    let (before, ck) = (sample("split-0.esp"), sample("split-A.esp"));
    assert_eq!(new, (0x5C56F32..=0x5C56F3C).collect::<Vec<_>>());
    assert_eq!(new, ck.keys().copied().filter(|i| !before.contains_key(i)).collect::<Vec<_>>());
    assert_eq!(ours.len(), 12);
    for (id, g) in &ours {
        assert!(g.encode() == ck[id].encode(), "{id:08X}");
    }
}

/// An exterior navmesh of Dragonborn.esm with 27 portals. Its numbers stay (ADR-0008), so the pieces are the CK's but in
/// another order. The CK has left some portals on one side only ⚠; ours lead back from both.
#[test]
fn portals_go_with_the_pieces() {
    let Some((ours, new)) = cut("split-A.esp", 0x403A832, &[78, 71, 38, 26, 11, 0]) else { return };
    let ck = sample("split-B.esp");
    assert_eq!(new, [0x5C56F3D, 0x5C56F3E, 0x5C56F3F]);
    let mine: BTreeSet<u32> = new.iter().copied().chain([0x403A832]).collect();
    let pieces = |all: &BTreeMap<u32, Geometry>| -> BTreeSet<BTreeSet<[[u32; 3]; 3]>> {
        let corners = |g: &Geometry, t: [u16; 3]| t.map(|v| g.vertices[usize::from(v)].map(f32::to_bits));
        mine.iter().map(|i| &all[i]).map(|g| g.triangles.iter().filter(|t| !g.degenerate(t)).map(|t| corners(g, t.vertices)).collect()).collect()
    };
    assert!(pieces(&ours) == pieces(&ck) && pieces(&ours).len() == 4);
    let mut count = 0;
    for id in &mine {
        let g = &ours[id];
        for (t, e) in (0..g.triangles.len()).flat_map(|t| (0..3).map(move |e| (t, e))) {
            let Some(l) = g.link_of(t, e) else { continue };
            count += 1;
            let back = &ours[&l.navmesh];
            assert!((0..3).any(|k| back.link_of(l.triangle as usize, k).is_some_and(|b| b.navmesh == *id && b.triangle as usize == t)), "{id:08X} {t}");
        }
        assert_eq!(g.edge_links.len(), (0..g.triangles.len()).flat_map(|t| (0..3).map(move |e| (t, e))).filter(|(t, e)| g.link_of(*t, *e).is_some()).count());
    }
    assert_eq!(count, 27);
    // The neighbours lead to no triangle that is not there any more.
    for g in ours.values() {
        assert!(g.edge_links.iter().filter(|l| mine.contains(&l.navmesh)).all(|l| (l.triangle as usize) < ours[&l.navmesh].triangles.len()));
    }
}

/// A piece of a master's navmesh that takes the transition with it. The old navmesh keeps its numbers (ADR-0008), the
/// new one and the neighbour are as in the CK.
#[test]
fn piece_of_a_master_as_the_ck() {
    let Some((ours, new)) = cut("nav-C.esp", 0xEE381, &[22, 21, 20, 19, 18, 0]) else { return };
    let ck = sample("nav-D.esp");
    assert_eq!(new, [0x5C4CCD9]);
    for id in [0x5C4CCD9, 0x78DEB] {
        assert!(ours[&id].encode() == ck[&id].encode(), "{id:08X}");
    }
    let old = &ours[&0xEE381];
    assert_eq!(old.triangles.len(), 23);
    assert_eq!(old.triangles.iter().filter(|t| !old.degenerate(t)).count(), ck[&0xEE381].triangles.len());
    assert_eq!(old.doors.len(), 1);
}

/// The NVMI of a master's navmesh beside an edited one, which the plugin has no version of.
#[test]
fn nvmi_of_the_whole_cell() {
    let Some((mut set, p)) = load("nav-A.esp") else { return };
    let navi = rebuild::navi_of(&set.plugins[p].plugin).unwrap().clone();
    let find = |r: &openck_esp::Record, id: u32| r.fields().unwrap().into_iter().find(|f| f.sig == NVMI && f.data[..4] == id.to_le_bytes()).map(|f| f.data.to_vec());
    let ck = find(&navi, 0xEE381).unwrap();
    assert!(set.record(p, GlobalId(0xEE381)).is_none());
    let mut without = navi.clone();
    without.set_fields(navi.fields().unwrap().into_iter().filter(|f| f.sig != NVMI || f.data[..4] != 0xEE381u32.to_le_bytes()).collect());
    rebuild::apply(&mut openck_history::History::new(), &mut set.plugins[p].plugin, without).unwrap();
    set.reindex(p).unwrap();
    let rebuilt = |edited: u32| find(&rebuild::rebuild_navi_after(&set, p, Rules::default(), |g| g.0 == edited).unwrap(), 0xEE381);
    assert_eq!(rebuilt(0), None, "its cell was not edited");
    assert_eq!(rebuilt(0x78DEB), Some(ck));
}

/// A master's navmesh that the plugin has a version of is no longer "not edited". The CK's NVMI, from a plugin of ours
/// that it has saved.
#[test]
fn nvmi_of_a_changed_navmesh_of_a_master() {
    let Some((mut set, p)) = load("../2027-01-01-world/ck-1.esp") else { return };
    let navi = rebuild::navi_of(&set.plugins[p].plugin).unwrap().clone();
    let find = |r: &openck_esp::Record| r.fields().unwrap().into_iter().find(|f| f.sig == NVMI && f.data[..4] == 0x79BBFu32.to_le_bytes()).map(|f| f.data.to_vec());
    let ck = find(&navi).unwrap();
    let mut without = navi.clone();
    without.set_fields(navi.fields().unwrap().into_iter().filter(|f| f.sig != NVMI || f.data[..4] != 0x79BBFu32.to_le_bytes()).collect());
    rebuild::apply(&mut openck_history::History::new(), &mut set.plugins[p].plugin, without).unwrap();
    set.reindex(p).unwrap();
    assert!(find(&rebuild::rebuild_navi(&set, p, Rules::default()).unwrap()) == Some(ck));
}

/// A triangle put between two free edges of a master's navmesh (A on three vertices, `tri-0 → tri-1`): the navmesh as the
/// CK has written it, byte for byte.
#[test]
fn a_new_triangle_as_the_ck() {
    let Some((set, p)) = load("tri-0.esp") else { return };
    let world = World::build(&set).unwrap();
    let id = set.to_global(p, FormId(0x78DEB));
    let mut ed = Editor::new(&world, &set, p, None);
    assert_eq!(ed.add_triangle(id, [53, 51, 49]).unwrap(), 64);
    ed.compact().unwrap();
    let edits = ed.edits().unwrap();
    let ours = edits.iter().find(|e| e.navmesh.0 == 0x78DEB).map(|e| geometry_of(&e.record).unwrap().unwrap()).unwrap();
    let ck = sample("tri-1.esp").remove(&0x78DEB).unwrap();
    assert_eq!(ours.triangles[64], ck.triangles[64]);
    assert_eq!(ours, ck);
}
