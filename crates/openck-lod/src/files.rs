//! LOD files of a world: settings (`.lod`), trees (`.lst`, `.btt`), block names.

use openck_esp::Record;

use crate::{Error, Result};

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn f32_at(b: &[u8], at: usize) -> Option<f32> {
    u32_at(b, at).map(f32::from_bits)
}

/// `lodsettings\<world>.lod`: i16 X, Y of the south-west cell; i32 side in cells; i32 lowest and
/// highest level.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LodSettings {
    pub x: i16,
    pub y: i16,
    pub stride: i32,
    pub min_level: i32,
    pub max_level: i32,
}

impl LodSettings {
    pub fn decode(b: &[u8]) -> Result<LodSettings> {
        if b.len() != 16 {
            return Err(Error::Format { what: "LOD" });
        }
        let xy = u32_at(b, 0).unwrap();
        let i = |at| u32_at(b, at).unwrap() as i32;
        Ok(LodSettings {
            x: xy as i16,
            y: (xy >> 16) as i16,
            stride: i(4),
            min_level: i(8),
            max_level: i(12),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut v = self.x.to_le_bytes().to_vec();
        v.extend(self.y.to_le_bytes());
        for i in [self.stride, self.min_level, self.max_level] {
            v.extend(i.to_le_bytes());
        }
        v
    }

    /// Block levels: 4, 8, 16, 32.
    pub fn levels(&self) -> impl Iterator<Item = i32> {
        let (min, max) = (self.min_level.max(1), self.max_level);
        std::iter::successors(Some(min), |l| l.checked_mul(2)).take_while(move |l| *l <= max)
    }

    /// The level's block is on the world grid (its south-west corner is a whole number of blocks from the origin).
    pub fn on_grid(&self, level: i32, x: i32, y: i32) -> bool {
        level > 0
            && self.levels().any(|l| l == level)
            && (x - self.x as i32).rem_euclid(level) == 0
            && (y - self.y as i32).rem_euclid(level) == 0
            && x >= self.x as i32
            && y >= self.y as i32
            && x < self.x as i32 + self.stride
            && y < self.y as i32 + self.stride
    }

    /// The level's block containing the cell; `None` means the cell is outside the world's LOD.
    pub fn block_of(&self, level: i32, x: i32, y: i32) -> Option<(i32, i32)> {
        let (x0, y0) = (self.x as i32, self.y as i32);
        let b = |v: i32, o: i32| o + (v - o).div_euclid(level) * level;
        let r = (b(x, x0), b(y, y0));
        self.on_grid(level, r.0, r.1).then_some(r)
    }

    /// Settings for a world from its bounds (WRLD NAM0, NAM9): the corner is NAM0, the side is a power of two not
    /// smaller than the size. This holds for 10 of the 14 worlds of the set; in the others (Tamriel, Blackreach…) the
    /// area is
    /// larger or smaller than the bounds, so this is only a suggestion ⚠.
    pub fn suggest(world: &Record) -> Result<Option<LodSettings>> {
        let f = world.fields()?;
        let corner = |s: &[u8; 4]| {
            let d = &f.iter().find(|f| f.sig.0 == *s)?.data;
            Some([f32_at(d, 0)?, f32_at(d, 4)?])
        };
        let (Some(lo), Some(hi)) = (corner(b"NAM0"), corner(b"NAM9")) else {
            return Ok(None);
        };
        let cell = |v: f32| (v / openck_world::CELL_SIZE).floor() as i32;
        let size = (cell(hi[0]) - cell(lo[0])).max(cell(hi[1]) - cell(lo[1]));
        if size <= 0 || size > 4096 {
            return Ok(None);
        }
        let (Ok(x), Ok(y)) = (i16::try_from(cell(lo[0])), i16::try_from(cell(lo[1]))) else {
            return Ok(None);
        };
        let stride = (size as u32).next_power_of_two().max(16) as i32;
        Ok(Some(LodSettings {
            x,
            y,
            stride,
            min_level: 4,
            max_level: stride.min(32),
        }))
    }
}

/// A tree type in `.lst`: size and place in the atlas.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TreeType {
    pub index: i32,
    pub width: f32,
    pub height: f32,
    /// U0, V0, U1, V1.
    pub uv: [f32; 4],
    pub unknown: u32,
}

pub fn decode_lst(b: &[u8]) -> Result<Vec<TreeType>> {
    let bad = || Error::Format { what: "LST" };
    let n = u32_at(b, 0).ok_or_else(bad)? as usize;
    let (rows, tail) = b[4..].as_chunks::<32>();
    if rows.len() != n || !tail.is_empty() {
        return Err(bad());
    }
    let f = |r: &[u8], k: usize| f32_at(r, k * 4).unwrap();
    Ok(rows
        .iter()
        .map(|r| TreeType {
            index: u32_at(r, 0).unwrap() as i32,
            width: f(r, 1),
            height: f(r, 2),
            uv: [f(r, 3), f(r, 4), f(r, 5), f(r, 6)],
            unknown: u32_at(r, 28).unwrap(),
        })
        .collect())
}

pub fn encode_lst(v: &[TreeType]) -> Vec<u8> {
    let mut out = (v.len() as u32).to_le_bytes().to_vec();
    for t in v {
        out.extend(t.index.to_le_bytes());
        for x in [t.width, t.height, t.uv[0], t.uv[1], t.uv[2], t.uv[3]] {
            out.extend(x.to_le_bytes());
        }
        out.extend(t.unknown.to_le_bytes());
    }
    out
}

/// A block tree, `.btt`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tree {
    pub pos: [f32; 3],
    pub rotation: f32,
    pub scale: f32,
    /// The reference FormID in the numbering of the plugin LOD was built for (for Solstheim it is `02`, not
    /// the place of Dragonborn.esm in the load order): compare only the low 24 bits.
    pub form: u32,
    pub unknown: [u32; 2],
}

