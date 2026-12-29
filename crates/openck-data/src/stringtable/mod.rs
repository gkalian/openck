//! String tables of localized plugins: docs/formats/strings.md.
//!
//! ```text
//! u32 count, u32 data_size
//! (u32 id, u32 offset)[count]     offset is from the start of the data block
//! u8 data[data_size]
//! ```
//! In `.STRINGS` a string is a zstring, in `.DLSTRINGS`/`.ILSTRINGS` a u32 length (with `\0`) + bytes.
//!
//! The table keeps the directory and the data block as is, so an untouched table is written byte for byte.
//! New and changed strings are appended to the end of the block; [`StringTable::compact`] rebuilds the block.

use openck_lang::tr;
use std::collections::HashMap;

/// The table kind: it determines how a string is encoded in the data block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `.STRINGS`: zstring.
    Strings,
    /// `.DLSTRINGS`: u32 length + bytes.
    DlStrings,
    /// `.ILSTRINGS`: u32 length + bytes.
    IlStrings,
}

impl Kind {
    /// By file extension (`strings`, `dlstrings`, `ilstrings`, case-insensitive).
    pub fn from_extension(ext: &str) -> Option<Kind> {
        match ext.to_ascii_lowercase().as_str() {
            "strings" => Some(Kind::Strings),
            "dlstrings" => Some(Kind::DlStrings),
            "ilstrings" => Some(Kind::IlStrings),
            _ => None,
        }
    }

    fn length_prefixed(self) -> bool {
        !matches!(self, Kind::Strings)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("the file is shorter than its header or directory", "файл короче заголовка/каталога"))]
    Truncated,
    #[error("{}", tr!("the file size {actual} is not 8 + 8*count + data_size = {expected}",
        "размер файла {actual} не равен 8 + 8*count + data_size = {expected}"))]
    SizeMismatch { expected: usize, actual: usize },
    #[error("{}", tr!("string {id}: offset {offset} is outside the data or the string has no end",
        "строка {id}: смещение {offset} вне блока данных или строка не завершена"))]
    BadString { id: u32, offset: u32 },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A directory entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub id: u32,
    pub offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StringTable {
    pub kind: Kind,
    directory: Vec<DirEntry>,
    data: Vec<u8>,
    by_id: HashMap<u32, usize>,
}

impl StringTable {
    pub fn new(kind: Kind) -> Self {
        StringTable {
            kind,
            directory: Vec::new(),
            data: Vec::new(),
            by_id: HashMap::new(),
        }
    }

    pub fn parse(kind: Kind, b: &[u8]) -> Result<Self> {
        if b.len() < 8 {
            return Err(Error::Truncated);
        }
        let count = u32::from_le_bytes(b[0..4].try_into().unwrap()) as usize;
        let size = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let base = 8 + count * 8;
        if b.len() < base {
            return Err(Error::Truncated);
        }
        if base + size != b.len() {
            return Err(Error::SizeMismatch {
                expected: base + size,
                actual: b.len(),
            });
        }
        let directory: Vec<DirEntry> = b[8..base]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| DirEntry {
                id: u32::from_le_bytes(c[0..4].try_into().unwrap()),
                offset: u32::from_le_bytes(c[4..8].try_into().unwrap()),
            })
            .collect();
        let t = StringTable {
            kind,
            by_id: directory
                .iter()
                .enumerate()
                .map(|(i, e)| (e.id, i))
                .collect(),
            directory,
            data: b[base..].to_vec(),
        };
        for e in &t.directory {
            t.at(e.offset).ok_or(Error::BadString {
                id: e.id,
                offset: e.offset,
            })?;
        }
        Ok(t)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.directory.len() * 8 + self.data.len());
        out.extend_from_slice(&(self.directory.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.data.len() as u32).to_le_bytes());
        for e in &self.directory {
            out.extend_from_slice(&e.id.to_le_bytes());
            out.extend_from_slice(&e.offset.to_le_bytes());
        }
        out.extend_from_slice(&self.data);
        out
    }

    pub fn len(&self) -> usize {
        self.directory.len()
    }

    pub fn is_empty(&self) -> bool {
        self.directory.is_empty()
    }

    pub fn directory(&self) -> &[DirEntry] {
        &self.directory
    }

    /// String bytes (without `\0`) by ID. The caller decides the encoding (usually UTF-8).
    pub fn get(&self, id: u32) -> Option<&[u8]> {
        let &i = self.by_id.get(&id)?;
        self.at(self.directory[i].offset)
    }

    /// Strings in directory order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &[u8])> {
        self.directory
            .iter()
            .filter_map(|e| Some((e.id, self.at(e.offset)?)))
    }

    /// Set a string (new or a replacement). The bytes are appended to the end of the data block.
    pub fn set(&mut self, id: u32, text: &[u8]) {
        let offset = self.data.len() as u32;
        if self.kind.length_prefixed() {
            self.data
                .extend_from_slice(&(text.len() as u32 + 1).to_le_bytes());
        }
        self.data.extend_from_slice(text);
        self.data.push(0);
        match self.by_id.get(&id) {
            Some(&i) => self.directory[i].offset = offset,
            None => {
                self.by_id.insert(id, self.directory.len());
                self.directory.push(DirEntry { id, offset });
            }
        }
    }

    /// The largest ID (for handing out new ones).
    pub fn max_id(&self) -> u32 {
        self.directory.iter().map(|e| e.id).max().unwrap_or(0)
    }

    /// Rebuild the data block: strings consecutively in directory order, without garbage.
    pub fn compact(&mut self) {
        let strings: Vec<(u32, Vec<u8>)> = self.iter().map(|(id, s)| (id, s.to_vec())).collect();
        let kind = self.kind;
        *self = StringTable::new(kind);
        for (id, s) in strings {
            self.set(id, &s);
        }
    }

    fn at(&self, offset: u32) -> Option<&[u8]> {
        let o = offset as usize;
        if self.kind.length_prefixed() {
            let len = u32::from_le_bytes(self.data.get(o..o + 4)?.try_into().ok()?) as usize;
            let s = self.data.get(o + 4..o + 4 + len)?;
            s.strip_suffix(&[0]).or(Some(s))
        } else {
            let rest = self.data.get(o..)?;
            let end = rest.iter().position(|&b| b == 0)?;
            Some(&rest[..end])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_roundtrip_all_kinds() {
        for kind in [Kind::Strings, Kind::DlStrings, Kind::IlStrings] {
            let mut t = StringTable::new(kind);
            t.set(1, b"Iron Sword");
            t.set(7, "Железный меч".as_bytes());
            t.set(1, b"Steel Sword");
            let b = t.to_bytes();
            let back = StringTable::parse(kind, &b).unwrap();
            assert_eq!(back.get(1), Some(&b"Steel Sword"[..]));
            assert_eq!(back.get(7), Some("Железный меч".as_bytes()));
            assert_eq!(back.to_bytes(), b);
            let mut c = back.clone();
            c.compact();
            assert!(c.to_bytes().len() < b.len());
            assert_eq!(c.get(1), Some(&b"Steel Sword"[..]));
        }
    }

    #[test]
    fn size_mismatch_detected() {
        let mut b = StringTable::new(Kind::Strings);
        b.set(1, b"x");
        let mut bytes = b.to_bytes();
        bytes.push(0);
        assert!(matches!(
            StringTable::parse(Kind::Strings, &bytes),
            Err(Error::SizeMismatch { .. })
        ));
    }
}
