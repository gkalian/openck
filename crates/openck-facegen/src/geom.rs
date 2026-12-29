//! Building a FaceGeom: the NIF of an NPC head from HDPT models.
//!
//! The CK copies almost everything from the model byte for byte, so blocks are not parsed and rebuilt:
//! only the needed fields are edited (docs/formats/facegen.md#facegeom).

use std::collections::HashMap;
use std::sync::Arc;

use openck_data::DataFs;
use openck_esp::{Field, FormId};
use openck_lang::{pick, tr};
use openck_mesh::nif::{BS_VERSION_SSE, Block, Header, Nif};
use openck_plugins::{GlobalId, PluginSet};

use crate::head::{HeadPart, NpcHead, RaceHead, find, form, text, u32_at};
use crate::morph::{Parts, apply, weights};

#[derive(Debug, thiserror::Error)]
pub enum GeomError {
    #[error("{}", tr!("form {_0} is not in the loaded plugins or is not an NPC_", "формы {_0} нет в наборе или это не NPC_"))]
    NotNpc(GlobalId),
    #[error("{}", tr!("NPC {_0} has no race", "у NPC {_0} нет расы"))]
    NoRace(GlobalId),
    #[error("{}", tr!("head part {_0} is not in the loaded plugins", "части головы {_0} нет в наборе"))]
    PartMissing(GlobalId),
    #[error("{}", tr!("part {part}: no model {path}", "часть {part}: модели {path} нет"))]
    ModelMissing { part: String, path: String },
    #[error("{}", tr!("part {part}: the model does not fit: {what}", "часть {part}: модель не подходит: {what}"))]
    Model { part: String, what: &'static str },
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Data(#[from] openck_data::Error),
    #[error("{}", tr!("part {part}: {source}", "часть {part}: {source}"))]
    Nif {
        part: String,
        source: openck_mesh::nif::Error,
    },
}

const DYNAMIC: &str = "BSDynamicTriShape";
const TRI_SHAPE: &str = "BSTriShape";
const DISMEMBER: &str = "BSDismemberSkinInstance";
/// The node the parts lie under.
const SKINNED_NODE: &str = "BSFaceGenNiNodeSkinned";
/// BSLightingShaderProperty types.
const SHADER_FACE: u32 = 4;
const SHADER_SKIN_TINT: u32 = 5;
const SHADER_HAIR_TINT: u32 = 6;
/// Where the fields are in a BSLightingShaderProperty (without extra data).
const SHADER_TEXTURES: usize = 40;
const SHADER_TINT: usize = 100;
const NO_REF: [u8; 4] = [0xFF; 4];
/// A node transform in the file: translation, matrix, scale.
const TRANSFORM: usize = 52;

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    u32_at(b, at).map(|x| x as i32)
}

fn put(b: &mut [u8], at: usize, v: i32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Remove the extra data and controller of a NiObjectNET that starts at `at` (at the name). `None` means the block is
/// shorter than it should be.
fn strip_net(b: &[u8], at: usize) -> Option<Vec<u8>> {
    let n = u32_at(b, at + 4)? as usize;
    let extra = at.checked_add(8)?.checked_add(n.checked_mul(4)?)?;
    let rest = b.get(extra + 4..)?;
    let mut v = b[..at].to_vec();
    v.extend(NO_REF); // name
    v.extend([0; 4]); // extra data
    v.extend(NO_REF); // controller
    v.extend(rest);
    Some(v)
}

/// A model bone: name and translation.
#[derive(Clone)]
struct Bone {
    name: Vec<u8>,
    translation: [u8; 12],
}

/// A model mesh split into blocks. References and names in them are meaningless: [`build`] sets them.
struct Part {
    shape: Block,
    skin_type: String,
    /// The tail of a NiSkinInstance after the bones (the BSDismemberSkinInstance partitions).
    skin_tail: Vec<u8>,
    bones: Vec<Bone>,
    skin_data: Block,
    partition: Block,
    shader: Block,
    textures: Vec<Vec<u8>>,
    alpha: Option<Block>,
}

/// Position of the BSTriShape fields without extra data.
mod shape_at {
    pub const NAME: usize = 0;
    pub const BOUND: usize = 72;
    pub const SKIN: usize = 88;
    pub const SHADER: usize = 92;
    pub const ALPHA: usize = 96;
    pub const DESC: usize = 100;
    pub const TRIANGLES: usize = 108;
    pub const DATA_SIZE: usize = 112;
    /// Next is the particle data size.
    pub const END: usize = 116;
    /// Size of the dynamic vertices and the vertices themselves.
    pub const DYNAMIC: usize = 120;
}

fn read_textures(b: &[u8]) -> Option<Vec<Vec<u8>>> {
    let n = u32_at(b, 0)?;
    let mut at = 4;
    let mut v = Vec::new();
    for _ in 0..n {
        let len = u32_at(b, at)? as usize;
        v.push(b.get(at + 4..at + 4 + len)?.to_vec());
        at += 4 + len;
    }
    (at == b.len()).then_some(v)
}

fn write_textures(v: &[Vec<u8>]) -> Vec<u8> {
    let mut b = (v.len() as u32).to_le_bytes().to_vec();
    for t in v {
        b.extend((t.len() as u32).to_le_bytes());
        b.extend(t);
    }
    b
}

impl Part {
    fn read(nif: &Nif, dynamic: bool) -> Result<Part, &'static str> {
        let block = |r: i32| usize::try_from(r).ok().and_then(|i| nif.blocks.get(i));
        let mut shapes = nif
            .blocks
            .iter()
            .filter(|b| b.type_name == DYNAMIC || b.type_name == TRI_SHAPE);
        let (Some(shape), None) = (shapes.next(), shapes.next()) else {
            return Err(pick("there must be exactly one BSTriShape or BSDynamicTriShape mesh",
                "должен быть ровно один меш BSTriShape или BSDynamicTriShape"));
        };
        let data = strip_net(&shape.data, 0).ok_or(pick("the mesh block is too short", "короткий блок меша"))?;
        if data.len() < shape_at::END {
            return Err(pick("the mesh block is too short", "короткий блок меша"));
        }
        let shape = Block {
            type_name: shape.type_name.clone(),
            data,
        };
        let r = |at| i32_at(&shape.data, at).unwrap();
        let skin = block(r(shape_at::SKIN)).ok_or(pick("no skinning", "нет скиннинга"))?;
        if skin.type_name != DISMEMBER && skin.type_name != "NiSkinInstance" {
            return Err(pick("unknown kind of skinning", "неизвестный вид скиннинга"));
        }
        let short = pick("the skinning block is too short", "короткий блок скиннинга");
        let n = u32_at(&skin.data, 12).ok_or(short)? as usize;
        let tail = 16 + n * 4;
        let skin_tail = skin.data.get(tail..).ok_or(short)?.to_vec();
        if skin.type_name == DISMEMBER && skin_tail.len() < 4 {
            return Err(short);
        }
        let mut bones = Vec::new();
        for i in 0..n {
            let bone = i32_at(&skin.data, 16 + 4 * i).unwrap();
            let node = block(bone).ok_or(pick("a bone is missing", "кости нет"))?;
            let b = strip_net(&node.data, 0).ok_or(pick("a bone block is too short", "короткий блок кости"))?;
            let name = i32_at(&node.data, 0)
                .and_then(|i| nif.string(i))
                .ok_or(pick("a bone without a name", "кость без имени"))?;
            bones.push(Bone {
                name: name.to_vec(),
                translation: b
                    .get(16..28)
                    .ok_or(pick("a bone block is too short", "короткий блок кости"))?
                    .try_into()
                    .unwrap(),
            });
        }
        let skin_data = block(i32_at(&skin.data, 0).unwrap()).ok_or(pick("no NiSkinData", "нет NiSkinData"))?;
        let partition = block(i32_at(&skin.data, 4).unwrap()).ok_or(pick("no NiSkinPartition", "нет NiSkinPartition"))?;
        let shader = block(r(shape_at::SHADER)).ok_or(pick("no shader", "нет шейдера"))?;
        if shader.type_name != "BSLightingShaderProperty" {
            return Err(pick("the shader is not a BSLightingShaderProperty", "шейдер не BSLightingShaderProperty"));
        }
        let data = strip_net(&shader.data, 4)
            .filter(|b| b.len() >= SHADER_TINT)
            .ok_or(pick("the shader block is too short", "короткий блок шейдера"))?;
        let textures = i32_at(&data, SHADER_TEXTURES)
            .and_then(block)
            .and_then(|b| read_textures(&b.data))
            .ok_or(pick("no texture set", "нет набора текстур"))?;
        let mut shader = shader.clone();
        shader.data = data;
        let alpha = block(r(shape_at::ALPHA)).map(|a| {
            let data = strip_net(&a.data, 0).unwrap_or_else(|| a.data.clone());
            Block {
                type_name: a.type_name.clone(),
                data,
            }
        });
        let mut part = Part {
            skin_data: skin_data.clone(),
            partition: partition.clone(),
            skin_type: skin.type_name.clone(),
            shape,
            skin_tail,
            bones,
            shader,
            textures,
            alpha,
        };
        if part.shape.type_name == TRI_SHAPE && dynamic {
            part.make_dynamic()?;
        }
        Ok(part)
    }

    /// A skinned BSTriShape → BSDynamicTriShape: positions move from the NiSkinPartition vertices to the
    /// dynamic ones. This is how the CK writes Argonian hair, whose models have a regular mesh.
    fn make_dynamic(&mut self) -> Result<(), &'static str> {
        let bad = pick("unknown vertex layout", "неизвестная раскладка вершин");
        // NiSkinPartition: u32 partitions, u32 vertex bytes, u32 bytes per vertex, u64 desc, vertices.
        let p = &self.partition.data;
        let (size, stride) = (
            u32_at(p, 4).ok_or(bad)? as usize,
            u32_at(p, 8).ok_or(bad)? as usize,
        );
        let desc = u64::from_le_bytes(p.get(12..20).ok_or(bad)?.try_into().unwrap());
        let vertices = p.get(20..20 + size).ok_or(bad)?;
        // The position (16 bytes, full precision) is at the start of the vertex.
        if stride < 16
            || stride % 4 != 0
            || (desc >> 44) & 1 == 0
            || desc & 0xF != stride as u64 / 4
        {
            return Err(bad);
        }
        // Attribute offsets (in 4-byte words) decrease by 4; slot 1 is the size of the dynamic vertices.
        let mut d = ((desc & 0xF) - 4) | (4 << 4);
        for i in 2..11 {
            let n = (desc >> (4 * i)) & 0xF;
            d |= n.saturating_sub(4) << (4 * i);
        }
        d |= (((desc >> 44) & !1) | 0x400) << 44;
        let mut dynamic: Vec<u8> = Vec::new();
        let mut rest: Vec<u8> = Vec::new();
        for v in vertices.chunks_exact(stride) {
            dynamic.extend(&v[..16]);
            rest.extend(&v[16..]);
        }
        let count = size / stride;
        let mut q = p[..4].to_vec();
        q.extend((rest.len() as u32).to_le_bytes());
        q.extend((stride as u32 - 16).to_le_bytes());
        q.extend(d.to_le_bytes());
        q.extend(rest);
        let tail = &p[20 + size..];
        q.extend(tail);
        // The vertex description is repeated at the end of each partition.
        let (old, new) = (desc.to_le_bytes(), d.to_le_bytes());
        let mut at = q.len() - tail.len();
        while at + 8 <= q.len() {
            if q[at..at + 8] == old {
                q[at..at + 8].copy_from_slice(&new);
                at += 8;
            } else {
                at += 1;
            }
        }
        self.partition.data = q;
        let b = &mut self.shape.data;
        if u32_at(b, shape_at::DATA_SIZE) != Some(0) {
            return Err(pick("the vertices are in the mesh itself", "вершины в самом меше"));
        }
        b.truncate(shape_at::END);
        b[shape_at::DESC..shape_at::DESC + 8].copy_from_slice(&new);
        let n = u16::try_from(count).map_err(|_| bad)?;
        b[shape_at::TRIANGLES + 2..shape_at::TRIANGLES + 4].copy_from_slice(&n.to_le_bytes());
        b.extend([0; 4]);
        b.extend((dynamic.len() as u32).to_le_bytes());
        b.extend(dynamic);
        self.shape.type_name = DYNAMIC.into();
        Ok(())
    }

