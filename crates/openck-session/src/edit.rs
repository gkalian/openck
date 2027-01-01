//! Edits of the active plugin: the form window value, applying it with auto-override, new and deleted forms,
//! undo/redo, saving.

use std::collections::BTreeSet;
use std::path::PathBuf;

use openck_lang::{pick, tr};
use openck_ops::check::Report;
use openck_defs::ValueDef;
use openck_esp::{Backups, CellPlace, FormId, Plugin, Record, Sig};
use openck_history::History;
use openck_edit::forms::{Deleted, Names, Place};
use openck_model::{Item, Options, RecordValue, Value, sub_def};
use openck_plugins::GlobalId;
use openck_world::World;

use crate::{Error, Result, Session, other};

/// Records that lie in a cell (or are one): overriding them copies the cell, which needs [`World`].
pub(crate) const CELL_PARTS: [&[u8; 4]; 13] = [
    b"CELL", b"REFR", b"ACHR", b"PGRE", b"PMIS", b"PARW", b"PBAR", b"PBEA", b"PCON", b"PFLA", b"PHZD", b"NAVM", b"LAND",
];

/// A form opened for editing: the record parsed by schema, FormIDs inside are global.
#[derive(Clone, Debug)]
pub struct Form {
    pub form: GlobalId,
    pub sig: Sig,
    /// The plugin of the parsed version.
    pub source: usize,
    /// The value being edited.
    pub value: RecordValue,
    /// The value as it was opened: [`Session::apply`] writes only the subrecords that differ from it.
    pub original: RecordValue,
    /// The form can be edited: it is visible to the active plugin (not only in plugins loaded after it).
    pub editable: bool,
    /// The flags of the record header, edited and as opened; [`Session::apply`] writes only the bits that differ.
    pub flags: u32,
    pub flags_was: u32,
}

impl Form {
    pub fn is_changed(&self) -> bool {
        self.value.items != self.original.items || self.flags != self.flags_was
    }
}

/// The result of [`Session::save`].
#[derive(Debug)]
pub struct Saved {
    /// The checks before saving.
    pub report: Report,
    /// `false` if the checks found errors and saving was not forced.
    pub written: bool,
    pub path: PathBuf,
    pub backup: Option<PathBuf>,
    /// Navmeshes made of the cut-off pieces of the edited ones.
    pub navmeshes: usize,
    /// Written string tables (a localized active plugin).
    pub strings: Vec<PathBuf>,
    /// Written water flow maps and pictures of dialogue views.
    pub flows: Vec<PathBuf>,
}

/// One subrecord as a record value of its own (to walk its FormIDs).
fn single(v: &RecordValue, item: Item) -> RecordValue {
    RecordValue {
        def: v.def,
        ctx: v.ctx,
        items: vec![item],
    }
}

/// The value of a variant, or the value itself.
pub(crate) fn in_union(v: &Value) -> &Value {
    if let Value::Union(_, x) = v { in_union(x) } else { v }
}

/// The localized string a subrecord is; a union may have it as the variant it holds (`EPFD` of a perk, `DATA` of a setting).
pub(crate) fn lstring_mut<'v>(def: &ValueDef, v: &'v mut Value) -> Option<&'v mut Value> {
    match (def, v) {
        (ValueDef::LString(_), v) => Some(v),
        (ValueDef::Union(d), Value::Union(i, x)) => lstring_mut(d.variants.get(*i as usize)?, x),
        _ => None,
    }
}

impl Session {
    /// Record type by local FormID of plugin `p` (for schema parts that depend on the linked record).
    fn decode_in(&self, p: usize, rec: &Record) -> Result<RecordValue> {
        let set = &self.set;
        let lookup = |id: u32| set.winner(set.to_global(p, FormId(id))).map(|(_, r)| r.sig().0);
        let opts = Options {
            localized: self.localized(p),
            lookup: Some(&lookup),
        };
        match openck_model::decode_opts(rec, &opts)? {
            Some(v) => Ok(v),
            None => other(tr!("type {} is not described in the schema: the form cannot be opened",
                "тип {} не описан в схеме — форма не открывается", rec.sig())),
        }
    }

    /// Open a form: the version the active plugin sees, FormIDs made global.
    pub fn open_form(&self, g: GlobalId) -> Result<Form> {
        let base = self.base_version(g);
        let p = match base.or_else(|| self.set.chain(g).last().copied()) {
            Some(p) => p,
            None => return other(tr!("no form {g}", "формы {g} нет")),
        };
        let rec = self.set.record(p, g).ok_or_else(|| Error::Other(tr!("no form {g}", "формы {g} нет")))?;
        let mut value = self.decode_in(p, rec)?;
        value.map_form_ids(|id| self.set.to_global(p, FormId(id)).0);
        Ok(Form {
            form: g,
            sig: rec.sig(),
            source: p,
            original: value.clone(),
            value,
            editable: base.is_some(),
            flags: rec.header.flags.0,
            flags_was: rec.header.flags.0,
        })
    }

