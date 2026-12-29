//! LAND subrecords: heights (VHGT), normals (VNML), colors (VCLR), texture layers (BTXT/ATXT/VTXT).
//!
//! A cell grid is 33 × 33 points 128 units apart; the row is Y (bottom to top), the column is X. Point
//! `(row, col)` has index `row * 33 + col`. The outer rows and columns are shared with neighbouring cells.
//!
//! Texture layers are per quadrant: 0 is bottom left, 1 bottom right, 2 top left,
//! 3 top right. A quadrant is 17 × 17 points; the middle row and column of the cell belong to two
//! quadrants. The position in VTXT is `row * 17 + col` within the quadrant.

use openck_esp::{Field, Sig};
use openck_lang::tr;

/// Points per cell side.
pub const SIDE: usize = 33;
/// Points per cell.
pub const POINTS: usize = SIDE * SIDE;
/// Distance between points.
pub const SPACING: f32 = 128.0;
/// Points per quadrant side.
pub const QUAD_SIDE: usize = 17;
/// Height step: VHGT values are in units of 8.
pub const HEIGHT_STEP: f32 = 8.0;

/// DATA flags.
pub mod flags {
    /// VNML and VHGT present.
    pub const NORMALS_HEIGHTS: u32 = 0x1;
    /// VCLR present.
    pub const COLORS: u32 = 0x2;
    /// Texture layers present.
    pub const LAYERS: u32 = 0x4;
    /// Normals computed (from the CK code): without this flag the CK recomputes the normals of the LAND and of its
    /// neighbours'
    /// edges before writing. xEdit names it the other way round, "recompute normals". Untouched LAND has it (DATA
    /// 0x19).
    pub const NORMALS_DONE: u32 = 0x10;
}

/// The VHGT subrecord: offset (in steps of 8) and the accumulated grid values.
///
/// In the file: f32 offset, 33 × 33 i8 differences, 3 tail bytes. A point's value accumulates: the first
/// point of a row from the first point of the previous row, the others from the left neighbour. A point's height is
/// `(offset + value) * 8`.
#[derive(Clone, PartialEq, Debug)]
pub struct Heights {
    pub offset: f32,
    /// Accumulated values (without the offset), in steps of 8.
    pub values: Vec<i32>,
    /// The subrecord tail: the CK copies it from an unfilled buffer (from the CK code), so it is garbage from memory.
    /// Zeros in new ones.
    pub tail: [u8; 3],
}

/// Height in VHGT steps, as the CK does: `trunc(z) >> 3`.
pub fn ck_step(z: f32) -> i32 {
    (z as i32) >> 3
}

/// The difference between neighbouring points does not fit in an i8. The CK does not refuse in this case: it clamps the
/// difference to ±127, continues from the clamped value and logs "Error saving land height Data … Error correction
/// attempted" (from the CK code), so heights after this point drift. We refuse.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error(
    "{}", tr!("the height difference at point ({row}, {col}) is {delta} steps, more than VHGT holds (±127)",
        "перепад высот в точке ({row}, {col}) — {delta} шагов, больше, чем помещается в VHGT (±127)")
)]
pub struct TooSteep {
    pub row: usize,
    pub col: usize,
    pub delta: i32,
}

impl Heights {
    pub const SIZE: usize = 4 + POINTS + 3;

