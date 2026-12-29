//! The record model on the `openck-defs` schema (docs/decisions/0012-record-model-xedit.md).
//!
//! A record is parsed into a [`RecordValue`]: a flat list of subrecords in their original order. Each one is
//! a value by schema ([`Item::Sub`]), the bytes of a known subrecord that did not parse exactly
//! ([`Item::Raw`], with a reason), or a subrecord outside the schema ([`Item::Unknown`]). A subrecord's place in the
//! tree
//! of schema members is a [`Path`]. The lossless invariant (ADR-0006): a subrecord becomes a value only
//! if encoding the value gives exactly the original bytes, so `RecordValue::fields()` of an untouched
//! record is always the original subrecords.

mod callbacks;
mod canonical;
mod edit;
mod forms;
mod value;

use openck_defs::{MemberDef, RecordDef, SubRecordDef};
use openck_esp::{Field, Record, Sig};

pub use callbacks::FormLookup;
use callbacks::Rec;
pub use edit::{Addable, align, is_element, member_at, value_array_resizable, zero_value};
pub use forms::FormRef;
pub use openck_defs as defs;
use openck_lang::tr;
pub use value::{RawReason, Value, decode_value, encode_value};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error("{}", tr!("record {record} has no member '{member}'", "в записи {record} нет члена «{member}»"))]
    NoMember {
        record: &'static str,
        member: String,
    },
    #[error("{}", tr!("in record {record} the path {path:?} does not lead to a subrecord",
        "в записи {record} путь {path:?} не ведёт к подзаписи"))]
    BadPath { record: &'static str, path: Path },
    #[error("{}", tr!("'{field}': value {value:?} does not fit the schema: {expected}",
        "«{field}»: значение {value:?} не подходит к схеме: {expected}"))]
    BadValue {
        field: &'static str,
        value: Value,
        expected: &'static str,
    },
    #[error("{}", tr!("in record {record} the counter '{path}' is not in a neighbouring subrecord: the number of elements cannot be changed here",
        "в записи {record} счётчик «{path}» лежит не в подзаписи-соседе — число элементов здесь не меняется"))]
    Counter { record: &'static str, path: &'static str },
    #[error("{}", tr!("'{name}' is required in record {record} and cannot be removed",
        "«{name}» обязательна в записи {record} — её не удалить"))]
    Required { record: &'static str, name: &'static str },
}

pub type Result<T> = std::result::Result<T, Error>;

/// A subrecord's place in the member tree: the member index in the list, for an array the element index, then
/// the path inside the element. For example, `[5, 2, 0]` is member 5 (an array), its element 2, member 0 of the
/// element.
pub type Path = Vec<u16>;

/// What parsing needs besides the subrecord bytes.
#[derive(Clone, Copy, Debug)]
pub struct Context {
    /// The plugin is localized (TES4 flag 0x80): an lstring is a u32 string ID.
    pub localized: bool,
    /// The record's form version (from the header).
    pub form_version: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A subrecord parsed by schema.
    Sub { path: Path, value: Value },
    /// A subrecord of a known member that did not parse byte for byte: kept as is.
    Raw {
        path: Path,
        field: Field,
        reason: RawReason,
    },
    /// A subrecord that is not in the schema: kept as is in its place.
    Unknown(Field),
}

impl Item {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Item::Sub { path, .. } | Item::Raw { path, .. } => Some(path),
            Item::Unknown(_) => None,
        }
    }
}

/// A parsed record.
#[derive(Clone, Debug)]
pub struct RecordValue {
    pub def: &'static RecordDef,
    pub ctx: Context,
    pub items: Vec<Item>,
}

/// What parsing needs from the plugin.
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    /// The plugin is localized (TES4 flag 0x80).
    pub localized: bool,
    /// Record type by FormID of this plugin. Without it, subrecords whose parsing depends on the type
    /// of a linked record (COED) stay as bytes with the reason [`RawReason::NoFormLookup`].
    pub lookup: Option<FormLookup<'a>>,
}

/// Parse a record by the generated schema; `None` if the type is not in the schema.
pub fn decode(rec: &Record, localized: bool) -> Result<Option<RecordValue>> {
    decode_opts(
        rec,
        &Options {
            localized,
            lookup: None,
        },
    )
}

/// Parse a record with FormID lookup and the rest from [`Options`].
pub fn decode_opts(rec: &Record, opts: &Options) -> Result<Option<RecordValue>> {
    match openck_defs::record(rec.sig().0) {
        Some(def) => Ok(Some(decode_with(rec, def, opts)?)),
        None => Ok(None),
    }
}

/// Parse a record by a given definition.
pub fn decode_with(rec: &Record, def: &'static RecordDef, opts: &Options) -> Result<RecordValue> {
    let fields = rec.fields()?;
    let ctx = Context {
        localized: opts.localized,
        form_version: rec.header.form_version,
    };
    let mut m = Matcher {
        fields: &fields,
        pos: 0,
        ctx,
        def,
        lookup: opts.lookup,
        out: Vec::with_capacity(fields.len()),
    };
    m.top(def.members);
    Ok(RecordValue {
        def,
        ctx,
        items: m.out,
    })
}

