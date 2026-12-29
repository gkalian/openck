//! Strings of localized members (docs/formats/merge.md#локализованные-участники).
//!
//! In a localized plugin an lstring subrecord (FULL, DESC, NAM1…) is a u32 string ID in its tables
//! `Strings\<plugin>_<language>.(DL|IL)STRINGS`. When merging, the IDs of different members overlap, so:
//!
//! - **a localized result**: strings are renumbered like FormIDs: a number is kept if it is
//!   free in its table, otherwise the next one is handed out; the result's tables are built for every
//!   language the members have; strings of non-localized members go into all languages
//!   unchanged;
//! - **a non-localized result**: IDs are replaced with the text of one language.
//!
//! Which subrecords are lstrings comes from the `openck-defs` schema (a whole `LString` subrecord), the table
//! from the `openck_data::table_for` rule.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use openck_data::{DataFs, PluginStrings, table_for};
use openck_esp::{Field, Plugin, RecordFlags, Sig};
use openck_data::stringtable::{Kind, StringTable};
use openck_lang::tr;

use crate::merge::{Error, Result};

/// What to do with strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A localized result if at least one member is localized.
    Auto,
    /// Always a localized result.
    Localize,
    /// Non-localized: the text of this language (`english`, `russian`…) right in the plugin.
    Delocalize(String),
}

/// The result's string tables by language.
#[derive(Clone, Debug, Default)]
pub struct LocalStrings {
    /// Language → STRINGS, DLSTRINGS, ILSTRINGS tables.
    pub tables: BTreeMap<String, [StringTable; 3]>,
}

fn slot(k: Kind) -> usize {
    match k {
        Kind::Strings => 0,
        Kind::DlStrings => 1,
        Kind::IlStrings => 2,
    }
}

const KINDS: [Kind; 3] = [Kind::Strings, Kind::DlStrings, Kind::IlStrings];

fn ext(k: Kind) -> &'static str {
    match k {
        Kind::Strings => "STRINGS",
        Kind::DlStrings => "DLSTRINGS",
        Kind::IlStrings => "ILSTRINGS",
    }
}

impl LocalStrings {
    /// Write the tables to `<out>\Strings\<name without extension>_<language>.<STRINGS|DLSTRINGS|ILSTRINGS>`.
    pub fn write(&self, out: &Path, plugin_name: &str) -> std::io::Result<Vec<PathBuf>> {
        let stem = plugin_name.rsplit_once('.').map_or(plugin_name, |(s, _)| s);
        let dir = out.join("Strings");
        std::fs::create_dir_all(&dir)?;
        let mut paths = Vec::new();
        for (lang, t) in &self.tables {
            for k in KINDS {
                let p = dir.join(format!("{stem}_{lang}.{}", ext(k)));
                std::fs::write(&p, t[slot(k)].to_bytes())?;
                paths.push(p);
            }
        }
        Ok(paths)
    }

    /// Text of string `id` of field `sub` of record `record` in language `lang`.
    pub fn lookup(&self, lang: &str, record: [u8; 4], sub: [u8; 4], id: u32) -> Option<&[u8]> {
        if id == 0 {
            return Some(b"");
        }
        self.tables.get(lang)?[slot(table_for(record, sub))].get(id)
    }
}

/// Indices of the record's lstring subrecords.
pub fn lstring_positions(sig: Sig, fields: &[Field]) -> Vec<usize> {
    openck_defs::lstring_positions(sig.0, fields.iter().map(|f| (f.sig.0, &f.data[..])))
}

