//! The model scene for rendering: walking the node tree from the roots accumulating transforms; the output is
//! a list of meshes with a world transform, material and transparency.

use crate::nif::blocks::{
    AlphaProperty, EffectShader, LightingShader, Parsed, Ref, Transform, TriShape, attr,
    parse_block,
};
use crate::nif::particles::{self, SkyShader, WaterShader};
use crate::nif::{Nif, Result};

/// A mesh's material.
#[derive(Clone, Debug, PartialEq)]
pub enum Material {
    /// BSLightingShaderProperty and the texture paths from its BSShaderTextureSet (by slot, lowercase,
    /// with `\` → `/`; an empty slot is an empty string).
    Lighting {
        shader: LightingShader,
        textures: Vec<String>,
    },
    Effect(EffectShader),
    Sky(SkyShader),
    Water(WaterShader),
}

impl Material {
    /// The main texture (diffuse, or the effect's source texture).
    pub fn base_texture(&self) -> Option<String> {
        let t = match self {
            Material::Lighting { textures, .. } => textures.first().cloned().unwrap_or_default(),
            Material::Effect(e) => texture_path(&e.source_texture),
            Material::Sky(s) => texture_path(&s.texture),
            Material::Water(_) => String::new(),
        };
        (!t.is_empty()).then_some(t)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// BSTriShape block index.
    pub block: usize,
    pub name: String,
    /// Transform into model space (the product from the root).
    pub world: Transform,
    pub shape: TriShape,
    pub material: Option<Material>,
    pub alpha: Option<AlphaProperty>,
    /// The object or one of its ancestors is hidden (flag 0x1): markers, utility geometry.
    pub hidden: bool,
    /// Of a dismembered mesh: the body part of each partition and how many of the triangles are its, one after another.
    pub parts: Vec<(u16, usize)>,
}

impl Mesh {
    /// The triangles left when the biped slot (30…61) is covered: all others, or none if the mesh is not in parts. The
    /// number of a part is that of a slot, or 100 or 200 more.
    pub fn uncovered(&self, slot: u16) -> Vec<[u16; 3]> {
        let mut at = 0;
        let mut out = Vec::new();
        for &(part, n) in &self.parts {
            let of = match part {
                130..=161 => part - 100,
                230..=261 => part - 200,
                _ => part,
            };
            if of != slot {
                out.extend_from_slice(&self.shape.triangles[at..at + n]);
            }
            at += n;
        }
        out
    }

    /// A skinned mesh. In SSE the vertices come from NiSkinPartition, in the bind pose,
    /// without bones.
    pub fn is_skinned(&self) -> bool {
        self.shape.skin >= 0
    }

