//! Models built here and not read from a NIF: the landscape of a cell, water.

use glam::{Mat4, Vec3};
use openck_session::{LandLayer, LodTrees, SceneLand};

use super::load::{Kind, Look, MeshData, ModelData, Vertex, flag};

pub const CELL: f32 = 4096.0;
/// Between two points of the landscape.
const STEP: f32 = 128.0;
/// Points on a side of a cell and of its quadrant.
const SIDE: usize = 33;
const QUAD: usize = 17;
/// Landscape squares to one repeat of a texture: the CK's fLandTextureTilingMult.
const TILING: i32 = 3;
/// NiAlphaProperty: blended by source alpha and one minus source alpha.
const BY_ALPHA: u16 = 1 | 6 << 1 | 7 << 5;

fn unit(v: Vec3) -> [i8; 4] {
    let [x, y, z] = v.normalize_or(Vec3::Z).to_array().map(|c| (c * 127.0).round() as i8);
    [x, y, z, 0]
}

/// The normal at a point by its neighbours, for a landscape that has none.
fn slope(h: &[f32], r: usize, c: usize) -> Vec3 {
    let at = |r: usize, c: usize| h[r.min(SIDE - 1) * SIDE + c.min(SIDE - 1)];
    let dx = at(r, c + 1) - at(r, c.saturating_sub(1));
    let dy = at(r + 1, c) - at(r.saturating_sub(1), c);
    let steps = |i: usize| if i == 0 || i == SIDE - 1 { STEP } else { 2.0 * STEP };
    Vec3::new(-dx / steps(c), -dy / steps(r), 1.0)
}

/// The opacity of a layer at a point; the base has none.
fn share(layer: &LandLayer, i: usize) -> f32 {
    layer.opacity.as_ref().and_then(|o| o.get(i)).map_or(0.0, |v| v.clamp(0.0, 1.0))
}

/// The landscape of the cell `grid`, its south-west corner at the origin. The base layer of a quadrant is a mesh, every
/// layer above it is another one with its part in the vertex alpha.
/// ⚠ The CK's arrays start the texture anew in every quadrant; here it runs through, so that there are no seams.
pub fn land(l: &SceneLand, grid: (i32, i32)) -> ModelData {
    let mut out = ModelData::default();
    if l.heights.len() != SIDE * SIDE {
        return out;
    }
    let start = [grid.0, grid.1].map(|g| (g * 32).rem_euclid(TILING) as f32);
    for (q, layers) in l.quadrants.iter().enumerate() {
        let (c0, r0) = ((q & 1) * (QUAD - 1), (q >> 1) * (QUAD - 1));
        // The opacities are shares of the whole, and the base is what is left of it. Drawn one over another, a layer has to
        // hide as much as is its share of what there is up to it.
        let mut under: Vec<f32> = (0..QUAD * QUAD).map(|i| (1.0 - layers.iter().map(|l| share(l, i)).sum::<f32>()).max(0.0)).collect();
        for (n, layer) in layers.iter().enumerate() {
            if layer.opacity.is_some() {
                under.iter_mut().enumerate().for_each(|(i, u)| *u += share(layer, i));
            }
            let vertices = (0..QUAD * QUAD)
                .map(|i| {
                    let (r, c) = (r0 + i / QUAD, c0 + i % QUAD);
                    let p = r * SIDE + c;
                    let normal = match l.normals.as_ref().and_then(|n| n.get(p)) {
                        Some(n) => Vec3::from(n.map(f32::from)),
                        None => slope(&l.heights, r, c),
                    };
                    let [red, green, blue] = l.colors.as_ref().and_then(|c| c.get(p)).copied().unwrap_or([255; 3]);
                    let opacity = if layer.opacity.is_none() { 1.0 } else { share(layer, i) / under[i].max(1e-6) };
                    Vertex {
                        position: [c as f32 * STEP, r as f32 * STEP, l.heights[p]],
                        uv: [(start[0] + c as f32) / TILING as f32, (start[1] + r as f32) / TILING as f32],
                        normal: unit(normal),
                        along_u: [127, 0, 0, 0],
                        along_v: [0, 127, 0, 0],
                        color: [red, green, blue, (opacity.clamp(0.0, 1.0) * 255.0).round() as u8],
                    }
                })
                .collect();
            let m = MeshData {
                name: format!("Land{q}.{n}"),
                world: Mat4::IDENTITY,
                vertices,
                indices: triangles(layer),
                center: Vec3::ZERO,
                radius: 0.0,
                look: Look {
                    land: true,
                    flags2: flag::DEPTH_WRITE | flag::VERTEX_COLORS,
                    alpha_flags: if layer.opacity.is_some() { BY_ALPHA } else { 0 },
                    textures: layer.textures.clone(),
                    ..Default::default()
                },
            };
            if !m.indices.is_empty() {
                out.push(m);
            }
        }
    }
    out
}

