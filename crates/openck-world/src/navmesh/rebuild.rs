//! Rebuilding a plugin's NAVI from its navmeshes.
//!
//! A plugin's NAVI stores NVMI only for the plugin's own navmeshes (new ones and edited ones of others). The NVMI
//! of the plugin's navmeshes are built anew ([`crate::navmesh::navi::info_of`]) and merged with the previous ones
//! ([`crate::navmesh::navi::merge`]); NVMI of navmeshes the plugin does not have stay as they were; deleted
//! navmeshes leave NVMI. NVER, NVPP and NVSI are not touched (how the CK computes NVPP is not established ⚠).
//! NVMI order stays as before (the CK's is not by FormID), new ones go at the end.

use std::collections::{BTreeMap, HashMap, HashSet};

use openck_esp::{Field, FormId, Plugin, Record, RecordFlags, RecordHeader, Sig};
use openck_history::History;
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};

use crate::navmesh::navi::{Island, NavmeshInfo, Rules, info_flags, info_of, merge};
use crate::navmesh::nvnm::{Geometry, Parent};
use crate::navmesh::{Error, NVMI, Result, geometry_of};

/// The game's NAVI (Skyrim.esm).
pub const NAVI_FORM: GlobalId = GlobalId(0x0001_2FB4);
const NAVI: Sig = Sig(*b"NAVI");

/// NAVM record flag "Navmesh Gen Cell": such navmeshes have no NVMI (Skyrim.esm has 505 interior navmeshes,
/// all without NVMI; all the others have NVMI).
pub const NAVMESH_GEN_CELL: u32 = 0x8000_0000;

/// NVMI of the navmeshes of plugin `p` (not deleted and not Navmesh Gen Cell), by FormID. The island follows the cell
/// rule
/// ([`crate::navmesh::bounds::cell_islands`]).
pub fn infos_of_plugin(set: &PluginSet, p: usize, rules: Rules) -> Result<Vec<NavmeshInfo>> {
    infos_with(set, p, rules, &islands_of_plugin(set, p)?.into_iter().flatten().collect())
}

fn infos_with(set: &PluginSet, p: usize, rules: Rules, islands: &HashMap<GlobalId, Option<Island>>) -> Result<Vec<NavmeshInfo>> {
    let mut out = BTreeMap::new();
    for r in set.plugins[p].plugin.records() {
        if r.sig().0 != *b"NAVM"
            || r.header.flags.has(RecordFlags::DELETED)
            || r.header.flags.0 & NAVMESH_GEN_CELL != 0
        {
            continue;
        }
        if let Some(g) = geometry_of(r)? {
            let mut i = info_of(r.form_id().0, &g, rules);
            if let Some(o) = islands.get(&set.to_global(p, r.form_id())) {
                set_island(&mut i, o.clone());
            }
            out.insert(r.form_id().0, i);
        }
    }
    Ok(out.into_values().collect())
}

fn set_island(i: &mut NavmeshInfo, island: Option<Island>) {
    i.has_island = u8::from(island.is_some());
    i.flags = i.flags & !info_flags::ISLAND | if island.is_some() { info_flags::ISLAND } else { 0 };
    i.island = island;
}

/// The navmeshes of one cell with their islands.
type CellIslands = Vec<(GlobalId, Option<Island>)>;

/// Vertices and triangles of a navmesh.
type Sheet<'a> = (&'a [[f32; 3]], &'a [[u16; 3]]);

