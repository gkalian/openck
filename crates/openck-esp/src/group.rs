use crate::{Entry, FormId, Sig};

/// Group type (docs/formats/plugin.md#заголовок-группы-24-байта).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum GroupType {
    /// 0: top group, the label is the record type.
    Top,
    /// 1: WRLD children, the label is the world FormID.
    WorldChildren,
    /// 2: interior block, the label is an i32 number.
    InteriorBlock,
    /// 3: interior subblock.
    InteriorSubBlock,
    /// 4: exterior block, the label is i16 Y, i16 X.
    ExteriorBlock,
    /// 5: exterior subblock.
    ExteriorSubBlock,
    /// 6: CELL children.
    CellChildren,
    /// 7: DIAL children (INFO).
    TopicChildren,
    /// 8: persistent references of a cell.
    CellPersistent,
    /// 9: temporary references of a cell.
    CellTemporary,
    /// 10: visible distant (not found in Skyrim).
    CellVisibleDistant,
    /// Any other value: kept as is.
    Unknown(i32),
}

impl GroupType {
    pub fn from_raw(v: i32) -> Self {
        use GroupType::*;
        match v {
            0 => Top,
            1 => WorldChildren,
            2 => InteriorBlock,
            3 => InteriorSubBlock,
            4 => ExteriorBlock,
            5 => ExteriorSubBlock,
            6 => CellChildren,
            7 => TopicChildren,
            8 => CellPersistent,
            9 => CellTemporary,
            10 => CellVisibleDistant,
            x => Unknown(x),
        }
    }

    pub fn to_raw(self) -> i32 {
        use GroupType::*;
        match self {
            Top => 0,
            WorldChildren => 1,
            InteriorBlock => 2,
            InteriorSubBlock => 3,
            ExteriorBlock => 4,
            ExteriorSubBlock => 5,
            CellChildren => 6,
            TopicChildren => 7,
            CellPersistent => 8,
            CellTemporary => 9,
            CellVisibleDistant => 10,
            Unknown(x) => x,
        }
    }
}

/// Group header without the size (it is recomputed on write).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GroupHeader {
    pub label: [u8; 4],
    pub group_type: GroupType,
    pub vc_stamp: u16,
    pub vc_info: u16,
    pub unknown: u32,
}

impl GroupHeader {
    pub fn new(label: [u8; 4], group_type: GroupType) -> Self {
        GroupHeader {
            label,
            group_type,
            vc_stamp: 0,
            vc_info: 0,
            unknown: 0,
        }
    }

    /// The label as a record type (for top groups).
    pub fn label_sig(&self) -> Sig {
        Sig(self.label)
    }

    /// The label as a FormID (for groups 1, 6–10).
    pub fn label_form_id(&self) -> FormId {
        FormId(u32::from_le_bytes(self.label))
    }

    /// The label as exterior block/subblock coordinates `(x, y)` (on disk Y comes first, then X).
    pub fn label_grid(&self) -> (i16, i16) {
        let y = i16::from_le_bytes([self.label[0], self.label[1]]);
        let x = i16::from_le_bytes([self.label[2], self.label[3]]);
        (x, y)
    }

    pub(crate) fn parse(b: &[u8]) -> (Self, u32) {
        let size = u32::from_le_bytes(b[4..8].try_into().unwrap());
        let h = GroupHeader {
            label: b[8..12].try_into().unwrap(),
            group_type: GroupType::from_raw(i32::from_le_bytes(b[12..16].try_into().unwrap())),
            vc_stamp: u16::from_le_bytes(b[16..18].try_into().unwrap()),
            vc_info: u16::from_le_bytes(b[18..20].try_into().unwrap()),
            unknown: u32::from_le_bytes(b[20..24].try_into().unwrap()),
        };
        (h, size)
    }

    pub(crate) fn write(&self, size: u32, out: &mut Vec<u8>) {
        out.extend_from_slice(Sig::GRUP.as_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&self.label);
        out.extend_from_slice(&self.group_type.to_raw().to_le_bytes());
        out.extend_from_slice(&self.vc_stamp.to_le_bytes());
        out.extend_from_slice(&self.vc_info.to_le_bytes());
        out.extend_from_slice(&self.unknown.to_le_bytes());
    }
}

/// A group: header + nested records and groups in their original order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Group {
    pub header: GroupHeader,
    pub entries: Vec<Entry>,
}

impl Group {
    pub fn new(header: GroupHeader) -> Self {
        Group {
            header,
            entries: Vec::new(),
        }
    }
}
