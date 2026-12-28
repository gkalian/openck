//! Adding and removing subrecords and array elements of a [`RecordValue`], with array counters kept in step.
//!
//! What can be added comes from the schema: a member that is absent, or one more element of a repeating member
//! (`wbRArray`). A new subrecord gets the zero value ([`zero_value`]) and goes to its place in the member tree. A
//! repeating member's counter is the sibling subrecord named by `count_path` (`COCT` for `CNTO`, `LLCT` for `LVLO`,
//! `KSIZ` for the `KWDA` array): it is rewritten after each change, and removed together with the last element, as
//! the CK writes no empty list. A counter that is a field of a sibling subrecord
//! (`DATA\Counter Effect Count` of MGEF) is rewritten in place. A counter elsewhere is not followed: such arrays cannot
//! change their length here (docs/formats/forms.md#состав-записи).

use openck_defs::{ArrayCount, ArrayDef, Decider, MemberDef, RecordDef, ValueDef};

use crate::{Context, Error, Item, Path, RecordValue, Result, Value, decode_value, encode_value, sub_def};

/// The zero value: zeros, empty strings and arrays (a fixed array gets its elements). An lstring is ID 0 in a
/// localized plugin and an empty string otherwise; a union picks the variant for the form version.
pub fn zero_value(d: &ValueDef, ctx: &Context) -> Value {
    match d {
        ValueDef::Int(_) => Value::Int(0),
        ValueDef::Float(_) => Value::Float(0.0),
        ValueDef::String(s) => Value::Str(vec![0; s.size as usize]),
        ValueDef::LString(_) if ctx.localized => Value::LStringId(0),
        ValueDef::LString(_) => Value::Str(Vec::new()),
        ValueDef::Bytes(b) => Value::Bytes(vec![0; b.size as usize]),
        ValueDef::Empty(_) => Value::Empty,
        ValueDef::Struct(s) => Value::Struct(s.fields.iter().map(|f| zero_value(f, ctx)).collect()),
        ValueDef::Array(a) => Value::Array(match a.count {
            ArrayCount::Fixed(n) => (0..n).map(|_| zero_value(a.element, ctx)).collect(),
            _ => Vec::new(),
        }),
        ValueDef::Union(u) => {
            let v = ctx.form_version;
            let i = match u.decider {
                Decider::FormVersionAtLeast(min) => (v >= min) as usize,
                Decider::FormVersionIn(a, b) => (a <= v && v <= b) as usize,
                _ => 0,
            };
            Value::Union(i as u16, Box::new(u.variants.get(i).map_or(Value::Empty, |x| zero_value(x, ctx))))
        }
    }
}

/// Whether an array inside a subrecord can change its length: its count is the data length or a prefix, and its
/// counter, if any, is a sibling subrecord (only for the subrecord's own value, `top`).
pub fn value_array_resizable(d: &ArrayDef, top: bool) -> bool {
    matches!(d.count, ArrayCount::Rest | ArrayCount::Prefix(_)) && d.count_path.is_none_or(|p| top && is_sig(p))
}

fn is_sig(p: &str) -> bool {
    p.len() == 4 && !p.contains('\\')
}

/// What [`RecordValue::add`] adds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Addable {
    /// An absent member at this path (a subrecord, a group, a union variant).
    Member(Path),
    /// One more element at the end of the repeating member at this path.
    Element(Path),
}

impl Addable {
    pub fn path(&self) -> &Path {
        match self {
            Addable::Member(p) | Addable::Element(p) => p,
        }
    }
}

