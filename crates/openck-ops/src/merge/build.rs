//! Building the result: numbers, reference translation, tree merging, TES4.

use std::collections::{HashMap, HashSet};

use openck_esp::{
    CellPlace, Field, FormId, GroupType, Plugin, Record, RecordFlags, RefGroup, Sig, cell_grid,
};
use openck_lang::tr;
use openck_plugins::{GlobalId, PluginSet};

use crate::merge::{Conflict, Error, Merged, Options, Renumbered, Result, Target, is_own, localized};

const CELL: Sig = Sig(*b"CELL");
const INFO: Sig = Sig(*b"INFO");
const LAND: Sig = Sig(*b"LAND");
const NAVM: Sig = Sig(*b"NAVM");
const NAVI: Sig = Sig(*b"NAVI");
const NVMI: Sig = Sig(*b"NVMI");
const NVSI: Sig = Sig(*b"NVSI");

/// The first object ID handed out to new forms (as in the CK).
const FIRST_FREE: u32 = 0x800;

/// Merge plugins `members` of the set (indices in the set, any order) into one.
///
/// The first member's own forms keep their numbers; the following members' forms do too if the number is free,
/// otherwise they get a new one from `0x800` up. For a form several members have, the record of the latest one
/// stays, as in the game; overridden versions go to [`Merged::conflicts`].
///
/// Localized members are an [`Error::Localized`] error: use [`merge_localized`] for them.
pub fn merge(set: &PluginSet, members: &[usize], opts: &Options) -> Result<Merged> {
    for &m in members {
        let l = &set.plugins[m];
        if localized(&l.plugin) {
            return Err(Error::Localized(l.entry.name.clone()));
        }
    }
    merge_impl(set, members, opts, None)
}

/// The same as [`merge`], but with localized members: their strings are taken from the tables in `fs`
/// and renumbered, or embedded into the plugin, depending on `mode` (docs/formats/merge.md).
pub fn merge_localized(
    set: &PluginSet,
    fs: &openck_data::DataFs,
    members: &[usize],
    opts: &Options,
    mode: &crate::merge::Mode,
) -> Result<Merged> {
    let mut ms: Vec<usize> = members.to_vec();
    ms.sort_unstable();
    ms.dedup();
    let list: Vec<crate::merge::strings::Member> = ms
        .iter()
        .map(|&m| crate::merge::strings::Member {
            index: m,
            name: &set.plugins[m].entry.name,
            plugin: &set.plugins[m].plugin,
        })
        .collect();
    let mut warnings = Vec::new();
    let prep = crate::merge::strings::prepare(fs, &list, mode, &mut warnings)?;
    let mut m = merge_impl(set, &ms, opts, Some(&prep))?;
    if let Some(mut s) = prep.strings {
        crate::merge::strings::prune(&mut s, &m.plugin)?;
        m.strings = Some(s);
    }
    m.warnings.extend(warnings);
    Ok(m)
}

