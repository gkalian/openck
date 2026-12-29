//! Reading models and textures on worker threads. No OpenGL here: the results are plain bytes for [`super::Renderer`].

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

use glam::{Mat4, Vec3};
use openck_data::DataFs;
use openck_lang::pick;
use openck_mesh::dds::{Dds, Format};
use openck_mesh::nif::blocks::{AlphaProperty, ShaderExtra, Transform};
use openck_mesh::nif::cloud::{Dot, Live, Rib};
use openck_mesh::nif::particles::Placed;
use openck_mesh::nif::scene::{dress, texture_path};
use openck_mesh::nif::play::What;
use openck_mesh::nif::{Material, Mesh, Nif, Parsed, Play, parse_block, scene, scene_on, skeleton, skins};
use openck_session::{ModelRef, alternate_for};

use super::rig::{Hang, Rig};

/// The name of the worker threads: a panic there is caught and shown in the window, not as a crash.
pub const THREAD: &str = "loader";

/// The path of the built-in ground plane: a square from −512 to 512 at z = 0, as in the CK's Preview Window.
pub const GROUND: &str = "*ground";
const GROUND_HALF: f32 = 512.0;
/// ⚠ The CK takes the number of tiles from fPreviewLandTextureTiles; this value is by eye.
const GROUND_TILES: f32 = 4.0;

/// Which of the compressed formats the video card takes; the others are unpacked here.
#[derive(Clone, Copy, Debug, Default)]
pub struct Caps {
    pub s3tc: bool,
    pub bptc: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// −1..1 as −127..127.
    pub normal: [i8; 4],
    /// Along +U of the texture (`bitangents` in the NIF: checked on game meshes against dP/dU).
    pub along_u: [i8; 4],
    /// Along +V, down the picture (`tangents` in the NIF).
    pub along_v: [i8; 4],
    pub color: [u8; 4],
}

pub const STRIDE: usize = 36;
const _: () = assert!(size_of::<Vertex>() == STRIDE);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Lighting,
    Effect,
    /// It has no colour, it only bends the picture behind it.
    Haze,
    /// Its look is not of the model: [`super::Draw::water`].
    Water,
}

/// What the shaders need to know of a material.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub kind: Kind,
    /// NiAlphaProperty flags and threshold; 0 without one.
    pub alpha_flags: u16,
    pub alpha_threshold: f32,
    pub flags1: u32,
    pub flags2: u32,
    /// Offset, then scale.
    pub uv: [f32; 4],
    /// 0 clamps both, 1 clamps S, 2 clamps T, 3 repeats both.
    pub clamp: u32,
    pub alpha: f32,
    /// How strongly haze bends.
    pub haze: f32,
    /// Lighting: the emissive colour and its multiple. Effect: the base colour, w is its scale.
    pub emissive: [f32; 4],
    /// Colour and strength.
    pub specular: [f32; 4],
    pub glossiness: f32,
    pub env_scale: f32,
    pub tint: [f32; 3],
    /// Effect: start and stop angle, start and stop opacity.
    pub falloff: [f32; 4],
    /// Paths by slot, empty where there is none. For an effect 0 is the source, 1 the greyscale palette.
    pub textures: [String; 8],
    /// How the diffuse takes its colour: 0 is multiplied by `tint`, 1 a skin of the colour `tint`, 2 a face with a mask.
    pub tone: i32,
    /// Landscape: only the vertex alpha blends it, and its layers go one after another with the opaque meshes.
    pub land: bool,
}

pub mod flag {
    //! BSLightingShaderProperty and BSEffectShaderProperty flags; the ones only shaders read are in `common.glsl`.
    pub const ENVIRONMENT: u32 = 0x80;
    pub const REFRACTION: u32 = 0x8000;
    pub const MODEL_NORMALS: u32 = 0x1000;
    pub const EYE_ENVIRONMENT: u32 = 0x2_0000;
    pub const DECAL: u32 = 0x400_0000 | 0x800_0000;
    pub const DEPTH_TEST: u32 = 0x8000_0000;
    pub const VERTEX_ALPHA: u32 = 0x8;
    // The second word.
    pub const DEPTH_WRITE: u32 = 0x1;
    pub const DOUBLE_SIDED: u32 = 0x10;
    pub const VERTEX_COLORS: u32 = 0x20;
    pub const GLOW_MAP: u32 = 0x40;
    /// Moved by the wind: a tree.
    pub const TREE_ANIM: u32 = 0x2000_0000;
}

