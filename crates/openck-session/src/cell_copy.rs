//! Whole-cell commands of Cell View: Duplicate Cell and Delete Duplicate References In Cell (docs/ck/cell-view.md).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use openck_edit::forms::{Names, next_edid, set_edid};
use openck_esp::{CellPlace, FormId, Plugin, Record, RefGroup, Sig};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_world::edit::{PERSISTENT, copy_as_override};
use openck_world::{CellInfo, CellKind, CellPart, RefInfo, ref_info};

use crate::folders::find;
use crate::scene::put;
use crate::{Error, Result, Session, other};

/// DoorMarker and TravelMarker: the CK never takes their references for duplicates.
const NEVER: [GlobalId; 2] = [GlobalId(1), GlobalId(2)];
/// How far apart, by each axis, two references may be: game units and radians (one degree).
const NEAR: [f32; 2] = [1.0, 0.017_453_292];

/// Why a duplicate stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Named,
    Used,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Duplicate {
    pub form: GlobalId,
    /// The reference it repeats.
    pub of: GlobalId,
    pub base: GlobalId,
    pub pos: [f32; 3],
    /// `None`: it was deleted.
    pub kept: Option<Kept>,
}

fn close(a: [f32; 3], b: [f32; 3], limit: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < limit)
}

/// What a reference is worth when one of two must go.
struct Worth {
    used: bool,
    named: bool,
    persistent: bool,
}

/// The duplicates among references in the order of the cell. `None` in `kept`: it is to be deleted.
fn duplicates(refs: &[&RefInfo], worth: impl Fn(&RefInfo) -> Worth) -> Vec<Duplicate> {
    let mut by_base: BTreeMap<GlobalId, Vec<&RefInfo>> = BTreeMap::new();
    for r in refs {
        if let Some(b) = r.base.filter(|b| !NEVER.contains(b)) {
            by_base.entry(b).or_default().push(r);
        }
    }
    let mut out = Vec::new();
    for (base, list) in by_base {
        if list.len() < 2 {
            continue;
        }
        let mut gone = vec![false; list.len()];
        let mut told: BTreeSet<GlobalId> = BTreeSet::new();
        for i in 0..list.len() {
            let mut stays = i;
            for j in 0..list.len() {
                if gone[stays] || gone[j] || j == stays {
                    continue;
                }
                let (a, b) = (&list[stays].transform, &list[j].transform);
                if !close(a.pos, b.pos, NEAR[0]) || !close(a.rot, b.rot, NEAR[1]) {
                    continue;
                }
                let mut goes = j;
                let (a, b) = (worth(list[stays]), worth(list[j]));
                if b.used && !a.used || b.named && !a.named || b.persistent && !a.persistent {
                    std::mem::swap(&mut stays, &mut goes);
                }
                let (r, w) = (list[goes], worth(list[goes]));
                let kept = if w.named { Some(Kept::Named) } else { w.used.then_some(Kept::Used) };
                gone[goes] = kept.is_none();
                if kept.is_none() || told.insert(r.id) {
                    out.push(Duplicate { form: r.id, of: list[stays].id, base, pos: r.transform.pos, kept });
                }
            }
        }
    }
    // One said to stay may have gone against another one, or that other one has.
    let gone: BTreeSet<GlobalId> = out.iter().filter(|d| d.kept.is_none()).map(|d| d.form).collect();
    out.retain(|d| d.kept.is_none() || !gone.contains(&d.form) && !gone.contains(&d.of));
    out
}

fn edid(r: &Record) -> Result<Option<String>> {
    let fields = r.fields()?;
    Ok(find(&fields, b"EDID").map(|f| String::from_utf8_lossy(&f.data).trim_end_matches('\0').to_string()).filter(|s| !s.is_empty()))
}

impl Session {
    /// Give a form of the active plugin (or an override made for it) another editor ID.
    pub fn rename(&mut self, g: GlobalId, name: &str) -> Result<()> {
        let mut dropped = Ok(());
        self.placing("Editor ID", |s| {
            s.ensure_override(g)?;
            let p = s.active;
            let names = Names::build(&s.set, p);
            let Some(local) = s.set.to_local(p, g) else { return other(tr!("the active plugin does not see {g}",
                "активный плагин не видит {g}")) };
            let mut work = s.set.plugins[p].plugin.clone();
            let r = set_edid(&names, &mut work, &mut s.history, local, name);
            s.set.plugins[p].plugin = work;
            dropped = s.set.reindex(p).map_err(Error::from);
            Ok(r?)
        })?;
        // Names are kept in the index.
        self.world = None;
        dropped
    }

