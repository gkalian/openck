//! Havok collision: bodies, shapes and their triangles in model space, docs/formats/nif.md#havok-коллизия.
//!
//! Needed for navmesh generation, checks and collision display. MOPP code (the search tree) is not parsed: the
//! triangles
//! are in the shape under it. Havok works in its own units: game = Havok × [`SCALE`].

use std::collections::BTreeMap;

use crate::nif::blocks::{Parsed, Ref, Transform, parse_block};
use crate::nif::{Block, Error, Nif, Result};

/// Game units per Skyrim Havok unit.
pub const SCALE: f32 = 69.99125;

pub(crate) struct R<'a> {
    pub b: &'a Block,
    pub p: usize,
}

impl<'a> R<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.p.checked_add(n).and_then(|e| self.b.data.get(self.p..e)).ok_or(Error::BlockEof {
            block: self.b.type_name.clone(),
            at: self.p,
        })?;
        self.p += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }
    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    pub fn v4(&mut self) -> Result<[f32; 4]> {
        Ok([self.f32()?, self.f32()?, self.f32()?, self.f32()?])
    }
    pub fn v3(&mut self) -> Result<[f32; 3]> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    /// An element counter for `size` bytes: there cannot be more than the remaining data holds.
    pub fn count(&mut self, size: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        match n.saturating_mul(size) <= self.b.data.len() - self.p {
            true => Ok(n),
            false => Err(Error::BlockEof {
                block: self.b.type_name.clone(),
                at: self.p,
            }),
        }
    }
    pub fn u16s(&mut self) -> Result<Vec<u16>> {
        let n = self.count(2)?;
        (0..n).map(|_| self.u16()).collect()
    }
    pub fn u32s(&mut self) -> Result<Vec<u32>> {
        let n = self.count(4)?;
        (0..n).map(|_| self.u32()).collect()
    }
    pub fn refs(&mut self) -> Result<Vec<Ref>> {
        let n = self.count(4)?;
        (0..n).map(|_| self.i32()).collect()
    }
    pub fn end(self) -> Result<()> {
        match self.b.data.len() - self.p {
            0 => Ok(()),
            left => Err(Error::BlockTrailing {
                block: self.b.type_name.clone(),
                left,
            }),
        }
    }
}

/// Collision filter: layer (1 Static, 2 AnimStatic, 13 Terrain, 15 NonCollidable…), flags, group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub layer: u8,
    pub flags: u8,
    pub group: u16,
}

impl Filter {
    fn of(v: u32) -> Filter {
        Filter {
            layer: v as u8,
            flags: (v >> 8) as u8,
            group: (v >> 16) as u16,
        }
    }
}

/// A body.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub shape: Ref,
    pub filter: Filter,
    /// The body's translation and rotation (x, y, z, w) in Havok units; they apply only to `bhkRigidBodyT`.
    pub translation: [f32; 4],
    pub rotation: [f32; 4],
    pub mass: f32,
    /// 0 means motionless (Fixed), 7 is Fixed in Skyrim…
    pub motion: u8,
    pub constraints: Vec<Ref>,
    pub flags: u16,
    /// `bhkRigidBodyT`: translation and rotation apply.
    pub moved: bool,
}

/// A chunk of a compressed mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub translation: [f32; 4],
    pub material: u32,
    pub reference: u16,
    pub transform: u16,
    pub vertices: Vec<u16>,
    pub indices: Vec<u16>,
    pub strips: Vec<u16>,
    pub welding: Vec<u16>,
}

