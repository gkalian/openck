//! A loaded plugin set: global FormIDs and override chains.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use openck_esp::{FormId, HeaderChanges, Plugin, Record, RecordFlags, RecordIndex};

use crate::{Error, LoadEntry, LoadOrder, Result, Slot};

/// A FormID in the load order space (as the game sees it).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct GlobalId(pub u32);

impl std::fmt::Display for GlobalId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:08X}", self.0)
    }
}

/// The number of the plugin of forms laid over the set ([`PluginSet::lay`]); their FormIDs are global.
pub const LAID: usize = usize::MAX;

/// A plugin in the set.
#[derive(Debug)]
pub struct Loaded {
    pub entry: LoadEntry,
    pub plugin: Plugin,
    pub index: RecordIndex,
    /// Index in the set for each MAST (in MAST order).
    pub masters: Vec<usize>,
}

/// A plugin set in load order.
#[derive(Debug, Default)]
pub struct PluginSet {
    pub plugins: Vec<Loaded>,
    /// Who defines the form first (its "owner" in the set).
    first: HashMap<GlobalId, u16>,
    /// Override: the other plugins in load order (only for overridden forms).
    overrides: HashMap<GlobalId, Vec<u16>>,
    /// Slot → plugin index.
    by_slot: HashMap<Slot, usize>,
    laid: Vec<Record>,
}

