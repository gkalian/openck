//! Which navmeshes of a cell have an NVMI island and what it is: the CK rule (`bounds::cell_islands`) against what the
//! plugin has.
//! A cell's navmeshes are taken only from the plugin itself, in record order. `cargo run --release -p openck-world
//! --example island_rule -- Skyrim.esm`
use openck_world::navmesh::navi::NavmeshInfo;
use openck_world::navmesh::nvnm::Parent;
use std::collections::HashMap;

type Own = (u32, Vec<[f32; 3]>, Vec<[u16; 3]>);
type Sheet<'a> = (&'a [[f32; 3]], &'a [[u16; 3]]);

fn main() {
    let name = std::env::args().nth(1).unwrap_or("legacyorsinium.esm".into());
    let d = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let p = openck_esp::Plugin::parse(std::fs::read(d.join(&name)).unwrap().into()).unwrap();
    let key = |p: Parent| match p { Parent::Grid { world, x, y } => (world, x as i32, y as i32), Parent::Cell(c) => (c, i32::MIN, 0) };
    let mut cells: HashMap<(u32, i32, i32), Vec<Own>> = HashMap::new();
    for r in p.records().iter().filter(|r| r.sig().0 == *b"NAVM" && !r.header.flags.has(openck_esp::RecordFlags::DELETED)) {
        if let Ok(Some(g)) = openck_world::navmesh::geometry_of(r) {
            cells.entry(key(g.parent)).or_default().push((r.form_id().0, g.vertices.clone(), g.triangles.iter().map(|t| t.vertices).collect()));
        }
    }
    let t0 = std::time::Instant::now();
    let mut info: HashMap<u32, NavmeshInfo> = HashMap::new();
    for r in p.records().iter().filter(|r| r.sig().0 == *b"NAVI") {
        for x in r.fields().unwrap().iter().filter(|x| x.sig.0 == *b"NVMI") {
            if let Ok(i) = NavmeshInfo::decode(&x.data) {
                info.insert(i.navmesh, i);
            }
        }
    }
    // Navmeshes: has an island matched; empty matched; bounds; the same topology.
    let (mut all, mut has, mut empty, mut bounds, mut topo, mut cells_ok, mut cells_all) = (0, 0, 0, 0, 0, 0, 0);
    let mut shown = 0;
    for list in cells.values() {
        if list.iter().any(|(id, ..)| !info.contains_key(id)) {
            continue;
        }
        let refs: Vec<Sheet> = list.iter().map(|(_, v, t)| (&v[..], &t[..])).collect();
        let ours = openck_world::navmesh::bounds::cell_islands(&refs);
        let mut ok = true;
        for ((id, ..), o) in list.iter().zip(&ours) {
            let t = &info[id].island;
            all += 1;
            has += usize::from(t.is_some() == o.is_some());
            ok &= t.is_some() == o.is_some();
            if let (Some(t), Some(o)) = (t, o) {
                empty += usize::from(t.triangles.is_empty() == o.triangles.is_empty());
                bounds += usize::from((0..3).all(|k| (t.min[k] - o.min[k]).abs() < 0.01 && (t.max[k] - o.max[k]).abs() < 0.01));
                topo += usize::from(t.triangles == o.triangles);
            }
        }
        cells_all += 1;
        cells_ok += usize::from(ok);
        if !ok && shown < 6 {
            shown += 1;
            eprintln!("есть {:?}, ждали {:?}: {:?}", list.iter().map(|(id, ..)| info[id].island.is_some()).collect::<Vec<_>>(), ours.iter().map(|o| o.is_some()).collect::<Vec<_>>(), list.iter().map(|(id, ..)| format!("{id:08X}")).collect::<Vec<_>>());
        }
    }
    eprintln!("время: {:?}", t0.elapsed());
    let both = info.values().filter(|i| i.island.is_some()).count();
    println!("{name}: ячеек сошлось {cells_ok}/{cells_all}; навмешей: есть ли остров {has}/{all}; у островов (их {both} в NAVI) пустота {empty}, габариты {bounds}, топология {topo}");
}
