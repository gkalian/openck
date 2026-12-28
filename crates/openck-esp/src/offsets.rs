//! World cell offset table (`WRLD`/`OFST`), docs/formats/plugin.md#ofst.
//!
//! One `u32` per cell of the `NAM0`…`NAM9` rectangle, row by row from south to north: the offset of the CELL record
//! from
//! **the start of the WRLD record** in the same file, 0 means the cell is not in the file. Any edit of the world's
//! children shifts records, so the table is recomputed before saving. Where there was no table, none appears.

use std::collections::HashMap;

use crate::{Entry, Field, GroupType, HEADER_LEN, Plugin, Record, Sig, cell_grid};

const WRLD: Sig = Sig(*b"WRLD");
const CELL: Sig = Sig(*b"CELL");
const OFST: Sig = Sig(*b"OFST");
const NAM0: Sig = Sig(*b"NAM0");
const NAM9: Sig = Sig(*b"NAM9");

/// A world cannot have more cells: the bounds are broken.
const MAX_CELLS: i64 = 1 << 24;

fn size(e: &Entry) -> usize {
    match e {
        Entry::Record(r) => r.encoded_len(),
        Entry::Group(g) => HEADER_LEN + g.entries.iter().map(size).sum::<usize>(),
    }
}

/// Cell offsets within the world children group. The world's persistent cell lies outside the blocks and is not
/// included.
fn cells(es: &[Entry], mut at: usize, in_block: bool, out: &mut HashMap<(i32, i32), Vec<u32>>) {
    for e in es {
        match e {
            Entry::Record(r) if in_block && r.sig() == CELL => {
                if let Ok(Some(xy)) = cell_grid(r) {
                    out.entry(xy).or_default().push(at as u32);
                }
            }
            Entry::Group(g)
                if matches!(
                    g.header.group_type,
                    GroupType::ExteriorBlock | GroupType::ExteriorSubBlock
                ) =>
            {
                cells(&g.entries, at + HEADER_LEN, true, out)
            }
            _ => {}
        }
        at += size(e);
    }
}

fn bounds(fields: &[Field], sig: Sig) -> Option<(i64, i64)> {
    let d = &fields.iter().find(|f| f.sig == sig)?.data;
    let f = |i: usize| -> Option<i64> {
        let v = f32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?);
        v.is_finite().then_some((v / 4096.0).floor() as i64)
    };
    Some((f(0)?, f(4)?))
}

/// The table of world `w` with children `children`; `None` means the world bounds are unset or broken.
fn table(w: &Record, fields: &[Field], children: &[Entry]) -> Option<Vec<u8>> {
    let ((x0, y0), (x1, y1)) = (bounds(fields, NAM0)?, bounds(fields, NAM9)?);
    let (width, height) = (
        x1.checked_sub(x0)?.checked_add(1)?,
        y1.checked_sub(y0)?.checked_add(1)?,
    );
    if width <= 0 || height <= 0 || width.checked_mul(height)? > MAX_CELLS {
        return None;
    }
    let mut found = HashMap::new();
    cells(children, w.encoded_len() + HEADER_LEN, false, &mut found);
    let old = fields.iter().find(|f| f.sig == OFST);
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for i in 0..width * height {
        let xy = ((x0 + i % width) as i32, (y0 + i / width) as i32);
        let v = match found.get(&xy).map(Vec::as_slice) {
            None => 0,
            // Two records at one place: if the old table pointed to one of them, keep it.
            Some(list) => old
                .and_then(|f| f.data.get(out.len()..out.len() + 4))
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .filter(|v| list.contains(v))
                .unwrap_or(list[0]),
        };
        out.extend_from_slice(&v.to_le_bytes());
    }
    Some(out)
}

impl Plugin {
    /// Recompute the `OFST` of worlds that have one and where it disagrees with the file. Without world bounds the
    /// table
    /// cannot be built, so it is removed. Returns whether anything changed.
    pub fn refresh_offsets(&mut self) -> bool {
        let mut changed = false;
        for e in &mut self.entries {
            let Entry::Group(top) = e else { continue };
            if top.header.group_type != GroupType::Top || top.header.label_sig() != WRLD {
                continue;
            }
            for i in 0..top.entries.len() {
                let (head, tail) = top.entries.split_at_mut(i + 1);
                let Entry::Record(w) = &mut head[i] else {
                    continue;
                };
                let children: &[Entry] = match tail.first() {
                    Some(Entry::Group(g))
                        if g.header.group_type == GroupType::WorldChildren
                            && g.header.label_form_id() == w.form_id() =>
                    {
                        &g.entries
                    }
                    _ => &[],
                };
                changed |= refresh_world(w, children);
            }
        }
        changed
    }
}

