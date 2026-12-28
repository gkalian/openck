//! A record's address in the plugin tree and the FormID → address index.

use std::collections::HashMap;

use crate::{Entry, FormId, Plugin, Record};

/// Path to a record: indices into `entries` at each nesting level. Depth in Skyrim is up to 7
/// (WRLD → world children → block → subblock → cell children → temporary → record).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RecordPath {
    len: u8,
    idx: [u32; RecordPath::MAX_DEPTH],
}

impl RecordPath {
    pub const MAX_DEPTH: usize = 8;

    pub fn as_slice(&self) -> &[u32] {
        &self.idx[..self.len as usize]
    }
}

/// Plugin index: FormID (local) → path. Duplicate FormIDs within a file (they occur in broken
/// mods) are not lost: `by_id` has the first record, the rest are in `duplicates`.
#[derive(Clone, Debug, Default)]
pub struct RecordIndex {
    pub by_id: HashMap<FormId, RecordPath>,
    pub duplicates: Vec<(FormId, RecordPath)>,
}

impl Plugin {
    /// Build an index of all records (except TES4).
    ///
    /// # Panics
    /// If a record lies deeper than [`RecordPath::MAX_DEPTH`] levels. The Skyrim format has at most 7;
    /// `Plugin::parse` rejects deeper files ([`crate::Error::TooDeep`]), so a
    /// panic is only possible for a tree built by a program.
    pub fn index(&self) -> RecordIndex {
        fn go(es: &[Entry], stack: &mut Vec<u32>, out: &mut RecordIndex) {
            for (i, e) in es.iter().enumerate() {
                stack.push(i as u32);
                match e {
                    Entry::Record(r) if stack.len() <= RecordPath::MAX_DEPTH => {
                        let mut idx = [0u32; RecordPath::MAX_DEPTH];
                        idx[..stack.len()].copy_from_slice(stack);
                        let path = RecordPath {
                            len: stack.len() as u8,
                            idx,
                        };
                        match out.by_id.entry(r.form_id()) {
                            std::collections::hash_map::Entry::Vacant(e) => {
                                e.insert(path);
                            }
                            std::collections::hash_map::Entry::Occupied(_) => {
                                out.duplicates.push((r.form_id(), path))
                            }
                        }
                    }
                    Entry::Record(_) => {
                        panic!("запись глубже {} уровней групп", RecordPath::MAX_DEPTH)
                    }
                    Entry::Group(g) => go(&g.entries, stack, out),
                }
                stack.pop();
            }
        }
        let mut out = RecordIndex::default();
        go(&self.entries, &mut Vec::new(), &mut out);
        out
    }

    /// The record at a path (`None` if the tree has changed since and the path leads elsewhere).
    pub fn record_at(&self, path: &RecordPath) -> Option<&Record> {
        let (last, groups) = path.as_slice().split_last()?;
        let mut es = &self.entries;
        for &i in groups {
            match es.get(i as usize)? {
                Entry::Group(g) => es = &g.entries,
                Entry::Record(_) => return None,
            }
        }
        match es.get(*last as usize)? {
            Entry::Record(r) => Some(r),
            Entry::Group(_) => None,
        }
    }

    /// A mutable record at a path.
    pub fn record_at_mut(&mut self, path: &RecordPath) -> Option<&mut Record> {
        let (last, groups) = path.as_slice().split_last()?;
        let mut es = &mut self.entries;
        for &i in groups {
            match es.get_mut(i as usize)? {
                Entry::Group(g) => es = &mut g.entries,
                Entry::Record(_) => return None,
            }
        }
        match es.get_mut(*last as usize)? {
            Entry::Record(r) => Some(r),
            Entry::Group(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Entry, FormId, Group, GroupHeader, GroupType, Plugin, Record, RecordHeader, Sig};

    #[test]
    fn index_finds_nested_records_and_duplicates() {
        let rec = |id| {
            Entry::Record(Record::new(
                RecordHeader::new(Sig::new(b"STAT"), FormId(id)),
                vec![],
            ))
        };
        let mut inner = Group::new(GroupHeader::new([0; 4], GroupType::CellTemporary));
        inner.entries.extend([rec(2), rec(1)]);
        let mut top = Group::new(GroupHeader::new(*b"STAT", GroupType::Top));
        top.entries.extend([rec(1), Entry::Group(inner)]);
        let mut p = Plugin {
            header: Record::new(RecordHeader::new(Sig::TES4, FormId(0)), vec![]),
            entries: vec![Entry::Group(top)],
        };
        let ix = p.index();
        assert_eq!(ix.by_id.len(), 2);
        assert_eq!(ix.duplicates.len(), 1);
        let path = ix.by_id[&FormId(2)];
        assert_eq!(path.as_slice(), &[0, 1, 0]);
        assert_eq!(p.record_at(&path).unwrap().form_id(), FormId(2));
        p.record_at_mut(&path).unwrap().header.flags.0 = 0x20;
        assert_eq!(p.record_at(&path).unwrap().header.flags.0, 0x20);
        assert!(p.record_at(&ix.by_id[&FormId(1)]).is_some());
    }
}