/// The triangles where the layer is seen. A square is split along a diagonal that alternates like a chessboard, as in
/// the CK.
fn triangles(layer: &LandLayer) -> Vec<[u16; 3]> {
    let mut out = Vec::new();
    let at = |r: usize, c: usize| (r * QUAD + c) as u16;
    let seen = |i: u16| layer.opacity.as_ref().is_none_or(|o| o.get(usize::from(i)).is_some_and(|&a| a > 0.0));
    for r in 0..QUAD - 1 {
        for c in 0..QUAD - 1 {
            let (a, b, d, e) = (at(r, c), at(r, c + 1), at(r + 1, c), at(r + 1, c + 1));
            let pair = if (r + c) % 2 == 0 { [[a, b, e], [a, e, d]] } else { [[a, b, d], [b, e, d]] };
            out.extend(pair.into_iter().filter(|t| t.iter().any(|&i| seen(i))));
        }
    }
    out
}

/// Bare triangles, each with its own normal: collision.
pub fn solid(triangles: &[[Vec3; 3]]) -> ModelData {
    let mut out = ModelData::default();
    // The indices are 16 bits long.
    for (n, part) in triangles.chunks(usize::from(u16::MAX) / 3).enumerate() {
        let vertices = part.iter().flat_map(|t| {
            let normal = unit((t[1] - t[0]).cross(t[2] - t[0]));
            t.map(|p| Vertex { position: p.to_array(), uv: [0.0; 2], normal, along_u: [0; 4], along_v: [0; 4], color: [90, 170, 255, 255] })
        });
        let look = Look { flags1: flag::DEPTH_TEST | flag::DECAL, flags2: flag::VERTEX_COLORS | flag::DOUBLE_SIDED, ..Default::default() };
        out.push(MeshData {
            name: format!("Collision{n}"),
            world: Mat4::IDENTITY,
            vertices: vertices.collect(),
            indices: (0..part.len() as u16).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect(),
            center: Vec3::ZERO,
            radius: 0.0,
            look,
        });
    }
    out
}

