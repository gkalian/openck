//! Undo/redo of plugin edits without the editor (ROADMAP, stage 2: logic without UI).
//!
//! Every edit of the plugin tree comes down to one or more **range replacements**: in the
//! `entries` list of some group (or of the plugin itself) range `old` is replaced with `new`. The inverse edit is
//! the same replacement the other way. Steps are undone strictly in reverse order, so path indices at
//! undo time point to the same places as at edit time. Undo restores the file byte for byte.
//!
//! [`History`] does not hold the plugin: edits go through its methods with `&mut Plugin`. The record index
//! (`RecordIndex`, `PluginSet`) must be rebuilt after edits and undo.

use std::collections::BTreeSet;

use openck_esp::{CellPlace, Entry, FormId, Group, GroupHeader, GroupType, Plugin, Record, RefGroup};
use openck_lang::{pick, tr};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error("{}", tr!("record {_0} is not in the plugin", "записи {_0} нет в плагине"))]
    NotFound(FormId),
    #[error("{}", tr!("record {_0} was not found after inserting: the layout of the insertion has changed",
        "после вставки запись {_0} не нашлась — раскладка вставки изменилась"))]
    Lost(FormId),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A range replacement: in `entries` at path `parent` (group indices from the plugin root), from position
/// `index`, `old` became `new`.
#[derive(Clone, PartialEq, Debug)]
pub struct Splice {
    pub parent: Vec<usize>,
    pub index: usize,
    pub old: Vec<Entry>,
    pub new: Vec<Entry>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Change {
    Splice(Splice),
    /// TES4 replacement (flags, MAST, description).
    Header { old: Record, new: Record },
    /// An edit of something that is not in the plugin (a file next to it). The caller keeps it under this number and
    /// undoes it itself: see [`Step::outside`].
    Outside(u64),
}

/// A history step: what a single "Undo" command reverts.
#[derive(Clone, PartialEq, Debug)]
pub struct Step {
    pub id: u64,
    pub label: String,
    pub changes: Vec<Change>,
}

impl Step {
    /// FormIDs of the records the step touched (including inside inserted and removed groups).
    pub fn forms(&self) -> BTreeSet<FormId> {
        let mut out = BTreeSet::new();
        for c in &self.changes {
            if let Change::Splice(s) = c {
                for e in s.old.iter().chain(&s.new) {
                    collect(e, &mut out);
                }
            }
        }
        out
    }

    /// The edits outside the plugin, in the order they were made.
    pub fn outside(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.changes.iter().filter_map(|c| match c {
            Change::Outside(n) => Some(*n),
            _ => None,
        })
    }

    pub fn touches_header(&self) -> bool {
        self.changes.iter().any(|c| matches!(c, Change::Header { .. }))
    }
}

fn collect(e: &Entry, out: &mut BTreeSet<FormId>) {
    match e {
        Entry::Record(r) => {
            out.insert(r.form_id());
        }
        Entry::Group(g) => g.entries.iter().for_each(|e| collect(e, out)),
    }
}

/// Edit history of one plugin.
#[derive(Debug)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    open: Option<Step>,
    next_id: u64,
    /// id of the last applied step at save time; 0 is the initial state.
    saved: Option<u64>,
    /// How many steps to keep; old ones are discarded.
    pub limit: usize,
}

impl Default for History {
    fn default() -> Self {
        History::new()
    }
}

impl History {
    pub const DEFAULT_LIMIT: usize = 500;

