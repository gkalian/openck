//! Editor ID: validity, uniqueness, renaming.

use std::collections::HashSet;

use openck_esp::{Field, FormId, Plugin, Record, Sig};
use openck_history::History;
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};

use crate::forms::{EDID, Error, Result, edid_of, step};

/// Whether an editor ID is valid: ASCII letters, digits, `_`; does not start with a digit. The CK rejects or mangles
/// anything else.
pub fn check_edid(name: &str) -> Result<()> {
    let bad = |why| Err(Error::Edid(name.into(), why));
    match name.bytes().next() {
        None => return bad(pick("empty", "пустой")),
        Some(c) if c.is_ascii_digit() => return bad(pick("starts with a digit", "начинается с цифры")),
        _ => {}
    }
    if !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return bad(pick("only Latin letters, digits and '_' are allowed", "можно только латинские буквы, цифры и «_»"));
    }
    if name.len() > 255 {
        return bad(pick("longer than 255 characters", "длиннее 255 символов"));
    }
    Ok(())
}

/// Editor IDs of a set without the working plugin. Built once (≈0.3 s for the whole set) and valid until the set
/// changes.
#[derive(Clone, Debug, Default)]
pub struct Names {
    names: HashSet<String>,
    /// The first race of the set by editor ID (case-insensitive), in the working plugin's numbering.
    race: Option<(String, FormId)>,
    /// The first RACE and CLAS of the masters in load order (files in order, records in file order).
    loaded_first: [Option<FormId>; 2],
    /// Subrecords of the default combat style (DOBJ key `CSTY`), the winning version from the masters: a new CSTY
    /// copies its data (from the CK code, 2026-12-08).
    csty: Option<Vec<Field>>,
    /// The largest numbers of `NUMBERED` in the set.
    numbers: [Option<u32>; 2],
}

/// Types for which the first form in load order is needed.
const LOADED_FIRST: [[u8; 4]; 2] = [*b"RACE", *b"CLAS"];
/// Types that have numbers of their own, and where: the CK gives a new one the next (CK sample, 2026-12-31).
const NUMBERED: [([u8; 4], [u8; 4]); 2] = [(*b"ADDN", *b"DATA"), (*b"COLL", *b"BNAM")];

/// The place of the type in `NUMBERED` and the number of the record.
fn number_of(r: &Record) -> Option<(usize, u32)> {
    let i = NUMBERED.iter().position(|(s, _)| *s == r.sig().0)?;
    let f = r.fields().ok()?;
    let d = &f.iter().find(|f| f.sig.0 == NUMBERED[i].1)?.data;
    Some((i, u32::from_le_bytes(d.get(..4)?.try_into().ok()?))).filter(|(_, n)| *n != u32::MAX)
}

impl Names {
    /// Every editor ID of the set and of the working copy `plugin`, in lower case.
    pub fn all(&self, plugin: &Plugin) -> HashSet<String> {
        let mut v = own(plugin);
        v.extend(self.names.iter().cloned());
        v
    }

    pub fn build(set: &PluginSet, p: usize) -> Names {
        let mut out = HashSet::new();
        let mut race: Option<(String, FormId)> = None;
        let mut dobj = None;
        for g in set.forms() {
            match set.winner(g) {
                // The working plugin's version is taken from the working copy.
                Some((q, r)) if q != p => {
                    let e = edid_of(r).to_ascii_lowercase();
                    if r.sig().0 == *b"RACE"
                        && !e.is_empty()
                        && race.as_ref().is_none_or(|(x, _)| e < *x)
                        && let Some(id) = set.to_local(p, g)
                    {
                        race = Some((e.clone(), id));
                    }
                    if r.sig().0 == *b"DOBJ" && dobj.is_none() {
                        dobj = Some(g);
                    }
                    out.insert(e);
                }
                // A plugin override: the master's name under it is still its own.
                _ => {}
            }
        }
        out.remove("");
        let (mut loaded_first, mut numbers) = ([None; 2], [None; 2]);
        for (q, l) in set.plugins.iter().enumerate() {
            if q == p {
                continue;
            }
            l.plugin.visit(|_, r| {
                if let Some(i) = LOADED_FIRST.iter().position(|s| *s == r.sig().0)
                    && loaded_first[i].is_none()
                {
                    loaded_first[i] = set.to_local(p, set.to_global(q, r.form_id()));
                }
                if let Some((i, n)) = number_of(r) {
                    numbers[i] = numbers[i].max(Some(n));
                }
            });
        }
        let csty = dobj.and_then(|g| default_csty(set, p, g));
        Names { names: out, race, loaded_first, csty, numbers }
    }

