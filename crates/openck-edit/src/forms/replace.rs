//! Search & Replace: replacing references to a form, text, numbers and world references across a plugin, with a
//! preview.

use openck_defs::{IntFormat, MemberDef, ValueDef};
use openck_esp::{FormId, GroupType, Plugin, Record, RecordFlags, Sig};
use openck_history::History;
use openck_lang::{pick, tr};
use openck_model::{Item, RecordValue, Value, sub_def};

use crate::forms::{Error, Result, edid_of, step};

/// What to replace.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// All references to a form, with another one.
    Form { from: FormId, to: FormId },
    /// The base object of world references (`NAME` of REFR and ACHR), and only that.
    Base { from: FormId, to: FormId },
    /// Text in strings (not in editor IDs and not in paths unless stated otherwise).
    Text {
        from: String,
        to: String,
        match_case: bool,
        whole_word: bool,
        paths: bool,
    },
    /// A number in a field by schema name (`Value`, `Weight`…).
    Number { field: String, op: Op },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Set(f64),
    Add(f64),
    Mul(f64),
}

impl Op {
    fn apply(self, v: f64) -> f64 {
        match self {
            Op::Set(x) => x,
            Op::Add(x) => v + x,
            Op::Mul(x) => v * x,
        }
    }
}

/// Where to search. Empty means no restriction.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub types: Vec<Sig>,
    /// Part of an editor ID, case-insensitive.
    pub edid: String,
    /// Subrecords.
    pub subs: Vec<Sig>,
    /// Cells (the cells themselves and their references).
    pub cells: Vec<FormId>,
    /// Only these forms.
    pub forms: Vec<FormId>,
}

/// One replacement.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub form: FormId,
    pub sig: Sig,
    pub edid: String,
    pub sub: Sig,
    /// Field name per schema.
    pub field: &'static str,
    pub old: String,
    pub new: String,
}

/// What was not replaced and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub form: FormId,
    pub sig: Sig,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub hits: Vec<Hit>,
    pub skipped: Vec<Skipped>,
}

/// Does the field accept a form of this type?
fn accepts(types: &[[u8; 4]], to: Option<Sig>) -> bool {
    types.is_empty() || to.is_none_or(|t| types.contains(&t.0))
}

fn is_path(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    [".nif", ".dds", ".wav", ".xwm", ".hkx", ".tri", ".pex", ".bik", ".swf", ".egt"]
        .iter()
        .any(|e| l.ends_with(e))
}