    /// Whether there is anything to draw.
    pub fn has_geometry(&self) -> bool {
        !self.shape.vertices.positions.is_empty() && !self.shape.triangles.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub meshes: Vec<Mesh>,
    /// Blocks in the node tree that are not parsed (particles, cameras and the like): index and type.
    pub skipped: Vec<(usize, String)>,
    /// Blocks with a non-numeric (NaN/inf) transform in the file, replaced with identity. Happens with
    /// animated nodes: the game takes the value from the controller.
    pub bad_transforms: Vec<usize>,
}

/// Build the scene. A broken reference or a cycle in the tree does not break parsing: the node is skipped.
pub fn scene(nif: &Nif) -> Result<Scene> {
    scene_with(nif, false)
}

/// The scene in the root's own space: the transforms of the root blocks themselves are not applied, only those below
/// them. That is how the CK walks a model when it computes OBND (from the CK code, 2026-12-08).
pub fn scene_from_root(nif: &Nif) -> Result<Scene> {
    scene_with(nif, true)
}

fn scene_with(nif: &Nif, skip_root: bool) -> Result<Scene> {
    let bs = nif.header.bs_version;
    let mut parsed: Vec<Option<Parsed>> = nif
        .blocks
        .iter()
        .map(|b| parse_block(b, bs))
        .collect::<Result<_>>()?;
    if skip_root {
        for &root in &nif.roots {
            match usize::try_from(root).ok().and_then(|i| parsed.get_mut(i)) {
                Some(Some(Parsed::Node(n))) => n.av.transform = Transform::IDENTITY,
                Some(Some(Parsed::TriShape(s))) => s.av.transform = Transform::IDENTITY,
                Some(Some(Parsed::Geometry(g))) => g.av.transform = Transform::IDENTITY,
                _ => {}
            }
        }
    }
    let mut out = Scene::default();
    let mut seen = vec![false; nif.blocks.len()];
    for &root in &nif.roots {
        walk(
            nif,
            &parsed,
            root,
            &Transform::IDENTITY,
            false,
            &mut seen,
            &mut out,
        );
    }
    Ok(out)
}

fn get(parsed: &[Option<Parsed>], r: Ref) -> Option<&Parsed> {
    usize::try_from(r)
        .ok()
        .and_then(|i| parsed.get(i))
        .and_then(|p| p.as_ref())
}

fn walk(
    nif: &Nif,
    parsed: &[Option<Parsed>],
    r: Ref,
    parent: &Transform,
    hidden: bool,
    seen: &mut [bool],
    out: &mut Scene,
) {
    let Ok(i) = usize::try_from(r) else { return };
    if i >= seen.len() || seen[i] {
        return;
    }
    seen[i] = true;
    match &parsed[i] {
        Some(Parsed::Node(n)) => {
            let world = parent.then(&finite(&n.av.transform, i, out));
            let hidden = hidden || n.av.hidden();
            for &c in &n.children {
                walk(nif, parsed, c, &world, hidden, seen, out);
            }
        }
        Some(Parsed::TriShape(s)) => {
            let mut shape = s.clone();
            let mut parts = Vec::new();
            // SSE: a skinned mesh has its vertices in the NiSkinPartition shared buffer.
            if shape.vertices.positions.is_empty()
                && let Some(Parsed::SkinInstance(si)) = get(parsed, s.skin)
                && let Some(Parsed::SkinPartition(sp)) = get(parsed, si.partition)
            {
                shape.vertices = sp.vertices.clone();
                let by = sp.by_part();
                if si.body_parts.len() == by.len() {
                    parts = si.body_parts.iter().zip(&by).map(|(b, t)| (b.1, t.len())).collect();
                }
                shape.triangles = by.concat();
            }
            // BSDynamicTriShape (heads): positions are in their own array, the engine updates them.
            if shape.vertices.positions.is_empty() && !shape.dynamic.is_empty() {
                shape.vertices.positions =
                    shape.dynamic.iter().map(|v| [v[0], v[1], v[2]]).collect();
            }
            push_mesh(nif, parsed, i, parent, hidden, shape, out);
            if let Some(m) = out.meshes.last_mut() {
                m.parts = parts;
            }
        }
        Some(Parsed::Geometry(g)) => {
            let Some(Parsed::GeometryData(d)) = get(parsed, g.data) else {
                out.skipped.push((i, nif.blocks[i].type_name.clone()));
                return;
            };
            let v = &d.vertices;
            let mut attrs = 0u16;
            for (on, a) in [
                (!v.positions.is_empty(), attr::VERTEX),
                (!v.uvs.is_empty(), attr::UVS),
                (!v.normals.is_empty(), attr::NORMALS),
                (!v.tangents.is_empty(), attr::TANGENTS),
                (!v.colors.is_empty(), attr::COLORS),
            ] {
                if on {
                    attrs |= a;
                }
            }
            let shape = TriShape {
                av: g.av.clone(),
                bound: d.bound,
                skin: g.skin,
                shader: g.shader,
                alpha: g.alpha,
                vertex_desc: (attrs as u64) << 44,
                num_vertices: v.positions.len() as u16,
                num_triangles: d.triangles.len() as u16,
                vertices: v.clone(),
                triangles: d.triangles.clone(),
                dynamic: Vec::new(),
                has_particle_data: false,
                segments: Vec::new(),
            };
            push_mesh(nif, parsed, i, parent, hidden, shape, out);
        }
        Some(_) => {}
        None => out.skipped.push((i, nif.blocks[i].type_name.clone())),
    }
}

fn push_mesh(
    nif: &Nif,
    parsed: &[Option<Parsed>],
    i: usize,
    parent: &Transform,
    hidden: bool,
    s: TriShape,
    out: &mut Scene,
) {
    let (material, alpha) = dressed(nif, parsed, s.shader, s.alpha);
    let world = parent.then(&finite(&s.av.transform, i, out));
    out.meshes.push(Mesh {
        block: i,
        name: nif
            .string(s.av.net.name)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default(),
        world,
        hidden: hidden || s.av.hidden(),
        shape: s,
        material,
        alpha,
        parts: Vec::new(),
    });
}

/// The material and the transparency of a particle system.
pub fn dress(nif: &Nif, shader: Ref, alpha: Ref) -> (Option<Material>, Option<AlphaProperty>) {
    // Only the blocks that are asked about are read.
    let mut parsed: Vec<Option<Parsed>> = vec![None; nif.blocks.len()];
    let mut read = |r: Ref| {
        let i = usize::try_from(r).ok().filter(|i| *i < parsed.len())?;
        parsed[i] = parse_block(&nif.blocks[i], nif.header.bs_version).ok().flatten();
        if let Some(Parsed::Lighting(l)) = &parsed[i] { Some(l.texture_set) } else { None }
    };
    if let Some(set) = read(shader) {
        read(set);
    }
    read(alpha);
    dressed(nif, &parsed, shader, alpha)
}

fn dressed(nif: &Nif, parsed: &[Option<Parsed>], shader: Ref, alpha: Ref) -> (Option<Material>, Option<AlphaProperty>) {
            let material = match get(parsed, shader) {
                Some(Parsed::Lighting(l)) => Some(Material::Lighting {
                    shader: l.clone(),
                    textures: match get(parsed, l.texture_set) {
                        Some(Parsed::TextureSet(t)) => {
                            t.textures.iter().map(|t| texture_path(t)).collect()
                        }
                        _ => Vec::new(),
                    },
                }),
                Some(Parsed::Effect(e)) => Some(Material::Effect(e.clone())),
                _ => usize::try_from(shader).ok().and_then(|n| nif.blocks.get(n)).and_then(|b| particles::effect(b).ok()?).and_then(|e| match e {
                    particles::Effect::Sky(s) => Some(Material::Sky(s)),
                    particles::Effect::Water(w) => Some(Material::Water(w)),
                    _ => None,
                }),
            };
            let alpha = match get(parsed, alpha) {
                Some(Parsed::Alpha(a)) => Some(a.clone()),
                _ => None,
            };
            (material, alpha)
}

fn finite(t: &Transform, block: usize, out: &mut Scene) -> Transform {
    let ok = t
        .translation
        .iter()
        .chain(t.rotation.iter().flatten())
        .all(|x| x.is_finite())
        && t.scale.is_finite();
    if ok {
        *t
    } else {
        out.bad_transforms.push(block);
        Transform::IDENTITY
    }
}

/// A texture path as in the archive: lowercase, `/`.
pub fn texture_path(b: &[u8]) -> String {
    String::from_utf8_lossy(b).to_lowercase().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A helmet hides the part of the hair in its slot and leaves the rest; a mesh without parts goes whole.
    #[test]
    fn covered_parts() {
        let mut m = scene(&Nif::parse(&openck_testdata::door()).unwrap()).unwrap().meshes.remove(0);
        m.shape.triangles = (0..5).map(|i| [i, 0, 0]).collect();
        let left = |m: &Mesh, slot| m.uncovered(slot).iter().map(|t| t[0]).collect::<Vec<_>>();
        assert_eq!(left(&m, 31), []);
        m.parts = vec![(131, 2), (141, 1), (230, 1), (31, 1)];
        assert_eq!([31, 41, 30, 50].map(|s| left(&m, s)), [vec![2, 3], vec![0, 1, 3, 4], vec![0, 1, 2, 4], vec![0, 1, 2, 3, 4]]);
    }
}