    fn vertices(&self) -> Result<Vec<[f32; 3]>, &'static str> {
        let b = &self.shape.data;
        // SSE vertices are in NiSkinPartition; a vertex data block inside the mesh does not occur.
        if u32_at(b, shape_at::DATA_SIZE).is_none() {
            return Err(pick("the mesh block is too short", "короткий блок меша"));
        }
        let at = self.dynamic_at().ok_or(pick("no dynamic vertices", "нет динамических вершин"))?;
        Ok(b[at..]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|v| std::array::from_fn(|i| f32::from_bits(u32_at(v, 4 * i).unwrap())))
            .collect())
    }

    /// Start of the dynamic vertices in the mesh block.
    fn dynamic_at(&self) -> Option<usize> {
        let b = &self.shape.data;
        let at = shape_at::DYNAMIC + u32_at(b, shape_at::DATA_SIZE)? as usize + 4;
        let size = u32_at(b, at - 4)? as usize;
        (b.len() == at + size).then_some(at)
    }

    fn set_vertices(&mut self, v: &[[f32; 3]]) {
        let Some(at) = self.dynamic_at() else {
            return;
        };
        // The fourth number (bitangent) stays from the model.
        for (d, p) in self.shape.data[at..]
            .as_chunks_mut::<16>()
            .0
            .iter_mut()
            .zip(v)
        {
            for (d, x) in d.as_chunks_mut::<4>().0.iter_mut().zip(p) {
                d.copy_from_slice(&x.to_le_bytes());
            }
        }
    }

    fn shader_type(&self) -> u32 {
        u32_at(&self.shader.data, 0).unwrap()
    }

    /// A sphere around the vertices: the centre is the middle of the bounds, the radius reaches the farthest vertex.
    fn set_bound(&mut self, v: &[[f32; 3]]) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for p in v {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        let c: [f32; 3] = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5);
        let far = v
            .iter()
            .map(|p| (0..3).map(|i| (p[i] - c[i]).powi(2)).sum::<f32>())
            .fold(0.0, f32::max);
        let bound = [c[0], c[1], c[2], far.sqrt()];
        for (i, x) in bound.iter().enumerate() {
            let at = shape_at::BOUND + 4 * i;
            self.shape.data[at..at + 4].copy_from_slice(&x.to_le_bytes());
        }
    }

    fn has_bound(&self) -> bool {
        self.shape.data[shape_at::BOUND..shape_at::BOUND + 16]
            .iter()
            .any(|b| *b != 0)
    }
}

