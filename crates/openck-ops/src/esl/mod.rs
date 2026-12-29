//! ESL: light plugins (docs/formats/plugin.md#formid-и-esl).
//!
//! A light plugin's own forms must have object IDs in range: with HEDR 1.70 `0x800–0xFFF`
//! (2048 numbers), with **1.71** `0x001–0xFFF` (4095; Bethesda does this: `_ResourcePack.esl` starts
//! at `0x001`). [`check`] tells whether a plugin can be flagged ESL and what that takes; [`convert`]
//! renumbers its own forms into the range and sets the flag.
//!
//! Renumbering breaks whatever refers to the plugin's forms from outside: dependent plugins, saves,
//! scripts with `GetFormFromFile`, files named by FormID (NPC faces in FaceGen, dialogue voice files).
//! So numbers already in range are left alone, and [`check`] lists what will break.

use std::collections::{BTreeMap, HashMap, HashSet};

use openck_esp::{CellPlace, Entry, Field, FormId, GroupType, Plugin, Record, RecordFlags, Sig};
use openck_lang::tr;
use openck_model::{Item, Options, decode_opts};
use openck_plugins::PluginSet;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Model(#[from] openck_model::Error),
    #[error("{}", tr!("{own} own forms, but the range of a light plugin holds {capacity}",
        "своих форм {own}, а в диапазоне light-плагина помещается {capacity}"))]
    TooMany { own: usize, capacity: usize },
    #[error(
        "{}", tr!("{sig} {id}: subrecord {sub} is not decoded by the schema and holds a form number that has to change; it cannot be replaced safely",
            "{sig} {id}: подзапись {sub} не разобрана по схеме и содержит номер формы, которую надо перенумеровать — заменить его безопасно нельзя")
    )]
    RawReference { sig: Sig, id: FormId, sub: Sig },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The HEDR version that allows object IDs below 0x800.
pub const HEDR_171: f32 = 1.71;
/// The last object ID of a light plugin.
pub const LIGHT_MAX: u32 = 0xFFF;

/// Object ID range of a light plugin for a HEDR version.
pub fn light_range(hedr_171: bool) -> std::ops::RangeInclusive<u32> {
    if hedr_171 {
        0x001..=LIGHT_MAX
    } else {
        0x800..=LIGHT_MAX
    }
}

/// What is known about a plugin with respect to ESL.
#[derive(Clone, Debug, Default)]
pub struct EslCheck {
    /// Own forms (new, not overrides).
    pub own: usize,
    /// Own forms with object IDs out of range (with HEDR 1.71): they will have to be renumbered.
    pub out_of_range: Vec<FormId>,
    /// Whether there are enough numbers with HEDR 1.71 (4095) and with 1.70 (2048).
    pub fits_171: bool,
    pub fits_170: bool,
    /// Already light.
    pub already_light: bool,
    /// New cells: in a light plugin they have known problems (changes to them may not be
    /// saved); xEdit and the CK warn about this.
    pub new_cells: Vec<FormId>,
    /// Plugins of the set that have this one as a master: renumbering will break their references.
    pub dependents: Vec<String>,
    /// NPC_ (FaceGen files are named by FormID) and INFO (voice files by the response FormID) that get renumbered.
    pub renumbered_npcs: Vec<FormId>,
    pub renumbered_infos: Vec<FormId>,
}

impl EslCheck {
    /// Can be flagged ESL without renumbering.
    pub fn ready(&self) -> bool {
        self.fits_171 && self.out_of_range.is_empty()
    }
}

/// Check plugin `p` of the set.
pub fn check(set: &PluginSet, p: usize) -> EslCheck {
    let plugin = &set.plugins[p].plugin;
    let own_index = plugin.masters().len() as u8;
    let range = light_range(true);
    let mut c = EslCheck {
        already_light: plugin.is_light(),
        ..Default::default()
    };
    plugin.visit(|_, r| {
        let id = r.form_id();
        if id.master_index() < own_index {
            return;
        }
        c.own += 1;
        let sig = r.sig();
        if sig == Sig(*b"CELL") {
            c.new_cells.push(id);
        }
        if !range.contains(&id.object_id()) {
            c.out_of_range.push(id);
            if sig == Sig(*b"NPC_") {
                c.renumbered_npcs.push(id);
            } else if sig == Sig(*b"INFO") {
                c.renumbered_infos.push(id);
            }
        }
    });
    c.fits_171 = c.own <= range.clone().count();
    c.fits_170 = c.own <= light_range(false).count();
    c.dependents = set
        .plugins
        .iter()
        .filter(|l| l.masters.contains(&p))
        .map(|l| l.entry.name.clone())
        .collect();
    c
}

