//! The NVMI island by the CK rule against finished ones: mods built by the current CK.
use openck_world::navmesh::navi::NavmeshInfo;

type Sheet<'a> = (&'a [[f32; 3]], &'a [[u16; 3]]);

#[test]
fn islands_of_mods() {
    let Some(d) = openck_testdata::data_dir() else { return };
    let Ok(b) = std::fs::read(d.join("legacyorsinium.esm")) else { return };
    let p = openck_esp::Plugin::parse(b.into()).unwrap();
    let mut geo = std::collections::HashMap::new();
    for r in p.records().iter().filter(|r| r.sig().0 == *b"NAVM") {
        if let Ok(Some(g)) = openck_world::navmesh::geometry_of(r) {
            geo.insert(r.form_id().0, g);
        }
    }
    let (mut theirs, mut same, mut close) = (0, 0, 0);
    for r in p.records().iter().filter(|r| r.sig().0 == *b"NAVI") {
        for x in r.fields().unwrap().iter().filter(|x| x.sig.0 == *b"NVMI") {
            let Ok(i) = NavmeshInfo::decode(&x.data) else { continue };
            let (Some(t), Some(g)) = (&i.island, geo.get(&i.navmesh)) else { continue };
            theirs += 1;
            let tris: Vec<[u16; 3]> = g.triangles.iter().map(|t| t.vertices).collect();
            let Some(o) = openck_world::navmesh::bounds::island(&g.vertices, &tris) else { continue };
            // The bounds are the navmesh's; the CK takes the island vertices before the last vertex snapping in
            // Finalize.
            assert!((0..3).all(|k| (t.min[k] - o.min[k]).abs() < 0.01 && (t.max[k] - o.max[k]).abs() < 0.01));
            same += usize::from(t.triangles == o.triangles && t.vertices.len() == o.vertices.len());
            close += usize::from(t.triangles == o.triangles && t.vertices.iter().zip(&o.vertices).all(|(a, b)| (0..3).all(|k| (a[k] - b[k]).abs() < 3.0)));
        }
    }
    eprintln!("островов {theirs}: та же топология {same}, и вершины в пределах 3 — {close}");
    assert!(theirs > 600 && close * 100 > theirs * 75);
}

#[test]
fn simple_cases() {
    // A square of two triangles with a vertex in the middle of a side: the middle vertex goes away, the square stays.
    let v = [[0.0, 0.0, 0.0], [50.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 100.0, 0.0], [0.0, 100.0, 0.0], [50.0, 50.0, 0.0]];
    let t = [[0, 1, 5], [1, 2, 5], [2, 3, 5], [3, 4, 5], [4, 0, 5]];
    let i = openck_world::navmesh::bounds::island(&v, &t).unwrap();
    assert!(i.triangles.len() <= 3 && i.vertices.len() <= 5);
    assert!(openck_world::navmesh::bounds::island(&v, &[[0, 1, 9]]).is_none());
    assert!(openck_world::navmesh::bounds::island(&[], &[]).is_none());
}

/// Which navmeshes of a cell get an island: a single one does not; separate bounds mean bounds only for everyone except
/// the last; overlapping ones (closer than 360 in height) get a hull, except the navmesh with the largest hull (of
/// equal
/// ones, the last).
#[test]
fn cell_rule() {
    use openck_world::navmesh::bounds::cell_islands;
    let sq = |x: f32, z: f32| vec![[x, 0.0, z], [x + 100.0, 0.0, z], [x + 100.0, 100.0, z], [x, 100.0, z]];
    let t: &[[u16; 3]] = &[[0, 1, 2], [0, 2, 3]];
    let (a, far, near, high) = (sq(0.0, 0.0), sq(500.0, 0.0), sq(50.0, 300.0), sq(0.0, 400.0));
    assert_eq!(cell_islands(&[(&a, t)]), vec![None]);
    let r = cell_islands(&[(&a, t), (&far, t), (&high, t)]);
    assert!(r[2].is_none());
    let i = r[0].as_ref().unwrap();
    assert!(i.triangles.is_empty() && i.vertices.is_empty() && i.min == [0.0; 3] && i.max == [100.0, 100.0, 0.0]);
    assert_eq!(r[1].as_ref().unwrap().min, [500.0, 0.0, 0.0]);
    let r = cell_islands(&[(&a, t), (&near, t)]);
    assert!(r[1].is_none());
    let i = r[0].as_ref().unwrap();
    assert!(!i.triangles.is_empty() && i.min == [0.0; 3]);
    // The first one's hull is larger: it is left without an island.
    let v = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 100.0, 0.0], [50.0, 150.0, 0.0], [0.0, 100.0, 0.0]];
    let r = cell_islands(&[(&v, &[[0, 1, 2], [0, 2, 3], [0, 3, 4]]), (&near, t)]);
    assert!(r[0].is_none() && r[1].is_some());
}

/// The cell rule against islands written by the current CK: the cell's navmeshes come from the mod itself, in record
/// order.
#[test]
fn cell_rule_of_mods() {
    let Some(d) = openck_testdata::data_dir() else { return };
    let Ok(b) = std::fs::read(d.join("legacyorsinium.esm")) else { return };
    let p = openck_esp::Plugin::parse(b.into()).unwrap();
    let mut cells: std::collections::BTreeMap<String, Vec<(u32, openck_world::navmesh::Geometry)>> = Default::default();
    for r in p.records().iter().filter(|r| r.sig().0 == *b"NAVM" && !r.header.flags.has(openck_esp::RecordFlags::DELETED)) {
        if let Ok(Some(g)) = openck_world::navmesh::geometry_of(r) {
            cells.entry(format!("{:?}", g.parent)).or_default().push((r.form_id().0, g));
        }
    }
    let mut info = std::collections::HashMap::new();
    for r in p.records().iter().filter(|r| r.sig().0 == *b"NAVI") {
        for x in r.fields().unwrap().iter().filter(|x| x.sig.0 == *b"NVMI") {
            if let Ok(i) = NavmeshInfo::decode(&x.data) {
                info.insert(i.navmesh, i);
            }
        }
    }
    let (mut all, mut has, mut both, mut same) = (0, 0, 0, 0);
    for list in cells.values().filter(|l| l.iter().all(|(id, _)| info.contains_key(id))) {
        let tris: Vec<Vec<[u16; 3]>> = list.iter().map(|(_, g)| g.triangles.iter().map(|t| t.vertices).collect()).collect();
        let refs: Vec<Sheet> = list.iter().zip(&tris).map(|((_, g), t)| (&g.vertices[..], &t[..])).collect();
        for ((id, _), o) in list.iter().zip(openck_world::navmesh::bounds::cell_islands(&refs)) {
            let t = &info[id].island;
            all += 1;
            has += usize::from(t.is_some() == o.is_some());
            if let (Some(t), Some(o)) = (t, &o) {
                both += 1;
                same += usize::from(t.triangles == o.triangles && (0..3).all(|k| (t.min[k] - o.min[k]).abs() < 0.01 && (t.max[k] - o.max[k]).abs() < 0.01));
            }
        }
    }
    eprintln!("навмешей {all}: есть ли остров — совпало {has}; островов {both}, та же топология и габариты {same}");
    assert!(all > 800 && has * 100 >= all * 99 && same * 100 >= both * 98);
}