/// Head parts in the order the CK writes them: [`crate::head::head_of`] traversal from the end; parts without a model
/// are
/// not written.
///
/// The CK traverses extra parts in the order it keeps them in memory: after loading a master, from the end of the
/// record
/// (this is how the current CK writes, all 46 Dwarfsphere heads), and in a session where the HDPT record was saved, in
/// record order (this is how Bethesda files are: 2,491 of 2,522 in Skyrim.esm). `as_saved` picks the latter.
pub fn file_order(
    set: &PluginSet,
    npc: &NpcHead,
    race: &RaceHead,
    as_saved: bool,
) -> Result<Vec<HeadPart>, GeomError> {
    let mut missing = Vec::new();
    let mut out = crate::head::walk(set, npc, race, as_saved, &mut missing);
    if let Some(id) = missing.first() {
        return Err(GeomError::PartMissing(*id));
    }
    out.retain(|h| !h.model.is_empty());
    out.reverse();
    Ok(out)
}

/// NPC and race data that colors the head.
#[derive(Default)]
struct Look {
    /// The face texture set: FTST, or if there is none, the race set (DFTM, DFTF).
    face: Option<HashMap<[u8; 4], String>>,
    hair: [f32; 3],
    skin: Option<[u8; 12]>,
}

fn record_fields(set: &PluginSet, id: GlobalId, sig: &[u8; 4]) -> Option<(usize, Vec<Field>)> {
    let (p, r) = set.winner(id).filter(|(_, r)| r.sig().0 == *sig)?;
    Some((p, r.fields().ok()?))
}

