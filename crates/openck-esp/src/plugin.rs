use std::path::Path;

use bytes::Bytes;

use crate::{
    Error, Group, GroupHeader, HEADER_LEN, Record, RecordFlags, RecordHeader, RecordPath, Result,
    Sig, error::need,
};

/// A plugin tree element.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Entry {
    Record(Record),
    Group(Group),
}

/// A plugin: the TES4 record and the elements following it (top groups) in their original order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Plugin {
    pub header: Record,
    pub entries: Vec<Entry>,
}

impl Plugin {
    /// Read the whole file into memory and parse the tree. Record bodies are not decompressed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let data = std::fs::read(path)?;
        Self::parse(Bytes::from(data))
    }

    /// Parse a plugin from bytes. Records refer to `data` without copying.
    pub fn parse(data: Bytes) -> Result<Self> {
        need(&data, 0, HEADER_LEN)?;
        let (h, size) = RecordHeader::parse(&data[..HEADER_LEN]);
        if h.sig != Sig::TES4 {
            return Err(Error::NotAPlugin { found: h.sig });
        }
        let end = HEADER_LEN + size as usize;
        need(&data, HEADER_LEN, size as usize)?;
        let header = Record::from_raw(h, data.slice(HEADER_LEN..end));
        header.fields()?; // a broken TES4 is an error right away; after that TES4 fields are assumed parseable
        let entries = parse_entries(&data, end, data.len(), 1)?;
        Ok(Plugin { header, entries })
    }

    /// Write the plugin to bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.header.write(&mut out);
        for e in &self.entries {
            write_entry(e, &mut out);
        }
        out
    }

    /// TES4 flags.
    pub fn flags(&self) -> RecordFlags {
        self.header.header.flags
    }

    /// Visit all records (except TES4) in file order together with the chain of parent groups.
    pub fn visit<'a>(&'a self, mut f: impl FnMut(&[&'a GroupHeader], &'a Record)) {
        fn go<'a>(
            entries: &'a [Entry],
            path: &mut Vec<&'a GroupHeader>,
            f: &mut impl FnMut(&[&'a GroupHeader], &'a Record),
        ) {
            for e in entries {
                match e {
                    Entry::Record(r) => f(path, r),
                    Entry::Group(g) => {
                        path.push(&g.header);
                        go(&g.entries, path, f);
                        path.pop();
                    }
                }
            }
        }
        go(&self.entries, &mut Vec::new(), &mut f);
    }

    /// All records (except TES4) in file order.
    pub fn records(&self) -> Vec<&Record> {
        let mut v = Vec::new();
        self.visit(|_, r| v.push(r));
        v
    }

    /// Mutable record traversal.
    pub fn for_each_record_mut(&mut self, mut f: impl FnMut(&mut Record)) {
        fn go(entries: &mut [Entry], f: &mut impl FnMut(&mut Record)) {
            for e in entries {
                match e {
                    Entry::Record(r) => f(r),
                    Entry::Group(g) => go(&mut g.entries, f),
                }
            }
        }
        go(&mut self.entries, &mut f);
    }
}

/// `depth` is the element level (1 is the top level); a record deeper than [`RecordPath::MAX_DEPTH`] cannot be
/// addressed by the index, so such files are rejected.
fn parse_entries(data: &Bytes, mut p: usize, end: usize, depth: usize) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    while p < end {
        need(&data[..end], p, HEADER_LEN)?;
        let head = &data[p..p + HEADER_LEN];
        if head[0..4] == *Sig::GRUP.as_bytes() {
            if depth >= RecordPath::MAX_DEPTH {
                return Err(Error::TooDeep { offset: p });
            }
            let (gh, size) = GroupHeader::parse(head);
            let gend = p
                .checked_add(size as usize)
                .filter(|&e| e <= end && size as usize >= HEADER_LEN);
            let Some(gend) = gend else {
                return Err(Error::BadGroupSize { offset: p, size });
            };
            let entries = parse_entries(data, p + HEADER_LEN, gend, depth + 1)?;
            out.push(Entry::Group(Group {
                header: gh,
                entries,
            }));
            p = gend;
        } else {
            let (rh, size) = RecordHeader::parse(head);
            let body_start = p + HEADER_LEN;
            need(&data[..end], body_start, size as usize)?;
            let body_end = body_start + size as usize;
            out.push(Entry::Record(Record::from_raw(
                rh,
                data.slice(body_start..body_end),
            )));
            p = body_end;
        }
    }
    Ok(out)
}

fn write_entry(e: &Entry, out: &mut Vec<u8>) {
    match e {
        Entry::Record(r) => r.write(out),
        Entry::Group(g) => {
            let start = out.len();
            g.header.write(0, out);
            for c in &g.entries {
                write_entry(c, out);
            }
            let size = (out.len() - start) as u32;
            out[start + 4..start + 8].copy_from_slice(&size.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, FormId, GroupType};

    fn tiny_plugin() -> Plugin {
        let hedr = {
            let mut v = 1.71f32.to_le_bytes().to_vec();
            v.extend_from_slice(&1u32.to_le_bytes());
            v.extend_from_slice(&0x801u32.to_le_bytes());
            v
        };
        let header = Record::new(
            RecordHeader::new(Sig::TES4, FormId(0)),
            vec![Field::new(Sig::new(b"HEDR"), hedr)],
        );
        let weap = Record::new(
            RecordHeader::new(Sig::new(b"WEAP"), FormId(0x800)),
            vec![Field::new(Sig::new(b"EDID"), b"Sword\0".to_vec())],
        );
        let mut g = Group::new(GroupHeader::new(*b"WEAP", GroupType::Top));
        g.entries.push(Entry::Record(weap));
        Plugin {
            header,
            entries: vec![Entry::Group(g)],
        }
    }

    #[test]
    fn write_parse_write_is_stable() {
        let p = tiny_plugin();
        let bytes = p.to_bytes();
        let back = Plugin::parse(Bytes::from(bytes.clone())).unwrap();
        assert_eq!(back.to_bytes(), bytes);
        let recs = back.records();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].fields().unwrap()[0].data.as_ref(), b"Sword\0");
        // group size = header + record
        let gsize = u32::from_le_bytes(
            bytes[bytes.len() - (24 + 24 + 12) + 4..][..4]
                .try_into()
                .unwrap(),
        );
        assert_eq!(gsize, 24 + 24 + 12);
    }

    #[test]
    fn not_a_plugin() {
        let mut b = tiny_plugin().to_bytes();
        b[0..4].copy_from_slice(b"TES3");
        assert!(matches!(
            Plugin::parse(b.into()),
            Err(Error::NotAPlugin { .. })
        ));
    }

    #[test]
    fn group_overflowing_parent_is_error() {
        let mut b = tiny_plugin().to_bytes();
        let g = b.len() - (24 + 24 + 12);
        b[g + 4..g + 8].copy_from_slice(&1000u32.to_le_bytes());
        assert!(matches!(
            Plugin::parse(b.into()),
            Err(Error::BadGroupSize { .. })
        ));
    }
}
