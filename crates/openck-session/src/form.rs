//! Fields of an open [`Form`] by subrecord signature: what windows made for one type of form are built on. FormIDs are
//! global, texts are in the session encoding. Everything here changes only the form; [`Session::apply`] writes it.

use openck_conditions::Condition;
use openck_esp::{Field, Sig};
use openck_lang::{pick, tr};
use openck_model::defs::MemberDef;
use openck_model::{Addable, Item, Path, Value, decode_value, sub_def};
use openck_plugins::GlobalId;

use crate::batch::{bytes_at, set, set_at, sub};
use crate::folders::u32_at;
use crate::{Form, Result, Session, other};

impl Form {
    /// The bytes of subrecord `sig` outside lists; `None` if there is none or it does not parse by the schema.
    pub fn bytes(&self, sig: &[u8; 4]) -> Option<Vec<u8>> {
        bytes_at(self, &sub(self.value.def, sig)?).ok()?
    }

    /// Set subrecord `sig` outside lists; `None` removes it.
    pub fn set_bytes(&mut self, sig: &[u8; 4], data: Option<&[u8]>) -> Result<()> {
        set(self, sig, data)
    }

    /// The path of subrecord `sig` outside lists.
    pub fn path(&self, sig: &[u8; 4]) -> Option<Path> {
        sub(self.value.def, sig)
    }

    pub fn link(&self, sig: &[u8; 4]) -> Option<GlobalId> {
        self.bytes(sig).and_then(|b| u32_at(&b, 0)).filter(|&x| x != 0).map(GlobalId)
    }

    /// Point subrecord `sig` at a form; `None` removes it.
    pub fn set_link(&mut self, sig: &[u8; 4], g: Option<GlobalId>) -> Result<()> {
        set(self, sig, g.map(|g| g.0.to_le_bytes()).as_ref().map(|b| &b[..]))
    }

    /// Bytes at `path`, for members of list elements.
    pub fn bytes_at(&self, path: &[u16]) -> Option<Vec<u8>> {
        bytes_at(self, path).ok()?
    }

    pub fn set_bytes_at(&mut self, path: &[u16], data: &[u8]) -> Result<()> {
        set_at(self, path, data)
    }

    /// Set a text; for an lstring the string itself, the ID is made by [`Session::apply`].
    pub fn set_text(&mut self, path: &[u16], text: Vec<u8>) -> Result<()> {
        if let Some(it) = self.value.items.iter_mut().find(|it| it.path().is_some_and(|p| p == path)) {
            let Item::Sub { value, .. } = it else { return other(pick("a subrecord of the record is not decoded by the schema",
                "подзапись записи не разбирается по схеме")) };
            let mut value = value;
            while let Value::Union(_, x) = value {
                value = x;
            }
            *value = Value::Str(text);
            return Ok(());
        }
        let p = self.value.add(&Addable::Member(path.to_vec()))?;
        self.set_text(&p, text)
    }

    /// The path of a top-level list by its name in the schema.
    pub fn list(&self, name: &str) -> Option<Path> {
        let i = self.value.def.members.iter().position(|m| matches!(m, MemberDef::Array(_)) && m.name() == name)?;
        Some(vec![i as u16])
    }

    pub fn list_len(&self, name: &str) -> usize {
        self.list(name).map_or(0, |p| self.value.element_count(&p))
    }

    /// One more element at the end of a list; its path.
    pub fn list_add(&mut self, name: &str) -> Result<Path> {
        let Some(p) = self.list(name) else { return other(tr!("{} has no list {name}",
            "у {} нет списка {name}", self.sig)) };
        let n = self.value.element_count(&p) as u16;
        self.value.add(&Addable::Element(p.clone()))?;
        Ok([&p[..], &[n]].concat())
    }

    pub fn list_remove(&mut self, name: &str, i: usize) -> Result<()> {
        let Some(p) = self.list(name) else { return other(tr!("{} has no list {name}",
            "у {} нет списка {name}", self.sig)) };
        Ok(self.value.remove_member(&[&p[..], &[i as u16]].concat())?)
    }

    /// FormIDs of a list of single-link subrecords (TCLT of an INFO).
    pub fn links(&self, name: &str) -> Vec<GlobalId> {
        let Some(p) = self.list(name) else { return Vec::new() };
        (0..self.value.element_count(&p) as u16)
            .filter_map(|i| self.bytes_at(&[&p[..], &[i]].concat()).and_then(|b| u32_at(&b, 0)).map(GlobalId))
            .collect()
    }

    pub fn add_link(&mut self, name: &str, g: GlobalId) -> Result<()> {
        let p = self.list_add(name)?;
        self.set_bytes_at(&p, &g.0.to_le_bytes())
    }

    /// The FormIDs of an array in one subrecord (KWDA).
    pub fn ids(&self, sig: &[u8; 4]) -> Vec<GlobalId> {
        self.path(sig).map_or(Vec::new(), |p| self.ids_at(&p))
    }