/// A compressed mesh (`bhkCompressedMeshShapeData`).
#[derive(Clone, Debug, PartialEq)]
pub struct CompressedMesh {
    pub error: f32,
    pub min: [f32; 4],
    pub max: [f32; 4],
    /// Material and filter.
    pub materials: Vec<(u32, Filter)>,
    pub transforms: Vec<([f32; 4], [f32; 4])>,
    pub big_vertices: Vec<[f32; 4]>,
    /// Vertices, material, welding.
    pub big_triangles: Vec<([u16; 3], u32, u16)>,
    pub chunks: Vec<Chunk>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Mopp { shape: Ref, scale: f32, offset: [f32; 4], code: usize },
    Compressed { target: Ref, scale: [f32; 4], data: Ref },
    CompressedData(Box<CompressedMesh>),
    Box { material: u32, radius: f32, half: [f32; 3] },
    Sphere { material: u32, radius: f32 },
    Capsule { material: u32, radius: f32, a: [f32; 3], ra: f32, b: [f32; 3], rb: f32 },
    Cylinder { material: u32, a: [f32; 3], b: [f32; 3], radius: f32 },
    /// A convex hull: vertices and face planes (outward normal, offset).
    Convex { material: u32, radius: f32, vertices: Vec<[f32; 4]>, planes: Vec<[f32; 4]> },
    List { shapes: Vec<Ref>, material: u32 },
    Transform { shape: Ref, material: u32, radius: f32, matrix: [[f32; 4]; 4] },
    Strips { material: u32, radius: f32, scale: [f32; 4], data: Vec<Ref>, filters: Vec<u32> },
    StripsData { vertices: Vec<[f32; 3]>, triangles: Vec<[u16; 3]> },
}

fn body(b: &Block) -> Result<Body> {
    let mut r = R { b, p: 0 };
    let shape = r.i32()?;
    let filter = Filter::of(r.u32()?);
    // bhkWorldObjectCInfo, bhkEntityCInfo.
    r.take(20 + 4)?;
    // bhkRigidBodyCInfo2010: a repeat of the filter and response.
    r.take(20)?;
    let translation = r.v4()?;
    let rotation = r.v4()?;
    r.take(32)?;
    // Inertia tensor, centre of mass.
    r.take(48 + 16)?;
    let mass = r.f32()?;
    // Damping, time, gravity, friction, restitution, velocities, penetration.
    r.take(40)?;
    let motion = r.u8()?;
    r.take(7)?;
    r.take(12)?;
    let constraints = r.refs()?;
    let flags = r.u16()?;
    r.end()?;
    Ok(Body {
        shape,
        filter,
        translation,
        rotation,
        mass,
        motion,
        constraints,
        flags,
        moved: b.type_name == "bhkRigidBodyT",
    })
}

fn compressed(b: &Block) -> Result<CompressedMesh> {
    let mut r = R { b, p: 0 };
    r.take(16)?;
    let error = r.f32()?;
    let min = r.v4()?;
    let max = r.v4()?;
    r.take(2)?;
    r.u32s()?;
    r.u32s()?;
    r.u32s()?;
    let n = r.count(8)?;
    let materials = (0..n).map(|_| Ok((r.u32()?, Filter::of(r.u32()?)))).collect::<Result<_>>()?;
    r.u32()?;
    let n = r.count(32)?;
    let transforms = (0..n).map(|_| Ok((r.v4()?, r.v4()?))).collect::<Result<_>>()?;
    let n = r.count(16)?;
    let big_vertices = (0..n).map(|_| r.v4()).collect::<Result<_>>()?;
    let n = r.count(12)?;
    let big_triangles = (0..n)
        .map(|_| Ok(([r.u16()?, r.u16()?, r.u16()?], r.u32()?, r.u16()?)))
        .collect::<Result<_>>()?;
    let n = r.count(40)?;
    let chunks = (0..n)
        .map(|_| {
            Ok(Chunk {
                translation: r.v4()?,
                material: r.u32()?,
                reference: r.u16()?,
                transform: r.u16()?,
                vertices: r.u16s()?,
                indices: r.u16s()?,
                strips: r.u16s()?,
                welding: r.u16s()?,
            })
        })
        .collect::<Result<_>>()?;
    r.u32()?;
    r.end()?;
    Ok(CompressedMesh {
        error,
        min,
        max,
        materials,
        transforms,
        big_vertices,
        big_triangles,
        chunks,
    })
}