fn refresh_world(w: &mut Record, children: &[Entry]) -> bool {
    let mut changed = false;
    // For a compressed record a new table changes its length and with it all offsets: repeat until it converges.
    for _ in 0..8 {
        let Ok(mut fields) = w.fields() else {
            return changed;
        };
        let Some(at) = fields.iter().position(|f| f.sig == OFST) else {
            return changed;
        };
        match table(w, &fields, children) {
            Some(t) if fields[at].data == t => return changed,
            Some(t) => fields[at] = Field::new(OFST, t),
            None => {
                fields.remove(at);
            }
        }
        w.set_fields(fields);
        changed = true;
    }
    if let Ok(mut fields) = w.fields() {
        fields.retain(|f| f.sig != OFST);
        w.set_fields(fields);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CellPlace, FormId, RecordFlags, RecordHeader};
    use bytes::Bytes;

    fn rec(sig: &[u8; 4], id: u32, fields: Vec<Field>) -> Record {
        Record::new(RecordHeader::new(Sig(*sig), FormId(id)), fields)
    }

    fn vec2(x: f32, y: f32) -> Vec<u8> {
        [x.to_le_bytes(), y.to_le_bytes()].concat()
    }

    fn cell(id: u32, x: i32, y: i32) -> Record {
        let xclc = [x.to_le_bytes(), y.to_le_bytes(), [0; 4]].concat();
        rec(b"CELL", id, vec![Field::new(Sig(*b"XCLC"), xclc)])
    }

    fn plugin(flags: u32, bounds: bool) -> Plugin {
        let mut bytes = Vec::new();
        rec(b"TES4", 0, vec![]).write(&mut bytes);
        let mut p = Plugin::parse(Bytes::from(bytes)).unwrap();
        let mut f = Vec::new();
        if bounds {
            f.push(Field::new(NAM0, vec2(-4096.0, 0.0)));
            f.push(Field::new(NAM9, vec2(4096.0, 4096.0)));
        }
        f.push(Field::new(OFST, vec![7u8; 24]));
        let mut w = rec(b"WRLD", 0x800, f);
        w.header.flags.set(flags, true);
        p.insert_record(w).unwrap();
        let world = FormId(0x800);
        p.insert_cell(cell(0x801, 0, 0), None, CellPlace::WorldPersistent { world })
            .unwrap();
        for (id, x, y) in [(0x802, 1, 1), (0x803, -1, 0)] {
            p.insert_cell(cell(id, x, y), None, CellPlace::Exterior { world, x, y })
                .unwrap();
        }
        p
    }

    /// The file bytes at the table's offsets must hold the records of the right cells.
    fn verify(p: &Plugin) {
        let b = p.to_bytes();
        // The first "WRLD" is the top group label, the second the record itself.
        let w = b.windows(4).enumerate().filter(|(_, s)| s == b"WRLD");
        let w = w.map(|(i, _)| i).nth(1).unwrap();
        let f = p.find_record(FormId(0x800)).unwrap().fields().unwrap();
        let t: Vec<u32> = f
            .iter()
            .find(|f| f.sig == OFST)
            .unwrap()
            .data
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(t.len(), 6);
        for (i, want) in [(0usize, 0x803u32), (5, 0x802)] {
            let at = w + t[i] as usize;
            assert_eq!(&b[at..at + 4], b"CELL");
            assert_eq!(b[at + 12..at + 16], want.to_le_bytes());
        }
        assert_eq!(t[1..5], [0; 4]);
    }

    #[test]
    fn recomputed_and_stable() {
        for flags in [0, RecordFlags::COMPRESSED] {
            let mut p = plugin(flags, true);
            assert!(p.refresh_offsets());
            verify(&p);
            assert!(!p.refresh_offsets());
            p.remove_record(FormId(0x803)).unwrap();
            assert!(p.refresh_header(|_| true).offsets);
        }
    }

    #[test]
    fn removed_without_bounds() {
        let mut p = plugin(0, false);
        assert!(p.refresh_offsets());
        let f = p.find_record(FormId(0x800)).unwrap().fields().unwrap();
        assert!(f.iter().all(|f| f.sig != OFST));
        assert!(!p.refresh_offsets());
    }
}
