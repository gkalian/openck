//! Text Finder: text search across the whole plugin set.
//!
//! [`TextIndex::build`] goes through all records once and collects strings:
//! - editor IDs;
//! - string subrecords per the `openck-defs` schema (names, descriptions, responses, books, quest journal…);
//!   for localized plugins the text comes from `.STRINGS` via `openck-data`;
//! - VMAD script names and their properties.
//!
//! - strings inside composite subrecords (a structure, array or union with a string field: CTDA parameters,
//!   package data, NPC face parts…) — the record is parsed by `openck-model`, the string's name is its field.
//!
//! [`TextIndex::find`] searches for a substring case-insensitively (or case-sensitively, by whole word) with
//! filters by string kind, record type and winning versions.

use std::collections::HashMap;

use openck_data::{DataFs, PluginStrings};
use openck_defs::{MemberDef, RecordDef, ValueDef};
use openck_esp::{FormId, RecordFlags, Sig};
use openck_model::{Item, Options, Value, decode_opts};
use openck_plugins::{GlobalId, PluginSet};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Data(#[from] openck_data::Error),
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// String kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Kind {
    EditorId,
    /// A string subrecord of a record.
    Text,
    /// A script name in VMAD.
    Script,
    /// A script property name in VMAD.
    Property,
}

/// One index string.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The plugin in the set.
    pub plugin: usize,
    /// FormID as in the plugin file.
    pub form: FormId,
    pub global: GlobalId,
    pub sig: Sig,
    pub kind: Kind,
    /// The string's subrecord (`VMAD` for Script/Property).
    pub field: Sig,
    /// Field name per schema (`Name`, `Response Text`, …); for a property, the script name.
    pub name: &'static str,
    pub text: String,
    lower: String,
}

/// What to search for.
#[derive(Clone, Debug)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    /// Whole word match: on both sides, not a letter, digit or `_`.
    pub whole_word: bool,
    /// String kinds; empty means all.
    pub kinds: Vec<Kind>,
    /// Record types; empty means all.
    pub sigs: Vec<Sig>,
    /// Only the winning versions of forms (as the game sees them).
    pub winners_only: bool,
    /// At most this many results (0 means no limit).
    pub limit: usize,
}

impl Query {
    pub fn new(text: &str) -> Query {
        Query {
            text: text.into(),
            match_case: false,
            whole_word: false,
            kinds: Vec::new(),
            sigs: Vec::new(),
            winners_only: false,
            limit: 0,
        }
    }
}

/// String subrecords of a record type: signature → (field name, lstring). A signature is included only if
/// every member of the record with this signature has a whole string value.
fn text_fields(def: &'static RecordDef) -> HashMap<Sig, (&'static str, bool)> {
    fn go(m: &'static MemberDef, out: &mut HashMap<Sig, Option<(&'static str, bool)>>) {
        match m {
            MemberDef::Sub(s) => {
                let v = match &s.value {
                    ValueDef::String(d) if d.size == 0 && d.prefix == 0 => Some((s.name, false)),
                    ValueDef::LString(_) => Some((s.name, true)),
                    _ => None,
                };
                let e = out.entry(Sig(s.sig)).or_insert(v);
                if e.is_some() && v.is_none() {
                    *e = None;
                }
            }
            MemberDef::Struct(s) => s.members.iter().for_each(|m| go(m, out)),
            MemberDef::Array(a) => go(a.element, out),
            MemberDef::Union(u) => u.members.iter().for_each(|m| go(m, out)),
        }
    }
    let mut out = HashMap::new();
    def.members.iter().for_each(|m| go(m, &mut out));
    // Service strings that only clutter the search: package input types (`Bool`, `Location`…),
    // 75 thousand in the set.
    let skip = |s: Sig| s == Sig(*b"EDID") || (Sig(def.sig) == Sig(*b"PACK") && s == Sig(*b"ANAM"));
    out.into_iter()
        .filter(|(s, _)| !skip(*s))
        .filter_map(|(s, v)| Some((s, v?)))
        .collect()
}

/// Does a value contain a string somewhere inside (not as the whole value)? Fixed-size strings are codes
/// (`dds` in MODT texture hashes, 135 thousand in the set), not text: skipped.
fn nested_string(v: &ValueDef) -> bool {
    fn any(v: &ValueDef) -> bool {
        match v {
            ValueDef::String(d) => d.size == 0,
            ValueDef::LString(_) => true,
            ValueDef::Struct(d) => d.fields.iter().any(any),
            ValueDef::Array(d) => any(d.element),
            ValueDef::Union(d) => d.variants.iter().any(any),
            _ => false,
        }
    }
    matches!(v, ValueDef::Struct(_) | ValueDef::Array(_) | ValueDef::Union(_)) && any(v)
}