    /// An empty history; the current plugin state is considered saved.
    pub fn new() -> History {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            open: None,
            next_id: 1,
            saved: Some(0),
            limit: Self::DEFAULT_LIMIT,
        }
    }

    fn current(&self) -> u64 {
        self.undo.last().map_or(0, |s| s.id)
    }

    /// Begin a step: all edits until [`History::commit`] are undone together. Without `begin` each
    /// edit is its own step. A nested `begin` continues the open step.
    pub fn begin(&mut self, label: &str) {
        if self.open.is_none() {
            self.open = Some(Step {
                id: 0,
                label: label.into(),
                changes: Vec::new(),
            });
        }
    }

    /// Whether a step is open ([`History::begin`] without `commit`).
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Close the step. An empty step does not go into the history. Returns `true` if the step was recorded.
    pub fn commit(&mut self) -> bool {
        let Some(mut s) = self.open.take() else { return false };
        if s.changes.is_empty() {
            return false;
        }
        s.id = self.next_id;
        self.next_id += 1;
        self.undo.push(s);
        self.redo.clear();
        if self.undo.len() > self.limit {
            let n = self.undo.len() - self.limit;
            self.undo.drain(..n);
        }
        true
    }

    /// Undo the open step entirely (for example, a command failed halfway).
    pub fn rollback(&mut self, plugin: &mut Plugin) {
        if let Some(s) = self.open.take() {
            for c in s.changes.iter().rev() {
                revert(plugin, c);
            }
        }
    }

    fn record(&mut self, label: &str, c: Change) {
        let auto = self.open.is_none();
        if auto {
            self.begin(label);
        }
        self.open.as_mut().unwrap().changes.push(c);
        if auto {
            self.commit();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Step labels for the menu: (undo, from the latest; redo, from the nearest).
    pub fn labels(&self) -> (Vec<&str>, Vec<&str>) {
        (
            self.undo.iter().rev().map(|s| s.label.as_str()).collect(),
            self.redo.iter().rev().map(|s| s.label.as_str()).collect(),
        )
    }

    /// The step the next undo reverts.
    pub fn last(&self) -> Option<&Step> {
        self.undo.last()
    }

    /// The step the next redo applies.
    pub fn next(&self) -> Option<&Step> {
        self.redo.last()
    }

    /// Records that the steps that can be undone have touched.
    pub fn edited(&self) -> BTreeSet<FormId> {
        self.undo.iter().chain(&self.open).flat_map(Step::forms).collect()
    }

    /// Undo the last step; return its label. An open step is closed first.
    pub fn undo(&mut self, plugin: &mut Plugin) -> Option<String> {
        self.commit();
        let s = self.undo.pop()?;
        for c in s.changes.iter().rev() {
            revert(plugin, c);
        }
        let l = s.label.clone();
        self.redo.push(s);
        Some(l)
    }

    /// Redo an undone step.
    pub fn redo(&mut self, plugin: &mut Plugin) -> Option<String> {
        self.commit();
        let s = self.redo.pop()?;
        for c in &s.changes {
            apply(plugin, c);
        }
        let l = s.label.clone();
        self.undo.push(s);
        Some(l)
    }

    /// The plugin is saved in its current state.
    pub fn mark_saved(&mut self) {
        self.commit();
        self.saved = Some(self.current());
    }

    /// Whether the plugin differs from the saved one (the asterisk in the window title).
    pub fn is_modified(&self) -> bool {
        self.open.as_ref().is_some_and(|s| !s.changes.is_empty()) || self.saved != Some(self.current())
    }

    /// Records that differ from the saved state (highlighting edits, "save only what
    /// changed"). `None` means the saved state is no longer reachable (a new edit was made after it on top of an undo,
    /// or the step fell out of `limit`): treat everything as changed.
    pub fn changed_since_save(&self) -> Option<BTreeSet<FormId>> {
        let saved = self.saved?;
        let mut out = BTreeSet::new();
        let mut add = |s: &Step| out.extend(s.forms());
        if let Some(o) = &self.open {
            add(o);
        }
        if saved == self.current() {
            return Some(out);
        }
        if saved == 0 && self.undo.first().is_some_and(|s| s.id == 1) {
            self.undo.iter().for_each(&mut add);
            return Some(out);
        }
        if let Some(p) = self.undo.iter().position(|s| s.id == saved) {
            self.undo[p + 1..].iter().for_each(&mut add);
            return Some(out);
        }
        // The saved state is among the undone ones: redo the steps up to it.
        for s in self.redo.iter().rev() {
            add(s);
            if s.id == saved {
                return Some(out);
            }
        }
        None
    }

    // ---- Edits ----

    /// Remember an edit outside the plugin.
    pub fn outside(&mut self, label: &str, number: u64) {
        self.record(label, Change::Outside(number));
    }

    /// Replace record `id` with `rec` (the same FormID is an edit; a different one is a replacement in place).
    pub fn replace(&mut self, plugin: &mut Plugin, id: FormId, rec: Record) -> Result<()> {
        let path = find(&plugin.entries, id).ok_or(Error::NotFound(id))?;
        let (index, parent) = path.split_last().unwrap();
        let s = Splice {
            parent: parent.to_vec(),
            index: *index,
            old: Vec::new(),
            new: vec![Entry::Record(rec)],
        };
        let s = swap_in(plugin, s, 1);
        self.record(pick("Edit Record", "Правка записи"), Change::Splice(s));
        Ok(())
    }

    /// Edit record `id` with function `f`. If `f` returns an error, the record is not changed.
    pub fn modify<E>(
        &mut self,
        plugin: &mut Plugin,
        id: FormId,
        f: impl FnOnce(&mut Record) -> std::result::Result<(), E>,
    ) -> Result<std::result::Result<(), E>> {
        let path = find(&plugin.entries, id).ok_or(Error::NotFound(id))?;
        let Entry::Record(old) = entry_at(&plugin.entries, &path) else { unreachable!() };
        let mut rec = old.clone();
        if let Err(e) = f(&mut rec) {
            return Ok(Err(e));
        }
        if rec == *old {
            return Ok(Ok(()));
        }
        self.replace(plugin, id, rec)?;
        Ok(Ok(()))
    }

    /// Remove a record together with its child group and ancestor groups left empty (like
    /// `Plugin::remove_record`). Returns the removed record.
    pub fn remove(&mut self, plugin: &mut Plugin, id: FormId) -> Result<Record> {
        let path = find(&plugin.entries, id).ok_or(Error::NotFound(id))?;
        let mut depth = path.len() - 1;
        let mut index = path[depth];
        let parent_es = entries_at(&plugin.entries, &path[..depth]);
        let Entry::Record(rec) = &parent_es[index] else { unreachable!() };
        let rec = rec.clone();
        let mut count = 1 + usize::from(is_children_of(parent_es.get(index + 1), id));
        // Go up while the parent group consists only of what is being removed.
        while depth > 0 && entries_at(&plugin.entries, &path[..depth]).len() == count {
            depth -= 1;
            index = path[depth];
            count = 1;
        }
        let s = Splice {
            parent: path[..depth].to_vec(),
            index,
            old: Vec::new(),
            new: Vec::new(),
        };
        let s = swap_in(plugin, s, count);
        self.record(pick("Delete Record", "Удаление записи"), Change::Splice(s));
        Ok(rec)
    }

    /// `Plugin::insert_record`, recorded in the history.
    pub fn insert_record(&mut self, plugin: &mut Plugin, rec: Record) -> Result<()> {
        let id = rec.form_id();
        self.inserted(plugin, id, pick("New Record", "Новая запись"), |p| p.insert_record(rec))
    }

    /// `Plugin::insert_cell`, recorded in the history.
    pub fn insert_cell(
        &mut self,
        plugin: &mut Plugin,
        cell: Record,
        children: Option<Group>,
        place: CellPlace,
    ) -> Result<()> {
        let id = cell.form_id();
        self.inserted(plugin, id, pick("New Cell", "Новая ячейка"), |p| p.insert_cell(cell, children, place))
    }

    /// `Plugin::insert_ref`, recorded in the history.
    pub fn insert_ref(&mut self, plugin: &mut Plugin, cell: FormId, kind: RefGroup, rec: Record) -> Result<()> {
        let id = rec.form_id();
        self.inserted(plugin, id, pick("New Reference", "Новая ссылка"), |p| p.insert_ref(cell, kind, rec))
    }

    /// `Plugin::insert_info`, recorded in the history.
    pub fn insert_info(&mut self, plugin: &mut Plugin, dial: FormId, info: Record, after: Option<FormId>) -> Result<()> {
        let id = info.form_id();
        self.inserted(plugin, id, pick("New Response", "Новая реплика"), |p| p.insert_info(dial, info, after))
    }

    /// Replace the whole record tree (operations that change FormIDs across the whole plugin).
    pub fn replace_entries(&mut self, plugin: &mut Plugin, entries: Vec<Entry>) {
        let count = plugin.entries.len();
        let s = Splice {
            parent: Vec::new(),
            index: 0,
            old: Vec::new(),
            new: entries,
        };
        let s = swap_in(plugin, s, count);
        self.record(pick("Replace Contents", "Замена содержимого"), Change::Splice(s));
    }

    /// Replace TES4.
    pub fn set_header(&mut self, plugin: &mut Plugin, header: Record) {
        let old = std::mem::replace(&mut plugin.header, header.clone());
        if old != header {
            self.record(pick("Plugin Header", "Заголовок плагина"), Change::Header { old, new: header });
        }
    }

    /// Mark the FormID of a new plugin form as used: next object ID in HEDR is at least the one after it.
    pub fn reserve_id(&mut self, plugin: &mut Plugin, id: FormId) {
        let next = plugin.hedr().map_or(0, |h| h.next_object_id & 0x00FF_FFFF);
        if id.object_id() < next {
            return;
        }
        let old = plugin.header.clone();
        plugin.set_next_object_id(id.object_id() + 1);
        let new = std::mem::replace(&mut plugin.header, old);
        self.set_header(plugin, new);
    }

    /// Insertion through a `Plugin` method: afterwards, find the record and go up to the topmost group
    /// the insertion created. Empty groups that were in the file before do not count as created.
    fn inserted(
        &mut self,
        plugin: &mut Plugin,
        id: FormId,
        label: &str,
        f: impl FnOnce(&mut Plugin) -> openck_esp::Result<()>,
    ) -> Result<()> {
        let empty_before = empty_groups(&plugin.entries);
        f(plugin)?;
        let path = find(&plugin.entries, id).ok_or(Error::Lost(id))?;
        let mut depth = path.len() - 1;
        let mut index = path[depth];
        let mut count = 1 + usize::from(is_children_of(
            entries_at(&plugin.entries, &path[..depth]).get(index + 1),
            id,
        ));
        while depth > 0 {
            let up = &path[..depth];
            let es = entries_at(&plugin.entries, up);
            let Entry::Group(g) = entry_at(&plugin.entries, up) else { unreachable!() };
            if es.len() != count || empty_before.contains(&g.header) {
                break;
            }
            depth -= 1;
            index = path[depth];
            count = 1;
        }
        let es = entries_at(&plugin.entries, &path[..depth]);
        let s = Splice {
            parent: path[..depth].to_vec(),
            index,
            old: Vec::new(),
            new: es[index..index + count].to_vec(),
        };
        self.record(label, Change::Splice(s));
        Ok(())
    }
}

/// Insert `s.new` in place of `count` records from position `s.index`; return the replacement with `old` filled in.
fn swap_in(plugin: &mut Plugin, mut s: Splice, count: usize) -> Splice {
    let es = entries_at_mut(&mut plugin.entries, &s.parent);
    s.old = es.splice(s.index..s.index + count, s.new.iter().cloned()).collect();
    s
}

fn apply(plugin: &mut Plugin, c: &Change) {
    match c {
        Change::Splice(s) => {
            let es = entries_at_mut(&mut plugin.entries, &s.parent);
            es.splice(s.index..s.index + s.old.len(), s.new.iter().cloned());
        }
        Change::Header { new, .. } => plugin.header = new.clone(),
        Change::Outside(_) => {}
    }
}

fn revert(plugin: &mut Plugin, c: &Change) {
    match c {
        Change::Splice(s) => {
            let es = entries_at_mut(&mut plugin.entries, &s.parent);
            es.splice(s.index..s.index + s.new.len(), s.old.iter().cloned());
        }
        Change::Header { old, .. } => plugin.header = old.clone(),
        Change::Outside(_) => {}
    }
}

/// Path to the first record with FormID `id` (traversal in file order, as in `Plugin::remove_record`).
fn find(es: &[Entry], id: FormId) -> Option<Vec<usize>> {
    fn go(es: &[Entry], id: FormId, path: &mut Vec<usize>) -> bool {
        for (i, e) in es.iter().enumerate() {
            path.push(i);
            match e {
                Entry::Record(r) if r.form_id() == id => return true,
                Entry::Group(g) if go(&g.entries, id, path) => return true,
                _ => {}
            }
            path.pop();
        }
        false
    }
    let mut p = Vec::new();
    go(es, id, &mut p).then_some(p)
}

fn entry_at<'a>(es: &'a [Entry], path: &[usize]) -> &'a Entry {
    let (last, groups) = path.split_last().expect("путь не пустой");
    &entries_at(es, groups)[*last]
}

