//! Parsing the blocks needed for rendering (SSE, BSVER 100): nodes, BSTriShape and its subclasses,
//! BSLightingShaderProperty, BSEffectShaderProperty, BSShaderTextureSet, NiAlphaProperty; skinning
//! (NiSkinInstance, BSDismemberSkinInstance, NiSkinData, NiSkinPartition); NiTriShape + NiTriShapeData.
//!
//! Read-only: we do not write NIF (docs/formats/nif.md#практика-для-openck), and the container is kept
//! byte for byte anyway. Layouts come from knowledge of the format (nif.xml under GPL-3 is a knowledge source, no code
//! is
//! generated from it). Every block must parse exactly to its last byte, otherwise it is an error:
//! this way any divergence from the format is seen at once.

use crate::nif::{BS_VERSION_SSE, Block, Error, Result};

/// A block reference (−1 means none).
pub type Ref = i32;

/// A string index in the header's string table (−1 means none).
pub type StringIndex = i32;

/// NiObjectNET: name, extra data, controller.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectNet {
    pub name: StringIndex,
    pub extra_data: Vec<Ref>,
    pub controller: Ref,
}

/// A node transform: `world = rotation · (scale · p) + translation`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: [f32; 3],
    /// A row-major matrix: `rotation[r][c]`. Row-major in the file too (m11, m12, m13, m21, …).
    pub rotation: [[f32; 3]; 3],
    pub scale: f32,
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        translation: [0.0; 3],
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        scale: 1.0,
    };

    /// Apply to a point.
    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let r = &self.rotation;
        let s = self.scale;
        std::array::from_fn(|i| {
            s * (r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2]) + self.translation[i]
        })
    }

    /// What takes back `self`; a scale of nothing stays nothing.
    pub fn inverse(&self) -> Transform {
        let r = &self.rotation;
        let turned = Transform {
            translation: [0.0; 3],
            rotation: std::array::from_fn(|i| std::array::from_fn(|k| r[k][i])),
            scale: if self.scale == 0.0 { 0.0 } else { 1.0 / self.scale },
        };
        Transform { translation: turned.apply(self.translation.map(|x| -x)), ..turned }
    }

    /// `self ∘ child`: the child's transform in the parent's space.
    pub fn then(&self, child: &Transform) -> Transform {
        let (a, b) = (&self.rotation, &child.rotation);
        let rotation = std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum())
        });
        Transform {
            translation: self.apply(child.translation),
            rotation,
            scale: self.scale * child.scale,
        }
    }
}

/// NiAVObject.
#[derive(Clone, Debug, PartialEq)]
pub struct AvObject {
    pub net: ObjectNet,
    pub flags: u32,
    pub transform: Transform,
    pub collision: Ref,
}

impl AvObject {
    /// Flag 0x1 means the object is hidden (APP_CULLED): markers, utility nodes.
    pub fn hidden(&self) -> bool {
        self.flags & 1 != 0
    }
}

/// A node and its subtypes (fields beyond NiNode).
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    /// NiNode, BSFadeNode, BSLeafAnimNode: no fields of their own.
    Plain,
    MultiBound {
        multi_bound: Ref,
        culling_mode: u32,
    },
    Billboard {
        mode: u16,
    },
    Switch {
        flags: u16,
        index: u32,
    },
    Lod {
        flags: u16,
        index: u32,
        lod_data: Ref,
    },
    Tree {
        bones1: Vec<Ref>,
        bones2: Vec<Ref>,
    },
    Ordered {
        alpha_sort_bound: [f32; 4],
        static_bound: bool,
    },
    Value {
        value: u32,
        flags: u8,
    },
    /// BSRangeNode, BSBlastNode, BSDamageStage, BSDebrisNode.
    Range {
        min: u8,
        max: u8,
        current: u8,
    },
    MasterParticleSystem {
        max_emitters: u16,
        systems: Vec<Ref>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub av: AvObject,
    pub children: Vec<Ref>,
    pub effects: Vec<Ref>,
    pub kind: NodeKind,
}

/// Vertex attributes (`BSVertexDesc >> 44`).
pub mod attr {
    pub const VERTEX: u16 = 0x001;
    pub const UVS: u16 = 0x002;
    pub const NORMALS: u16 = 0x008;
    pub const TANGENTS: u16 = 0x010;
    pub const COLORS: u16 = 0x020;
    pub const SKINNED: u16 = 0x040;
    pub const EYE_DATA: u16 = 0x100;
    pub const FULL_PRECISION: u16 = 0x400;
}

/// Vertices by attribute; a vector is empty if the attribute is absent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vertices {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// Normals, tangents, bitangents: from bytes 0..255 to −1..1.
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 3]>,
    pub bitangents: Vec<[f32; 3]>,
    pub colors: Vec<[u8; 4]>,
    pub bone_weights: Vec<[f32; 4]>,
    pub bone_indices: Vec<[u8; 4]>,
    pub eye: Vec<f32>,
}

