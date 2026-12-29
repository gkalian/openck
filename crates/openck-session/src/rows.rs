//! Object Window data: form types and one row per form.

use std::collections::{BTreeSet, HashMap, HashSet};

use openck_esp::{Record, RecordFlags, Sig};
use openck_lang::tr;
use openck_plugins::GlobalId;

use crate::Session;

/// Records that live inside other forms' child groups: the Object Window does not list them (the CK shows
/// them in the Cell View, the Render Window and the dialogue tree).
const CHILDREN: [&[u8; 4]; 13] = [
    b"REFR", b"ACHR", b"PGRE", b"PMIS", b"PARW", b"PBAR", b"PBEA", b"PCON", b"PFLA", b"PHZD", b"NAVM", b"LAND",
    b"INFO",
];

/// A form type of the set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeInfo {
    pub sig: Sig,
    /// The schema name (`Weapon`), or the signature for a type the schema lacks.
    pub name: &'static str,
    pub count: usize,
}

/// What the active plugin does with the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowState {
    /// Not in the active plugin.
    Untouched,
    /// The active plugin overrides it.
    Override,
    /// The active plugin made it.
    New,
}

/// An Object Window row: the version visible to the active plugin (or the winner if there is none).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub form: GlobalId,
    pub edid: String,
    pub name: String,
    /// The plugin of the shown version.
    pub plugin: usize,
    pub state: RowState,
    pub deleted: bool,
    /// The Object Window folder (`Architecture\Riften` for a container with `Architecture\Riften\Chest.nif`,
    /// `Ability` for a spell…; crate::folders), empty if none: the CK shows such folders under the type.
    pub folder: String,
    /// The cells of the type's own columns ([`crate::columns`]), in their order.
    pub cells: Vec<String>,
}

impl Session {
    fn catalog(&mut self) -> &HashMap<Sig, Vec<GlobalId>> {
        if self.catalog.is_none() {
            let mut by: HashMap<Sig, HashSet<GlobalId>> = HashMap::new();
            for p in 0..self.set.plugins.len() {
                if p != self.active {
                    self.collect(p, &mut |sig, g| {
                        by.entry(sig).or_default().insert(g);
                    });
                }
            }
            let cat = by
                .into_iter()
                .map(|(s, v)| {
                    let mut v: Vec<GlobalId> = v.into_iter().collect();
                    v.sort_unstable();
                    (s, v)
                })
                .collect();
            self.catalog = Some(cat);
        }
        self.catalog.as_ref().unwrap()
    }

    /// Object Window forms of plugin `p`.
    fn collect(&self, p: usize, f: &mut impl FnMut(Sig, GlobalId)) {
        let l = &self.set.plugins[p];
        for (id, path) in &l.index.by_id {
            let Some(rec) = l.plugin.record_at(path) else { continue };
            let sig = rec.sig();
            if !CHILDREN.contains(&&sig.0) {
                f(sig, self.set.to_global(p, *id));
            }
        }
    }

    /// The active plugin's forms that the catalog of the other plugins lacks, by type.
    fn active_extra(&mut self) -> HashMap<Sig, Vec<GlobalId>> {
        self.catalog();
        let cat = self.catalog.as_ref().unwrap();
        let mut out: HashMap<Sig, Vec<GlobalId>> = HashMap::new();
        self.collect(self.active, &mut |sig, g| {
            if cat.get(&sig).is_none_or(|v| v.binary_search(&g).is_err()) {
                out.entry(sig).or_default().push(g);
            }
        });
        out
    }

    /// All forms of type `sig`, in FormID order.
    pub fn forms_of(&mut self, sig: Sig) -> Vec<GlobalId> {
        let extra = self.active_extra().remove(&sig).unwrap_or_default();
        let mut v = self.catalog().get(&sig).cloned().unwrap_or_default();
        v.extend(extra);
        v.sort_unstable();
        v
    }

    /// The forms of a type when the lists cannot be built (`&self`): the plugins are gone through each time.
    pub(crate) fn forms_now(&self, sigs: &[Sig]) -> BTreeSet<(usize, GlobalId)> {
        let mut out = BTreeSet::new();
        for p in 0..self.set.plugins.len() {
            self.collect(p, &mut |sig, g| {
                if let Some(i) = sigs.iter().position(|s| *s == sig) {
                    out.insert((i, g));
                }
            });
        }
        out
    }

