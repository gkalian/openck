//! World edits: copying a record into another plugin (override) and moving a reference.
//!
//! **Override.** FormIDs inside a record are local to the file (the top byte is an index into its MAST).
//! [`copy_as_override`] translates them into the target plugin's numbering through global FormIDs; if a
//! form comes from a file that is not among the target's masters, it is an error. An lstring from a localized file into
//! a
//! non-localized one is rewritten as text (needs `strings`); into a localized one, via
//! [`copy_with_strings`]: the caller hands out the string ID and writes the text into the tables itself.
//!
//! **Moving a reference** ([`plan_move`] + [`apply_move`]). A temporary exterior reference lives in the cell of
//! its coordinates: if the new position is in another cell, the record moves into the new cell's G9. Whatever
//! the plugin does not have is added as a copy of the version visible to it: the reference itself, the cell, the world,
//! as the CK does when an edit touches a master's form. Persistent references and interior references stay in their
//! cell.

use openck_esp::{CellPlace, Entry, Field, FormId, Plugin, Record, RecordFlags, RefGroup, Sig};
use openck_history::History;
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};

use crate::{CellKind, Error, RefInfo, Result, Transform, World, grid_of, ref_info};

/// lstring text: (source plugin, record type, subrecord, ID) → string bytes (without the zero).
pub type StringLookup<'a> = &'a dyn Fn(usize, Sig, Sig, u32) -> Option<Vec<u8>>;

/// The last plugin of the form's chain visible from `p` (`p` itself or its master).
pub fn visible_version(set: &PluginSet, p: usize, g: GlobalId) -> Option<usize> {
    let masters = &set.plugins[p].masters;
    set.chain(g)
        .into_iter()
        .rev()
        .find(|q| *q == p || masters.contains(q))
}

/// Handing out string IDs for a localized plugin: (record type, subrecord, text, source) → ID. The source is the plugin and
/// the string ID the text was looked up by (`None` if the source plugin is not localized), so the caller can take the
/// same string in other languages. The caller writes the text into the tables.
pub type StringAlloc<'a> = &'a mut dyn FnMut(Sig, Sig, &[u8], Option<(usize, u32)>) -> u32;

/// A copy of plugin `from`'s record for plugin `to`, with FormIDs in `to`'s numbering.
pub fn copy_as_override(
    set: &PluginSet,
    from: usize,
    to: usize,
    rec: &Record,
    strings: Option<StringLookup>,
) -> Result<Record> {
    copy_with_strings(set, from, to, rec, strings, None)
}

/// The same for a localized plugin: texts get IDs through `alloc`.
pub fn copy_with_strings(
    set: &PluginSet,
    from: usize,
    to: usize,
    rec: &Record,
    strings: Option<StringLookup>,
    mut alloc: Option<StringAlloc>,
) -> Result<Record> {
    let src = &set.plugins[from];
    let dst = &set.plugins[to];
    let map = |id: u32| -> Result<u32> {
        let g = set.to_global(from, FormId(id));
        set.to_local(to, g)
            .map(|f| f.0)
            .ok_or_else(|| Error::Unreachable {
                plugin: dst.entry.name.clone(),
                form: g,
            })
    };
    let mut out = rec.clone();
    out.header.form_id = FormId(map(rec.form_id().0)?);
    // The numbering matches (the same file, or the same masters in the same places): bytes as is.
    let identity = (0..=src.masters.len() as u32)
        .all(|i| map((i << 24) | 0x800).ok() == Some((i << 24) | 0x800));
    if !identity {
        let localized = src.plugin.flags().has(RecordFlags::LOCALIZED);
        let mut v = openck_model::decode(rec, localized)?.ok_or(Error::NoSchema(rec.sig()))?;
        if v.raw_count() > 0 {
            return Err(Error::RawFields(
                rec.sig(),
                set.to_global(from, rec.form_id()),
            ));
        }
        let mut err = None;
        v.map_form_ids(|id| match map(id) {
            Ok(n) => n,
            Err(e) => {
                err.get_or_insert(e);
                id
            }
        });
        if let Some(e) = err {
            return Err(e);
        }
        v.write_to(&mut out)?;
    }
    // Cell offsets (OFST) refer to the source file: in another plugin they would point nowhere.
    if rec.sig() == Sig(*b"WRLD") && from != to {
        let mut fields = out.fields()?;
        let n = fields.len();
        fields.retain(|f| f.sig != Sig(*b"OFST"));
        if fields.len() != n {
            out.set_fields(fields);
        }
    }
    let from_loc = src.plugin.flags().has(RecordFlags::LOCALIZED);
    let to_loc = dst.plugin.flags().has(RecordFlags::LOCALIZED);
    if from_loc != to_loc || (from_loc && from != to) {
        let mut fields = out.fields()?;
        let at = openck_defs::lstring_positions(rec.sig().0, fields.iter().map(|f| (f.sig.0, &f.data[..])));
        if !at.is_empty() {
            if to_loc && alloc.is_none() {
                return Err(Error::LocalizedTarget(set.to_global(from, rec.form_id())));
            }
            for i in at {
                let f = &mut fields[i];
                let id = <[u8; 4]>::try_from(&f.data[..])
                    .map(u32::from_le_bytes)
                    .unwrap_or(0);
                let mut text = match (id, strings) {
                    _ if !from_loc => f.data.strip_suffix(b"\0").unwrap_or(&f.data).to_vec(),
                    (0, _) => Vec::new(),
                    (_, Some(s)) => {
                        s(from, rec.sig(), f.sig, id).ok_or(Error::NoString(f.sig, id))?
                    }
                    (_, None) => return Err(Error::NoString(f.sig, id)),
                };
                if let (true, Some(give)) = (to_loc, alloc.as_mut()) {
                    let src = (from_loc && id != 0).then_some((from, id));
                    let id = if text.is_empty() { 0 } else { give(rec.sig(), f.sig, &text, src) };
                    *f = Field::new(f.sig, id.to_le_bytes().to_vec());
                    continue;
                }
                text.push(0);
                *f = Field::new(f.sig, text);
            }
            out.set_fields(fields);
        }
    }
    Ok(out)
}

