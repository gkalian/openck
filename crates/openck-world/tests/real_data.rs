//! The test set's world: worlds, cells, references, checks; moving a master's reference into a neighbouring cell
//! through a mod plugin, and undo.

use openck_esp::{CellPlace, RefGroup};
use openck_history::History;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_world::check::Problem;
use openck_world::*;

fn load() -> Option<PluginSet> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    Some(PluginSet::load(&data, &order).unwrap())
}

#[test]
fn world_of_set() {
    let Some(mut set) = load() else { return };
    let t = std::time::Instant::now();
    let world = World::build(&set).unwrap();
    eprintln!(
        "миров {}, ячеек {}, ссылок {} за {:?}",
        world.worlds.len(),
        world.cells.len(),
        world.refs.len(),
        t.elapsed()
    );
    // Tamriel: Skyrim.esm 0x3C, the persistent cell, Whiterun (Whiterun Exterior) around (4, -3).
    let tamriel = openck_plugins::GlobalId(0x3C);
    let w = &world.worlds[&tamriel];
    assert_eq!(w.edid, "Tamriel");
    let pc = w.persistent_cell.unwrap();
    assert!(matches!(world.cells[&pc].kind, CellKind::Persistent { .. }));
    let ext = world.exterior_cells(tamriel);
    eprintln!(
        "Tamriel: ячеек {}, постоянных ссылок {}",
        ext.len(),
        world.stored_refs(pc).len()
    );
    assert!(ext.len() > 10_000);
    // Every persistent world reference is visible in exactly one cell (or outside the grid).
    let shown: usize = ext
        .iter()
        .map(|c| world.refs_in(c.id).len() - world.stored_refs(c.id).len())
        .sum();
    let out_of_grid = world
        .stored_refs(pc)
        .iter()
        .filter(|r| world.shown_cell(&world.refs[r]).is_none())
        .count();
    eprintln!("постоянные: показаны в ячейках {shown}, вне сетки {out_of_grid}");
    assert_eq!(shown + out_of_grid, world.stored_refs(pc).len());
    // Interiors.
    let ints = world.interiors();
    eprintln!("интерьеров {}", ints.len());
    assert!(ints.iter().any(|c| c.edid == "WhiterunDragonsreach"));

    let ep = world
        .refs
        .values()
        .filter(|r| r.enable_parent.is_some())
        .count();
    let lk: usize = world.refs.values().map(|r| r.linked.len()).sum();
    let sc = world
        .refs
        .values()
        .filter(|r| r.transform.scale != 1.0)
        .count();
    eprintln!("enable parent {ep}, linked ref {lk}, масштаб ≠ 1 у {sc}");
    assert!(ep > 10_000 && lk > 10_000);
    // Checks.
    let t = std::time::Instant::now();
    let probs = check::check(&world, &set, &[]);
    let mut by: std::collections::BTreeMap<&str, usize> = Default::default();
    for p in &probs {
        let k = match p {
            Problem::ParentMissing { .. } => "enable parent нет",
            Problem::ParentNotRef { .. } => "enable parent не ссылка",
            Problem::ParentDeleted { .. } => "enable parent удалён",
            Problem::ParentCycle { .. } => "цикл enable parent",
            Problem::LinkMissing { .. } => "linked ref нет",
            Problem::LinkNotRef { .. } => "linked ref не ссылка",
            Problem::LinkDeleted { .. } => "linked ref удалён",
            Problem::OutOfCell { .. } => "вне своей ячейки",
        };
        *by.entry(k).or_default() += 1;
    }
    eprintln!("проверки за {:?}: {by:?}", t.elapsed());
    for p in probs
        .iter()
        .filter(|p| !matches!(p, Problem::OutOfCell { .. }))
        .take(10)
    {
        let r = &world.refs[&p.reference()];
        eprintln!("  {p:?} ({})", set.plugins[r.plugin].entry.name);
    }
    for p in probs
        .iter()
        .filter(|p| matches!(p, Problem::OutOfCell { .. }))
        .take(5)
    {
        let r = &world.refs[&p.reference()];
        eprintln!(
            "  {p:?} ({}) pos {:?}",
            set.plugins[r.plugin].entry.name, r.transform.pos
        );
    }
    assert!(
        !probs
            .iter()
            .any(|p| matches!(p, Problem::ParentCycle { .. }))
    );

    // Move: a temporary Skyrim.esm reference in Tamriel that no plugin touches, moved through
    // Dwarfsphere.esp into the neighbouring cell to the east.
    let Some(p) = set.position("Dwarfsphere.esp") else {
        return;
    };
    let skyrim = set.position("Skyrim.esm").unwrap();
    let pick = world
        .refs
        .values()
        .filter(|r| r.plugin == skyrim && !r.persistent && !r.deleted && r.sig.0 == *b"REFR")
        .filter(|r| set.chain(r.id).len() == 1)
        .filter_map(|r| {
            let CellKind::Exterior { world: w, x, y } = world.cells[&r.cell].kind else {
                return None;
            };
            (w == tamriel && grid_of(r.transform.pos[0], r.transform.pos[1]) == (x, y))
                .then_some((r, x, y))
        })
        .filter(|(_, x, y)| {
            world
                .cell_at(tamriel, x + 1, *y)
                .is_some_and(|c| set.record(p, c).is_none())
        })
        .min_by_key(|(r, _, _)| r.id);
    let (r, x, y) = pick.expect("нет подходящей ссылки");
    let r = r.clone();
    let before = set.plugins[p].plugin.to_bytes();
    let mut t = r.transform;
    t.pos[0] += CELL_SIZE;
    t.rotate_world(2, 0.5);
    t.scale = 1.5;
    let mv = edit::plan_move(&world, &set, p, r.id, t, None).unwrap();
    eprintln!(
        "перенос {} из ({x}, {y}) в ({}, {y}): копия ячейки {}, копия мира {}",
        r.id,
        x + 1,
        mv.new_cell.is_some(),
        mv.new_world.is_some()
    );
    assert!(mv.from.is_none());
    assert!(
        matches!(mv.new_cell, Some((_, CellPlace::Exterior { x: nx, y: ny, .. })) if nx == x + 1 && ny == y)
    );
    let to_cell = mv.to_cell;
    let mut h = History::new();
    let mut plugin = set.plugins[p].plugin.clone();
    let info = edit::apply_move(&mut h, &mut plugin, &set, p, mv).unwrap();
    assert_eq!(info.cell, to_cell);
    assert_eq!(info.transform, t);
    let local = set.to_local(p, r.id).unwrap();
    assert_eq!(
        edit::container_cell(&plugin, local),
        Some((set.to_local(p, to_cell).unwrap(), RefGroup::Temporary))
    );
    // After the edit the file reads and gives the same reference again.
    let re = openck_esp::Plugin::parse(plugin.to_bytes().into()).unwrap();
    let idx = re.index();
    let rec = re.record_at(&idx.by_id[&local]).unwrap();
    let back = ref_info(&set, p, rec, to_cell, false).unwrap();
    assert_eq!(back.transform, t);
    assert_eq!(back.base, r.base);
    // A second move of the same reference back: now it is already in the plugin.
    set.plugins[p].plugin = plugin;
    set.plugins[p].index = set.plugins[p].plugin.index();
    let mut world = world;
    world.put_ref(info);
    assert!(world.refs_in(to_cell).contains(&r.id));
    let mut t2 = t;
    t2.pos[0] -= CELL_SIZE;
    let mv2 = edit::plan_move(&world, &set, p, r.id, t2, None).unwrap();
    assert!(mv2.changes_cell());
    let mut plugin = set.plugins[p].plugin.clone();
    edit::apply_move(&mut h, &mut plugin, &set, p, mv2).unwrap();
    // Undoing both steps: byte for byte.
    h.undo(&mut plugin);
    h.undo(&mut plugin);
    assert!(plugin.to_bytes() == before, "откат дал другие байты");

    // The checks catch planted errors: a reference not in its cell, an enable parent cycle, a broken link.
    let mut bad = world.refs[&r.id].clone();
    bad.transform.pos[0] += 3.0 * CELL_SIZE;
    bad.enable_parent = Some(EnableParent {
        parent: r.id,
        flags: 0,
    });
    bad.linked.push(Linked {
        keyword: None,
        target: openck_plugins::GlobalId(0x00FF_FFF0),
    });
    world.put_ref(bad);
    let probs = check::check(&world, &set, &[p]);
    eprintln!("подстроенные: {probs:?}");
    assert!(probs.iter().any(|x| matches!(x, Problem::OutOfCell { .. })));
    assert!(
        probs
            .iter()
            .any(|x| matches!(x, Problem::ParentCycle { refs } if refs == &vec![r.id]))
    );
    assert!(
        probs
            .iter()
            .any(|x| matches!(x, Problem::LinkMissing { .. }))
    );
}
