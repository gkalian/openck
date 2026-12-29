//! TRI (`FRTRI003`): head part morphs (docs/formats/facegen.md#tri).

use openck_lang::{pick, tr};
use std::fmt;

const MAGIC: &[u8; 8] = b"FRTRI003";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TriError {
    #[error("{}", tr!("not a TRI: no FRTRI003 signature", "не TRI: нет подписи FRTRI003"))]
    Magic,
    #[error("{}", tr!("TRI: the data ended at byte {_0}", "TRI: данные кончились на байте {_0}"))]
    Eof(usize),
    #[error("{}", tr!("TRI: {_0} bytes left after the data", "TRI: после данных осталось {_0} байт"))]
    Trailing(usize),
    /// Quads and named vertices or points: the format allows them, game files have none.
    #[error("{}", tr!("TRI: not supported: {_0}", "TRI: не поддерживается: {_0}"))]
    Unsupported(&'static str),
    #[error("{}", tr!("TRI: the numbers of elements do not match: {_0}", "TRI: числа элементов не сходятся: {_0}"))]
    Mismatch(&'static str),
}

/// The name in the file: bytes with the trailing zero, as written.
#[derive(Clone, PartialEq, Eq)]
pub struct Name(pub Vec<u8>);

impl Name {
    pub fn text(&self) -> String {
        let b = self.0.strip_suffix(&[0]).unwrap_or(&self.0);
        String::from_utf8_lossy(b).into_owned()
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.text())
    }
}

/// A difference morph: each vertex offset is `scale * deltas[i]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Morph {
    pub name: Name,
    pub scale: f32,
    pub deltas: Vec<[i16; 3]>,
}

impl Morph {
    pub fn delta(&self, vertex: usize) -> [f32; 3] {
        self.deltas[vertex].map(|d| d as f32 * self.scale)
    }
}

