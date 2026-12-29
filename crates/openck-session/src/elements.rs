//! Whole elements of a repeating member: they change places and are copied to another list of the same kind.

use openck_lang::pick;
use openck_model::{Addable, Item, Path};

use crate::{Form, Result, other};

/// The subrecords of every element of a list: the path inside the element and the bytes.
pub type Elements = Vec<Vec<(Path, Vec<u8>)>>;

impl Form {
    /// Elements `i` and `i + 1` of the list at `list` change places.
    pub fn swap_elements(&mut self, list: &[u16], i: usize) {
        let (a, n) = (i as u16, list.len());
        let of = |it: &Item| it.path().filter(|p| p.len() > n && p.starts_with(list)).map(|p| p[n]);
        let all = std::mem::take(&mut self.value.items);
        let mut late = Vec::new();
        for mut it in all {
            let k = of(&it);
            if k != Some(a) && k != Some(a + 1) {
                self.value.items.append(&mut late);
                self.value.items.push(it);
                continue;
            }
            match &mut it {
                Item::Sub { path, .. } | Item::Raw { path, .. } => path[n] = if k == Some(a) { a + 1 } else { a },
                Item::Unknown(_) => {}
            }
            if k == Some(a) { late.push(it) } else { self.value.items.push(it) }
        }
        self.value.items.append(&mut late);
    }

    /// Element `to` of a list becomes a copy of element `from`, all of its subrecords.
    pub fn copy_element(&mut self, list: &[u16], from: usize, to: usize) {
        let n = list.len();
        let of = |it: &Item| it.path().filter(|p| p.len() > n && p.starts_with(list)).map(|p| usize::from(p[n]));
        let mut new: Vec<Item> = self.value.items.iter().filter(|it| of(it) == Some(from)).cloned().collect();
        for it in &mut new {
            if let Item::Sub { path, .. } | Item::Raw { path, .. } = it {
                path[n] = to as u16;
            }
        }
        let Some(at) = self.value.items.iter().position(|it| of(it) == Some(to)) else { return };
        self.value.items.retain(|it| of(it) != Some(to));
        self.value.items.splice(at..at, new);
    }

    pub fn elements_at(&self, list: &[u16]) -> Elements {
        let n = list.len();
        let mut out: Elements = vec![Vec::new(); self.value.element_count(list)];
        for p in self.value.items.iter().filter_map(|it| it.path()).filter(|p| p.len() > n && p.starts_with(list)) {
            if let Some(b) = self.bytes_at(p) {
                out[p[n] as usize].push((p[n + 1..].to_vec(), b));
            }
        }
        out
    }

    /// Put copied elements in place of those of the list.
    pub fn set_elements_at(&mut self, list: &[u16], all: &Elements) -> Result<()> {
        let mut new = self.clone();
        new.value.remove_path(list);
        for (i, el) in all.iter().enumerate() {
            new.value.add(&Addable::Element(list.to_vec()))?;
            let mut lists: Vec<Path> = Vec::new();
            for (p, b) in el {
                let path = [list, &[i as u16], p].concat();
                // Elements of the lists inside come one by one.
                if new.value.get_path(&path).is_none()
                    && let Some(at) = (1..path.len()).rev().map(|k| path[..k].to_vec()).find(|k| k.len() > list.len() && matches!(openck_model::member_at(new.value.def, k), Some(openck_model::defs::MemberDef::Array(_))))
                {
                    if !lists.contains(&at) {
                        lists.push(at.clone());
                    }
                    if new.value.element_count(&at) <= usize::from(path[at.len()]) {
                        new.value.add(&Addable::Element(at))?;
                    }
                }
                new.set_bytes_at(&path, b)?;
            }
        }
        if new.elements_at(list) != *all {
            return other(pick("the data do not suit this list", "данные не подошли этому списку"));
        }
        *self = new;
        Ok(())
    }
}