/// The water of an exterior cell, its south-west corner at the origin; how it looks is told by who draws it.
pub fn water() -> ModelData {
    let at = |x: f32, y: f32| Vertex {
        position: [x * CELL, y * CELL, 0.0],
        normal: [0, 0, 127, 0],
        color: [255; 4],
        ..Default::default()
    };
    let mut out = ModelData::default();
    out.push(MeshData {
        name: "Water".into(),
        world: Mat4::IDENTITY,
        vertices: vec![at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        center: Vec3::ZERO,
        radius: 0.0,
        look: water_look(),
    });
    out
}

pub fn water_look() -> Look {
    Look { kind: Kind::Water, flags2: flag::DOUBLE_SIDED, ..Default::default() }
}

/// Trees seen from afar, each as two pictures standing crosswise, round `corner` of the world.
pub fn trees(t: &LodTrees, corner: Vec3) -> ModelData {
    let mut look = Look { flags2: flag::DEPTH_WRITE | flag::DOUBLE_SIDED, alpha_flags: 0x200 | 4 << 10, alpha_threshold: 0.4, clamp: 0, ..Default::default() };
    look.textures[0] = t.atlas.clone();
    let mut out = ModelData::default();
    // Eight vertices a tree, and a mesh has 65 536 at most.
    for part in t.trees.chunks(8000) {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for x in part {
            let ([w, h], [u0, v0, u1, v1]) = t.types[x.kind];
            let (half, high) = (w * x.scale * 0.5, h * x.scale);
            let foot = Vec3::from(x.pos) - corner;
            for turn in [0.0, std::f32::consts::FRAC_PI_2] {
                let along = Vec3::new((x.rotation + turn).cos(), (x.rotation + turn).sin(), 0.0) * half;
                let first = vertices.len() as u16;
                for (side, up, uv) in [(-1.0, 0.0, [u0, v1]), (1.0, 0.0, [u1, v1]), (1.0, 1.0, [u1, v0]), (-1.0, 1.0, [u0, v0])] {
                    let position = (foot + along * side + Vec3::Z * (high * up)).to_array();
                    // Lit as the ground under them.
                    vertices.push(Vertex { position, uv, normal: [0, 0, 127, 0], color: [255; 4], ..Default::default() });
                }
                indices.extend([[first, first + 1, first + 2], [first, first + 2, first + 3]]);
            }
        }
        out.push(MeshData { name: "Trees".into(), world: Mat4::IDENTITY, vertices, indices, center: Vec3::ZERO, radius: 0.0, look: look.clone() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn land_of_two_layers() {
        let base = LandLayer { texture: None, textures: Default::default(), opacity: None };
        let mut opacity = vec![0.0; QUAD * QUAD];
        opacity[0] = 1.0;
        let top = LandLayer { texture: None, textures: Default::default(), opacity: Some(opacity) };
        let mut half = vec![0.0; QUAD * QUAD];
        half[40] = 0.5;
        let low = LandLayer { opacity: Some(half.clone()), ..base.clone() };
        half[40] = 0.25;
        let high = LandLayer { opacity: Some(half), ..base.clone() };
        let l = SceneLand {
            form: openck_plugins::GlobalId(1),
            heights: (0..SIDE * SIDE).map(|i| (i % SIDE) as f32 * STEP).collect(),
            normals: None,
            colors: None,
            quadrants: [vec![base.clone()], vec![base.clone()], vec![base.clone(), low, high], vec![base, top]],
        };
        let m = land(&l, (-1, 2));
        assert_eq!(m.meshes.len(), 7);
        // A quarter, a half and a quarter: the half hides two thirds of the base, the last one a quarter of it all.
        assert_eq!([3, 4].map(|i| m.meshes[i].vertices[40].color[3]), [170, 64]);
        let around = m.meshes[3].indices.len();
        assert_eq!(m.triangles, 4 * 512 + 2 + 2 * around, "only the triangles round the point");
        assert_eq!(m.bounds, Some((Vec3::ZERO, Vec3::splat(CELL))));
        // The slope goes up to the east at 45°, the normal leans back.
        assert_eq!((m.meshes[0].vertices[20].normal, m.meshes[0].vertices[0].normal), ([-90, 0, 90, 0], [-90, 0, 90, 0]));
        // −32 squares are one more than −11 repeats.
        assert!((m.meshes[0].vertices[0].uv[0] - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(m.meshes[5].vertices[0].position, [2048.0, 2048.0, 2048.0]);
        assert_eq!((m.meshes[6].vertices[0].color[3], m.meshes[6].vertices[1].color[3]), (255, 0));
        assert!(m.meshes[5].look.alpha_flags == 0 && m.meshes[6].look.blend());
    }
}
