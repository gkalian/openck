//! Skyrim SE NIF at the "container" level: header, type table, strings, blocks as raw bytes.
//!
//! Block sizes are in the header, so any block can be skipped or kept as is,
//! even if its structure is unknown to us. On top of that: parsing blocks for rendering statics
//! ([`blocks`]) and the model scene ([`scene`](mod@scene)). The format is in docs/formats/nif.md.

use std::fmt;

pub mod blocks;
mod paths;
pub mod collision;
pub mod animation;
pub mod bolt;
pub mod cloud;
pub mod play;
pub mod particles;
pub mod scene;
pub mod skin;

pub use blocks::{Parsed, parse_block};
use openck_lang::tr;
pub use paths::PathRef;
pub use play::Play;
pub use scene::{Material, Mesh, Scene, scene};
pub use skin::{Skin, Tree, scene_on, scene_posed, skeleton, skins};

/// `20.2.0.7`
pub const VERSION_SSE: u32 = 0x1402_0007;
pub const USER_VERSION_SSE: u32 = 12;
pub const BS_VERSION_SSE: u32 = 100;
/// Skyrim LE. Occurs in vanilla SE archives (CC), and the game loads such models.
pub const BS_VERSION_LE: u32 = 83;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("not a NIF: no 'Gamebryo File Format' line", "не NIF: нет строки «Gamebryo File Format»"))]
    NotNif,
    #[error(
        "{}", tr!("unsupported NIF version {version:#010x} user {user} bsver {bs}: Skyrim is needed (20.2.0.7 / 12 / 100 or 83)",
            "неподдерживаемая версия NIF {version:#010x} user {user} bsver {bs}: нужна Skyrim (20.2.0.7 / 12 / 100 или 83)")
    )]
    Unsupported { version: u32, user: u32, bs: u32 },
    #[error("{}", tr!("the data are cut off at offset {_0:#x}", "обрыв данных на смещении {_0:#x}"))]
    Eof(usize),
    #[error("{}", tr!("block type index {index} is outside the table of {count} types",
        "индекс типа блока {index} вне таблицы из {count} типов"))]
    BadTypeIndex { index: u16, count: usize },
    #[error("{}", tr!("the name of a block type is not ASCII: '{_0}'", "имя типа блока — не ASCII: «{_0}»"))]
    BadTypeName(String),
    #[error("{}", tr!("{block}: the data of the block are cut off at offset {at}",
        "{block}: обрыв данных блока на смещении {at}"))]
    BlockEof { block: String, at: usize },
    #[error("{}", tr!("{block}: {left} bytes left after decoding", "{block}: после разбора осталось {left} байт"))]
    BlockTrailing { block: String, left: usize },
    #[error("{}", tr!("{block}: unknown kind of keys {kind}", "{block}: неизвестный вид ключей {kind}"))]
    KeyKind { block: String, kind: u32 },
    #[error(
        "{}", tr!("BSTriShape: the vertex layout does not add up (desc {desc:#018x}: vertex size {stride}, by attributes {layout}, data size {data_size})",
            "BSTriShape: раскладка вершин не сходится (desc {desc:#018x}: размер вершины {stride}, по атрибутам {layout}, data size {data_size})")
    )]
    VertexLayout {
        desc: u64,
        stride: usize,
        layout: usize,
        data_size: usize,
    },
    #[error("{}", tr!("NIF blocks with BSVER {_0} (Skyrim LE) are not decoded yet",
        "блоки NIF с BSVER {_0} (Skyrim LE) пока не разбираются"))]
    LeBlocks(u32),
    #[error("{}", tr!("the file size does not add up: header {header} + blocks {blocks} + footer ≠ {file}",
        "размер файла не сходится: заголовок {header} + блоки {blocks} + footer ≠ {file}"))]
    SizeMismatch {
        header: usize,
        blocks: usize,
        file: usize,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The NIF header (only what exists in the SSE version).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Header {
    /// The first line without `\n`.
    pub header_string: Vec<u8>,
    pub version: u32,
    pub endian: u8,
    pub user_version: u32,
    pub bs_version: u32,
    /// Export bstring fields (as is, with the trailing `\0` if there was one).
    pub author: Vec<u8>,
    pub process_script: Vec<u8>,
    pub export_script: Vec<u8>,
    pub block_types: Vec<String>,
    /// Type index for each block (as on disk, with the high bit).
    pub block_type_index: Vec<u16>,
    pub strings: Vec<Vec<u8>>,
    pub max_string_length: u32,
    pub groups: Vec<u32>,
}

/// A block as raw bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Block {
    pub type_name: String,
    pub data: Vec<u8>,
}

impl fmt::Debug for Block {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", tr!("{} ({} bytes)", "{} ({} байт)", self.type_name, self.data.len()))
    }
}

/// A whole NIF file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Nif {
    pub header: Header,
    pub blocks: Vec<Block>,
    /// Root block indices.
    pub roots: Vec<i32>,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.b.get(self.p..self.p + n).ok_or(Error::Eof(self.p))?;
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn bstring(&mut self) -> Result<Vec<u8>> {
        let n = self.u8()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn sized(&mut self) -> Result<Vec<u8>> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
}