/// The member at a path in the member tree (an array element path gives the element member).
pub fn member_at(def: &'static RecordDef, path: &[u16]) -> Option<&'static MemberDef> {
    let (&first, mut rest) = path.split_first()?;
    let mut m = def.members.get(first as usize)?;
    while let Some((&i, r)) = rest.split_first() {
        m = match m {
            MemberDef::Sub(_) => return None,
            MemberDef::Struct(s) => s.members.get(i as usize)?,
            MemberDef::Union(u) => u.members.get(i as usize)?,
            MemberDef::Array(a) => a.element,
        };
        rest = r;
    }
    Some(m)
}

/// Whether the last index of `path` is an element of a repeating member.
pub fn is_element(def: &'static RecordDef, path: &[u16]) -> bool {
    path.len() >= 2 && matches!(member_at(def, &path[..path.len() - 1]), Some(MemberDef::Array(_)))
}

/// Subrecords a new member starts with: the first one (it opens a group for the parser) and the required ones; one
/// element of an array.
fn seed(m: &'static MemberDef, path: Path, ctx: &Context, out: &mut Vec<Item>) {
    match m {
        MemberDef::Sub(sd) => out.push(Item::Sub {
            path,
            value: zero_value(&sd.value, ctx),
        }),
        MemberDef::Struct(s) => {
            for j in (0..s.members.len()).filter(|&j| j == 0 || required(&s.members[j])) {
                if let Some(x) = s.members.get(j) {
                    let mut p = path.clone();
                    p.push(j as u16);
                    seed(x, p, ctx, out);
                }
            }
        }
        MemberDef::Union(u) => {
            if let Some(x) = u.members.first() {
                let mut p = path;
                p.push(0);
                seed(x, p, ctx, out);
            }
        }
        MemberDef::Array(a) => {
            let mut p = path;
            p.push(0);
            seed(a.element, p, ctx, out);
        }
    }
}

fn required(m: &MemberDef) -> bool {
    match m {
        MemberDef::Sub(s) => s.required,
        MemberDef::Struct(s) => s.required,
        MemberDef::Union(u) => u.required,
        MemberDef::Array(a) => a.required,
    }
}

/// The two items are the same subrecord with the same contents (the path may differ: elements get renumbered).
fn same(def: &'static RecordDef, a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Sub { path: pa, value: va }, Item::Sub { path: pb, value: vb }) => {
            va == vb && pa.len() == pb.len() && sub_def(def, pa).map(|d| d.sig) == sub_def(def, pb).map(|d| d.sig)
        }
        (Item::Raw { field: fa, .. }, Item::Raw { field: fb, .. }) => fa == fb,
        (Item::Unknown(fa), Item::Unknown(fb)) => fa == fb,
        _ => false,
    }
}