impl Default for Look {
    fn default() -> Self {
        Look {
            kind: Kind::Lighting,
            alpha_flags: 0,
            alpha_threshold: 0.0,
            flags1: flag::DEPTH_TEST,
            flags2: flag::DEPTH_WRITE,
            uv: [0.0, 0.0, 1.0, 1.0],
            clamp: 3,
            alpha: 1.0,
            haze: 0.0,
            emissive: [0.0, 0.0, 0.0, 1.0],
            specular: [0.0; 4],
            glossiness: 80.0,
            env_scale: 0.0,
            tint: [1.0; 3],
            falloff: [0.0, 0.0, 1.0, 1.0],
            textures: Default::default(),
            tone: 0,
            land: false,
        }
    }
}

/// Shader types of BSLightingShaderProperty.
const FACE: u32 = 4;
const SKIN: u32 = 5;

impl Look {
    fn of(m: &Mesh) -> Look {
        Look::dressed(m.material.as_ref(), m.alpha.as_ref())
    }

    fn dressed(material: Option<&Material>, alpha: Option<&AlphaProperty>) -> Look {
        let mut l = Look::default();
        if let Some(a) = alpha {
            l.alpha_flags = a.flags;
            l.alpha_threshold = f32::from(a.threshold) / 255.0;
        }
        match material {
            Some(Material::Lighting { shader: s, textures }) => {
                (l.flags1, l.flags2, l.alpha, l.glossiness, l.clamp) = (s.flags1, s.flags2, s.alpha, s.glossiness, s.texture_clamp_mode);
                l.haze = s.refraction_strength;
                if s.flags1 & flag::REFRACTION != 0 {
                    l.kind = Kind::Haze;
                }
                l.uv = [s.uv_offset[0], s.uv_offset[1], s.uv_scale[0], s.uv_scale[1]];
                let (e, c) = (s.emissive_color, s.specular_color);
                l.emissive = [e[0], e[1], e[2], s.emissive_multiple];
                l.specular = [c[0], c[1], c[2], s.specular_strength];
                l.tone = match s.shader_type {
                    FACE => 2,
                    SKIN => 1,
                    _ => 0,
                };
                match s.extra {
                    ShaderExtra::EnvMap { scale } => l.env_scale = scale,
                    ShaderExtra::EyeEnvMap { cubemap_scale, .. } => l.env_scale = cubemap_scale,
                    ShaderExtra::MultiLayerParallax { envmap_strength, .. } => l.env_scale = envmap_strength,
                    ShaderExtra::SkinTint { color } | ShaderExtra::HairTint { color } => l.tint = color,
                    _ => {}
                }
                for (to, from) in l.textures.iter_mut().zip(textures) {
                    *to = openck_session::texture_path(from);
                }
            }
            Some(Material::Effect(e)) => {
                l.kind = Kind::Effect;
                (l.flags1, l.flags2, l.clamp, l.falloff) = (e.flags1, e.flags2, u32::from(e.texture_clamp_mode), e.falloff);
                l.uv = [e.uv_offset[0], e.uv_offset[1], e.uv_scale[0], e.uv_scale[1]];
                l.emissive = [e.base_color[0], e.base_color[1], e.base_color[2], e.base_color_scale];
                l.alpha = e.base_color[3];
                l.textures[0] = openck_session::texture_path(&texture_path(&e.source_texture));
                l.textures[1] = openck_session::texture_path(&texture_path(&e.greyscale_texture));
            }
            Some(Material::Sky(s)) => {
                l.uv = s.uv;
                l.textures[0] = openck_session::texture_path(&texture_path(&s.texture));
            }
            Some(Material::Water(_)) => l = super::made::water_look(),
            None => {}
        }
        l
    }

    /// Change one of the numbers a sequence moves; the numbers of the variables are of nif.xml.
    pub fn change(&mut self, what: What, [x, y, z]: [f32; 3]) {
        let to = match what {
            What::Threshold => {
                self.alpha_threshold = x / 255.0;
                return;
            }
            What::Shader { effect, color: true, variable } => {
                let to = if effect || variable == 1 { &mut self.emissive } else { &mut self.specular };
                to[..3].copy_from_slice(&[x, y, z]);
                return;
            }
            What::Shader { effect: true, variable, .. } => match variable {
                0 => &mut self.emissive[3],
                1..=4 => &mut self.falloff[variable as usize - 1],
                5 => &mut self.alpha,
                6 => &mut self.uv[0],
                7 => &mut self.uv[2],
                8 => &mut self.uv[1],
                9 => &mut self.uv[3],
                _ => return,
            },
            What::Shader { variable, .. } => match variable {
                0 => &mut self.haze,
                8 => &mut self.env_scale,
                9 => &mut self.glossiness,
                10 => &mut self.specular[3],
                11 => &mut self.emissive[3],
                12 => &mut self.alpha,
                20 => &mut self.uv[0],
                21 => &mut self.uv[2],
                22 => &mut self.uv[1],
                23 => &mut self.uv[3],
                _ => return,
            },
            What::Place | What::Visible => return,
        };
        *to = x;
    }