/// Record types with composite string subrecords.
fn has_nested(def: &'static RecordDef) -> bool {
    fn go(m: &'static MemberDef) -> bool {
        match m {
            // VMAD is read by `openck-vmad` (script and property kinds).
            MemberDef::Sub(s) => Sig(s.sig) != Sig(*b"VMAD") && nested_string(&s.value),
            MemberDef::Struct(s) => s.members.iter().any(go),
            MemberDef::Array(a) => go(a.element),
            MemberDef::Union(u) => u.members.iter().any(go),
        }
    }
    def.members.iter().any(go)
}

/// Strings of a parsed value: (field name, string bytes or lstring ID).
fn walk<'v>(d: &'static ValueDef, v: &'v Value, out: &mut Vec<(&'static str, Str<'v>)>) {
    match (d, v) {
        (ValueDef::String(f), Value::Str(b)) if f.size == 0 => out.push((f.name, Str::Bytes(b))),
        (ValueDef::LString(f), Value::Str(b)) => out.push((f.name, Str::Bytes(b))),
        (ValueDef::LString(f), Value::LStringId(id)) => out.push((f.name, Str::Id(*id))),
        (ValueDef::Struct(f), Value::Struct(vs)) => {
            f.fields.iter().zip(vs).for_each(|(d, v)| walk(d, v, out))
        }
        (ValueDef::Array(f), Value::Array(vs)) => vs.iter().for_each(|v| walk(f.element, v, out)),
        (ValueDef::Union(f), Value::Union(i, v)) => {
            if let Some(d) = f.variants.get(*i as usize) {
                walk(d, v, out)
            }
        }
        _ => {}
    }
}

enum Str<'v> {
    Bytes(&'v [u8]),
    Id(u32),
}

/// String bytes to text: UTF-8 if valid, otherwise Windows-1252.
pub fn decode_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.into(),
        Err(_) => encoding_rs::WINDOWS_1252.decode_without_bom_handling(b).0.into_owned(),
    }
}

fn zstr(b: &[u8]) -> &[u8] {
    b.strip_suffix(b"\0").unwrap_or(b)
}

/// String index of a set.
#[derive(Debug, Default)]
pub struct TextIndex {
    pub entries: Vec<Entry>,
    /// The winning version of a form: the plugin.
    winners: HashMap<GlobalId, usize>,
    /// String tables that were not found (for localized plugins).
    pub missing_strings: Vec<String>,
}

