//! Record → list of subrecords, each a list of `key = value` "leaves" with names from the xEdit schema.
//! The comparison works on these lists, so a difference shows as "[DATA] Value: 10 → 12" rather than as bytes.

use openck_esp::{Field, Record, RecordFlags, Sig};
use openck_lang::{pick, tr};
use openck_model::defs::{IntFormat, MemberDef, RecordDef, ValueDef};
use openck_model::{FormLookup, Item, Options, Value, decode_opts};

/// A leaf value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Val {
    Text(String),
    /// Bytes (a subrecord outside the schema or a field without structure).
    Bytes(Vec<u8>),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Leaf {
    pub key: String,
    pub val: Val,
}

/// A subrecord as leaves.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SubText {
    pub sig: Sig,
    pub leaves: Vec<Leaf>,
}

/// How to show FormIDs: by the file's master names (master `i` is `masters[i]`, own is `*`). This way references
/// are compared in substance even if the files have a different master list or order.
pub struct Forms<'a> {
    pub masters: &'a [String],
}

impl Forms<'_> {
    pub fn show(&self, id: u32) -> String {
        if id == 0 {
            return "NULL".into();
        }
        let i = (id >> 24) as usize;
        let o = id & 0x00FF_FFFF;
        match self.masters.get(i) {
            Some(m) => format!("{m}:{o:06X}"),
            None if i == self.masters.len() => format!("*:{o:06X}"),
            None => format!("?{id:08X}"),
        }
    }
}

/// Parse a record into leaves. A type outside the schema and broken subrecords give bytes.
pub fn record_subs(
    rec: &Record,
    localized: bool,
    lookup: Option<FormLookup>,
    forms: &Forms,
) -> Vec<SubText> {
    let opts = Options { localized, lookup };
    let decoded = decode_opts(rec, &opts).ok().flatten();
    let Some(v) = decoded else {
        return rec
            .fields()
            .unwrap_or_default()
            .iter()
            .map(|f| raw_sub(f, pick("outside the schema", "вне схемы")))
            .collect();
    };
    v.items
        .iter()
        .map(|it| match it {
            Item::Sub { path, value } => {
                let (label, vdef) = member_label(v.def, path);
                let mut leaves = Vec::new();
                match vdef {
                    Some(vd) => {
                        // A subrecord and its value usually share a name ("Editor ID" / "Editor ID").
                        let start = if vd.name() == label_tail(&label) {
                            label.clone()
                        } else {
                            join(&label, vd.name())
                        };
                        flatten(vd, value, start, forms, &mut leaves);
                    }
                    None => leaves.push(Leaf {
                        key: label,
                        val: Val::Text(format!("{value:?}")),
                    }),
                }
                SubText {
                    sig: sub_sig(v.def, path).unwrap_or(Sig(*b"????")),
                    leaves,
                }
            }
            Item::Raw {
                path,
                field,
                reason,
            } => {
                let (label, _) = member_label(v.def, path);
                raw_sub(field, &tr!("{label} (as bytes: {reason:?})", "{label} (байтами: {reason:?})"))
            }
            Item::Unknown(field) => raw_sub(field, pick("outside the schema", "вне схемы")),
        })
        .collect()
}

/// The record's Editor ID, if any.
pub fn editor_id(rec: &Record) -> Option<String> {
    let fields = rec.fields().ok()?;
    let f = fields.iter().find(|f| f.sig == Sig(*b"EDID"))?;
    let b = f.data.strip_suffix(&[0]).unwrap_or(&f.data);
    Some(text(b))
}

/// Names of header flags that differ: `+Name` only in B, `-Name` only in A.
pub fn flag_changes(def: Option<&RecordDef>, a: RecordFlags, b: RecordFlags) -> Vec<String> {
    let mut out = Vec::new();
    for bit in 0..32u8 {
        let (x, y) = (a.0 >> bit & 1, b.0 >> bit & 1);
        if x == y {
            continue;
        }
        let name = def
            .and_then(|d| d.flags)
            .and_then(|f| f.name_of(bit))
            .map(str::to_string)
            .or_else(|| (bit == 18).then(|| "Compressed".to_string()))
            .unwrap_or_else(|| tr!("bit {bit}", "бит {bit}"));
        out.push(format!("{}{name}", if y == 1 { '+' } else { '-' }));
    }
    out
}

fn raw_sub(f: &Field, label: &str) -> SubText {
    SubText {
        sig: f.sig,
        leaves: vec![Leaf {
            key: label.to_string(),
            val: Val::Bytes(f.data.to_vec()),
        }],
    }
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else if b.is_empty() {
        a.to_string()
    } else {
        format!("{a} \\ {b}")
    }
}