fn entries_at<'a>(mut es: &'a [Entry], path: &[usize]) -> &'a [Entry] {
    for &i in path {
        match &es[i] {
            Entry::Group(g) => es = &g.entries,
            Entry::Record(_) => panic!("путь идёт через запись"),
        }
    }
    es
}

fn entries_at_mut<'a>(mut es: &'a mut Vec<Entry>, path: &[usize]) -> &'a mut Vec<Entry> {
    for &i in path {
        match &mut es[i] {
            Entry::Group(g) => es = &mut g.entries,
            Entry::Record(_) => panic!("путь идёт через запись"),
        }
    }
    es
}

/// Is the record followed by its child group (world, cell, topic)?
fn is_children_of(e: Option<&Entry>, id: FormId) -> bool {
    matches!(e, Some(Entry::Group(g))
        if matches!(g.header.group_type, GroupType::WorldChildren | GroupType::CellChildren | GroupType::TopicChildren)
            && g.header.label_form_id() == id)
}

/// Headers of empty groups (they hardly ever occur in files, the list is short).
fn empty_groups(es: &[Entry]) -> Vec<GroupHeader> {
    fn go(es: &[Entry], out: &mut Vec<GroupHeader>) {
        for e in es {
            if let Entry::Group(g) = e {
                if g.entries.is_empty() {
                    out.push(g.header);
                }
                go(&g.entries, out);
            }
        }
    }
    let mut out = Vec::new();
    go(es, &mut out);
    out
}

#[cfg(test)]
mod tests;