/// TX00…TX07 paths of a texture set.
fn texture_set(set: &PluginSet, id: GlobalId) -> Option<HashMap<[u8; 4], String>> {
    let (_, f) = record_fields(set, id, b"TXST")?;
    Some(
        f.iter()
            .filter(|x| x.sig.0.starts_with(b"TX"))
            .map(|x| (x.sig.0, text(&x.data)))
            .filter(|x| !x.1.is_empty())
            .collect(),
    )
}

/// Hair color: the NPC's CLFM; without it, the race color for the NPC's sex; without that, black. The file holds it
/// doubled.
fn hair_color(set: &PluginSet, id: Option<GlobalId>) -> [f32; 3] {
    id.and_then(|id| record_fields(set, id, b"CLFM"))
        .and_then(|(_, f)| find(&f, b"CNAM")?.get(..3)?.try_into().ok())
        .map(|c: [u8; 3]| c.map(|x| x as f32 / 255.0 * 2.0))
        .unwrap_or_default()
}

impl Look {
    fn of(set: &PluginSet, p: usize, f: &[Field], female: bool) -> Look {
        let mut face = find(f, b"FTST").and_then(|b| form(set, p, b));
        let mut hair = find(f, b"HCLF").and_then(|b| form(set, p, b));
        if let Some((rp, rf)) = find(f, b"RNAM")
            .and_then(|b| form(set, p, b))
            .and_then(|r| record_fields(set, r, b"RACE"))
        {
            let sig = if female { b"DFTF" } else { b"DFTM" };
            face = face.or_else(|| find(&rf, sig).and_then(|b| form(set, rp, b)));
            hair = hair.or_else(|| {
                let id = u32_at(find(&rf, b"HCLF")?, 4 * female as usize)?;
                (id != 0).then(|| set.to_global(rp, FormId(id)))
            });
        }
        Look {
            face: face.and_then(|id| texture_set(set, id)),
            hair: hair_color(set, hair),
            skin: find(f, b"QNAM").and_then(|b| b.get(..12)?.try_into().ok()),
        }
    }
}

