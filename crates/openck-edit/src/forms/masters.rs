//! Masters and form numbers: operations that change FormIDs across the whole plugin.

use std::collections::{BTreeSet, HashMap, HashSet};

use openck_esp::{Field, FormId, Plugin, RecordFlags, Sig};
use openck_history::History;
use openck_lang::pick;
use openck_plugins::PluginSet;

use crate::forms::{Error, Result};

const MAST: Sig = Sig(*b"MAST");
const DATA: Sig = Sig(*b"DATA");
const ONAM: Sig = Sig(*b"ONAM");

/// Replace the whole plugin in one history step.
fn replace_all(plugin: &mut Plugin, h: &mut History, new: Plugin, label: &str) {
    let nested = h.is_open();
    h.begin(label);
    h.set_header(plugin, new.header);
    h.replace_entries(plugin, new.entries);
    if !nested {
        h.commit();
    }
}

/// FormIDs in the header's ONAM.
fn map_onam(fields: &mut [Field], f: impl Fn(u32) -> u32) {
    for x in fields.iter_mut().filter(|x| x.sig == ONAM) {
        let d: Vec<u8> = x
            .data
            .chunks(4)
            .flat_map(|c| match <[u8; 4]>::try_from(c) {
                Ok(b) => f(u32::from_le_bytes(b)).to_le_bytes().to_vec(),
                Err(_) => c.to_vec(),
            })
            .collect();
        x.data = d.into();
    }
}

/// Append a master to the end of the list. Own forms shift by one file index (01xxxxxx → 02xxxxxx), and so do
/// references
/// to them. The masters of the added file itself are not added: the plugin does not reference them.
pub fn add_master(set: &PluginSet, p: usize, plugin: &mut Plugin, h: &mut History, name: &str) -> Result<()> {
    let masters = plugin.masters();
    let bad = |why| Err(Error::Master(name.into(), why));
    if masters.iter().any(|m| m.eq_ignore_ascii_case(name)) {
        return Ok(());
    }
    if set.plugins[p].entry.name.eq_ignore_ascii_case(name) {
        return bad(pick("it is the plugin itself", "это сам плагин"));
    }
    match set.position(name) {
        None => return bad(pick("it is not loaded", "его нет в наборе")),
        Some(q) if q > p => return bad(pick("it loads after the plugin", "он грузится после плагина")),
        Some(q) if set.plugins[p].entry.master && !set.plugins[q].entry.master => {
            return bad(pick("a master cannot depend on an ordinary plugin", "мастер не может зависеть от обычного плагина"));
        }
        _ => {}
    }
    if masters.len() >= 253 {
        return bad(pick("there are 253 masters already", "мастеров уже 253"));
    }
    let own = masters.len() as u32;
    // An index larger than the number of masters occurs in old Bethesda files and means "this file".
    let f = |x: u32| if x >> 24 >= own { (own + 1) << 24 | x & 0xFF_FFFF } else { x };
    let mut watch = HashSet::new();
    plugin.visit(|_, r| {
        if u32::from(r.form_id().master_index()) >= own {
            watch.insert(r.form_id().0);
        }
    });
    let mut new = openck_ops::esl::remap(plugin, f, &watch)?;
    let mut hdr = new.header.fields()?;
    map_onam(&mut hdr, f);
    let at = hdr
        .iter()
        .rposition(|x| x.sig == MAST)
        .map(|i| i + 1 + usize::from(hdr.get(i + 1).is_some_and(|x| x.sig == DATA)))
        .or_else(|| {
            let last = |s: &[u8; 4]| hdr.iter().rposition(|x| x.sig.0 == *s).map(|i| i + 1);
            last(b"SNAM").or_else(|| last(b"CNAM")).or_else(|| last(b"HEDR"))
        })
        .unwrap_or(hdr.len());
    hdr.insert(at, Field::new(MAST, [name.as_bytes(), &[0]].concat()));
    hdr.insert(at + 1, Field::new(DATA, vec![0; 8]));
    new.header.set_fields(hdr);
    replace_all(plugin, h, new, pick("New Master", "Новый мастер"));
    Ok(())
}