/// Matching subrecords to the member tree. Members are tried in schema order; a subrecord
/// that fits only an already passed member closes the current group (at the top level it is
/// looked up from the start, as in xEdit: subrecords out of place are still recognized).
struct Matcher<'a> {
    fields: &'a [Field],
    pos: usize,
    ctx: Context,
    def: &'static RecordDef,
    lookup: Option<FormLookup<'a>>,
    out: Vec<Item>,
}

impl<'a> Matcher<'a> {
    fn rec<'b>(&'b self, path: &'b [u16]) -> Rec<'b> {
        Rec {
            ctx: self.ctx,
            def: self.def,
            items: &self.out,
            path,
            lookup: self.lookup,
        }
    }

    fn sig(&self) -> Option<[u8; 4]> {
        self.fields.get(self.pos).map(|f| f.sig.0)
    }

    fn top(&mut self, members: &'static [MemberDef]) {
        let mut cursor = 0;
        while let Some(sig) = self.sig() {
            let found = (cursor..members.len())
                .find(|&j| members[j].accepts(sig))
                .or_else(|| (0..cursor).find(|&j| members[j].accepts(sig)));
            match found {
                Some(j) => {
                    self.member(&members[j], vec![j as u16]);
                    cursor = j + 1;
                }
                None => {
                    self.out.push(Item::Unknown(self.fields[self.pos].clone()));
                    self.pos += 1;
                }
            }
        }
    }

    /// A single subrecord skipped by a group (`aSkipSigs`) becomes a top-level member.
    fn top_one(&mut self, sig: [u8; 4]) {
        let members = self.def.members;
        match members.iter().position(|m| m.accepts(sig)) {
            Some(j) => self.member(&members[j], vec![j as u16]),
            None => {
                self.out.push(Item::Unknown(self.fields[self.pos].clone()));
                self.pos += 1;
            }
        }
    }

    /// A group (`wbRStruct`): members in order (or in any order if `any_order`), each once.
    fn group(
        &mut self,
        members: &'static [MemberDef],
        any_order: bool,
        skip: &[[u8; 4]],
        prefix: &Path,
    ) {
        let mut cursor = 0;
        let mut used = vec![false; members.len()];
        while let Some(sig) = self.sig() {
            let found = if any_order {
                (0..members.len()).find(|&j| !used[j] && members[j].accepts(sig))
            } else {
                (cursor..members.len()).find(|&j| members[j].accepts(sig))
            };
            let Some(j) = found else {
                if skip.contains(&sig) && !members.iter().any(|m| m.accepts(sig)) {
                    self.top_one(sig);
                    continue;
                }
                return;
            };
            used[j] = true;
            let mut p = prefix.clone();
            p.push(j as u16);
            self.member(&members[j], p);
            cursor = j + 1;
        }
    }

    /// An element of a top-level list would start in its middle with a subrecord that a member after the list has too:
    /// it is that member. `PNAM` after the last action of a scene is its quest, not one more action.
    fn is_next_member(&self, element: &MemberDef, sig: [u8; 4], list: &[u16]) -> bool {
        let MemberDef::Struct(s) = element else { return false };
        let [at] = list else { return false };
        !s.members[0].accepts(sig) && self.def.members[*at as usize + 1..].iter().any(|m| m.accepts(sig))
    }

    fn member(&mut self, m: &'static MemberDef, path: Path) {
        match m {
            MemberDef::Sub(sd) => {
                let f = &self.fields[self.pos];
                self.pos += 1;
                let item = match value::decode_exact(&sd.value, &f.data, &self.rec(&path)) {
                    Ok(value) => Item::Sub { path, value },
                    Err(reason) => Item::Raw {
                        path,
                        field: f.clone(),
                        reason,
                    },
                };
                self.out.push(item);
            }
            MemberDef::Struct(s) => self.group(s.members, s.any_order, s.skip, &path),
            MemberDef::Array(a) => {
                let mut k = 0u16;
                while let Some(sig) = self.sig() {
                    if !a.element.accepts(sig) || self.is_next_member(a.element, sig, &path) {
                        break;
                    }
                    let mut p = path.clone();
                    p.push(k);
                    let before = self.pos;
                    self.member(a.element, p);
                    debug_assert!(self.pos > before);
                    k += 1;
                }
            }
            MemberDef::Union(u) => {
                let sig = self.sig().unwrap();
                let cands: Vec<usize> = (0..u.members.len())
                    .filter(|&j| u.members[j].accepts(sig))
                    .collect();
                let j = match (cands.as_slice(), u.decider) {
                    ([one], _) => *one,
                    (_, Some(d)) => match callbacks::member_union(
                        d,
                        &self.rec(&path),
                        self.fields[self.pos].data.len(),
                    ) {
                        Some(j) if cands.contains(&j) => j,
                        _ => cands[0],
                    },
                    _ => cands[0],
                };
                let mut p = path;
                p.push(j as u16);
                self.member(&u.members[j], p);
            }
        }
    }
}

