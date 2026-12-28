//! Rooms, portals and lighting of all interiors: the rules against Bethesda's and mods' data.

use std::collections::BTreeMap;

use openck_plugins::{LoadOrder, PluginSet};
use openck_world::lighting::{self, Lighting};
use openck_world::rooms::{Problem, Rooms};
use openck_world::{CellKind, World};

#[test]
fn interiors() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let mods = ["Dwarfsphere.esp", "legacyorsinium.esm"].map(|n| (n.to_string(), true));
    let order = LoadOrder::build(&data, &mods, &openck_plugins::parse_ccc(&ccc)).unwrap();
    let set = match PluginSet::load(&data, &order) {
        Ok(s) => s,
        Err(e) => panic!("{e}"),
    };
    let world = World::build(&set).unwrap();
    let (mut rooms, mut portals, mut ends, mut near, mut swapped, mut cells) = (0, 0, 0, 0, 0, 0);
    let mut problems: BTreeMap<String, usize> = BTreeMap::new();
    let mut light: BTreeMap<String, usize> = BTreeMap::new();
    let (mut lit, mut bytes) = (0, 0);
    let (mut in_room, mut refs) = (0, 0);
    for c in world.interiors() {
        let r = Rooms::of_cell(&world, &set, c.id);
        cells += usize::from(!r.rooms.is_empty());
        rooms += r.rooms.len();
        portals += r.portals.len();
        for p in &r.portals {
            for e in p.rooms.into_iter().flatten() {
                let Some(x) = r.rooms.get(&e) else { continue };
                ends += 1;
                near += usize::from(x.distance(p.transform.pos) <= 64.0);
                // Control: a room with swapped sides.
                let mut y = x.clone();
                y.half.rotate_left(1);
                swapped += usize::from(y.distance(p.transform.pos) <= 64.0);
            }
        }
        if !r.rooms.is_empty() {
            for id in world.refs_in(c.id) {
                let x = &world.refs[&id];
                if x.sig.0 == *b"ACHR" && !x.deleted && !x.disabled {
                    refs += 1;
                    in_room += usize::from(r.room_at([x.transform.pos[0], x.transform.pos[1], x.transform.pos[2] + 32.0]).is_some());
                }
            }
        }
        for (_, p) in r.check(&set) {
            let k = match p {
                Problem::Count { .. } => "Count".into(),
                Problem::BadLink(_) => "BadLink".into(),
                Problem::OneWay(_) => "OneWay".into(),
                Problem::BadLighting(_) => "BadLighting".into(),
                p => format!("{p:?}"),
            };
            *problems.entry(k).or_default() += 1;
        }
        if let Some((l, t, pr)) = lighting::of_cell(&set, c.id) {
            lit += usize::from(l.is_some());
            *light.entry(format!("шаблон {}", t.is_some())).or_default() += 1;
            for p in pr {
                *light.entry(format!("{p:?}").split('(').next().unwrap().into()).or_default() += 1;
            }
        }
    }
    for l in &set.plugins {
        l.plugin.visit(|_, r| {
            if r.sig().0 == *b"CELL"
                && let Ok(f) = r.fields()
                && let Some(x) = f.iter().find(|f| f.sig.0 == *b"XCLL")
                && let Some(v) = Lighting::decode(&x.data)
            {
                bytes += 1;
                assert_eq!(v.encode(), &x.data[..], "{}", r.form_id());
            }
        });
    }
    let total = world.cells.values().filter(|c| c.kind == CellKind::Interior).count();
    eprintln!("интерьеров {total}, с комнатами {cells}; комнат {rooms}, порталов {portals}; замечания {problems:?}");
    eprintln!("конец портала у своей комнаты (≤ 64): {near} из {ends}; контроль с переставленными сторонами: {swapped}");
    eprintln!("актёров в какой-нибудь комнате: {in_room} из {refs}");
    eprintln!("освещение есть у {lit}: {light:?}; XCLL туда-обратно {bytes}");
    assert!(rooms > 1000 && bytes > 600);
    assert!(near * 100 >= ends * 95 && swapped * 100 < ends * 80);
}

#[test]
fn occlusion() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let mods = ["Dwarfsphere.esp", "legacyorsinium.esm"].map(|n| (n.to_string(), true));
    let order = LoadOrder::build(&data, &mods, &openck_plugins::parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let world = World::build(&set).unwrap();
    let mut all = Vec::new();
    for c in world.cells.keys() {
        all.extend(openck_world::occlusion::of_cell(&world, &set, *c));
    }
    all.sort_by_key(|o| o.id);
    let mut exact = 0;
    for o in &all {
        let f = set.winner(o.id).unwrap().1.fields().unwrap();
        assert_eq!(o.stored.encode(), &f.iter().find(|f| f.sig.0 == *b"XOCP").unwrap().data[..]);
        let (a, d) = o.stored.off(&o.actual);
        exact += usize::from(a < 0.05 && d < 0.1);
        if o.stale() {
            eprintln!("устарела {}: угол {a:.2}°, место и размер {d:.1}", o.id);
        }
    }
    let stale = all.iter().filter(|o| o.stale()).count();
    eprintln!("плоскостей {}, XOCP по расчёту {exact}, устарели {stale}", all.len());
    // The rotation matches for all; the position is outdated for some even in Bethesda's own data.
    assert!(all.len() >= 30 && exact * 10 >= all.len() * 6 && exact + stale >= all.len() - 1);
    assert!(all.iter().all(|o| o.stored.off(&o.actual).0 < 0.5));
}