    /// Form types present in the set, by name.
    pub fn types(&mut self) -> Vec<TypeInfo> {
        let extra = self.active_extra();
        let mut counts: HashMap<Sig, usize> = self.catalog().iter().map(|(&s, v)| (s, v.len())).collect();
        for (s, v) in extra {
            *counts.entry(s).or_default() += v.len();
        }
        let mut out: Vec<TypeInfo> = counts
            .into_iter()
            .map(|(sig, count)| TypeInfo {
                sig,
                name: openck_defs::record(sig.0).map_or("", |d| d.name),
                count,
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(b.name).then(a.sig.0.cmp(&b.sig.0)));
        out
    }

    /// EDID and FULL of a record of plugin `p` as text.
    pub fn names_of(&self, p: usize, rec: &Record) -> (String, String) {
        let Ok(fields) = rec.fields() else { return (String::new(), String::new()) };
        let mut edid = String::new();
        let mut name = String::new();
        for f in &fields {
            match &f.sig.0 {
                b"EDID" if edid.is_empty() => edid = self.encoding.decode(&f.data),
                b"FULL" if name.is_empty() => {
                    name = if self.localized(p) && f.data.len() == 4 {
                        let id = u32::from_le_bytes(f.data[..4].try_into().unwrap());
                        self.lstring(p, rec.sig(), f.sig, id).unwrap_or_else(|| tr!("<string {id:08X}?>",
                            "<строка {id:08X}?>"))
                    } else {
                        self.encoding.decode(&f.data)
                    }
                }
                _ => {}
            }
        }
        (edid, name)
    }

    /// The version of `g` the Object Window shows, with its plugin: the one the active plugin sees, or the winner
    /// if it sees none.
    pub(crate) fn shown(&self, g: GlobalId) -> Option<(usize, &Record)> {
        if let Some(x) = self.set.laid(g) {
            return Some(x);
        }
        let p = self.base_version(g).or_else(|| self.set.chain(g).last().copied())?;
        Some((p, self.set.record(p, g)?))
    }

    /// What the active plugin does with form `g`.
    pub fn state_of(&self, g: GlobalId) -> RowState {
        let chain = self.set.chain(g);
        if chain.first() == Some(&self.active) {
            RowState::New
        } else if chain.contains(&self.active) {
            RowState::Override
        } else {
            RowState::Untouched
        }
    }

    /// The row of one form.
    pub fn row(&self, g: GlobalId) -> Option<Row> {
        let (p, rec) = self.shown(g)?;
        let (edid, name) = self.names_of(p, rec);
        let fields = rec.fields().unwrap_or_default();
        let folder = self.folder_of(p, rec.sig(), &fields);
        let cells = self.cells(p, rec, &fields, &name);
        Some(Row {
            form: g,
            edid,
            name,
            plugin: p,
            state: self.state_of(g),
            deleted: rec.header.flags.has(RecordFlags::DELETED),
            folder,
            cells,
        })
    }

    /// The cell of a form under the Object Window column `title`.
    pub fn column_of(&self, g: GlobalId, title: &str) -> String {
        let Some((p, rec)) = self.shown(g) else { return String::new() };
        let Some(c) = crate::columns::columns(rec.sig()).into_iter().find(|c| c.title == title) else { return String::new() };
        self.cell(p, rec, &rec.fields().unwrap_or_default(), "", c.id)
    }

    /// Rows of all forms of type `sig`, in FormID order.
    pub fn rows(&mut self, sig: Sig) -> &[Row] {
        if !self.rows.contains_key(&sig) {
            let forms = self.forms_of(sig);
            let rows: Vec<Row> = forms.into_iter().filter_map(|g| self.row(g)).collect();
            self.rows.insert(sig, rows);
        }
        &self.rows[&sig]
    }

    /// Rows of type `sig` if [`Session::rows`] already built them (for drawing without `&mut`).
    pub fn rows_cached(&self, sig: Sig) -> Option<&[Row]> {
        self.rows.get(&sig).map(Vec::as_slice)
    }
}
