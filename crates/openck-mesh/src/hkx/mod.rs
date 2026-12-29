//! HKX: the Havok 2010.2 container (docs/formats/hkx.md): objects with classes, skeletons, animations, behavior
//! strings.
//! Parsing and building the container is byte-exact. What we do not understand in the container stays as bytes.

pub mod anim;
pub mod edit;
pub mod fields;
pub mod graph;
mod objects;
mod spline;
pub mod tables;

use openck_lang::{pick, tr};
pub use objects::{Behavior, Binding, Character, Skeleton, animations, behaviors, bindings, characters, projects, skeletons};

pub const MAGIC: [u32; 2] = [0x57E0_E057, 0x10C0_C010];

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("{}", tr!("not a Havok container", "не контейнер Havok"))]
    Magic,
    #[error("{}", tr!("Havok tagfiles are not supported", "тегфайл Havok: не поддерживается"))]
    TagFile,
    #[error("{}", tr!("version {_0}, layout {_1:?}: only Skyrim SE is supported",
        "версия {_0}, раскладка {_1:?}: поддерживается только Skyrim SE"))]
    Version(u32, [u8; 4]),
    #[error("{}", tr!("the data ended: {_0}", "данные кончились: {_0}"))]
    Eof(&'static str),
    #[error("{}", tr!("field: {_0}", "поле: {_0}"))]
    Field(&'static str),
    #[error("{}", tr!("animation: {_0}", "анимация: {_0}"))]
    Animation(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A file section.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// Name and padding, 20 bytes.
    pub tag: [u8; 20],
    /// Contents without the fixup tables.
    pub data: Vec<u8>,
    /// Pointers inside the section: from, to.
    pub local: Vec<[u32; 2]>,
    /// Pointers to objects: from, section, to.
    pub global: Vec<[u32; 3]>,
    /// Objects: place, name section, place of the class name.
    pub classes: Vec<[u32; 3]>,
    /// Bytes after the tables: export and import fixups (empty in data).
    pub tail: Vec<u8>,
    /// Table lengths including padding.
    sizes: [usize; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hkx {
    /// Header, 64 bytes, as on disk.
    pub header: [u8; 64],
    pub sections: Vec<Section>,
}

/// An object: section, place, class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub section: usize,
    pub at: usize,
    pub class: String,
}

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    b.get(at..at.wrapping_add(4)).map(|x| u32::from_le_bytes(x.try_into().unwrap())).ok_or(Error::Eof(pick("number",
        "число")))
}

/// Triples (or pairs) of numbers; padding is 0xFF.
fn table<const N: usize>(b: &[u8]) -> Vec<[u32; N]> {
    b.chunks_exact(4 * N)
        .map(|c| std::array::from_fn(|i| u32::from_le_bytes(c[4 * i..4 * i + 4].try_into().unwrap())))
        .take_while(|r: &[u32; N]| r[0] != u32::MAX)
        .collect()
}

impl Hkx {
    pub fn parse(b: &[u8]) -> Result<Hkx> {
        if b.len() >= 8 && b[..8] == [0x1E, 0x0D, 0xB0, 0xCA, 0xCE, 0xFA, 0x11, 0xD0] {
            return Err(Error::TagFile);
        }
        let header: [u8; 64] = b.get(..64).ok_or(Error::Magic)?.try_into().unwrap();
        if [u32_at(b, 0)?, u32_at(b, 4)?] != MAGIC {
            return Err(Error::Magic);
        }
        let (version, layout) = (u32_at(b, 12)?, [b[16], b[17], b[18], b[19]]);
        if version != 8 || layout != [8, 1, 0, 1] {
            return Err(Error::Version(version, layout));
        }
        let n = u32_at(b, 20)? as usize;
        if n > 16 {
            return Err(Error::Eof(pick("sections", "разделы")));
        }
        let mut sections = Vec::with_capacity(n);
        for i in 0..n {
            let h = b.get(64 + 48 * i..112 + 48 * i).ok_or(Error::Eof(pick("section header", "заголовок раздела")))?;
            let start = u32_at(h, 20)? as usize;
            let mut off = [0usize; 6];
            for (k, o) in off.iter_mut().enumerate() {
                *o = u32_at(h, 24 + 4 * k)? as usize;
            }
            let body = b.get(start..).ok_or(Error::Eof(pick("section", "раздел")))?;
            let part = |a: usize, z: usize| body.get(a..z).ok_or(Error::Eof(pick("section table", "таблица раздела")));
            sections.push(Section {
                tag: h[..20].try_into().unwrap(),
                data: part(0, off[0])?.to_vec(),
                local: table(part(off[0], off[1])?),
                global: table(part(off[1], off[2])?),
                classes: table(part(off[2], off[3])?),
                tail: part(off[3], off[5])?.to_vec(),
                sizes: [part(off[0], off[1])?.len(), part(off[1], off[2])?.len(), part(off[2], off[3])?.len()],
            });
        }
        Ok(Hkx { header, sections })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.header.to_vec();
        out[20..24].copy_from_slice(&(self.sections.len() as u32).to_le_bytes());
        let mut body = Vec::new();
        let base = 64 + 48 * self.sections.len();
        for s in &self.sections {
            let start = base + body.len();
            let mut off = vec![s.data.len()];
            let mut b = s.data.clone();
            let rows = [s.local.concat(), s.global.concat(), s.classes.concat()];
            for (row, size) in rows.iter().zip(s.sizes) {
                let from = b.len();
                b.extend(row.iter().flat_map(|x| x.to_le_bytes()));
                // Padding to 16 bytes; a read one keeps its length.
                let want = size.max((b.len() - from).next_multiple_of(16));
                b.resize(from + want, 0xFF);
                off.push(b.len());
            }
            b.extend(&s.tail);
            off.extend([off[3] + s.tail.len(); 2]);
            out.extend(s.tag);
            out.extend((start as u32).to_le_bytes());
            off[..4].iter().chain(&off[4..]).for_each(|o| out.extend((*o as u32).to_le_bytes()));
            body.extend(b);
        }
        out.extend(body);
        out
    }

    /// Objects in file order.
    pub fn objects(&self) -> Vec<Object> {
        let mut out = Vec::new();
        for (section, s) in self.sections.iter().enumerate() {
            for c in &s.classes {
                let name = self.sections.get(c[1] as usize).and_then(|n| n.data.get(c[2] as usize..));
                let class = name.map_or(String::new(), |n| {
                    String::from_utf8_lossy(&n[..n.iter().position(|b| *b == 0).unwrap_or(n.len())]).into_owned()
                });
                out.push(Object { section, at: c[0] as usize, class });
            }
        }
        out
    }

    pub fn of_class(&self, class: &str) -> Vec<View<'_>> {
        self.objects().into_iter().filter(|o| o.class == class).map(|o| self.view(o.section, o.at)).collect()
    }

    pub fn view(&self, section: usize, at: usize) -> View<'_> {
        View { file: self, section, at }
    }
}