/// Indices of masters the plugin references: by records and fields.
fn used_masters(plugin: &Plugin) -> Result<BTreeSet<u32>> {
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let own = plugin.masters().len() as u32;
    let mut used = BTreeSet::new();
    let mut err = None;
    plugin.visit(|_, r| {
        if err.is_some() {
            return;
        }
        used.insert(u32::from(r.form_id().master_index()));
        match openck_model::decode(r, localized) {
            Ok(Some(v)) => {
                used.extend(v.form_refs().iter().map(|x| x.id >> 24));
                // Raw bytes can hold anything: all masters are considered needed.
                if v.raw_count() > 0 {
                    used.extend(0..own);
                }
            }
            Ok(None) => used.extend(0..own),
            Err(e) => err = Some(e),
        }
    });
    err.map_or(Ok(used), |e| Err(e.into()))
}

/// Remove masters nothing references (xEdit's "Clean Masters"). Returns the names of the removed ones.
pub fn remove_unused_masters(plugin: &mut Plugin, h: &mut History) -> Result<Vec<String>> {
    let masters = plugin.masters();
    let used = used_masters(plugin)?;
    let own = masters.len() as u32;
    let dead: Vec<u32> = (0..own).filter(|i| !used.contains(i)).collect();
    if dead.is_empty() {
        return Ok(Vec::new());
    }
    let f = |x: u32| {
        let i = (x >> 24).min(own);
        let shift = dead.iter().filter(|d| **d < i).count() as u32;
        (i - shift) << 24 | x & 0xFF_FFFF
    };
    let mut new = openck_ops::esl::remap(plugin, f, &HashSet::new())?;
    let mut hdr = new.header.fields()?;
    map_onam(&mut hdr, f);
    let mut i = 0;
    let mut k = 0;
    while i < hdr.len() {
        if hdr[i].sig == MAST {
            let drop = dead.contains(&k);
            k += 1;
            if drop {
                hdr.remove(i);
                if hdr.get(i).is_some_and(|x| x.sig == DATA) {
                    hdr.remove(i);
                }
                continue;
            }
        }
        i += 1;
    }
    new.header.set_fields(hdr);
    replace_all(plugin, h, new, pick("Unused Masters", "Лишние мастера"));
    Ok(dead.iter().map(|d| masters[*d as usize].clone()).collect())
}

/// Change the number of an own form; references inside the plugin are rewritten. Other plugins of the set that
/// reference it are returned: their references will break.
pub fn set_form_id(
    set: &PluginSet,
    p: usize,
    plugin: &mut Plugin,
    h: &mut History,
    old: FormId,
    new: FormId,
) -> Result<Vec<String>> {
    let own = set.plugins[p].masters.len() as u8;
    if plugin.find_record(old).is_none() {
        return Err(Error::NotFound(old));
    }
    if old.master_index() < own {
        return Err(Error::NotOwn(old));
    }
    let max = if plugin.is_light() { 0xFFF } else { 0xFF_FFFF };
    let low = plugin.hedr().is_some_and(|h| h.version() >= 1.705);
    let min = if low { 1 } else { 0x800 };
    if new.master_index() != own || !(min..=max).contains(&new.object_id()) || plugin.find_record(new).is_some() {
        return Err(Error::BadFormId(new));
    }
    let n = openck_ops::esl::renumber(plugin, &HashMap::from([(old.0, new.0)]))?;
    replace_all(plugin, h, n, pick("Form ID", "Номер формы"));
    h.reserve_id(plugin, new);
    let g = set.to_global(p, old);
    let mut out = Vec::new();
    for (q, l) in set.plugins.iter().enumerate() {
        if q == p || !l.masters.contains(&p) {
            continue;
        }
        let localized = l.plugin.flags().has(RecordFlags::LOCALIZED);
        let local = set.to_local(q, g);
        let hit = l.plugin.records().iter().any(|r| {
            Some(r.form_id()) == local
                || openck_model::decode(r, localized)
                    .ok()
                    .flatten()
                    .is_some_and(|v| v.form_refs().iter().any(|x| Some(FormId(x.id)) == local))
        });
        if hit {
            out.push(l.entry.name.clone());
        }
    }
    Ok(out)
}