/// BSTriShape, BSDynamicTriShape (then `dynamic` is not empty), BSSubIndexTriShape (`segments`).
#[derive(Clone, Debug, PartialEq)]
pub struct TriShape {
    pub av: AvObject,
    /// Centre and radius of the bounding sphere.
    pub bound: [f32; 4],
    pub skin: Ref,
    pub shader: Ref,
    pub alpha: Ref,
    pub vertex_desc: u64,
    pub num_vertices: u16,
    pub num_triangles: u16,
    /// Empty with SSE skinning: the vertices are then in NiSkinPartition.
    pub vertices: Vertices,
    pub triangles: Vec<[u16; 3]>,
    /// BSDynamicTriShape positions (x, y, z, w): the engine updates them, head geometry is taken from here.
    pub dynamic: Vec<[f32; 4]>,
    /// Whether there is particle data (almost never in SSE).
    pub has_particle_data: bool,
    /// BSSubIndexTriShape segments (armor/body parts for dismemberment and the like).
    pub segments: Vec<Segment>,
}

/// A BSSubIndexTriShape segment (SSE): a range of triangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub flags: u8,
    /// Start in indices (`3 × triangle number`).
    pub start_index: u32,
    pub num_primitives: u32,
}

impl TriShape {
    pub fn attributes(&self) -> u16 {
        (self.vertex_desc >> 44) as u16 & 0xFFF
    }
}

