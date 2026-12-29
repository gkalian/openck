//! Plugin translation, docs/formats/translate.md.
//!
//! [`extract`] exports all translatable strings (lstrings) of a plugin, localized or not; [`json`] and [`xml`]
//! write them to a file and read them back; [`check`] looks for translation errors; [`apply`] puts a translation into a
//! non-localized plugin through history, [`tables`] builds string tables for a localized one. [`align`] and [`Memory`]
//! carry over an existing translation: from another language's tables and from already translated strings.

mod check;
pub mod json;
pub mod xml;

use std::collections::{BTreeMap, HashMap};

use encoding_rs::Encoding;
use openck_data::{PluginStrings, StringsKind, table_for};
use openck_esp::{Field, FormId, Plugin, Record, RecordFlags, Sig};
use openck_history::History;
use openck_data::stringtable::StringTable;
use openck_lang::{pick, tr};

pub use check::{Problem, check};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    History(#[from] openck_history::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("JSON: {0}")]
    Format(String),
    #[error("XML: {0}")]
    Xml(&'static str),
    #[error("{}", tr!("the plugin is localized: its translation is in string tables (tables)",
        "плагин локализован: его перевод — таблицы строк (tables)"))]
    Localized,
    #[error("{}", tr!("the plugin is not localized: it has no string tables (apply)",
        "плагин не локализован: таблиц строк у него нет (apply)"))]
    NotLocalized,
    #[error("{}", tr!("{_0} {_1}: encoding {_2} lacks characters of the translation '{_3}'",
        "{_0} {_1}: в кодировке {_2} нет символов перевода «{_3}»"))]
    Encoding(FormId, Sig, &'static str, String),
    #[error("{}", tr!("{_0} {_1}: a zero character in the translation", "{_0} {_1}: в переводе нулевой символ"))]
    Zero(FormId, Sig),
    #[error("{}", tr!("no {_0:?} string table of the source language", "нет таблицы строк {_0:?} исходного языка"))]
    NoTable(StringsKind),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Where a string is: the record, the subrecord, and the index among same-named subrecords of the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub form: FormId,
    pub sig: Sig,
    pub field: Sig,
    pub index: u16,
}

/// A translatable string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub place: Place,
    pub edid: String,
    pub source: String,
    /// Empty means not translated.
    pub dest: String,
    /// String ID of a localized plugin.
    pub id: Option<u32>,
}

/// Encoding of strings that are not UTF-8.
pub type Codepage = &'static Encoding;

fn decode(b: &[u8], cp: Codepage) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or(b);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => cp.decode_without_bom_handling(b).0.into_owned(),
    }
}

/// Walk a record's lstrings: (place, subrecord index).
fn places(rec: &Record, fields: &[Field]) -> Vec<(Place, usize)> {
    openck_defs::lstring_positions(rec.sig().0, fields.iter().map(|f| (f.sig.0, &f.data[..])))
        .into_iter()
        .map(|i| {
            let index = fields[..i].iter().filter(|f| f.sig == fields[i].sig).count() as u16;
            let place = Place {
                form: rec.form_id(),
                sig: rec.sig(),
                field: fields[i].sig,
                index,
            };
            (place, i)
        })
        .collect()
}

/// The plugin's strings in file order, without empty ones. `strings` are the localized plugin's tables in the needed
/// language.
pub fn extract(plugin: &Plugin, strings: Option<&PluginStrings>, cp: Codepage) -> Result<Vec<Unit>> {
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let mut out = Vec::new();
    let mut err = None;
    plugin.visit(|_, r| {
        let skip = r.header.flags.has(RecordFlags::DELETED) || !openck_defs::has_lstrings(r.sig().0);
        if err.is_some() || skip {
            return;
        }
        let fields = match r.fields() {
            Ok(f) => f,
            Err(e) => return err = Some(e),
        };
        let edid = || {
            let f = fields.iter().find(|f| f.sig.0 == *b"EDID");
            f.map(|f| decode(&f.data, cp)).unwrap_or_default()
        };
        for (place, i) in places(r, &fields) {
            let d = &fields[i].data;
            let (text, id) = match localized {
                false => (decode(d, cp), None),
                true => {
                    let Ok(id) = <[u8; 4]>::try_from(&d[..]).map(u32::from_le_bytes) else { continue };
                    let text = strings.and_then(|s| s.lookup(place.sig.0, place.field.0, id));
                    (text.map(|t| decode(t, cp)).unwrap_or_default(), Some(id))
                }
            };
            if text.is_empty() {
                continue;
            }
            out.push(Unit {
                place,
                edid: edid(),
                source: text,
                dest: String::new(),
                id,
            });
        }
    });
    err.map_or(Ok(out), |e| Err(e.into()))
}

