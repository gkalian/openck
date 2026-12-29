//! Editing a region (Region Painter without a UI): areas and cells' XCLR in one history step.
//!
//! Only cells whose region membership changed because of this edit are changed. XCLR mismatches
//! that existed before (found by [`crate::region::check`]) are not fixed. Where there is no exterior cell but the area touches
//! it,
//! a new one is created, as in the CK ([`new_cell`]).

use openck_esp::{CellPlace, Field, FormId, ObjectIds, Plugin, Record, RecordFlags, RecordHeader, Sig};
use openck_history::History;
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};
use crate::edit::{
    CellCopies, StringLookup, apply_cell, copy_as_override, plan_cell, visible_version,
};
use crate::{CellKind, World};

use crate::region::{Error, Region, Result};

const XCLR: Sig = Sig(*b"XCLR");
/// CELL subrecords that come before XCLR (the order of the set and of the xEdit schema).
const BEFORE_XCLR: [&[u8; 4]; 13] = [
    b"EDID", b"FULL", b"DATA", b"XCLC", b"XCLL", b"TVDT", b"MHDT", b"LTMP", b"LNAM", b"XCLW",
    b"XNAM", b"VMAD", b"XCLR",
];

/// A new version of a cell.
#[derive(Clone, Debug)]
pub struct CellEdit {
    pub cell: GlobalId,
    /// `true` means the region was added to XCLR, `false` that it was removed.
    pub added: bool,
    record: Record,
    /// Copies, if the plugin does not have the cell (the cell itself already has the new XCLR).
    copies: Option<CellCopies>,
    /// The cell did not exist and was created ([`new_cell`]).
    pub created: bool,
}

/// A region edit.
#[derive(Clone, Debug)]
pub struct RegionEdit {
    pub region: GlobalId,
    record: Record,
    replace: bool,
    created: bool,
    pub cells: Vec<CellEdit>,
}

fn local(set: &PluginSet, p: usize, g: GlobalId) -> Result<FormId> {
    set.to_local(p, g).ok_or_else(|| Error::Unreachable {
        plugin: set.plugins[p].entry.name.clone(),
        form: g,
    })
}

/// The region record as plugin `p` sees it, and whether it is in the plugin itself.
fn record_of(
    set: &PluginSet,
    p: usize,
    id: GlobalId,
    strings: Option<StringLookup>,
) -> Result<(Record, bool)> {
    let q = visible_version(set, p, id).ok_or(Error::NoRegion(id))?;
    let rec = set.record(q, id).unwrap();
    if rec.sig().0 != *b"REGN" {
        return Err(Error::NoRegion(id));
    }
    if q == p {
        return Ok((rec.clone(), true));
    }
    Ok((copy_as_override(set, q, p, rec, strings)?, false))
}

/// The region as plugin `p` sees it (FormIDs in its numbering).
pub fn region(
    set: &PluginSet,
    p: usize,
    id: GlobalId,
    strings: Option<StringLookup>,
) -> Result<Region> {
    let (rec, _) = record_of(set, p, id, strings)?;
    Ok(Region::decode(&rec.fields()?))
}

/// A cell's XCLR with or without the region; an empty XCLR is not written.
fn set_member(fields: &mut Vec<Field>, region: FormId, member: bool) -> bool {
    let id = region.0.to_le_bytes();
    let at = fields.iter().position(|f| f.sig == XCLR);
    let mut list: Vec<u8> = at.map(|i| fields[i].data.to_vec()).unwrap_or_default();
    let has = list.as_chunks::<4>().0.contains(&id);
    if has == member {
        return false;
    }
    if member {
        list.extend(id);
    } else {
        list = list
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|x| **x != id)
            .flatten()
            .copied()
            .collect();
    }
    match (at, list.is_empty()) {
        (Some(i), true) => {
            fields.remove(i);
        }
        (Some(i), false) => fields[i] = Field::new(XCLR, list),
        (None, _) => {
            let i = fields
                .iter()
                .rposition(|f| BEFORE_XCLR.contains(&&f.sig.0))
                .map_or(0, |i| i + 1);
            fields.insert(i, Field::new(XCLR, list));
        }
    }
    true
}