/// The cell (local to the plugin) and the group kind where plugin record `id` lies.
pub fn container_cell(plugin: &Plugin, id: FormId) -> Option<(FormId, RefGroup)> {
    fn go(
        es: &[Entry],
        id: FormId,
        cur: Option<(FormId, RefGroup)>,
    ) -> Option<Option<(FormId, RefGroup)>> {
        for e in es {
            match e {
                Entry::Record(r) if r.form_id() == id => return Some(cur),
                Entry::Record(_) => {}
                Entry::Group(g) => {
                    let here = match g.header.group_type {
                        openck_esp::GroupType::CellPersistent => {
                            Some((g.header.label_form_id(), RefGroup::Persistent))
                        }
                        openck_esp::GroupType::CellTemporary
                        | openck_esp::GroupType::CellVisibleDistant => {
                            Some((g.header.label_form_id(), RefGroup::Temporary))
                        }
                        _ => cur,
                    };
                    if let Some(x) = go(&g.entries, id, here) {
                        return Some(x);
                    }
                }
            }
        }
        None
    }
    go(&plugin.entries, id, None).flatten()
}

/// What to do in the plugin to put a reference in a new place.
#[derive(Clone, Debug)]
pub struct Move {
    /// The reference's FormID in the plugin's numbering.
    pub reference: FormId,
    /// The new reference record (with new `DATA`/`XSCL`).
    pub record: Record,
    /// Where the record lies in the plugin now (`None` means the plugin does not have the reference yet).
    pub from: Option<(FormId, RefGroup)>,
    /// Where to put it.
    pub to: (FormId, RefGroup),
    /// The cell (global) after the move.
    pub to_cell: GlobalId,
    /// A copy of the world to add to the plugin.
    pub new_world: Option<Record>,
    /// A copy of the cell to add to the plugin, and its place.
    pub new_cell: Option<(Record, CellPlace)>,
}

impl Move {
    /// The reference changes cell.
    pub fn changes_cell(&self) -> bool {
        self.from.is_some_and(|f| f != self.to)
    }
}

/// Write a reference's DATA and XSCL (no XSCL at scale 1).
pub fn set_transform(rec: &mut Record, t: &Transform) -> Result<()> {
    let mut fields = rec.fields()?;
    let data = Field::new(Sig(*b"DATA"), t.data_bytes().to_vec());
    match fields.iter_mut().find(|f| f.sig.0 == *b"DATA") {
        Some(f) => *f = data,
        None => fields.push(data),
    }
    let xscl = fields.iter().position(|f| f.sig.0 == *b"XSCL");
    match (xscl, t.scale == 1.0) {
        (Some(i), true) => {
            fields.remove(i);
        }
        (Some(i), false) => fields[i] = Field::new(Sig(*b"XSCL"), t.scale.to_le_bytes().to_vec()),
        (None, false) => {
            // ⚠ XSCL's place is before DATA (the xEdit schema order).
            let at = fields
                .iter()
                .position(|f| f.sig.0 == *b"DATA")
                .unwrap_or(fields.len());
            fields.insert(
                at,
                Field::new(Sig(*b"XSCL"), t.scale.to_le_bytes().to_vec()),
            );
        }
        (None, true) => {}
    }
    if fields != rec.fields()? {
        rec.set_fields(fields);
    }
    Ok(())
}

