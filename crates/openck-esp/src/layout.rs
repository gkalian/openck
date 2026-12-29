//! Layout of hierarchical groups: CELL by blocks and subblocks, cell children (G6 → G8/G9), world
//! children (G1) and topic children (G7); inserting and removing records while keeping the CK layout.
//!
//! The rules are verified on all test plugins (docs/formats/plugin.md#заголовок-группы-24-байта):
//! - interior: block = objectID % 10, subblock = (objectID / 10) % 10 (objectID without the master index);
//! - exterior: block = floor(X/32), floor(Y/32), subblock = floor(X/8), floor(Y/8) from `XCLC`;
//! - blocks and subblocks go in ascending order of the label read as u32 (that is, by (x, y) as u16:
//!   negative after positive); cells within a subblock in ascending FormID order;
//! - inside G8/G9, top groups and G7 the CK order is the order of its hash tables and cannot be reproduced:
//!   the existing order is kept, new entries are appended at the end (LAND and NAVM at the start of G9, as in
//!   Bethesda masters).
//!
//! New groups get zero `vc_stamp`/`vc_info`/`unknown` (in the CK the last one is garbage from memory).
//! FormID uniqueness across the whole file is checked by the caller (model/plugin set): only the
//! target group is checked here, so that bulk insertion is not quadratic.

use crate::{Entry, Error, FormId, Group, GroupHeader, GroupType, Plugin, Record, Result, Sig};
use openck_lang::pick;

/// Skyrim placed reference types (they live in cell G8/G9).
pub const REF_TYPES: [Sig; 10] = [
    Sig(*b"REFR"),
    Sig(*b"ACHR"),
    Sig(*b"PGRE"),
    Sig(*b"PMIS"),
    Sig(*b"PARW"),
    Sig(*b"PBEA"),
    Sig(*b"PFLA"),
    Sig(*b"PCON"),
    Sig(*b"PBAR"),
    Sig(*b"PHZD"),
];

const CELL: Sig = Sig(*b"CELL");
const WRLD: Sig = Sig(*b"WRLD");
const DIAL: Sig = Sig(*b"DIAL");
const INFO: Sig = Sig(*b"INFO");
const LAND: Sig = Sig(*b"LAND");
const NAVM: Sig = Sig(*b"NAVM");
const XCLC: Sig = Sig(*b"XCLC");

/// Records that live not in the top group of their type but inside child groups.
pub fn is_nested_type(sig: Sig) -> bool {
    REF_TYPES.contains(&sig) || [CELL, INFO, LAND, NAVM].contains(&sig)
}

/// Where a cell lies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellPlace {
    /// Interior: CELL top group → block → subblock.
    Interior,
    /// An exterior cell of world `world` with `XCLC` coordinates.
    Exterior { world: FormId, x: i32, y: i32 },
    /// The persistent ("world") cell of a world: first in G1, before the blocks.
    WorldPersistent { world: FormId },
}

/// A cell's reference group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RefGroup {
    /// G8: persistent references.
    Persistent,
    /// G9: temporary references, LAND, NAVM.
    Temporary,
}

impl RefGroup {
    fn group_type(self) -> GroupType {
        match self {
            RefGroup::Persistent => GroupType::CellPersistent,
            RefGroup::Temporary => GroupType::CellTemporary,
        }
    }
}

/// A removed record and its child group (G6 of CELL, G1 of WRLD, G7 of DIAL), if there was one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Removed {
    pub record: Record,
    pub children: Option<Group>,
}

/// Interior block and subblock number.
pub fn interior_block(cell: FormId) -> (i32, i32) {
    let o = cell.object_id();
    ((o % 10) as i32, ((o / 10) % 10) as i32)
}

/// Exterior block and subblock `((bx, by), (sx, sy))` for cell `(x, y)`.
pub fn exterior_block(x: i32, y: i32) -> ((i16, i16), (i16, i16)) {
    (
        (x.div_euclid(32) as i16, y.div_euclid(32) as i16),
        (x.div_euclid(8) as i16, y.div_euclid(8) as i16),
    )
}

