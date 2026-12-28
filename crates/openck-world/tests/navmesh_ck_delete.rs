//! CK sample (2026-12-05, `2026-12-04-edits/ext-D.esp`): 13 Skyrim.esm navmeshes deleted in
//! AngasMillEdge, the CK
//! removed the transitions into them from the navmeshes of neighbouring cells. `clear_link` repeats this byte for byte.
//! Needs this
//! file as Dwarfsphere.esp in Data; without it the test exits silently.
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};

#[test]
fn neighbours_of_deleted_navmeshes() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let Ok(order) = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap().with_masters_of("Dwarfsphere.esp") else { return };
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.plugins.iter().position(|l| l.entry.name.eq_ignore_ascii_case("Dwarfsphere.esp")).unwrap();
    let deleted: Vec<u32> = (0x0F9497..=0x0F94A3).collect();
    if set.record(p, GlobalId(deleted[0])).is_none() {
        return;
    }
    for id in [0x0F942Bu32, 0x0F9462, 0x0F9465, 0x0F9496] {
        let g = GlobalId(id);
        let q = (0..p).rev().find(|&q| set.record(q, g).is_some()).unwrap();
        let mut ours = openck_world::navmesh::geometry_of(set.record(q, g).unwrap()).unwrap().unwrap();
        let theirs = openck_world::navmesh::geometry_of(set.record(p, g).unwrap()).unwrap().unwrap();
        loop {
            let next = (0..ours.triangles.len()).flat_map(|t| (0..3).map(move |e| (t, e))).find(|&(t, e)| {
                ours.link_of(t, e).is_some_and(|l| deleted.contains(&l.navmesh))
            });
            let Some((t, e)) = next else { break };
            ours.clear_link(t, e).unwrap();
        }
        assert!(ours == theirs, "{id:06X}");
    }
}