/// A place in a section: reading fields and following pointers.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    file: &'a Hkx,
    pub section: usize,
    pub at: usize,
}

impl<'a> View<'a> {
    fn data(&self) -> &'a [u8] {
        self.file.sections.get(self.section).map_or(&[], |s| &s.data)
    }

    pub fn bytes(&self, off: usize, n: usize) -> Result<&'a [u8]> {
        let a = self.at.checked_add(off).ok_or(Error::Eof(pick("place", "место")))?;
        self.data().get(a..a.checked_add(n).ok_or(Error::Eof(pick("place", "место")))?).ok_or(Error::Eof(pick("object", "объект")))
    }

    pub fn u16(&self, off: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(off, 2)?.try_into().unwrap()))
    }

    pub fn i16(&self, off: usize) -> Result<i16> {
        Ok(self.u16(off)? as i16)
    }

    pub fn u32(&self, off: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(off, 4)?.try_into().unwrap()))
    }

    pub fn f32(&self, off: usize) -> Result<f32> {
        Ok(f32::from_bits(self.u32(off)?))
    }

    /// Where a field points; `None` means nowhere.
    pub fn ptr(&self, off: usize) -> Option<View<'a>> {
        let s = self.file.sections.get(self.section)?;
        let at = (self.at + off) as u32;
        // The tables are sorted by place in all game files, but there is no reason to rely on that.
        if let Some(l) = s.local.iter().find(|l| l[0] == at) {
            return Some(View { at: l[1] as usize, ..*self });
        }
        let g = s.global.iter().find(|g| g[0] == at)?;
        Some(View { file: self.file, section: g[1] as usize, at: g[2] as usize })
    }

    pub fn text(&self, off: usize) -> Result<String> {
        let Some(p) = self.ptr(off) else { return Ok(String::new()) };
        let d = p.data().get(p.at..).ok_or(Error::Eof(pick("string", "строка")))?;
        Ok(String::from_utf8_lossy(&d[..d.iter().position(|b| *b == 0).unwrap_or(d.len())]).into_owned())
    }

    /// `hkArray`: start and element count.
    pub fn array(&self, off: usize, size: usize) -> Result<(View<'a>, usize)> {
        let n = self.u32(off + 8)? as usize;
        match self.ptr(off) {
            None => Ok((*self, 0)),
            Some(p) => {
                // A broken element count must not take up memory.
                p.bytes(0, n.checked_mul(size).ok_or(Error::Eof(pick("array", "массив")))?)?;
                Ok((p, n))
            }
        }
    }

    pub fn texts(&self, off: usize) -> Result<Vec<String>> {
        let (p, n) = self.array(off, 8)?;
        (0..n).map(|i| p.text(8 * i)).collect()
    }

    pub fn step(&self, off: usize) -> View<'a> {
        View { at: self.at + off, ..*self }
    }
}