/// A part's texture set: NIF slots from TXST.
fn textures(set: &PluginSet, h: &HeadPart, part: &mut Part, look: &Look, tint: &str) {
    let own = record_fields(set, h.id, b"HDPT")
        .and_then(|(p, f)| form(set, p, find(&f, b"TNAM")?))
        .and_then(|id| texture_set(set, id));
    let shader = u32_at(&part.shader.data, 0);
    let t = &mut part.textures;
    let mut put = |slot: usize, v: Option<&String>| {
        if let (Some(t), Some(v)) = (t.get_mut(slot), v) {
            *t = v.as_bytes().to_vec();
        }
    };
    let from = |s: &Option<HashMap<_, String>>, sig: &[u8; 4]| {
        s.as_ref().and_then(|s| s.get(sig)).cloned()
    };
    put(0, from(&own, b"TX00").as_ref());
    if shader != Some(SHADER_FACE) {
        // Normals change only for the skin-tint shader (scars); not for eyes, hair, brows.
        if shader == Some(SHADER_SKIN_TINT) {
            put(1, from(&own, b"TX01").as_ref());
        }
        return;
    }
    // The face: diffuse from the HDPT, the rest from the NPC set, the race or the HDPT.
    let face = if look.face.is_some() {
        &look.face
    } else {
        &own
    };
    for (slot, sig) in [(1, b"TX01"), (2, b"TX03"), (3, b"TX04")] {
        put(slot, from(face, sig).as_ref());
    }
    put(6, Some(&tint.to_string()));
}