    /// The plugin that defines form `g` (the first of its chain). Engine forms below 0x800 that no file
    /// has belong to the first file, as in `openck-refs`.
    pub(crate) fn owner(&self, g: GlobalId) -> Result<usize> {
        if let Some(&q) = self.set.chain(g).first() {
            return Ok(q);
        }
        if g.0 < 0x800 {
            return Ok(0);
        }
        other(tr!("a link to form {g}, which is not in the loaded plugins",
            "ссылка на форму {g}, которой в наборе нет"))
    }

    /// Make plugins `need` (and their masters) masters of the active plugin.
    pub(crate) fn ensure_masters(&mut self, need: impl IntoIterator<Item = usize>) -> Result<()> {
        let p = self.active;
        let mut all = BTreeSet::new();
        let mut stack: Vec<usize> = need.into_iter().collect();
        while let Some(q) = stack.pop() {
            if q == p || !all.insert(q) {
                continue;
            }
            if q > p {
                let n = &self.set.plugins[q].entry.name;
                return other(tr!("{n} loads after the active plugin: its forms cannot be linked to",
                    "{n} загружен после активного плагина — на его формы ссылаться нельзя"));
            }
            stack.extend(self.set.plugins[q].masters.iter().copied());
        }
        all.retain(|q| !self.set.plugins[p].masters.contains(q));
        if all.is_empty() {
            return Ok(());
        }
        let mut work = self.set.plugins[p].plugin.clone();
        let mut r = Ok(());
        for q in all {
            let name = self.set.plugins[q].entry.name.clone();
            r = openck_edit::forms::add_master(&self.set, p, &mut work, &mut self.history, &name);
            if r.is_err() {
                break;
            }
        }
        // The history recorded the changes on `work`: it goes back whatever happened.
        self.set.plugins[p].plugin = work;
        self.set.reindex(p)?;
        Ok(r?)
    }