/// Parse a shape; `None` means the type is not supported.
pub fn shape(b: &Block) -> Result<Option<Shape>> {
    let mut r = R { b, p: 0 };
    let s = match &b.type_name[..] {
        "bhkMoppBvTreeShape" => {
            let shape = r.i32()?;
            r.take(12)?;
            let scale = r.f32()?;
            let code = r.u32()? as usize;
            let offset = r.v4()?;
            r.u8()?;
            r.take(code)?;
            Shape::Mopp { shape, scale, offset, code }
        }
        "bhkCompressedMeshShape" => {
            let target = r.i32()?;
            r.take(12)?;
            let scale = r.v4()?;
            r.take(20)?;
            Shape::Compressed { target, scale, data: r.i32()? }
        }
        "bhkCompressedMeshShapeData" => return Ok(Some(Shape::CompressedData(Box::new(compressed(b)?)))),
        "bhkBoxShape" => {
            let material = r.u32()?;
            let radius = r.f32()?;
            r.take(8)?;
            let half = r.v3()?;
            r.f32()?;
            Shape::Box { material, radius, half }
        }
        "bhkSphereShape" => Shape::Sphere { material: r.u32()?, radius: r.f32()? },
        "bhkCapsuleShape" => {
            let material = r.u32()?;
            let radius = r.f32()?;
            r.take(8)?;
            Shape::Capsule { material, radius, a: r.v3()?, ra: r.f32()?, b: r.v3()?, rb: r.f32()? }
        }
        "bhkCylinderShape" => {
            let material = r.u32()?;
            r.take(12)?;
            let (a, b) = (r.v4()?, r.v4()?);
            let radius = r.f32()?;
            r.take(12)?;
            Shape::Cylinder { material, a: xyz(a), b: xyz(b), radius }
        }
        "bhkConvexVerticesShape" => {
            let material = r.u32()?;
            let radius = r.f32()?;
            r.take(24)?;
            let n = r.count(16)?;
            let vertices = (0..n).map(|_| r.v4()).collect::<Result<_>>()?;
            let n = r.count(16)?;
            let planes = (0..n).map(|_| r.v4()).collect::<Result<_>>()?;
            Shape::Convex { material, radius, vertices, planes }
        }
        "bhkListShape" | "bhkConvexListShape" => {
            let shapes = r.refs()?;
            let material = r.u32()?;
            match &b.type_name[..] {
                "bhkListShape" => {
                    r.take(24)?;
                    r.u32s()?;
                }
                _ => drop(r.take(b.data.len() - r.p)?),
            }
            Shape::List { shapes, material }
        }
        "bhkTransformShape" | "bhkConvexTransformShape" => {
            let shape = r.i32()?;
            let material = r.u32()?;
            let radius = r.f32()?;
            r.take(8)?;
            let matrix = [r.v4()?, r.v4()?, r.v4()?, r.v4()?];
            Shape::Transform { shape, material, radius, matrix }
        }
        "bhkNiTriStripsShape" => {
            let material = r.u32()?;
            let radius = r.f32()?;
            r.take(24)?;
            let scale = r.v4()?;
            let data = r.refs()?;
            let filters = r.u32s()?;
            Shape::Strips { material, radius, scale, data, filters }
        }
        "NiTriStripsData" => return strips_data(b).map(Some),
        _ => return Ok(None),
    };
    r.end()?;
    Ok(Some(s))
}