/// Everything the engine material depends on: the shader without flags, name and references, and the textures. Parts
/// with
/// the same material share a texture set in the file.
fn material(part: &Part) -> (Vec<u8>, Vec<Vec<u8>>) {
    let d = &part.shader.data;
    let mut key = d[..4].to_vec();
    key.extend(&d[24..SHADER_TEXTURES]);
    key.extend(&d[SHADER_TEXTURES + 4..]);
    (key, part.textures.clone())
}

/// The FaceTint path as the CK writes it into slot 6.
fn tint_path(set: &PluginSet, id: GlobalId) -> String {
    let path = crate::check::path_of(set, id, crate::check::File::Tint).unwrap_or_default();
    let mut it = path.rsplit('/');
    let file = it.next().unwrap_or_default();
    let plugin = it.next().unwrap_or_default();
    // The plugin name, with its case.
    let plugin = set
        .position(plugin)
        .map_or(plugin.to_string(), |p| set.plugins[p].entry.name.clone());
    let num = file.split('.').next().unwrap_or_default().to_uppercase();
    format!(r"data\Textures\Actors\Character\FaceGenData\FaceTint\{plugin}\{num}.dds")
}

/// File blocks and strings.
#[derive(Default)]
struct Out {
    blocks: Vec<Block>,
    strings: Vec<Vec<u8>>,
}

impl Out {
    fn string(&mut self, s: &[u8]) -> i32 {
        let i = self.strings.iter().position(|x| x == s).unwrap_or_else(|| {
            self.strings.push(s.to_vec());
            self.strings.len() - 1
        });
        i as i32
    }

    fn push(&mut self, type_name: &str, data: Vec<u8>) -> i32 {
        self.blocks.push(Block {
            type_name: type_name.into(),
            data,
        });
        self.blocks.len() as i32 - 1
    }

    /// A node without rotation.
    fn node(&mut self, kind: &str, name: i32, translation: &[u8; 12], children: &[i32]) -> i32 {
        let mut b = name.to_le_bytes().to_vec();
        b.extend([0; 4]);
        b.extend(NO_REF);
        b.extend(14u32.to_le_bytes());
        b.extend(translation);
        for x in [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0] {
            b.extend(x.to_le_bytes());
        }
        b.extend(NO_REF);
        b.extend((children.len() as u32).to_le_bytes());
        for c in children {
            b.extend(c.to_le_bytes());
        }
        b.extend([0; 4]);
        debug_assert_eq!(b.len(), 16 + TRANSFORM + 4 + 4 + 4 * children.len() + 4);
        self.push(kind, b)
    }
}

/// Builds FaceGeom; models and TRI are cached.
pub struct Builder<'a> {
    set: &'a PluginSet,
    fs: &'a DataFs,
    parts: Parts<'a>,
    models: HashMap<String, Arc<Nif>>,
    /// Turn a regular model mesh (Argonian hair) into a dynamic one. The current CK 1.7.99 and Bethesda keep it
    /// regular;
    /// the CK version Dwarfsphere was made with converted it.
    pub dynamic_hair: bool,
    /// Extra parts in record order, as in Bethesda files; by default as the current CK does ([`file_order`]).
    pub extras_as_saved: bool,
}

