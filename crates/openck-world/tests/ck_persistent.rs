//! CK sample (2026-12-05, `2026-12-04-edits`, pack-F.esp → pack-G.esp): the location of package
//! `DwarfSphereQ01PIdle01` was changed to interior reference `613D0B`; the CK made it persistent. `plan_persistent` +
//! `apply_move` give the same: the flag, the end of the persistent group, the same body. The CK's order of the
//! temporary
//! group differs from save to save, so it is not compared.
use openck_esp::{FormId, GroupType, Plugin};
use openck_history::History;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_world::*;

/// FormIDs of the records of the cell's groups (8 is persistent, 9 temporary) and the reference body.
fn groups(p: &Plugin, cell: FormId, r: FormId) -> (Vec<u32>, Vec<u32>, Vec<u8>, u32) {
    let (mut per, mut tmp, mut body, mut flags) = (Vec::new(), Vec::new(), Vec::new(), 0);
    p.visit(|g, rec| {
        let Some(last) = g.last().filter(|x| x.label_form_id() == cell) else { return };
        match last.group_type {
            GroupType::CellPersistent => per.push(rec.form_id().0),
            GroupType::CellTemporary => tmp.push(rec.form_id().0),
            _ => return,
        }
        if rec.form_id() == r {
            body = rec.fields().unwrap().iter().flat_map(|f| f.data.to_vec()).collect();
            flags = rec.header.flags.0;
        }
    });
    (per, tmp, body, flags)
}

#[test]
fn becomes_persistent_like_ck() {
    let Some(d) = openck_testdata::ck_sample("2026-12-04-edits") else { return };
    let (Ok(before), Ok(after)) = (Plugin::open(d.join("pack-F.esp")), Plugin::open(d.join("pack-G.esp"))) else { return };
    let Some(data) = openck_testdata::data_dir() else { return };
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let Ok(order) = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap().with_masters_of("Dwarfsphere.esp") else { return };
    let mut set = PluginSet::load(&data, &order).unwrap();
    let p = set.plugins.iter().position(|l| l.entry.name.eq_ignore_ascii_case("Dwarfsphere.esp")).unwrap();
    set.plugins[p].plugin = before;
    set.plugins[p].index = set.plugins[p].plugin.index();
    let world = World::build(&set).unwrap();
    let (cell, r) = (FormId(0x0550_6BFD), FormId(0x0561_3D0B));
    let g = set.to_global(p, r);
    let mv = edit::plan_persistent(&world, &set, p, g, None).unwrap().expect("ссылка уже постоянная");
    let mut plugin = set.plugins[p].plugin.clone();
    let orig = plugin.to_bytes();
    let mut h = History::new();
    let info = edit::apply_move(&mut h, &mut plugin, &set, p, mv).unwrap();
    assert!(info.persistent);
    eprintln!("ссылка {} стала постоянной", info.id);
    let (ours, theirs, was) = (groups(&plugin, cell, r), groups(&after, cell, r), groups(&set.plugins[p].plugin, cell, r));
    assert_eq!(ours.0, theirs.0, "постоянная группа");
    assert_eq!(ours.2, theirs.2, "тело ссылки");
    assert_eq!(ours.3, theirs.3, "флаги");
    let rest: Vec<u32> = was.1.iter().copied().filter(|x| *x != r.0).collect();
    assert_eq!(ours.1, rest, "временная группа — прежняя без ссылки");
    h.undo(&mut plugin);
    assert!(plugin.to_bytes() == orig, "откат");
}
