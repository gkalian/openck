//! Plugin checks before saving.
//!
//! [`check`] looks at one plugin of the set (with its masters loaded) and builds a [`Report`]:
//! - **errors**: after saving, the file will be broken for the game or the CK. Better not to save;
//! - **warnings**: the file is valid, but it is most likely the author's mistake;
//! - **info**: does not prevent saving; for example, outdated HEDR and ONAM counters, which
//!   `PluginSet::refresh_header` recomputes.
//!
//! The rules and where they come from: docs/formats/plugin.md#проверки-при-сохранении.

use std::collections::{HashMap, HashSet};

use openck_data::PluginStrings;
use openck_esp::{FormId, GroupHeader, HeaderChanges, Hedr, Record, RecordFlags, Sig};
use openck_lang::{pick, tr};
use openck_model::{FormLookup, Item, Value, decode_opts, sub_def};
use openck_plugins::{GlobalId, PluginSet};

#[cfg(test)]
mod tests;

/// How serious it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// What is wrong.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// A second record with the same FormID in the file.
    DuplicateFormId,
    /// The master index in a record's FormID exceeds the number of masters.
    BadMasterIndex,
    /// A record in the wrong group: the top group type `group` does not fit the record.
    MisplacedRecord { group: [u8; 4] },
    /// Light plugin: the object ID of its own form is outside the range for its HEDR.
    LightOutOfRange { hedr_171: bool },
    /// Light plugin: it has more own forms than numbers in the range.
    LightTooMany { own: usize, max: usize },
    /// A deleted navmesh override: the game crashes when the cell loads.
    DeletedNavmesh,
    /// A reference to a form that is not in the set.
    BrokenRef { sig: [u8; 4], target: GlobalId },
    /// A reference whose master index exceeds the number of masters.
    BadMasterRef { sig: [u8; 4], target: u32 },
    /// A reference to a deleted form.
    RefToDeleted { sig: [u8; 4], target: GlobalId },
    /// An override without an original: the FormID points into a master that has no such form.
    Orphan,
    /// A deleted reference (UDR): the game may crash if another plugin references it. Clean
    /// Plugin replaces it with a disabled one.
    DeletedReference,
    /// A new cell in a light plugin: saving changes in it has known problems.
    LightNewCell,
    /// The editor ID is already taken by another form. ⚠ What the CK does with this on load is not verified.
    DuplicateEditorId {
        edid: String,
        other_plugin: String,
        other: GlobalId,
    },
    /// The string tables have no string with this ID.
    MissingString { sig: [u8; 4], id: u32 },
    /// The schema cannot parse the record.
    Undecodable { message: String },
    /// Next Object ID in HEDR is not greater than the largest used number. This is the case in all Bethesda masters
    /// and in Dwarfsphere (both before and after resaving in the CK: the CK raises the counter by 0x5100, but not above
    /// used numbers). [`openck_esp::ObjectIds`] skips used numbers. ⚠ Whether the CK skips them when
    /// creating a form is not verified.
    NextObjectId { next: u32, max_used: u32 },
    /// HEDR, INCC or ONAM counters are outdated; `PluginSet::refresh_header` recomputes them.
    HeaderStale(HeaderChanges),
    /// A magic item (SPEL, SCRL, ENCH, ALCH, INGR) has no effects. From the CK code: an "Invalid Effect Item" dialog on
    /// "OK" and a log entry after loading; the form is saved.
    NoEffects,
    /// The delivery is "aimed", but no effect has a projectile (from the CK code, log after loading).
    AimedWithoutProjectile,
}

impl Problem {
    pub fn severity(&self) -> Severity {
        use Problem::*;
        match self {
            DuplicateFormId
            | BadMasterIndex
            | MisplacedRecord { .. }
            | LightOutOfRange { .. }
            | LightTooMany { .. }
            | DeletedNavmesh => Severity::Error,
            BrokenRef { .. }
            | BadMasterRef { .. }
            | RefToDeleted { .. }
            | Orphan
            | DeletedReference
            | LightNewCell
            | DuplicateEditorId { .. }
            | MissingString { .. }
            | Undecodable { .. }
            | NoEffects
            | AimedWithoutProjectile => Severity::Warning,
            NextObjectId { .. } | HeaderStale(_) => Severity::Info,
        }
    }
}