/// Vertices and triangles of `NiTriStripsData` (the rest, normals, colors, UV, is not needed for collision).
fn strips_data(b: &Block) -> Result<Shape> {
    let mut r = R { b, p: 0 };
    r.take(4)?;
    let n = r.u16()? as usize;
    r.take(2)?;
    let mut vertices = Vec::new();
    if r.u8()? != 0 {
        for _ in 0..n {
            vertices.push(r.v3()?);
        }
    }
    let flags = r.u16()?;
    r.take(4)?;
    if r.u8()? != 0 {
        r.take(n * 12 * if flags & 0x1000 != 0 { 3 } else { 1 })?;
    }
    r.take(16)?;
    if r.u8()? != 0 {
        r.take(n * 16)?;
    }
    r.take(n * 8 * usize::from(flags & 1))?;
    r.take(2 + 4)?;
    r.u16()?;
    let strips = r.u16()? as usize;
    let lengths = (0..strips).map(|_| r.u16()).collect::<Result<Vec<_>>>()?;
    let mut triangles = Vec::new();
    if r.u8()? != 0 {
        for l in lengths {
            let s = (0..l).map(|_| r.u16()).collect::<Result<Vec<_>>>()?;
            triangles.extend(crate::nif::blocks::strip_triangles(&s));
        }
    }
    r.end()?;
    Ok(Shape::StripsData { vertices, triangles })
}

/// Triangles of one material and layer, in model space (game units).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub layer: u8,
    pub material: u32,
    /// The body is motionless (mass 0): a navmesh can be built on it.
    pub fixed: bool,
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// A model's collision.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collision {
    pub meshes: Vec<Mesh>,
    /// Blocks triangles could not be obtained from: index and type.
    pub skipped: Vec<(usize, String)>,
}

impl Collision {
    pub fn triangles(&self) -> usize {
        self.meshes.iter().map(|m| m.triangles.len()).sum()
    }

    /// Bounds of all triangles.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut it = self.meshes.iter().flat_map(|m| &m.vertices);
        let first = *it.next()?;
        Some(it.fold((first, first), |(lo, hi), v| {
            let f = |op: fn(f32, f32) -> f32, a: [f32; 3]| std::array::from_fn(|i| op(a[i], v[i]));
            (f(f32::min, lo), f(f32::max, hi))
        }))
    }
}

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + y * t[2] - z * t[1],
        v[1] + w * t[1] + z * t[0] - x * t[2],
        v[2] + w * t[2] + x * t[1] - y * t[0],
    ]
}