    /// Copy form `g` into the active plugin if it is not there (with the cell or topic it lies in).
    pub(crate) fn ensure_override(&mut self, g: GlobalId) -> Result<()> {
        let p = self.active;
        if self.set.chain(g).contains(&p) {
            return Ok(());
        }
        if self.base_version(g).is_none() {
            return other(tr!("form {g} is only in the plugins after the active one",
                "форма {g} есть только в плагинах после активного"));
        }
        // All earlier versions become masters, so the copy is the last of them; then whatever the copy
        // references.
        let chain: Vec<usize> = self.set.chain(g).into_iter().filter(|&q| q < p).collect();
        self.ensure_masters(chain)?;
        // The world is needed only to copy a cell or a form inside one (a reference, a navmesh).
        let in_cell = self.set.record(self.base_version(g).unwrap(), g).is_none_or(|r| {
            CELL_PARTS.contains(&&r.sig().0)
        });
        if self.world.is_none() && in_cell {
            self.world = Some(World::build(&self.set)?);
        }
        let empty = World::default();
        let mut work = self.set.plugins[p].plugin.clone();
        let strings = &self.strings;
        let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> {
            Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec())
        };
        let r = openck_edit::forms::override_form(
            &self.set,
            self.world.as_ref().filter(|_| in_cell).unwrap_or(&empty),
            p,
            &mut work,
            &mut self.history,
            g,
            Some(&lookup),
            self.strings[p].as_ref(),
        );
        self.set.plugins[p].plugin = work;
        self.set.reindex(p)?;
        let new = r?;
        if !new.is_empty() {
            let own = self.strings[p].get_or_insert_with(Default::default);
            for s in &new {
                own.table_mut(s.kind).set(s.id, &s.text);
            }
            self.adopt_language();
            for s in new {
                self.spread_new_string(s.kind, s.id, &s.text, s.from);
            }
        }
        Ok(())
    }

    /// Write the edited subrecords of `form` into the active plugin: one undo step that also holds the override
    /// and the added masters. Returns `false` if nothing changed.
    ///
    /// Subrecords may be added and removed (`RecordValue::add`, `remove_item`): the opened and the edited lists are
    /// matched (`openck_model::align`), matched subrecords keep the active plugin's bytes. An lstring is edited as
    /// [`Value::Str`] text in the session encoding and becomes a string ID for a localized plugin.
    pub fn apply(&mut self, form: &Form) -> Result<bool> {
        if !form.is_changed() {
            return Ok(false);
        }
        let label = match self.set.winner(form.form) {
            Some((q, rec)) => {
                let (edid, _) = self.names_of(q, rec);
                tr!("Edit {}", "Правка {}", if edid.is_empty() { form.form.to_string() } else { edid })
            }
            None => tr!("Edit {}", "Правка {}", form.form),
        };
        if self.is_reference(form) {
            return self.placing(&label, |s| s.apply_reference(form)).map(|_| true);
        }
        let p = self.active;
        self.history.begin(&label);
        let r = self.apply_items(form);
        match &r {
            Ok(()) => {
                self.history.commit();
            }
            Err(_) => {
                self.history.rollback(&mut self.set.plugins[p].plugin);
                self.set.reindex(p)?;
            }
        }
        self.touched(Some(form.sig));
        r.map(|_| true)
    }

    /// Who made the active plugin and what it is, as the window Data has them: one step, written with the plugin. The CK
    /// does not let masters be changed.
    pub fn set_plugin_info(&mut self, author: &str, description: &str) -> Result<bool> {
        let p = self.active;
        if self.set.plugins[p].plugin.header.header.flags.has(openck_esp::RecordFlags::ESM) {
            return other(pick("the author and the description of a master cannot be edited",
                "у мастера автор и описание не правятся"));
        }
        let mut fields = self.set.plugins[p].plugin.header.fields().unwrap_or_default();
        for (sig, text, after) in [(b"CNAM", author, &[*b"HEDR", *b"OFST", *b"DELE"][..]), (b"SNAM", description, &[*b"HEDR", *b"OFST", *b"DELE", *b"CNAM"])] {
            let mut data = self.encoding.encode(text).map_err(|e| Error::Other(e.to_string()))?;
            data.push(0);
            let at = fields.iter().position(|f| f.sig.0 == *sig);
            match at {
                Some(i) if text.is_empty() && sig == b"SNAM" => drop(fields.remove(i)),
                Some(i) if fields[i].data.strip_suffix(&[0]).unwrap_or(&fields[i].data) == &data[..data.len() - 1] => {}
                Some(i) => fields[i] = openck_esp::Field::new(Sig(*sig), data),
                None if text.is_empty() => {}
                None => {
                    let i = fields.iter().rposition(|f| after.contains(&f.sig.0)).map_or(0, |i| i + 1);
                    fields.insert(i, openck_esp::Field::new(Sig(*sig), data));
                }
            }
        }
        let was = &self.set.plugins[p].plugin.header;
        let new = openck_esp::Record::new(was.header, fields);
        if was.fields().ok() == new.fields().ok() {
            return Ok(false);
        }
        self.history.begin(pick("Author and Description", "Автор и описание плагина"));
        self.history.set_header(&mut self.set.plugins[p].plugin, new);
        self.history.commit();
        Ok(true)
    }

    /// The author and the description of the active plugin, and whether they may be changed.
    pub fn plugin_info(&self) -> (String, String, bool) {
        let h = &self.set.plugins[self.active].plugin.header;
        let f = h.fields().unwrap_or_default();
        let text = |s: &[u8; 4]| f.iter().find(|x| x.sig.0 == *s).map_or(String::new(), |x| self.encoding.decode(&x.data));
        (text(b"CNAM"), text(b"SNAM"), !h.header.flags.has(openck_esp::RecordFlags::ESM))
    }

    /// Write an edited form inside an open step.
    pub(crate) fn apply_items(&mut self, form: &Form) -> Result<()> {
        let next = match &form.sig.0 {
            b"PACK" => crate::packages::next_version(form)?,
            b"NPC_" => crate::person::no_far_distance(form)?,
            _ => None,
        };
        let form = next.as_ref().unwrap_or(form);
        let matched = openck_model::align(form.value.def, &form.original.items, &form.value.items);
        let fresh: Vec<usize> = (0..form.value.items.len()).filter(|&i| matched[i].is_none()).collect();
        let mut need = Vec::new();
        for &i in &fresh {
            for r in single(&form.value, form.value.items[i].clone()).form_refs() {
                need.push(self.owner(GlobalId(r.id))?);
            }
        }
        self.ensure_override(form.form)?;
        self.ensure_masters(need)?;
        let p = self.active;
        let local = self.set.to_local(p, form.form).ok_or_else(|| Error::Other(tr!("form {}",
            "форма {}", form.form)))?;
        let rec = self.set.record(p, form.form).ok_or_else(|| Error::Other(tr!("no form {}",
            "формы {} нет", form.form)))?;
        let target = self.decode_in(p, rec)?;
        if target.items.len() != form.original.items.len() {
            return other(pick("the record in the active plugin is built differently from the open form: open the form again",
                "запись в активном плагине устроена иначе, чем открытая форма — откройте её заново"));
        }
        let localized = self.localized(p);
        let mut items = Vec::with_capacity(form.value.items.len());
        for (i, it) in form.value.items.iter().enumerate() {
            if let Some(j) = matched[i] {
                // The active plugin's subrecord, renumbered if elements before it were added or removed.
                let mut kept = target.items[j].clone();
                if let (Item::Sub { path, .. } | Item::Raw { path, .. }, Some(np)) = (&mut kept, it.path()) {
                    *path = np.clone();
                }
                items.push(kept);
                continue;
            }
            let mut one = single(&target, it.clone());
            let mut missing = None;
            one.map_form_ids(|id| match self.set.to_local(p, GlobalId(id)) {
                Some(l) => l.0,
                None => {
                    missing = Some(id);
                    id
                }
            });
            if let Some(id) = missing {
                return other(tr!("form {id:08X} is not visible to the active plugin",
                    "форма {id:08X} не видна активному плагину"));
            }
            let mut item = one.items.pop().unwrap();
            if let Item::Sub { path, value } = &mut item
                && let Some(sd) = sub_def(target.def, path)
                && let Some(value) = lstring_mut(&sd.value, value)
            {
                match (localized, &*value) {
                    (true, Value::Str(text)) => {
                        // The string keeps its ID if the subrecord had one at this place.
                        let old = target.items.iter().find_map(|t| match t {
                            Item::Sub { path: tp, value } if tp == path => match in_union(value) {
                                Value::LStringId(id) if *id != 0 => Some(*id),
                                _ => None,
                            },
                            _ => None,
                        });
                        let kind = openck_data::table_for(form.sig.0, sd.sig);
                        let table = self.strings[p].get_or_insert_with(Default::default).table_mut(kind);
                        let id = old.unwrap_or(table.max_id() + 1);
                        table.set(id, text);
                        self.adopt_language();
                        if old.is_none() {
                            self.spread_new_string(kind, id, text, None);
                        }
                        *value = Value::LStringId(id);
                    }
                    (false, Value::LStringId(id)) => {
                        let text = self.lstring(form.source, form.sig, Sig(sd.sig), *id).unwrap_or_default();
                        *value = Value::Str(self.encoding.encode(&text).unwrap_or_default());
                    }
                    _ => {}
                }
            }
            items.push(item);
        }
        let mut target = RecordValue { items, ..target };
        if form.sig.0 == *b"PERK" {
            sort_perk(&mut target)?;
        }
        let plugin = &mut self.set.plugins[p].plugin;
        let (now, bits) = (form.flags, form.flags ^ form.flags_was);
        self.history.modify(plugin, local, |rec| {
            if bits != 0 {
                rec.header.flags.0 = rec.header.flags.0 & !bits | now & bits;
            }
            target.write_to(rec).map(|_| ())
        })??;
        Ok(())
    }

    /// A new form of type `sig` with editor ID `edid` in the active plugin; a cell is an interior.
    pub fn create(&mut self, sig: Sig, edid: &str) -> Result<GlobalId> {
        let p = self.active;
        let names = Names::build(&self.set, p);
        let place = if sig.0 == *b"CELL" { Place::Cell(CellPlace::Interior) } else { Place::Top };
        let id = openck_edit::forms::create(&names, &mut self.set.plugins[p].plugin, &mut self.history, sig, edid, place);
        self.set.reindex(p)?;
        let id = id?;
        self.touched(Some(sig));
        Ok(self.set.to_global(p, id))
    }

    /// Delete form `g` from the active plugin: a form of its own is removed, an override is reverted to the
    /// master's version. References to it in the plugin are reported, not cleared.
    pub fn delete(&mut self, g: GlobalId) -> Result<Deleted> {
        if self.view_own(g) && self.sig_of(g) == Some(Sig(*b"DLVW")) { self.view_drop(g) } else { self.delete_form(g) }
    }

    pub(crate) fn delete_form(&mut self, g: GlobalId) -> Result<Deleted> {
        let p = self.active;
        let Some(local) = self.set.to_local(p, g).filter(|_| self.set.chain(g).contains(&p)) else {
            return other(tr!("form {g} is not in the active plugin", "формы {g} в активном плагине нет"));
        };
        let sig = self.set.record(p, g).map(|r| r.sig());
        let mut work = self.set.plugins[p].plugin.clone();
        let r = openck_edit::forms::delete(&self.set, p, &mut work, &mut self.history, local, false);
        self.set.plugins[p].plugin = work;
        self.set.reindex(p)?;
        self.touched(sig);
        Ok(r?)
    }

    /// Undo the last step; its label.
    pub fn undo(&mut self) -> Result<Option<String>> {
        let flows: Vec<u64> = self.history.last().into_iter().flat_map(|s| s.outside().rev()).collect();
        let r = self.step(History::undo)?;
        flows.into_iter().for_each(|n| self.turn_outside(n, false));
        Ok(r)
    }

    fn turn_outside(&mut self, n: u64, redo: bool) {
        if n & crate::views::VIEW != 0 { self.views.turn(n, redo) } else { self.flows.turn(n, redo) }
    }

    pub fn redo(&mut self) -> Result<Option<String>> {
        let flows: Vec<u64> = self.history.next().into_iter().flat_map(|s| s.outside()).collect();
        let r = self.step(History::redo)?;
        flows.into_iter().for_each(|n| self.turn_outside(n, true));
        Ok(r)
    }

    /// Undo or redo; the world index stays if cells did not change.
    fn step(&mut self, f: impl FnOnce(&mut History, &mut Plugin) -> Option<String>) -> Result<Option<String>> {
        let p = self.active;
        let world = self.world.take().map(|w| (w, self.cells_hash()));
        let r = f(&mut self.history, &mut self.set.plugins[p].plugin);
        self.set.reindex(p)?;
        self.touched(None);
        self.world = world.filter(|(_, h)| *h == self.cells_hash()).map(|(w, _)| w);
        Ok(r)
    }

    /// Where the active plugin is written.
    pub fn path(&self) -> PathBuf {
        self.game.join("Data").join(self.active_name())
    }

    /// Check and write the active plugin to Data. With errors in the checks it is not written unless `force`.
    /// The previous file goes to `<game>\OpenCK_backup` (the last 20 copies are kept), as MFRCS does.
    pub fn save(&mut self, force: bool) -> Result<Saved> {
        let p = self.active;
        let navmeshes = self.refresh_navi()?;
        let report = openck_ops::check::check(
            &self.set,
            p,
            &openck_ops::check::Options {
                strings: self.strings[p].as_ref(),
                editor_ids: false,
            },
        );
        let path = self.path();
        if !report.can_save() && !force {
            return Ok(Saved {
                report,
                written: false,
                path,
                backup: None,
                navmeshes,
                strings: Vec::new(),
                flows: Vec::new(),
            });
        }
        self.set.refresh_header(p);
        self.set.plugins[p].plugin.refresh_offsets();
        let bytes = self.set.plugins[p].plugin.to_bytes();
        let backups = Backups {
            dir: self.game.join("OpenCK_backup"),
            keep: 20,
        };
        let backup = openck_esp::save_atomic(&path, &bytes, Some(&backups))?;
        let strings = self.write_strings()?;
        let mut flows = self.write_flows()?;
        flows.extend(self.write_views()?);
        self.history.mark_saved();
        self.unsaved_new = false;
        Ok(Saved {
            report,
            written: true,
            path,
            backup,
            navmeshes,
            strings,
            flows,
        })
    }
}

