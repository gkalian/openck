//! NAVI is the navmesh map: an NVMI record per navmesh, plus NVPP (precomputed paths) and NVSI
//! (deleted navmeshes).
//!
//! NVMI layout (xEdit, checked on every NAVI of the set):
//!
//! ```text
//! formid NAVM; u32 flags (5 is island, 6 is not edited ⚠); f32 x, y, z, an approximate position;
//! f32 preferred share;
//! u32 n; formid NAVM, neighbours by edge links;
//! u32 n; formid NAVM, neighbours by preferred edge links;
//! u32 n; doors: u32 crc, formid REFR;
//! u8 has island; if 1: f32 min x, y, z, max x, y, z; u32 n; triangles: u16 × 3;
//!     u32 n; vertices: f32 × 3
//! u32 crc; formid of the world; world ≠ 0: i16 Y, i16 X; world = 0: formid of the cell
//! ```
//!
//! [`info_of`] builds an NVMI from the navmesh geometry; the rules were derived from the data
//! (docs/formats/navmesh.md#пересборка-navi).

use crate::navmesh::io::{Eof, Reader, Writer};
use crate::navmesh::nvnm::{Geometry, Parent, tri_flags};

pub mod info_flags {
    pub const ISLAND: u32 = 0x20;
    pub const NOT_EDITED: u32 = 0x40;
}