fn xyz(v: [f32; 4]) -> [f32; 3] {
    [v[0], v[1], v[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

impl CompressedMesh {
    /// Vertices and triangles (Havok units) with a material index.
    pub fn triangles(&self) -> Vec<(u32, [[f32; 3]; 3])> {
        let mut out = Vec::new();
        let big = |i: u16| self.big_vertices.get(i as usize).map(|v| xyz(*v));
        for (t, m, _) in &self.big_triangles {
            if let (Some(a), Some(b), Some(c)) = (big(t[0]), big(t[1]), big(t[2])) {
                out.push((*m, [a, b, c]));
            }
        }
        for c in &self.chunks {
            // Vertices are u16 triples with step error from the chunk corner; then the chunk transform.
            let v: Vec<[f32; 3]> = c
                .vertices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| add(xyz(c.translation), t.map(|x| f32::from(x) * self.error)))
                .map(|p| match self.transforms.get(c.transform as usize) {
                    Some((t, q)) => add(rotate(*q, p), xyz(*t)),
                    None => p,
                })
                .collect();
            let mut push = |t: [u16; 3]| {
                let g = |i: u16| v.get(i as usize).copied();
                if t[0] != t[1]
                    && t[1] != t[2]
                    && t[0] != t[2]
                    && let (Some(a), Some(b), Some(d)) = (g(t[0]), g(t[1]), g(t[2]))
                {
                    out.push((c.material, [a, b, d]));
                }
            };
            let mut at = 0;
            for &n in &c.strips {
                let s = c.indices.get(at..at + n as usize).unwrap_or(&[]);
                crate::nif::blocks::strip_triangles(s).into_iter().for_each(&mut push);
                at += n as usize;
            }
            // The remaining indices are separate triangles.
            let rest = c.indices.get(at..).unwrap_or(&[]);
            rest.as_chunks::<3>().0.iter().for_each(|t| push(*t));
        }
        out
    }
}

/// Convex hull faces: the vertices of each plane around in a circle, as a fan.
fn hull(vertices: &[[f32; 4]], planes: &[[f32; 4]]) -> Vec<[[f32; 3]; 3]> {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    };
    let size = vertices.iter().flat_map(|v| xyz(*v)).fold(0f32, |m, x| m.max(x.abs()));
    let mut out = Vec::new();
    for p in planes {
        let n = xyz(*p);
        let mut on: Vec<[f32; 3]> = vertices
            .iter()
            .map(|v| xyz(*v))
            .filter(|v| (dot(n, *v) + p[3]).abs() <= 1e-3 + size * 2e-3)
            .collect();
        if on.len() < 3 {
            continue;
        }
        let k = 1.0 / on.len() as f32;
        let c = on.iter().fold([0.0; 3], |a, v| add(a, v.map(|x| x * k)));
        let u = std::array::from_fn(|i| on[0][i] - c[i]);
        let w = cross(n, u);
        let angle = |v: &[f32; 3]| {
            let d = std::array::from_fn(|i| v[i] - c[i]);
            dot(d, w).atan2(dot(d, u))
        };
        on.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
        for i in 1..on.len() - 1 {
            out.push([on[0], on[i], on[i + 1]]);
        }
    }
    out
}

const FACES: [[usize; 3]; 12] = [
    [0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4],
    [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5],
];

fn cuboid(half: [f32; 3]) -> Vec<[[f32; 3]; 3]> {
    let v: Vec<[f32; 3]> = (0..8)
        .map(|i| std::array::from_fn(|k| if i >> k & 1 == 1 { half[k] } else { -half[k] }))
        .collect();
    FACES.iter().map(|t| t.map(|i| v[i])).collect()
}

/// A sphere or capsule as a polyhedron: accurate enough for navmesh and display.
fn capsule(a: [f32; 3], ra: f32, b: [f32; 3], rb: f32) -> Vec<[[f32; 3]; 3]> {
    round(a, ra, b, rb, 6)
}

/// A solid of revolution around `ab`: `m` rings per hemisphere, 0 means flat ends.
#[allow(non_snake_case)]
fn round(a: [f32; 3], ra: f32, b: [f32; 3], rb: f32, m: usize) -> Vec<[[f32; 3]; 3]> {
    const N: usize = 12;
    let M = m;
    let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let l = d.iter().map(|x| x * x).sum::<f32>().sqrt();
    let z = if l > 1e-6 { d.map(|x| x / l) } else { [0.0, 0.0, 1.0] };
    let t = if z[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    };
    let x = cross(t, z);
    let n = x.iter().map(|v| v * v).sum::<f32>().sqrt();
    let x = x.map(|v| v / n);
    let y = cross(z, x);
    // Rings from the bottom pole to the top; the equator twice, once per end.
    let rings: Vec<Vec<[f32; 3]>> = if M == 0 {
        [(a, 0.0), (a, ra), (b, rb), (b, 0.0)]
            .into_iter()
            .map(|(o, r)| {
                (0..N)
                    .map(|j| {
                        let th = std::f32::consts::TAU * j as f32 / N as f32;
                        std::array::from_fn(|q| o[q] + x[q] * th.cos() * r + y[q] * th.sin() * r)
                    })
                    .collect()
            })
            .collect()
    } else {
        (0..=2 * M + 1)
        .map(|i| {
            let (o, r, k) = if i <= M { (a, ra, i) } else { (b, rb, i - 1) };
            let phi = std::f32::consts::PI * (k as f32 / (2 * M) as f32 - 0.5);
            (0..N)
                .map(|j| {
                    let th = std::f32::consts::TAU * j as f32 / N as f32;
                    let (c, s, h) = (phi.cos() * th.cos() * r, phi.cos() * th.sin() * r, phi.sin() * r);
                    std::array::from_fn(|q| o[q] + x[q] * c + y[q] * s + z[q] * h)
                })
                .collect()
        })
        .collect()
    };
    let mut out = Vec::new();
    for w in rings.windows(2) {
        for j in 0..N {
            let k = (j + 1) % N;
            out.push([w[0][j], w[0][k], w[1][j]]);
            out.push([w[0][k], w[1][k], w[1][j]]);
        }
    }
    out
}

struct Walk<'a> {
    nif: &'a Nif,
    out: BTreeMap<(u8, u32, bool), Mesh>,
    skipped: Vec<(usize, String)>,
}

