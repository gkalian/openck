use std::fmt;

/// A four-character signature of a record, group or subrecord (`WEAP`, `GRUP`, `EDID`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sig(pub [u8; 4]);

impl Sig {
    pub const TES4: Sig = Sig(*b"TES4");
    pub const GRUP: Sig = Sig(*b"GRUP");
    pub const XXXX: Sig = Sig(*b"XXXX");

    /// `Sig::new(b"WEAP")`.
    pub const fn new(b: &[u8; 4]) -> Self {
        Sig(*b)
    }

    pub fn as_bytes(&self) -> &[u8; 4] {
        &self.0
    }
}

impl fmt::Display for Sig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &b in &self.0 {
            if b.is_ascii_graphic() || b == b' ' || b == b'_' {
                write!(f, "{}", b as char)?;
            } else {
                write!(f, "\\x{b:02X}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for Sig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sig({self})")
    }
}

/// A FormID **as written in the file** (local): the top byte is an index into this file's MAST list.
/// Converting to a global one (load order) is a job for the level above, hence a separate type.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FormId(pub u32);

impl FormId {
    /// Master index (the top byte). Equals the number of masters if the form belongs to the file itself.
    pub fn master_index(self) -> u8 {
        (self.0 >> 24) as u8
    }

    /// Object ID: the low 24 bits.
    pub fn object_id(self) -> u32 {
        self.0 & 0x00FF_FFFF
    }
}

impl fmt::Debug for FormId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FormId({:08X})", self.0)
    }
}

impl fmt::Display for FormId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:08X}", self.0)
    }
}
