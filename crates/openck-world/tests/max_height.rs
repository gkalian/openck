//! Max height data of the game's cells and worlds against ours (docs/formats/max-height.md).

use openck_data::DataFs;
use openck_plugins::{GlobalId, LoadOrder, PluginSet};
use openck_world::collision::Collider;
use openck_world::max_height::MaxHeights;
use openck_world::{CellKind, World};

fn field(set: &PluginSet, g: GlobalId, sig: &[u8; 4]) -> Option<Vec<u8>> {
    Some(set.winner(g)?.1.fields().ok()?.iter().find(|f| f.sig.0 == *sig)?.data.to_vec())
}

#[test]
fn as_in_the_game() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let order = LoadOrder::build(&data, &[], &[]).unwrap().with_masters_of("Skyrim.esm").unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(data.parent().unwrap(), &order).unwrap();
    let world = World::build(&set).unwrap();
    let col = Collider::new(&set, &fs, &world);

    // The rough numbers of a world out of the exact ones of its cells.
    let (mut same, mut all) = (0, 0);
    for w in world.worlds.values() {
        let Some(m) = field(&set, w.id, b"MHDT") else { continue };
        let n = |k: usize| i32::from(i16::from_le_bytes([m[k * 2], m[k * 2 + 1]]));
        let (x0, y0, x1, y1) = (n(0), n(1), n(2), n(3));
        let bound = |sig: &[u8; 4]| field(&set, w.id, sig).map(|b| [0, 4].map(|k| f32::from_le_bytes(b[k..k + 4].try_into().unwrap()) / 4096.0));
        eprintln!("{}: {:?}, NAM0 {:?}, NAM9 {:?}", w.edid, (x0, y0, x1, y1), bound(b"NAM0"), bound(b"NAM9"));
        assert_eq!(m.len(), 8 + 4 * ((x1 - x0 + 1) * (y1 - y0 + 1)) as usize, "{}", w.edid);
        for (x, y) in (x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (x, y))) {
            let at = 8 + 4 * ((x - x0) * (y1 - y0 + 1) + y - y0) as usize;
            let theirs = &m[at..at + 4];
            let Some(h) = world.cell_at(w.id, x, y).and_then(|c| field(&set, c, b"MHDT")).and_then(|b| MaxHeights::decode(&b)) else { continue };
            if theirs == [0; 4] {
                continue;
            }
            all += 1;
            // The CK takes them before the exact ones are rounded up.
            let under = MaxHeights { quarters: h.quarters.map(|z| z - 1), ..h.clone() };
            let (hi, lo) = (h.rough().unwrap(), under.rough().unwrap());
            same += usize::from((0..4).all(|k| theirs[k] == hi[k] || theirs[k] == lo[k]));
        }
    }
    eprintln!("миры: {same} из {all} ячеек");
    assert!(same == all && all > 4000);

    let (mut cells, mut exact, mut near, mut squares, mut higher) = (0, 0, 0, 0, 0);
    for c in world.cells.values().filter(|c| matches!(c.kind, CellKind::Exterior { world, .. } if world == GlobalId(0x3C))).step_by(130) {
        let CellKind::Exterior { world: w, x, y } = c.kind else { continue };
        let Some(theirs) = field(&set, c.id, b"MHDT").and_then(|b| MaxHeights::decode(&b)) else { continue };
        let (mut soup, mut rep) = col.cell(c.id).unwrap();
        for (dx, dy) in (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y))) {
            if let Some(n) = world.cell_at(w, x + dx, y + dy).filter(|n| *n != c.id) {
                col.add_refs(n, &mut soup, &mut rep).unwrap();
            }
        }
        let water = openck_world::water::level(&world, &set, c.id);
        let Ok(ours) = MaxHeights::of(&soup, x, y, water) else { continue };
        cells += 1;
        for (a, b) in ours.over.iter().zip(&theirs.over) {
            let d = (ours.base + f32::from(*a) * 128.0 - theirs.base - f32::from(*b) * 128.0) / 128.0;
            squares += 1;
            exact += usize::from(d == 0.0);
            near += usize::from(d.abs() <= 1.0);
            higher += usize::from(d > 0.0);
        }
    }
    let share = |n: usize| 100.0 * n as f64 / squares as f64;
    eprintln!("{cells} ячеек: точно {:.1} %, до шага {:.1} %, выше {:.1} %", share(exact), share(near), share(higher));
    assert!(cells > 50 && share(exact) > 90.0 && share(near) > 95.0);
}
