//! The TES4 record: reading fields and recomputing them on save (docs/formats/plugin.md#tes4).
//!
//! Rule: [`Plugin::refresh_header`] changes only what disagrees with the file contents. If
//! everything matches, TES4 stays as raw bytes, so an untouched plugin is saved byte-exact.

use std::collections::HashSet;
use std::path::Path;

use bytes::Bytes;

use crate::{
    Entry, Error, Field, FormId, GroupType, HEADER_LEN, Plugin, Record, RecordFlags, RecordHeader,
    Result, Sig,
};

const HEDR: Sig = Sig::new(b"HEDR");
const MAST: Sig = Sig::new(b"MAST");
const DATA: Sig = Sig::new(b"DATA");
const ONAM: Sig = Sig::new(b"ONAM");
const INTV: Sig = Sig::new(b"INTV");
const INCC: Sig = Sig::new(b"INCC");
const CELL: Sig = Sig::new(b"CELL");

/// Types whose overrides the CK lists in a master's ONAM (per xEdit for SSE; agreement with Bethesda
/// files verified, see [`Plugin::onam_candidates`]).
pub const ONAM_TYPES: [Sig; 16] = {
    const N: [&[u8; 4]; 16] = [
        b"ACHR", b"DIAL", b"DLBR", b"INFO", b"LAND", b"NAVM", b"PARW", b"PBAR", b"PBEA", b"PCON",
        b"PFLA", b"PGRE", b"PHZD", b"PMIS", b"REFR", b"SCEN",
    ];
    let mut out = [Sig([0; 4]); 16];
    let mut i = 0;
    while i < 16 {
        out[i] = Sig(*N[i]);
        i += 1;
    }
    out
};

/// HEDR contents. The version is stored as f32 bits: 1.70 and 1.71 are compared exactly.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hedr {
    pub version_bits: u32,
    /// Number of records and groups in the file without TES4.
    pub num_records: u32,
    /// The next free object ID (Bethesda masters have garbage in the top byte).
    pub next_object_id: u32,
}

impl Hedr {
    pub const VERSION_170: u32 = 0x3FD9_999A; // 1.70f32
    pub const VERSION_171: u32 = 0x3FDA_E148; // 1.71f32

    pub fn version(&self) -> f32 {
        f32::from_bits(self.version_bits)
    }

    fn parse(d: &[u8]) -> Option<Self> {
        let u = |o: usize| -> Option<u32> {
            Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
        };
        Some(Hedr {
            version_bits: u(0)?,
            num_records: u(4)?,
            next_object_id: u(8)?,
        })
    }

    fn to_bytes(self) -> Vec<u8> {
        let mut v = Vec::with_capacity(12);
        v.extend_from_slice(&self.version_bits.to_le_bytes());
        v.extend_from_slice(&self.num_records.to_le_bytes());
        v.extend_from_slice(&self.next_object_id.to_le_bytes());
        v
    }
}

/// What [`Plugin::refresh_header`] changed.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct HeaderChanges {
    pub num_records: bool,
    pub interior_cells: bool,
    pub onam: bool,
    /// The `OFST` of some world: not a header, but it also goes stale after edits.
    pub offsets: bool,
}

impl HeaderChanges {
    pub fn any(&self) -> bool {
        self.num_records || self.interior_cells || self.onam || self.offsets
    }
}

/// Read only the TES4 record of a file (without the rest of its contents), to build a load order.
pub fn read_header(path: impl AsRef<Path>) -> Result<Record> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut head = [0u8; HEADER_LEN];
    f.read_exact(&mut head)?;
    let (h, size) = RecordHeader::parse(&head);
    if h.sig != Sig::TES4 {
        return Err(Error::NotAPlugin { found: h.sig });
    }
    let have = f.metadata()?.len();
    if u64::from(size) > have {
        return Err(Error::UnexpectedEof {
            offset: HEADER_LEN,
            need: size as usize,
            have: have as usize,
        });
    }
    let mut body = vec![0u8; size as usize];
    f.read_exact(&mut body)?;
    let rec = Record::from_raw(h, Bytes::from(body));
    rec.fields()?;
    Ok(rec)
}

impl Plugin {
    fn header_fields(&self) -> Vec<Field> {
        // `Plugin::parse` and `read_header` have already checked that the TES4 fields parse, and `Fields`
        // need no parsing, so there can be no error here.
        self.header
            .fields()
            .expect("поля TES4 проверены при чтении")
    }