/// BSLightingShaderProperty fields that depend on the shader type.
#[derive(Clone, Debug, PartialEq)]
pub enum ShaderExtra {
    None,
    EnvMap {
        scale: f32,
    },
    SkinTint {
        color: [f32; 3],
    },
    HairTint {
        color: [f32; 3],
    },
    ParallaxOcc {
        max_passes: f32,
        scale: f32,
    },
    MultiLayerParallax {
        inner_thickness: f32,
        refraction_scale: f32,
        inner_texture_scale: [f32; 2],
        envmap_strength: f32,
    },
    SparkleSnow {
        params: [f32; 4],
    },
    EyeEnvMap {
        cubemap_scale: f32,
        left_center: [f32; 3],
        right_center: [f32; 3],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LightingShader {
    /// Shader type (docs/formats/nif.md#шейдеры): 0 Default, 1 Environment Map, 2 Glow, …
    pub shader_type: u32,
    pub net: ObjectNet,
    pub flags1: u32,
    pub flags2: u32,
    pub uv_offset: [f32; 2],
    pub uv_scale: [f32; 2],
    pub texture_set: Ref,
    pub emissive_color: [f32; 3],
    pub emissive_multiple: f32,
    pub texture_clamp_mode: u32,
    pub alpha: f32,
    pub refraction_strength: f32,
    pub glossiness: f32,
    pub specular_color: [f32; 3],
    pub specular_strength: f32,
    pub lighting_effect1: f32,
    pub lighting_effect2: f32,
    pub extra: ShaderExtra,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectShader {
    pub net: ObjectNet,
    pub flags1: u32,
    pub flags2: u32,
    pub uv_offset: [f32; 2],
    pub uv_scale: [f32; 2],
    pub source_texture: Vec<u8>,
    pub texture_clamp_mode: u8,
    pub lighting_influence: u8,
    pub env_map_min_lod: u8,
    pub unused: u8,
    /// Start angle, stop angle, start opacity, stop opacity.
    pub falloff: [f32; 4],
    pub base_color: [f32; 4],
    pub base_color_scale: f32,
    pub soft_falloff_depth: f32,
    pub greyscale_texture: Vec<u8>,
}

/// BSShaderTextureSet: texture paths by slot (0 diffuse, 1 normal, 2 glow/skin, 3 height,
/// 4 environment, 5 env mask, 6 inner layer/tint, 7 backlight).
#[derive(Clone, Debug, PartialEq)]
pub struct TextureSet {
    pub textures: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AlphaProperty {
    pub net: ObjectNet,
    /// Bit 0 is blending, 1–4 source, 5–8 destination, 9 alpha test, 10–12 the test function.
    pub flags: u16,
    pub threshold: u8,
}

impl AlphaProperty {
    pub fn blend(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn test(&self) -> bool {
        self.flags & 0x200 != 0
    }
}

/// NiSkinInstance and BSDismemberSkinInstance.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinInstance {
    /// NiSkinData.
    pub data: Ref,
    /// NiSkinPartition.
    pub partition: Ref,
    pub skeleton_root: Ref,
    /// Bone nodes (in NiSkinData bone order).
    pub bones: Vec<Ref>,
    /// BSDismemberSkinInstance: body parts by partition, (flags, body part number).
    pub body_parts: Vec<(u16, u16)>,
}

/// A NiSkinData bone.
#[derive(Clone, Debug, PartialEq)]
pub struct BoneData {
    /// From mesh space to bone space.
    pub transform: Transform,
    /// Sphere: centre, radius.
    pub bound: [f32; 4],
    /// (vertex, weight); empty if the weights are only in NiSkinPartition.
    pub weights: Vec<(u16, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkinData {
    pub transform: Transform,
    pub bones: Vec<BoneData>,
}

/// A NiSkinPartition partition: up to `bones.len()` bones per partition.
#[derive(Clone, Debug, PartialEq)]
pub struct Partition {
    pub num_vertices: u16,
    pub weights_per_vertex: u16,
    /// NiSkinData bone indices.
    pub bones: Vec<u16>,
    /// Partition vertex → mesh vertex.
    pub vertex_map: Vec<u16>,
    /// `num_vertices × weights_per_vertex`.
    pub weights: Vec<f32>,
    pub strips: Vec<Vec<u16>>,
    /// Triangles. In SSE they are already in shared vertex buffer indices (equal to `triangles_copy`, checked on
    /// all vanilla partitions); `vertex_map` is not applied to them.
    pub triangles: Vec<[u16; 3]>,
    /// `num_vertices × weights_per_vertex`, indices into `bones`.
    pub bone_indices: Vec<u8>,
    pub lod_level: u8,
    pub global_vb: bool,
    pub vertex_desc: u64,
    /// SSE: a copy of the triangles.
    pub triangles_copy: Vec<[u16; 3]>,
}

/// NiSkinPartition. In SSE the vertices of a skinned mesh are here, in a shared buffer (`vertices`), and
/// BSTriShape itself does not have them.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinPartition {
    pub vertex_desc: u64,
    pub vertices: Vertices,
    pub partitions: Vec<Partition>,
}

impl SkinPartition {
    /// Triangles of all partitions in shared vertex buffer indices.
    pub fn triangles(&self) -> Vec<[u16; 3]> {
        self.by_part().concat()
    }

    /// The same by the partitions, which a dismembered mesh hides one by one.
    pub fn by_part(&self) -> Vec<Vec<[u16; 3]>> {
        let one = |p: &Partition| {
            let mut out = Vec::new();
            if !p.triangles_copy.is_empty() {
                out.extend_from_slice(&p.triangles_copy);
            } else if p.strips.is_empty() {
                out.extend_from_slice(&p.triangles);
            } else {
                out.extend(p.strips.iter().flat_map(|s| strip_triangles(s)));
            }
            out
        };
        self.partitions.iter().map(one).collect()
    }
}

/// A triangle strip → triangles (every other one with reversed winding; degenerate ones are skipped).
pub fn strip_triangles(s: &[u16]) -> Vec<[u16; 3]> {
    let mut out = Vec::new();
    for i in 2..s.len() {
        let (a, b, c) = (s[i - 2], s[i - 1], s[i]);
        if a == b || b == c || a == c {
            continue;
        }
        out.push(if i % 2 == 0 { [a, b, c] } else { [a, c, b] });
    }
    out
}

/// NiTriShape and BSLODTriShape (old-style geometry, rare in SSE).
#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub av: AvObject,
    /// NiTriShapeData.
    pub data: Ref,
    pub skin: Ref,
    pub shader: Ref,
    pub alpha: Ref,
}

/// NiTriShapeData.
#[derive(Clone, Debug, PartialEq)]
pub struct GeometryData {
    /// Colors: from float 0..1 to bytes.
    pub vertices: Vertices,
    pub bound: [f32; 4],
    pub triangles: Vec<[u16; 3]>,
}

/// A parsed block. Variants of different sizes are fine: blocks are parsed once and live briefly.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    Node(Node),
    TriShape(TriShape),
    Lighting(LightingShader),
    Effect(EffectShader),
    TextureSet(TextureSet),
    Alpha(AlphaProperty),
    SkinInstance(SkinInstance),
    SkinData(SkinData),
    SkinPartition(SkinPartition),
    Geometry(Geometry),
    GeometryData(GeometryData),
}

/// Block types [`parse_block`] parses.
pub const SUPPORTED: &[&str] = &[
    "NiNode",
    "BSFadeNode",
    "BSLeafAnimNode",
    "BSMultiBoundNode",
    "NiBillboardNode",
    "NiSwitchNode",
    "NiLODNode",
    "BSTreeNode",
    "BSOrderedNode",
    "BSValueNode",
    "BSRangeNode",
    "BSBlastNode",
    "BSDamageStage",
    "BSDebrisNode",
    "BSMasterParticleSystem",
    "BSTriShape",
    "BSDynamicTriShape",
    "BSSubIndexTriShape",
    "BSLODTriShape",
    "NiSkinInstance",
    "BSDismemberSkinInstance",
    "NiSkinData",
    "NiSkinPartition",
    "NiTriShape",
    "NiTriShapeData",
    "BSLightingShaderProperty",
    "BSEffectShaderProperty",
    "BSShaderTextureSet",
    "NiAlphaProperty",
];

/// Parse a block. `Ok(None)` means the type is not in [`SUPPORTED`]. `bs_version` comes from the file header: Skyrim LE
/// blocks (83) are laid out differently and are not parsed yet ([`Error::LeBlocks`]).
pub fn parse_block(block: &Block, bs_version: u32) -> Result<Option<Parsed>> {
    if !SUPPORTED.contains(&block.type_name.as_str()) {
        return Ok(None);
    }
    if bs_version != BS_VERSION_SSE {
        return Err(Error::LeBlocks(bs_version));
    }
    let mut r = R {
        b: &block.data,
        p: 0,
        ty: &block.type_name,
    };
    let t = block.type_name.as_str();
    let parsed = match t {
        "BSTriShape" | "BSDynamicTriShape" | "BSSubIndexTriShape" => {
            Parsed::TriShape(tri_shape(&mut r, t)?)
        }
        "NiSkinInstance" | "BSDismemberSkinInstance" => {
            Parsed::SkinInstance(skin_instance(&mut r, t)?)
        }
        "NiSkinData" => Parsed::SkinData(skin_data(&mut r)?),
        "NiSkinPartition" => Parsed::SkinPartition(skin_partition(&mut r)?),
        "NiTriShape" => Parsed::Geometry(geometry(&mut r)?),
        "BSLODTriShape" => {
            let g = geometry(&mut r)?;
            // LOD0, LOD1, LOD2 size.
            r.take(12)?;
            Parsed::Geometry(g)
        }
        "NiTriShapeData" => Parsed::GeometryData(geometry_data(&mut r)?),
        "BSLightingShaderProperty" => Parsed::Lighting(lighting(&mut r)?),
        "BSEffectShaderProperty" => Parsed::Effect(effect(&mut r)?),
        "BSShaderTextureSet" => {
            let n = r.u32()?;
            Parsed::TextureSet(TextureSet {
                textures: (0..n).map(|_| r.sized()).collect::<Result<_>>()?,
            })
        }
        "NiAlphaProperty" => Parsed::Alpha(AlphaProperty {
            net: net(&mut r)?,
            flags: r.u16()?,
            threshold: r.u8()?,
        }),
        _ => Parsed::Node(node(&mut r, t)?),
    };
    if r.p != r.b.len() {
        return Err(Error::BlockTrailing {
            block: block.type_name.clone(),
            left: r.b.len() - r.p,
        });
    }
    Ok(Some(parsed))
}

fn net(r: &mut R) -> Result<ObjectNet> {
    Ok(ObjectNet {
        name: r.i32()?,
        extra_data: r.refs()?,
        controller: r.i32()?,
    })
}

fn av(r: &mut R) -> Result<AvObject> {
    let net = net(r)?;
    let flags = r.u32()?;
    let translation = r.vec3()?;
    let rotation = matrix(r)?;
    Ok(AvObject {
        net,
        flags,
        transform: Transform {
            translation,
            rotation,
            scale: r.f32()?,
        },
        collision: r.i32()?,
    })
}

fn node(r: &mut R, t: &str) -> Result<Node> {
    let av = av(r)?;
    let children = r.refs()?;
    let effects = r.refs()?;
    let kind = match t {
        "BSMultiBoundNode" => NodeKind::MultiBound {
            multi_bound: r.i32()?,
            culling_mode: r.u32()?,
        },
        "NiBillboardNode" => NodeKind::Billboard { mode: r.u16()? },
        "NiSwitchNode" => NodeKind::Switch {
            flags: r.u16()?,
            index: r.u32()?,
        },
        "NiLODNode" => NodeKind::Lod {
            flags: r.u16()?,
            index: r.u32()?,
            lod_data: r.i32()?,
        },
        "BSTreeNode" => NodeKind::Tree {
            bones1: r.refs()?,
            bones2: r.refs()?,
        },
        "BSOrderedNode" => NodeKind::Ordered {
            alpha_sort_bound: [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
            static_bound: r.u8()? != 0,
        },
        "BSValueNode" => NodeKind::Value {
            value: r.u32()?,
            flags: r.u8()?,
        },
        "BSRangeNode" | "BSBlastNode" | "BSDamageStage" | "BSDebrisNode" => NodeKind::Range {
            min: r.u8()?,
            max: r.u8()?,
            current: r.u8()?,
        },
        "BSMasterParticleSystem" => NodeKind::MasterParticleSystem {
            max_emitters: r.u16()?,
            systems: r.refs()?,
        },
        _ => NodeKind::Plain,
    };
    Ok(Node {
        av,
        children,
        effects,
        kind,
    })
}

/// SSE vertex size in bytes by attribute (as BSVertexDataSSE lays it out).
pub fn vertex_size(attrs: u16) -> usize {
    let has = |m: u16| attrs & m == m;
    let mut n = 0;
    if has(attr::VERTEX) {
        n += 16; // position + bitangent X or unused W
    }
    if has(attr::UVS) {
        n += 4;
    }
    if has(attr::NORMALS) {
        n += 4;
        if has(attr::TANGENTS) {
            n += 4;
        }
    }
    if has(attr::COLORS) {
        n += 4;
    }
    if has(attr::SKINNED) {
        n += 12;
    }
    if has(attr::EYE_DATA) {
        n += 4;
    }
    n
}

fn tri_shape(r: &mut R, t: &str) -> Result<TriShape> {
    let av = av(r)?;
    let bound = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
    let (skin, shader, alpha) = (r.i32()?, r.i32()?, r.i32()?);
    let vertex_desc = r.u64()?;
    let num_triangles = r.u16()?;
    let num_vertices = r.u16()?;
    let data_size = r.u32()? as usize;
    let attrs = (vertex_desc >> 44) as u16 & 0xFFF;
    let stride = (vertex_desc & 0xF) as usize * 4;
    let mut v = Vertices::default();
    let mut triangles = Vec::new();
    if data_size > 0 {
        let expect = stride * num_vertices as usize + num_triangles as usize * 6;
        if data_size != expect || vertex_size(attrs) != stride {
            return Err(Error::VertexLayout {
                desc: vertex_desc,
                stride,
                layout: vertex_size(attrs),
                data_size,
            });
        }
        v = read_vertices(r, attrs, num_vertices as usize)?;
        for _ in 0..num_triangles {
            triangles.push([r.u16()?, r.u16()?, r.u16()?]);
        }
    }
    let particle = r.u32()? as usize;
    if particle > 0 {
        // Half-float vertex positions and normals, then triangles.
        r.take(num_vertices as usize * 12 + num_triangles as usize * 6)?;
    }
    let mut dyn_v = Vec::new();
    if t == "BSDynamicTriShape" {
        let size = r.u32()? as usize;
        for _ in 0..size / 16 {
            dyn_v.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
        }
    }
    let mut segments = Vec::new();
    if t == "BSSubIndexTriShape" {
        let n = r.u32()?;
        for _ in 0..n {
            segments.push(Segment {
                flags: r.u8()?,
                start_index: r.u32()?,
                num_primitives: r.u32()?,
            });
        }
    }
    Ok(TriShape {
        av,
        bound,
        skin,
        shader,
        alpha,
        vertex_desc,
        num_vertices,
        num_triangles,
        vertices: v,
        triangles,
        dynamic: dyn_v,
        has_particle_data: particle > 0,
        segments,
    })
}

fn lighting(r: &mut R) -> Result<LightingShader> {
    let shader_type = r.u32()?;
    let net = net(r)?;
    let mut s = LightingShader {
        shader_type,
        net,
        flags1: r.u32()?,
        flags2: r.u32()?,
        uv_offset: r.vec2()?,
        uv_scale: r.vec2()?,
        texture_set: r.i32()?,
        emissive_color: r.vec3()?,
        emissive_multiple: r.f32()?,
        texture_clamp_mode: r.u32()?,
        alpha: r.f32()?,
        refraction_strength: r.f32()?,
        glossiness: r.f32()?,
        specular_color: r.vec3()?,
        specular_strength: r.f32()?,
        lighting_effect1: r.f32()?,
        lighting_effect2: r.f32()?,
        extra: ShaderExtra::None,
    };
    s.extra = match shader_type {
        1 => ShaderExtra::EnvMap { scale: r.f32()? },
        5 => ShaderExtra::SkinTint { color: r.vec3()? },
        6 => ShaderExtra::HairTint { color: r.vec3()? },
        7 => ShaderExtra::ParallaxOcc {
            max_passes: r.f32()?,
            scale: r.f32()?,
        },
        11 => ShaderExtra::MultiLayerParallax {
            inner_thickness: r.f32()?,
            refraction_scale: r.f32()?,
            inner_texture_scale: r.vec2()?,
            envmap_strength: r.f32()?,
        },
        14 => ShaderExtra::SparkleSnow {
            params: [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
        },
        16 => ShaderExtra::EyeEnvMap {
            cubemap_scale: r.f32()?,
            left_center: r.vec3()?,
            right_center: r.vec3()?,
        },
        _ => ShaderExtra::None,
    };
    Ok(s)
}

fn effect(r: &mut R) -> Result<EffectShader> {
    Ok(EffectShader {
        net: net(r)?,
        flags1: r.u32()?,
        flags2: r.u32()?,
        uv_offset: r.vec2()?,
        uv_scale: r.vec2()?,
        source_texture: r.sized()?,
        texture_clamp_mode: r.u8()?,
        lighting_influence: r.u8()?,
        env_map_min_lod: r.u8()?,
        unused: r.u8()?,
        falloff: [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
        base_color: [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
        base_color_scale: r.f32()?,
        soft_falloff_depth: r.f32()?,
        greyscale_texture: r.sized()?,
    })
}

/// Matrix33: row-major in the file (m11, m12, m13, m21, …), checked against vanilla OBND
/// (docs/formats/nif.md#bstrishape-sse).
fn matrix(r: &mut R) -> Result<[[f32; 3]; 3]> {
    let mut m = [0f32; 9];
    for x in &mut m {
        *x = r.f32()?;
    }
    Ok(std::array::from_fn(|row| {
        std::array::from_fn(|c| m[row * 3 + c])
    }))
}

/// NiTransform: rotation, translation, scale.
fn ni_transform(r: &mut R) -> Result<Transform> {
    let rotation = matrix(r)?;
    Ok(Transform {
        translation: r.vec3()?,
        rotation,
        scale: r.f32()?,
    })
}

/// BSVertexDataSSE vertices by attribute (BSTriShape and the NiSkinPartition shared buffer).
fn read_vertices(r: &mut R, attrs: u16, n: usize) -> Result<Vertices> {
    let has = |m: u16| attrs & m == m;
    let mut v = Vertices::default();
    for _ in 0..n {
        let mut bt = [0.0f32; 3];
        if has(attr::VERTEX) {
            v.positions.push(r.vec3()?);
            if has(attr::TANGENTS) {
                bt[0] = r.f32()?;
            } else {
                r.u32()?;
            }
        }
        if has(attr::UVS) {
            v.uvs.push([half(r.u16()?), half(r.u16()?)]);
        }
        if has(attr::NORMALS) {
            v.normals.push(r.norm3()?);
            bt[1] = norm(r.u8()?);
            if has(attr::TANGENTS) {
                v.tangents.push(r.norm3()?);
                bt[2] = norm(r.u8()?);
                v.bitangents.push(bt);
            }
        }
        if has(attr::COLORS) {
            v.colors.push([r.u8()?, r.u8()?, r.u8()?, r.u8()?]);
        }
        if has(attr::SKINNED) {
            v.bone_weights.push([
                half(r.u16()?),
                half(r.u16()?),
                half(r.u16()?),
                half(r.u16()?),
            ]);
            v.bone_indices.push([r.u8()?, r.u8()?, r.u8()?, r.u8()?]);
        }
        if has(attr::EYE_DATA) {
            v.eye.push(r.f32()?);
        }
    }
    Ok(v)
}

fn skin_instance(r: &mut R, t: &str) -> Result<SkinInstance> {
    let data = r.i32()?;
    let partition = r.i32()?;
    let skeleton_root = r.i32()?;
    let bones = r.refs()?;
    let mut body_parts = Vec::new();
    if t == "BSDismemberSkinInstance" {
        let n = r.u32()?;
        for _ in 0..n {
            body_parts.push((r.u16()?, r.u16()?));
        }
    }
    Ok(SkinInstance {
        data,
        partition,
        skeleton_root,
        bones,
        body_parts,
    })
}

fn skin_data(r: &mut R) -> Result<SkinData> {
    let transform = ni_transform(r)?;
    let n = r.u32()?;
    let has_weights = r.u8()? != 0;
    let mut bones = Vec::new();
    for _ in 0..n {
        let transform = ni_transform(r)?;
        let bound = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        let nv = r.u16()?;
        let mut weights = Vec::new();
        if has_weights {
            for _ in 0..nv {
                weights.push((r.u16()?, r.f32()?));
            }
        }
        bones.push(BoneData {
            transform,
            bound,
            weights,
        });
    }
    Ok(SkinData { transform, bones })
}

fn tris(r: &mut R, n: usize) -> Result<Vec<[u16; 3]>> {
    (0..n).map(|_| Ok([r.u16()?, r.u16()?, r.u16()?])).collect()
}

fn skin_partition(r: &mut R) -> Result<SkinPartition> {
    let n = r.u32()?;
    let data_size = r.u32()? as usize;
    let stride = r.u32()? as usize;
    let vertex_desc = r.u64()?;
    let attrs = (vertex_desc >> 44) as u16 & 0xFFF;
    let mut vertices = Vertices::default();
    if data_size > 0 {
        if stride == 0 || !data_size.is_multiple_of(stride) || vertex_size(attrs) != stride {
            return Err(Error::VertexLayout {
                desc: vertex_desc,
                stride,
                layout: vertex_size(attrs),
                data_size,
            });
        }
        vertices = read_vertices(r, attrs, data_size / stride)?;
    }
    let mut partitions = Vec::new();
    for _ in 0..n {
        let num_vertices = r.u16()?;
        let num_triangles = r.u16()?;
        let num_bones = r.u16()?;
        let num_strips = r.u16()?;
        let wpv = r.u16()?;
        let bones = (0..num_bones)
            .map(|_| r.u16())
            .collect::<Result<Vec<_>>>()?;
        let vertex_map = if r.u8()? != 0 {
            (0..num_vertices)
                .map(|_| r.u16())
                .collect::<Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        let nw = num_vertices as usize * wpv as usize;
        let weights = if r.u8()? != 0 {
            (0..nw).map(|_| r.f32()).collect::<Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        let lens = (0..num_strips)
            .map(|_| r.u16())
            .collect::<Result<Vec<_>>>()?;
        let (mut strips, mut triangles) = (Vec::new(), Vec::new());
        if r.u8()? != 0 {
            if num_strips > 0 {
                for l in &lens {
                    strips.push((0..*l).map(|_| r.u16()).collect::<Result<Vec<_>>>()?);
                }
            } else {
                triangles = tris(r, num_triangles as usize)?;
            }
        }
        let bone_indices = if r.u8()? != 0 {
            r.take(nw)?.to_vec()
        } else {
            Vec::new()
        };
        let lod_level = r.u8()?;
        let global_vb = r.u8()? != 0;
        let vertex_desc = r.u64()?;
        let triangles_copy = tris(r, num_triangles as usize)?;
        partitions.push(Partition {
            num_vertices,
            weights_per_vertex: wpv,
            bones,
            vertex_map,
            weights,
            strips,
            triangles,
            bone_indices,
            lod_level,
            global_vb,
            vertex_desc,
            triangles_copy,
        });
    }
    Ok(SkinPartition {
        vertex_desc,
        vertices,
        partitions,
    })
}

fn geometry(r: &mut R) -> Result<Geometry> {
    let av = av(r)?;
    let data = r.i32()?;
    let skin = r.i32()?;
    // Material data: names, extra data, active, "dirty".
    let n = r.u32()? as usize;
    r.take(n * 8)?;
    r.i32()?;
    r.u8()?;
    Ok(Geometry {
        av,
        data,
        skin,
        shader: r.i32()?,
        alpha: r.i32()?,
    })
}

fn geometry_data(r: &mut R) -> Result<GeometryData> {
    r.i32()?; // group id
    let n = r.u16()? as usize;
    r.u8()?; // keep flags
    r.u8()?; // compress flags
    let mut v = Vertices::default();
    if r.u8()? != 0 {
        v.positions = (0..n).map(|_| r.vec3()).collect::<Result<_>>()?;
    }
    let flags = r.u16()?;
    r.u32()?; // material CRC
    if r.u8()? != 0 {
        v.normals = (0..n).map(|_| r.vec3()).collect::<Result<_>>()?;
        if flags & 0x1000 != 0 {
            v.tangents = (0..n).map(|_| r.vec3()).collect::<Result<_>>()?;
            v.bitangents = (0..n).map(|_| r.vec3()).collect::<Result<_>>()?;
        }
    }
    let bound = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
    if r.u8()? != 0 {
        let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        for _ in 0..n {
            let [a, b, cc, d] = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
            v.colors.push([c(a), c(b), c(cc), c(d)]);
        }
    }
    if flags & 1 != 0 {
        v.uvs = (0..n).map(|_| r.vec2()).collect::<Result<_>>()?;
    }
    r.u16()?; // consistency flags
    r.i32()?; // additional data
    let num_triangles = r.u16()? as usize;
    r.u32()?; // num triangle points
    let triangles = if r.u8()? != 0 {
        tris(r, num_triangles)?
    } else {
        Vec::new()
    };
    let groups = r.u16()?;
    for _ in 0..groups {
        let k = r.u16()? as usize;
        r.take(k * 2)?;
    }
    Ok(GeometryData {
        vertices: v,
        bound,
        triangles,
    })
}

/// half → f32.
pub fn half(h: u16) -> f32 {
    let s = (h >> 15) as u32;
    let e = ((h >> 10) & 0x1F) as u32;
    let m = (h & 0x3FF) as u32;
    let bits = match (e, m) {
        (0, 0) => s << 31,
        (0, _) => {
            // Denormalized: m · 2^-24.
            let v = m as f32 * f32::powi(2.0, -24);
            return if s == 1 { -v } else { v };
        }
        (0x1F, _) => (s << 31) | 0x7F80_0000 | (m << 13),
        _ => (s << 31) | ((e + 127 - 15) << 23) | (m << 13),
    };
    f32::from_bits(bits)
}

/// Byte 0..255 → −1..1.
pub fn norm(b: u8) -> f32 {
    b as f32 / 255.0 * 2.0 - 1.0
}

struct R<'a> {
    b: &'a [u8],
    p: usize,
    ty: &'a str,
}

impl<'a> R<'a> {
    fn eof(&self) -> Error {
        Error::BlockEof {
            block: self.ty.to_string(),
            at: self.p,
        }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.b.get(self.p..self.p + n).ok_or_else(|| self.eof())?;
        self.p += n;
        Ok(s)
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().unwrap())
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.arr::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.arr()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.arr()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.arr()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.arr()?))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.arr()?))
    }
    fn vec2(&mut self) -> Result<[f32; 2]> {
        Ok([self.f32()?, self.f32()?])
    }
    fn vec3(&mut self) -> Result<[f32; 3]> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    fn norm3(&mut self) -> Result<[f32; 3]> {
        Ok([norm(self.u8()?), norm(self.u8()?), norm(self.u8()?)])
    }
    fn sized(&mut self) -> Result<Vec<u8>> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    /// A u32 counter + i32 references.
    fn refs(&mut self) -> Result<Vec<Ref>> {
        let n = self.u32()? as usize;
        if n > (self.b.len() - self.p) / 4 {
            return Err(self.eof());
        }
        (0..n).map(|_| self.i32()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats() {
        assert_eq!(half(0x3C00), 1.0);
        assert_eq!(half(0xC000), -2.0);
        assert_eq!(half(0x3800), 0.5);
        assert_eq!(half(0x0000), 0.0);
        assert_eq!(half(0x0001), f32::powi(2.0, -24));
        assert!(half(0x7C00).is_infinite());
    }

    #[test]
    fn vertex_sizes_match_desc() {
        // The most common vanilla layouts: vertex size / 4 is in the low 4 bits of desc.
        assert_eq!(vertex_size(0x03b), 32); // position, UV, normal, tangent, color
        assert_eq!(vertex_size(0x01b), 28);
        assert_eq!(vertex_size(0x07b), 44); // + skinning
        assert_eq!(vertex_size(0x003), 20);
    }

    #[test]
    fn transform_composition() {
        // A 90° rotation around Z, translation (10, 0, 0), scale 2; the child is offset by (1, 0, 0).
        let p = Transform {
            translation: [10.0, 0.0, 0.0],
            rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            scale: 2.0,
        };
        let c = Transform {
            translation: [1.0, 0.0, 0.0],
            ..Transform::IDENTITY
        };
        let w = p.then(&c);
        assert_eq!(w.translation, [10.0, 2.0, 0.0]);
        assert_eq!(w.apply([1.0, 0.0, 0.0]), [10.0, 4.0, 0.0]);
    }

    fn tri_shape_bytes(trailing: usize) -> Vec<u8> {
        let mut b = Vec::new();
        let w32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        let wf = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
        w32(&mut b, 0); // the name is string 0
        w32(&mut b, 0); // extra data: 0
        w32(&mut b, u32::MAX); // controller −1
        w32(&mut b, 0xE); // flags
        for v in [
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0,
        ] {
            wf(&mut b, v); // translation, rotation (identity), scale
        }
        w32(&mut b, u32::MAX); // collision
        for v in [0.0, 0.0, 0.0, 1.0] {
            wf(&mut b, v); // bound
        }
        for _ in 0..3 {
            w32(&mut b, u32::MAX); // skin, shader, alpha
        }
        // Positions only (attribute 0x001), a 16-byte vertex → size/4 = 4.
        b.extend_from_slice(&((0x001u64 << 44) | 4).to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // triangles
        b.extend_from_slice(&3u16.to_le_bytes()); // vertices
        w32(&mut b, 3 * 16 + 6);
        for i in 0..3 {
            for v in [i as f32, 0.0, 0.0] {
                wf(&mut b, v);
            }
            w32(&mut b, 0); // unused W
        }
        for i in 0..3u16 {
            b.extend_from_slice(&i.to_le_bytes());
        }
        w32(&mut b, 0); // particle data size
        b.extend(std::iter::repeat_n(0, trailing));
        b
    }

    #[test]
    fn tri_shape_parses_exactly() {
        let block = Block {
            type_name: "BSTriShape".into(),
            data: tri_shape_bytes(0),
        };
        let Some(Parsed::TriShape(s)) = parse_block(&block, BS_VERSION_SSE).unwrap() else {
            panic!()
        };
        assert_eq!(
            s.vertices.positions,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]
        );
        assert_eq!(s.triangles, vec![[0, 1, 2]]);
        assert!(s.vertices.uvs.is_empty());

        let extra = Block {
            type_name: "BSTriShape".into(),
            data: tri_shape_bytes(2),
        };
        assert!(matches!(
            parse_block(&extra, BS_VERSION_SSE),
            Err(Error::BlockTrailing { left: 2, .. })
        ));
        assert!(matches!(
            parse_block(&block, crate::nif::BS_VERSION_LE),
            Err(Error::LeBlocks(83))
        ));
    }
}