/// The entries of a perk in the order of the CK. A record that is not read as a perk stays as it is.
fn sort_perk(v: &mut RecordValue) -> Result<()> {
    let Ok(perk) = openck_logic::perk::Perk::read(&v.fields()?) else { return Ok(()) };
    let order = perk.order();
    let Some(list) = v.def.members.iter().position(|m| m.name() == "Effects") else { return Ok(()) };
    let list = list as u16;
    if order.is_sorted() || v.element_count(&[list]) != order.len() {
        return Ok(());
    }
    let element = |it: &Item| it.path().filter(|p| p.len() > 1 && p[0] == list).map(|p| usize::from(p[1]));
    let Some(at) = v.items.iter().position(|it| element(it).is_some()) else { return Ok(()) };
    let mut parts: Vec<Vec<Item>> = vec![Vec::new(); order.len()];
    let mut rest = Vec::new();
    for it in std::mem::take(&mut v.items) {
        match element(&it) {
            Some(k) => parts[k].push(it),
            None => rest.push(it),
        }
    }
    let mut sorted = Vec::new();
    for (to, from) in order.into_iter().enumerate() {
        for mut it in std::mem::take(&mut parts[from]) {
            if let Item::Sub { path, .. } | Item::Raw { path, .. } = &mut it {
                path[1] = to as u16;
            }
            sorted.push(it);
        }
    }
    rest.splice(at..at, sorted);
    v.items = rest;
    Ok(())
}
