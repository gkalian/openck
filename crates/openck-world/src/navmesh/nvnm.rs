//! NVNM: navmesh geometry (a NAVM subrecord).
//!
//! Layout (xEdit `wbDefinitionsTES5`, checked on every NAVM of the set; docs/formats/navmesh.md):
//!
//! ```text
//! u32 version (12)
//! u32 crc (hash of the class name, usually 0), formid of the world (0 for an interior),
//!     world ≠ 0: i16 Y, i16 X of the cell; world = 0: formid of the cell
//! u32 n; vertices: f32 x, y, z
//! u32 n; triangles: u16 v0, v1, v2; i16 e0, e1, e2; u16 flags; u16 cover
//! u32 n; edge links: u32 type, formid NAVM, i16 triangle
//! u32 n; doors: i16 triangle, u32 crc, formid of the door (REFR)
//! u32 n; cover triangles: u16
//! u32 divisor; f32 step X, Y; f32 min x, y, z; f32 max x, y, z;
//!     divisor² lists: u32 n, u16 triangle…
//! ```
//!
//! Edge `i` of a triangle goes from vertex `i` to vertex `(i + 1) % 3`. If bit `i` of the flags is set,
//! `e[i]` is an index into edge links (a transition into another navmesh), otherwise a neighbouring triangle of this
//! navmesh or −1.

use crate::navmesh::io::{Eof, Reader, Writer};

/// Triangle flags. Bits 0–2 are checked on the data, the rest are per xEdit ⚠.
pub mod tri_flags {
    pub const EDGE_LINK: [u16; 3] = [0x1, 0x2, 0x4];
    pub const DELETED: u16 = 0x8;
    pub const NO_LARGE_CREATURES: u16 = 0x10;
    pub const OVERLAPPING: u16 = 0x20;
    pub const PREFERRED: u16 = 0x40;
    pub const WATER: u16 = 0x200;
    pub const DOOR: u16 = 0x400;
    pub const FOUND: u16 = 0x800;
}