    pub fn decode(b: &[u8]) -> Option<Heights> {
        if b.len() != Self::SIZE {
            return None;
        }
        let offset = f32::from_le_bytes(b[0..4].try_into().unwrap());
        let d = &b[4..4 + POINTS];
        let mut values = vec![0i32; POINTS];
        let mut row_start = 0i32;
        for r in 0..SIDE {
            row_start += d[r * SIDE] as i8 as i32;
            let mut v = row_start;
            values[r * SIDE] = v;
            for c in 1..SIDE {
                v += d[r * SIDE + c] as i8 as i32;
                values[r * SIDE + c] = v;
            }
        }
        Some(Heights {
            offset,
            values,
            tail: b[4 + POINTS..].try_into().unwrap(),
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, TooSteep> {
        let mut out = Vec::with_capacity(Self::SIZE);
        out.extend_from_slice(&self.offset.to_le_bytes());
        for r in 0..SIDE {
            for c in 0..SIDE {
                let prev = match (r, c) {
                    (0, 0) => 0,
                    (_, 0) => self.values[(r - 1) * SIDE],
                    _ => self.values[r * SIDE + c - 1],
                };
                let delta = self.values[r * SIDE + c] - prev;
                let b = i8::try_from(delta).map_err(|_| TooSteep {
                    row: r,
                    col: c,
                    delta,
                })?;
                out.push(b as u8);
            }
        }
        out.extend_from_slice(&self.tail);
        Ok(out)
    }

    /// Point height in game units.
    pub fn z(&self, row: usize, col: usize) -> f32 {
        (self.offset + self.values[row * SIDE + col] as f32) * HEIGHT_STEP
    }

    /// All heights.
    pub fn zs(&self) -> Vec<f32> {
        (0..POINTS)
            .map(|i| (self.offset + self.values[i] as f32) * HEIGHT_STEP)
            .collect()
    }

    /// Set a point's height the way the CK would write it (from the CK code): the height drops its fraction and is
    /// shifted
    /// by 3 bits, so it goes down to a step of 8 (−4590 → −4592, 9399 → 9392).
    pub fn set_z(&mut self, row: usize, col: usize, z: f32) {
        self.values[row * SIDE + col] = ck_step(z) - self.offset as i32;
    }

    /// Restore the form the CK writes: the offset is the height of the first point, its difference is 0.
    pub fn normalize(&mut self) {
        let first = self.values[0];
        if first != 0 {
            self.offset += first as f32;
            self.values.iter_mut().for_each(|v| *v -= first);
        }
    }

    /// A flat cell at height `z`.
    pub fn flat(z: f32) -> Heights {
        Heights {
            offset: z / HEIGHT_STEP,
            values: vec![0; POINTS],
            tail: [0; 3],
        }
    }
}

/// Colors or normals: 33 × 33 byte triples.
pub fn decode_triples(b: &[u8]) -> Option<Vec<[u8; 3]>> {
    (b.len() == POINTS * 3).then(|| b.chunks(3).map(|c| [c[0], c[1], c[2]]).collect())
}

pub fn encode_triples(v: &[[u8; 3]]) -> Vec<u8> {
    v.iter().flatten().copied().collect()
}

/// Layer header (BTXT or ATXT).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LayerHeader {
    /// LTEX (local FormID; 0 is the default texture).
    pub texture: u32,
    pub quadrant: u8,
    /// Padding byte (the CK writes garbage, CKPE `FixParamsATXT`).
    pub pad: u8,
    /// Layer number (for BTXT, −1 ⚠ per the schema; the data sometimes differ).
    pub layer: i16,
}

impl LayerHeader {
    pub fn decode(b: &[u8]) -> Option<LayerHeader> {
        (b.len() == 8).then(|| LayerHeader {
            texture: u32::from_le_bytes(b[0..4].try_into().unwrap()),
            quadrant: b[4],
            pad: b[5],
            layer: i16::from_le_bytes([b[6], b[7]]),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.texture.to_le_bytes().to_vec();
        out.extend_from_slice(&[self.quadrant, self.pad]);
        out.extend_from_slice(&self.layer.to_le_bytes());
        out
    }
}

/// An alpha layer point (VTXT).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AlphaPoint {
    /// `row * 17 + col` within the quadrant.
    pub position: u16,
    /// Padding (the CK writes garbage, CKPE `FixParamsVTXT`).
    pub pad: u16,
    pub opacity: f32,
}

pub fn decode_alpha(b: &[u8]) -> Option<Vec<AlphaPoint>> {
    b.len().is_multiple_of(8).then(|| {
        b.chunks(8)
            .map(|c| AlphaPoint {
                position: u16::from_le_bytes([c[0], c[1]]),
                pad: u16::from_le_bytes([c[2], c[3]]),
                opacity: f32::from_le_bytes(c[4..8].try_into().unwrap()),
            })
            .collect()
    })
}

pub fn encode_alpha(v: &[AlphaPoint]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 8);
    for p in v {
        out.extend_from_slice(&p.position.to_le_bytes());
        out.extend_from_slice(&p.pad.to_le_bytes());
        out.extend_from_slice(&p.opacity.to_le_bytes());
    }
    out
}

/// A quadrant texture layer.
#[derive(Clone, PartialEq, Debug)]
pub enum Layer {
    /// BTXT: the quadrant base.
    Base(LayerHeader),
    /// ATXT + VTXT: a layer on top (the CK sometimes writes ATXT without VTXT).
    Alpha(LayerHeader, Option<Vec<AlphaPoint>>),
}

impl Layer {
    pub fn header(&self) -> &LayerHeader {
        match self {
            Layer::Base(h) | Layer::Alpha(h, _) => h,
        }
    }

    pub fn header_mut(&mut self) -> &mut LayerHeader {
        match self {
            Layer::Base(h) | Layer::Alpha(h, _) => h,
        }
    }
}

/// A parsed LAND. Unknown subrecords are kept in file order (in `rest`, with their position index
/// among all subrecords), so the record rebuilds byte for byte.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Land {
    pub flags: Option<u32>,
    pub normals: Option<Vec<[u8; 3]>>,
    pub heights: Option<Heights>,
    pub colors: Option<Vec<[u8; 3]>>,
    pub layers: Vec<Layer>,
    /// Other subrecords and subrecords that failed to parse, with their place: before which parsed part
    /// (by count) they stood.
    pub rest: Vec<(usize, Field)>,
    /// Order of the parts in the file.
    pub(crate) order: Vec<Part>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    Flags,
    Normals,
    Heights,
    Colors,
    Layer(usize),
}

const DATA: Sig = Sig(*b"DATA");
const VNML: Sig = Sig(*b"VNML");
const VHGT: Sig = Sig(*b"VHGT");
const VCLR: Sig = Sig(*b"VCLR");
const BTXT: Sig = Sig(*b"BTXT");
const ATXT: Sig = Sig(*b"ATXT");
const VTXT: Sig = Sig(*b"VTXT");

impl Land {
    pub fn decode(fields: &[Field]) -> Land {
        let mut l = Land::default();
        let mut i = 0;
        while i < fields.len() {
            let f = &fields[i];
            let at = l.order.len();
            let mut part = None;
            match f.sig {
                DATA if l.flags.is_none() && f.data.len() == 4 => {
                    l.flags = Some(u32::from_le_bytes(f.data[..4].try_into().unwrap()));
                    part = Some(Part::Flags);
                }
                VNML if l.normals.is_none() => {
                    if let Some(v) = decode_triples(&f.data) {
                        l.normals = Some(v);
                        part = Some(Part::Normals);
                    }
                }
                VHGT if l.heights.is_none() => {
                    if let Some(h) = Heights::decode(&f.data) {
                        l.heights = Some(h);
                        part = Some(Part::Heights);
                    }
                }
                VCLR if l.colors.is_none() => {
                    if let Some(v) = decode_triples(&f.data) {
                        l.colors = Some(v);
                        part = Some(Part::Colors);
                    }
                }
                BTXT => {
                    if let Some(h) = LayerHeader::decode(&f.data) {
                        part = Some(Part::Layer(l.layers.len()));
                        l.layers.push(Layer::Base(h));
                    }
                }
                ATXT => {
                    if let Some(h) = LayerHeader::decode(&f.data) {
                        let alpha = fields
                            .get(i + 1)
                            .filter(|n| n.sig == VTXT)
                            .and_then(|n| decode_alpha(&n.data));
                        if alpha.is_some() {
                            i += 1;
                        }
                        part = Some(Part::Layer(l.layers.len()));
                        l.layers.push(Layer::Alpha(h, alpha));
                    }
                }
                _ => {}
            }
            match part {
                Some(p) => l.order.push(p),
                None => l.rest.push((at, f.clone())),
            }
            i += 1;
        }
        l
    }