    /// It throws a shadow of the sun.
    pub fn casts(&self) -> bool {
        self.kind == Kind::Lighting && !self.blend() && self.flags2 & flag::DEPTH_WRITE != 0 && self.flags1 & flag::DECAL == 0
    }

    /// The cut-out part of a tree.
    pub fn leaves(&self) -> bool {
        self.flags2 & flag::TREE_ANIM != 0 && self.alpha_flags & 0x200 != 0
    }

    pub fn blend(&self) -> bool {
        self.alpha_flags & 1 != 0
    }
}

#[derive(Clone, Debug)]
pub struct MeshData {
    #[cfg_attr(not(test), expect(dead_code, reason = "tests find meshes by it"))]
    pub name: String,
    pub world: Mat4,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<[u16; 3]>,
    /// In the mesh's own space.
    pub center: Vec3,
    /// Round the centre; both are counted by `push`.
    pub radius: f32,
    pub look: Look,
}

/// A mesh that the sequences of its model move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Played {
    /// The number of the mesh in the model, and of its block in the file.
    pub mesh: usize,
    pub block: usize,
    /// It is not seen until a sequence shows it.
    pub hidden: bool,
    /// Particles, made anew for every moment.
    pub cloud: Cloud,
}

/// What the mesh of a particle system is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cloud {
    /// It is a mesh of the file.
    #[default]
    No,
    Squares,
    Ribbons,
    Lightning,
    /// A mesh for each particle; the number is that of [`ModelData::stones`].
    Stones(usize),
}

/// A model ready for upload.
#[derive(Clone, Debug, Default)]
pub struct ModelData {
    pub meshes: Vec<MeshData>,
    pub triangles: usize,
    /// Bounding box in model space; `None` if there is nothing to draw.
    pub bounds: Option<(Vec3, Vec3)>,
    /// Names of all shapes of the file, the hidden ones too: a place here is the index alternate textures name.
    pub shapes: Vec<String>,
    /// Of meshes that move.
    pub rigs: Vec<Rig>,
    /// Of a model that plays its sequences.
    pub played: Vec<Played>,
    /// The vertices of the meshes that are particles themselves, one of each.
    pub stones: Vec<Vec<Vertex>>,
}

/// The most particles of a system whose corners 16 bits can count.
const CLOUD: usize = 16_383;

/// The corners of the squares of particles, turned to the eye and put from far to near; the centre and the radius of all.
pub fn squares(dots: &[Dot], right: Vec3, up: Vec3) -> (Vec<Vertex>, Vec3, f32) {
    let mut dots: Vec<&Dot> = dots.iter().filter(|d| d.at.iter().all(|x| x.is_finite()) && d.size.is_finite()).take(CLOUD).collect();
    let near = right.cross(up);
    dots.sort_by(|a, b| near.dot(a.at.into()).total_cmp(&near.dot(b.at.into())));
    let mut out = Vec::with_capacity(dots.len() * 4);
    let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for d in dots {
        let (sin, cos) = d.angle.sin_cos();
        let (x, y) = ((right * cos + up * sin) * d.size, (up * cos - right * sin) * d.size);
        let color = d.color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        for (a, b, u, v) in [(-1.0, 1.0, 0.0, 0.0), (-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0)] {
            let p = Vec3::from(d.at) + x * a + y * b;
            (lo, hi) = (lo.min(p), hi.max(p));
            let uv = [d.frame[0] + d.frame[2] * u, d.frame[1] + d.frame[3] * v];
            out.push(Vertex { position: p.to_array(), uv, color, ..Default::default() });
        }
    }
    if out.is_empty() { (out, Vec3::ZERO, 0.0) } else { (out, (lo + hi) * 0.5, (hi - lo).length() * 0.5) }
}

/// The centre and the radius of the vertices.
fn round(all: Vec<Vertex>) -> (Vec<Vertex>, Vec3, f32) {
    let (lo, hi) = all.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), v| (lo.min(v.position.into()), hi.max(v.position.into())));
    if all.is_empty() { (all, Vec3::ZERO, 0.0) } else { (all, (lo + hi) * 0.5, (hi - lo).length() * 0.5) }
}