/// A finding for record `form` (the plugin's local FormID) or for the whole file.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub form: Option<FormId>,
    /// Record type.
    pub sig: Option<Sig>,
    pub problem: Problem,
}

impl Issue {
    pub fn severity(&self) -> Severity {
        self.problem.severity()
    }
}

fn sig_str(s: &[u8; 4]) -> String {
    String::from_utf8_lossy(s).into_owned()
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use Problem::*;
        if let (Some(id), Some(sig)) = (self.form, self.sig) {
            write!(f, "{sig} {:08X}: ", id.0)?;
        }
        match &self.problem {
            DuplicateFormId => write!(f, "{}", tr!("the FormID is repeated in the file", "FormID повторяется в файле")),
            BadMasterIndex => write!(f, "{}", tr!("the master index in the FormID is larger than the number of masters",
                "индекс мастера в FormID больше числа мастеров")),
            MisplacedRecord { group } => {
                write!(f, "{}", tr!("the record lies in group {}", "запись лежит в группе {}", sig_str(group)))
            }
            LightOutOfRange { hedr_171 } => write!(
                f,
                "{}", tr!("the number is outside the range of a light plugin ({})", "номер вне диапазона light-плагина ({})",
                if *hedr_171 {
                    pick("001–FFF with HEDR 1.71", "001–FFF при HEDR 1.71")
                } else {
                    pick("800–FFF with HEDR 1.70", "800–FFF при HEDR 1.70")
                }
            )),
            LightTooMany { own, max } => {
                write!(f, "{}", tr!("{own} own forms, but a light plugin holds {max}",
                    "своих форм {own}, а в light-плагине помещается {max}"))
            }
            DeletedNavmesh => write!(f, "{}", tr!("a deleted navmesh: the game will crash when the cell loads",
                "удалённый навмеш: игра упадёт при загрузке ячейки")),
            BrokenRef { sig, target } => {
                write!(f, "{}", tr!("{}: link to {target}, there is no such form",
                    "{}: ссылка на {target}, такой формы нет", sig_str(sig)))
            }
            BadMasterRef { sig, target } => write!(
                f,
                "{}", tr!("{}: link to {target:08X}, there is no master with this index",
                    "{}: ссылка на {target:08X} — мастера с таким индексом нет",
                sig_str(sig)
            )),
            RefToDeleted { sig, target } => {
                write!(f, "{}", tr!("{}: link to the deleted form {target}",
                    "{}: ссылка на удалённую форму {target}", sig_str(sig)))
            }
            Orphan => write!(f, "{}", tr!("an override without the original in the masters",
                "override без оригинала в мастерах")),
            DeletedReference => write!(
                f,
                "{}", tr!("a deleted reference (UDR): better use Clean Plugin to disable it instead of deleting",
                    "удалённая ссылка (UDR): лучше Clean Plugin — отключить вместо удаления"
            )),
            LightNewCell => write!(f, "{}", tr!("a new cell in a light plugin", "новая ячейка в light-плагине")),
            DuplicateEditorId {
                edid,
                other_plugin,
                other,
            } => write!(f, "{}", tr!("editor ID '{edid}' already belongs to {other} ({other_plugin})",
                "editor ID «{edid}» уже у {other} ({other_plugin})")),
            MissingString { sig, id } => {
                write!(f, "{}", tr!("{}: string {id:08X} is not in the tables",
                    "{}: нет строки {id:08X} в таблицах", sig_str(sig)))
            }
            Undecodable { message } => write!(f, "{}", tr!("not decoded by the schema: {message}",
                "не разбирается схемой: {message}")),
            NextObjectId { next, max_used } => write!(
                f,
                "{}", tr!("Next Object ID {next:06X} is not larger than the used {max_used:06X}",
                    "Next Object ID {next:06X} не больше занятого {max_used:06X}"
            )),
            HeaderStale(ch) => {
                let mut what = Vec::new();
                if ch.num_records {
                    what.push(pick("number of records", "число записей"));
                }
                if ch.interior_cells {
                    what.push("INCC");
                }
                if ch.onam {
                    what.push("ONAM");
                }
                write!(f, "{}", tr!("the header is out of date: {}", "заголовок устарел: {}", what.join(", ")))
            }
            NoEffects => write!(f, "{}", tr!("the magic item has no effects", "у магического предмета нет эффектов")),
            AimedWithoutProjectile => {
                write!(f, "{}", tr!("the delivery is aimed, but no effect has a projectile",
                    "доставка прицельная, но ни у одного эффекта нет снаряда"))
            }
        }
    }
}