/// Cell coordinates from `XCLC` (`None` if there is no such subrecord, i.e. an interior).
pub fn cell_grid(cell: &Record) -> Result<Option<(i32, i32)>> {
    let fields = cell.fields()?;
    let Some(f) = fields.iter().find(|f| f.sig == XCLC) else {
        return Ok(None);
    };
    if f.data.len() < 8 {
        return Err(Error::BadField {
            offset: 0,
            message: pick("XCLC is shorter than 8 bytes", "XCLC короче 8 байт"),
        });
    }
    let x = i32::from_le_bytes(f.data[0..4].try_into().unwrap());
    let y = i32::from_le_bytes(f.data[4..8].try_into().unwrap());
    Ok(Some((x, y)))
}

impl GroupHeader {
    /// Exterior block/subblock header: on disk the label is Y, then X.
    pub fn grid(x: i16, y: i16, group_type: GroupType) -> Self {
        let mut l = [0u8; 4];
        l[..2].copy_from_slice(&y.to_le_bytes());
        l[2..].copy_from_slice(&x.to_le_bytes());
        GroupHeader::new(l, group_type)
    }

    /// Header of a group with a FormID label (G1, G6–G9).
    pub fn of_form(id: FormId, group_type: GroupType) -> Self {
        GroupHeader::new(id.0.to_le_bytes(), group_type)
    }

    fn label_u32(&self) -> u32 {
        u32::from_le_bytes(self.label)
    }
}

/// Child group type for a record of the given type.
fn child_group_type(sig: Sig) -> Option<GroupType> {
    match sig {
        CELL => Some(GroupType::CellChildren),
        WRLD => Some(GroupType::WorldChildren),
        DIAL => Some(GroupType::TopicChildren),
        _ => None,
    }
}

fn is_child_of(e: Option<&Entry>, r: &Record) -> bool {
    matches!(e, Some(Entry::Group(g))
        if Some(g.header.group_type) == child_group_type(r.sig())
            && g.header.label_form_id() == r.form_id())
}

fn as_group(e: &mut Entry) -> &mut Group {
    match e {
        Entry::Group(g) => g,
        Entry::Record(_) => unreachable!("ожидалась группа"),
    }
}

/// The group with this type and label in `es`; if missing, it is created before the first group of the same
/// type with a larger label (u32), otherwise at the end.
fn sorted_group(es: &mut Vec<Entry>, h: GroupHeader) -> &mut Group {
    let same = |e: &Entry| matches!(e, Entry::Group(g) if g.header.group_type == h.group_type);
    let pos = match es
        .iter()
        .position(|e| same(e) && matches!(e, Entry::Group(g) if g.header.label == h.label))
    {
        Some(p) => p,
        None => {
            let at = es
                .iter()
                .position(|e| {
                    same(e) && matches!(e, Entry::Group(g) if g.header.label_u32() > h.label_u32())
                })
                .unwrap_or(es.len());
            es.insert(at, Entry::Group(Group::new(h)));
            at
        }
    };
    as_group(&mut es[pos])
}

/// The child group of record `es[i]`: the next element; created if missing.
fn children_after(es: &mut Vec<Entry>, i: usize) -> &mut Group {
    let Entry::Record(r) = &es[i] else {
        unreachable!("ожидалась запись")
    };
    if !is_child_of(es.get(i + 1), r) {
        let t = child_group_type(r.sig()).expect("запись без групп-детей");
        let h = GroupHeader::of_form(r.form_id(), t);
        es.insert(i + 1, Entry::Group(Group::new(h)));
    }
    as_group(&mut es[i + 1])
}