/// Copies of the world and cell the plugin lacks in order to put its own record into the cell.
#[derive(Clone, Debug, Default)]
pub struct CellCopies {
    pub world: Option<Record>,
    pub cell: Option<(Record, CellPlace)>,
}

/// What to add to plugin `p` so that it has cell `cell` (and its world): copies of the versions visible to it.
pub fn plan_cell(
    world: &World,
    set: &PluginSet,
    p: usize,
    cell: GlobalId,
    strings: Option<StringLookup>,
) -> Result<CellCopies> {
    plan_cell_with_strings(world, set, p, cell, strings, None)
}

/// The same for a localized plugin, see [`copy_with_strings`].
pub fn plan_cell_with_strings(
    world: &World,
    set: &PluginSet,
    p: usize,
    cell: GlobalId,
    strings: Option<StringLookup>,
    mut alloc: Option<StringAlloc>,
) -> Result<CellCopies> {
    let mut out = CellCopies::default();
    if set.record(p, cell).is_some() {
        return Ok(out);
    }
    let local = |g: GlobalId| {
        set.to_local(p, g).ok_or_else(|| Error::Unreachable {
            plugin: set.plugins[p].entry.name.clone(),
            form: g,
        })
    };
    let q = visible_version(set, p, cell).ok_or(Error::NoForm(cell))?;
    let rec = copy_with_strings(set, q, p, set.record(q, cell).unwrap(), strings, alloc.as_mut().map(|a| &mut **a as _))?;
    let kind = world.cells.get(&cell).ok_or(Error::NoForm(cell))?.kind;
    let place = match kind {
        CellKind::Interior => CellPlace::Interior,
        CellKind::Exterior { world: w, x, y } => CellPlace::Exterior {
            world: local(w)?,
            x,
            y,
        },
        CellKind::Persistent { world: w } => CellPlace::WorldPersistent { world: local(w)? },
    };
    if let Some(w) = kind.world()
        && set.record(p, w).is_none()
    {
        let q = visible_version(set, p, w).ok_or(Error::NoForm(w))?;
        out.world = Some(copy_with_strings(set, q, p, set.record(q, w).unwrap(), strings, alloc)?);
    }
    out.cell = Some((rec, place));
    Ok(out)
}

/// Add the copies from [`plan_cell`] through history (inside an open step). Whatever the plugin already has (a
/// neighbouring cell of the same step may have added the world copy) is skipped.
pub fn apply_cell(history: &mut History, plugin: &mut Plugin, copies: CellCopies) -> Result<()> {
    if let Some(w) = copies.world
        && plugin.find_record(w.form_id()).is_none()
    {
        history.insert_record(plugin, w)?;
    }
    if let Some((c, place)) = copies.cell
        && plugin.find_record(c.form_id()).is_none()
    {
        history.insert_cell(plugin, c, None, place)?;
    }
    Ok(())
}

/// Plan moving reference `r` in plugin `p` by transform `t`.
pub fn plan_move(
    world: &World,
    set: &PluginSet,
    p: usize,
    r: GlobalId,
    t: Transform,
    strings: Option<StringLookup>,
) -> Result<Move> {
    plan_move_to(world, set, p, r, t, None, strings)
}