/// Report for a plugin.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub issues: Vec<Issue>,
    /// Records looked at.
    pub records: usize,
    /// Subrecords left as bytes: references and strings in them are not checked.
    pub raw_subrecords: usize,
}

impl Report {
    pub fn count(&self, s: Severity) -> usize {
        self.issues.iter().filter(|i| i.severity() == s).count()
    }

    /// No errors: saving is fine.
    pub fn can_save(&self) -> bool {
        self.count(Severity::Error) == 0
    }

    /// Number of findings by kind (the [`Problem`] variant name), for summaries.
    pub fn summary(&self) -> Vec<(Severity, &'static str, usize)> {
        let mut m: HashMap<(Severity, &'static str), usize> = HashMap::new();
        for i in &self.issues {
            *m.entry((i.severity(), kind_name(&i.problem))).or_default() += 1;
        }
        let mut v: Vec<_> = m.into_iter().map(|((s, k), n)| (s, k, n)).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then(b.2.cmp(&a.2)).then(a.1.cmp(b.1)));
        v
    }
}

fn kind_name(p: &Problem) -> &'static str {
    use Problem::*;
    match p {
        DuplicateFormId => "DuplicateFormId",
        BadMasterIndex => "BadMasterIndex",
        MisplacedRecord { .. } => "MisplacedRecord",
        LightOutOfRange { .. } => "LightOutOfRange",
        LightTooMany { .. } => "LightTooMany",
        DeletedNavmesh => "DeletedNavmesh",
        BrokenRef { .. } => "BrokenRef",
        BadMasterRef { .. } => "BadMasterRef",
        RefToDeleted { .. } => "RefToDeleted",
        Orphan => "Orphan",
        DeletedReference => "DeletedReference",
        LightNewCell => "LightNewCell",
        DuplicateEditorId { .. } => "DuplicateEditorId",
        MissingString { .. } => "MissingString",
        Undecodable { .. } => "Undecodable",
        NextObjectId { .. } => "NextObjectId",
        HeaderStale(_) => "HeaderStale",
        NoEffects => "NoEffects",
        AimedWithoutProjectile => "AimedWithoutProjectile",
    }
}

/// What to check beyond the mandatory checks.
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    /// Strings of a localized plugin: without them lstrings are not checked.
    pub strings: Option<&'a PluginStrings>,
    /// Look for editor IDs taken by other forms of the plugin and its masters. Requires reading the EDID
    /// of all master records.
    pub editor_ids: bool,
}

const CELL: Sig = Sig(*b"CELL");
const WRLD: Sig = Sig(*b"WRLD");
const DIAL: Sig = Sig(*b"DIAL");
const INFO: Sig = Sig(*b"INFO");
const NAVM: Sig = Sig(*b"NAVM");
const LAND: Sig = Sig(*b"LAND");
const EDID: Sig = Sig(*b"EDID");

/// Whether top group `top` (label is the type) fits a record of type `sig` at group depth `depth`.
fn placed_right(sig: Sig, top: &GroupHeader, depth: usize) -> bool {
    let top = Sig(top.label);
    if openck_esp::REF_TYPES.contains(&sig) || sig == LAND || sig == NAVM || sig == CELL {
        top == CELL || top == WRLD
    } else if sig == INFO {
        top == DIAL
    } else {
        top == sig && depth == 1
    }
}