/// `.btt`: tree groups by type.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Btt {
    pub groups: Vec<(i32, Vec<Tree>)>,
    /// Bytes after the last group: 6 Solstheim files have the remainder of an older, longer version there.
    pub tail: Vec<u8>,
}

pub fn decode_btt(b: &[u8]) -> Result<Btt> {
    let bad = || Error::Format { what: "BTT" };
    let n = u32_at(b, 0).ok_or_else(bad)?;
    let mut at = 4;
    let mut out = Vec::new();
    for _ in 0..n {
        let index = u32_at(b, at).ok_or_else(bad)? as i32;
        let k = u32_at(b, at + 4).ok_or_else(bad)? as usize;
        at += 8;
        let end = k
            .checked_mul(32)
            .and_then(|x| x.checked_add(at))
            .ok_or_else(bad)?;
        let rows = b.get(at..end).ok_or_else(bad)?.as_chunks::<32>().0;
        let f = |r: &[u8], i: usize| f32_at(r, i * 4).unwrap();
        let u = |r: &[u8], i: usize| u32_at(r, i * 4).unwrap();
        out.push((
            index,
            rows.iter()
                .map(|r| Tree {
                    pos: [f(r, 0), f(r, 1), f(r, 2)],
                    rotation: f(r, 3),
                    scale: f(r, 4),
                    form: u(r, 5),
                    unknown: [u(r, 6), u(r, 7)],
                })
                .collect(),
        ));
        at = end;
    }
    Ok(Btt {
        groups: out,
        tail: b[at..].to_vec(),
    })
}

pub fn encode_btt(v: &Btt) -> Vec<u8> {
    let mut out = (v.groups.len() as u32).to_le_bytes().to_vec();
    for (index, trees) in &v.groups {
        out.extend(index.to_le_bytes());
        out.extend((trees.len() as u32).to_le_bytes());
        for t in trees {
            for x in [t.pos[0], t.pos[1], t.pos[2], t.rotation, t.scale] {
                out.extend(x.to_le_bytes());
            }
            for x in [t.form, t.unknown[0], t.unknown[1]] {
                out.extend(x.to_le_bytes());
            }
        }
    }
    out.extend_from_slice(&v.tail);
    out
}

/// A LOD block from the file name `<world>.<level>.<x>.<y>[.<season>].<extension>`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockName {
    pub world: String,
    pub level: i32,
    pub x: i32,
    pub y: i32,
    /// Season (`WIN`, `SPR`…) in AnvilLOD/DynDOLOD/xLODGen files.
    pub season: Option<String>,
}

impl BlockName {
    /// `name` is the file name without folder and extension.
    pub fn parse(name: &str) -> Option<BlockName> {
        let p: Vec<&str> = name.split('.').collect();
        let num = |s: &str| s.parse::<i32>().ok();
        let ok = |p: &[&str], season: Option<&str>| {
            let n = p.len();
            if n < 4 {
                return None;
            }
            Some(BlockName {
                world: p[..n - 3].join("."),
                level: num(p[n - 3])?,
                x: num(p[n - 2])?,
                y: num(p[n - 1])?,
                season: season.map(str::to_owned),
            })
        };
        ok(&p, None).or_else(|| {
            let (last, rest) = p.split_last()?;
            ok(rest, Some(last))
        })
    }
}

pub fn settings_path(world: &str) -> String {
    format!("lodsettings\\{world}.lod")
}

pub fn lst_path(world: &str) -> String {
    format!("meshes\\terrain\\{world}\\trees\\{world}.lst")
}