/// Islands of plugin `p`'s navmeshes by the CK rule for their cells. A cell's navmeshes are the live navmeshes visible
/// to
/// the plugin (the masters and the plugin itself): in the load order of the plugin where the navmesh appeared, within
/// it
/// in record order ⚠ (the CK's order differs in 7 cells out of 8618); the geometry is of the last visible version.
fn islands_of_plugin(set: &PluginSet, p: usize) -> Result<Vec<CellIslands>> {
    let mut visible = set.plugins[p].masters.clone();
    visible.push(p);
    visible.sort();
    visible.dedup();
    let navm = |m: usize| set.plugins[m].plugin.records().into_iter().filter(|r| r.sig().0 == *b"NAVM");
    let key = |m: usize, g: &Geometry| match g.parent {
        Parent::Grid { world, x, y } => (set.to_global(m, FormId(world)).0, i32::from(x), i32::from(y)),
        Parent::Cell(c) => (set.to_global(m, FormId(c)).0, i32::MIN, 0),
    };
    // Cells of the plugin's navmeshes.
    let mut wanted = HashSet::new();
    for r in navm(p) {
        if let Some(g) = geometry_of(r)? {
            wanted.insert(key(p, &g));
        }
    }
    let mut seen = HashSet::new();
    let mut cells: HashMap<(u32, i32, i32), Vec<(GlobalId, Geometry)>> = HashMap::new();
    for &m in &visible {
        for r in navm(m) {
            let id = set.to_global(m, r.form_id());
            if !seen.insert(id) {
                continue;
            }
            let Some(w) = set.chain(id).into_iter().rfind(|x| visible.contains(x)) else { continue };
            let Some(r) = set.record(w, id) else { continue };
            if r.header.flags.has(RecordFlags::DELETED) {
                continue;
            }
            let Ok(Some(g)) = geometry_of(r) else { continue };
            let k = key(w, &g);
            if wanted.contains(&k) {
                cells.entry(k).or_default().push((id, g));
            }
        }
    }
    // Cells are independent: run in threads.
    let cells: Vec<&Vec<(GlobalId, Geometry)>> = cells.values().collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(cells.len().max(1));
    let one = |list: &Vec<(GlobalId, Geometry)>| {
        let tris: Vec<Vec<[u16; 3]>> = list.iter().map(|(_, g)| g.triangles.iter().map(|t| t.vertices).collect()).collect();
        let refs: Vec<Sheet> = list.iter().zip(&tris).map(|((_, g), t)| (&g.vertices[..], &t[..])).collect();
        list.iter().map(|(id, _)| *id).zip(crate::navmesh::bounds::cell_islands(&refs)).collect::<CellIslands>()
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let parts: Vec<Vec<CellIslands>> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..threads).map(|_| s.spawn(|| {
            let mut got = Vec::new();
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(list) = cells.get(i) else { break got };
                got.push(one(list));
            }
        })).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
    });
    Ok(parts.into_iter().flatten().collect())
}

/// The plugin's NAVI (its own version of the record).
pub fn navi_of(plugin: &Plugin) -> Option<&Record> {
    plugin.records().into_iter().find(|r| r.sig() == NAVI)
}

/// A new NAVI record of plugin `p`. If the plugin has no NAVI of its own, an override of the game's NAVI is created.
pub fn rebuild_navi(set: &PluginSet, p: usize, rules: Rules) -> Result<Record> {
    rebuild_navi_after(set, p, rules, |_| false)
}