/// Check plugin `p` of the set.
pub fn check(set: &PluginSet, p: usize, opts: &Options) -> Report {
    let l = &set.plugins[p];
    let plugin = &l.plugin;
    let own_index = plugin.masters().len() as u8;
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let mut r = Report::default();
    let issue = |rec: &Record, problem| Issue {
        form: Some(rec.form_id()),
        sig: Some(rec.sig()),
        problem,
    };

    for (id, path) in &l.index.duplicates {
        let sig = plugin.record_at(path).map(|x| x.sig());
        r.issues.push(Issue {
            form: Some(*id),
            sig,
            problem: Problem::DuplicateFormId,
        });
    }

    let hedr_171 = plugin.hedr().map(|h| h.version_bits) == Some(Hedr::VERSION_171);
    let light = plugin.is_light();
    let range = crate::esl::light_range(hedr_171);
    let mut own = 0usize;
    let mut max_used = 0u32;
    let mut recs: Vec<&Record> = Vec::new();
    plugin.visit(|groups, rec| {
        recs.push(rec);
        let id = rec.form_id();
        if let Some(top) = groups.first()
            && !placed_right(rec.sig(), top, groups.len())
        {
            r.issues.push(issue(
                rec,
                Problem::MisplacedRecord { group: top.label },
            ));
        }
        let deleted = rec.header.flags.has(RecordFlags::DELETED);
        if id.master_index() > own_index {
            r.issues.push(issue(rec, Problem::BadMasterIndex));
        } else if id.master_index() == own_index {
            own += 1;
            max_used = max_used.max(id.object_id());
            if light && !range.contains(&id.object_id()) {
                r.issues
                    .push(issue(rec, Problem::LightOutOfRange { hedr_171 }));
            }
            if light && rec.sig() == CELL {
                r.issues.push(issue(rec, Problem::LightNewCell));
            }
        } else if deleted {
            if rec.sig() == NAVM {
                r.issues.push(issue(rec, Problem::DeletedNavmesh));
            } else if openck_esp::REF_TYPES.contains(&rec.sig()) {
                r.issues.push(issue(rec, Problem::DeletedReference));
            }
        }
    });
    r.records = recs.len();
    let max = range.clone().count();
    if light && own > max {
        r.issues.push(Issue {
            form: None,
            sig: None,
            problem: Problem::LightTooMany { own, max },
        });
    }
    if let Some(h) = plugin.hedr() {
        let next = h.next_object_id & 0x00FF_FFFF;
        if own > 0 && next <= max_used {
            r.issues.push(Issue {
                form: None,
                sig: None,
                problem: Problem::NextObjectId { next, max_used },
            });
        }
    }

    for id in set.orphans(p) {
        let Some(rec) = l.index.by_id.get(&id).and_then(|x| plugin.record_at(x)) else {
            continue;
        };
        if !rec.header.flags.has(RecordFlags::DELETED) {
            r.issues.push(issue(rec, Problem::Orphan));
        }
    }

    for rec in &recs {
        if let Some(problem) = magic(set, p, rec) {
            r.issues.push(issue(rec, problem));
        }
    }

    // References, strings and parsing run per record in parallel: this is the most expensive part.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = recs.len().div_ceil(threads).max(1);
    let parts: Vec<(Vec<Issue>, usize)> = std::thread::scope(|s| {
        let hs: Vec<_> = recs
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    let lookup = |id: u32| {
                        set.winner(set.to_global(p, FormId(id)))
                            .map(|(_, w)| w.sig().0)
                    };
                    let mopts = &openck_model::Options {
                        localized,
                        lookup: Some(&lookup as FormLookup),
                    };
                    let mut out = Vec::new();
                    let mut raw = 0;
                    for rec in part {
                        raw += scan(set, p, rec, mopts, opts.strings, &mut out);
                    }
                    (out, raw)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (v, raw) in parts {
        r.issues.extend(v);
        r.raw_subrecords += raw;
    }

    if opts.editor_ids {
        editor_ids(set, p, &recs, &mut r.issues);
    }

    let ch = set.header_changes(p);
    if ch.any() {
        r.issues.push(Issue {
            form: None,
            sig: None,
            problem: Problem::HeaderStale(ch),
        });
    }
    r.issues.sort_by(|a, b| {
        b.severity()
            .cmp(&a.severity())
            .then(a.form.cmp(&b.form))
    });
    r
}

/// Magic item checks from the CK code (2026-12-04). Effects are EFID subrecords; delivery is a u32 in SPIT at 0x14
/// (SPEL, SCRL) and in ENIT at 0x10 (ENCH); ALCH and INGR have none (the CK assumes 0); the effect projectile is a u32
/// in
/// MGEF DATA at 0x48.
fn magic(set: &PluginSet, p: usize, rec: &Record) -> Option<Problem> {
    let sig = &rec.sig().0;
    if !matches!(sig, b"SPEL" | b"SCRL" | b"ENCH" | b"ALCH" | b"INGR")
        || rec.header.flags.has(RecordFlags::DELETED)
    {
        return None;
    }
    let f = rec.fields().ok()?;
    let u32_at = |d: &[u8], at: usize| d.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let effects: Vec<u32> = f
        .iter()
        .filter(|x| x.sig.0 == *b"EFID")
        .filter_map(|x| u32_at(&x.data, 0))
        .collect();
    if effects.is_empty() {
        return Some(Problem::NoEffects);
    }
    let delivery = match sig {
        b"SPEL" | b"SCRL" => f.iter().find(|x| x.sig.0 == *b"SPIT").and_then(|x| u32_at(&x.data, 0x14)),
        b"ENCH" => f.iter().find(|x| x.sig.0 == *b"ENIT").and_then(|x| u32_at(&x.data, 0x10)),
        _ => None,
    };
    if delivery != Some(2) {
        return None;
    }
    let projectile = |id: u32| {
        let (_, m) = set.winner(set.to_global(p, FormId(id)))?;
        let d = m.fields().ok()?;
        u32_at(&d.iter().find(|x| x.sig.0 == *b"DATA")?.data, 0x48)
    };
    // The CK does not count an effect that is missing from the set either.
    (!effects.iter().any(|e| projectile(*e).is_some_and(|x| x != 0))).then_some(Problem::AimedWithoutProjectile)
}

/// References, lstrings and parsing of one record. Returns the number of subrecords left as bytes.
fn scan(
    set: &PluginSet,
    p: usize,
    rec: &Record,
    mopts: &openck_model::Options,
    strings: Option<&PluginStrings>,
    out: &mut Vec<Issue>,
) -> usize {
    let issue = |problem| Issue {
        form: Some(rec.form_id()),
        sig: Some(rec.sig()),
        problem,
    };
    if rec.header.flags.has(RecordFlags::DELETED) {
        return 0;
    }
    let v = match decode_opts(rec, mopts) {
        Ok(Some(v)) => v,
        Ok(None) => return 0,
        Err(e) => {
            out.push(issue(Problem::Undecodable {
                message: e.to_string(),
            }));
            return 0;
        }
    };
    let own_index = set.plugins[p].masters.len() as u32;
    let me = set.to_global(p, rec.form_id());
    let mut seen: HashSet<u32> = HashSet::new();
    for f in v.form_refs() {
        if !seen.insert(f.id) {
            continue;
        }
        if f.id >> 24 > own_index {
            out.push(issue(Problem::BadMasterRef {
                sig: f.sig,
                target: f.id,
            }));
            continue;
        }
        let t = set.to_global(p, FormId(f.id));
        if t == me {
            continue;
        }
        match set.winner(t) {
            None if t.0 >= crate::refs::HARDCODED_END => out.push(issue(Problem::BrokenRef {
                sig: f.sig,
                target: t,
            })),
            Some((_, w)) if w.header.flags.has(RecordFlags::DELETED) => {
                out.push(issue(Problem::RefToDeleted {
                    sig: f.sig,
                    target: t,
                }))
            }
            _ => {}
        }
    }
    if let Some(strings) = strings {
        for it in &v.items {
            let Item::Sub { path, value } = it else {
                continue;
            };
            let Some(sd) = sub_def(v.def, path) else {
                continue;
            };
            let mut ids = Vec::new();
            lstring_ids(value, &mut ids);
            for id in ids {
                // 0 is the empty string; the tables do not have it.
                if id != 0 && strings.lookup(rec.sig().0, sd.sig, id).is_none() {
                    out.push(issue(Problem::MissingString { sig: sd.sig, id }));
                }
            }
        }
    }
    v.raw_count()
}

fn lstring_ids(v: &Value, out: &mut Vec<u32>) {
    match v {
        Value::LStringId(id) => out.push(*id),
        Value::Struct(vs) | Value::Array(vs) => vs.iter().for_each(|x| lstring_ids(x, out)),
        Value::Union(_, x) => lstring_ids(x, out),
        _ => {}
    }
}

/// The record's EDID (without the trailing zero), if any.
fn edid(rec: &Record) -> Option<Vec<u8>> {
    let fields = rec.fields().ok()?;
    let f = fields.iter().find(|f| f.sig == EDID)?;
    let d = f.data.strip_suffix(b"\0").unwrap_or(&f.data);
    (!d.is_empty()).then(|| d.to_vec())
}

/// Comparison key: the CK compares editor IDs case-insensitively.
fn edid_key(rec: &Record) -> Option<Vec<u8>> {
    edid(rec).map(|e| e.to_ascii_lowercase())
}

/// Editor IDs of plugin `p`'s records that are taken by other forms, in the plugin itself and in its masters. The EDID
/// of the winning version of a form among the masters and the plugin itself is used: renaming in an override frees the
/// old name.
fn editor_ids(set: &PluginSet, p: usize, recs: &[&Record], out: &mut Vec<Issue>) {
    let l = &set.plugins[p];
    let mut scope: Vec<usize> = l.masters.clone();
    scope.sort_unstable();
    // EDIDs of each plugin, in parallel.
    let lists: Vec<Vec<(Vec<u8>, GlobalId)>> = std::thread::scope(|s| {
        let hs: Vec<_> = scope
            .iter()
            .map(|&m| {
                s.spawn(move || {
                    set.plugins[m]
                        .plugin
                        .records()
                        .into_iter()
                        .filter_map(|r| Some((edid_key(r)?, set.to_global(m, r.form_id()))))
                        .collect()
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mine: Vec<(Vec<u8>, GlobalId, &Record)> = recs
        .iter()
        .filter(|r| !r.header.flags.has(RecordFlags::DELETED))
        .filter_map(|r| Some((edid_key(r)?, set.to_global(p, r.form_id()), *r)))
        .collect();
    // Master names by winning version: forms the plugin overrides are taken from the plugin
    // itself; the rest from the masters, last to first.
    let mut done: HashSet<GlobalId> = mine.iter().map(|x| x.1).collect();
    let mut taken: HashMap<Vec<u8>, (usize, GlobalId)> = HashMap::new();
    for (&m, list) in scope.iter().zip(&lists).rev() {
        let mut here = Vec::new();
        for (e, g) in list {
            if !done.contains(g) {
                here.push(*g);
                taken.entry(e.clone()).or_insert((m, *g));
            }
        }
        done.extend(here);
    }
    // Then its own, in file order: a repeat inside the plugin is reported on the second record.
    for (e, g, rec) in mine {
        let &mut (m, other) = taken.entry(e).or_insert((p, g));
        if other != g {
            out.push(Issue {
                form: Some(rec.form_id()),
                sig: Some(rec.sig()),
                problem: Problem::DuplicateEditorId {
                    edid: String::from_utf8_lossy(&edid(rec).unwrap_or_default()).into_owned(),
                    other_plugin: set.plugins[m].entry.name.clone(),
                    other,
                },
            });
        }
    }
}