/// Two bands along every ribbon, by four corners like [`squares`].
/// The texture of lightning stands across them.
pub fn bands(ribbons: &[Vec<Rib>], across: bool) -> (Vec<Vertex>, Vec3, f32) {
    let good = |r: &Rib| r.at.iter().chain(r.sides.iter().flatten()).all(|x| x.is_finite());
    let mut out = Vec::new();
    for pair in ribbons.iter().flat_map(|r| r.windows(2)).filter(|p| p.iter().all(good)).take(CLOUD / 2) {
        for side in 0..2 {
            let corner = |r: &Rib, k: f32| Vertex {
                position: (Vec3::from(r.at) + Vec3::from(r.sides[side]) * k).to_array(),
                uv: if across { [if k > 0.0 { 1.0 } else { 0.0 }, r.along] } else { [r.along, if k > 0.0 { 0.0 } else { 1.0 }] },
                color: r.color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8),
                ..Default::default()
            };
            out.extend([corner(&pair[0], 1.0), corner(&pair[0], -1.0), corner(&pair[1], -1.0), corner(&pair[1], 1.0)]);
        }
    }
    round(out)
}

/// A copy of the mesh at every particle; no more than `room` vertices.
pub fn stones(dots: &[Dot], one: &[Vertex], room: usize) -> (Vec<Vertex>, Vec3, f32) {
    let dots = dots.iter().filter(|d| d.at.iter().all(|x| x.is_finite()) && d.size.is_finite());
    let put = |d: &Dot| {
        let (at, size) = (Vec3::from(d.at), d.size);
        one.iter().map(move |v| Vertex { position: (at + Vec3::from(v.position) * size).to_array(), ..*v })
    };
    round(dots.take(room / one.len().max(1)).flat_map(put).collect())
}

pub fn matrix(t: &Transform) -> Mat4 {
    let (r, s, p) = (&t.rotation, t.scale, t.translation);
    Mat4::from_cols_array(&[
        r[0][0] * s, r[1][0] * s, r[2][0] * s, 0.0, //
        r[0][1] * s, r[1][1] * s, r[2][1] * s, 0.0, //
        r[0][2] * s, r[1][2] * s, r[2][2] * s, 0.0, //
        p[0], p[1], p[2], 1.0,
    ])
}

fn packed(v: Option<&[f32; 3]>) -> [i8; 4] {
    let [x, y, z] = v.map_or([0; 3], |v| v.map(|c| (c * 127.0).round() as i8));
    [x, y, z, 0]
}

fn vertices(m: &Mesh) -> Vec<Vertex> {
    let v = &m.shape.vertices;
    let one = |i: usize| Vertex {
        position: v.positions[i],
        uv: v.uvs.get(i).copied().unwrap_or_default(),
        normal: packed(v.normals.get(i)),
        along_u: packed(v.bitangents.get(i)),
        along_v: packed(v.tangents.get(i)),
        color: v.colors.get(i).copied().unwrap_or([255; 4]),
    };
    (0..v.positions.len()).map(one).collect()
}

/// A bow has a skin, but on the bones of its own string: it hangs as a whole.
pub(super) fn alien(skin: &openck_mesh::nif::Skin, bones: &HashMap<Vec<u8>, Transform>) -> bool {
    skin.bones.iter().all(|b| !bones.contains_key(&b.0))
}

impl ModelData {
    #[cfg(test)]
    pub fn parse(nif: &[u8], model: &ModelRef) -> Result<ModelData, String> {
        ModelData::parse_on(nif, model, &HashMap::new())
    }