impl Walk<'_> {
    fn emit(&mut self, filter: Filter, material: u32, fixed: bool, tris: Vec<[[f32; 3]; 3]>, f: &dyn Fn([f32; 3]) -> [f32; 3]) {
        let m = self.out.entry((filter.layer, material, fixed)).or_insert_with(|| Mesh {
            layer: filter.layer,
            material,
            fixed,
            ..Mesh::default()
        });
        for t in tris {
            let t = t.map(f);
            // A non-numeric vertex (a broken file) does not build a navmesh.
            if t.iter().flatten().any(|x| !x.is_finite()) {
                continue;
            }
            let at = m.vertices.len() as u32;
            m.vertices.extend(t);
            m.triangles.push([at, at + 1, at + 2]);
        }
    }

    /// `f` maps from shape space (Havok units) to model space.
    fn shape(&mut self, r: Ref, filter: Filter, fixed: bool, depth: usize, f: &dyn Fn([f32; 3]) -> [f32; 3]) -> Result<()> {
        let Some(b) = usize::try_from(r).ok().and_then(|i| self.nif.blocks.get(i)) else {
            return Ok(());
        };
        // Real shapes never nest deeper: this is a reference loop.
        if depth > 16 {
            return Ok(());
        }
        let Some(s) = shape(b)? else {
            self.skipped.push((r as usize, b.type_name.clone()));
            return Ok(());
        };
        match s {
            Shape::Mopp { shape, .. } => self.shape(shape, filter, fixed, depth + 1, f)?,
            Shape::Compressed { scale, data, .. } => {
                let Some(Shape::CompressedData(d)) =
                    usize::try_from(data).ok().and_then(|i| self.nif.blocks.get(i)).map(shape_of).transpose()?.flatten()
                else {
                    self.skipped.push((r as usize, b.type_name.clone()));
                    return Ok(());
                };
                let mut by: BTreeMap<u32, Vec<[[f32; 3]; 3]>> = BTreeMap::new();
                for (m, t) in d.triangles() {
                    by.entry(m).or_default().push(t.map(|v| std::array::from_fn(|i| v[i] * scale[i])));
                }
                for (m, t) in by {
                    let (material, own) = d.materials.get(m as usize).copied().unwrap_or((0, filter));
                    // A chunk's layer is given by its material; 0 means not set.
                    let filter = if own.layer != 0 { own } else { filter };
                    self.emit(filter, material, fixed, t, f);
                }
            }
            Shape::CompressedData(_) | Shape::StripsData { .. } => {}
            Shape::Box { material, half, .. } => self.emit(filter, material, fixed, cuboid(half), f),
            Shape::Sphere { material, radius } => {
                self.emit(filter, material, fixed, capsule([0.0; 3], radius, [0.0; 3], radius), f)
            }
            Shape::Capsule { material, a, ra, b, rb, .. } => {
                self.emit(filter, material, fixed, capsule(a, ra, b, rb), f)
            }
            Shape::Cylinder { material, a, b, radius } => self.emit(filter, material, fixed, round(a, radius, b, radius, 0), f),
            Shape::Convex { material, vertices, planes, .. } => {
                self.emit(filter, material, fixed, hull(&vertices, &planes), f)
            }
            Shape::List { shapes, .. } => {
                for x in shapes {
                    self.shape(x, filter, fixed, depth + 1, f)?;
                }
            }
            Shape::Transform { shape, matrix: m, .. } => {
                // A column-major matrix: the fourth column is the translation.
                let g = |v: [f32; 3]| {
                    f(std::array::from_fn(|i| m[0][i] * v[0] + m[1][i] * v[1] + m[2][i] * v[2] + m[3][i]))
                };
                self.shape(shape, filter, fixed, depth + 1, &g)?;
            }
            Shape::Strips { material, scale, data, .. } => {
                for d in data {
                    let Some(Shape::StripsData { vertices, triangles }) =
                        usize::try_from(d).ok().and_then(|i| self.nif.blocks.get(i)).map(shape_of).transpose()?.flatten()
                    else {
                        continue;
                    };
                    // This shape's vertices are already in game units.
                    let v = |i: u16| vertices.get(i as usize).map(|v| -> [f32; 3] { std::array::from_fn(|k| v[k] * scale[k] / SCALE) });
                    let t = triangles.iter().filter_map(|t| Some([v(t[0])?, v(t[1])?, v(t[2])?])).collect();
                    self.emit(filter, material, fixed, t, f);
                }
            }
        }
        Ok(())
    }
}