impl<'a> Builder<'a> {
    pub fn new(set: &'a PluginSet, fs: &'a DataFs) -> Self {
        Builder {
            set,
            fs,
            parts: Parts::new(fs),
            models: HashMap::new(),
            dynamic_hair: false,
            extras_as_saved: false,
        }
    }

    fn part(&mut self, h: &HeadPart) -> Result<Part, GeomError> {
        let key = h.model.to_lowercase();
        if !self.models.contains_key(&key) {
            let b = self.fs.read(&format!("meshes/{}", h.model))?;
            let b = b.ok_or_else(|| GeomError::ModelMissing {
                part: h.edid.clone(),
                path: h.model.clone(),
            })?;
            let nif = Nif::parse(&b).map_err(|source| GeomError::Nif {
                part: h.edid.clone(),
                source,
            })?;
            self.models.insert(key.clone(), Arc::new(nif));
        }
        let nif = &self.models[&key];
        let bad = |what| GeomError::Model {
            part: h.edid.clone(),
            what,
        };
        if nif.header.bs_version != BS_VERSION_SSE {
            return Err(bad(pick("not an SSE file", "файл не SSE")));
        }
        Part::read(nif, self.dynamic_hair).map_err(bad)
    }

    /// FaceGeom of NPC `id` from the winning record.
    pub fn build(&mut self, id: GlobalId) -> Result<Nif, GeomError> {
        let set = self.set;
        let (p, rec) = set
            .winner(id)
            .filter(|(_, r)| r.sig().0 == *b"NPC_")
            .ok_or(GeomError::NotNpc(id))?;
        let npc = NpcHead::read(set, p, rec)?;
        let race = npc
            .race
            .and_then(|r| RaceHead::load(set, r))
            .ok_or(GeomError::NoRace(id))?;
        let look = Look::of(set, p, &rec.fields()?, npc.female);
        let weights = weights(set, p, rec)?;
        let tint = tint_path(set, id);
        let mut parts = Vec::new();
        for h in file_order(set, &npc, &race, self.extras_as_saved)? {
            let mut part = self.part(&h)?;
            let bad = |what| GeomError::Model {
                part: h.edid.clone(),
                what,
            };
            // A regular mesh has shared vertices (NiSkinPartition) and no morphs.
            if part.shape.type_name == DYNAMIC {
                let base = part.vertices().map_err(bad)?;
                if !part.has_bound() {
                    part.set_bound(&base);
                }
                let tris = &self.parts.get(&h).tris;
                part.set_vertices(&apply(&base, tris, &weights));
            }
            textures(set, &h, &mut part, &look, &tint);
            let color: Option<[u8; 12]> = match part.shader_type() {
                SHADER_SKIN_TINT => look.skin,
                SHADER_HAIR_TINT => {
                    let mut c = [0; 12];
                    for (c, x) in c.as_chunks_mut::<4>().0.iter_mut().zip(look.hair) {
                        c.copy_from_slice(&x.to_le_bytes());
                    }
                    Some(c)
                }
                _ => None,
            };
            if let (Some(c), Some(at)) = (
                color,
                part.shader.data.get_mut(SHADER_TINT..SHADER_TINT + 12),
            ) {
                at.copy_from_slice(&c);
            }
            // Skin partition flags: the CK sets "visible in editor".
            if part.skin_type == DISMEMBER {
                for x in part.skin_tail[4..].as_chunks_mut::<4>().0 {
                    x[0] |= 1;
                }
            }
            parts.push((h, part));
        }
        let num = tint.rsplit('\\').next().unwrap_or_default();
        let root = format!("{}.NIF", num.trim_end_matches(".dds"));
        Ok(assemble(&root, &parts))
    }
}