impl Nif {
    pub fn parse(b: &[u8]) -> Result<Nif> {
        const MAGIC: &[u8] = b"Gamebryo File Format";
        if !b.starts_with(MAGIC) {
            return Err(Error::NotNif);
        }
        let nl = b.iter().position(|&c| c == b'\n').ok_or(Error::NotNif)?;
        let mut r = Reader { b, p: nl + 1 };
        let version = r.u32()?;
        let endian = r.u8()?;
        let user_version = r.u32()?;
        let num_blocks = r.u32()? as usize;
        let bs_version = r.u32()?;
        // BSVER 83 (Skyrim LE) occurs even in vanilla SE archives (CC content); its header is
        // the same, so the container is read, and the next layer parses LE-format blocks (or not).
        if version != VERSION_SSE
            || user_version != USER_VERSION_SSE
            || !matches!(bs_version, BS_VERSION_SSE | BS_VERSION_LE)
        {
            return Err(Error::Unsupported {
                version,
                user: user_version,
                bs: bs_version,
            });
        }
        let author = r.bstring()?;
        let process_script = r.bstring()?;
        let export_script = r.bstring()?;
        let ntypes = r.u16()? as usize;
        let block_types = (0..ntypes)
            .map(|_| {
                // A non-ASCII name would give different bytes when written back.
                let s = String::from_utf8_lossy(&r.sized()?).into_owned();
                if s.is_ascii() { Ok(s) } else { Err(Error::BadTypeName(s)) }
            })
            .collect::<Result<Vec<_>>>()?;
        let block_type_index = (0..num_blocks)
            .map(|_| r.u16())
            .collect::<Result<Vec<_>>>()?;
        let sizes = (0..num_blocks)
            .map(|_| r.u32())
            .collect::<Result<Vec<_>>>()?;
        let nstrings = r.u32()? as usize;
        let max_string_length = r.u32()?;
        let strings = (0..nstrings)
            .map(|_| r.sized())
            .collect::<Result<Vec<_>>>()?;
        let ngroups = r.u32()? as usize;
        let groups = (0..ngroups).map(|_| r.u32()).collect::<Result<Vec<_>>>()?;
        let header_len = r.p;

        let mut blocks = Vec::with_capacity(num_blocks);
        for (i, &size) in sizes.iter().enumerate() {
            let ti = block_type_index[i];
            let type_name = block_types
                .get((ti & 0x7FFF) as usize)
                .ok_or(Error::BadTypeIndex {
                    index: ti,
                    count: block_types.len(),
                })?
                .clone();
            blocks.push(Block {
                type_name,
                data: r.take(size as usize)?.to_vec(),
            });
        }
        let blocks_len = r.p - header_len;
        let nroots = r.u32()? as usize;
        let roots = (0..nroots)
            .map(|_| r.u32().map(|v| v as i32))
            .collect::<Result<Vec<_>>>()?;
        if r.p != b.len() {
            return Err(Error::SizeMismatch {
                header: header_len,
                blocks: blocks_len,
                file: b.len(),
            });
        }
        let header = Header {
            header_string: b[..nl].to_vec(),
            version,
            endian,
            user_version,
            bs_version,
            author,
            process_script,
            export_script,
            block_types,
            block_type_index,
            strings,
            max_string_length,
            groups,
        };
        Ok(Nif {
            header,
            blocks,
            roots,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let h = &self.header;
        let mut o = Vec::new();
        let u32w = |o: &mut Vec<u8>, v: u32| o.extend_from_slice(&v.to_le_bytes());
        let bstr = |o: &mut Vec<u8>, s: &[u8]| {
            o.push(s.len() as u8);
            o.extend_from_slice(s);
        };
        let sized = |o: &mut Vec<u8>, s: &[u8]| {
            o.extend_from_slice(&(s.len() as u32).to_le_bytes());
            o.extend_from_slice(s);
        };
        o.extend_from_slice(&h.header_string);
        o.push(b'\n');
        u32w(&mut o, h.version);
        o.push(h.endian);
        u32w(&mut o, h.user_version);
        u32w(&mut o, self.blocks.len() as u32);
        u32w(&mut o, h.bs_version);
        bstr(&mut o, &h.author);
        bstr(&mut o, &h.process_script);
        bstr(&mut o, &h.export_script);
        o.extend_from_slice(&(h.block_types.len() as u16).to_le_bytes());
        for t in &h.block_types {
            sized(&mut o, t.as_bytes());
        }
        for &i in &h.block_type_index {
            o.extend_from_slice(&i.to_le_bytes());
        }
        for b in &self.blocks {
            u32w(&mut o, b.data.len() as u32);
        }
        u32w(&mut o, h.strings.len() as u32);
        u32w(&mut o, h.max_string_length);
        for s in &h.strings {
            sized(&mut o, s);
        }
        u32w(&mut o, h.groups.len() as u32);
        for &g in &h.groups {
            u32w(&mut o, g);
        }
        for b in &self.blocks {
            o.extend_from_slice(&b.data);
        }
        u32w(&mut o, self.roots.len() as u32);
        for &r in &self.roots {
            u32w(&mut o, r as u32);
        }
        o
    }

    /// The bone a weapon or a shield hangs on: the text `Prn` of its file.
    pub fn parent_bone(&self) -> Option<&[u8]> {
        let texts = self.blocks.iter().filter(|b| b.type_name == "NiStringExtraData");
        texts.filter_map(|b| {
            let at = |i: usize| b.data.get(i..i + 4).and_then(|x| self.string(i32::from_le_bytes(x.try_into().unwrap())));
            at(0).filter(|n| n.eq_ignore_ascii_case(b"Prn")).and_then(|_| at(4))
        }).next()
    }

    /// A string from the string table by index (−1 / out of range gives `None`).
    pub fn string(&self, index: i32) -> Option<&[u8]> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.header.strings.get(i))
            .map(|s| s.as_slice())
    }
}