    /// HEDR, if present.
    pub fn hedr(&self) -> Option<Hedr> {
        let f = self.header_fields();
        f.iter()
            .find(|f| f.sig == HEDR)
            .and_then(|f| Hedr::parse(&f.data))
    }

    /// Master names (MAST) in file order, without the trailing `\0`.
    pub fn masters(&self) -> Vec<String> {
        self.header_fields()
            .iter()
            .filter(|f| f.sig == MAST)
            .map(|f| {
                let b = f.data.strip_suffix(b"\0").unwrap_or(&f.data);
                // File names in Skyrim are ASCII/cp1252; non-ASCII bytes in master names have not
                // been seen, lossy is enough to find the file.
                String::from_utf8_lossy(b).into_owned()
            })
            .collect()
    }

    pub fn is_master(&self) -> bool {
        self.flags().has(RecordFlags::ESM)
    }

    pub fn is_light(&self) -> bool {
        self.flags().has(RecordFlags::ESL)
    }

    /// Number of records and groups without TES4: what HEDR should hold.
    pub fn count_records_and_groups(&self) -> u32 {
        fn go(es: &[Entry]) -> u32 {
            es.iter()
                .map(|e| match e {
                    Entry::Record(_) => 1,
                    Entry::Group(g) => 1 + go(&g.entries),
                })
                .sum()
        }
        go(&self.entries)
    }

    /// Number of CELL records in the CELL top group (interiors, own and overrides): what the CK writes to
    /// INCC. Matches INCC in all test files that have it.
    pub fn count_interior_cells(&self) -> u32 {
        fn go(es: &[Entry]) -> u32 {
            es.iter()
                .map(|e| match e {
                    Entry::Record(r) => (r.sig() == CELL) as u32,
                    Entry::Group(g) => go(&g.entries),
                })
                .sum()
        }
        self.entries
            .iter()
            .map(|e| match e {
                Entry::Group(g)
                    if g.header.group_type == GroupType::Top && g.header.label_sig() == CELL =>
                {
                    go(&g.entries)
                }
                _ => 0,
            })
            .sum()
    }

    /// ONAM candidates in file order: overrides (FormID from a master) of the [`ONAM_TYPES`] types,
    /// except those lying directly in a cell's persistent reference group.
    ///
    /// The CK also drops deleted overrides whose original is not in the masters
    /// (in `Dawnguard.esm`, 8 references to forms missing from the current `Update.esm`). This
    /// needs the masters loaded: the exact ONAM is built by `openck_plugins::PluginSet::refresh_header`.
    pub fn onam_candidates(&self) -> Vec<FormId> {
        let masters = self.masters().len() as u32;
        let mut out = Vec::new();
        self.visit(|path, r| {
            let persistent = path
                .last()
                .is_some_and(|g| g.group_type == GroupType::CellPersistent);
            if (r.form_id().master_index() as u32) < masters
                && !persistent
                && ONAM_TYPES.contains(&r.sig())
            {
                out.push(r.form_id());
            }
        });
        out
    }