/// The same into the given cell, which may be of another place; `None`: where the reference is, by its coordinates.
pub fn plan_move_to(
    world: &World,
    set: &PluginSet,
    p: usize,
    r: GlobalId,
    t: Transform,
    cell: Option<GlobalId>,
    strings: Option<StringLookup>,
) -> Result<Move> {
    let info = world.refs.get(&r).ok_or(Error::NotRef(r))?;
    let dst = &set.plugins[p];
    let local = |g: GlobalId| {
        set.to_local(p, g).ok_or_else(|| Error::Unreachable {
            plugin: dst.entry.name.clone(),
            form: g,
        })
    };
    let reference = local(r)?;
    // The record: its own, or a copy of the visible version.
    let (mut record, from) = match set.record(p, r) {
        Some(rec) => (rec.clone(), container_cell(&dst.plugin, reference)),
        None => {
            let q = visible_version(set, p, r).ok_or(Error::NoForm(r))?;
            (
                copy_as_override(set, q, p, set.record(q, r).unwrap(), strings)?,
                None,
            )
        }
    };
    set_transform(&mut record, &t)?;
    let cur_cell = world.cells.get(&info.cell);
    let group = if info.persistent {
        RefGroup::Persistent
    } else {
        RefGroup::Temporary
    };
    // The new cell: for a temporary exterior reference, by coordinates.
    let to_cell = match cur_cell.map(|c| c.kind) {
        _ if cell.is_some() => cell.unwrap_or(info.cell),
        Some(CellKind::Exterior { world: w, .. }) if !info.persistent => {
            let (x, y) = grid_of(t.pos[0], t.pos[1]);
            world
                .cell_at(w, x, y)
                .ok_or(Error::NoCell { world: w, x, y })?
        }
        _ => info.cell,
    };
    let to = (local(to_cell)?, group);
    let copies = plan_cell(world, set, p, to_cell, strings)?;
    Ok(Move {
        reference,
        record,
        from,
        to,
        to_cell,
        new_world: copies.world,
        new_cell: copies.cell,
    })
}

/// The "persistent" reference record flag (for REFR, ACHR; docs/formats/record-flags.md).
pub const PERSISTENT: u32 = 0x0000_0400;

/// Make reference `r` persistent: the CK does this when another form starts pointing at the reference (sample
/// 2026-12-05:
/// a package's location was changed to an interior reference; the CK set flag 0x400 on it and moved it from the cell's
/// temporary group to the end of the persistent one, without changing the body). An exterior reference goes into the
/// world's persistent cell ⚠ (by how the game files are laid out, there is no CK sample). An already persistent one
/// gives
/// `None`. Executed by the same [`apply_move`].
pub fn plan_persistent(
    world: &World,
    set: &PluginSet,
    p: usize,
    r: GlobalId,
    strings: Option<StringLookup>,
) -> Result<Option<Move>> {
    let info = world.refs.get(&r).ok_or(Error::NotRef(r))?;
    if info.persistent {
        return Ok(None);
    }
    let mut m = plan_move(world, set, p, r, info.transform, strings)?;
    m.record.header.flags.set(PERSISTENT, true);
    let to_cell = match world.cells.get(&info.cell).map(|c| c.kind) {
        Some(CellKind::Exterior { world: w, .. }) => {
            world.worlds.get(&w).and_then(|x| x.persistent_cell).ok_or(Error::NoPersistentCell(w))?
        }
        _ => info.cell,
    };
    let local = set.to_local(p, to_cell).ok_or_else(|| Error::Unreachable {
        plugin: set.plugins[p].entry.name.clone(),
        form: to_cell,
    })?;
    let copies = plan_cell(world, set, p, to_cell, strings)?;
    m.to = (local, RefGroup::Persistent);
    m.to_cell = to_cell;
    m.new_world = copies.world;
    m.new_cell = copies.cell;
    Ok(Some(m))
}

/// Perform the move in one history step (or inside an already open step). Returns the reference for
/// [`World::put_ref`]; the set (`PluginSet`) must be reindexed for the plugin after the edit.
pub fn apply_move(
    history: &mut History,
    plugin: &mut Plugin,
    set: &PluginSet,
    p: usize,
    mv: Move,
) -> Result<RefInfo> {
    let own_step = !history.is_open();
    history.begin(pick("Move Reference", "Перемещение ссылки"));
    let r = (|| -> Result<()> {
        apply_cell(
            history,
            plugin,
            CellCopies {
                world: mv.new_world.clone(),
                cell: mv.new_cell.clone(),
            },
        )?;
        match mv.from {
            Some(f) if f == mv.to => history.replace(plugin, mv.reference, mv.record.clone())?,
            Some(_) => {
                history.remove(plugin, mv.reference)?;
                history.insert_ref(plugin, mv.to.0, mv.to.1, mv.record.clone())?;
            }
            None => history.insert_ref(plugin, mv.to.0, mv.to.1, mv.record.clone())?,
        }
        Ok(())
    })();
    if let Err(e) = r {
        if own_step {
            history.rollback(plugin);
        }
        return Err(e);
    }
    if own_step {
        history.commit();
    }
    ref_info(
        set,
        p,
        &mv.record,
        mv.to_cell,
        mv.to.1 == RefGroup::Persistent,
    )
}