impl TextIndex {
    /// Build the index. `fs` and `language` are needed for localized plugins; without `fs` their lstrings
    /// are skipped.
    pub fn build(set: &PluginSet, fs: Option<&DataFs>, language: &str) -> Result<TextIndex> {
        let mut idx = TextIndex::default();
        let mut fields_of: HashMap<Sig, HashMap<Sig, (&'static str, bool)>> = HashMap::new();
        let mut nested_of: HashMap<Sig, bool> = HashMap::new();
        for (p, l) in set.plugins.iter().enumerate() {
            let localized = l.plugin.flags().has(RecordFlags::LOCALIZED);
            let strings = match (localized, fs) {
                (true, Some(fs)) => {
                    let s = PluginStrings::load(fs, &l.entry.name, language)?;
                    idx.missing_strings.extend(s.missing.iter().cloned());
                    Some(s)
                }
                _ => None,
            };
            let mut err = None;
            l.plugin.visit(|_, r| {
                if err.is_some() {
                    return;
                }
                let fields = match r.fields() {
                    Ok(f) => f,
                    Err(e) => {
                        err = Some(e);
                        return;
                    }
                };
                let sig = r.sig();
                let tf = fields_of.entry(sig).or_insert_with(|| {
                    openck_defs::record(sig.0).map(text_fields).unwrap_or_default()
                });
                let nested = *nested_of
                    .entry(sig)
                    .or_insert_with(|| openck_defs::record(sig.0).is_some_and(has_nested));
                let form = r.form_id();
                let global = set.to_global(p, form);
                let mut push = |kind, field, name, text: String| {
                    if text.is_empty() {
                        return;
                    }
                    idx.entries.push(Entry {
                        plugin: p,
                        form,
                        global,
                        sig,
                        kind,
                        field,
                        name,
                        lower: text.to_lowercase(),
                        text,
                    });
                };
                let lstrings = openck_defs::lstring_positions(sig.0, fields.iter().map(|f| (f.sig.0, &f.data[..])));
                for (i, f) in fields.iter().enumerate() {
                    if f.sig == Sig(*b"EDID") {
                        push(Kind::EditorId, f.sig, "Editor ID", decode_text(zstr(&f.data)));
                    } else if f.sig == Sig(*b"VMAD") {
                        if let Ok(v) = openck_papyrus::vmad::Vmad::decode(&f.data, sig) {
                            for s in v.all_scripts() {
                                push(Kind::Script, f.sig, "Script", decode_text(&s.name));
                                for pr in &s.properties {
                                    push(Kind::Property, f.sig, "Property", decode_text(&pr.name));
                                }
                            }
                        }
                    } else if let Some((name, lstring)) = tf.get(&f.sig).copied().or_else(|| {
                        // Strings the schema alone cannot recognize: quest objectives, string settings.
                        lstrings.contains(&i).then_some(("Text", true))
                    }) {
                        let text = if lstring && localized {
                            let (Some(s), Ok(id)) = (&strings, <[u8; 4]>::try_from(&f.data[..])) else {
                                continue;
                            };
                            match s.lookup(sig.0, f.sig.0, u32::from_le_bytes(id)) {
                                Some(t) => decode_text(t),
                                None => continue,
                            }
                        } else {
                            decode_text(zstr(&f.data))
                        };
                        push(Kind::Text, f.sig, name, text);
                    }
                }
                if !nested {
                    return;
                }
                let Ok(Some(v)) = decode_opts(r, &Options { localized, lookup: None }) else {
                    return;
                };
                let mut found = Vec::new();
                for it in &v.items {
                    let Item::Sub { path, value } = it else { continue };
                    let Some(sd) = openck_model::sub_def(v.def, path) else { continue };
                    if sd.sig == *b"VMAD" || !nested_string(&sd.value) {
                        continue;
                    }
                    found.clear();
                    walk(&sd.value, value, &mut found);
                    for (name, st) in &found {
                        let text = match st {
                            Str::Bytes(b) => decode_text(zstr(b)),
                            Str::Id(id) => match &strings {
                                Some(s) => match s.lookup(sig.0, sd.sig, *id) {
                                    Some(t) => decode_text(t),
                                    None => continue,
                                },
                                None => continue,
                            },
                        };
                        push(Kind::Text, Sig(sd.sig), name, text);
                    }
                }
            });
            if let Some(e) = err {
                return Err(e.into());
            }
        }
        for g in set.forms() {
            if let Some((p, _)) = set.winner(g) {
                idx.winners.insert(g, p);
            }
        }
        Ok(idx)
    }

    pub fn is_winner(&self, e: &Entry) -> bool {
        self.winners.get(&e.global) == Some(&e.plugin)
    }

    /// Find strings. Results are in index order (plugins by load order, records by file).
    pub fn find(&self, q: &Query) -> Vec<&Entry> {
        if q.text.is_empty() {
            return Vec::new();
        }
        let needle = if q.match_case { q.text.clone() } else { q.text.to_lowercase() };
        let mut out = Vec::new();
        for e in &self.entries {
            if (!q.kinds.is_empty() && !q.kinds.contains(&e.kind))
                || (!q.sigs.is_empty() && !q.sigs.contains(&e.sig))
                || (q.winners_only && !self.is_winner(e))
            {
                continue;
            }
            let hay = if q.match_case { &e.text } else { &e.lower };
            if contains(hay, &needle, q.whole_word) {
                out.push(e);
                if q.limit != 0 && out.len() >= q.limit {
                    break;
                }
            }
        }
        out
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn contains(hay: &str, needle: &str, whole_word: bool) -> bool {
    if !whole_word {
        return hay.contains(needle);
    }
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let s = from + i;
        let e = s + needle.len();
        let before = hay[..s].chars().next_back().is_none_or(|c| !is_word(c));
        let after = hay[e..].chars().next().is_none_or(|c| !is_word(c));
        if before && after {
            return true;
        }
        from = s + hay[s..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

#[cfg(test)]
mod tests;