fn merge_impl(
    set: &PluginSet,
    members: &[usize],
    opts: &Options,
    prep: Option<&crate::merge::strings::Prepared>,
) -> Result<Merged> {
    let mut members: Vec<usize> = members.to_vec();
    members.sort_unstable();
    members.dedup();
    if members.len() < 2 {
        return Err(Error::TooFew);
    }
    let in_merge = |p: usize| members.binary_search(&p).is_ok();

    // The result's masters: the members' masters except the members themselves, in load order.
    let mut masters: Vec<usize> = members
        .iter()
        .flat_map(|&m| set.plugins[m].masters.iter().copied())
        .filter(|&p| !in_merge(p))
        .collect();
    masters.sort_unstable();
    masters.dedup();
    let master_pos: HashMap<usize, u32> = masters
        .iter()
        .enumerate()
        .map(|(i, &p)| (p, i as u32))
        .collect();
    let targets: HashMap<usize, Vec<Target>> = members
        .iter()
        .map(|&m| {
            let t = set.plugins[m]
                .masters
                .iter()
                .map(|&p| match master_pos.get(&p) {
                    Some(&i) => Target::Master(i),
                    None => Target::Member(p),
                })
                .collect();
            (m, t)
        })
        .collect();
    let light: HashSet<usize> = members
        .iter()
        .copied()
        .filter(|&m| set.plugins[m].entry.light)
        .collect();

    // Own form numbers: whoever takes a number first keeps it.
    let mut own_ids: Vec<(usize, u32, Sig)> = Vec::new();
    for &m in &members {
        let l = &set.plugins[m];
        let n = l.masters.len();
        let mask = if light.contains(&m) {
            0xFFF
        } else {
            0x00FF_FFFF
        };
        let mut seen = HashSet::new();
        l.plugin.visit(|_, r| {
            let id = r.form_id();
            if is_own(id, n) && seen.insert(id.object_id() & mask) {
                own_ids.push((m, id.object_id() & mask, r.sig()));
            }
        });
    }
    let mut used: HashSet<u32> = HashSet::new();
    let mut objects: HashMap<(usize, u32), u32> = HashMap::new();
    let mut pending = Vec::new();
    for &(m, o, sig) in &own_ids {
        if o != 0 && used.insert(o) {
            objects.insert((m, o), o);
        } else {
            pending.push((m, o, sig));
        }
    }
    let mut next = used
        .iter()
        .copied()
        .max()
        .map_or(FIRST_FREE, |x| x + 1)
        .max(FIRST_FREE);
    let mut renumbered = Vec::new();
    for (m, o, sig) in pending {
        while used.contains(&next) {
            next += 1;
        }
        if next > 0x00FF_FFFF {
            return Err(Error::OutOfIds);
        }
        used.insert(next);
        objects.insert((m, o), next);
        renumbered.push(Renumbered {
            member: m,
            sig,
            old: o,
            new: next,
        });
        next += 1;
    }

    let mut merged = Merged {
        name: opts.name.clone(),
        plugin: set.plugins[members[0]].plugin.clone(),
        members: members.clone(),
        masters: masters.clone(),
        renumbered,
        conflicts: Vec::new(),
        dependents: set
            .plugins
            .iter()
            .enumerate()
            .filter(|(p, l)| !in_merge(*p) && l.masters.iter().any(|&m| in_merge(m)))
            .map(|(_, l)| l.entry.name.clone())
            .collect(),
        objects,
        targets,
        light,
        warnings: Vec::new(),
        strings: None,
    };

    // Translating each member to the result's numbers and merging the trees in load order.
    let mut out: Option<Plugin> = None;
    for &m in &members {
        let l = &set.plugins[m];
        let n = l.masters.len();
        let mut watch = HashSet::new();
        l.plugin.visit(|_, r| {
            let id = r.form_id();
            if is_own(id, n) && merged.map_local(m, id.0) != id.0 {
                watch.insert(id.0);
            }
        });
        let src = prep.and_then(|p| p.plugins.get(&m)).unwrap_or(&l.plugin);
        let remapped = crate::esl::remap(src, |id| merged.map_local(m, id), &watch)?;
        match &mut out {
            None => out = Some(remapped),
            Some(dst) => absorb(dst, &remapped, &mut merged.warnings)?,
        }
    }
    let mut plugin = out.unwrap();
    merged.conflicts = conflicts(set, &members);

    // TES4: masters, flags, HEDR, description.
    let names: Vec<String> = members
        .iter()
        .map(|&m| set.plugins[m].entry.name.clone())
        .collect();
    let first = &set.plugins[members[0]].plugin;
    let version = members
        .iter()
        .filter_map(|&m| set.plugins[m].plugin.hedr())
        .map(|h| h.version_bits)
        .max_by(|a, b| f32::from_bits(*a).total_cmp(&f32::from_bits(*b)))
        .unwrap_or(openck_esp::Hedr::VERSION_170);
    let old = first.header.fields()?;
    let mut fields = Vec::new();
    let mut hedr = Vec::with_capacity(12);
    hedr.extend_from_slice(&version.to_le_bytes());
    hedr.extend_from_slice(&0u32.to_le_bytes());
    hedr.extend_from_slice(&next.to_le_bytes());
    fields.push(Field::new(Sig(*b"HEDR"), hedr));
    if let Some(c) = old.iter().find(|f| f.sig == Sig(*b"CNAM")) {
        fields.push(c.clone());
    }
    let mut desc = opts
        .description
        .clone()
        .unwrap_or_else(|| tr!("Merge: {}", "Слияние: {}", names.join(", ")))
        .into_bytes();
    desc.push(0);
    fields.push(Field::new(Sig(*b"SNAM"), desc));
    for &p in &masters {
        let mut name = set.plugins[p].entry.name.clone().into_bytes();
        name.push(0);
        fields.push(Field::new(Sig(*b"MAST"), name));
        fields.push(Field::new(Sig(*b"DATA"), vec![0u8; 8]));
    }
    for sig in [b"INTV", b"INCC"] {
        if let Some(f) = old.iter().find(|f| f.sig == Sig(*sig)) {
            fields.push(f.clone());
        }
    }
    plugin.header.set_fields(fields);
    let flags = &mut plugin.header.header.flags;
    flags.set(RecordFlags::ESM, opts.esm);
    flags.set(RecordFlags::ESL, false);
    flags.set(RecordFlags::LOCALIZED, prep.is_some_and(|p| p.localized));
    // ONAM: by the forms of masters (not members) that are in the set.
    let mpos = masters.clone();
    plugin.refresh_header(|id| {
        let mi = id.master_index() as usize;
        let Some(&p) = mpos.get(mi) else { return false };
        let g = GlobalId(set.plugins[p].entry.slot.global(id.object_id()));
        set.chain(g).iter().any(|&q| !in_merge(q))
    });
    merged.plugin = plugin;
    Ok(merged)
}

