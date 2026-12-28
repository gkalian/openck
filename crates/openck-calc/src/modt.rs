//! `MODT` (and `MO2T`…`MO5T`, `DMDT`): hashes of the model's textures and its addon nodes. Layout for form version ≥
//! 40:
//!
//! ```text
//! u32 counter count (2); u32 textures; u32 addon nodes
//! texture: u32 CRC-32 of the name without extension; char[4] extension; u32 CRC-32 of the folder
//! addon node: u32 index
//! ```
//! **The current CK writes MODT empty** (2 counters, both 0 — [`Modt::default`]): so do 99 % of DLC, CC and mod models.
//! OpenCK writes the same for new records; [`Modt::of_nif`] is needed to recompute a filled one.
//!
//! CRC-32 uses the usual polynomial, but starts from zero and has no final inversion; the path is lowercase, from
//! `textures`.

use std::collections::HashSet;

use openck_mesh::nif::blocks::NodeKind;
use openck_mesh::nif::{Nif, Parsed, parse_block};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureHash {
    pub file: u32,
    pub ext: [u8; 4],
    pub folder: u32,
}

/// CRC-32 (0xEDB88320) with initial value 0 and no final inversion.
pub fn crc(b: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut n = 0;
        while n < 256 {
            let (mut c, mut k) = (n as u32, 0);
            while k < 8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
                k += 1;
            }
            t[n] = c;
            n += 1;
        }
        t
    };
    b.iter()
        .fold(0, |c, x| TABLE[((c ^ u32::from(*x)) & 0xFF) as usize] ^ (c >> 8))
}

/// Path from `textures\`: lowercase, `\`, no trailing zero; everything before `textures\` is dropped.
pub fn normalize(path: &[u8]) -> Vec<u8> {
    let path = path.split(|c| *c == 0).next().unwrap_or(path);
    let mut p: Vec<u8> = path
        .iter()
        .map(|c| if *c == b'/' { b'\\' } else { c.to_ascii_lowercase() })
        .collect();
    let key = b"textures\\";
    match p.windows(key.len()).position(|w| w == key) {
        Some(at) => p.drain(..at).for_each(drop),
        None => drop(p.splice(..0, key.iter().copied())),
    }
    p
}

pub fn hash(path: &[u8]) -> TextureHash {
    let p = normalize(path);
    let (folder, name) = match p.iter().rposition(|c| *c == b'\\') {
        Some(i) => (&p[..i], &p[i + 1..]),
        None => (&p[..0], &p[..]),
    };
    let (stem, ext) = match name.iter().rposition(|c| *c == b'.') {
        Some(i) => (&name[..i], &name[i + 1..]),
        None => (name, &name[..0]),
    };
    let mut e = [0; 4];
    for (a, b) in e.iter_mut().zip(ext) {
        *a = *b;
    }
    TextureHash {
        file: crc(stem),
        ext: e,
        folder: crc(folder),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Modt {
    pub textures: Vec<TextureHash>,
    pub addons: Vec<u32>,
}

impl Modt {
    /// Parse; `None` means the old layout (form version < 40) or damaged data.
    pub fn decode(d: &[u8]) -> Option<Modt> {
        let u = |i: usize| crate::u32_at(d, i * 4);
        let n = u(0)? as usize;
        if n > 8 {
            return None;
        }
        let counter = |i: usize| if i < n { u(1 + i).map(|v| v as usize) } else { Some(0) };
        let (t, a) = (counter(0)?, counter(1)?);
        let start = 1 + n;
        let words = t.checked_mul(3)?.checked_add(a)?.checked_add(start)?;
        if d.len() != words.checked_mul(4)? {
            return None;
        }
        Some(Modt {
            textures: (0..t)
                .map(|i| {
                    let at = start + i * 3;
                    Some(TextureHash {
                        file: u(at)?,
                        ext: u(at + 1)?.to_le_bytes(),
                        folder: u(at + 2)?,
                    })
                })
                .collect::<Option<_>>()?,
            addons: (0..a).map(|i| u(start + t * 3 + i)).collect::<Option<_>>()?,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        for v in [2, self.textures.len() as u32, self.addons.len() as u32] {
            o.extend(v.to_le_bytes());
        }
        for t in &self.textures {
            o.extend(t.file.to_le_bytes());
            o.extend(t.ext);
            o.extend(t.folder.to_le_bytes());
        }
        self.addons.iter().for_each(|a| o.extend(a.to_le_bytes()));
        o
    }

    /// Same textures and nodes, order does not matter (the game ignores it; in the CK it depends on traversal).
    pub fn same_set(&self, o: &Modt) -> bool {
        let set = |m: &Modt| -> (HashSet<TextureHash>, HashSet<u32>) {
            (m.textures.iter().copied().collect(), m.addons.iter().copied().collect())
        };
        set(self) == set(o)
    }

    /// From the model: textures of all blocks in file order without repeats, and addon node indices.
    pub fn of_nif(nif: &Nif) -> Modt {
        let mut m = Modt::default();
        let mut seen = HashSet::new();
        for r in nif.texture_refs() {
            let h = hash(&r.path);
            if seen.insert(h) {
                m.textures.push(h);
            }
        }
        for b in &nif.blocks {
            if b.type_name != "BSValueNode" {
                continue;
            }
            if let Ok(Some(Parsed::Node(n))) = parse_block(b, nif.header.bs_version)
                && let NodeKind::Value { value, .. } = n.kind
                && !m.addons.contains(&value)
            {
                m.addons.push(value);
            }
        }
        m
    }
}