fn assemble(root: &str, parts: &[(HeadPart, Part)]) -> Nif {
    let mut out = Out::default();
    let mut bones: Vec<Bone> = Vec::new();
    for (_, p) in parts {
        for b in &p.bones {
            if bones.iter().all(|x| x.name != b.name) {
                bones.push(b.clone());
            }
        }
    }
    let root_children: Vec<i32> = (1..=bones.len() as i32 + 1).collect();
    let root = out.string(root.as_bytes());
    out.node("BSFadeNode", root, &[0; 12], &root_children);
    for b in &bones {
        let name = out.string(&b.name);
        out.node("NiNode", name, &b.translation, &[]);
    }
    let name = out.string(SKINNED_NODE.as_bytes());
    let skinned = out.blocks.len() as i32;
    // Partition numbers are not known yet: their slot is filled at the end.
    out.node("NiNode", name, &[0; 12], &vec![-1; parts.len()]);
    let mut shared_textures: HashMap<(Vec<u8>, Vec<Vec<u8>>), i32> = HashMap::new();
    // Parts with one model share NiSkinData, NiSkinPartition and NiAlphaProperty.
    let mut shared: HashMap<String, (i32, i32, i32)> = HashMap::new();
    for (i, (h, p)) in parts.iter().enumerate() {
        let key = h.model.to_lowercase();
        let name = out.string(h.edid.as_bytes());
        let shape = out.push(&p.shape.type_name, p.shape.data.clone());
        put(
            &mut out.blocks[skinned as usize].data,
            16 + TRANSFORM + 8 + 4 * i,
            shape,
        );
        let mut skin = Vec::new();
        for x in [-1, -1, skinned, p.bones.len() as i32] {
            skin.extend(x.to_le_bytes());
        }
        for b in &p.bones {
            let n = bones.iter().position(|x| x.name == b.name).unwrap() as i32 + 1;
            skin.extend(n.to_le_bytes());
        }
        skin.extend(&p.skin_tail);
        let skin = out.push(&p.skin_type, skin);
        let known = shared.get(&key).copied();
        let (data, partition) = match known {
            Some((d, p, _)) => (d, p),
            None => (
                out.push(&p.skin_data.type_name, p.skin_data.data.clone()),
                out.push(&p.partition.type_name, p.partition.data.clone()),
            ),
        };
        let b = &mut out.blocks[skin as usize].data;
        put(b, 0, data);
        put(b, 4, partition);
        let shader = out.push(&p.shader.type_name, p.shader.data.clone());
        let textures = *shared_textures.entry(material(p)).or_insert_with(|| {
            let t = write_textures(&p.textures);
            out.push("BSShaderTextureSet", t)
        });
        put(
            &mut out.blocks[shader as usize].data,
            SHADER_TEXTURES,
            textures,
        );
        let alpha = match (known, &p.alpha) {
            (Some((_, _, a)), _) => a,
            (None, Some(a)) => out.push(&a.type_name, a.data.clone()),
            (None, None) => -1,
        };
        shared.insert(key, (data, partition, alpha));
        let b = &mut out.blocks[shape as usize].data;
        put(b, shape_at::NAME, name);
        put(b, shape_at::SKIN, skin);
        put(b, shape_at::SHADER, shader);
        put(b, shape_at::ALPHA, alpha);
    }
    let mut block_types: Vec<String> = Vec::new();
    let mut block_type_index = Vec::new();
    for b in &out.blocks {
        let i = block_types
            .iter()
            .position(|t| *t == b.type_name)
            .unwrap_or_else(|| {
                block_types.push(b.type_name.clone());
                block_types.len() - 1
            });
        block_type_index.push(i as u16);
    }
    let max_string_length = out.strings.iter().map(Vec::len).max().unwrap_or(0) as u32;
    Nif {
        header: Header {
            header_string: b"Gamebryo File Format, Version 20.2.0.7".to_vec(),
            version: 0x1402_0007,
            endian: 1,
            user_version: 12,
            bs_version: BS_VERSION_SSE,
            author: vec![0],
            process_script: vec![0],
            export_script: vec![0],
            block_types,
            block_type_index,
            strings: out.strings,
            max_string_length,
            groups: Vec::new(),
        },
        blocks: out.blocks,
        roots: vec![0],
    }
}