/// Process items in several threads; the result order is that of `items`. Work is taken one item at a time: plugins
/// vary
/// greatly in size.
fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(items.len());
    if threads < 2 {
        return items.iter().map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut all: Vec<(usize, R)> = std::thread::scope(|s| {
        let run = || {
            let mut out = Vec::new();
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(x) = items.get(i) else { return out };
                out.push((i, f(x)));
            }
        };
        let hs: Vec<_> = (0..threads).map(|_| s.spawn(run)).collect();
        hs.into_iter()
            .flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    all.sort_by_key(|x| x.0);
    all.into_iter().map(|x| x.1).collect()
}

impl PluginSet {
    /// Read all plugins of the order from `data_dir`.
    pub fn load(data_dir: &Path, order: &LoadOrder) -> Result<Self> {
        Self::load_files(order, |name| data_dir.join(name))
    }

    /// The same, but `place` decides where the plugin file lies (MO2 layers, a file outside Data).
    pub fn load_files(order: &LoadOrder, place: impl Fn(&str) -> std::path::PathBuf + Sync) -> Result<Self> {
        let list = parallel(&order.entries, |e| {
            Plugin::open(place(&e.name)).map_err(|source| Error::Plugin {
                name: e.name.clone(),
                source,
            })
        });
        let mut v = Vec::with_capacity(list.len());
        for (e, p) in order.entries.iter().zip(list) {
            v.push((e.clone(), p?));
        }
        Self::from_plugins(v)
    }

    /// Build a set from already read plugins (order and slots come from `LoadEntry`).
    pub fn from_plugins(list: Vec<(LoadEntry, Plugin)>) -> Result<Self> {
        let mut set = PluginSet::default();
        let indexes = parallel(&list, |(_, p)| p.index());
        set.first.reserve(indexes.iter().map(|i| i.by_id.len()).sum());
        for (i, ((entry, plugin), index)) in list.into_iter().zip(indexes).enumerate() {
            let masters = entry
                .masters
                .iter()
                .map(|m| {
                    set.plugins
                        .iter()
                        .position(|p| p.entry.name.eq_ignore_ascii_case(m))
                        .ok_or_else(|| Error::MissingMaster {
                            plugin: entry.name.clone(),
                            master: m.clone(),
                        })
                })
                .collect::<Result<Vec<_>>>()?;
            set.by_slot.insert(entry.slot, i);
            set.plugins.push(Loaded {
                entry,
                plugin,
                index,
                masters,
            });
            let ids: Vec<FormId> = set.plugins[i].index.by_id.keys().copied().collect();
            for id in ids {
                let g = set.to_global(i, id);
                match set.first.get(&g) {
                    None => {
                        set.first.insert(g, i as u16);
                    }
                    Some(_) => set.overrides.entry(g).or_default().push(i as u16),
                }
            }
        }
        Ok(set)
    }

    /// Lay a record with global FormIDs over the set: until it is lifted, it is the winner of its form. The chains and
    /// the indexes do not have it.
    pub fn lay(&mut self, rec: Record) -> GlobalId {
        let g = GlobalId(rec.form_id().0);
        self.lift(g);
        self.laid.push(rec);
        g
    }

    pub fn lift(&mut self, g: GlobalId) {
        self.laid.retain(|r| r.form_id().0 != g.0);
    }

    /// The record laid over the form.
    pub fn laid(&self, g: GlobalId) -> Option<(usize, &Record)> {
        self.laid.iter().find(|r| r.form_id().0 == g.0).map(|r| (LAID, r))
    }

    /// Plugin index by name.
    pub fn position(&self, name: &str) -> Option<usize> {
        self.plugins
            .iter()
            .position(|p| p.entry.name.eq_ignore_ascii_case(name))
    }

    /// A local FormID of plugin `p` → global. A master index beyond the MAST list
    /// (a broken plugin) counts as "this file": the game does the same.
    pub fn to_global(&self, p: usize, id: FormId) -> GlobalId {
        if p == LAID {
            return GlobalId(id.0);
        }
        let l = &self.plugins[p];
        let owner = l
            .masters
            .get(id.master_index() as usize)
            .copied()
            .unwrap_or(p);
        GlobalId(self.plugins[owner].entry.slot.global(id.object_id()))
    }

    /// A global FormID → local for plugin `p`; `None` if the form's owner is not among
    /// `p`'s masters and is not `p` itself (`p` cannot reference such a form).
    pub fn to_local(&self, p: usize, g: GlobalId) -> Option<FormId> {
        let (slot, object_id) = Slot::of_global(g.0);
        let owner = *self.by_slot.get(&slot)?;
        let l = &self.plugins[p];
        let idx = if owner == p {
            l.masters.len()
        } else {
            l.masters.iter().position(|&m| m == owner)?
        };
        Some(FormId((idx as u32) << 24 | object_id))
    }

    /// Plugins that have a record of the form, in load order (the first defines it, the last is the
    /// winner).
    pub fn chain(&self, g: GlobalId) -> Vec<usize> {
        let mut v: Vec<usize> = self
            .first
            .get(&g)
            .map(|&i| i as usize)
            .into_iter()
            .collect();
        if let Some(o) = self.overrides.get(&g) {
            v.extend(o.iter().map(|&i| i as usize));
        }
        v
    }

    /// The form's record in plugin `p`.
    pub fn record(&self, p: usize, g: GlobalId) -> Option<&Record> {
        if p == LAID {
            return self.laid(g).map(|x| x.1);
        }
        let l = &self.plugins[p];
        let local = self.to_local(p, g)?;
        let path = match l.index.by_id.get(&local) {
            Some(path) => path,
            // A master index beyond the MAST list also means "this file" (see `to_global`): Skyrim.esm has such a
            // GMST. Only the plugin's own forms can be stored like that.
            None if local.master_index() as usize == l.masters.len() => (local.master_index() as u32 + 1..=0xFF)
                .find_map(|i| l.index.by_id.get(&FormId(i << 24 | local.object_id())))?,
            None => return None,
        };
        l.plugin.record_at(path)
    }

    /// The winning (last in order) record of the form.
    pub fn winner(&self, g: GlobalId) -> Option<(usize, &Record)> {
        if let Some(x) = self.laid(g) {
            return Some(x);
        }
        let p = *self.chain(g).last()?;
        Some((p, self.record(p, g)?))
    }

    /// Bring the set up to date after plugin `p` changed in place (an editor edits `plugins[p].plugin`):
    /// the record index, the master list (a master may have been added) and the override chains of the forms
    /// the plugin gained or lost. A new master must already be in the set, before `p`.
    pub fn reindex(&mut self, p: usize) -> Result<()> {
        let old: HashSet<GlobalId> = self.plugins[p]
            .index
            .by_id
            .keys()
            .map(|&id| self.to_global(p, id))
            .collect();
        let names = self.plugins[p].plugin.masters();
        let masters = names
            .iter()
            .map(|m| {
                self.plugins[..p]
                    .iter()
                    .position(|l| l.entry.name.eq_ignore_ascii_case(m))
                    .ok_or_else(|| Error::MissingMaster {
                        plugin: self.plugins[p].entry.name.clone(),
                        master: m.clone(),
                    })
            })
            .collect::<Result<Vec<_>>>()?;
        let l = &mut self.plugins[p];
        l.masters = masters;
        l.entry.masters = names;
        l.index = l.plugin.index();
        let new: HashSet<GlobalId> = self.plugins[p]
            .index
            .by_id
            .keys()
            .map(|&id| self.to_global(p, id))
            .collect();
        for &g in old.difference(&new) {
            let mut chain = self.chain(g);
            chain.retain(|&q| q != p);
            self.set_chain(g, chain);
        }
        for &g in new.difference(&old) {
            let mut chain = self.chain(g);
            chain.push(p);
            chain.sort_unstable();
            self.set_chain(g, chain);
        }
        Ok(())
    }

    fn set_chain(&mut self, g: GlobalId, chain: Vec<usize>) {
        match chain.split_first() {
            None => {
                self.first.remove(&g);
                self.overrides.remove(&g);
            }
            Some((&first, rest)) => {
                self.first.insert(g, first as u16);
                if rest.is_empty() {
                    self.overrides.remove(&g);
                } else {
                    self.overrides.insert(g, rest.iter().map(|&q| q as u16).collect());
                }
            }
        }
    }

    /// All global FormIDs of the set.
    pub fn forms(&self) -> impl Iterator<Item = GlobalId> + '_ {
        self.first.keys().copied()
    }

    /// The number of forms that have an override.
    pub fn overridden_count(&self) -> usize {
        self.overrides.len()
    }

    /// Overrides of plugin `p` without an original: the FormID points into a master, but the master has no such
    /// form (in `Dawnguard.esm`, deleted references to forms of the former `Update.esm`).
    pub fn orphans(&self, p: usize) -> Vec<FormId> {
        let l = &self.plugins[p];
        let own = l.masters.len() as u8;
        let mut v: Vec<FormId> = l
            .index
            .by_id
            .keys()
            .filter(|id| id.master_index() < own)
            .filter(|&&id| self.first.get(&self.to_global(p, id)) == Some(&(p as u16)))
            .copied()
            .collect();
        v.sort();
        v
    }

    /// [`Plugin::refresh_header`] for plugin `p`, with ONAM checked against the loaded masters.
    ///
    /// ⚠ The rule was derived from Bethesda files, not from documentation: only
    /// **deleted orphans** drop out of ONAM, i.e. overrides with the Deleted flag whose original is not in the masters
    /// (8 REFR in `Dawnguard.esm`). Non-deleted orphans stay (2 LAND there), and deleted
    /// overrides with an original stay too (54 REFR in `Update.esm`).
    pub fn refresh_header(&mut self, p: usize) -> HeaderChanges {
        let keep = self.onam_keep(p);
        self.plugins[p]
            .plugin
            .refresh_header(|id| keep.contains(&id))
    }

    /// What [`Self::refresh_header`] would change, without touching the plugin (for checks before saving).
    pub fn header_changes(&self, p: usize) -> HeaderChanges {
        let keep = self.onam_keep(p);
        let mut copy = self.plugins[p].plugin.clone();
        copy.refresh_header(|id| keep.contains(&id))
    }

    fn onam_keep(&self, p: usize) -> HashSet<FormId> {
        let l = &self.plugins[p];
        l.plugin
            .onam_candidates()
            .into_iter()
            .filter(|&id| {
                let has_original = self
                    .first
                    .get(&self.to_global(p, id))
                    .is_some_and(|&first| (first as usize) < p);
                let deleted = l
                    .index
                    .by_id
                    .get(&id)
                    .and_then(|path| l.plugin.record_at(path))
                    .is_some_and(|r| r.header.flags.has(RecordFlags::DELETED));
                has_original || !deleted
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_esp::{Field, RecordHeader, Sig};

    fn header(masters: &[&str]) -> Record {
        let mut f = Vec::new();
        for m in masters {
            let mut z = m.as_bytes().to_vec();
            z.push(0);
            f.push(Field::new(Sig(*b"MAST"), z));
            f.push(Field::new(Sig(*b"DATA"), vec![0; 8]));
        }
        Record::new(RecordHeader::new(Sig(*b"TES4"), FormId(0)), f)
    }

    fn misc(id: u32) -> Record {
        Record::new(RecordHeader::new(Sig(*b"MISC"), FormId(id)), vec![Field::new(Sig(*b"EDID"), b"x\0".to_vec())])
    }

    fn plugin(masters: &[&str], ids: &[u32]) -> Plugin {
        let mut p = Plugin { header: header(masters), entries: Vec::new() };
        for &id in ids {
            p.insert_record(misc(id)).unwrap();
        }
        p
    }

    fn entry(name: &str, slot: u8, masters: &[&str]) -> LoadEntry {
        LoadEntry {
            name: name.into(),
            master: name.ends_with(".esm"),
            light: false,
            slot: Slot::Full(slot),
            masters: masters.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn reindex_follows_edits_in_place() {
        let mut set = PluginSet::from_plugins(vec![
            (entry("A.esm", 0, &[]), plugin(&[], &[0x800, 0x801])),
            (entry("B.esm", 1, &[]), plugin(&[], &[0x900])),
            (entry("C.esp", 2, &["A.esm"]), plugin(&["A.esm"], &[0x800])),
        ])
        .unwrap();
        let a801 = GlobalId(0x0000_0801);
        let own = GlobalId(0x0200_0805);
        assert_eq!(set.chain(a801), [0]);
        // An override of A's form and a new form of C.
        set.plugins[2].plugin.insert_record(misc(0x801)).unwrap();
        set.plugins[2].plugin.insert_record(misc(0x0100_0805)).unwrap();
        set.reindex(2).unwrap();
        assert_eq!(set.chain(a801), [0, 2]);
        assert_eq!(set.winner(own).map(|w| w.0), Some(2));
        // Removing the override returns the form to A alone; the new form disappears from the set.
        set.plugins[2].plugin.remove_record(FormId(0x801)).unwrap();
        set.plugins[2].plugin.remove_record(FormId(0x0100_0805)).unwrap();
        set.reindex(2).unwrap();
        assert_eq!(set.chain(a801), [0]);
        assert!(set.chain(own).is_empty());
        assert_eq!(set.overridden_count(), 1); // A:800 overridden by C from the start
        // A new master moves the plugin's own forms to the next index.
        set.plugins[2].plugin = plugin(&["A.esm", "B.esm"], &[0x800, 0x0100_0900, 0x0200_0806]);
        set.reindex(2).unwrap();
        assert_eq!(set.plugins[2].masters, [0, 1]);
        assert_eq!(set.chain(GlobalId(0x0100_0900)), [1, 2]);
        assert_eq!(set.chain(GlobalId(0x0200_0806)), [2]);
        // A master that is not loaded is an error.
        set.plugins[2].plugin = plugin(&["X.esm"], &[]);
        assert!(set.reindex(2).is_err());
    }
}
