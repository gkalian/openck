//! Search & Replace: other base objects under the references of the world (docs/ck/main-window.md#замена-объектов).

use std::collections::{BTreeMap, HashMap};

use openck_esp::{Field, Sig};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;

use crate::place::{PLACED, ref_type};
use crate::{Result, Session, other};

/// Where references are looked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    All,
    World(GlobalId),
    Cell(GlobalId),
    Refs(Vec<GlobalId>),
}

/// An object found by its editor ID.
#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    pub old: GlobalId,
    /// `None`: there is no object with the editor ID it should get.
    pub new: Option<GlobalId>,
    pub wanted: String,
    pub refs: usize,
}

/// The parts of `text` the asterisks of `pattern` stand for, without regard to ASCII case. Both are in lower case.
fn parts<'t>(pattern: &str, text: &'t str) -> Option<Vec<&'t str>> {
    let Some((head, rest)) = pattern.split_once('*') else { return (pattern == text).then(Vec::new) };
    let text = text.strip_prefix(head)?;
    // The shortest part that lets the rest fit.
    (0..=text.len()).filter(|i| text.is_char_boundary(*i)).find_map(|i| {
        let mut out = vec![&text[..i]];
        out.extend(parts(rest, &text[i..])?);
        Some(out)
    })
}

/// `replace` with its asterisks filled.
fn filled(replace: &str, parts: &[&str]) -> String {
    let mut parts = parts.iter();
    replace.split('*').enumerate().fold(String::new(), |out, (i, s)| if i == 0 { s.to_string() } else { out + parts.next().unwrap_or(&"") + s })
}

impl Session {
    /// The live references of a scope that the active plugin can change, with their bases.
    fn in_scope(&self, scope: &Scope) -> Vec<(GlobalId, GlobalId)> {
        let Some(w) = self.world() else { return Vec::new() };
        let of_world = |r: &openck_world::RefInfo, g: GlobalId| w.cells.get(&r.cell).and_then(|c| c.kind.world()) == Some(g);
        let all: Vec<&openck_world::RefInfo> = match scope {
            Scope::All => w.refs.values().collect(),
            Scope::World(g) => w.refs.values().filter(|r| of_world(r, *g)).collect(),
            Scope::Cell(c) => w.refs_in(*c).iter().filter_map(|g| w.refs.get(g)).collect(),
            Scope::Refs(v) => v.iter().filter_map(|g| w.refs.get(g)).collect(),
        };
        let mut out: Vec<_> = all.into_iter().filter(|r| !r.deleted).filter_map(|r| Some((r.id, r.base?))).filter(|(g, _)| self.base_version(*g).is_some()).collect();
        out.sort_unstable();
        out
    }

    /// The objects of the references in `scope` whose editor ID fits `find`, each with the object named by `replace`.
    /// An asterisk stands for any text and is carried over; both have as many of them.
    pub fn find_swaps(&mut self, find: &str, replace: &str, scope: &Scope) -> Result<Vec<Swap>> {
        let (find, replace) = (find.trim().to_ascii_lowercase(), replace.trim().to_ascii_lowercase());
        if find.is_empty() || replace.is_empty() || find == replace {
            return other(pick("two different strings are needed, neither empty", "нужны две разные непустые строки"));
        }
        if find.matches('*').count() != replace.matches('*').count() {
            return other(pick("both strings must have the same number of asterisks",
                "в обеих строках должно быть поровну звёздочек"));
        }
        self.build_world()?;
        let mut bases: BTreeMap<GlobalId, usize> = BTreeMap::new();
        for (_, b) in self.in_scope(scope) {
            *bases.entry(b).or_default() += 1;
        }
        let mut names: HashMap<String, GlobalId> = HashMap::new();
        for sig in PLACED {
            for g in self.forms_of(Sig(*sig)) {
                names.insert(self.editor_id(g).to_ascii_lowercase(), g);
            }
        }
        let mut out = Vec::new();
        for (old, refs) in bases {
            let edid = self.editor_id(old).to_ascii_lowercase();
            if let Some(p) = parts(&find, &edid).filter(|_| !edid.is_empty()) {
                let wanted = filled(&replace, &p);
                out.push(Swap { old, new: names.get(&wanted).copied().filter(|n| *n != old), wanted, refs });
            }
        }
        Ok(out)
    }

    /// The types of objects references can be made of.
    pub fn placed_types() -> Vec<Sig> {
        PLACED.iter().map(|s| Sig(**s)).collect()
    }

    /// How many references of `scope` have the object.
    pub fn refs_with(&mut self, base: GlobalId, scope: &Scope) -> Result<usize> {
        self.build_world()?;
        Ok(self.in_scope(scope).iter().filter(|r| r.1 == base).count())
    }

    /// Put other objects under the references of `scope`, as one undo step. Returns how many references have changed.
    pub fn replace_bases(&mut self, pairs: &[(GlobalId, GlobalId)], scope: &Scope) -> Result<usize> {
        self.build_world()?;
        for (old, new) in pairs {
            let kind = |g: GlobalId| self.set.winner(g).and_then(|(_, r)| ref_type(r.sig()));
            if old == new || kind(*new).is_none() {
                return other(tr!("{} cannot be put in place of {}",
                    "{} нельзя поставить вместо {}", self.describe(*new), self.describe(*old)));
            }
            // An actor stands in the world as a record of another type.
            if kind(*old).is_some_and(|k| Some(k) != kind(*new)) {
                return other(tr!("{} and {}: an actor and an item cannot replace each other",
                    "{} и {}: актёра и предмет друг на друга не заменить", self.describe(*old), self.describe(*new)));
            }
        }
        let pairs: HashMap<GlobalId, GlobalId> = pairs.iter().copied().collect();
        let refs: HashMap<GlobalId, GlobalId> = self.in_scope(scope).into_iter().filter_map(|(g, b)| Some((g, *pairs.get(&b)?))).collect();
        if refs.is_empty() {
            return Ok(0);
        }
        let mut list: Vec<GlobalId> = refs.keys().copied().collect();
        list.sort_unstable();
        self.placing(pick("Replace Objects", "Замена объектов"), |s| {
            for new in pairs.values() {
                s.masters_of(*new)?;
            }
            s.edit_fields(&list, |s, g, fields| {
                let id = s.local_of(refs[&g])?.to_le_bytes().to_vec();
                match fields.iter_mut().find(|f| f.sig.0 == *b"NAME") {
                    Some(f) => f.data = id.into(),
                    None => fields.insert(0, Field::new(Sig(*b"NAME"), id)),
                }
                Ok(())
            })
        })?;
        Ok(list.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asterisks() {
        assert_eq!(parts("rock*01", "rockbig01"), Some(vec!["big"]));
        assert_eq!(parts("*a*", "bab"), Some(vec!["b", "b"]));
        assert_eq!((parts("rock", "rocks"), parts("rock", "rock")), (None, Some(vec![])));
        assert_eq!(filled("snow*x*", &["big", "02"]), "snowbigx02");
        assert_eq!(filled("tree", &[]), "tree");
    }
}