/// Insert a CELL (and its G6) into a subblock's cell list in ascending FormID order.
fn insert_cell_sorted(es: &mut Vec<Entry>, cell: Record, children: Option<Group>) -> Result<()> {
    let id = cell.form_id();
    let mut at = es.len();
    for (i, e) in es.iter().enumerate() {
        if let Entry::Record(r) = e {
            if r.form_id() == id {
                return Err(Error::DuplicateForm { form_id: id.0 });
            }
            if r.form_id().0 > id.0 {
                at = i;
                break;
            }
        }
    }
    es.insert(at, Entry::Record(cell));
    if let Some(g) = children {
        es.insert(at + 1, Entry::Group(g));
    }
    Ok(())
}

fn check_no_dup(es: &[Entry], id: FormId) -> Result<()> {
    if es
        .iter()
        .any(|e| matches!(e, Entry::Record(r) if r.form_id() == id))
    {
        return Err(Error::DuplicateForm { form_id: id.0 });
    }
    Ok(())
}

fn wrong_place(r: &Record, message: &'static str) -> Error {
    Error::WrongPlace {
        sig: r.sig(),
        form_id: r.form_id().0,
        message,
    }
}

/// Path (`entries` indices per level) to record `id`.
fn find(es: &[Entry], id: FormId, path: &mut Vec<usize>) -> bool {
    for (i, e) in es.iter().enumerate() {
        path.push(i);
        match e {
            Entry::Record(r) if r.form_id() == id => return true,
            Entry::Group(g) if find(&g.entries, id, path) => return true,
            _ => {}
        }
        path.pop();
    }
    false
}

fn entries_at_mut<'a>(mut es: &'a mut Vec<Entry>, path: &[usize]) -> &'a mut Vec<Entry> {
    for &i in path {
        es = &mut as_group(&mut es[i]).entries;
    }
    es
}

impl Plugin {
    /// Append a record of a regular type to the end of its top group (the group is created at its canonical
    /// place). CELL, references, LAND, NAVM, INFO are not inserted this way; they have their own methods.
    pub fn insert_record(&mut self, rec: Record) -> Result<()> {
        if is_nested_type(rec.sig()) {
            return Err(wrong_place(
                &rec,
                pick("records of this type lie in a nested group", "запись этого типа лежит во вложенной группе"),
            ));
        }
        let top = self.top_group_mut(rec.sig());
        check_no_dup(&top.entries, rec.form_id())?;
        top.entries.push(Entry::Record(rec));
        Ok(())
    }

    /// Insert a cell at its place in the CK layout. `children` is its G6 (when moving a cell);
    /// the label must match the cell FormID.
    pub fn insert_cell(
        &mut self,
        cell: Record,
        children: Option<Group>,
        place: CellPlace,
    ) -> Result<()> {
        if cell.sig() != CELL {
            return Err(wrong_place(&cell, pick("a CELL is expected", "ожидалась CELL")));
        }
        if let Some(g) = &children
            && (g.header.group_type != GroupType::CellChildren
                || g.header.label_form_id() != cell.form_id())
        {
            return Err(wrong_place(&cell, pick("the child group belongs to another cell", "группа-дети не от этой ячейки")));
        }
        match place {
            CellPlace::Interior => {
                let (b, s) = interior_block(cell.form_id());
                let top = self.top_group_mut(CELL);
                let blk = sorted_group(
                    &mut top.entries,
                    GroupHeader::new(b.to_le_bytes(), GroupType::InteriorBlock),
                );
                let sub = sorted_group(
                    &mut blk.entries,
                    GroupHeader::new(s.to_le_bytes(), GroupType::InteriorSubBlock),
                );
                insert_cell_sorted(&mut sub.entries, cell, children)
            }
            CellPlace::Exterior { world, x, y } => {
                let ((bx, by), (sx, sy)) = exterior_block(x, y);
                let g1 = self.world_children_mut(world)?;
                let blk = sorted_group(
                    &mut g1.entries,
                    GroupHeader::grid(bx, by, GroupType::ExteriorBlock),
                );
                let sub = sorted_group(
                    &mut blk.entries,
                    GroupHeader::grid(sx, sy, GroupType::ExteriorSubBlock),
                );
                insert_cell_sorted(&mut sub.entries, cell, children)
            }
            CellPlace::WorldPersistent { world } => {
                let g1 = self.world_children_mut(world)?;
                if g1.entries.iter().any(|e| matches!(e, Entry::Record(_))) {
                    return Err(wrong_place(&cell, pick("the world already has a persistent cell",
                        "у мира уже есть постоянная ячейка")));
                }
                g1.entries.insert(0, Entry::Record(cell));
                if let Some(g) = children {
                    g1.entries.insert(1, Entry::Group(g));
                }
                Ok(())
            }
        }
    }