fn label_tail(label: &str) -> &str {
    label.rsplit(" \\ ").next().unwrap_or(label)
}

/// Member names along the path, and the definition of the subrecord's value.
fn member_label(def: &'static RecordDef, path: &[u16]) -> (String, Option<&'static ValueDef>) {
    let mut label = String::new();
    let Some((&first, mut rest)) = path.split_first() else {
        return (label, None);
    };
    let Some(mut m) = def.members.get(first as usize) else {
        return (label, None);
    };
    loop {
        match m {
            MemberDef::Sub(sd) => {
                if label_tail(&label) != sd.name {
                    label = join(&label, sd.name);
                }
                return (label, rest.is_empty().then_some(&sd.value));
            }
            MemberDef::Struct(s) => {
                label = join(&label, s.name);
                let Some((&i, r)) = rest.split_first() else {
                    return (label, None);
                };
                let Some(n) = s.members.get(i as usize) else {
                    return (label, None);
                };
                m = n;
                rest = r;
            }
            MemberDef::Union(u) => {
                let Some((&i, r)) = rest.split_first() else {
                    return (label, None);
                };
                let Some(n) = u.members.get(i as usize) else {
                    return (label, None);
                };
                m = n;
                rest = r;
            }
            MemberDef::Array(a) => {
                let Some((&i, r)) = rest.split_first() else {
                    return (label, None);
                };
                label = format!("{} [{i}]", join(&label, a.name));
                m = a.element;
                rest = r;
            }
        }
    }
}

fn sub_sig(def: &'static RecordDef, path: &[u16]) -> Option<Sig> {
    openck_model::sub_def(def, path).map(|sd| Sig(sd.sig))
}

fn flatten(def: &ValueDef, v: &Value, key: String, forms: &Forms, out: &mut Vec<Leaf>) {
    let mut leaf = |val: Val| {
        out.push(Leaf {
            key: key.clone(),
            val,
        })
    };
    match (def, v) {
        (ValueDef::Struct(d), Value::Struct(vs)) => {
            for (fd, x) in d.fields.iter().zip(vs) {
                flatten(fd, x, join(&key, fd.name()), forms, out);
            }
        }
        (ValueDef::Array(d), Value::Array(vs)) => {
            if vs.is_empty() {
                leaf(Val::Text("[]".into()));
            }
            for (i, x) in vs.iter().enumerate() {
                flatten(d.element, x, format!("{key} [{i}]"), forms, out);
            }
        }
        (ValueDef::Union(d), Value::Union(i, x)) => match d.variants.get(*i as usize) {
            Some(vd) => flatten(vd, x, key, forms, out),
            None => leaf(Val::Text(format!("{x:?}"))),
        },
        (ValueDef::Int(d), Value::Int(n)) => leaf(Val::Text(match d.format {
            IntFormat::Plain => n.to_string(),
            IntFormat::Enum(e) => match e.name_of(*n) {
                Some(name) => format!("{name} ({n})"),
                None => n.to_string(),
            },
            IntFormat::Flags(f) => {
                let names: Vec<String> = (0..64u8)
                    .filter(|b| (*n as u64) >> b & 1 == 1)
                    .map(|b| {
                        f.name_of(b)
                            .map(str::to_string)
                            .unwrap_or_else(|| tr!("bit {b}", "бит {b}"))
                    })
                    .collect();
                format!("0x{:X} ({})", *n as u64, names.join(", "))
            }
            IntFormat::FormId(_) => forms.show(*n as u32),
        })),
        (_, Value::Float(f)) => leaf(Val::Text(if f.is_finite() {
            format!("{f}")
        } else {
            format!("{f} (0x{:08X})", f.to_bits())
        })),
        (_, Value::Str(b)) => leaf(Val::Text(format!("\"{}\"", text(b)))),
        (_, Value::LStringId(id)) => leaf(Val::Text(format!("lstring {id:08X}"))),
        (_, Value::Bytes(b)) => leaf(Val::Bytes(b.clone())),
        (_, Value::Empty) => leaf(Val::Text(pick("(present)", "(есть)").into())),
        (_, x) => leaf(Val::Text(format!("{x:?}"))),
    }
}

/// A plugin string: UTF-8 if it is, otherwise cp1251 (Russian mods) with Latin-1 for the rest.
pub fn text(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_string();
    }
    b.iter()
        .map(|&c| match c {
            0xC0..=0xFF => char::from_u32(0x410 + (c as u32 - 0xC0)).unwrap(),
            0xA8 => 'Ё',
            0xB8 => 'ё',
            _ => c as char,
        })
        .collect()
}
