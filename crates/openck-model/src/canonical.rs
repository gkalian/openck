//! The canonical form of a record for comparison "in substance", as in xEdit: subrecords in schema order,
//! unused bytes (`wbUnused`) and the values xEdit ignores (`cpIgnore`) zeroed, elements of sorted arrays (`wbArrayS`,
//! `wbRArrayS`) ordered.
//! ITM search needs it: the CK writes anything into unused bytes and reorders such arrays on
//! every save (docs/ck/ck-overview.md#что-ck-делает-при-сохранении).

use openck_defs::{MemberDef, ValueDef};

use crate::{Context, Item, RecordValue, Value, encode_value};

impl RecordValue {
    /// A canonical copy (for comparison, not for writing to a file).
    pub fn canonical(&self) -> RecordValue {
        let mut v = self.clone();
        let def = v.def;
        let ctx = v.ctx;
        for it in &mut v.items {
            if let Item::Sub { path, value } = it
                && let Some(sd) = crate::sub_def(def, path)
            {
                canon(&sd.value, value, &ctx);
            }
        }
        // Subrecord order by schema, not by file: the CK reorders them, xEdit matches them by
        // definition. Subrecords outside the schema go at the end, in their original order.
        v.items
            .sort_by(|a, b| match (a.path(), b.path()) {
                (Some(x), Some(y)) => x.cmp(y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            });
        // Top-level sorted member arrays (`wbRArrayS`): the elements are groups of subrecords with the
        // path [member, index, …]. The groups are sorted by their bytes and renumbered.
        for (m, member) in def.members.iter().enumerate() {
            let MemberDef::Array(a) = member else {
                continue;
            };
            if !a.sorted {
                continue;
            }
            let m = m as u16;
            let Some(start) = v
                .items
                .iter()
                .position(|it| it.path().is_some_and(|p| p.first() == Some(&m)))
            else {
                continue;
            };
            let end = start
                + v.items[start..]
                    .iter()
                    .take_while(|it| it.path().is_some_and(|p| p.first() == Some(&m)))
                    .count();
            let mut groups: Vec<(Vec<u8>, Vec<Item>)> = Vec::new();
            for it in v.items.drain(start..end) {
                let idx = it.path().and_then(|p| p.get(1)).copied();
                let new_group = match (groups.last(), idx) {
                    (Some((_, g)), Some(i)) => {
                        g[0].path().and_then(|p| p.get(1)).copied() != Some(i)
                    }
                    _ => true,
                };
                if new_group {
                    groups.push((Vec::new(), Vec::new()));
                }
                groups.last_mut().unwrap().1.push(it);
            }
            for (key, g) in &mut groups {
                for it in g.iter() {
                    key.extend_from_slice(&item_bytes(def, it, &ctx));
                }
            }
            groups.sort_by(|a, b| a.0.cmp(&b.0));
            let mut flat = Vec::new();
            for (n, (_, g)) in groups.into_iter().enumerate() {
                for mut it in g {
                    if let Item::Sub { path, .. } | Item::Raw { path, .. } = &mut it
                        && path.len() > 1
                    {
                        path[1] = n as u16;
                    }
                    flat.push(it);
                }
            }
            v.items.splice(start..start, flat);
        }
        v
    }
}

fn item_bytes(def: &'static openck_defs::RecordDef, it: &Item, ctx: &Context) -> Vec<u8> {
    match it {
        Item::Sub { path, value } => {
            let mut out = Vec::new();
            if let Some(sd) = crate::sub_def(def, path) {
                out.extend_from_slice(&sd.sig);
                let _ = encode_value(&sd.value, value, ctx, &mut out);
            }
            out
        }
        Item::Raw { field, .. } | Item::Unknown(field) => {
            let mut out = field.sig.0.to_vec();
            out.extend_from_slice(&field.data);
            out
        }
    }
}

fn canon(def: &ValueDef, v: &mut Value, ctx: &Context) {
    match (def, v) {
        (ValueDef::Bytes(d), Value::Bytes(b)) if d.unused || d.ignored => b.iter_mut().for_each(|x| *x = 0),
        // What xEdit does not compare (`cpIgnore`): leftovers and counters the CK keeps itself.
        (ValueDef::Int(d), Value::Int(x)) if d.ignored => *x = 0,
        (ValueDef::Float(d), Value::Float(x)) if d.ignored => *x = 0.0,
        (ValueDef::String(d), Value::Str(x)) if d.ignored => x.clear(),
        (ValueDef::Struct(d), Value::Struct(vs)) => {
            for (fd, x) in d.fields.iter().zip(vs.iter_mut()) {
                canon(fd, x, ctx);
            }
        }
        (ValueDef::Array(d), Value::Array(vs)) => {
            for x in vs.iter_mut() {
                canon(d.element, x, ctx);
            }
            if d.sorted {
                let mut keyed: Vec<(Vec<u8>, Value)> = vs
                    .drain(..)
                    .map(|x| {
                        let mut k = Vec::new();
                        let _ = encode_value(d.element, &x, ctx, &mut k);
                        (k, x)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.cmp(&b.0));
                vs.extend(keyed.into_iter().map(|(_, x)| x));
            }
        }
        (ValueDef::Union(d), Value::Union(i, x)) => {
            if let Some(vd) = d.variants.get(*i as usize) {
                canon(vd, x, ctx);
            }
        }
        _ => {}
    }
}