#[derive(Clone, PartialEq, Debug)]
pub struct Island {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub triangles: Vec<[u16; 3]>,
    pub vertices: Vec<[f32; 3]>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct NavmeshInfo {
    pub navmesh: u32,
    pub flags: u32,
    pub location: [f32; 3],
    pub preferred: f32,
    pub edge_links: Vec<u32>,
    pub preferred_links: Vec<u32>,
    /// (crc, door).
    pub doors: Vec<(u32, u32)>,
    /// The "has island" byte (0 or 1) and the data.
    pub has_island: u8,
    pub island: Option<Island>,
    pub crc: u32,
    pub parent: Parent,
    pub tail: Vec<u8>,
}

fn ids(r: &mut Reader) -> Result<Vec<u32>, Eof> {
    let n = r.count(4)?;
    (0..n).map(|_| r.u32()).collect()
}

impl NavmeshInfo {
    pub fn decode(b: &[u8]) -> Result<NavmeshInfo, Eof> {
        let mut r = Reader::new(b, "NVMI");
        let navmesh = r.u32()?;
        let flags = r.u32()?;
        let location = r.vec3()?;
        let preferred = r.f32()?;
        let edge_links = ids(&mut r)?;
        let preferred_links = ids(&mut r)?;
        let n = r.count(8)?;
        let doors = (0..n)
            .map(|_| Ok((r.u32()?, r.u32()?)))
            .collect::<Result<_, Eof>>()?;
        let has_island = r.u8()?;
        let island = if has_island == 1 {
            let min = r.vec3()?;
            let max = r.vec3()?;
            let n = r.count(6)?;
            let triangles = (0..n)
                .map(|_| Ok([r.u16()?, r.u16()?, r.u16()?]))
                .collect::<Result<_, Eof>>()?;
            let n = r.count(12)?;
            let vertices = (0..n).map(|_| r.vec3()).collect::<Result<_, _>>()?;
            Some(Island {
                min,
                max,
                triangles,
                vertices,
            })
        } else {
            None
        };
        let crc = r.u32()?;
        let world = r.u32()?;
        let parent = if world == 0 {
            Parent::Cell(r.u32()?)
        } else {
            let y = r.i16()?;
            let x = r.i16()?;
            Parent::Grid { world, x, y }
        };
        Ok(NavmeshInfo {
            navmesh,
            flags,
            location,
            preferred,
            edge_links,
            preferred_links,
            doors,
            has_island,
            island,
            crc,
            parent,
            tail: r.rest().to_vec(),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u32(self.navmesh);
        w.u32(self.flags);
        w.vec3(self.location);
        w.f32(self.preferred);
        for list in [&self.edge_links, &self.preferred_links] {
            w.count(list.len());
            for id in list {
                w.u32(*id);
            }
        }
        w.count(self.doors.len());
        for (crc, d) in &self.doors {
            w.u32(*crc);
            w.u32(*d);
        }
        w.u8(self.has_island);
        if let Some(i) = &self.island {
            w.vec3(i.min);
            w.vec3(i.max);
            w.count(i.triangles.len());
            for t in &i.triangles {
                for v in t {
                    w.u16(*v);
                }
            }
            w.count(i.vertices.len());
            for v in &i.vertices {
                w.vec3(*v);
            }
        }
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
        w.0.extend_from_slice(&self.tail);
        w.0
    }
}

/// How to compute NVMI fields that cannot be taken from the navmesh directly.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rules {
    /// The position is the centre of the vertex bounds (otherwise the average of the vertices).
    pub location_center: bool,
}

/// Navmesh neighbours, as the CK collects them (from the CK code, 2026-12-04; the order matched for all 10,039 NVMI of
/// the
/// set): triangles are walked by index, for each its edges 0–2 with a transition; the neighbour is the transition's
/// navmesh, except zero and itself. A new neighbour of an ordinary triangle goes to the start of the common list, of a
/// preferred triangle to the end of the preferred list. If a neighbour is already in the common list but is met at a
/// preferred triangle, it swaps places with the last element of the common list and moves to the start of the preferred
/// list. Returns (neighbours, preferred neighbours).
pub fn neighbors(navmesh: u32, g: &Geometry) -> (Vec<u32>, Vec<u32>) {
    let mut all: Vec<u32> = Vec::new();
    // The first `common` elements are the common list, the rest are preferred.
    let mut common = 0usize;
    for t in &g.triangles {
        let pref = t.flags & tri_flags::PREFERRED != 0;
        for e in 0..3 {
            if !t.is_link(e) {
                continue;
            }
            let Some(l) = g.edge_links.get(t.edges[e] as u16 as usize) else { continue };
            let id = l.navmesh;
            if id == 0 || id == navmesh {
                continue;
            }
            match all.iter().position(|x| *x == id) {
                None if pref => all.push(id),
                None => {
                    all.insert(0, id);
                    common += 1;
                }
                Some(i) if pref && i < common => {
                    all.swap(i, common - 1);
                    common -= 1;
                }
                Some(_) => {}
            }
        }
    }
    let preferred = all.split_off(common);
    (all, preferred)
}

/// An NVMI from the geometry of navmesh `navmesh` (FormID in the NAVI plugin's numbering). The match with the set's
/// NVMI is in docs/formats/navmesh.md#пересборка-navi:
///
/// - neighbours and preferred neighbours: [`neighbors`], from the CK code (100 %, with order);
/// - preferred share: preferred triangles / all (99.9 %);
/// - position: the average of the vertices, summed in f32 (93 %);
/// - doors: (crc, door) in NVNM order without repeats (100 %, with order);
/// - cell and crc: from NVNM (100 %);
/// - island: a simplified hull of one navmesh ([`crate::navmesh::bounds`]); flag 0x20 if there is one. Whether there is an
///   island
///   and what it is depends on the cell neighbours: that rule is in [`crate::navmesh::rebuild::infos_of_plugin`]. [`merge`]
///   takes
///   the island from the previous NVMI if it still fits.
pub fn info_of(navmesh: u32, g: &Geometry, rules: Rules) -> NavmeshInfo {
    let (edge_links, preferred_links) = neighbors(navmesh, g);
    let preferred = g.triangles.iter().filter(|t| t.flags & tri_flags::PREFERRED != 0).count();
    // Doors in NVNM order, without repeats (from the CK code; 100 % of the set).
    let mut doors: Vec<(u32, u32)> = Vec::new();
    for d in &g.doors {
        if !doors.contains(&(d.crc, d.door)) {
            doors.push((d.crc, d.door));
        }
    }
    let location = if rules.location_center {
        let (lo, hi) = g.bounds().unwrap_or(([0.0; 3], [0.0; 3]));
        [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0)
    } else {
        // Summed in f32, as in the CK: in f64 there are fewer matches (79.6 % against 93.2 %).
        let n = g.vertices.len().max(1) as f32;
        let mut s = [0f32; 3];
        for v in &g.vertices {
            for i in 0..3 {
                s[i] += v[i];
            }
        }
        s.map(|v| v / n)
    };
    let tris: Vec<[u16; 3]> = g.triangles.iter().map(|t| t.vertices).collect();
    let island = crate::navmesh::bounds::island(&g.vertices, &tris);
    NavmeshInfo {
        navmesh,
        flags: if island.is_some() { 0x20 } else { 0 },
        location,
        preferred: if g.triangles.is_empty() {
            0.0
        } else {
            preferred as f32 / g.triangles.len() as f32
        },
        edge_links,
        preferred_links,
        doors,
        has_island: u8::from(island.is_some()),
        island,
        crc: g.crc,
        parent: g.parent,
        tail: Vec::new(),
    }
}

fn same_set<T: Ord + Clone>(a: &[T], b: &[T]) -> bool {
    let mut a = a.to_vec();
    let mut b = b.to_vec();
    a.sort();
    b.sort();
    a == b
}

/// A new NVMI over the previous one: what did not change in substance stays byte for byte (list order,
/// position to within 0.01, preferred share), and the previous island if it still fits. Flags other than the island
/// flag stay as they were.
pub fn merge(old: Option<&NavmeshInfo>, new: NavmeshInfo) -> NavmeshInfo {
    let Some(old) = old else { return new };
    let mut out = new;
    if same_set(&old.edge_links, &out.edge_links) {
        out.edge_links = old.edge_links.clone();
    }
    if same_set(&old.preferred_links, &out.preferred_links) {
        out.preferred_links = old.preferred_links.clone();
    }
    if same_set(&old.doors, &out.doors) {
        out.doors = old.doors.clone();
    }
    if (0..3).all(|k| (old.location[k] - out.location[k]).abs() < 0.01) {
        out.location = old.location;
    }
    if (old.preferred - out.preferred).abs() < 1e-6 {
        out.preferred = old.preferred;
    }
    // Whether there is an island is decided anew; the previous island stays if it still fits: both with a hull or both
    // without, the same navmesh bounds (the vertices of its own island after snapping in Finalize, in the CK before
    // it).
    let fits = match (&old.island, &out.island) {
        (Some(a), Some(b)) => a.triangles.is_empty() == b.triangles.is_empty() && (0..3).all(|k| (a.min[k] - b.min[k]).abs() < 0.01 && (a.max[k] - b.max[k]).abs() < 0.01),
        _ => false,
    };
    if fits {
        out.has_island = old.has_island;
        out.island = old.island.clone();
    }
    out.flags = old.flags & !info_flags::ISLAND | out.flags & info_flags::ISLAND;
    out.tail = old.tail.clone();
    out
}