    /// The number for a new form of a type that has them; 0 for the others.
    pub(crate) fn next_number(&self, plugin: &Plugin, sig: Sig) -> u32 {
        let Some(at) = NUMBERED.iter().position(|(s, _)| *s == sig.0) else { return 0 };
        let mut last = self.numbers[at];
        plugin.visit(|_, r| {
            if let Some((i, n)) = number_of(r)
                && i == at
            {
                last = last.max(Some(n));
            }
        });
        last.map_or(0, |n| n + 1)
    }

    /// The default combat style's subrecords, if a master has one.
    pub(crate) fn default_csty(&self) -> Option<&[Field]> {
        self.csty.as_deref()
    }

    /// The first form of type `sig` (RACE, CLAS) in load order: the CK sets it on a new NPC_ (CK sample, 2026-12-04:
    /// FoxRace and EncClassDremoraMelee are the first in Skyrim.esm). If the masters have none, the first in the
    /// plugin.
    pub(crate) fn loaded_first(&self, plugin: &Plugin, sig: &[u8; 4]) -> Option<FormId> {
        let i = LOADED_FIRST.iter().position(|s| s == sig)?;
        self.loaded_first[i].or_else(|| {
            let mut out = None;
            plugin.visit(|_, r| {
                if out.is_none() && r.sig().0 == *sig {
                    out = Some(r.form_id());
                }
            });
            out
        })
    }

    /// The race the CK sets on a new ARMO: the first by editor ID from the set and the working plugin. ⚠ The comparison
    /// order
    /// (case-insensitive) is an assumption.
    pub(crate) fn first_race(&self, plugin: &Plugin) -> Option<FormId> {
        let mut best = self.race.clone();
        plugin.visit(|_, r| {
            let e = edid_of(r).to_ascii_lowercase();
            if r.sig().0 == *b"RACE" && !e.is_empty() && best.as_ref().is_none_or(|(x, _)| e < *x) {
                best = Some((e, r.form_id()));
            }
        });
        best.map(|(_, id)| id)
    }

    /// The name is taken by a form of the set or the working copy (except `except`).
    fn taken(&self, plugin: &Plugin, name: &str, except: Option<FormId>) -> bool {
        self.names.contains(&name.to_ascii_lowercase()) || in_plugin(plugin, except, |e| e.eq_ignore_ascii_case(name))
    }
}

/// The winning master version of the form under DOBJ key `CSTY` (Skyrim.esm: 0x3D DefaultCombatstyle). The key is
/// taken from the last master whose DOBJ has it: DLC versions of the record zero out keys they do not change.
fn default_csty(set: &PluginSet, p: usize, dobj: GlobalId) -> Option<Vec<Field>> {
    let (q, id) = (0..set.plugins.len()).rev().filter(|q| *q != p).find_map(|q| {
        let fields = set.record(q, dobj)?.fields().ok()?;
        let dnam = fields.into_iter().find(|f| f.sig.0 == *b"DNAM")?;
        let (pairs, _) = dnam.data.as_chunks::<8>();
        let id = pairs.iter().find(|c| c[..4] == *b"CSTY")?;
        Some((q, u32::from_le_bytes([id[4], id[5], id[6], id[7]])))
    })?;
    match set.winner(set.to_global(q, FormId(id)))? {
        (w, r) if w != p && r.sig().0 == *b"CSTY" => r.fields().ok(),
        _ => None,
    }
}