/// Substring replacement; `None` means no occurrences. A string with non-UTF-8 bytes is left alone: its encoding is
/// unknown.
fn replace_text(s: &[u8], from: &str, to: &str, case: bool, word: bool) -> Option<Vec<u8>> {
    let s = std::str::from_utf8(s).ok()?;
    if from.is_empty() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut at = 0;
    let mut hit = false;
    while at < s.len() {
        let rest = &s[at..];
        // Length of the matched piece in the string itself: case can change the byte count.
        let len = if case {
            rest.starts_with(from).then_some(from.len())
        } else {
            let mut a = rest.char_indices();
            let mut ok = true;
            let mut end = 0;
            for f in from.chars() {
                match a.next() {
                    Some((i, c)) if c.to_lowercase().eq(f.to_lowercase()) => end = i + c.len_utf8(),
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            ok.then_some(end)
        };
        let edge = |n: usize| {
            !word
                || (!s[..at].chars().next_back().is_some_and(is_word) && !s[at + n..].chars().next().is_some_and(is_word))
        };
        match len {
            Some(n) if edge(n) => {
                out.push_str(to);
                at += n;
                hit = true;
            }
            _ => {
                let c = rest.chars().next().unwrap();
                out.push(c);
                at += c.len_utf8();
            }
        }
    }
    hit.then(|| out.into_bytes())
}

struct Ctx<'a> {
    what: &'a What,
    /// Type of the new form, if known.
    to_type: Option<Sig>,
    hits: Vec<(&'static str, String, String)>,
    skipped: Vec<String>,
}

fn num(x: f64) -> String {
    format!("{x}")
}

fn walk(d: &ValueDef, v: &mut Value, outer: &'static str, c: &mut Ctx) {
    let name = if d.name().is_empty() { outer } else { d.name() };
    match (d, v) {
        (ValueDef::Int(i), Value::Int(x)) => match (c.what, &i.format) {
            (What::Form { from, to }, IntFormat::FormId(types)) if *x as u32 == from.0 => {
                if accepts(types, c.to_type) {
                    c.hits.push((name, from.to_string(), to.to_string()));
                    *x = i64::from(to.0);
                } else {
                    c.skipped.push(tr!("field '{name}' does not accept a form of type {}",
                        "поле «{name}» не принимает форму типа {}", c.to_type.unwrap()));
                }
            }
            (What::Number { field, op }, f) if field.eq_ignore_ascii_case(name) => {
                if matches!(f, IntFormat::FormId(_) | IntFormat::Flags(_) | IntFormat::Enum(_)) {
                    return;
                }
                let n = op.apply(*x as f64).round();
                let (min, max) = match i.ty.signed() {
                    true => (-(2f64.powi(i.ty.size() as i32 * 8 - 1)), 2f64.powi(i.ty.size() as i32 * 8 - 1) - 1.0),
                    false => (0.0, 2f64.powi(i.ty.size() as i32 * 8) - 1.0),
                };
                if !n.is_finite() || n < min || n > max {
                    c.skipped.push(tr!("'{name}': {n} does not fit in the field",
                        "«{name}»: {n} не помещается в поле"));
                } else if n as i64 != *x {
                    c.hits.push((name, x.to_string(), num(n)));
                    *x = n as i64;
                }
            }
            _ => {}
        },
        (ValueDef::Float(_), Value::Float(x)) => {
            if let What::Number { field, op } = c.what
                && field.eq_ignore_ascii_case(name)
            {
                let n = op.apply(f64::from(*x)) as f32;
                if !n.is_finite() {
                    c.skipped.push(tr!("'{name}': the result is not a number", "«{name}»: результат — не число"));
                } else if n.to_bits() != x.to_bits() {
                    c.hits.push((name, x.to_string(), n.to_string()));
                    *x = n;
                }
            }
        }
        (ValueDef::String(_) | ValueDef::LString(_), Value::Str(s)) => {
            if let What::Text {
                from,
                to,
                match_case,
                whole_word,
                paths,
            } = c.what
                && (*paths || !is_path(&String::from_utf8_lossy(s)))
                && let Some(n) = replace_text(s, from, to, *match_case, *whole_word)
            {
                let show = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                c.hits.push((name, show(s), show(&n)));
                *s = n;
            }
        }
        (ValueDef::Struct(d), Value::Struct(f)) => {
            for (d, v) in d.fields.iter().zip(f) {
                walk(d, v, name, c);
            }
        }
        (ValueDef::Array(d), Value::Array(a)) => a.iter_mut().for_each(|v| walk(d.element, v, name, c)),
        (ValueDef::Union(d), Value::Union(i, v)) => {
            if let Some(d) = d.variants.get(*i as usize) {
                walk(d, v, name, c);
            }
        }
        _ => {}
    }
}

/// Name of the member the subrecord belongs to (for a readable list).
fn member(v: &RecordValue, path: &[u16]) -> &'static str {
    path.first()
        .and_then(|i| v.def.members.get(*i as usize))
        .map_or("", MemberDef::name)
}

fn edit(r: &Record, localized: bool, what: &What, f: &Filter, to_type: Option<Sig>, out: &mut Report) -> Result<Option<Record>> {
    let Some(mut v) = openck_model::decode(r, localized)? else {
        return Ok(None);
    };
    let base_only = match what {
        What::Base { .. } => {
            if !matches!(&r.sig().0, b"REFR" | b"ACHR") {
                return Ok(None);
            }
            true
        }
        _ => false,
    };
    let form = match what {
        What::Base { from, to } => Some(What::Form { from: *from, to: *to }),
        _ => None,
    };
    let names: Vec<&'static str> = v.items.iter().map(|i| i.path().map_or("", |p| member(&v, p))).collect();
    let def = v.def;
    let from = match what {
        What::Form { from, .. } | What::Base { from, .. } => Some(from.0),
        _ => None,
    };
    let start = out.hits.len();
    for (item, outer) in v.items.iter_mut().zip(names) {
        match item {
            Item::Sub { path, value } => {
                let Some(sd) = sub_def(def, path) else { continue };
                let sub = Sig(sd.sig);
                if sub.0 == *b"EDID" && !f.subs.contains(&sub)
                    || base_only && sub.0 != *b"NAME"
                    || !f.subs.is_empty() && !f.subs.contains(&sub)
                {
                    continue;
                }
                let mut c = Ctx {
                    what: form.as_ref().unwrap_or(what),
                    to_type,
                    hits: Vec::new(),
                    skipped: Vec::new(),
                };
                walk(&sd.value, value, if sd.name.is_empty() { outer } else { sd.name }, &mut c);
                out.hits.extend(c.hits.into_iter().map(|(field, old, new)| Hit {
                    form: r.form_id(),
                    sig: r.sig(),
                    edid: edid_of(r),
                    sub,
                    field,
                    old,
                    new,
                }));
                out.skipped.extend(c.skipped.into_iter().map(|why| Skipped {
                    form: r.form_id(),
                    sig: r.sig(),
                    why,
                }));
            }
            Item::Raw { field, .. } | Item::Unknown(field) => {
                // Raw bytes cannot be replaced blindly, but it has to be reported.
                if let Some(x) = from
                    && field.data.windows(4).any(|w| w == x.to_le_bytes())
                {
                    out.skipped.push(Skipped {
                        form: r.form_id(),
                        sig: r.sig(),
                        why: tr!("subrecord {} is not decoded by the schema, but the form number is in it",
                            "подзапись {} не разобрана по схеме, а номер в ней есть", field.sig),
                    });
                }
            }
        }
    }
    if out.hits.len() == start {
        return Ok(None);
    }
    let mut n = r.clone();
    v.write_to(&mut n)?;
    Ok(Some(n))
}

fn run(plugin: &Plugin, what: &What, f: &Filter, to_type: Option<Sig>) -> Result<(Report, Vec<Record>)> {
    if matches!(what, What::Text { .. }) && plugin.flags().has(RecordFlags::LOCALIZED) {
        // Texts are in the string tables: that is openck-translate.
        return Err(Error::Query(pick("the text of a localized plugin is in its string tables",
            "текст локализованного плагина лежит в таблицах строк").into()));
    }
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let needle = match what {
        What::Form { from, .. } | What::Base { from, .. } => Some(from.0.to_le_bytes()),
        _ => None,
    };
    let want = f.edid.to_lowercase();
    let mut out = Report::default();
    let mut new = Vec::new();
    let mut err = None;
    plugin.visit(|groups, r| {
        if err.is_some()
            || !f.types.is_empty() && !f.types.contains(&r.sig())
            || !f.forms.is_empty() && !f.forms.contains(&r.form_id())
        {
            return;
        }
        if !f.cells.is_empty() {
            let inside = groups
                .iter()
                .any(|g| g.group_type == GroupType::CellChildren && f.cells.contains(&g.label_form_id()));
            if !inside && !f.cells.contains(&r.form_id()) {
                return;
            }
        }
        if let Some(x) = needle
            && !r.decompressed().is_ok_and(|b| b.windows(4).any(|w| w == x))
        {
            return;
        }
        if !want.is_empty() && !edid_of(r).to_lowercase().contains(&want) {
            return;
        }
        match edit(r, localized, what, f, to_type, &mut out) {
            Ok(Some(n)) => new.push(n),
            Ok(None) => {}
            Err(e) => err = Some(e),
        }
    });
    err.map_or(Ok((out, new)), Err)
}

/// What would be replaced. The plugin is not changed.
pub fn preview(plugin: &Plugin, what: &What, f: &Filter, to_type: Option<Sig>) -> Result<Report> {
    Ok(run(plugin, what, f, to_type)?.0)
}

/// Replace in one history step. `to_type` is the type of the new form: fields that do not accept it are skipped.
pub fn replace(plugin: &mut Plugin, h: &mut History, what: &What, f: &Filter, to_type: Option<Sig>) -> Result<Report> {
    let (out, new) = run(plugin, what, f, to_type)?;
    step(plugin, h, pick("Replace", "Замена"), |plugin, h| {
        for n in new {
            let id = n.form_id();
            h.replace(plugin, id, n)?;
        }
        Ok(())
    })?;
    Ok(out)
}