    /// A copy of an interior cell with its navmeshes and references. As in the CK, links between them lead to the
    /// copies, and links to the rest of the game stay.
    ///
    /// ⚠ A load door of the copy leads where the original does, and nothing leads back to it.
    pub fn duplicate_cell(&mut self, cell: GlobalId) -> Result<GlobalId> {
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        if !w.cells.get(&cell).is_some_and(|c| c.kind == CellKind::Interior && !c.deleted) {
            return other(pick("only an interior cell can be copied", "копировать можно только внутреннюю ячейку"));
        }
        let navs: Vec<GlobalId> = w.navmeshes_in(cell).iter().copied().filter(|g| !w.navmeshes[g].deleted).collect();
        let refs: Vec<(GlobalId, bool)> = w.refs_in(cell).into_iter().map(|g| &w.refs[&g]).filter(|r| !r.deleted).map(|r| (r.id, r.persistent)).collect();
        self.placing(pick("Copy Cell", "Копия ячейки"), |s| {
            let p = s.active;
            // What only later plugins have cannot be copied: the active one does not see it.
            let seen = |s: &Session, g: &GlobalId| s.base_version(*g).is_some();
            if !seen(s, &cell) {
                return other(tr!("cell {cell} is only in the plugins after the active one",
                    "ячейка {cell} есть только в плагинах после активного"));
            }
            let parts: Vec<(GlobalId, Option<bool>)> = navs.iter().map(|g| (*g, None)).chain(refs.iter().map(|(g, x)| (*g, Some(*x)))).filter(|(g, _)| seen(s, g)).collect();
            for g in std::iter::once(cell).chain(parts.iter().map(|x| x.0)) {
                s.masters_of(g)?;
            }
            let strings = &s.strings;
            let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> {
                Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec())
            };
            let copy = |g: GlobalId| -> Result<Record> {
                let q = s.base_version(g).unwrap();
                let src = s.set.record(q, g).unwrap();
                let mut r = if q == p { src.clone() } else { copy_as_override(&s.set, q, p, src, Some(&lookup))? };
                (r.header.vc_stamp, r.header.vc_info) = (0, 0);
                Ok(r)
            };
            let plugin = &s.set.plugins[p].plugin;
            let mut taken = Names::build(&s.set, p).all(plugin);
            let mut ids = plugin.object_ids();
            let mut map: HashMap<u32, u32> = HashMap::new();
            let mut number = |r: &Record| -> Result<()> {
                let Some(id) = ids.alloc() else { return other(pick("the plugin has no free FormIDs left",
                    "в плагине кончились свободные FormID")) };
                map.insert(r.form_id().0, id.0);
                Ok(())
            };
            // The copy is put together in a plugin of its own, where every number is replaced at once.
            let mut made = Plugin { header: plugin.header.clone(), entries: Vec::new() };
            let mut name = |r: &mut Record, word: bool| -> Result<String> {
                let Some(old) = edid(r)? else { return Ok(String::new()) };
                let new = next_edid(&old, word, |n| taken.contains(n));
                taken.insert(new.to_ascii_lowercase());
                let mut fields = r.fields()?;
                put(&mut fields, b"EDID", [new.as_bytes(), &[0]].concat());
                r.set_fields(fields);
                Ok(new)
            };
            let mut rec = copy(cell)?;
            let old = rec.form_id();
            number(&rec)?;
            let edid = name(&mut rec, true)?;
            made.insert_cell(rec, None, CellPlace::Interior)?;
            for (g, persistent) in &parts {
                let mut r = copy(*g)?;
                number(&r)?;
                if let Some(x) = persistent {
                    r.header.flags.set(PERSISTENT, *x);
                    // The CK adds a number alone to the names of references.
                    name(&mut r, false)?;
                }
                let group = if *persistent == Some(true) { RefGroup::Persistent } else { RefGroup::Temporary };
                made.insert_ref(old, group, r)?;
            }
            let watch: HashSet<u32> = map.keys().copied().collect();
            let mut made = openck_ops::esl::remap(&made, |id| map.get(&id).copied().unwrap_or(id), &watch).map_err(|e| Error::Other(e.to_string()))?;
            let new = FormId(map[&old.0]);
            let copy = s.set.to_global(p, new);
            let persistent: HashSet<u32> = parts.iter().filter(|x| x.1 == Some(true)).filter_map(|x| Some(map[&s.set.to_local(p, x.0)?.0])).collect();
            let (mut infos, mut meshes) = (Vec::new(), Vec::new());
            for r in made.records() {
                match &r.sig().0 {
                    b"CELL" => {}
                    b"NAVM" => meshes.push(s.set.to_global(p, r.form_id())),
                    _ => infos.push(ref_info(&s.set, p, r, copy, persistent.contains(&r.form_id().0))?),
                }
            }
            let Some(cut) = made.remove_record(new) else { return other(pick("the copy of the cell was not built",
                "копия ячейки не собралась")) };
            // `put_ref` needs the cell to be known.
            s.world.as_mut().unwrap().put_cell(CellInfo { id: copy, plugin: p, edid, kind: CellKind::Interior, deleted: false });
            s.edit_refs(|_, history, plugin| {
                history.insert_cell(plugin, cut.record, cut.children, CellPlace::Interior)?;
                for id in map.values() {
                    history.reserve_id(plugin, FormId(*id));
                }
                Ok(infos)
            })?;
            for id in meshes {
                s.world.as_mut().unwrap().put_navmesh(CellPart { id, plugin: p, cell: copy, deleted: false });
            }
            Ok(copy)
        })
    }

    /// Delete the references of a cell that repeat another one: the same base less than a unit and a degree apart. Of two
    /// the one that is used, named or persistent stays; a named or used one is never deleted.
    pub fn delete_duplicates(&mut self, cell: GlobalId) -> Result<Vec<Duplicate>> {
        self.index_uses();
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        // One that only a later plugin has cannot be deleted from here.
        let mut refs: Vec<&RefInfo> = w.refs_in(cell).iter().map(|g| &w.refs[g]).filter(|r| !r.deleted && self.base_version(r.id).is_some()).collect();
        refs.sort_by_key(|r| r.id);
        let found = duplicates(&refs, |r| Worth {
            used: self.use_count(r.id).is_some_and(|c| c.count + c.users > 0),
            named: self.shown(r.id).is_some_and(|(_, rec)| edid(rec).ok().flatten().is_some()),
            persistent: r.persistent,
        });
        let gone: Vec<GlobalId> = found.iter().filter(|d| d.kept.is_none()).map(|d| d.form).collect();
        if !gone.is_empty() {
            self.delete_refs(&gone)?;
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use openck_world::Transform;

    use super::*;

    fn at(id: u32, base: u32, x: f32, turn: f32) -> RefInfo {
        RefInfo {
            id: GlobalId(id),
            plugin: 0,
            sig: Sig(*b"REFR"),
            base: Some(GlobalId(base)),
            cell: GlobalId(9),
            persistent: id == 7,
            deleted: false,
            disabled: false,
            transform: Transform { pos: [x, 0.0, 0.0], rot: [0.0, 0.0, turn], scale: 1.0 },
            enable_parent: None,
            linked: Vec::new(),
        }
    }

    #[test]
    fn which_duplicate_goes() {
        let all = [
            at(3, 20, 0.0, 0.0),
            at(4, 20, 0.9, 0.01),
            // Too far, turned, another base, a door marker.
            at(5, 20, 2.0, 0.0),
            at(6, 20, 0.0, 0.1),
            at(7, 20, 0.0, 0.0),
            at(8, 21, 0.0, 0.0),
            at(10, 1, 0.0, 0.0),
            at(11, 1, 0.0, 0.0),
        ];
        let run = |named: &[u32], used: &[u32]| -> Vec<(u32, u32, Option<Kept>)> {
            let refs: Vec<&RefInfo> = all.iter().collect();
            let d = duplicates(&refs, |r| Worth { used: used.contains(&r.id.0), named: named.contains(&r.id.0), persistent: r.persistent });
            d.iter().map(|d| (d.form.0, d.of.0, d.kept)).collect()
        };
        // The persistent one outlives the first.
        assert_eq!(run(&[], &[]), [(4, 3, None), (3, 7, None)]);
        // A name is worth more than persistence: that is how the CK's comparison comes out.
        assert_eq!(run(&[4], &[]), [(3, 4, None), (7, 4, None)]);
        assert_eq!(run(&[4, 7], &[]), [(3, 4, None), (4, 7, Some(Kept::Named))]);
        assert_eq!(run(&[], &[3, 4]), [(4, 3, Some(Kept::Used)), (7, 3, None)]);
    }
}