/// [`rebuild_navi`] after some of the plugin's navmeshes were `edited`. As in the CK (sample 2027-01-01), the NAVI then
/// has the NVMI of every navmesh of their cells, the masters' ones too: an edit may change the islands of the others.
pub fn rebuild_navi_after(set: &PluginSet, p: usize, rules: Rules, edited: impl Fn(GlobalId) -> bool) -> Result<Record> {
    let plugin = &set.plugins[p].plugin;
    let cells = islands_of_plugin(set, p)?;
    // Navmeshes that the plugin has no version of, beside the edited ones.
    let mut beside: BTreeMap<u32, (GlobalId, Option<Island>)> = BTreeMap::new();
    for c in cells.iter().filter(|c| c.iter().any(|(id, _)| edited(*id))) {
        for (id, island) in c.iter().filter(|(id, _)| set.record(p, *id).is_none()) {
            if let Some(local) = set.to_local(p, *id) {
                beside.insert(local.0, (*id, island.clone()));
            }
        }
    }
    let mine = infos_with(set, p, rules, &cells.into_iter().flatten().collect())?;
    let navm: std::collections::HashSet<u32> = plugin
        .records()
        .into_iter()
        .filter(|r| r.sig().0 == *b"NAVM")
        .map(|r| r.form_id().0)
        .collect();
    let (header, fields) = match navi_of(plugin) {
        Some(r) => (r.header, r.fields()?),
        None => {
            let id = set.to_local(p, NAVI_FORM).ok_or(Error::NoNavi)?;
            let nver = set
                .winner(NAVI_FORM)
                .and_then(|(_, r)| r.fields().ok())
                .and_then(|f| f.into_iter().find(|f| f.sig.0 == *b"NVER"));
            (
                RecordHeader::new(NAVI, id),
                nver.into_iter().collect::<Vec<Field>>(),
            )
        }
    };
    let mut mine: BTreeMap<u32, NavmeshInfo> = mine.into_iter().map(|i| (i.navmesh, i)).collect();
    let mut infos: Vec<Field> = Vec::new();
    for f in fields.iter().filter(|f| f.sig == NVMI) {
        let Some(id) = f
            .data
            .get(..4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        else {
            infos.push(f.clone());
            continue;
        };
        if !navm.contains(&id) {
            // Another plugin's navmesh: as it was, but for the island if its cell was edited.
            match beside.remove(&id).zip(NavmeshInfo::decode(&f.data).ok()) {
                Some(((_, island), old)) => infos.push(Field::new(NVMI, with_island(old, island).encode())),
                None => infos.push(f.clone()),
            }
            continue;
        }
        // The plugin's navmesh: deleted means the NVMI goes away; otherwise it is merged with the previous one.
        let Some(new) = mine.remove(&id) else {
            continue;
        };
        let old = NavmeshInfo::decode(&f.data).ok();
        let merged = touched(set, p, merge(old.as_ref(), new));
        if old.as_ref() == Some(&merged) {
            infos.push(f.clone());
        } else {
            infos.push(Field::new(NVMI, merged.encode()));
        }
    }
    // The navmesh was not in the plugin's NAVI: flags, island and order come from the master's NVMI, if there is one.
    for (id, new) in mine {
        let old = master_info(set, p, set.to_global(p, FormId(id)));
        infos.push(Field::new(NVMI, touched(set, p, merge(old.as_ref(), new)).encode()));
    }
    // One without an NVMI in the masters (Navmesh Gen Cell) does not get it here either.
    for (id, island) in beside.into_values() {
        if let Some(old) = master_info(set, p, id) {
            infos.push(Field::new(NVMI, with_island(old, island).encode()));
        }
    }
    // Order: NVER, NVMI…, the rest as it was.
    let mut out: Vec<Field> = fields
        .iter()
        .filter(|f| f.sig.0 == *b"EDID" || f.sig.0 == *b"NVER")
        .cloned()
        .collect();
    out.extend(infos);
    out.extend(
        fields
            .iter()
            .filter(|f| f.sig != NVMI && f.sig.0 != *b"EDID" && f.sig.0 != *b"NVER")
            .cloned(),
    );
    Ok(Record::new(header, out))
}

/// The NVMI of a navmesh the plugin has a version of. The CK takes [`info_flags::NOT_EDITED`] off a master's navmesh once
/// a plugin has it (sample 2027-01-01, `079BBF`); no plugin of the game keeps the flag on such a navmesh.
fn touched(set: &PluginSet, p: usize, mut i: NavmeshInfo) -> NavmeshInfo {
    let id = set.to_global(p, FormId(i.navmesh));
    if set.plugins[p].masters.iter().any(|m| set.record(*m, id).is_some()) {
        i.flags &= !info_flags::NOT_EDITED;
    }
    i
}

/// The same NVMI with another island; the previous one stays if it still fits ([`merge`]).
fn with_island(old: NavmeshInfo, island: Option<Island>) -> NavmeshInfo {
    let mut new = old.clone();
    set_island(&mut new, island);
    merge(Some(&old), new)
}

/// The navmesh's NVMI from the last master visible to plugin `p`, in `p`'s numbering.
fn master_info(set: &PluginSet, p: usize, id: GlobalId) -> Option<NavmeshInfo> {
    let masters = &set.plugins[p].masters;
    masters.iter().rev().find_map(|&m| {
        let local = set.to_local(m, id)?.0.to_le_bytes();
        let navi = set.record(m, NAVI_FORM)?.fields().ok()?;
        let f = navi
            .iter()
            .find(|f| f.sig == NVMI && f.data.get(..4) == Some(&local[..]))?;
        let mut i = NavmeshInfo::decode(&f.data).ok()?;
        let map = |x: &mut u32| -> Option<()> {
            if *x != 0 {
                *x = set.to_local(p, set.to_global(m, FormId(*x)))?.0;
            }
            Some(())
        };
        map(&mut i.navmesh)?;
        for x in i.edge_links.iter_mut().chain(&mut i.preferred_links) {
            map(x)?;
        }
        for d in &mut i.doors {
            map(&mut d.1)?;
        }
        Some(i)
    })
}

/// Write the new NAVI into the plugin in one history step (or inside an open one).
pub fn apply(history: &mut History, plugin: &mut Plugin, navi: Record) -> Result<()> {
    let id: FormId = navi.form_id();
    let exists = navi_of(plugin).is_some();
    let own = !history.is_open();
    history.begin(pick("Rebuild NAVI", "Пересборка NAVI"));
    let r = if exists {
        history.replace(plugin, id, navi)
    } else {
        history.insert_record(plugin, navi)
    };
    if let Err(e) = r {
        if own {
            history.rollback(plugin);
        }
        return Err(e.into());
    }
    if own {
        history.commit();
    }
    Ok(())
}