    /// The same at `path`, for an array inside an element of a list.
    pub fn ids_at(&self, path: &[u16]) -> Vec<GlobalId> {
        let b = self.bytes_at(path).unwrap_or_default();
        b.as_chunks::<4>().0.iter().map(|c| GlobalId(u32::from_le_bytes(*c))).collect()
    }

    /// Replace the array; without elements the subrecord goes, and its counter with it.
    pub fn set_ids(&mut self, sig: &[u8; 4], ids: &[GlobalId]) -> Result<()> {
        let Some(path) = self.path(sig) else { return other(tr!("{} has no field {}",
            "у {} нет поля {}", self.sig, Sig(*sig))) };
        self.set_ids_at(&path, ids)
    }

    pub fn set_ids_at(&mut self, path: &[u16], ids: &[GlobalId]) -> Result<()> {
        // The group of the array and its counter, if they are in one.
        let group = if path.len() > 1 { path[..path.len() - 1].to_vec() } else { path.to_vec() };
        let here = |v: &openck_model::RecordValue| v.items.iter().position(|it| it.path().is_some_and(|p| p == path));
        if ids.is_empty() {
            self.value.remove_path(&group);
            return Ok(());
        }
        let v = Value::Array(ids.iter().map(|g| Value::Int(i64::from(g.0))).collect());
        self.value.set_path(path, v)?;
        match here(&self.value) {
            Some(i) => Ok(self.value.sync_value_counter(i)?),
            None => Ok(()),
        }
    }

    /// The conditions of the record; `None` if some do not parse.
    pub fn conditions(&self) -> Option<Vec<Condition>> {
        self.conditions_at(&self.list("Conditions")?)
    }

    /// The conditions of the list at `list` (an effect has one of its own).
    pub fn conditions_at(&self, list: &[u16]) -> Option<Vec<Condition>> {
        let mut own = Vec::new();
        for it in &self.value.items {
            match it {
                Item::Sub { path, value } if path.starts_with(list) => {
                    let sd = sub_def(self.value.def, path)?;
                    let mut data = Vec::new();
                    openck_model::encode_value(&sd.value, value, &self.value.ctx, &mut data).ok()?;
                    own.push(Field::new(Sig(sd.sig), data));
                }
                Item::Raw { path, .. } if path.starts_with(list) => return None,
                _ => {}
            }
        }
        Some(openck_conditions::lists(&own).ok()?.into_iter().flat_map(|l| l.conditions).collect())
    }

    /// Replace the conditions of the record.
    pub fn set_conditions(&mut self, conds: &[Condition]) -> Result<()> {
        let Some(list) = self.list("Conditions") else { return other(tr!("{} has no conditions",
            "у {} нет условий", self.sig)) };
        self.set_conditions_at(&list, conds)
    }

    pub fn set_conditions_at(&mut self, list: &[u16], conds: &[Condition]) -> Result<()> {
        let before = self.value.clone();
        let r = self.write_conditions(list, conds);
        if r.is_err() {
            self.value = before;
        }
        r
    }

    fn write_conditions(&mut self, list: &[u16], conds: &[Condition]) -> Result<()> {
        // Elements are written over the old ones, so the ones that stay the same are not a change.
        for i in (conds.len()..self.value.element_count(list)).rev() {
            self.value.remove_member(&[list, &[i as u16]].concat())?;
        }
        for (i, c) in conds.iter().enumerate() {
            let at = [list, &[i as u16]].concat();
            if i >= self.value.element_count(list) {
                self.value.add(&Addable::Element(list.to_vec()))?;
            }
            let Some(MemberDef::Struct(s)) = openck_model::member_at(self.value.def, &at) else {
                return other(pick("the condition of the record is built differently", "условие записи устроено иначе"));
            };
            let fields = c.encode();
            for (k, m) in s.members.iter().enumerate() {
                let MemberDef::Sub(sd) = m else { continue };
                let path = [&at[..], &[k as u16]].concat();
                match fields.iter().find(|f| f.sig.0 == sd.sig) {
                    Some(f) => {
                        let v = decode_value(&sd.value, &mut &f.data[..], &self.value.ctx);
                        let Ok(v) = v else { return other(tr!("condition {} cannot be written",
                            "условие {} не записывается", i + 1)) };
                        self.value.set_path(&path, v)?;
                    }
                    None => {
                        self.value.remove_path(&path);
                    }
                }
            }
        }
        Ok(())
    }
}

impl Session {
    /// The text at `path` of an open form; empty if there is none.
    pub fn form_text(&self, form: &Form, path: &[u16]) -> String {
        match form.value.get_path(path).map(crate::edit::in_union) {
            Some(Value::Str(b)) => self.encoding.decode(b),
            Some(Value::LStringId(id)) if *id != 0 => {
                let sig = sub_def(form.value.def, path).map_or(Sig(*b"FULL"), |d| Sig(d.sig));
                self.lstring(form.source, form.sig, sig, *id).unwrap_or_else(|| format!("<{id:08X}>"))
            }
            _ => String::new(),
        }
    }
}