/// A subrecord by path in the member tree.
pub fn sub_def(def: &'static RecordDef, path: &[u16]) -> Option<&'static SubRecordDef> {
    let (&first, mut rest) = path.split_first()?;
    let mut m = def.members.get(first as usize)?;
    loop {
        match m {
            MemberDef::Sub(sd) => return rest.is_empty().then_some(sd),
            MemberDef::Struct(s) => {
                let (&i, r) = rest.split_first()?;
                m = s.members.get(i as usize)?;
                rest = r;
            }
            MemberDef::Union(u) => {
                let (&i, r) = rest.split_first()?;
                m = u.members.get(i as usize)?;
                rest = r;
            }
            MemberDef::Array(a) => {
                let (_, r) = rest.split_first()?;
                m = a.element;
                rest = r;
            }
        }
    }
}

impl RecordValue {
    /// Subrecords to write back: values are encoded, bytes stay as they were.
    pub fn fields(&self) -> Result<Vec<Field>> {
        let mut out = Vec::with_capacity(self.items.len());
        for it in &self.items {
            out.push(match it {
                Item::Sub { path, value } => {
                    let sd = sub_def(self.def, path).ok_or_else(|| Error::BadPath {
                        record: self.def.name,
                        path: path.clone(),
                    })?;
                    let mut data = Vec::new();
                    encode_value(&sd.value, value, &self.ctx, &mut data)?;
                    Field::new(Sig(sd.sig), data)
                }
                Item::Raw { field, .. } | Item::Unknown(field) => field.clone(),
            });
        }
        Ok(out)
    }

    /// Write into `rec` only if the subrecords changed (otherwise the record stays as its original
    /// bytes). Returns whether there was a change.
    pub fn write_to(&self, rec: &mut Record) -> Result<bool> {
        let fields = self.fields()?;
        if fields == rec.fields()? {
            return Ok(false);
        }
        rec.set_fields(fields);
        Ok(true)
    }

    /// Path to a top-level subrecord member by schema name.
    pub fn path_of(&self, name: &str) -> Result<Path> {
        self.def
            .members
            .iter()
            .position(|m| matches!(m, MemberDef::Sub(_)) && m.name() == name)
            .map(|i| vec![i as u16])
            .ok_or_else(|| Error::NoMember {
                record: self.def.name,
                member: name.to_string(),
            })
    }

    /// The value at a path (first occurrence); `None` means no such subrecord or it is bytes.
    pub fn get_path(&self, path: &[u16]) -> Option<&Value> {
        self.items.iter().find_map(|it| match it {
            Item::Sub { path: p, value } if p == path => Some(value),
            _ => None,
        })
    }

    /// Read bytes as the value of the subrecord at a path: what kind of value it is may depend on the subrecords
    /// around it (`DATA` of a perk entry on the type in `PRKE`).
    pub fn decode_at(&self, path: &[u16], data: &[u8]) -> std::result::Result<Value, RawReason> {
        let sd = sub_def(self.def, path).ok_or(RawReason::Mismatch)?;
        let rec = Rec { ctx: self.ctx, def: self.def, items: &self.items, path, lookup: None };
        value::decode_start(&sd.value, data, &rec).or_else(|_| decode_value(&sd.value, &mut &data[..], &self.ctx))
    }

    /// The value of a top-level subrecord by name.
    pub fn get(&self, name: &str) -> Result<Option<&Value>> {
        let p = self.path_of(name)?;
        Ok(self.get_path(&p))
    }

    /// Set a value at a path. An existing subrecord is replaced in place; a new one goes before the first
    /// subrecord whose schema path comes later.
    pub fn set_path(&mut self, path: &[u16], value: Value) -> Result<()> {
        let sd = sub_def(self.def, path).ok_or_else(|| Error::BadPath {
            record: self.def.name,
            path: path.to_vec(),
        })?;
        encode_value(&sd.value, &value, &self.ctx, &mut Vec::new())?;
        let new = Item::Sub {
            path: path.to_vec(),
            value,
        };
        match self
            .items
            .iter()
            .position(|it| it.path().is_some_and(|p| p == path))
        {
            Some(i) => self.items[i] = new,
            None => {
                let at = self
                    .items
                    .iter()
                    .position(|it| it.path().is_some_and(|p| p.as_slice() > path))
                    .unwrap_or(self.items.len());
                self.items.insert(at, new);
            }
        }
        Ok(())
    }

    /// Set the value of a top-level subrecord by name.
    pub fn set(&mut self, name: &str, value: Value) -> Result<()> {
        let p = self.path_of(name)?;
        self.set_path(&p, value)
    }

    /// Remove the subrecords at a path and everything under it. Returns whether there was anything to remove.
    pub fn remove_path(&mut self, path: &[u16]) -> bool {
        let before = self.items.len();
        self.items
            .retain(|it| !it.path().is_some_and(|p| p.starts_with(path)));
        self.items.len() != before
    }

    pub fn remove(&mut self, name: &str) -> Result<bool> {
        let p = self.path_of(name)?;
        Ok(self.remove_path(&p))
    }
}

#[cfg(test)]
mod tests;