fn in_plugin(plugin: &Plugin, except: Option<FormId>, f: impl Fn(&str) -> bool) -> bool {
    let mut hit = false;
    plugin.visit(|_, r| hit |= Some(r.form_id()) != except && f(&edid_of(r)));
    hit
}

/// A free editor ID: `name` itself if not taken, otherwise a duplicate name by the CK rule (from the CK code,
/// 2026-12-03):
///
/// - a number at the end of the name is cut off and counting continues after it: `Sword05` → `SwordDUPLICATE006`; the
///   first
///   character of the name never counts as a number;
/// - no number means counting from 1: `Gold` → `GoldDUPLICATE001`;
/// - the word `DUPLICATE` is not added if the name already has it (case-insensitive): `GoldDUPLICATE001` →
///   `GoldDUPLICATE002`,
///   `DuplicateGold` → `DuplicateGold001`;
/// - the number has at least three digits and grows while the name is taken.
pub fn unique_edid(names: &Names, plugin: &Plugin, name: &str) -> String {
    if !names.taken(plugin, name, None) {
        return name.into();
    }
    // Plugin names are collected once: one form can have hundreds of duplicates.
    let own = own(plugin);
    next_edid(name, true, |l| own.contains(l) || names.names.contains(l))
}

/// Editor IDs of the plugin, in lower case.
fn own(plugin: &Plugin) -> HashSet<String> {
    let mut own = HashSet::new();
    plugin.visit(|_, r| {
        own.insert(edid_of(r).to_ascii_lowercase());
    });
    own
}

/// The next free name after `name` by the rule of [`unique_edid`]. Without `word` only the number is added: the CK
/// names the references of a copied cell so. `taken` gets a name in lower case.
pub fn next_edid(name: &str, word: bool, taken: impl Fn(&str) -> bool) -> String {
    let word = if !word || name.to_ascii_lowercase().contains("duplicate") { "" } else { "DUPLICATE" };
    let b = name.as_bytes();
    let mut start = b.len();
    while start > 1 && b[start - 1].is_ascii_digit() {
        start -= 1;
    }
    // atoi: on overflow, the i32 limit.
    let mut n: i32 = if start < b.len() { name[start..].parse().unwrap_or(i32::MAX) } else { 0 };
    let base = &name[..start];
    loop {
        n = n.wrapping_add(1);
        let s = format!("{base}{word}{n:03}");
        if !taken(&s.to_ascii_lowercase()) {
            return s;
        }
    }
}

pub fn require_free(names: &Names, plugin: &Plugin, name: &str, except: Option<FormId>) -> Result<()> {
    check_edid(name)?;
    if names.taken(plugin, name, except) {
        return Err(Error::Edid(name.into(), pick("already taken", "уже занят")));
    }
    Ok(())
}

/// Change the editor ID of a plugin form. The plugin has no references by name, but scripts and the console use it.
pub fn set_edid(names: &Names, plugin: &mut Plugin, h: &mut History, id: FormId, name: &str) -> Result<()> {
    if plugin.find_record(id).is_none() {
        return Err(Error::NotFound(id));
    }
    require_free(names, plugin, name, Some(id))?;
    step(plugin, h, "Editor ID", |plugin, h| {
        h.modify(plugin, id, |r| {
            let mut f = r.fields()?;
            let new = Field::new(EDID, [name.as_bytes(), &[0]].concat());
            match f.iter().position(|x| x.sig == EDID) {
                Some(i) => f[i] = new,
                None => f.insert(0, new),
            }
            r.set_fields(f);
            Ok::<_, Error>(())
        })?
    })
}
