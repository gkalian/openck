//! Deleting a form.

use openck_esp::{Field, FormId, Plugin, RecordFlags, Sig};
use openck_history::History;
use openck_lang::pick;
use openck_model::Item;
use openck_plugins::PluginSet;

use crate::forms::{Error, Result, step};

/// What was done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deleted {
    /// Plugin forms that reference the deleted one (and its children).
    pub users: Vec<FormId>,
    /// Of those, the reference was removed: the list element deleted or the field zeroed.
    pub cleared: Vec<FormId>,
    /// Override: only the plugin's edit was removed, the master form stays.
    pub reverted: bool,
    /// Files in Data removed together with the form (path from Data): for a dialogue view, its
    /// `DialogueViews\<FormID>.xml`, as in the CK. Deleting them is the caller's job: the plugin does not own files.
    pub data_files: Vec<String>,
}

/// List element subrecords: signature, FormID offset, companion subrecords, counter.
type List = (&'static [u8; 4], usize, &'static [&'static [u8; 4]], Option<&'static [u8; 4]>);

const LISTS: &[List] = &[
    (b"CNTO", 0, &[b"COED"], Some(b"COCT")),
    (b"LVLO", 4, &[b"COED"], Some(b"LLCT")),
    (b"SPLO", 0, &[], Some(b"SPCT")),
    (b"LNAM", 0, &[], None),
    (b"PNAM", 0, &[], None),
    (b"TCLT", 0, &[], None),
    (b"SNAM", 0, &[], None),
];

/// Record types where `LNAM`, `PNAM`, `SNAM` are list elements, not a single field.
fn is_list(rec: Sig, sub: &[u8; 4]) -> bool {
    match sub {
        b"LNAM" => rec.0 == *b"FLST",
        b"PNAM" => matches!(&rec.0, b"NPC_" | b"RACE"),
        b"SNAM" => rec.0 == *b"NPC_",
        _ => true,
    }
}

/// FormID arrays inside one subrecord and their counter.
const ARRAYS: &[(&[u8; 4], Option<&[u8; 4]>)] = &[(b"KWDA", Some(b"KSIZ"))];

fn id_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// Remove references to `dead` from subrecords. `false` means there were none.
fn strip(rec: Sig, f: &mut Vec<Field>, dead: &[u32]) -> bool {
    let before = f.clone();
    for (sig, at, with, count) in LISTS {
        if !is_list(rec, sig) {
            continue;
        }
        let mut i = 0;
        let mut removed = 0;
        while i < f.len() {
            if f[i].sig.0 == **sig && id_at(&f[i].data, *at).is_some_and(|x| dead.contains(&x)) {
                f.remove(i);
                removed += 1;
                while i < f.len() && with.contains(&&f[i].sig.0) {
                    f.remove(i);
                }
            } else {
                i += 1;
            }
        }
        if removed > 0
            && let Some(c) = count
        {
            let n = f.iter().filter(|x| x.sig.0 == **sig).count() as u32;
            set_count(f, c, n);
        }
    }
    for (sig, count) in ARRAYS {
        for i in 0..f.len() {
            if f[i].sig.0 != **sig || !f[i].data.len().is_multiple_of(4) {
                continue;
            }
            let keep: Vec<u8> = f[i]
                .data
                .chunks(4)
                .filter(|c| !dead.contains(&u32::from_le_bytes((*c).try_into().unwrap())))
                .flatten()
                .copied()
                .collect();
            if keep.len() != f[i].data.len() {
                let n = (keep.len() / 4) as u32;
                f[i].data = keep.into();
                if let Some(c) = count {
                    set_count(f, c, n);
                }
            }
        }
        // The CK does not write an empty list at all.
        f.retain(|x| !(x.sig.0 == **sig && x.data.is_empty()));
    }
    *f != before
}

fn set_count(f: &mut Vec<Field>, sig: &[u8; 4], n: u32) {
    if n == 0 {
        f.retain(|x| x.sig.0 != *sig);
        return;
    }
    for x in f.iter_mut().filter(|x| x.sig.0 == *sig) {
        // The counter can be u8 (LLCT) or u32.
        x.data = n.to_le_bytes()[..x.data.len().min(4)].to_vec().into();
    }
}

/// Delete a form from the plugin together with its children (cell references, topic responses…). `clear` removes
/// references
/// to the deleted form from the plugin's other forms: list elements are deleted, single fields are zeroed. An override
/// is
/// just removed: references to the master form stay valid.
pub fn delete(
    set: &PluginSet,
    p: usize,
    plugin: &mut Plugin,
    h: &mut History,
    id: FormId,
    clear: bool,
) -> Result<Deleted> {
    let Some(sig) = plugin.find_record(id).map(|r| r.sig()) else {
        return Err(Error::NotFound(id));
    };
    let own_index = set.plugins[p].masters.len() as u8;
    let mut out = Deleted {
        reverted: id.master_index() < own_index,
        ..Deleted::default()
    };
    // The CK deletes the view file even when deleting an override, i.e. the master's file; we do not repeat that.
    if sig == Sig(*b"DLVW") && !out.reverted {
        out.data_files.push(format!("DialogueViews\\{:08X}.xml", id.0));
    }
    // The form and its children.
    let mut dead = vec![id.0];
    plugin.visit(|groups, r| {
        if groups.iter().any(|g| {
            !matches!(
                g.group_type,
                openck_esp::GroupType::Top
                    | openck_esp::GroupType::InteriorBlock
                    | openck_esp::GroupType::InteriorSubBlock
                    | openck_esp::GroupType::ExteriorBlock
                    | openck_esp::GroupType::ExteriorSubBlock
            ) && g.label_form_id() == id
        }) {
            dead.push(r.form_id().0);
        }
    });
    let gone = dead.clone();
    // Only references to own forms break: master forms have not gone anywhere.
    dead.retain(|x| (x >> 24) as u8 >= own_index);
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let mut edits = Vec::new();
    let mut err = None;
    plugin.visit(|_, r| {
        if err.is_some() || gone.contains(&r.form_id().0) || dead.is_empty() {
            return;
        }
        // A quick filter: the number is not in the body at all.
        let Ok(body) = r.decompressed() else { return };
        if !body.windows(4).any(|w| dead.contains(&u32::from_le_bytes(w.try_into().unwrap()))) {
            return;
        }
        match user(r, localized, &dead) {
            Ok(None) => {}
            Ok(Some(f)) => edits.push((r.form_id(), f)),
            Err(e) => err = Some(e),
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    out.users = edits.iter().map(|e| e.0).collect();
    step(plugin, h, pick("Delete Form", "Удаление формы"), |plugin, h| {
        if clear {
            for (user, fields) in edits {
                h.modify(plugin, user, |r| {
                    r.set_fields(fields);
                    Ok::<_, Error>(())
                })??;
                out.cleared.push(user);
            }
        }
        h.remove(plugin, id)?;
        Ok(())
    })?;
    Ok(out)
}

/// The record's subrecords without references to `dead`; `None` means it does not reference them.
fn user(r: &openck_esp::Record, localized: bool, dead: &[u32]) -> Result<Option<Vec<Field>>> {
    let Some(v) = openck_model::decode(r, localized)? else {
        return Ok(None);
    };
    if !v.form_refs().iter().any(|x| dead.contains(&x.id)) {
        return Ok(None);
    }
    let mut f = r.fields()?;
    strip(r.sig(), &mut f, dead);
    let mut t = r.clone();
    t.set_fields(f);
    if let Some(mut v) = openck_model::decode(&t, localized)? {
        for i in &v.items {
            if let Item::Raw { field, .. } = i
                && field.data.windows(4).any(|w| dead.contains(&u32::from_le_bytes(w.try_into().unwrap())))
            {
                return Err(Error::Raw {
                    sig: r.sig(),
                    id: r.form_id(),
                    sub: field.sig,
                });
            }
        }
        v.map_form_ids(|x| if dead.contains(&x) { 0 } else { x });
        v.write_to(&mut t)?;
    }
    Ok(Some(t.fields()?))
}