    /// `bones` is the skeleton the model is put on.
    pub(super) fn parse_on(nif: &[u8], model: &ModelRef, bones: &HashMap<Vec<u8>, Transform>) -> Result<ModelData, String> {
        let nif = Nif::parse(nif).map_err(|e| e.to_string())?;
        let sc = scene_on(&nif, bones).map_err(|e| e.to_string())?;
        let mut out = ModelData { shapes: sc.meshes.iter().map(|m| m.name.clone()).collect(), ..Default::default() };
        // The file knows its bone better, if the skeleton has it.
        let own = nif.parent_bone().map(<[u8]>::to_ascii_lowercase).filter(|b| bones.contains_key(b));
        let holder = model.body.as_ref().map(|b| own.unwrap_or_else(|| b.holder.to_ascii_lowercase().into_bytes())).filter(|b| !b.is_empty());
        let held = holder.as_ref().and_then(|b| bones.get(b)).map(matrix);
        let play = if model.plays { Play::read(&nif).map_err(|e| e.to_string())? } else { Play::default() };
        let revealed = play.revealed();
        let live = model.plays || model.body.as_ref().is_some_and(|b| b.live != 0);
        let raw = if live || held.is_some() { scene(&nif).map_err(|e| e.to_string())? } else { Default::default() };
        let mut skins = if live || held.is_some() { skins(&nif, &raw).map_err(|e| e.to_string())? } else { Vec::new() };
        let mut sc = sc;
        // Hair under a helmet goes by the parts of its mesh.
        for m in sc.meshes.iter_mut().filter(|m| model.hidden.0.contains(&m.name)) {
            m.shape.triangles = m.uncovered(model.hidden.1);
        }
        for (ordinal, m) in sc.meshes.iter().enumerate() {
            if m.hidden && !revealed.contains(&m.block) || !m.has_geometry() {
                continue;
            }
            // The water of a distant landscape has no material at all.
            let mut look = if m.material.is_none() && model.path.ends_with(".btr") { super::made::water_look() } else { Look::of(m) };
            if let Some(b) = model.body.as_ref().filter(|_| look.tone == 1) {
                if let Some(t) = b.tone {
                    look.tint = t.map(f32::from_bits);
                }
                for (to, from) in look.textures.iter_mut().zip(&b.skin).filter(|(_, from)| !from.is_empty()) {
                    to.clone_from(from);
                }
            }
            let entries = model.textures.iter().map(|a| (a.shape.as_str(), a.index));
            if let Some(i) = alternate_for(entries, &m.name, ordinal as i32) {
                for (to, from) in look.textures.iter_mut().zip(&model.textures[i].slots) {
                    if !from.is_empty() {
                        to.clone_from(from);
                    }
                }
            }
            let vertices = self::vertices(m);
            let skin = skins.get_mut(ordinal).and_then(Option::take);
            let whole = if held.is_some() { skin.as_ref().map_or(!m.is_skinned(), |s| alien(s, bones)) } else { !m.is_skinned() };
            let hang = match skin.filter(|_| live && !whole) {
                Some(s) => Some(Hang::skin(s)),
                None => holder.clone().filter(|_| live).map(|b| Hang::Held(b, matrix(&m.world))),
            };
            if let Some(hang) = hang {
                out.rigs.push(Rig { mesh: out.meshes.len(), shape: m.name.clone(), vertices: self::vertices(&raw.meshes[ordinal]), hang });
            }
            if model.plays {
                out.played.push(Played { mesh: out.meshes.len(), block: m.block, hidden: m.hidden, cloud: Cloud::No });
            }
            let n = vertices.len();
            let indices = m.shape.triangles.iter().copied().filter(|t| t.iter().all(|&i| usize::from(i) < n)).collect();
            out.push(MeshData {
                name: m.name.clone(),
                world: held.filter(|_| whole).unwrap_or(Mat4::IDENTITY) * matrix(&m.world),
                vertices,
                indices,
                center: Vec3::ZERO,
                radius: 0.0,
                look,
            });
        }
        for s in &play.clouds.systems {
            out.cloud(&nif, &play, s);
        }
        for b in &play.bolts.all {
            let (material, alpha) = dress(&nif, b.shader, b.alpha);
            let look = Look::dressed(material.as_ref(), alpha.as_ref());
            out.room("Lightning".into(), play.bolts.room(b) * 2, look, Played { mesh: out.meshes.len(), block: b.block, hidden: false, cloud: Cloud::Lightning });
            out.see(&play, b.block);
        }
        Ok(out)
    }

    /// Room for the particles of a system.
    fn cloud(&mut self, nif: &Nif, play: &Play, s: &Placed) {
        let Some(d) = s.data.as_ref() else { return };
        if let Some((_, node)) = d.meshes {
            self.stony(nif, s, usize::from(d.max), node);
            return self.see(play, s.block);
        }
        // A ribbon has two bands between every two of its points.
        let each = d.strip.map_or(1, |x| 2 * (usize::from(x.0) + 1));
        let n = (usize::from(d.max) * each).min(CLOUD);
        let (material, alpha) = dress(nif, s.system.shader, s.system.alpha);
        let mut look = Look::dressed(material.as_ref(), alpha.as_ref());
        // The colour of a particle is in its corners.
        look.flags1 |= flag::VERTEX_ALPHA;
        look.flags2 |= flag::VERTEX_COLORS | flag::DOUBLE_SIDED;
        let name = nif.string(s.system.name).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
        self.room(name, n, look, Played { mesh: self.meshes.len(), block: s.block, hidden: false, cloud: if d.strip.is_some() { Cloud::Ribbons } else { Cloud::Squares } });
        self.see(play, s.block);
    }

    /// A mesh of `n` squares that are put in their places later.
    fn room(&mut self, name: String, n: usize, look: Look, played: Played) {
        let n = n.min(CLOUD);
        self.played.push(played);
        self.meshes.push(MeshData {
            name,
            world: Mat4::IDENTITY,
            vertices: vec![Vertex::default(); n * 4],
            indices: (0..n as u16).flat_map(|i| [[4 * i, 4 * i + 1, 4 * i + 2], [4 * i, 4 * i + 2, 4 * i + 3]]).collect(),
            center: Vec3::ZERO,
            radius: 0.0,
            look,
        });
    }