/// A new exterior cell, as the CK creates it when editing a region and there is no cell at that place (from the CK
/// code,
/// 2026-12-04): no name, DATA flags only "has water" (0x2), coordinates in XCLC; LTMP 0 and XCLW `FLT_MAX` ("world
/// water
/// height"), as in 71,000 unnamed exterior cells of Skyrim.esm and the DLC. The record is compressed, like every CELL
/// from
/// the CK. No LAND is created.
pub fn new_cell(id: FormId, x: i32, y: i32, region: FormId) -> Record {
    let mut header = RecordHeader::new(Sig(*b"CELL"), id);
    header.flags.set(RecordFlags::COMPRESSED, true);
    let mut xclc = Vec::with_capacity(12);
    xclc.extend(x.to_le_bytes());
    xclc.extend(y.to_le_bytes());
    xclc.extend([0; 4]);
    Record::new(
        header,
        vec![
            Field::new(Sig(*b"DATA"), vec![2, 0]),
            Field::new(Sig(*b"XCLC"), xclc),
            Field::new(Sig(*b"LTMP"), vec![0; 4]),
            Field::new(Sig(*b"XCLW"), f32::MAX.to_le_bytes().to_vec()),
            Field::new(XCLR, region.0.to_le_bytes().to_vec()),
        ],
    )
}

/// Cells whose membership changed: was (`old`) → became (`new`).
fn plan_cells(
    world: &World,
    set: &PluginSet,
    p: usize,
    id: GlobalId,
    (old, new): (&Region, &Region),
    strings: Option<StringLookup>,
    ids: &mut ObjectIds,
) -> Result<Vec<CellEdit>> {
    let region = local(set, p, id)?;
    let space = |r: &Region| {
        r.world
            .filter(|w| *w != 0)
            .map(|w| set.to_global(p, FormId(w)))
    };
    let (old_w, new_w) = (space(old), space(new));
    let mut out = Vec::new();
    let mut cells: Vec<_> = world.cells.values().collect();
    cells.sort_by_key(|c| c.id);
    for c in cells {
        let CellKind::Exterior { world: w, x, y } = c.kind else {
            continue;
        };
        let was = old_w == Some(w) && old.covers(x, y);
        let now = new_w == Some(w) && new.covers(x, y);
        if was == now || visible_version(set, p, c.id).is_none() {
            continue;
        }
        let (mut record, mut copies) = match set.record(p, c.id) {
            Some(r) => (r.clone(), None),
            None => {
                let copies = plan_cell(world, set, p, c.id, strings)?;
                let rec = copies.cell.as_ref().unwrap().0.clone();
                (rec, Some(copies))
            }
        };
        let mut fields = record.fields()?;
        if !set_member(&mut fields, region, now) {
            continue;
        }
        record.set_fields(fields);
        if let Some(x) = copies.as_mut().and_then(|c| c.cell.as_mut()) {
            x.0 = record.clone();
        }
        out.push(CellEdit {
            cell: c.id,
            added: now,
            record,
            copies,
            created: false,
        });
    }
    // The CK puts the region into the cells of each area's bounds, creating missing ones. We do not walk the bounds
    // themselves if the areas did not change: in that case the CK does not touch them either.
    let Some(w) = new_w.filter(|_| old_w != new_w || old.areas != new.areas) else {
        return Ok(out);
    };
    let mut want = std::collections::BTreeSet::new();
    for a in &new.areas {
        let p = a.points();
        if p.len() < 3 {
            continue;
        }
        let cell = |v: f32| (v / crate::CELL_SIZE).floor() as i32;
        let lo = |k: usize| cell(p.iter().map(|v| v[k]).fold(f32::MAX, f32::min));
        let hi = |k: usize| cell(p.iter().map(|v| v[k]).fold(f32::MIN, f32::max));
        for y in lo(1)..=hi(1) {
            for x in lo(0)..=hi(0) {
                if world.cell_at(w, x, y).is_none() && a.covers(x, y) {
                    want.insert((y, x));
                }
            }
        }
    }
    if want.is_empty() {
        return Ok(out);
    }
    let world_copy = match set.record(p, w) {
        Some(_) => None,
        None => {
            let q = visible_version(set, p, w).ok_or(Error::NoWorld)?;
            Some(copy_as_override(set, q, p, set.record(q, w).unwrap(), strings)?)
        }
    };
    let wl = local(set, p, w)?;
    for (y, x) in want {
        let cid = ids
            .alloc()
            .ok_or_else(|| Error::NoObjectIds(set.plugins[p].entry.name.clone()))?;
        let record = new_cell(cid, x, y, region);
        out.push(CellEdit {
            cell: set.to_global(p, cid),
            added: true,
            record: record.clone(),
            copies: Some(CellCopies {
                world: world_copy.clone(),
                cell: Some((record, CellPlace::Exterior { world: wl, x, y })),
            }),
            created: true,
        });
    }
    Ok(out)
}