    /// Subrecords. Parts that were not there before go in CK order: DATA, VNML, VHGT, VCLR, layers.
    pub fn encode(&self) -> Result<Vec<Field>, TooSteep> {
        let mut order = self.order.clone();
        let rank = |p: &Part| match p {
            Part::Flags => (0, 0),
            Part::Normals => (1, 0),
            Part::Heights => (2, 0),
            Part::Colors => (3, 0),
            Part::Layer(i) => (4, *i),
        };
        // Remove parts that disappeared, add new ones by rank.
        order.retain(|p| match p {
            Part::Flags => self.flags.is_some(),
            Part::Normals => self.normals.is_some(),
            Part::Heights => self.heights.is_some(),
            Part::Colors => self.colors.is_some(),
            Part::Layer(i) => *i < self.layers.len(),
        });
        let mut want = Vec::new();
        if self.flags.is_some() {
            want.push(Part::Flags);
        }
        if self.normals.is_some() {
            want.push(Part::Normals);
        }
        if self.heights.is_some() {
            want.push(Part::Heights);
        }
        if self.colors.is_some() {
            want.push(Part::Colors);
        }
        want.extend((0..self.layers.len()).map(Part::Layer));
        for p in want {
            if !order.contains(&p) {
                let at = order
                    .iter()
                    .position(|q| rank(q) > rank(&p))
                    .unwrap_or(order.len());
                order.insert(at, p);
            }
        }
        let mut out = Vec::new();
        let mut rest = self.rest.iter().peekable();
        for (n, p) in order.iter().enumerate() {
            while let Some((_, f)) = rest.next_if(|(at, _)| *at <= n) {
                out.push(f.clone());
            }
            match p {
                Part::Flags => {
                    out.push(Field::new(DATA, self.flags.unwrap().to_le_bytes().to_vec()))
                }
                Part::Normals => out.push(Field::new(
                    VNML,
                    encode_triples(self.normals.as_ref().unwrap()),
                )),
                Part::Heights => {
                    out.push(Field::new(VHGT, self.heights.as_ref().unwrap().encode()?))
                }
                Part::Colors => out.push(Field::new(
                    VCLR,
                    encode_triples(self.colors.as_ref().unwrap()),
                )),
                Part::Layer(i) => match &self.layers[*i] {
                    Layer::Base(h) => out.push(Field::new(BTXT, h.encode())),
                    Layer::Alpha(h, a) => {
                        out.push(Field::new(ATXT, h.encode()));
                        if let Some(a) = a {
                            out.push(Field::new(VTXT, encode_alpha(a)));
                        }
                    }
                },
            }
        }
        out.extend(rest.map(|(_, f)| f.clone()));
        Ok(out)
    }

    /// Quadrant layers in file order.
    pub fn quadrant_layers(&self, q: u8) -> impl Iterator<Item = &Layer> {
        self.layers.iter().filter(move |l| l.header().quadrant == q)
    }
}
