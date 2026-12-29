//! Edits of the Render Window: references moved, copied, put and deleted. Each call is one undo step with the overrides
//! and masters it needs, and it keeps the world index: the window redraws only what changed.

use std::collections::{BTreeMap, BTreeSet};

use openck_edit::forms::{Names, unique_edid};
use openck_esp::{Field, FormId, Plugin, Record, RecordFlags, RecordHeader, RefGroup, Sig};
use openck_history::History;
use openck_lang::{pick, tr};
use openck_plugins::{GlobalId, PluginSet};
use openck_world::edit::{PERSISTENT, apply_move, copy_as_override, plan_move, plan_move_to, set_transform};
use openck_world::{CellKind, RefInfo, Transform, World, ref_info};

use crate::folders::find;
use crate::scene::{cell_for, put};
use crate::{Error, Result, Session, other};

/// Types the user puts into cells as a reference: an actor becomes ACHR, the others REFR.
pub(crate) fn ref_type(base: Sig) -> Option<Sig> {
    PLACED.contains(&&base.0).then(|| Sig(if base.0 == *b"NPC_" { *b"ACHR" } else { *b"REFR" }))
}

pub(crate) const PLACED: [&[u8; 4]; 33] = [
    b"NPC_", b"ACTI", b"ADDN", b"ALCH", b"AMMO", b"APPA", b"ARMO", b"ARTO", b"ASPC", b"BOOK", b"CONT", b"DOOR", b"FLOR", b"FURN",
    b"GRAS", b"IDLM", b"INGR", b"KEYM", b"LIGH", b"LVLI", b"LVLN", b"LVSP", b"MISC", b"MSTT", b"SCRL", b"SLGM", b"SOUN", b"SPEL",
    b"STAT", b"TACT", b"TREE", b"TXST", b"WEAP",
];

impl Session {
    /// Whether a form of type `sig` can be dropped into the Render Window. ⚠ The list is by the schema of NAME, the CK
    /// also puts lists of forms.
    pub fn can_place(sig: Sig) -> bool {
        ref_type(sig).is_some()
    }

    /// Set the transforms of references: temporary exterior ones pass to the cell of their new coordinates. `false` if
    /// nothing changed.
    pub fn move_refs(&mut self, moves: &[(GlobalId, Transform)]) -> Result<bool> {
        // One reference once: the last transform given.
        let moves: BTreeMap<GlobalId, Transform> = moves.iter().copied().collect();
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let moves: Vec<(GlobalId, Transform)> =
            moves.into_iter().filter(|(g, t)| w.refs.get(g).is_none_or(|r| r.transform != *t)).collect();
        if moves.is_empty() {
            return Ok(false);
        }
        self.placing(pick("Move References", "Перемещение ссылок"), |s| s.move_all(&moves))?;
        Ok(true)
    }