fn shape_of(b: &Block) -> Result<Option<Shape>> {
    shape(b)
}

/// A model's collision: all bodies of the node tree. A broken reference is skipped, a broken block is an error.
pub fn collision(nif: &Nif) -> Result<Collision> {
    collision_scaled(nif, SCALE)
}

/// The same with Havok units multiplied by `scale` before the node transform: `SCALE` gives game units, 1.0 keeps
/// Havok units.
pub fn collision_scaled(nif: &Nif, scale: f32) -> Result<Collision> {
    collision_with(nif, scale, false)
}

/// What the CK's bounds pass over collision sees: Havok units (no scale to game units) and the root blocks' own
/// transforms not applied (from the CK code, 2026-12-08).
pub fn collision_for_bounds(nif: &Nif) -> Result<Collision> {
    collision_with(nif, 1.0, true)
}

fn collision_with(nif: &Nif, scale: f32, skip_root: bool) -> Result<Collision> {
    let mut w = Walk {
        nif,
        out: BTreeMap::new(),
        skipped: Vec::new(),
    };
    let mut seen = vec![false; nif.blocks.len()];
    let mut stack: Vec<(Ref, Transform, bool)> = nif.roots.iter().map(|r| (*r, Transform::IDENTITY, true)).collect();
    while let Some((r, parent, root)) = stack.pop() {
        let Some(i) = usize::try_from(r).ok().filter(|i| *i < seen.len()) else { continue };
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let (av, children) = match parse_block(&nif.blocks[i], nif.header.bs_version) {
            Ok(Some(Parsed::Node(n))) => (n.av, n.children),
            Ok(Some(Parsed::TriShape(s))) => (s.av, Vec::new()),
            Ok(Some(Parsed::Geometry(g))) => (g.av, Vec::new()),
            Ok(_) => continue,
            Err(e) => return Err(e),
        };
        let world = if root && skip_root { parent } else { parent.then(&av.transform) };
        stack.extend(children.into_iter().map(|c| (c, world, false)));
        let Some(o) = usize::try_from(av.collision).ok().and_then(|c| nif.blocks.get(c)) else { continue };
        if !matches!(&o.type_name[..], "bhkCollisionObject" | "bhkBlendCollisionObject" | "bhkSPCollisionObject") {
            continue;
        }
        let mut r = R { b: o, p: 0 };
        r.take(6)?;
        let b = r.i32()?;
        let Some(b) = usize::try_from(b).ok().and_then(|b| nif.blocks.get(b)) else { continue };
        if !matches!(&b.type_name[..], "bhkRigidBody" | "bhkRigidBodyT") {
            continue;
        }
        let b = body(b)?;
        let f = |v: [f32; 3]| {
            let v = if b.moved { add(rotate(b.rotation, v), xyz(b.translation)) } else { v };
            world.apply(v.map(|x| x * scale))
        };
        w.shape(b.shape, b.filter, b.mass == 0.0, 0, &f)?;
    }
    Ok(Collision {
        meshes: w.out.into_values().filter(|m| !m.triangles.is_empty()).collect(),
        skipped: w.skipped,
    })
}

