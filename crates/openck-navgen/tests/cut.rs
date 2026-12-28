//! The generator without Recast on cells of the game: how much of Bethesda's mesh it covers, how much of it is outside
//! that mesh, and how long it takes (docs/formats/navmesh.md).
include!("common/mod.rs");
use openck_navgen::build_cut;
use openck_navgen::cut::Settings;

fn area(t: &Tri) -> f64 {
    let v = t.map(glam::Vec3::from);
    f64::from((v[1] - v[0]).cross(v[2] - v[0]).length()) * 0.5
}

#[test]
fn cells_of_the_game() {
    let Some(g) = Game::load() else { return };
    let col = Collider::new(&g.set, &g.fs, &g.world);
    let inside = |name: &str| g.world.interiors().into_iter().find(|c| c.edid == name).map(|c| c.id);
    let tamriel = GlobalId(0x3C);
    let mut cells: Vec<(String, GlobalId)> = ["Mistwatch01", "Yngvild02", "WhiterunHouseBattleBorn", "WindhelmWarehouse", "WarehouseTraps", "RiverwoodSleepingGiantInn", "BleakFallsBarrow01"].into_iter().filter_map(|n| Some((n.into(), inside(n)?))).collect();
    cells.extend([(5, -11), (6, -2), (-10, 5)].into_iter().filter_map(|(x, y)| Some((format!("{x}, {y}"), g.world.cell_at(tamriel, x, y)?))));
    assert!(cells.len() >= 8);
    let next = AtomicUsize::new(0);
    let sums = std::sync::Mutex::new(Vec::new());
    // The slowest first: they set the time of the whole.
    cells.reverse();
    cells.sort_by_key(|c| c.0 != "BleakFallsBarrow01");
    let one = |name: &str, id: GlobalId| {
        let mut theirs: Vec<Tri> = Vec::new();
        for n in g.world.navmeshes_in(id) {
            let Some(Ok(Some(q))) = g.set.winner(*n).map(|(_, r)| openck_world::navmesh::geometry_of(r)) else { continue };
            theirs.extend(q.triangles.iter().filter(|t| !q.degenerate(t)).map(|t| t.vertices.map(|v| q.vertices[usize::from(v)])));
        }
        let (soup, place, seeds) = cell(&col, &g.world, &g.set, id).unwrap();
        for how in [Settings::default(), Settings { height_map: Some(64.0), ..Default::default() }] {
            if how.height_map.is_some() && !matches!(place, openck_navgen::Area::Cell { .. }) {
                continue;
            }
            let start = std::time::Instant::now();
            let m = build_cut(&soup, place, &seeds, &how).unwrap();
            let took = start.elapsed();
            let ours: Vec<Tri> = (0..m.triangles.len()).map(|t| m.corners(t)).collect();
            let share = |a: &[Tri], b: &[Tri]| {
                let at = Index::new(b.to_vec());
                let p: Vec<[f32; 3]> = a.iter().flat_map(points).collect();
                p.iter().filter(|p| at.covers(**p, 64.0)).count() as f64 / p.len().max(1) as f64
            };
            let (covered, inside) = (share(&theirs, &ours), share(&ours, &theirs));
            eprintln!("{name} {:?}: {} triangles of {}, area {:.0}k of {:.0}k, covers {:.1} %, inside theirs {:.1} %, {} parts, collision {}, {took:.1?}", how.height_map, ours.len(), theirs.len(), ours.iter().map(area).sum::<f64>() / 1e3, theirs.iter().map(area).sum::<f64>() / 1e3, covered * 100.0, inside * 100.0, m.parts().iter().collect::<std::collections::HashSet<_>>().len(), soup.triangles.len());
            sums.lock().unwrap().push(covered);
        }
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some((name, id)) = cells.get(next.fetch_add(1, Ordering::Relaxed)) {
                    one(name, *id);
                }
            });
        }
    });
    let sums = sums.into_inner().unwrap();
    let mean = sums.iter().sum::<f64>() / sums.len() as f64;
    eprintln!("mean {mean:.3}");
    assert!(mean > 0.87 && sums.iter().all(|s| *s > 0.78));
}