/// Conversion result.
#[derive(Clone, Debug)]
pub struct Converted {
    pub plugin: Plugin,
    /// Old local FormID → new (renumbered ones only).
    pub renumbered: BTreeMap<FormId, FormId>,
}

/// Make a plugin light: renumber its own forms out of range into free numbers (first
/// `0x800–0xFFF`, then, if that is not enough, `0x001–0x7FF` with HEDR 1.71), replace references to them in all
/// records and group labels, move interior cells into their new blocks, set the ESL flag.
/// The plugin in the set is not changed; a copy is returned.
pub fn convert(plugin: &Plugin) -> Result<Converted> {
    let own_index = plugin.masters().len() as u32;
    let own = |id: FormId| id.master_index() as u32 >= own_index;
    let mut ids: Vec<(FormId, Sig)> = Vec::new();
    plugin.visit(|_, r| {
        if own(r.form_id()) {
            ids.push((r.form_id(), r.sig()));
        }
    });
    let capacity = light_range(true).count();
    if ids.len() > capacity {
        return Err(Error::TooMany {
            own: ids.len(),
            capacity,
        });
    }
    // Numbers in range stay; the rest get free numbers, HEDR 1.70-compatible ones first.
    let used: HashSet<u32> = ids
        .iter()
        .map(|(id, _)| id.object_id())
        .filter(|o| light_range(true).contains(o))
        .collect();
    let mut free = light_range(false)
        .chain(0x001..0x800)
        .filter(|o| !used.contains(o));
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut renumbered = BTreeMap::new();
    for (id, _) in &ids {
        if light_range(true).contains(&id.object_id()) {
            continue;
        }
        let o = free.next().expect("ёмкость проверена выше");
        let new = FormId((own_index << 24) | o);
        // A "this file" index larger than the number of masters (happens in Bethesda files) is normalized.
        map.insert(id.0, new.0);
        renumbered.insert(*id, new);
    }
    let low = ids
        .iter()
        .map(|(id, _)| map.get(&id.0).map_or(id.object_id(), |n| n & 0xFFF))
        .any(|o| o < 0x800);

    let mut out = renumber(plugin, &map)?;
    // TES4: ESL flag, HEDR 1.71 if there are numbers below 0x800, next object ID past the last used one.
    out.header.header.flags.set(RecordFlags::ESL, true);
    let mut fields = out.header.fields()?;
    if let Some(h) = fields.iter_mut().find(|f| f.sig == Sig(*b"HEDR"))
        && h.data.len() >= 12
    {
        let mut d = h.data.to_vec();
        if low {
            d[0..4].copy_from_slice(&HEDR_171.to_le_bytes());
        }
        let max = ids
            .iter()
            .map(|(id, _)| map.get(&id.0).map_or(id.object_id(), |n| n & 0xFFF))
            .filter(|o| *o <= LIGHT_MAX)
            .max()
            .unwrap_or(0x7FF);
        d[8..12].copy_from_slice(&((max + 1).min(LIGHT_MAX + 1)).to_le_bytes());
        *h = Field::new(h.sig, d);
    }
    out.header.set_fields(fields);
    Ok(Converted {
        plugin: out,
        renumbered,
    })
}

/// Renumber a plugin's forms by `map` (local FormID → new): record headers, references in all
/// subrecords, group labels; interior cells move into blocks by their new numbers. TES4 flags and HEDR
/// are not changed.
pub fn renumber(plugin: &Plugin, map: &HashMap<u32, u32>) -> Result<Plugin> {
    if map.is_empty() {
        return Ok(plugin.clone());
    }
    let watch: HashSet<u32> = map.keys().copied().collect();
    remap(plugin, |id| map.get(&id).copied().unwrap_or(id), &watch)
}