    /// Bring TES4 in line with the contents: the record count in HEDR, INCC (if the field exists) and
    /// ONAM (masters only); also recompute world `OFST`. `master_has(id)` says whether form `id` (a local FormID of
    /// this
    /// file) is in the loaded masters; without a master set you can pass `|_| true`.
    ///
    /// The CK's ONAM order cannot be reproduced (it looks like a hash table traversal), so ONAM
    /// is rewritten only if the **set** of FormIDs changed; the new one is written in ascending order, as
    /// xEdit does. Next object ID, INTV, MAST are not touched here.
    pub fn refresh_header(&mut self, master_has: impl Fn(FormId) -> bool) -> HeaderChanges {
        let mut fields = self.header_fields();
        let mut ch = HeaderChanges::default();

        let count = self.count_records_and_groups();
        if let Some(f) = fields.iter_mut().find(|f| f.sig == HEDR)
            && let Some(mut h) = Hedr::parse(&f.data)
            && h.num_records != count
        {
            h.num_records = count;
            f.data = h.to_bytes().into();
            ch.num_records = true;
        }

        let incc = self.count_interior_cells();
        if let Some(f) = fields.iter_mut().find(|f| f.sig == INCC)
            && f.data.get(..4) != Some(&incc.to_le_bytes()[..])
        {
            f.data = incc.to_le_bytes().to_vec().into();
            ch.interior_cells = true;
        }

        if self.is_master() {
            let mut want: Vec<u32> = self
                .onam_candidates()
                .into_iter()
                .filter(|&id| master_has(id))
                .map(|id| id.0)
                .collect();
            want.sort_unstable();
            want.dedup();
            let pos = fields.iter().position(|f| f.sig == ONAM);
            let have: HashSet<u32> = pos
                .map(|p| {
                    fields[p]
                        .data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| u32::from_le_bytes(*c))
                        .collect()
                })
                .unwrap_or_default();
            let same = have.len() == want.len() && want.iter().all(|id| have.contains(id));
            if !same {
                ch.onam = true;
                let data: Vec<u8> = want.iter().flat_map(|id| id.to_le_bytes()).collect();
                match (pos, data.is_empty()) {
                    (Some(p), true) => {
                        fields.remove(p);
                    }
                    (Some(p), false) => fields[p].data = data.into(),
                    (None, true) => {}
                    (None, false) => {
                        // after the last MAST/DATA pair, otherwise after HEDR/CNAM/SNAM, before INTV
                        let at = fields
                            .iter()
                            .rposition(|f| f.sig == MAST || f.sig == DATA)
                            .map(|p| p + 1)
                            .or_else(|| fields.iter().position(|f| f.sig == INTV || f.sig == INCC))
                            .unwrap_or(fields.len());
                        fields.insert(at, Field::new(ONAM, data));
                    }
                }
            }
        }

        if ch.any() {
            self.header.set_fields(fields);
        }
        ch.offsets = self.refresh_offsets();
        ch
    }

    /// Handing out new object IDs for this file's forms.
    pub fn object_ids(&self) -> ObjectIds {
        let masters = self.masters().len() as u32;
        let mut used = HashSet::new();
        self.visit(|_, r| {
            if r.form_id().master_index() as u32 == masters {
                used.insert(r.form_id().object_id());
            }
        });
        let hedr_next = self.hedr().map_or(0, |h| h.next_object_id & 0x00FF_FFFF);
        let (min, max) = if self.is_light() {
            (ObjectIds::FIRST, ObjectIds::LIGHT_MAX)
        } else {
            (ObjectIds::FIRST, 0x00FF_FFFF)
        };
        ObjectIds {
            prefix: masters << 24,
            used,
            next: hedr_next.max(min),
            min,
            max,
        }
    }

    /// Write next object ID to HEDR (after handing out IDs via [`ObjectIds`]).
    pub fn set_next_object_id(&mut self, next: u32) {
        let mut fields = self.header_fields();
        if let Some(f) = fields.iter_mut().find(|f| f.sig == HEDR)
            && let Some(mut h) = Hedr::parse(&f.data)
            && h.next_object_id != next
        {
            h.next_object_id = next;
            f.data = h.to_bytes().into();
            self.header.set_fields(fields);
        }
    }
}

/// Handing out free object IDs. Numbers of existing forms are not touched; only never-used ones are
/// handed out, starting from next object ID in HEDR.
#[derive(Clone, Debug)]
pub struct ObjectIds {
    prefix: u32,
    used: HashSet<u32>,
    next: u32,
    min: u32,
    max: u32,
}

impl ObjectIds {
    /// The first object ID the CK gives to new forms. ⚠ With HEDR 1.71 smaller ones are allowed too
    /// (docs/formats/plugin.md#formid-и-esl), but we do not hand them out by default.
    pub const FIRST: u32 = 0x800;
    /// The last object ID of a light plugin.
    pub const LIGHT_MAX: u32 = 0xFFF;

    /// The next free FormID (local, with the "this file" index); `None` means the range is exhausted.
    pub fn alloc(&mut self) -> Option<FormId> {
        let start = self.next.max(self.min);
        let mut id = start;
        loop {
            if id > self.max {
                // the tail is exhausted: look for holes from the start of the range
                id = self.min;
            }
            if !self.used.contains(&id) {
                self.used.insert(id);
                self.next = id + 1;
                return Some(FormId(self.prefix | id));
            }
            id += 1;
            if id == start {
                return None;
            }
        }
    }

    /// The value for HEDR next object ID.
    pub fn next(&self) -> u32 {
        self.next
    }

