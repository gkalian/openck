//! Form names in condition text: editor ID instead of FormID.

use std::collections::HashMap;

use openck_esp::{Field, FormId, Record, Sig};
use openck_plugins::{GlobalId, PluginSet};

/// The player reference: hardcoded in the engine, there is no record in the masters.
pub const PLAYER_REF: u32 = 0x14;

/// Where form names come from. FormIDs as written in the plugin (local).
pub trait Names {
    /// Editor ID of a form. `None` means show the FormID.
    fn name(&self, id: u32) -> Option<String>;
    /// FormID by editor ID (case-insensitive).
    fn find(&self, name: &str) -> Option<u32>;
    /// The name of alias `n` of quest `quest`. `None` means show the number.
    fn alias(&self, _quest: u32, _n: i16) -> Option<String> {
        None
    }
    /// Record type of a form; `None` means no such form. Needed only by [`crate::check`].
    fn sig(&self, id: u32) -> Option<Sig>;
    /// Whether [`Names::sig`] knows record types. Without it [`crate::check`] does not check forms.
    fn knows_types(&self) -> bool {
        true
    }
}

/// The aliases of the fields of a quest: number, name, whether it is a location.
pub fn aliases(fields: &[Field]) -> Vec<(i32, &[u8], bool)> {
    let starts = fields.iter().enumerate().filter(|(_, f)| matches!(&f.sig.0, b"ALST" | b"ALLS"));
    starts
        .filter_map(|(i, f)| {
            let n = i32::from_le_bytes(f.data.get(..4)?.try_into().ok()?);
            let name = fields[i + 1..].iter().take_while(|x| x.sig.0 != *b"ALED").find(|x| x.sig.0 == *b"ALID");
            Some((n, name.map_or(&[][..], |x| x.data.strip_suffix(b"\0").unwrap_or(&x.data)), f.sig.0 == *b"ALLS"))
        })
        .collect()
}

/// No names: forms are shown as FormIDs, form type checks are skipped.
pub struct NoNames;

impl Names for NoNames {
    fn name(&self, _: u32) -> Option<String> {
        None
    }
    fn find(&self, _: &str) -> Option<u32> {
        None
    }
    fn sig(&self, _: u32) -> Option<Sig> {
        None
    }
    fn knows_types(&self) -> bool {
        false
    }
}

/// Editor IDs of all forms of the set, by the winning version of each form.
pub struct EditorIds {
    by_form: HashMap<GlobalId, (Box<str>, Sig)>,
    /// Key: editor ID in lowercase; `None` means several forms carry the name.
    by_name: HashMap<Box<str>, Option<GlobalId>>,
}

fn edid(rec: &Record) -> Option<String> {
    let fields = rec.fields().ok()?;
    let f = fields.iter().find(|f| f.sig == Sig::new(b"EDID"))?;
    let d = f.data.strip_suffix(b"\0").unwrap_or(&f.data);
    // The CK does not accept non-ASCII editor IDs; such forms are shown as FormIDs.
    (!d.is_empty() && d.is_ascii()).then(|| String::from_utf8_lossy(d).into_owned())
}

impl EditorIds {
    pub fn build(set: &PluginSet) -> EditorIds {
        // EDIDs of each plugin in parallel, then in load order: later wins.
        let lists: Vec<Vec<(GlobalId, String, Sig)>> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..set.plugins.len())
                .map(|p| {
                    s.spawn(move || {
                        let mut v = Vec::new();
                        set.plugins[p].plugin.visit(|_, r| {
                            if let Some(e) = edid(r) {
                                v.push((set.to_global(p, r.form_id()), e, r.sig()));
                            }
                        });
                        v
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut by_form = HashMap::new();
        for list in lists {
            for (g, e, sig) in list {
                by_form.insert(g, (e.into_boxed_str(), sig));
            }
        }
        let mut by_name: HashMap<Box<str>, Option<GlobalId>> = HashMap::new();
        for (g, (e, _)) in &by_form {
            by_name
                .entry(e.to_ascii_lowercase().into_boxed_str())
                .and_modify(|x| *x = None)
                .or_insert(Some(*g));
        }
        EditorIds { by_form, by_name }
    }

    pub fn name(&self, g: GlobalId) -> Option<&str> {
        self.by_form.get(&g).map(|x| &*x.0)
    }

    /// Form by name; `None` means no such form or the name is not unique.
    pub fn find(&self, name: &str) -> Option<GlobalId> {
        *self.by_name.get(name.to_ascii_lowercase().as_str())?
    }

    pub fn len(&self) -> usize {
        self.by_form.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_form.is_empty()
    }
}

/// Names for the conditions of plugin `plugin` of the set.
pub struct SetNames<'a> {
    pub set: &'a PluginSet,
    pub plugin: usize,
    pub ids: &'a EditorIds,
}

impl Names for SetNames<'_> {
    fn name(&self, id: u32) -> Option<String> {
        let g = self.set.to_global(self.plugin, FormId(id));
        match self.ids.name(g) {
            // Another form has the same name: this one cannot be found by it.
            Some(n) => (self.ids.find(n) == Some(g)).then(|| n.to_string()),
            None => (id == PLAYER_REF).then(|| "PlayerRef".to_string()),
        }
    }

    fn find(&self, name: &str) -> Option<u32> {
        match self.ids.find(name) {
            Some(g) => self.set.to_local(self.plugin, g).map(|f| f.0),
            None => name.eq_ignore_ascii_case("PlayerRef").then_some(PLAYER_REF),
        }
    }

    fn alias(&self, quest: u32, n: i16) -> Option<String> {
        let (_, rec) = self.set.winner(self.set.to_global(self.plugin, FormId(quest)))?;
        let fields = rec.fields().ok()?;
        let name = aliases(&fields).into_iter().find(|a| a.0 == i32::from(n))?.1;
        (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
    }

    fn sig(&self, id: u32) -> Option<Sig> {
        let g = self.set.to_global(self.plugin, FormId(id));
        match self.ids.by_form.get(&g) {
            Some(x) => Some(x.1),
            None => match self.set.winner(g) {
                Some((_, r)) => Some(r.sig()),
                None => (id == PLAYER_REF).then_some(Sig::new(b"PLYR")),
            },
        }
    }
}
