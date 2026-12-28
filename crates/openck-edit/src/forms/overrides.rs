//! Override: a copy of a master form into the plugin together with whatever it needs a place to live in.

use openck_data::{PluginStrings, StringsKind, table_for};
use openck_esp::{FormId, GroupType, Plugin, RecordFlags, RefGroup, Sig};
use openck_history::History;
use openck_plugins::{GlobalId, PluginSet};
use openck_world::World;
use openck_world::edit::{CellCopies, StringAlloc, StringLookup, apply_cell, copy_with_strings, plan_cell_with_strings, visible_version};

use crate::forms::{Error, Result, step};

/// A string to add to the tables of a localized plugin (in the language the text was taken from).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewString {
    pub kind: StringsKind,
    pub id: u32,
    pub text: Vec<u8>,
    /// The plugin and string ID the text was taken from (`None` if that plugin is not localized): the same string in
    /// other languages.
    pub from: Option<(usize, u32)>,
}

/// The group where the form lies in plugin `q`: the topic of a response or the cell of a reference.
pub fn parent(set: &PluginSet, q: usize, g: GlobalId) -> Option<(GroupType, GlobalId)> {
    let mut out = None;
    set.plugins[q].plugin.visit(|groups, r| {
        if set.to_global(q, r.form_id()) == g
            && let Some(x) = groups.last()
        {
            out = match x.group_type {
                GroupType::TopicChildren | GroupType::CellPersistent | GroupType::CellTemporary => {
                    Some((x.group_type, set.to_global(q, x.label_form_id())))
                }
                _ => None,
            };
        }
    });
    out
}

/// Make an override of a form: a copy of the version the plugin sees. A response gets its topic added, a reference its
/// cell
/// and world. If the plugin is localized, the texts get new string numbers and are returned: they must be written to
/// the
/// tables. `tables` are its tables (to pick free numbers), `used` are numbers already handed out in this session.
#[allow(clippy::too_many_arguments)]
pub fn override_form(
    set: &PluginSet,
    world: &World,
    p: usize,
    plugin: &mut Plugin,
    h: &mut History,
    form: GlobalId,
    strings: Option<StringLookup>,
    tables: Option<&PluginStrings>,
) -> Result<Vec<NewString>> {
    let local = set.to_local(p, form).ok_or(Error::NotFound(FormId(form.0)))?;
    if plugin.find_record(local).is_some() {
        return Ok(Vec::new());
    }
    let q = visible_version(set, p, form).ok_or(Error::NotFound(local))?;
    let rec = set.record(q, form).ok_or(Error::NotFound(local))?;
    let mut new: Vec<NewString> = Vec::new();
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let mut next = if localized { next_ids(plugin, tables) } else { [1; 3] };
    let mut give = |rec: Sig, sub: Sig, text: &[u8], from: Option<(usize, u32)>| {
        let kind = table_for(rec.0, sub.0);
        let slot = &mut next[kind as usize];
        let id = *slot;
        *slot += 1;
        new.push(NewString {
            kind,
            id,
            text: text.to_vec(),
            from,
        });
        id
    };
    let cell = |c: GlobalId, give: StringAlloc| -> Result<CellCopies> {
        Ok(plan_cell_with_strings(world, set, p, c, strings, localized.then_some(give))?)
    };
    if rec.sig().0 == *b"CELL" {
        let copies = cell(form, &mut give)?;
        step(plugin, h, "Override", |plugin, h| Ok(apply_cell(h, plugin, copies)?))?;
        return Ok(new);
    }
    let at = parent(set, q, form);
    let copies = match at {
        Some((GroupType::CellPersistent | GroupType::CellTemporary, c)) => cell(c, &mut give)?,
        _ => CellCopies::default(),
    };
    let mut copy = |q: usize, r: &openck_esp::Record| -> Result<openck_esp::Record> {
        Ok(copy_with_strings(set, q, p, r, strings, localized.then_some(&mut give as _))?)
    };
    let out = copy(q, rec)?;
    let topic = match at {
        Some((GroupType::TopicChildren, t)) => {
            let tl = set.to_local(p, t).ok_or(Error::NotFound(FormId(t.0)))?;
            let rec = match plugin.find_record(tl) {
                Some(_) => None,
                None => {
                    let q = visible_version(set, p, t).ok_or(Error::NotFound(tl))?;
                    Some(copy(q, set.record(q, t).ok_or(Error::NotFound(tl))?)?)
                }
            };
            Some((tl, rec))
        }
        _ => None,
    };
    step(plugin, h, "Override", |plugin, h| {
        match at {
            Some((GroupType::TopicChildren, _)) => {
                let (t, rec) = topic.unwrap();
                if let Some(r) = rec {
                    h.insert_record(plugin, r)?;
                }
                h.insert_info(plugin, t, out, None)?;
            }
            Some((kind, cell)) => {
                let cl = set.to_local(p, cell).ok_or(Error::NotFound(FormId(cell.0)))?;
                if plugin.find_record(cl).is_none() {
                    apply_cell(h, plugin, copies)?;
                }
                let kind = match kind {
                    GroupType::CellPersistent => RefGroup::Persistent,
                    _ => RefGroup::Temporary,
                };
                h.insert_ref(plugin, cl, kind, out)?;
            }
            None => h.insert_record(plugin, out)?,
        }
        Ok(())
    })?;
    Ok(new)
}

/// The next free string numbers of the three tables: greater than all used in the tables and in the plugin itself.
fn next_ids(plugin: &Plugin, tables: Option<&PluginStrings>) -> [u32; 3] {
    let mut out = [1u32; 3];
    for k in [StringsKind::Strings, StringsKind::DlStrings, StringsKind::IlStrings] {
        if let Some(t) = tables.and_then(|t| t.table(k)) {
            out[k as usize] = t.max_id() + 1;
        }
    }
    plugin.visit(|_, r| {
        if !openck_defs::has_lstrings(r.sig().0) {
            return;
        }
        let Ok(f) = r.fields() else { return };
        for i in openck_defs::lstring_positions(r.sig().0, f.iter().map(|f| (f.sig.0, &f.data[..]))) {
            if let Ok(id) = <[u8; 4]>::try_from(&f[i].data[..]) {
                let k = table_for(r.sig().0, f[i].sig.0) as usize;
                out[k] = out[k].max(u32::from_le_bytes(id).saturating_add(1));
            }
        }
    });
    out
}