/// Records of all versions of a form in the members: the latest stays, the others go to conflicts.
fn conflicts(set: &PluginSet, members: &[usize]) -> Vec<Conflict> {
    let mut by_form: HashMap<GlobalId, Vec<usize>> = HashMap::new();
    for &m in members {
        let l = &set.plugins[m];
        for id in l.index.by_id.keys() {
            by_form.entry(set.to_global(m, *id)).or_default().push(m);
        }
    }
    let mut out: Vec<Conflict> = by_form
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|(g, mut v)| {
            v.sort_unstable();
            let winner = *v.last().unwrap();
            let rec = |p: usize| set.record(p, g);
            let sig = rec(winner).map_or(Sig(*b"????"), |r| r.sig());
            // The owner of a form is the first one that defines it in the set.
            let owner = set.chain(g).first().copied();
            let master_form = owner.is_none_or(|o| !members.contains(&o));
            let body = |p: usize| rec(p).and_then(|r| r.decompressed().ok());
            let first = body(v[0]);
            let identical = v.iter().all(|&p| body(p) == first);
            Conflict {
                form: g,
                sig,
                winner,
                losers: v[..v.len() - 1].to_vec(),
                master_form,
                identical,
                combined: sig == NAVI,
            }
        })
        .collect();
    out.sort_by_key(|c| c.form);
    out
}

/// Where to insert record `src` if the result does not have it.
enum Place {
    Top,
    Cell(CellPlace),
    Ref(FormId, RefGroup),
    Info(FormId),
}

/// Merge the translated member `src` into the result `dst`: records with the same FormIDs are replaced
/// (the later one wins), new ones go to their places per the CK layout.
fn absorb(dst: &mut Plugin, src: &Plugin, warnings: &mut Vec<String>) -> Result<()> {
    let idx = dst.index();
    let mut have: HashSet<FormId> = idx.by_id.keys().copied().collect();
    let mut add: Vec<(Place, Record)> = Vec::new();
    let mut replace: Vec<(openck_esp::RecordPath, Record)> = Vec::new();
    let mut err = None;
    src.visit(|groups, r| {
        let id = r.form_id();
        if let Some(path) = idx.by_id.get(&id) {
            replace.push((*path, r.clone()));
            return;
        }
        if !have.insert(id) {
            return; // a FormID repeated within the member itself
        }
        let label = |t: GroupType| {
            groups
                .iter()
                .rev()
                .find(|g| g.group_type == t)
                .map(|g| g.label_form_id())
        };
        let sig = r.sig();
        let place = if sig == CELL {
            let top_cell = groups
                .first()
                .is_some_and(|g| g.group_type == GroupType::Top && g.label == *b"CELL");
            if top_cell {
                Place::Cell(CellPlace::Interior)
            } else {
                let Some(world) = label(GroupType::WorldChildren) else {
                    return;
                };
                match cell_grid(r) {
                    Ok(Some((x, y))) => Place::Cell(CellPlace::Exterior { world, x, y }),
                    Ok(None) => Place::Cell(CellPlace::WorldPersistent { world }),
                    Err(e) => {
                        err.get_or_insert(e);
                        return;
                    }
                }
            }
        } else if sig == INFO {
            match label(GroupType::TopicChildren) {
                Some(d) => Place::Info(d),
                None => return,
            }
        } else if openck_esp::REF_TYPES.contains(&sig) || sig == LAND || sig == NAVM {
            let last = groups.last();
            match last.map(|g| g.group_type) {
                Some(GroupType::CellPersistent) => {
                    Place::Ref(last.unwrap().label_form_id(), RefGroup::Persistent)
                }
                Some(GroupType::CellTemporary) => {
                    Place::Ref(last.unwrap().label_form_id(), RefGroup::Temporary)
                }
                _ => return,
            }
        } else {
            Place::Top
        };
        add.push((place, r.clone()));
    });
    if let Some(e) = err {
        return Err(e.into());
    }
    for (path, r) in replace {
        if let Some(slot) = dst.record_at_mut(&path) {
            *slot = if r.sig() == NAVI {
                navi_union(slot, &r, warnings)?
            } else {
                r
            };
        }
    }
    for (place, r) in add {
        match place {
            Place::Top => dst.insert_record(r)?,
            Place::Cell(p) => dst.insert_cell(r, None, p)?,
            Place::Ref(cell, kind) => dst.insert_ref(cell, kind, r)?,
            Place::Info(dial) => dst.insert_info(dial, r, None)?,
        }
    }
    Ok(())
}