    /// Move references into the open cell, wherever they are; one outside goes to the cell of its coordinates.
    pub fn relocate_refs(&mut self, moves: &[(GlobalId, Transform)], cell: GlobalId) -> Result<()> {
        let moves: BTreeMap<GlobalId, Transform> = moves.iter().copied().collect();
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let mut plans = Vec::new();
        for (g, t) in moves {
            let Some(r) = w.refs.get(&g).filter(|r| !r.deleted) else { return other(tr!("reference {g} is not in any cell",
                "ссылки {g} нет ни в одной ячейке")) };
            plans.push((g, t, ref_cell(w, cell, t.pos, r.persistent)?));
        }
        if plans.is_empty() {
            return Ok(());
        }
        self.placing(pick("Move References to a Cell", "Перенос ссылок в ячейку"), |s| {
            for (g, _, to) in &plans {
                s.masters_of(*g)?;
                s.ensure_override(*to)?;
            }
            let (p, strings) = (s.active, &s.strings);
            let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> { Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec()) };
            let w = s.world.as_ref().unwrap();
            let plans = plans.iter().map(|(g, t, to)| plan_move_to(w, &s.set, p, *g, *t, Some(*to), Some(&lookup))).collect::<Result<Vec<_>, _>>()?;
            s.edit_refs(|set, history, plugin| plans.into_iter().map(|m| Ok(apply_move(history, plugin, set, p, m)?)).collect())?;
            Ok(())
        })
    }

    /// The moves themselves, inside an open step.
    pub(crate) fn move_all(&mut self, moves: &[(GlobalId, Transform)]) -> Result<()> {
        for (g, t) in moves {
            let (g, w) = (*g, self.world.as_ref().unwrap());
            let Some(r) = w.refs.get(&g) else { return other(tr!("reference {g} is not in any cell",
                "ссылки {g} нет ни в одной ячейке")) };
            let temporary = matches!(w.cells.get(&r.cell).map(|c| c.kind), Some(CellKind::Exterior { .. }));
            let to = if temporary { cell_for(w, r.cell, t.pos) } else { Some(r.cell) };
            let Some(to) = to else { return other(tr!("reference {g}: there is no cell at this place of the world",
                "ссылка {g}: в этом месте мира нет ячейки")) };
            if to == r.cell {
                self.ensure_override(g)?;
            } else {
                self.masters_of(g)?;
            }
            self.ensure_override(to)?;
        }
        let (p, strings) = (self.active, &self.strings);
        let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> {
            Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec())
        };
        let w = self.world.as_ref().unwrap();
        let plans = moves
            .iter()
            .map(|(g, t)| plan_move(w, &self.set, p, *g, *t, Some(&lookup)))
            .collect::<Result<Vec<_>, _>>()?;
        self.edit_refs(|set, history, plugin| {
            plans.into_iter().map(|m| Ok(apply_move(history, plugin, set, p, m)?)).collect()
        })?;
        Ok(())
    }

    /// Copies of references, each at its transform; `cell` is the open cell they go to (an exterior copy goes to the cell
    /// of its coordinates). Returns the copies in the same order.
    ///
    /// ⚠ Links of a copy (linked references, the enable parent) stay on what the original points at.
    pub fn copy_refs(&mut self, copies: &[(GlobalId, Transform)], cell: GlobalId) -> Result<Vec<GlobalId>> {
        self.build_world()?;
        self.placing(pick("Copy References", "Копирование ссылок"), |s| {
            let p = s.active;
            let mut places = Vec::new();
            for (g, t) in copies {
                if s.base_version(*g).is_none() {
                    return other(tr!("reference {g} is only in the plugins after the active one",
                        "ссылка {g} есть только в плагинах после активного"));
                }
                s.masters_of(*g)?;
                let w = s.world.as_ref().unwrap();
                let persistent = w.refs.get(g).is_some_and(|r| r.persistent);
                let to = ref_cell(w, cell, t.pos, persistent)?;
                s.ensure_override(to)?;
                places.push((to, persistent));
            }
            let names = Names::build(&s.set, p);
            let mut records = Vec::new();
            for ((g, t), (cell, persistent)) in copies.iter().zip(&places) {
                let q = s.base_version(*g).unwrap();
                let src = s.set.record(q, *g).unwrap();
                let strings = &s.strings;
                let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> {
                    Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec())
                };
                let mut rec =
                    if q == p { src.clone() } else { copy_as_override(&s.set, q, p, src, Some(&lookup))? };
                set_transform(&mut rec, t)?;
                records.push((rec, *cell, *persistent));
            }
            s.insert_refs(records, Some(&names))
        })
    }

    /// Put a new reference to `base` into the open cell `cell`.
    pub fn place_ref(&mut self, base: GlobalId, cell: GlobalId, t: Transform) -> Result<GlobalId> {
        self.build_world()?;
        let sig = self.shown(base).map(|(_, r)| r.sig());
        let Some(kind) = sig.and_then(ref_type) else {
            return other(tr!("{} cannot be placed in a cell",
                "{} нельзя поставить в ячейку", self.describe(base)));
        };
        self.placing(pick("New Reference", "Новая ссылка"), |s| {
            s.masters_of(base)?;
            let to = ref_cell(s.world.as_ref().unwrap(), cell, t.pos, false)?;
            s.ensure_override(to)?;
            let Some(id) = s.set.to_local(s.active, base) else {
                return other(tr!("the active plugin does not see form {base}",
                    "активный плагин не видит форму {base}"));
            };
            let name = Field::new(Sig(*b"NAME"), id.0.to_le_bytes().to_vec());
            let mut rec = Record::new(RecordHeader::new(kind, FormId(0)), vec![name]);
            set_transform(&mut rec, &t)?;
            Ok(s.insert_refs(vec![(rec, to, false)], None)?[0])
        })
    }

    /// The name of the engine's object if the CK lets nobody delete its references.
    pub fn undeletable(&self, g: GlobalId) -> Option<&'static str> {
        match self.world.as_ref()?.refs.get(&g)?.base?.0 {
            1 => Some("DoorMarker"),
            2 => Some("TravelMarker"),
            _ => None,
        }
    }

    /// The references whose enable parent this one is, and whether each is enabled when it is not.
    pub fn enable_children(&self, g: GlobalId) -> Vec<(GlobalId, bool)> {
        let Some(w) = &self.world else { return Vec::new() };
        let mut v: Vec<(GlobalId, bool)> = w.refs.iter().filter(|(_, r)| !r.deleted).filter_map(|(c, r)| r.enable_parent.filter(|p| p.parent == g).map(|p| (*c, p.flags & 1 != 0))).collect();
        v.sort();
        v
    }

    /// Delete references: the active plugin's own are removed; a master's one gets an override with the Deleted flag, as
    /// the CK does (the Clean tool turns such ones into disabled).
    ///
    /// The markers of doors and of journeys are never deleted, as in the CK: [`undeletable`].
    pub fn delete_refs(&mut self, refs: &[GlobalId]) -> Result<()> {
        self.build_world()?;
        if let Some(what) = refs.iter().find_map(|g| self.undeletable(*g)) {
            return other(tr!("{what} cannot be deleted", "{what} удалять нельзя"));
        }
        let refs: BTreeSet<GlobalId> = refs.iter().copied().collect();
        self.placing(pick("Delete References", "Удаление ссылок"), |s| {
            let p = s.active;
            if let Some(g) = refs.iter().find(|g| !s.world.as_ref().unwrap().refs.contains_key(g)) {
                return other(tr!("reference {g} is not in any cell", "ссылки {g} нет ни в одной ячейке"));
            }
            s.free_other_doors(&refs)?;
            for &g in &refs {
                s.ensure_override(g)?;
            }
            let mut gone = Vec::new();
            let mut marked = Vec::new();
            for &g in &refs {
                let local = s.set.to_local(p, g).ok_or_else(|| Error::Other(tr!("the active plugin does not see {g}",
                    "активный плагин не видит {g}")))?;
                if s.set.chain(g).first() == Some(&p) {
                    gone.push((g, local));
                } else {
                    let mut rec = s.set.record(p, g).unwrap().clone();
                    rec.header.flags.set(RecordFlags::DELETED, true);
                    marked.push((g, local, rec));
                }
            }
            let known = s.world.as_ref().unwrap();
            let marked: Vec<(RefInfo, FormId, Record)> = marked
                .into_iter()
                .map(|(g, l, r)| (RefInfo { deleted: true, plugin: p, ..known.refs[&g].clone() }, l, r))
                .collect();
            s.edit_refs(|_, history, plugin| {
                for (_, local) in &gone {
                    history.remove(plugin, *local)?;
                }
                let mut out = Vec::new();
                for (info, local, rec) in marked {
                    history.replace(plugin, local, rec)?;
                    out.push(info);
                }
                Ok(out)
            })?;
            for (g, _) in gone {
                s.world.as_mut().unwrap().remove_ref(g);
            }
            Ok(())
        })
    }

    /// New records with free FormIDs, one per given: (record, cell, persistent).
    pub(crate) fn insert_refs(&mut self, records: Vec<(Record, GlobalId, bool)>, names: Option<&Names>) -> Result<Vec<GlobalId>> {
        let p = self.active;
        let infos = self.edit_refs(|set, history, plugin| {
            let mut ids = plugin.object_ids();
            let mut out = Vec::new();
            for (mut rec, cell, persistent) in records {
                let Some(id) = ids.alloc() else { return other(pick("the plugin has no free FormIDs left",
                    "в плагине кончились свободные FormID")) };
                rec.header.form_id = id;
                rec.header.vc_stamp = 0;
                rec.header.vc_info = 0;
                rec.header.flags.set(PERSISTENT, persistent);
                let mut fields = rec.fields()?;
                if let (Some(old), Some(names)) = (find(&fields, b"EDID").map(|f| f.data.to_vec()), names) {
                    let name = String::from_utf8_lossy(&old).trim_end_matches('\0').to_string();
                    let mut new = unique_edid(names, plugin, &name).into_bytes();
                    new.push(0);
                    put(&mut fields, b"EDID", new);
                    rec.set_fields(fields);
                }
                let Some(local) = set.to_local(p, cell) else { return other(tr!("the active plugin does not see cell {cell}",
                    "активный плагин не видит ячейку {cell}")) };
                let group = if persistent { RefGroup::Persistent } else { RefGroup::Temporary };
                history.insert_ref(plugin, local, group, rec.clone())?;
                out.push(ref_info(set, p, &rec, cell, persistent)?);
            }
            Ok(out)
        })?;
        Ok(infos.iter().map(|i| i.id).collect())
    }

    /// Everything the copy of `g` in the active plugin may point at: the plugins of its versions up to the active one.
    pub(crate) fn masters_of(&mut self, g: GlobalId) -> Result<()> {
        let p = self.active;
        let chain: Vec<usize> = self.set.chain(g).into_iter().filter(|&q| q < p).collect();
        self.ensure_masters(chain)
    }

    /// Edit the active plugin and put the references it returns into the world index.
    pub(crate) fn edit_refs(
        &mut self,
        f: impl FnOnce(&PluginSet, &mut History, &mut Plugin) -> Result<Vec<RefInfo>>,
    ) -> Result<Vec<RefInfo>> {
        let p = self.active;
        let mut work = self.set.plugins[p].plugin.clone();
        let r = f(&self.set, &mut self.history, &mut work);
        // On an error too: the history rolls this very plugin back.
        self.set.plugins[p].plugin = work;
        self.set.reindex(p)?;
        let infos = r?;
        let w = self.world.as_mut().unwrap();
        for i in &infos {
            w.put_ref(i.clone());
        }
        Ok(infos)
    }

    /// One undo step around `f`; an error leaves no trace. Inside another one it is a part of it: that one is closed, or
    /// taken back, by the outer call.
    pub(crate) fn placing<T>(&mut self, label: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let p = self.active;
        let inside = self.history.is_open();
        self.history.begin(label);
        let r = f(self);
        if inside && r.is_err() {
            return r;
        }
        // What is edited so lies in cells: no actor looks another way.
        let looks = self.looks;
        match &r {
            Ok(_) => {
                if !inside {
                    self.history.commit();
                }
                let mut w = self.world.take();
                self.touched(None);
                // Cells and worlds copied by the edit now come from the active plugin.
                if let Some(w) = &mut w {
                    let chain = |g: &GlobalId| self.set.record(p, *g).is_some();
                    w.cells.values_mut().filter(|c| c.plugin != p && chain(&c.id)).for_each(|c| c.plugin = p);
                    w.worlds.values_mut().filter(|x| x.plugin != p && chain(&x.id)).for_each(|x| x.plugin = p);
                }
                self.world = w;
            }
            Err(_) => {
                self.history.rollback(&mut self.set.plugins[p].plugin);
                self.set.reindex(p)?;
                self.touched(None);
            }
        }
        self.looks = looks;
        r
    }
}

/// The cell record a new reference lies in: a persistent one of a world goes to the world's persistent cell.
pub(crate) fn ref_cell(w: &World, open: GlobalId, pos: [f32; 3], persistent: bool) -> Result<GlobalId> {
    let Some(cell) = cell_for(w, open, pos) else { return other(pick("there is no cell at this place of the world",
        "в этом месте мира нет ячейки")) };
    match w.cells[&cell].kind {
        CellKind::Exterior { world, .. } if persistent => match w.worlds.get(&world).and_then(|x| x.persistent_cell) {
            Some(c) => Ok(c),
            None => other(pick("the world has no persistent cell", "у мира нет постоянной ячейки")),
        },
        _ => Ok(cell),
    }
}
