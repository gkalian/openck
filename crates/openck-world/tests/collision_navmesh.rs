//! Game navmeshes must lie on the collision floor. This checks Havok parsing, units, body and reference rotations and
//! landscape at once. Next to it is a control: the same collision, deliberately broken, must not match.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use openck_world::collision::{Collider, Soup};
use openck_data::DataFs;
use openck_world::navmesh::geometry_of;
use openck_plugins::{GlobalId, LoadOrder, PluginSet};
use openck_world::{CellKind, World};

#[derive(Default)]
struct Out {
    gaps: Vec<f32>,
    none: usize,
    shifted: [usize; 3],
    n: usize,
    broken: BTreeMap<String, usize>,
    bad: Vec<(f32, String, usize)>,
}

#[test]
fn navmesh_lies_on_collision() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let all = LoadOrder::build(&data, &[("Dwarfsphere.esp".into(), true)], &[]).unwrap();
    let order = all.with_masters_of("Dwarfsphere.esp").unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(data.parent().unwrap(), &order).unwrap();
    let world = World::build(&set).unwrap();
    let col = Collider::new(&set, &fs, &world);
    let mut cells: Vec<GlobalId> = world
        .cells
        .values()
        .filter(|c| !c.deleted && !matches!(c.kind, CellKind::Persistent { .. }) && !world.navmeshes_in(c.id).is_empty())
        .map(|c| c.id)
        .collect();
    cells.sort();
    let next = AtomicUsize::new(0);
    let parts: Vec<[Out; 2]> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..8).map(|_| s.spawn(|| worker(&set, &world, &col, &cells, &next))).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (k, name) in ["интерьеры", "экстерьеры"].into_iter().enumerate() {
        let mut all = Out::default();
        for p in &parts {
            all.gaps.extend(&p[k].gaps);
            all.none += p[k].none;
            all.n += p[k].n;
            for i in 0..3 {
                all.shifted[i] += p[k].shifted[i];
            }
            for (x, n) in &p[k].broken {
                *all.broken.entry(x.clone()).or_default() += n;
            }
            all.bad.extend(p[k].bad.iter().cloned());
        }
        let within = |d: f32| all.gaps.iter().filter(|g| g.abs() <= d).count() as f64 * 100.0 / all.n as f64;
        eprintln!(
            "{name}: точек {}, пола нет {}; в пределах 8: {:.2} %, 16: {:.2} %, 32: {:.2} %, 64: {:.2} %",
            all.n, all.none, within(8.0), within(16.0), within(32.0), within(64.0)
        );
        let c = all.shifted.map(|x| x as f64 * 100.0 / all.n as f64);
        eprintln!("   контроль (в пределах 16): сдвиг на 64 вверх {:.2} %, поворот плана 90° {:.2} %, масштаб 70→64 {:.2} %", c[0], c[1], c[2]);
        eprintln!("   моделей нет: {:?}", all.broken.iter().take(4).collect::<Vec<_>>());
        all.bad.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.bad.iter().take(8).for_each(|b| eprintln!("   хуже всех: {} — {:.0} % из {} точек", b.1, b.0 * 100.0, b.2));
        assert!(all.n > 1000);
        // The thresholds are plausibility, not fitting: a floor almost everywhere, the broken collision noticeably
        // worse.
        assert!(within(32.0) > 90.0, "{name}");
        assert!(c.iter().all(|x| *x < within(16.0) - 20.0), "{name}: контроль не отличается");
    }
}

fn worker(set: &PluginSet, world: &World, col: &Collider, cells: &[GlobalId], next: &AtomicUsize) -> [Out; 2] {
    let mut out = [Out::default(), Out::default()];
    while let Some(&cell) = cells.get(next.fetch_add(1, Ordering::Relaxed)) {
        let info = &world.cells[&cell];
        // There are thousands of exteriors: every sixth cell.
        if matches!(info.kind, CellKind::Exterior { .. }) && cell.0 % 6 != 0 {
            continue;
        }
        let (mut soup, mut rep) = col.cell(cell).unwrap();
        if let CellKind::Exterior { world: w, x, y } = info.kind {
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                if let Some(n) = world.cell_at(w, x + dx, y + dy) {
                    col.add_refs(n, &mut soup, &mut rep).unwrap();
                }
            }
        }
        let o = &mut out[usize::from(info.kind != CellKind::Interior)];
        rep.broken.into_iter().for_each(|(_, p)| *o.broken.entry(p).or_default() += 1);
        let (mut good, mut n) = (0, 0);
        for &nv in world.navmeshes_in(cell) {
            let Some((_, rec)) = set.winner(nv) else { continue };
            let Ok(Some(g)) = geometry_of(rec) else { continue };
            for t in &g.triangles {
                // The middle of a triangle: vertices lie on the floor edges, where the intersection is ambiguous.
                let c: [f32; 3] =
                    std::array::from_fn(|k| t.vertices.iter().map(|v| g.vertices[*v as usize][k]).sum::<f32>() / 3.0);
                let near = |p| soup.gap(p).is_some_and(|g: f32| g.abs() <= 16.0);
                n += 1;
                match soup.gap(c) {
                    Some(g) => {
                        o.gaps.push(g);
                        good += usize::from(g.abs() <= 32.0);
                    }
                    None => o.none += 1,
                }
                o.shifted[0] += usize::from(near([c[0], c[1], c[2] + 64.0]));
                o.shifted[1] += usize::from(near(turn(c, info.kind, &soup)));
                o.shifted[2] += usize::from(near(scaled(c, info.kind)));
            }
        }
        o.n += n;
        if n >= 20 {
            o.bad.push((good as f32 / n as f32, format!("{} {cell}", info.edid), n));
        }
    }
    out
}

fn origin(k: CellKind) -> [f32; 2] {
    match k {
        CellKind::Exterior { x, y, .. } => [x as f32 * 4096.0 + 2048.0, y as f32 * 4096.0 + 2048.0],
        _ => [0.0; 2],
    }
}

/// A point rotated in plan by 90° around the cell centre is the same as rotated collision.
fn turn(c: [f32; 3], k: CellKind, _: &Soup) -> [f32; 3] {
    let o = origin(k);
    [o[0] - (c[1] - o[1]), o[1] + (c[0] - o[0]), c[2]]
}

/// A different Havok unit (64 instead of 69.99).
fn scaled(c: [f32; 3], k: CellKind) -> [f32; 3] {
    let (o, f) = (origin(k), 69.99125 / 64.0);
    [o[0] + (c[0] - o[0]) * f, o[1] + (c[1] - o[1]) * f, c[2] * f]
}