    /// Room for particles that are meshes: those of the node that stands outside the tree.
    fn stony(&mut self, nif: &Nif, s: &Placed, max: usize, node: i32) {
        let apart = Nif { roots: vec![node], ..nif.clone() };
        let Ok(found) = scene(&apart) else { return };
        // The place of the node itself gives way to that of the particle.
        let root = usize::try_from(node).ok().and_then(|i| nif.blocks.get(i)).and_then(|b| parse_block(b, nif.header.bs_version).ok().flatten());
        let Some(Parsed::Node(root)) = root else { return };
        let back = matrix(&root.av.transform).inverse();
        for m in found.meshes.iter().filter(|m| m.has_geometry()) {
            let to = back * matrix(&m.world);
            let turn = |v: [i8; 4]| {
                let t = to.transform_vector3(Vec3::new(v[0].into(), v[1].into(), v[2].into())).normalize_or_zero();
                packed(Some(&t.to_array()))
            };
            let place = |v: Vertex| Vertex { position: to.transform_point3(v.position.into()).to_array(), normal: turn(v.normal), along_u: turn(v.along_u), along_v: turn(v.along_v), ..v };
            let one: Vec<Vertex> = vertices(m).into_iter().map(place).collect();
            let long = one.len();
            let n = max.min(usize::from(u16::MAX) / one.len());
            let good = m.shape.triangles.iter().filter(|t| t.iter().all(|&i| usize::from(i) < long));
            let indices = (0..n).flat_map(|k| good.clone().map(move |t| t.map(|i| i + (k * long) as u16)));
            self.played.push(Played { mesh: self.meshes.len(), block: s.block, hidden: false, cloud: Cloud::Stones(self.stones.len()) });
            self.meshes.push(MeshData {
                name: m.name.clone(),
                world: Mat4::IDENTITY,
                vertices: vec![Vertex::default(); n * one.len()],
                indices: indices.collect(),
                center: Vec3::ZERO,
                radius: 0.0,
                look: Look::of(m),
            });
            self.stones.push(one);
        }
    }

    /// The camera looks at where the particles will be.
    fn see(&mut self, play: &Play, block: usize) {
        let act = (!play.moves() && !play.acts.is_empty()).then_some(0);
        let mut live = Live::default();
        let (mut lo, mut hi) = self.bounds.unwrap_or((Vec3::INFINITY, Vec3::NEG_INFINITY));
        for t in [0.5, 2.0] {
            let f = play.run(&mut live, act, t);
            for d in f.dots.iter().filter(|x| x.0 == block).flat_map(|x| &x.1) {
                (lo, hi) = (lo.min(Vec3::from(d.at) - d.size), hi.max(Vec3::from(d.at) + d.size));
            }
            for r in f.ribbons.iter().chain(&f.bolts).filter(|x| x.0 == block).flat_map(|x| x.1.iter().flatten()) {
                (lo, hi) = (lo.min(r.at.into()), hi.max(r.at.into()));
            }
        }
        if lo.x <= hi.x {
            self.bounds = Some((lo, hi));
        }
    }

    /// Move the vertices towards those of the thin model; `weight` is 1 for this one. Models that do not match stay.
    fn thin(&mut self, thin: &ModelData, weight: f32) {
        let mut out = ModelData { shapes: std::mem::take(&mut self.shapes), rigs: std::mem::take(&mut self.rigs), ..Default::default() };
        for (r, t) in out.rigs.iter_mut().zip(&thin.rigs).filter(|(r, t)| r.vertices.len() == t.vertices.len()) {
            for (v, t) in r.vertices.iter_mut().zip(&t.vertices) {
                v.position = Vec3::from(t.position).lerp(v.position.into(), weight).to_array();
            }
        }
        for (i, mut m) in std::mem::take(&mut self.meshes).into_iter().enumerate() {
            if let Some(t) = thin.meshes.get(i).filter(|t| t.vertices.len() == m.vertices.len()) {
                let to = m.world.inverse() * t.world;
                for (v, t) in m.vertices.iter_mut().zip(&t.vertices) {
                    v.position = to.transform_point3(t.position.into()).lerp(v.position.into(), weight).to_array();
                }
            }
            out.push(m);
        }
        *self = out;
    }