/// Replace each FormID of the plugin with `f(id)`: record headers, references in subrecords (by schema),
/// child group labels; interior cells whose block differs by the new number are moved. Zero is not passed
/// to `f`. `watch` is the numbers that must not remain in subrecords not parsed by schema:
/// if one is found, it is an [`Error::RawReference`] error. TES4 is not changed.
///
/// Needed by the ESL converter (own forms into the light range) and plugin merging (shifting master indices and
/// renumbering, `openck-merge`).
pub fn remap(plugin: &Plugin, f: impl Fn(u32) -> u32, watch: &HashSet<u32>) -> Result<Plugin> {
    let mut out = plugin.clone();
    let localized = out.flags().has(RecordFlags::LOCALIZED);
    let mut error = None;
    out.for_each_record_mut(|r| {
        if error.is_some() {
            return;
        }
        let id = r.form_id().0;
        if id != 0 {
            r.header.form_id = FormId(f(id));
        }
        if let Err(e) = remap_fields(r, &f, watch, localized) {
            error = Some(e);
        }
    });
    if let Some(e) = error {
        return Err(e);
    }
    remap_labels(&mut out.entries, &f);
    // An interior cell lies in a block by the last digits of its object ID, so it is moved (with its children).
    for id in misplaced_interiors(&out) {
        if let Some(removed) = out.remove_record(id) {
            out.insert_cell(removed.record, removed.children, CellPlace::Interior)?;
        }
    }
    // Compressed records with new numbers have a different length: world cell offsets shifted.
    out.refresh_offsets();
    Ok(out)
}

/// Interior cells (in the CELL top group) that are not in the block and subblock of their FormID.
fn misplaced_interiors(p: &Plugin) -> Vec<FormId> {
    let mut out = Vec::new();
    p.visit(|groups, r| {
        if r.sig() != Sig(*b"CELL") {
            return;
        }
        let top_cell = groups
            .first()
            .is_some_and(|g| g.group_type == GroupType::Top && g.label == *b"CELL");
        if !top_cell {
            return;
        }
        let (b, s) = openck_esp::interior_block(r.form_id());
        let blk = groups
            .iter()
            .find(|g| g.group_type == GroupType::InteriorBlock);
        let sub = groups
            .iter()
            .find(|g| g.group_type == GroupType::InteriorSubBlock);
        let ok = blk.is_some_and(|g| i32::from_le_bytes(g.label) == b)
            && sub.is_some_and(|g| i32::from_le_bytes(g.label) == s);
        if !ok {
            out.push(r.form_id());
        }
    });
    out
}

/// Replace FormIDs in a record's subrecords. Subrecords not parsed by schema are checked: if their
/// bytes contain a number being replaced, it is an error (it cannot be replaced blindly).
fn remap_fields(
    r: &mut Record,
    f: &impl Fn(u32) -> u32,
    old: &HashSet<u32>,
    localized: bool,
) -> Result<()> {
    let Some(mut v) = decode_opts(
        r,
        &Options {
            localized,
            lookup: None,
        },
    )?
    else {
        // A type outside the schema: byte check only.
        for f in r.fields()? {
            check_raw(r, &f, old)?;
        }
        return Ok(());
    };
    for it in &v.items {
        if let Item::Raw { field, .. } | Item::Unknown(field) = it {
            check_raw(r, field, old)?;
        }
    }
    let mut changed = false;
    v.map_form_ids(|id| {
        let n = f(id);
        changed |= n != id;
        n
    });
    if changed {
        v.write_to(r)?;
    }
    Ok(())
}

fn check_raw(r: &Record, f: &Field, old: &HashSet<u32>) -> Result<()> {
    let hit = f
        .data
        .windows(4)
        .any(|w| old.contains(&u32::from_le_bytes(w.try_into().unwrap())));
    if hit {
        return Err(Error::RawReference {
            sig: r.sig(),
            id: r.form_id(),
            sub: f.sig,
        });
    }
    Ok(())
}

/// Child group labels (world, cell, topic, persistent/temporary) are the parent's FormID.
fn remap_labels(es: &mut [Entry], f: &impl Fn(u32) -> u32) {
    for e in es {
        if let Entry::Group(g) = e {
            if matches!(
                g.header.group_type,
                GroupType::WorldChildren
                    | GroupType::CellChildren
                    | GroupType::TopicChildren
                    | GroupType::CellPersistent
                    | GroupType::CellTemporary
            ) {
                let id = u32::from_le_bytes(g.header.label);
                if id != 0 {
                    g.header.label = f(id).to_le_bytes();
                }
            }
            remap_labels(&mut g.entries, f);
        }
    }
}

#[cfg(test)]
mod tests;