/// What happened to a translation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub changed: usize,
    /// The source text in the plugin is already different: the translation was not applied.
    pub stale: Vec<Place>,
    /// The plugin does not have the string.
    pub missing: Vec<Place>,
}

fn encode(u: &Unit, cp: Codepage) -> Result<Vec<u8>> {
    if u.dest.contains('\0') {
        return Err(Error::Zero(u.place.form, u.place.field));
    }
    // In encoding_rs UTF-8 is an encoding too, nothing is lost.
    let (b, _, lost) = cp.encode(&u.dest);
    match lost {
        true => Err(Error::Encoding(u.place.form, u.place.field, cp.name(), u.dest.clone())),
        false => Ok(b.into_owned()),
    }
}

/// Put a translation into a non-localized plugin in one history step. An error does not leave half the edits: the step
/// is rolled back. `read` is the current encoding of the plugin's strings, `write` the translation's encoding.
pub fn apply(
    plugin: &mut Plugin,
    history: &mut History,
    units: &[Unit],
    read: Codepage,
    write: Codepage,
) -> Result<Report> {
    if plugin.flags().has(RecordFlags::LOCALIZED) {
        return Err(Error::Localized);
    }
    let mut by_form: BTreeMap<FormId, Vec<&Unit>> = BTreeMap::new();
    for u in units.iter().filter(|u| !u.dest.is_empty()) {
        by_form.entry(u.place.form).or_default().push(u);
    }
    history.begin(pick("Translation", "Перевод"));
    let res = apply_forms(plugin, history, &by_form, read, write);
    match res {
        Ok(_) => drop(history.commit()),
        Err(_) => history.rollback(plugin),
    }
    res
}

fn apply_forms(
    plugin: &mut Plugin,
    history: &mut History,
    by_form: &BTreeMap<FormId, Vec<&Unit>>,
    read: Codepage,
    write: Codepage,
) -> Result<Report> {
    let mut report = Report::default();
    for (form, units) in by_form {
        let Some(rec) = plugin.find_record(*form) else {
            report.missing.extend(units.iter().map(|u| u.place));
            continue;
        };
        let mut fields = rec.fields()?;
        let at: HashMap<Place, usize> = places(rec, &fields).into_iter().collect();
        let mut changed = 0;
        for u in units {
            let Some(&i) = at.get(&u.place) else {
                report.missing.push(u.place);
                continue;
            };
            let now = decode(&fields[i].data, read);
            if now != u.source {
                // Already translated with the same text: not outdated.
                if now != u.dest {
                    report.stale.push(u.place);
                }
                continue;
            }
            let mut b = encode(u, write)?;
            b.push(0);
            if fields[i].data != b {
                fields[i].data = b.into();
                changed += 1;
            }
        }
        if changed > 0 {
            report.changed += changed;
            history.modify(plugin, *form, |r| {
                r.set_fields(fields);
                Ok::<_, Error>(())
            })??;
        }
    }
    Ok(report)
}