    /// Add a mesh, counting its triangles, centre and box.
    pub(super) fn push(&mut self, mut m: MeshData) {
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut all_lo, mut all_hi) = self.bounds.unwrap_or((Vec3::INFINITY, Vec3::NEG_INFINITY));
        for p in m.vertices.iter().map(|v| Vec3::from(v.position)).filter(|p| p.is_finite()) {
            (lo, hi) = (lo.min(p), hi.max(p));
            let w = m.world.transform_point3(p);
            (all_lo, all_hi) = (all_lo.min(w), all_hi.max(w));
        }
        if lo.x <= hi.x {
            m.center = (lo + hi) * 0.5;
            m.radius = (hi - lo).length() * 0.5;
            self.bounds = Some((all_lo, all_hi));
        }
        self.triangles += m.indices.len();
        self.meshes.push(m);
    }

    fn ground() -> ModelData {
        let at = |x: f32, y: f32| Vertex {
            position: [x * GROUND_HALF, y * GROUND_HALF, 0.0],
            uv: [(x + 1.0) * 0.5 * GROUND_TILES, (1.0 - y) * 0.5 * GROUND_TILES],
            normal: [0, 0, 127, 0],
            along_u: [127, 0, 0, 0],
            along_v: [0, -127, 0, 0],
            color: [255; 4],
        };
        let mut look = Look::default();
        look.textures[0] = "textures/landscape/dirt02.dds".into();
        look.textures[1] = "textures/landscape/dirt02_n.dds".into();
        look.flags2 |= flag::DOUBLE_SIDED;
        let mut m = ModelData::default();
        m.push(MeshData {
            name: "FakeLandPlanePreview".into(),
            world: Mat4::IDENTITY,
            vertices: vec![at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)],
            indices: vec![[0, 1, 2], [0, 2, 3]],
            center: Vec3::ZERO,
            radius: 0.0,
            look,
        });
        m
    }
}

/// How the pixels of a texture go to the video card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    Rgba,
    Block(Format),
}

/// A texture ready for upload.
pub struct TextureData {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    /// 1 or 6 faces.
    pub faces: usize,
    /// Levels of the first face, then of the second and so on.
    pub levels: Vec<Vec<u8>>,
    pub bytes: usize,
}

impl TextureData {
    pub fn parse(file: &[u8], caps: Caps) -> Result<TextureData, String> {
        let d = Dds::parse(file).map_err(|e| e.to_string())?;
        let faces = if d.cubemap { 6 } else { 1 };
        let mips = d.mip_count.max(1) as usize;
        let direct = !d.signed
            && match d.format {
                Format::Bc1 | Format::Bc2 | Format::Bc3 => caps.s3tc,
                Format::Bc4 | Format::Bc5 => true,
                Format::Bc7 => caps.bptc,
                Format::Bc6h | Format::Uncompressed { .. } => false,
            };
        let mut levels = Vec::with_capacity(faces * mips);
        if direct {
            for (at, size) in d.levels().into_iter().take(faces * mips) {
                levels.push(file.get(at..at + size).ok_or(pick("the texture file is cut off",
                    "файл текстуры обрезан"))?.to_vec());
            }
        } else {
            for face in 0..faces as u32 {
                for mip in 0..mips as u32 {
                    levels.push(d.decode(file, face, mip).map_err(|e| e.to_string())?.rgba);
                }
            }
        }
        let bytes = levels.iter().map(Vec::len).sum();
        let pixels = if direct { Pixels::Block(d.format) } else { Pixels::Rgba };
        Ok(TextureData { width: d.width, height: d.height, pixels, faces, levels, bytes })
    }

    pub fn mips(&self) -> usize {
        self.levels.len() / self.faces
    }
}

pub enum Job {
    Model(u32, ModelRef),
    Texture(u32, String),
}

pub enum Loaded {
    Model(u32, Result<ModelData, String>),
    Texture(u32, Result<TextureData, String>),
}

struct Queue {
    /// Jobs and whether the threads should stop.
    jobs: Mutex<(VecDeque<Job>, bool)>,
    more: Condvar,
}

/// Files that are only in memory, by path.
type Made = Mutex<HashMap<String, Arc<Vec<u8>>>>;

/// Worker threads over one data folder. Dropping it stops them after the job at hand.
pub struct Loader {
    queue: Arc<Queue>,
    made: Arc<Made>,
    pub results: Receiver<Loaded>,
}

fn read(fs: &DataFs, path: &str) -> Result<Vec<u8>, String> {
    fs.read(path).map_err(|e| e.to_string())?.ok_or_else(|| pick("no such file", "нет такого файла").to_string())
}

/// A bad file must not take a thread down: the parsers are fuzzed, but a panic here would leave the picture loading.
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(pick("a failure while reading the file",
        "сбой при разборе файла").into()))
}

type Read<'a> = dyn Fn(&str) -> Result<Arc<Vec<u8>>, String> + 'a;