/// Where the navmesh is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Parent {
    /// An exterior cell of a world.
    Grid { world: u32, x: i16, y: i16 },
    /// An interior.
    Cell(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Triangle {
    pub vertices: [u16; 3],
    pub edges: [i16; 3],
    pub flags: u16,
    pub cover: u16,
}

impl Triangle {
    /// Edge `i` leads into an edge link.
    pub fn is_link(&self, i: usize) -> bool {
        self.flags & tri_flags::EDGE_LINK[i] != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EdgeLink {
    /// 0 is a portal, 1 a ledge up, 2 a ledge down, 3 an enable/disable portal.
    pub kind: u32,
    pub navmesh: u32,
    pub triangle: i16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Door {
    pub triangle: i16,
    pub crc: u32,
    pub door: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Grid {
    pub divisor: u32,
    pub size: [f32; 2],
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// `divisor²` triangle lists, by rows.
    pub cells: Vec<Vec<u16>>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Geometry {
    pub version: u32,
    pub crc: u32,
    pub parent: Parent,
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<Triangle>,
    pub edge_links: Vec<EdgeLink>,
    pub doors: Vec<Door>,
    pub cover_triangles: Vec<u16>,
    pub grid: Option<Grid>,
    /// Bytes after the grid (the set's data has none).
    pub tail: Vec<u8>,
}

impl Geometry {
    pub fn decode(b: &[u8]) -> Result<Geometry, Eof> {
        let mut r = Reader::new(b, "NVNM");
        let version = r.u32()?;
        let crc = r.u32()?;
        let world = r.u32()?;
        let parent = if world == 0 {
            Parent::Cell(r.u32()?)
        } else {
            let y = r.i16()?;
            let x = r.i16()?;
            Parent::Grid { world, x, y }
        };
        let n = r.count(12)?;
        let vertices = (0..n).map(|_| r.vec3()).collect::<Result<_, _>>()?;
        let n = r.count(16)?;
        let mut triangles = Vec::with_capacity(n);
        for _ in 0..n {
            triangles.push(Triangle {
                vertices: [r.u16()?, r.u16()?, r.u16()?],
                edges: [r.i16()?, r.i16()?, r.i16()?],
                flags: r.u16()?,
                cover: r.u16()?,
            });
        }
        let n = r.count(10)?;
        let mut edge_links = Vec::with_capacity(n);
        for _ in 0..n {
            edge_links.push(EdgeLink {
                kind: r.u32()?,
                navmesh: r.u32()?,
                triangle: r.i16()?,
            });
        }
        let n = r.count(10)?;
        let mut doors = Vec::with_capacity(n);
        for _ in 0..n {
            doors.push(Door {
                triangle: r.i16()?,
                crc: r.u32()?,
                door: r.u32()?,
            });
        }
        let n = r.count(2)?;
        let cover_triangles = (0..n).map(|_| r.u16()).collect::<Result<_, _>>()?;
        let grid = if r.at == b.len() {
            None
        } else {
            let divisor = r.u32()?;
            let size = [r.f32()?, r.f32()?];
            let min = r.vec3()?;
            let max = r.vec3()?;
            let cells_n = (divisor as usize).saturating_mul(divisor as usize);
            if cells_n.saturating_mul(4) > b.len() - r.at {
                return Err(Eof {
                    what: "NVNM",
                    at: r.at,
                });
            }
            let mut cells = Vec::with_capacity(cells_n);
            for _ in 0..cells_n {
                let n = r.count(2)?;
                cells.push((0..n).map(|_| r.u16()).collect::<Result<_, _>>()?);
            }
            Some(Grid {
                divisor,
                size,
                min,
                max,
                cells,
            })
        };
        let tail = r.rest().to_vec();
        Ok(Geometry {
            version,
            crc,
            parent,
            vertices,
            triangles,
            edge_links,
            doors,
            cover_triangles,
            grid,
            tail,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u32(self.version);
        w.u32(self.crc);
        match self.parent {
            Parent::Cell(c) => {
                w.u32(0);
                w.u32(c);
            }
            Parent::Grid { world, x, y } => {
                w.u32(world);
                w.i16(y);
                w.i16(x);
            }
        }
        w.count(self.vertices.len());
        for v in &self.vertices {
            w.vec3(*v);
        }
        w.count(self.triangles.len());
        for t in &self.triangles {
            for v in t.vertices {
                w.u16(v);
            }
            for e in t.edges {
                w.i16(e);
            }
            w.u16(t.flags);
            w.u16(t.cover);
        }
        w.count(self.edge_links.len());
        for l in &self.edge_links {
            w.u32(l.kind);
            w.u32(l.navmesh);
            w.i16(l.triangle);
        }
        w.count(self.doors.len());
        for d in &self.doors {
            w.i16(d.triangle);
            w.u32(d.crc);
            w.u32(d.door);
        }
        w.count(self.cover_triangles.len());
        for t in &self.cover_triangles {
            w.u16(*t);
        }
        if let Some(g) = &self.grid {
            w.u32(g.divisor);
            w.f32(g.size[0]);
            w.f32(g.size[1]);
            w.vec3(g.min);
            w.vec3(g.max);
            for c in &g.cells {
                w.count(c.len());
                for t in c {
                    w.u16(*t);
                }
            }
        }
        w.0.extend_from_slice(&self.tail);
        w.0
    }

    /// Vertex bounds `(min, max)`.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for v in &self.vertices {
            for i in 0..3 {
                lo[i] = lo[i].min(v[i]);
                hi[i] = hi[i].max(v[i]);
            }
        }
        (!self.vertices.is_empty()).then_some((lo, hi))
    }

    /// Whether a triangle is degenerate (this is how CKPE "deletes" triangles without breaking indices).
    pub fn degenerate(&self, t: &Triangle) -> bool {
        let [a, b, c] = t.vertices;
        a == b || b == c || a == c
    }
}
