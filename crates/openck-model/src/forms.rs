//! FormID fields inside a parsed record: walking the values by schema. Needed by Use Report, reference checks,
//! cleaning and the ESL converter (renumbering).

use openck_defs::{IntFormat, ValueDef};

use crate::{Item, RecordValue, Value, sub_def};

/// A form reference inside a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormRef {
    /// Subrecord index in [`RecordValue::items`].
    pub item: usize,
    /// Subrecord signature.
    pub sig: [u8; 4],
    /// FormID as in the file (local, the top byte is the master index).
    pub id: u32,
}

impl RecordValue {
    /// All non-zero FormIDs in parsed subrecords, in order. Subrecords left as bytes
    /// ([`Item::Raw`], [`Item::Unknown`]) are not examined; [`RecordValue::raw_count`] gives their number.
    pub fn form_refs(&self) -> Vec<FormRef> {
        let mut out = Vec::new();
        for (item, it) in self.items.iter().enumerate() {
            let Item::Sub { path, value } = it else {
                continue;
            };
            let Some(sd) = sub_def(self.def, path) else {
                continue;
            };
            walk(&sd.value, value, &mut |id| {
                out.push(FormRef {
                    item,
                    sig: sd.sig,
                    id,
                })
            });
        }
        out
    }

    /// Change FormIDs in place: `f(id)` returns the new value (or the same one). Needed for renumbering
    /// (ESL, merging). Zeros are not passed.
    pub fn map_form_ids(&mut self, mut f: impl FnMut(u32) -> u32) {
        let def = self.def;
        for it in &mut self.items {
            let Item::Sub { path, value } = it else {
                continue;
            };
            let Some(sd) = sub_def(def, path) else {
                continue;
            };
            walk_mut(&sd.value, value, &mut f);
        }
    }

    /// How many subrecords were not parsed into values (references in them are not visible).
    pub fn raw_count(&self) -> usize {
        self.items
            .iter()
            .filter(|it| !matches!(it, Item::Sub { .. }))
            .count()
    }
}

fn is_form(d: &ValueDef) -> bool {
    matches!(d, ValueDef::Int(i) if matches!(i.format, IntFormat::FormId(_)))
}

fn walk(def: &ValueDef, v: &Value, f: &mut impl FnMut(u32)) {
    match (def, v) {
        (d, Value::Int(n)) if is_form(d) => {
            if *n != 0 {
                f(*n as u32)
            }
        }
        (ValueDef::Struct(d), Value::Struct(vs)) => {
            for (fd, x) in d.fields.iter().zip(vs) {
                walk(fd, x, f);
            }
        }
        (ValueDef::Array(d), Value::Array(vs)) => {
            for x in vs {
                walk(d.element, x, f);
            }
        }
        (ValueDef::Union(d), Value::Union(i, x)) => {
            if let Some(vd) = d.variants.get(*i as usize) {
                walk(vd, x, f);
            }
        }
        _ => {}
    }
}

fn walk_mut(def: &ValueDef, v: &mut Value, f: &mut impl FnMut(u32) -> u32) {
    match (def, v) {
        (d, Value::Int(n)) if is_form(d) => {
            if *n != 0 {
                *n = f(*n as u32) as i64;
            }
        }
        (ValueDef::Struct(d), Value::Struct(vs)) => {
            for (fd, x) in d.fields.iter().zip(vs) {
                walk_mut(fd, x, f);
            }
        }
        (ValueDef::Array(d), Value::Array(vs)) => {
            for x in vs {
                walk_mut(d.element, x, f);
            }
        }
        (ValueDef::Union(d), Value::Union(i, x)) => {
            if let Some(vd) = d.variants.get(*i as usize) {
                walk_mut(vd, x, f);
            }
        }
        _ => {}
    }
}