    /// G1 of world `world` (created right after the WRLD record). An error if WRLD is not in the file:
    /// to edit a master's cells, first add a copy (override) of its WRLD.
    pub fn world_children_mut(&mut self, world: FormId) -> Result<&mut Group> {
        let top = self
            .entries
            .iter_mut()
            .find_map(|e| match e {
                Entry::Group(g)
                    if g.header.group_type == GroupType::Top && g.header.label_sig() == WRLD =>
                {
                    Some(g)
                }
                _ => None,
            })
            .ok_or(Error::ParentNotFound {
                sig: WRLD,
                form_id: world.0,
            })?;
        let i = top
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Record(r) if r.sig() == WRLD && r.form_id() == world))
            .ok_or(Error::ParentNotFound {
                sig: WRLD,
                form_id: world.0,
            })?;
        Ok(children_after(&mut top.entries, i))
    }

    /// The reference group of cell `cell` (G6 and G8/G9 are created as needed: G8 before G9).
    pub fn cell_refs_mut(&mut self, cell: FormId, kind: RefGroup) -> Result<&mut Group> {
        let mut path = Vec::new();
        let found = find(&self.entries, cell, &mut path)
            && matches!(self.record_by_vec_path(&path), Some(r) if r.sig() == CELL);
        if !found {
            return Err(Error::ParentNotFound {
                sig: CELL,
                form_id: cell.0,
            });
        }
        let (i, parent) = path.split_last().unwrap();
        let es = entries_at_mut(&mut self.entries, parent);
        let g6 = children_after(es, *i);
        let t = kind.group_type();
        let pos = match g6
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Group(g) if g.header.group_type == t))
        {
            Some(p) => p,
            None => {
                let at = g6
                    .entries
                    .iter()
                    .position(|e| matches!(e, Entry::Group(g) if g.header.group_type.to_raw() > t.to_raw()))
                    .unwrap_or(g6.entries.len());
                g6.entries
                    .insert(at, Entry::Group(Group::new(GroupHeader::of_form(cell, t))));
                at
            }
        };
        Ok(as_group(&mut g6.entries[pos]))
    }

    /// Insert a reference, LAND or NAVM into a cell. LAND goes first, NAVM after LAND and other
    /// NAVM (as in Bethesda masters), everything else at the end of the group.
    pub fn insert_ref(&mut self, cell: FormId, kind: RefGroup, rec: Record) -> Result<()> {
        let sig = rec.sig();
        if !(REF_TYPES.contains(&sig) || sig == LAND || sig == NAVM) {
            return Err(wrong_place(
                &rec,
                pick("only references, LAND and NAVM go into a cell", "в ячейку кладутся только ссылки, LAND и NAVM"),
            ));
        }
        let g = self.cell_refs_mut(cell, kind)?;
        check_no_dup(&g.entries, rec.form_id())?;
        let at = match sig {
            LAND => 0,
            NAVM => g
                .entries
                .iter()
                .position(|e| !matches!(e, Entry::Record(r) if r.sig() == LAND || r.sig() == NAVM))
                .unwrap_or(g.entries.len()),
            _ => g.entries.len(),
        };
        g.entries.insert(at, Entry::Record(rec));
        Ok(())
    }

    /// Insert an INFO into topic `dial` (G7 is created right after DIAL): after INFO `after` or at the
    /// end. ⚠ In Skyrim the response order is also set by PNAM ("previous response"); the model maintains it.
    pub fn insert_info(&mut self, dial: FormId, info: Record, after: Option<FormId>) -> Result<()> {
        if info.sig() != INFO {
            return Err(wrong_place(&info, pick("an INFO is expected", "ожидалась INFO")));
        }
        let not_found = Error::ParentNotFound {
            sig: DIAL,
            form_id: dial.0,
        };
        let top = self
            .entries
            .iter_mut()
            .find_map(|e| match e {
                Entry::Group(g)
                    if g.header.group_type == GroupType::Top && g.header.label_sig() == DIAL =>
                {
                    Some(g)
                }
                _ => None,
            })
            .ok_or(not_found)?;
        let i = top
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Record(r) if r.sig() == DIAL && r.form_id() == dial))
            .ok_or(Error::ParentNotFound {
                sig: DIAL,
                form_id: dial.0,
            })?;
        let g7 = children_after(&mut top.entries, i);
        check_no_dup(&g7.entries, info.form_id())?;
        let at = match after {
            None => g7.entries.len(),
            Some(a) => {
                g7.entries
                    .iter()
                    .position(|e| matches!(e, Entry::Record(r) if r.form_id() == a))
                    .ok_or(Error::ParentNotFound {
                        sig: INFO,
                        form_id: a.0,
                    })?
                    + 1
            }
        };
        g7.entries.insert(at, Entry::Record(info));
        Ok(())
    }

    /// Remove a record (the first with this FormID) together with its child group; ancestor groups left
    /// empty (up to the top) are removed too. Empty groups that were already in the file
    /// are left alone.
    pub fn remove_record(&mut self, id: FormId) -> Option<Removed> {
        let mut path = Vec::new();
        if !find(&self.entries, id, &mut path) {
            return None;
        }
        let (i, parent) = path.split_last().unwrap();
        let es = entries_at_mut(&mut self.entries, parent);
        let Entry::Record(record) = es.remove(*i) else {
            unreachable!()
        };
        let children = if is_child_of(es.get(*i), &record) {
            match es.remove(*i) {
                Entry::Group(g) => Some(g),
                Entry::Record(_) => unreachable!(),
            }
        } else {
            None
        };
        for depth in (1..=parent.len()).rev() {
            let gpath = &path[..depth];
            let (gi, gparent) = gpath.split_last().unwrap();
            let es = entries_at_mut(&mut self.entries, gparent);
            if as_group(&mut es[*gi]).entries.is_empty() {
                es.remove(*gi);
            } else {
                break;
            }
        }
        Some(Removed { record, children })
    }

    /// Record by FormID (linear search; for many queries use [`Plugin::index`]).
    pub fn find_record(&self, id: FormId) -> Option<&Record> {
        let mut path = Vec::new();
        if find(&self.entries, id, &mut path) {
            self.record_by_vec_path(&path)
        } else {
            None
        }
    }

    fn record_by_vec_path(&self, path: &[usize]) -> Option<&Record> {
        let (last, groups) = path.split_last()?;
        let mut es = &self.entries;
        for &i in groups {
            match es.get(i)? {
                Entry::Group(g) => es = &g.entries,
                Entry::Record(_) => return None,
            }
        }
        match es.get(*last)? {
            Entry::Record(r) => Some(r),
            Entry::Group(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, RecordHeader};

    fn rec(sig: &[u8; 4], id: u32) -> Record {
        Record::new(RecordHeader::new(Sig::new(sig), FormId(id)), vec![])
    }

    fn ext_cell(id: u32, x: i32, y: i32) -> Record {
        let mut d = Vec::new();
        d.extend_from_slice(&x.to_le_bytes());
        d.extend_from_slice(&y.to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        Record::new(
            RecordHeader::new(CELL, FormId(id)),
            vec![Field::new(XCLC, d)],
        )
    }

    fn empty() -> Plugin {
        Plugin {
            header: rec(b"TES4", 0),
            entries: vec![],
        }
    }

    /// The tree as a string: "type:label[...]" for groups and "SIG:id" for records.
    fn shape(es: &[Entry]) -> String {
        es.iter()
            .map(|e| match e {
                Entry::Record(r) => format!("{}:{:X}", r.sig(), r.form_id().0),
                Entry::Group(g) => {
                    let l = match g.header.group_type {
                        GroupType::Top => g.header.label_sig().to_string(),
                        GroupType::ExteriorBlock | GroupType::ExteriorSubBlock => {
                            let (x, y) = g.header.label_grid();
                            format!("{x},{y}")
                        }
                        GroupType::InteriorBlock | GroupType::InteriorSubBlock => {
                            i32::from_le_bytes(g.header.label).to_string()
                        }
                        _ => format!("{:X}", g.header.label_form_id().0),
                    };
                    format!(
                        "G{}:{l}[{}]",
                        g.header.group_type.to_raw(),
                        shape(&g.entries)
                    )
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn block_math() {
        assert_eq!(interior_block(FormId(0x0100_0123)), (1, 9)); // 0x123 = 291
        assert_eq!(exterior_block(7, 15), ((0, 0), (0, 1)));
        assert_eq!(exterior_block(-1, -33), ((-1, -2), (-1, -5)));
        let h = GroupHeader::grid(-2, 3, GroupType::ExteriorBlock);
        assert_eq!(h.label_grid(), (-2, 3));
        assert_eq!(cell_grid(&ext_cell(1, -5, 9)).unwrap(), Some((-5, 9)));
        assert_eq!(cell_grid(&rec(b"CELL", 1)).unwrap(), None);
    }

    #[test]
    fn interior_cells_sorted_into_blocks() {
        let mut p = empty();
        p.insert_record(rec(b"WEAP", 0x900)).unwrap();
        for id in [0x81B, 0x80A, 0x815, 0x801] {
            // 0x81B=2075 → 5/7; 0x80A=2058 → 8/5; 0x815=2069 → 9/6; 0x801=2049 → 9/4
            p.insert_cell(rec(b"CELL", id), None, CellPlace::Interior)
                .unwrap();
        }
        assert_eq!(
            shape(&p.entries),
            "G0:WEAP[WEAP:900] G0:CELL[G2:5[G3:7[CELL:81B]] G2:8[G3:5[CELL:80A]] \
             G2:9[G3:4[CELL:801] G3:6[CELL:815]]]"
        );
        // another cell in the same subblock, in ascending FormID order
        p.insert_cell(rec(b"CELL", 0x7F3), None, CellPlace::Interior)
            .unwrap(); // 2035 → 5/3
        p.insert_cell(rec(b"CELL", 0x8E3), None, CellPlace::Interior)
            .unwrap(); // 2275 → 5/7
        assert!(shape(&p.entries).contains("G2:5[G3:3[CELL:7F3] G3:7[CELL:81B CELL:8E3]]"));
        assert!(matches!(
            p.insert_cell(rec(b"CELL", 0x8E3), None, CellPlace::Interior),
            Err(Error::DuplicateForm { .. })
        ));
        assert!(p.insert_record(rec(b"CELL", 1)).is_err());
    }

    #[test]
    fn exterior_blocks_use_unsigned_label_order() {
        let mut p = empty();
        let w = FormId(0x3C);
        assert!(matches!(
            p.insert_cell(
                ext_cell(0x900, 0, 0),
                None,
                CellPlace::Exterior {
                    world: w,
                    x: 0,
                    y: 0
                }
            ),
            Err(Error::ParentNotFound { .. })
        ));
        p.insert_record(rec(b"WRLD", 0x3C)).unwrap();
        for (id, x, y) in [
            (0x901, -1, 0),
            (0x902, 40, 0),
            (0x903, 0, -1),
            (0x904, 0, 0),
        ] {
            p.insert_cell(
                ext_cell(id, x, y),
                None,
                CellPlace::Exterior { world: w, x, y },
            )
            .unwrap();
        }
        p.insert_cell(
            rec(b"CELL", 0x905),
            None,
            CellPlace::WorldPersistent { world: w },
        )
        .unwrap();
        assert_eq!(
            shape(&p.entries),
            "G0:WRLD[WRLD:3C G1:3C[CELL:905 G4:0,0[G5:0,0[CELL:904]] G4:0,-1[G5:0,-1[CELL:903]] \
             G4:1,0[G5:5,0[CELL:902]] G4:-1,0[G5:-1,0[CELL:901]]]]"
        );
        assert!(
            p.insert_cell(
                rec(b"CELL", 0x906),
                None,
                CellPlace::WorldPersistent { world: w }
            )
            .is_err()
        );
    }

    #[test]
    fn refs_land_navm_and_removal() {
        let mut p = empty();
        p.insert_cell(rec(b"CELL", 0x800), None, CellPlace::Interior)
            .unwrap();
        let c = FormId(0x800);
        p.insert_ref(c, RefGroup::Temporary, rec(b"REFR", 0x810))
            .unwrap();
        p.insert_ref(c, RefGroup::Temporary, rec(b"NAVM", 0x811))
            .unwrap();
        p.insert_ref(c, RefGroup::Temporary, rec(b"LAND", 0x812))
            .unwrap();
        p.insert_ref(c, RefGroup::Temporary, rec(b"NAVM", 0x813))
            .unwrap();
        p.insert_ref(c, RefGroup::Persistent, rec(b"ACHR", 0x814))
            .unwrap();
        assert!(
            p.insert_ref(c, RefGroup::Temporary, rec(b"WEAP", 0x815))
                .is_err()
        );
        assert!(
            p.insert_ref(FormId(0x999), RefGroup::Temporary, rec(b"REFR", 0x816))
                .is_err()
        );
        assert_eq!(
            shape(&p.entries),
            "G0:CELL[G2:8[G3:4[CELL:800 G6:800[G8:800[ACHR:814] \
             G9:800[LAND:812 NAVM:811 NAVM:813 REFR:810]]]]]"
        );
        // removing the last persistent reference removes G8, but not G6
        assert_eq!(
            p.remove_record(FormId(0x814)).unwrap().record.sig(),
            Sig::new(b"ACHR")
        );
        assert!(shape(&p.entries).contains("G6:800[G9:800["));
        // removing a cell takes its G6; the emptied subblock, block and top group go away
        let r = p.remove_record(c).unwrap();
        assert_eq!(r.children.unwrap().entries.len(), 1);
        assert_eq!(shape(&p.entries), "");
        assert!(p.remove_record(c).is_none());
    }

    #[test]
    fn infos_go_after_their_topic() {
        let mut p = empty();
        p.insert_record(rec(b"DIAL", 0x800)).unwrap();
        p.insert_record(rec(b"DIAL", 0x801)).unwrap();
        let d = FormId(0x800);
        p.insert_info(d, rec(b"INFO", 0x900), None).unwrap();
        p.insert_info(d, rec(b"INFO", 0x901), None).unwrap();
        p.insert_info(d, rec(b"INFO", 0x902), Some(FormId(0x900)))
            .unwrap();
        assert!(
            p.insert_info(d, rec(b"INFO", 0x903), Some(FormId(0x777)))
                .is_err()
        );
        assert_eq!(
            shape(&p.entries),
            "G0:DIAL[DIAL:800 G7:800[INFO:900 INFO:902 INFO:901] DIAL:801]"
        );
        let r = p.remove_record(d).unwrap();
        assert_eq!(r.children.unwrap().entries.len(), 3);
        assert_eq!(shape(&p.entries), "G0:DIAL[DIAL:801]");
        assert_eq!(p.find_record(FormId(0x801)).unwrap().sig(), DIAL);
    }
}