    /// How many IDs are still free in the range.
    pub fn remaining(&self) -> u32 {
        let in_range = self
            .used
            .iter()
            .filter(|&&id| id >= self.min && id <= self.max)
            .count() as u32;
        (self.max - self.min + 1) - in_range
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Group, GroupHeader};

    fn hedr(n: u32, next: u32) -> Field {
        Field::new(
            HEDR,
            Hedr {
                version_bits: Hedr::VERSION_171,
                num_records: n,
                next_object_id: next,
            }
            .to_bytes(),
        )
    }

    fn master_with_override() -> Plugin {
        let mut h = RecordHeader::new(Sig::TES4, FormId(0));
        h.flags.set(RecordFlags::ESM, true);
        let header = Record::new(
            h,
            vec![
                hedr(99, 0x800),
                Field::new(MAST, b"Skyrim.esm\0".to_vec()),
                Field::new(DATA, vec![0; 8]),
                Field::new(INTV, 1u32.to_le_bytes().to_vec()),
                Field::new(INCC, 7u32.to_le_bytes().to_vec()),
            ],
        );
        let rec = |sig: &[u8; 4], id: u32| {
            Entry::Record(Record::new(
                RecordHeader::new(Sig::new(sig), FormId(id)),
                vec![],
            ))
        };
        let mut cell_g = Group::new(GroupHeader::new(*b"CELL", GroupType::Top));
        cell_g.entries.push(rec(b"CELL", 0x0100_0800));
        let mut temp = Group::new(GroupHeader::new([0; 4], GroupType::CellTemporary));
        temp.entries.push(rec(b"REFR", 0x0000_1234)); // override → ONAM
        temp.entries.push(rec(b"REFR", 0x0100_0801)); // own → no
        let mut pers = Group::new(GroupHeader::new([0; 4], GroupType::CellPersistent));
        pers.entries.push(rec(b"REFR", 0x0000_5678)); // persistent override → no
        cell_g.entries.push(Entry::Group(temp));
        cell_g.entries.push(Entry::Group(pers));
        Plugin {
            header,
            entries: vec![Entry::Group(cell_g)],
        }
    }

    #[test]
    fn refresh_fixes_counts_and_adds_onam() {
        let mut p = master_with_override();
        let ch = p.refresh_header(|_| true);
        assert_eq!(
            ch,
            HeaderChanges {
                num_records: true,
                interior_cells: true,
                onam: true,
                offsets: false,
            }
        );
        assert_eq!(p.hedr().unwrap().num_records, 1 + 1 + 2 + 3);
        let f = p.header.fields().unwrap();
        let names: Vec<String> = f.iter().map(|f| f.sig.to_string()).collect();
        assert_eq!(names, ["HEDR", "MAST", "DATA", "ONAM", "INTV", "INCC"]);
        assert_eq!(f[3].data.as_ref(), &0x1234u32.to_le_bytes());
        assert_eq!(f[5].data.as_ref(), &1u32.to_le_bytes());
        // calling again changes nothing
        assert!(!p.refresh_header(|_| true).any());
        // the form disappeared from the master → ONAM is removed
        assert!(p.refresh_header(|_| false).onam);
        assert!(!p.header.fields().unwrap().iter().any(|f| f.sig == ONAM));
    }

    #[test]
    fn untouched_header_stays_raw() {
        let mut p = master_with_override();
        p.refresh_header(|_| true);
        let bytes = p.to_bytes();
        let mut again = Plugin::parse(bytes.clone().into()).unwrap();
        assert!(!again.refresh_header(|_| true).any());
        assert!(!again.header.is_body_modified());
        assert_eq!(again.to_bytes(), bytes);
    }

    #[test]
    fn object_ids_skip_used_and_wrap() {
        let p = master_with_override();
        let mut ids = p.object_ids();
        assert_eq!(ids.alloc(), Some(FormId(0x0100_0802))); // 800, 801 are taken
        assert_eq!(ids.next(), 0x803);
        let mut light = ObjectIds {
            prefix: 0x0100_0000,
            used: (0x800..0xFFF).collect(),
            next: 0xFFF,
            min: 0x800,
            max: 0xFFF,
        };
        assert_eq!(light.remaining(), 1);
        assert_eq!(light.alloc(), Some(FormId(0x0100_0FFF)));
        assert_eq!(light.alloc(), None);
    }
}