/// Each plugin's NAVI (navmesh info map) stores only its own navmeshes: 15,462 NVMI in Skyrim.esm,
/// 138 in Dwarfsphere. The game apparently merges the NVMI of all versions ⚠; otherwise, without the Skyrim.esm
/// version,
/// vanilla navmeshes would vanish already with the DLC. So the members' NAVI is not replaced but merged:
/// NVMI by navmesh FormID (the first 4 bytes), the later one wins for the same navmesh; NVSI is a list of
/// FormIDs without repeats; NVER and NVPP come from the later one, with a warning if the NVPP differ.
pub(crate) fn navi_union(old: &Record, new: &Record, warnings: &mut Vec<String>) -> Result<Record> {
    let of = old.fields()?;
    let nf = new.fields()?;
    let key = |f: &Field| {
        f.data
            .get(..4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let mut nvmi: Vec<Field> = of.iter().filter(|f| f.sig == NVMI).cloned().collect();
    let mut at: std::collections::HashMap<u32, usize> = nvmi
        .iter()
        .enumerate()
        .filter_map(|(i, f)| Some((key(f)?, i)))
        .collect();
    for f in nf.iter().filter(|f| f.sig == NVMI) {
        match key(f).and_then(|k| at.get(&k).copied()) {
            Some(i) => nvmi[i] = f.clone(),
            None => {
                if let Some(k) = key(f) {
                    at.insert(k, nvmi.len());
                }
                nvmi.push(f.clone());
            }
        }
    }
    let ids = |fs: &[Field]| -> Vec<u32> {
        fs.iter()
            .filter(|f| f.sig == NVSI)
            .flat_map(|f| {
                f.data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| u32::from_le_bytes(*c))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let mut nvsi = ids(&of);
    for id in ids(&nf) {
        if !nvsi.contains(&id) {
            nvsi.push(id);
        }
    }
    let nvpp = |fs: &[Field]| fs.iter().find(|f| f.sig == Sig(*b"NVPP")).cloned();
    if let (Some(a), Some(b)) = (nvpp(&of), nvpp(&nf))
        && a.data != b.data
    {
        warnings.push(tr!(
            "NAVI {}: the NVPP (precomputed paths) of the source plugins differ, the later one is kept ⚠",
                "NAVI {}: NVPP (предрасчитанные пути) у участников разные — оставлен поздний ⚠",
            new.form_id()
        ));
    }
    // Order as in the CK: NVER, NVMI…, NVPP, NVSI; anything else as in the later one, at the end.
    let mut out = Vec::new();
    out.extend(nf.iter().filter(|f| f.sig == Sig(*b"NVER")).cloned());
    out.extend(nvmi);
    out.extend(nvpp(&nf).or_else(|| nvpp(&of)));
    if !nvsi.is_empty() {
        out.push(Field::new(
            NVSI,
            nvsi.iter()
                .flat_map(|x| x.to_le_bytes())
                .collect::<Vec<u8>>(),
        ));
    }
    out.extend(
        nf.iter()
            .filter(|f| ![Sig(*b"NVER"), NVMI, Sig(*b"NVPP"), NVSI].contains(&f.sig))
            .cloned(),
    );
    let mut r = new.clone();
    r.set_fields(out);
    Ok(r)
}