/// String tables of a localized plugin in the target language: the source ones with the translated strings replaced.
/// Untranslated strings stay in the source language, otherwise the game would show nothing. Written in UTF-8.
pub fn tables(
    plugin: &Plugin,
    source: &PluginStrings,
    units: &[Unit],
    cp: Codepage,
) -> Result<(Vec<(StringsKind, StringTable)>, Report)> {
    if !plugin.flags().has(RecordFlags::LOCALIZED) {
        return Err(Error::NotLocalized);
    }
    let now: HashMap<Place, Unit> = extract(plugin, Some(source), cp)?
        .into_iter()
        .map(|u| (u.place, u))
        .collect();
    let mut report = Report::default();
    let mut out: Vec<(StringsKind, StringTable)> = Vec::new();
    for kind in [StringsKind::Strings, StringsKind::DlStrings, StringsKind::IlStrings] {
        let Some(t) = source.table(kind) else { continue };
        let mut t = t.clone();
        // Source strings may have been in a code page: they cannot share a file with a translation in UTF-8.
        let fix: Vec<(u32, Vec<u8>)> = t
            .iter()
            .filter(|(_, b)| std::str::from_utf8(b).is_err())
            .map(|(id, b)| (id, decode(b, cp).into_bytes()))
            .collect();
        for (id, b) in fix {
            t.set(id, &b);
        }
        out.push((kind, t));
    }
    for u in units.iter().filter(|u| !u.dest.is_empty()) {
        let Some(cur) = now.get(&u.place) else {
            report.missing.push(u.place);
            continue;
        };
        if cur.source != u.source {
            report.stale.push(u.place);
            continue;
        }
        let kind = table_for(u.place.sig.0, u.place.field.0);
        let t = out.iter_mut().find(|t| t.0 == kind).ok_or(Error::NoTable(kind))?;
        t.1.set(cur.id.unwrap_or(0), &encode(u, encoding_rs::UTF_8)?);
        report.changed += 1;
    }
    for (_, t) in &mut out {
        t.compact();
    }
    Ok((out, report))
}

/// Table file name: `Strings\<plugin>_<language>.<extension>`.
pub fn table_path(plugin: &str, language: &str, kind: StringsKind) -> String {
    let stem = plugin.rsplit_once('.').map_or(plugin, |(s, _)| s);
    let ext = match kind {
        StringsKind::Strings => "strings",
        StringsKind::DlStrings => "dlstrings",
        StringsKind::IlStrings => "ilstrings",
    };
    format!("Strings\\{stem}_{language}.{ext}")
}

/// Match two exports of one plugin in two languages (or before and after translation): the translation comes from the
/// second one, by place.
pub fn align(source: &[Unit], translated: &[Unit]) -> Vec<Unit> {
    let by: HashMap<Place, &Unit> = translated.iter().map(|u| (u.place, u)).collect();
    source
        .iter()
        .map(|u| Unit {
            dest: by.get(&u.place).map(|t| t.source.clone()).unwrap_or_default(),
            ..u.clone()
        })
        .collect()
}

/// Translation memory: source text → translation. Text translated in different ways is not substituted; a translation
/// from the same subrecord of the same record type takes precedence.
#[derive(Debug, Default)]
pub struct Memory {
    by_field: HashMap<(Sig, Sig, String), Option<String>>,
    any: HashMap<String, Option<String>>,
}

fn learn<K: std::hash::Hash + Eq>(m: &mut HashMap<K, Option<String>>, k: K, dest: &str) {
    m.entry(k)
        .and_modify(|x| {
            if x.as_deref() != Some(dest) {
                *x = None;
            }
        })
        .or_insert_with(|| Some(dest.to_string()));
}

impl Memory {
    pub fn add(&mut self, units: &[Unit]) {
        for u in units.iter().filter(|u| !u.dest.is_empty()) {
            let key = (u.place.sig, u.place.field, u.source.clone());
            learn(&mut self.by_field, key, &u.dest);
            learn(&mut self.any, u.source.clone(), &u.dest);
        }
    }

    pub fn get(&self, u: &Unit) -> Option<&str> {
        match self.by_field.get(&(u.place.sig, u.place.field, u.source.clone())) {
            Some(x) => x.as_deref(),
            None => self.any.get(&u.source)?.as_deref(),
        }
    }

    /// Fill in untranslated strings. Returns how many were substituted.
    pub fn fill(&self, units: &mut [Unit]) -> usize {
        let mut n = 0;
        for u in units.iter_mut().filter(|u| u.dest.is_empty()) {
            if let Some(d) = self.get(u) {
                u.dest = d.to_string();
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests;