/// A body by block index (for checks and display).
pub fn rigid_body(nif: &Nif, i: usize) -> Result<Option<Body>> {
    match nif.blocks.get(i) {
        Some(b) if matches!(&b.type_name[..], "bhkRigidBody" | "bhkRigidBodyT") => body(b).map(Some),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn bounds(t: &[[[f32; 3]; 3]]) -> ([f32; 3], [f32; 3]) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for v in t.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        (lo, hi)
    }

    /// Volume of a closed mesh: its sign and size show that the face winding is consistent and there are no holes.
    fn volume(t: &[[[f32; 3]; 3]]) -> f32 {
        t.iter()
            .map(|[a, b, c]| {
                (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0
            })
            .sum()
    }

    #[test]
    fn primitives() {
        let t = cuboid([1.0, 2.0, 3.0]);
        assert_eq!(bounds(&t), ([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]));
        assert!(close(volume(&t), 48.0), "{}", volume(&t));
        let t = capsule([0.0; 3], 1.0, [0.0, 0.0, 2.0], 1.0);
        let (lo, hi) = bounds(&t);
        assert!(close(lo[2], -1.0) && close(hi[2], 3.0));
        let c = volume(&round([0.0; 3], 1.0, [0.0, 0.0, 2.0], 1.0, 0));
        assert!((c - 6.0).abs() < 1e-3, "двенадцатиугольная призма: {c}");
        let full = std::f32::consts::PI * (4.0 / 3.0 + 2.0);
        assert!(volume(&t) > full * 0.9 && volume(&t) < full, "{} из {full}", volume(&t));
    }

    #[test]
    fn convex_hull_faces() {
        let mut v = Vec::new();
        for i in 0..8 {
            v.push([if i & 1 == 1 { 1.0 } else { -1.0 }, if i & 2 == 2 { 1.0 } else { -1.0 }, if i & 4 == 4 { 1.0 } else { -1.0 }, 0.0]);
        }
        let p: Vec<[f32; 4]> = (0..6)
            .map(|i| {
                let mut n = [0.0, 0.0, 0.0, -1.0];
                n[i / 2] = if i % 2 == 0 { 1.0 } else { -1.0 };
                n
            })
            .collect();
        let t = hull(&v, &p);
        assert_eq!(t.len(), 12);
        assert!(close(volume(&t), 8.0), "{}", volume(&t));
    }

    #[test]
    fn quaternion() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let v = rotate([0.0, 0.0, h, h], [1.0, 0.0, 0.0]);
        assert!(close(v[0], 0.0) && close(v[1], 1.0) && close(v[2], 0.0));
    }

    #[test]
    fn chunk_strips_and_list() {
        let m = CompressedMesh {
            error: 0.5,
            min: [0.0; 4],
            max: [0.0; 4],
            materials: vec![],
            transforms: vec![([10.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0])],
            big_vertices: vec![[0.0; 4], [1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]],
            big_triangles: vec![([0, 1, 2], 3, 0), ([0, 1, 9], 3, 0)],
            chunks: vec![Chunk {
                translation: [1.0, 1.0, 1.0, 0.0],
                material: 5,
                reference: 0xFFFF,
                transform: 0,
                vertices: vec![0, 0, 0, 2, 0, 0, 0, 2, 0, 2, 2, 0],
                indices: vec![0, 1, 2, 3, 0, 1, 3],
                strips: vec![4],
                welding: vec![],
            }],
        };
        let t = m.triangles();
        assert_eq!(t.len(), 1 + 2 + 1);
        assert_eq!(t[0].0, 3);
        assert_eq!(t[1], (5, [[11.0, 1.0, 1.0], [12.0, 1.0, 1.0], [11.0, 2.0, 1.0]]));
        assert_eq!(t[3].1[2], [12.0, 2.0, 1.0]);
    }
}