/// For each item of `new`, the index of the same item of `old` (longest common subsequence after the common start
/// and end are cut off). A middle part too big to compare is left unmatched.
pub fn align(def: &'static RecordDef, old: &[Item], new: &[Item]) -> Vec<Option<usize>> {
    let mut out = vec![None; new.len()];
    let mut start = 0;
    while start < old.len() && start < new.len() && same(def, &old[start], &new[start]) {
        out[start] = Some(start);
        start += 1;
    }
    let (mut eo, mut en) = (old.len(), new.len());
    while eo > start && en > start && same(def, &old[eo - 1], &new[en - 1]) {
        eo -= 1;
        en -= 1;
        out[en] = Some(eo);
    }
    let (a, b) = (&old[start..eo], &new[start..en]);
    if a.is_empty() || b.is_empty() || a.len() * b.len() > 4_000_000 {
        return out;
    }
    // lcs[i][j]: the common subsequence length of a[i..] and b[j..].
    let w = b.len() + 1;
    let mut lcs = vec![0u32; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * w + j] = if same(def, &a[i], &b[j]) {
                lcs[(i + 1) * w + j + 1] + 1
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if same(def, &a[i], &b[j]) {
            out[start + j] = Some(start + i);
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

impl RecordValue {
    fn present(&self, path: &[u16]) -> bool {
        self.items.iter().any(|it| it.path().is_some_and(|p| p.starts_with(path)))
    }

    /// Elements of the repeating member at `path`: one more than the largest element index.
    pub fn element_count(&self, path: &[u16]) -> usize {
        self.items
            .iter()
            .filter_map(|it| it.path().filter(|p| p.len() > path.len() && p.starts_with(path)).map(|p| p[path.len()] as usize + 1))
            .max()
            .unwrap_or(0)
    }

    /// What can be added inside `scope`: `[]` is the record's top level, an element or group path is that element or
    /// group. Groups and union variants that are present are looked into; array elements are not (they are scopes of
    /// their own), only one more element is offered.
    pub fn addable(&self, scope: &[u16]) -> Vec<Addable> {
        let mut out = Vec::new();
        if scope.is_empty() {
            for (j, m) in self.def.members.iter().enumerate() {
                self.addable_in(m, vec![j as u16], &mut out);
            }
        } else if let Some(m) = member_at(self.def, scope) {
            match m {
                MemberDef::Struct(s) => {
                    for (j, x) in s.members.iter().enumerate() {
                        let mut p = scope.to_vec();
                        p.push(j as u16);
                        self.addable_in(x, p, &mut out);
                    }
                }
                _ => self.addable_in(m, scope.to_vec(), &mut out),
            }
        }
        out
    }

    fn addable_in(&self, m: &'static MemberDef, path: Path, out: &mut Vec<Addable>) {
        match m {
            MemberDef::Sub(_) => {
                if !self.present(&path) {
                    out.push(Addable::Member(path));
                }
            }
            MemberDef::Struct(s) => {
                if !self.present(&path) {
                    out.push(Addable::Member(path));
                    return;
                }
                for (j, x) in s.members.iter().enumerate() {
                    let mut p = path.clone();
                    p.push(j as u16);
                    self.addable_in(x, p, out);
                }
            }
            MemberDef::Union(u) => {
                let chosen = (0..u.members.len()).find(|&j| {
                    let mut p = path.clone();
                    p.push(j as u16);
                    self.present(&p)
                });
                match chosen {
                    Some(j) => {
                        let mut p = path;
                        p.push(j as u16);
                        if let MemberDef::Struct(_) = &u.members[j] {
                            self.addable_in(&u.members[j], p, out);
                        }
                    }
                    None => {
                        for j in 0..u.members.len() {
                            let mut p = path.clone();
                            p.push(j as u16);
                            out.push(Addable::Member(p));
                        }
                    }
                }
            }
            MemberDef::Array(a) => {
                let n = self.element_count(&path);
                if (a.count == 0 || (n as u32) < a.count) && self.counter(&path).is_ok() {
                    out.push(Addable::Element(path));
                }
            }
        }
    }

    /// Add what [`RecordValue::addable`] offered. Returns the path of the first new subrecord.
    pub fn add(&mut self, a: &Addable) -> Result<Path> {
        let bad = || Error::BadPath {
            record: self.def.name,
            path: a.path().clone(),
        };
        let (m, path) = match a {
            Addable::Member(p) => {
                if self.present(p) {
                    return Err(bad());
                }
                (member_at(self.def, p).ok_or_else(bad)?, p.clone())
            }
            Addable::Element(p) => {
                let Some(MemberDef::Array(arr)) = member_at(self.def, p) else { return Err(bad()) };
                let mut e = p.clone();
                e.push(self.element_count(p) as u16);
                (arr.element, e)
            }
        };
        let mut new = Vec::new();
        seed(m, path.clone(), &self.ctx, &mut new);
        let before = self.items.clone();
        let r = new.into_iter().try_for_each(|it| {
            let p = it.path().cloned().unwrap_or_default();
            self.insert(it)?;
            self.after_change(&p)
        });
        match r {
            Ok(()) => Ok(path),
            Err(e) => {
                self.items = before;
                Err(e)
            }
        }
    }

    /// Insert a subrecord before the first one whose path comes later.
    fn insert(&mut self, it: Item) -> Result<()> {
        let Item::Sub { path, value } = &it else { unreachable!() };
        let sd = sub_def(self.def, path).ok_or_else(|| Error::BadPath {
            record: self.def.name,
            path: path.clone(),
        })?;
        let mut bytes = Vec::new();
        encode_value(&sd.value, value, &self.ctx, &mut bytes)?;
        // What the parser makes of these bytes: a zero condition parameter is read as the variant its function
        // picks, not the first one.
        let value = decode_value(&sd.value, &mut &bytes[..], &self.ctx)
            .ok()
            .filter(|v| {
                let mut again = Vec::new();
                encode_value(&sd.value, v, &self.ctx, &mut again).is_ok() && again == bytes
            })
            .unwrap_or_else(|| value.clone());
        let it = Item::Sub { path: path.clone(), value };
        let at = self.items.iter().position(|x| x.path().is_some_and(|p| p > path)).unwrap_or(self.items.len());
        self.items.insert(at, it);
        Ok(())
    }

    /// Remove item `i` (a subrecord of any kind). The key subrecord of an array element (its first or a required
    /// member: `CNTO` of a container item) takes the whole element with it, so no `COED` is left without its item.
    pub fn remove_item(&mut self, i: usize) -> Result<()> {
        let Some(path) = self.items.get(i).and_then(|it| it.path().cloned()) else {
            if i < self.items.len() {
                self.items.remove(i);
            }
            return Ok(());
        };
        self.remove_member(&path)
    }

    /// Remove the member at `path` (a subrecord, a group, an array element) with everything under it; the
    /// elements after a removed one move up, the counters follow.
    pub fn remove_member(&mut self, path: &[u16]) -> Result<()> {
        let path = &self.removal(path)?;
        let before = self.items.clone();
        self.items.retain(|it| !it.path().is_some_and(|p| p.starts_with(path)));
        if let Err(e) = self.after_change(path) {
            self.items = before;
            return Err(e);
        }
        Ok(())
    }

    /// What goes when `path` is removed: a required member or the key of an array element takes its group with it
    /// (no `COED` left without its `CNTO`); a required member at the top level stays.
    fn removal(&self, path: &[u16]) -> Result<Path> {
        let mut p = path.to_vec();
        loop {
            let Some(m) = member_at(self.def, &p) else { return Ok(p) };
            let n = p.len();
            let key = n >= 2
                && p[n - 1] == 0
                && is_element(self.def, &p[..n - 1])
                && matches!(member_at(self.def, &p[..n - 1]), Some(MemberDef::Struct(_)));
            if !(required(m) && !is_element(self.def, &p) || key) {
                return Ok(p);
            }
            if n == 1 {
                return Err(Error::Required {
                    record: self.def.name,
                    name: m.name(),
                });
            }
            p.pop();
        }
    }

    /// After a change at `path`: every repeating member above it gets its elements numbered without gaps and its
    /// counter rewritten (the innermost first).
    fn after_change(&mut self, path: &[u16]) -> Result<()> {
        for n in (1..path.len()).rev() {
            if matches!(member_at(self.def, &path[..n]), Some(MemberDef::Array(_))) {
                let a = path[..n].to_vec();
                self.renumber(&a);
                self.sync_counter(&a)?;
            }
        }
        if let Some(MemberDef::Array(_)) = member_at(self.def, path) {
            self.sync_counter(path)?;
        }
        Ok(())
    }

    fn renumber(&mut self, a: &[u16]) {
        let mut seen: Vec<u16> = Vec::new();
        for it in &self.items {
            if let Some(p) = it.path().filter(|p| p.len() > a.len() && p.starts_with(a))
                && !seen.contains(&p[a.len()])
            {
                seen.push(p[a.len()]);
            }
        }
        for it in &mut self.items {
            if let Item::Sub { path: p, .. } | Item::Raw { path: p, .. } = it
                && p.len() > a.len()
                && p.starts_with(a)
            {
                p[a.len()] = seen.iter().position(|&k| k == p[a.len()]).unwrap() as u16;
            }
        }
    }

    /// The counter of the repeating member at `a`: the path of its sibling subrecord and, if the counter is one of its
    /// fields, the number of the field; `None` if there is no counter.
    fn counter(&self, a: &[u16]) -> Result<Option<(Path, Option<usize>)>> {
        let Some(MemberDef::Array(arr)) = member_at(self.def, a) else { return Ok(None) };
        let Some(cp) = arr.count_path else { return Ok(None) };
        let unsupported = || Error::Counter {
            record: self.def.name,
            path: cp,
        };
        // `DATA\Counter Effect Count`: a field of a sibling subrecord.
        let (sig, field) = cp.split_once('\\').map_or((cp, None), |(s, f)| (s, Some(f)));
        if !is_sig(sig) {
            return Err(unsupported());
        }
        let (parent, siblings): (&[u16], &[MemberDef]) = match a.split_last() {
            Some((_, [])) => (&[], self.def.members),
            Some((_, up)) => match member_at(self.def, up) {
                Some(MemberDef::Struct(s)) => (up, s.members),
                _ => return Err(unsupported()),
            },
            None => return Ok(None),
        };
        // xEdit gives every condition list `CITC`, but few records have it: no such sibling means no counter.
        let found = siblings.iter().enumerate().find_map(|(i, m)| match m {
            MemberDef::Sub(s) if s.sig == sig.as_bytes() => Some((i, s)),
            _ => None,
        });
        let Some((c, sd)) = found else {
            return if field.is_some() { Err(unsupported()) } else { Ok(None) };
        };
        let field = match (field, &sd.value) {
            (None, _) => None,
            (Some(f), ValueDef::Struct(d)) => Some(d.fields.iter().position(|x| x.name() == f).ok_or_else(unsupported)?),
            _ => return Err(unsupported()),
        };
        let mut p = parent.to_vec();
        p.push(c as u16);
        Ok(Some((p, field)))
    }

    fn sync_counter(&mut self, a: &[u16]) -> Result<()> {
        let Some((c, field)) = self.counter(a)? else { return Ok(()) };
        let n = self.element_count(a);
        if let Some(k) = field {
            let Some(sd) = sub_def(self.def, &c) else { return Ok(()) };
            let there = self.items.iter().any(|it| it.path().is_some_and(|p| *p == c));
            let mut v = match self.get_path(&c) {
                Some(v) => v.clone(),
                None if there => return Err(Error::Counter { record: self.def.name, path: sd.name }),
                None if n == 0 => return Ok(()),
                None => zero_value(&sd.value, &self.ctx),
            };
            if let Value::Struct(f) = &mut v
                && let Some(x) = f.get_mut(k)
            {
                *x = Value::Int(n as i64);
            }
            return self.set_path(&c, v);
        }
        match n {
            0 => {
                self.remove_path(&c);
            }
            n => self.set_path(&c, Value::Int(n as i64))?,
        }
        Ok(())
    }

    /// After the array value of subrecord `i` changed its length: its counter subrecord (`KSIZ` for `KWDA`) is
    /// rewritten; an empty array goes together with the counter, as the CK writes no empty list.
    pub fn sync_value_counter(&mut self, i: usize) -> Result<()> {
        let Some(Item::Sub { path, value: Value::Array(v) }) = self.items.get(i) else { return Ok(()) };
        let Some(sd) = sub_def(self.def, path) else { return Ok(()) };
        let ValueDef::Array(arr) = &sd.value else { return Ok(()) };
        let Some(cp) = arr.count_path else { return Ok(()) };
        let (path, n) = (path.clone(), v.len());
        let parent = &path[..path.len() - 1];
        let siblings = match parent {
            [] => self.def.members,
            up => match member_at(self.def, up) {
                Some(MemberDef::Struct(s)) => s.members,
                _ => &[],
            },
        };
        let Some(c) = siblings.iter().position(|m| matches!(m, MemberDef::Sub(s) if s.sig == cp.as_bytes())) else {
            return Ok(());
        };
        let mut cpath = parent.to_vec();
        cpath.push(c as u16);
        let before = self.items.clone();
        let r = if n == 0 {
            self.items.remove(i);
            self.remove_path(&cpath);
            Ok(())
        } else {
            self.set_path(&cpath, Value::Int(n as i64))
        };
        if r.is_err() {
            self.items = before;
        }
        r
    }
}