/// A statistical morph (modifier): new positions of the listed vertices.
#[derive(Clone, Debug, PartialEq)]
pub struct Modifier {
    pub name: Name,
    pub vertices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tri {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Extensions field: bit 0 means there are UVs.
    pub flags: u32,
    pub uvs: Vec<[f32; 2]>,
    pub uv_triangles: Vec<[u32; 3]>,
    pub morphs: Vec<Morph>,
    pub modifiers: Vec<Modifier>,
    /// End of the header; zeros in game files.
    pub reserved: [u32; 4],
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

/// 4 bytes by word number.
fn word(c: &[u8], i: usize) -> [u8; 4] {
    c[4 * i..4 * i + 4].try_into().unwrap()
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], TriError> {
        let end = self.at.checked_add(n).ok_or(TriError::Eof(self.at))?;
        let s = self.b.get(self.at..end).ok_or(TriError::Eof(self.at))?;
        self.at = end;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32, TriError> {
        Ok(u32::from_le_bytes(word(self.bytes(4)?, 0)))
    }

    fn name(&mut self) -> Result<Name, TriError> {
        let n = self.u32()? as usize;
        Ok(Name(self.bytes(n)?.to_vec()))
    }

    /// `n` rows of `K` f32 numbers. Space is checked before allocating memory.
    fn floats<const K: usize>(&mut self, n: usize) -> Result<Vec<[f32; K]>, TriError> {
        let s = self.bytes(n.saturating_mul(4 * K))?;
        Ok(s.chunks_exact(4 * K)
            .map(|c| std::array::from_fn(|i| f32::from_le_bytes(word(c, i))))
            .collect())
    }

    fn ints<const K: usize>(&mut self, n: usize) -> Result<Vec<[u32; K]>, TriError> {
        let s = self.bytes(n.saturating_mul(4 * K))?;
        Ok(s.chunks_exact(4 * K)
            .map(|c| std::array::from_fn(|i| u32::from_le_bytes(word(c, i))))
            .collect())
    }
}

impl Tri {
    pub fn decode(b: &[u8]) -> Result<Tri, TriError> {
        let mut r = Reader { b, at: 0 };
        if r.bytes(8).map_err(|_| TriError::Magic)? != MAGIC {
            return Err(TriError::Magic);
        }
        let [nv, nt, quads, labels, points, nuv] = r.ints::<6>(1)?[0];
        let [flags, nmorph, nmod, nmodv] = r.ints::<4>(1)?[0];
        let reserved = r.ints::<4>(1)?[0];
        for (n, what) in [
            (quads, pick("quads", "квады")),
            (labels, pick("named vertices", "именованные вершины")),
            (points, pick("named surface points", "именованные точки поверхности")),
        ] {
            if n != 0 {
                return Err(TriError::Unsupported(what));
            }
        }
        if nuv == 0 {
            return Err(TriError::Unsupported(pick("no UV", "нет UV")));
        }
        let nv = nv as usize;
        let vertices = r.floats::<3>(nv)?;
        let mut positions = r.floats::<3>(nmodv as usize)?;
        let triangles = r.ints::<3>(nt as usize)?;
        let uvs = r.floats::<2>(nuv as usize)?;
        let uv_triangles = r.ints::<3>(nt as usize)?;
        let mut morphs = Vec::new();
        for _ in 0..nmorph {
            let name = r.name()?;
            let scale = f32::from_bits(r.u32()?);
            let deltas = r
                .bytes(nv.saturating_mul(6))?
                .as_chunks::<6>()
                .0
                .iter()
                .map(|c| std::array::from_fn(|i| i16::from_le_bytes([c[2 * i], c[2 * i + 1]])))
                .collect();
            morphs.push(Morph {
                name,
                scale,
                deltas,
            });
        }
        let mut modifiers = Vec::new();
        for _ in 0..nmod {
            let name = r.name()?;
            let n = r.u32()? as usize;
            let vertices: Vec<u32> = r.ints::<1>(n)?.into_iter().map(|[v]| v).collect();
            if n > positions.len() {
                return Err(TriError::Mismatch(pick("vertices of modifier morphs", "вершины modifier-морфов")));
            }
            let rest = positions.split_off(n);
            modifiers.push(Modifier {
                name,
                vertices,
                positions: std::mem::replace(&mut positions, rest),
            });
        }
        if !positions.is_empty() {
            return Err(TriError::Mismatch(pick("vertices of modifier morphs", "вершины modifier-морфов")));
        }
        if r.at != b.len() {
            return Err(TriError::Trailing(b.len() - r.at));
        }
        Ok(Tri {
            vertices,
            triangles,
            flags,
            uvs,
            uv_triangles,
            morphs,
            modifiers,
            reserved,
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, TriError> {
        let nv = self.vertices.len();
        if self.morphs.iter().any(|m| m.deltas.len() != nv) {
            return Err(TriError::Mismatch(pick("vertices of a morph", "вершины морфа")));
        }
        let differs = |m: &Modifier| m.positions.len() != m.vertices.len();
        if self.modifiers.iter().any(differs) {
            return Err(TriError::Mismatch(pick("vertices of a modifier morph", "вершины modifier-морфа")));
        }
        if self.uv_triangles.len() != self.triangles.len() {
            return Err(TriError::Mismatch(pick("UV triangles", "треугольники UV")));
        }
        if self.uvs.is_empty() {
            return Err(TriError::Unsupported(pick("no UV", "нет UV")));
        }
        let mut o = MAGIC.to_vec();
        let mod_vertices: usize = self.modifiers.iter().map(|m| m.vertices.len()).sum();
        let header = [
            nv,
            self.triangles.len(),
            0,
            0,
            0,
            self.uvs.len(),
            self.flags as usize,
            self.morphs.len(),
            self.modifiers.len(),
            mod_vertices,
        ];
        for v in header.map(|x| x as u32).iter().chain(&self.reserved) {
            o.extend(v.to_le_bytes());
        }
        let positions = self.modifiers.iter().flat_map(|m| &m.positions);
        for v in self.vertices.iter().chain(positions).flatten() {
            o.extend(v.to_le_bytes());
        }
        for v in self.triangles.iter().flatten() {
            o.extend(v.to_le_bytes());
        }
        for v in self.uvs.iter().flatten() {
            o.extend(v.to_le_bytes());
        }
        for v in self.uv_triangles.iter().flatten() {
            o.extend(v.to_le_bytes());
        }
        for m in &self.morphs {
            o.extend((m.name.0.len() as u32).to_le_bytes());
            o.extend(&m.name.0);
            o.extend(m.scale.to_le_bytes());
            for d in m.deltas.iter().flatten() {
                o.extend(d.to_le_bytes());
            }
        }
        for m in &self.modifiers {
            o.extend((m.name.0.len() as u32).to_le_bytes());
            o.extend(&m.name.0);
            o.extend((m.vertices.len() as u32).to_le_bytes());
            for v in &m.vertices {
                o.extend(v.to_le_bytes());
            }
        }
        Ok(o)
    }

    /// Morph by name, case-insensitive.
    pub fn morph(&self, name: &str) -> Option<&Morph> {
        self.morphs
            .iter()
            .find(|m| m.name.text().eq_ignore_ascii_case(name))
    }
}