/// Replace a region: `new` is in plugin `p`'s numbering (take it via [`region`] and change it).
pub fn plan(
    world: &World,
    set: &PluginSet,
    p: usize,
    id: GlobalId,
    new: &Region,
    strings: Option<StringLookup>,
) -> Result<RegionEdit> {
    let (mut record, replace) = record_of(set, p, id, strings)?;
    let old = Region::decode(&record.fields()?);
    for (i, a) in new.areas.iter().enumerate() {
        // An area that was not touched stays as it was.
        if !old.areas.contains(a) {
            a.validate(i)?;
        }
    }
    record.set_fields(new.encode());
    let mut ids = set.plugins[p].plugin.object_ids();
    Ok(RegionEdit {
        region: id,
        record,
        replace,
        created: false,
        cells: plan_cells(world, set, p, id, (&old, new), strings, &mut ids)?,
    })
}

/// A new region (`new` is in the plugin's numbering; EDID and color are in `head`).
pub fn plan_new(
    world: &World,
    set: &PluginSet,
    p: usize,
    new: &Region,
    strings: Option<StringLookup>,
) -> Result<RegionEdit> {
    for (i, a) in new.areas.iter().enumerate() {
        a.validate(i)?;
    }
    let plugin = &set.plugins[p];
    let mut ids = plugin.plugin.object_ids();
    let id = ids
        .alloc()
        .ok_or_else(|| Error::NoObjectIds(plugin.entry.name.clone()))?;
    let record = Record::new(RecordHeader::new(Sig(*b"REGN"), id), new.encode());
    let g = set.to_global(p, id);
    let none = Region::default();
    Ok(RegionEdit {
        region: g,
        record,
        replace: false,
        created: true,
        cells: plan_cells(world, set, p, g, (&none, new), strings, &mut ids)?,
    })
}

/// Put the edit into the plugin in one history step (or inside an already open step).
pub fn apply(history: &mut History, plugin: &mut Plugin, edit: RegionEdit) -> Result<()> {
    let own = !history.is_open();
    history.begin(pick("Edit Region", "Правка региона"));
    let go = |history: &mut History, plugin: &mut Plugin| -> Result<()> {
        let id = edit.record.form_id();
        if edit.replace {
            history.replace(plugin, id, edit.record)?;
        } else {
            history.insert_record(plugin, edit.record)?;
        }
        if edit.created {
            history.reserve_id(plugin, id);
        }
        for c in edit.cells {
            let id = c.record.form_id();
            match c.copies {
                Some(copies) => apply_cell(history, plugin, copies)?,
                None => history.replace(plugin, id, c.record)?,
            }
            if c.created {
                history.reserve_id(plugin, id);
            }
        }
        Ok(())
    };
    if let Err(e) = go(history, plugin) {
        if own {
            history.rollback(plugin);
        }
        return Err(e);
    }
    if own {
        history.commit();
    }
    Ok(())
}