/// Languages for which Data has tables of plugin `name`.
pub(crate) fn languages(fs: &DataFs, name: &str) -> Vec<String> {
    let stem = name
        .rsplit_once('.')
        .map_or(name, |(s, _)| s)
        .to_lowercase();
    let prefix = format!("strings\\{stem}_");
    let mut out: Vec<String> = fs
        .paths_under("strings\\")
        .filter_map(|p| {
            let p = String::from_utf8_lossy(p).to_lowercase();
            let rest = p.strip_prefix(&prefix)?;
            rest.strip_suffix(".strings").map(str::to_string)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// String translation of all members: for each member plugin, its copy with new IDs (or text).
pub(crate) struct Prepared {
    pub plugins: HashMap<usize, Plugin>,
    pub strings: Option<LocalStrings>,
    pub localized: bool,
}

/// A member for string translation: index in the set, name, plugin.
pub(crate) struct Member<'a> {
    pub index: usize,
    pub name: &'a str,
    pub plugin: &'a Plugin,
}

pub(crate) fn prepare(
    fs: &DataFs,
    members: &[Member],
    mode: &Mode,
    warnings: &mut Vec<String>,
) -> Result<Prepared> {
    let is_loc = |p: &Plugin| p.flags().has(RecordFlags::LOCALIZED);
    let any = members.iter().any(|m| is_loc(m.plugin));
    let localize = match mode {
        Mode::Auto => any,
        Mode::Localize => true,
        Mode::Delocalize(_) => false,
    };
    // The result's languages and the members' tables.
    let mut langs: Vec<String> = Vec::new();
    let mut tables: HashMap<(usize, String), PluginStrings> = HashMap::new();
    for m in members.iter().filter(|m| is_loc(m.plugin)) {
        let ls = languages(fs, m.name);
        if ls.is_empty() {
            return Err(Error::NoStrings(m.name.into()));
        }
        for l in ls {
            let t = PluginStrings::load(fs, m.name, &l)?;
            tables.insert((m.index, l.clone()), t);
            if !langs.contains(&l) {
                langs.push(l);
            }
        }
    }
    if let Mode::Delocalize(l) = mode {
        langs = vec![l.to_lowercase()];
    } else if langs.is_empty() {
        langs.push("english".into());
    }
    langs.sort();
    // A member's text in a language: if it does not have this language, the first of its languages (english first).
    let text =
        |m: usize, lang: &str, rec: [u8; 4], sub: [u8; 4], id: u32| -> Option<(Vec<u8>, bool)> {
            if let Some(t) = tables.get(&(m, lang.to_string()))
                && let Some(s) = t.lookup(rec, sub, id)
            {
                return Some((s.to_vec(), true));
            }
            let mut own: Vec<&String> = tables
                .keys()
                .filter(|(i, _)| *i == m)
                .map(|(_, l)| l)
                .collect();
            own.sort_by_key(|l| (l.as_str() != "english", l.to_string()));
            own.into_iter()
                .find_map(|l| tables[&(m, l.clone())].lookup(rec, sub, id))
                .map(|s| (s.to_vec(), false))
        };

    let mut out = LocalStrings::default();
    for l in &langs {
        out.tables.insert(l.clone(), KINDS.map(StringTable::new));
    }
    let mut used: [HashSet<u32>; 3] = Default::default();
    let mut next = [1u32; 3];
    let mut plugins = HashMap::new();
    let (mut fallback, mut missing, mut odd) = (0usize, 0usize, 0usize);
    for m in members {
        let loc = is_loc(m.plugin);
        if !loc && !localize {
            continue; // nothing to change
        }
        let mut p = m.plugin.clone();
        // This member's ID → new ID, by table.
        let mut map: [HashMap<u32, u32>; 3] = Default::default();
        let mut err = None;
        p.for_each_record_mut(|r| {
            if err.is_some() {
                return;
            }
            let sig = r.sig();
            if !openck_defs::has_lstrings(sig.0) {
                return;
            }
            let mut fields = match r.fields() {
                Ok(f) => f,
                Err(e) => {
                    err = Some(e);
                    return;
                }
            };
            let mut changed = false;
            for i in lstring_positions(sig, &fields) {
                let f = &mut fields[i];
                let k = table_for(sig.0, f.sig.0);
                let s = slot(k);
                if loc {
                    let Ok(id) = <[u8; 4]>::try_from(&f.data[..]).map(u32::from_le_bytes) else {
                        odd += 1;
                        continue;
                    };
                    if id == 0 {
                        if !localize {
                            f.data = vec![0u8].into();
                            changed = true;
                        }
                        continue;
                    }
                    if localize {
                        let new = *map[s].entry(id).or_insert_with(|| {
                            let n = if used[s].insert(id) {
                                id
                            } else {
                                while used[s].contains(&next[s]) {
                                    next[s] += 1;
                                }
                                used[s].insert(next[s]);
                                next[s]
                            };
                            for l in &langs {
                                match text(m.index, l, sig.0, f.sig.0, id) {
                                    Some((t, exact)) => {
                                        fallback += usize::from(!exact);
                                        out.tables.get_mut(l).unwrap()[s].set(n, &t);
                                    }
                                    None => missing += 1,
                                }
                            }
                            n
                        });
                        f.data = new.to_le_bytes().to_vec().into();
                    } else {
                        let mut t = match text(m.index, &langs[0], sig.0, f.sig.0, id) {
                            Some((t, exact)) => {
                                fallback += usize::from(!exact);
                                t
                            }
                            None => {
                                missing += 1;
                                Vec::new()
                            }
                        };
                        t.push(0);
                        f.data = t.into();
                    }
                    changed = true;
                } else {
                    // A non-localized member into a localized result: the text goes into the tables.
                    let t = f.data.strip_suffix(b"\0").unwrap_or(&f.data).to_vec();
                    while used[s].contains(&next[s]) {
                        next[s] += 1;
                    }
                    let n = next[s];
                    used[s].insert(n);
                    for l in &langs {
                        out.tables.get_mut(l).unwrap()[s].set(n, &t);
                    }
                    f.data = n.to_le_bytes().to_vec().into();
                    changed = true;
                }
            }
            if changed {
                r.set_fields(fields);
            }
        });
        if let Some(e) = err {
            return Err(e.into());
        }
        plugins.insert(m.index, p);
    }
    if fallback > 0 {
        warnings.push(tr!(
            "strings: {fallback} texts are taken from another language, the source plugin does not have the needed one ⚠",
                "строки: {fallback} текстов взяты с другого языка — у участника нет нужного ⚠"
        ));
    }
    if missing > 0 {
        warnings.push(tr!(
            "strings: {missing} IDs are not in the tables of the source plugins and are empty",
                "строки: {missing} ID не нашлись в таблицах участников — пустые"
        ));
    }
    if odd > 0 {
        warnings.push(tr!(
            "strings: {odd} lstring fields of a localized plugin are not 4 bytes and are left as they were",
                "строки: {odd} lstring-полей не по 4 байта в локализованном плагине — оставлены"
        ));
    }
    Ok(Prepared {
        plugins,
        strings: localize.then_some(out),
        localized: localize,
    })
}

/// Remove strings the result does not reference from the tables (versions of overridden records).
pub(crate) fn prune(strings: &mut LocalStrings, plugin: &Plugin) -> Result<()> {
    let mut keep: [HashSet<u32>; 3] = Default::default();
    let mut err = None;
    plugin.visit(|_, r| {
        let sig = r.sig();
        if !openck_defs::has_lstrings(sig.0) || err.is_some() {
            return;
        }
        match r.fields() {
            Ok(fs) => {
                for i in lstring_positions(sig, &fs) {
                    let f = &fs[i];
                    if let Ok(b) = <[u8; 4]>::try_from(&f.data[..]) {
                        keep[slot(table_for(sig.0, f.sig.0))].insert(u32::from_le_bytes(b));
                    }
                }
            }
            Err(e) => err = Some(e),
        }
    });
    if let Some(e) = err {
        return Err(e.into());
    }
    for t in strings.tables.values_mut() {
        for k in KINDS {
            let old = &t[slot(k)];
            let mut new = StringTable::new(k);
            let mut ids: Vec<(u32, Vec<u8>)> = old
                .iter()
                .filter(|(id, _)| keep[slot(k)].contains(id))
                .map(|(id, s)| (id, s.to_vec()))
                .collect();
            ids.sort_by_key(|x| x.0);
            for (id, s) in ids {
                new.set(id, &s);
            }
            t[slot(k)] = new;
        }
    }
    Ok(())
}