/// A model from its file; a body with a weight is between two of them.
pub(super) fn model(read: &Read, m: &ModelRef) -> Result<ModelData, String> {
    let bones = match m.body.as_ref().filter(|b| !b.skeleton.is_empty()) {
        Some(b) => read(&b.skeleton).and_then(|b| Nif::parse(&b).and_then(|n| skeleton(&n)).map_err(|e| e.to_string()))?,
        None => HashMap::new(),
    };
    let mut d = ModelData::parse_on(&read(&m.path)?, m, &bones)?;
    if let Some(w) = m.body.as_ref().and_then(|b| b.weight)
        && let Some(path) = m.path.strip_suffix("_1.nif")
        && let Ok(thin) = read(&format!("{path}_0.nif"))
    {
        d.thin(&ModelData::parse_on(&thin, m, &bones)?, w as f32 / 10_000.0);
    }
    Ok(d)
}

fn work(queue: &Queue, made: &Made, fs: &DataFs, caps: Caps, done: &Sender<Loaded>, wake: &dyn Fn()) {
    loop {
        let job = {
            let mut q = queue.jobs.lock().unwrap();
            loop {
                if q.1 {
                    return;
                }
                match q.0.pop_front() {
                    Some(j) => break j,
                    None => q = queue.more.wait(q).unwrap(),
                }
            }
        };
        let read = |path: &str| {
            let own = made.lock().unwrap().get(path).cloned();
            own.map_or_else(|| read(fs, path).map(Arc::new), Ok)
        };
        let r = match job {
            Job::Model(id, m) if m.path == GROUND => Loaded::Model(id, Ok(ModelData::ground())),
            Job::Model(id, m) => Loaded::Model(id, guarded(|| model(&read, &m))),
            Job::Texture(id, p) => Loaded::Texture(id, guarded(|| TextureData::parse(&read(&p)?, caps))),
        };
        if done.send(r).is_err() {
            return;
        }
        wake();
    }
}

impl Loader {
    /// `wake` is called after every result (it asks the window for a frame).
    pub fn new(fs: &Arc<DataFs>, caps: Caps, wake: impl Fn() + Clone + Send + 'static) -> Loader {
        let queue = Arc::new(Queue { jobs: Mutex::new((VecDeque::new(), false)), more: Condvar::new() });
        let made = Arc::new(Made::default());
        let (tx, results) = channel();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
        for _ in 0..threads {
            let (queue, made, fs, tx, wake) = (queue.clone(), made.clone(), fs.clone(), tx.clone(), wake.clone());
            let t = std::thread::Builder::new().name(THREAD.into());
            t.spawn(move || work(&queue, &made, &fs, caps, &tx, &wake)).expect("поток загрузки");
        }
        Loader { queue, made, results }
    }

    /// A file in memory that is read as if it were in Data.
    pub fn put(&self, path: String, bytes: Vec<u8>) {
        self.made.lock().unwrap().insert(path, Arc::new(bytes));
    }

    /// Drop the files in memory whose paths start so.
    pub fn forget(&self, prefix: &str) {
        self.made.lock().unwrap().retain(|p, _| !p.starts_with(prefix));
    }

    pub fn push(&self, job: Job) {
        self.queue.jobs.lock().unwrap().0.push_back(job);
        self.queue.more.notify_one();
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.queue.jobs.lock().unwrap().1 = true;
        self.queue.more.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use openck_mesh::nif::blocks::{LightingShader, ObjectNet, Ref};

    use super::*;

    fn lit(flags1: u32) -> Look {
        let shader = LightingShader {
            shader_type: 0,
            net: ObjectNet { name: -1, extra_data: Vec::new(), controller: Ref::default() },
            flags1,
            flags2: 0,
            uv_offset: [0.0; 2],
            uv_scale: [1.0; 2],
            texture_set: Ref::default(),
            emissive_color: [0.0; 3],
            emissive_multiple: 1.0,
            texture_clamp_mode: 3,
            alpha: 1.0,
            refraction_strength: 0.25,
            glossiness: 80.0,
            specular_color: [1.0; 3],
            specular_strength: 1.0,
            lighting_effect1: 0.0,
            lighting_effect2: 0.0,
            extra: ShaderExtra::None,
        };
        Look::dressed(Some(&Material::Lighting { shader, textures: Default::default() }), None)
    }

    /// A mesh with the flag Refraction bends what is behind it, as strongly as its shader says; a sequence can change that.
    #[test]
    fn haze() {
        let mut l = lit(flag::REFRACTION);
        assert!(l.kind == Kind::Haze && l.haze == 0.25);
        l.change(What::Shader { effect: false, color: false, variable: 0 }, [0.5, 0.0, 0.0]);
        assert_eq!(l.haze, 0.5);
        assert!(lit(0).kind == Kind::Lighting);
    }
}
