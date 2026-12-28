//! Particles, sky and water, docs/formats/nif.md#частицы-небо-вода. Layouts are per nif.xml (knowledge), checked on all
//! game models: blocks are parsed to the last byte, references lead to blocks of the right types.

use crate::nif::blocks::{Parsed, Ref, Transform, parse_block};
use crate::nif::collision::R;
use crate::nif::{Block, Nif, Result};

/// A particle system (`NiParticleSystem`, `BSStripParticleSystem`, `NiMeshParticleSystem`).
#[derive(Clone, Debug, PartialEq)]
pub struct System {
    pub name: Ref,
    pub controller: Ref,
    pub flags: u32,
    pub transform: Transform,
    /// Sphere: centre and radius.
    pub bound: [f32; 4],
    pub skin: Ref,
    pub shader: Ref,
    pub alpha: Ref,
    pub vertex_desc: u64,
    /// Fade-out and fade-in distances: far begin, far end, near begin, near end.
    pub distances: [u16; 4],
    pub data: Ref,
    /// Particles live in world space, not model space.
    pub world_space: bool,
    pub modifiers: Vec<Ref>,
}

/// System data.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemData {
    /// The maximum number of particles.
    pub max: u16,
    /// Texture frames: offset and size (u, du, v, dv, as in the file).
    pub frames: Vec<[f32; 4]>,
    pub aspect: f32,
    pub aspect_flags: u16,
    pub speed_to_aspect: [f32; 3],
    /// Strips: maximum number of points, start and end width.
    pub strip: Option<(u16, f32, f32)>,
    /// Mesh particles: how many of each generation are made beforehand, and the node with the mesh.
    pub meshes: Option<(Vec<i32>, Ref)>,
}

/// Where particles are emitted from.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Box { object: Ref, size: [f32; 3] },
    Cylinder { object: Ref, radius: f32, height: f32 },
    Sphere { object: Ref, radius: f32 },
    Mesh { meshes: Vec<Ref>, velocity: u32, emission: u32, axis: [f32; 3] },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    /// Value and variation.
    pub speed: [f32; 2],
    pub declination: [f32; 2],
    pub planar: [f32; 2],
    pub color: [f32; 4],
    pub radius: [f32; 2],
    pub life: [f32; 2],
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Emit(Emitter),
    AgeDeath { spawn_on_death: bool, spawn: Ref },
    Position,
    BoundUpdate { skip: u16 },
    Rotation { speed: [f32; 2], angle: [f32; 2], random_sign: bool, random_axis: bool, axis: [f32; 3] },
    /// Kind: 0 is planar, 1 towards a point.
    Gravity { object: Ref, axis: [f32; 3], decay: f32, strength: f32, force: u32, turbulence: [f32; 2], world_aligned: bool },
    Drag { object: Ref, axis: [f32; 3], percent: f32, range: f32, falloff: f32 },
    Bomb { object: Ref, axis: [f32; 3], decay: f32, delta: f32, decay_type: u32, symmetry: u32 },
    Spawn { generations: u16, percent: f32, count: [u16; 2], variation: [f32; 2], life: [f32; 2] },
    /// Fade-in, fade-out, color boundaries 1 and 2, and three colors.
    Color { fade: [f32; 2], bounds: [f32; 4], colors: [[f32; 4]; 3] },
    SubTex { values: [f32; 7] },
    Scale(Vec<f32>),
    Lod([f32; 4]),
    InheritVelocity { object: Ref, chance: f32, multiplier: f32, variation: f32 },
    Wind(f32),
    RecycleBound { offset: [f32; 3], extent: [f32; 3], object: Ref },
    StripUpdate { delta: f32 },
    HavokUpdate { nodes: Vec<Ref>, modifier: Ref },
    Colliders(Ref),
}

/// A system modifier; execution order is [`order`](Modifier::order).
#[derive(Clone, Debug, PartialEq)]
pub struct Modifier {
    pub name: Ref,
    pub order: u32,
    /// The system it belongs to.
    pub target: Ref,
    pub active: bool,
    pub action: Action,
}

/// Particle collision.
#[derive(Clone, Debug, PartialEq)]
pub struct Collider {
    pub bounce: f32,
    pub spawn: bool,
    pub die: bool,
    pub spawn_modifier: Ref,
    pub manager: Ref,
    pub next: Ref,
    pub object: Ref,
    /// Plane: width, height, axes; `None` means a sphere.
    pub plane: Option<([f32; 2], [f32; 3], [f32; 3])>,
    pub radius: f32,
}

/// Sky shader.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyShader {
    pub flags: [u32; 2],
    pub uv: [f32; 4],
    pub texture: Vec<u8>,
    /// 0 texture, 1 sun, 2 sky, 3 clouds, 5 stars, 7 moon with a mask.
    pub kind: u32,
}

/// Water shader.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterShader {
    pub flags: [u32; 2],
    pub uv: [f32; 4],
    pub water_flags: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    System(System),
    Data(SystemData),
    Modifier(Modifier),
    Collider(Collider),
    Sky(SkyShader),
    Water(WaterShader),
}

fn fs<const N: usize>(r: &mut R) -> Result<[f32; N]> {
    let mut a = [0.0; N];
    for x in &mut a {
        *x = r.f32()?;
    }
    Ok(a)
}

/// Name, extra data, controller.
fn net(r: &mut R) -> Result<(Ref, Ref)> {
    let name = r.i32()?;
    r.refs()?;
    Ok((name, r.i32()?))
}

fn system(r: &mut R) -> Result<System> {
    let (name, controller) = net(r)?;
    let flags = r.u32()?;
    let translation = fs(r)?;
    let rotation = [fs(r)?, fs(r)?, fs(r)?];
    let scale = r.f32()?;
    r.i32()?;
    Ok(System {
        name,
        controller,
        flags,
        transform: Transform { translation, rotation, scale },
        bound: fs(r)?,
        skin: r.i32()?,
        shader: r.i32()?,
        alpha: r.i32()?,
        vertex_desc: u64::from(r.u32()?) | u64::from(r.u32()?) << 32,
        distances: [r.u16()?, r.u16()?, r.u16()?, r.u16()?],
        data: r.i32()?,
        world_space: r.u8()? != 0,
        modifiers: r.refs()?,
    })
}

fn data(r: &mut R, ty: &str) -> Result<SystemData> {
    r.take(4)?;
    let max = r.u16()?;
    // Storage flags, vertices, vectors, material CRC, normals, sphere, colors, consistency, extra data.
    r.take(33)?;
    // Radii, live count, sizes, rotations, angles, axes, frame indices: the file has no arrays.
    r.take(8)?;
    let n = r.count(16)?;
    let frames = (0..n).map(|_| fs(r)).collect::<Result<_>>()?;
    let mut d = SystemData {
        max,
        frames,
        aspect: r.f32()?,
        aspect_flags: r.u16()?,
        speed_to_aspect: fs(r)?,
        strip: None,
        meshes: None,
    };
    r.u8()?;
    match ty {
        "BSStripPSysData" => {
            d.strip = Some((r.u16()?, r.f32()?, r.f32()?));
            r.u8()?;
        }
        "NiMeshPSysData" => {
            r.take(5)?;
            d.meshes = Some((r.refs()?, r.i32()?));
        }
        _ => {}
    }
    Ok(d)
}

fn emitter(r: &mut R, ty: &str) -> Result<Emitter> {
    Ok(Emitter {
        speed: fs(r)?,
        declination: fs(r)?,
        planar: fs(r)?,
        color: fs(r)?,
        radius: fs(r)?,
        life: fs(r)?,
        shape: match ty {
            "NiPSysBoxEmitter" => Shape::Box { object: r.i32()?, size: fs(r)? },
            "NiPSysCylinderEmitter" => Shape::Cylinder { object: r.i32()?, radius: r.f32()?, height: r.f32()? },
            "NiPSysSphereEmitter" => Shape::Sphere { object: r.i32()?, radius: r.f32()? },
            _ => Shape::Mesh { meshes: r.refs()?, velocity: r.u32()?, emission: r.u32()?, axis: fs(r)? },
        },
    })
}

fn action(r: &mut R, ty: &str) -> Result<Option<Action>> {
    Ok(Some(match ty {
        "NiPSysBoxEmitter" | "NiPSysCylinderEmitter" | "NiPSysSphereEmitter" | "NiPSysMeshEmitter" => {
            Action::Emit(emitter(r, ty)?)
        }
        "NiPSysAgeDeathModifier" => Action::AgeDeath { spawn_on_death: r.u8()? != 0, spawn: r.i32()? },
        "NiPSysPositionModifier" => Action::Position,
        "NiPSysBoundUpdateModifier" => Action::BoundUpdate { skip: r.u16()? },
        "NiPSysRotationModifier" => Action::Rotation {
            speed: fs(r)?,
            angle: fs(r)?,
            random_sign: r.u8()? != 0,
            random_axis: r.u8()? != 0,
            axis: fs(r)?,
        },
        "NiPSysGravityModifier" => Action::Gravity {
            object: r.i32()?,
            axis: fs(r)?,
            decay: r.f32()?,
            strength: r.f32()?,
            force: r.u32()?,
            turbulence: fs(r)?,
            world_aligned: r.u8()? != 0,
        },
        "NiPSysDragModifier" => {
            Action::Drag { object: r.i32()?, axis: fs(r)?, percent: r.f32()?, range: r.f32()?, falloff: r.f32()? }
        }
        "NiPSysBombModifier" => Action::Bomb {
            object: r.i32()?,
            axis: fs(r)?,
            decay: r.f32()?,
            delta: r.f32()?,
            decay_type: r.u32()?,
            symmetry: r.u32()?,
        },
        "NiPSysSpawnModifier" => Action::Spawn {
            generations: r.u16()?,
            percent: r.f32()?,
            count: [r.u16()?, r.u16()?],
            variation: fs(r)?,
            life: fs(r)?,
        },
        "BSPSysSimpleColorModifier" => Action::Color { fade: fs(r)?, bounds: fs(r)?, colors: [fs(r)?, fs(r)?, fs(r)?] },
        "BSPSysSubTexModifier" => Action::SubTex { values: fs(r)? },
        "BSPSysScaleModifier" => {
            let n = r.count(4)?;
            Action::Scale((0..n).map(|_| r.f32()).collect::<Result<_>>()?)
        }
        "BSPSysLODModifier" => Action::Lod(fs(r)?),
        "BSPSysInheritVelocityModifier" => {
            Action::InheritVelocity { object: r.i32()?, chance: r.f32()?, multiplier: r.f32()?, variation: r.f32()? }
        }
        "BSWindModifier" => Action::Wind(r.f32()?),
        "BSPSysRecycleBoundModifier" => Action::RecycleBound { offset: fs(r)?, extent: fs(r)?, object: r.i32()? },
        "BSPSysStripUpdateModifier" => Action::StripUpdate { delta: r.f32()? },
        "BSPSysHavokUpdateModifier" => Action::HavokUpdate { nodes: r.refs()?, modifier: r.i32()? },
        "NiPSysColliderManager" => Action::Colliders(r.i32()?),
        _ => return Ok(None),
    }))
}

/// Parse a particle, sky or water block; `None` means another type.
pub fn effect(b: &Block) -> Result<Option<Effect>> {
    let mut r = R { b, p: 0 };
    let ty = &b.type_name[..];
    let e = match ty {
        "NiParticleSystem" | "BSStripParticleSystem" | "NiMeshParticleSystem" => Effect::System(system(&mut r)?),
        "NiPSysData" | "BSStripPSysData" | "NiMeshPSysData" => Effect::Data(data(&mut r, ty)?),
        "BSSkyShaderProperty" => {
            net(&mut r)?;
            let flags = [r.u32()?, r.u32()?];
            let uv = fs(&mut r)?;
            let n = r.count(1)?;
            Effect::Sky(SkyShader { flags, uv, texture: r.take(n)?.to_vec(), kind: r.u32()? })
        }
        "BSWaterShaderProperty" => {
            net(&mut r)?;
            Effect::Water(WaterShader { flags: [r.u32()?, r.u32()?], uv: fs(&mut r)?, water_flags: r.u32()? })
        }
        "NiPSysPlanarCollider" | "NiPSysSphericalCollider" => {
            let mut c = Collider {
                bounce: r.f32()?,
                spawn: r.u8()? != 0,
                die: r.u8()? != 0,
                spawn_modifier: r.i32()?,
                manager: r.i32()?,
                next: r.i32()?,
                object: r.i32()?,
                plane: None,
                radius: 0.0,
            };
            match ty {
                "NiPSysPlanarCollider" => c.plane = Some((fs(&mut r)?, fs(&mut r)?, fs(&mut r)?)),
                _ => c.radius = r.f32()?,
            }
            Effect::Collider(c)
        }
        _ if ty.starts_with("NiPSys") || ty.starts_with("BSPSys") || ty == "BSWindModifier" => {
            // Particle controllers are not modifiers.
            if ty.contains("Ctlr") {
                return Ok(None);
            }
            let (name, order, target, active) = (r.i32()?, r.u32()?, r.i32()?, r.u8()? != 0);
            let Some(action) = action(&mut r, ty)? else { return Ok(None) };
            Effect::Modifier(Modifier { name, order, target, active, action })
        }
        _ => return Ok(None),
    };
    r.end()?;
    Ok(Some(e))
}

/// A particle system in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub block: usize,
    pub system: System,
    /// Transform into model space.
    pub world: Transform,
    pub hidden: bool,
    pub data: Option<SystemData>,
    /// Modifiers in execution order.
    pub modifiers: Vec<Modifier>,
}

/// All particle systems of the node tree.
pub fn systems(nif: &Nif) -> Result<Vec<Placed>> {
    let block = |r: Ref| usize::try_from(r).ok().and_then(|i| nif.blocks.get(i));
    let mut seen = vec![false; nif.blocks.len()];
    let mut stack: Vec<(Ref, Transform, bool)> = nif.roots.iter().map(|r| (*r, Transform::IDENTITY, false)).collect();
    let mut out = Vec::new();
    while let Some((r, parent, hidden)) = stack.pop() {
        let Some(i) = usize::try_from(r).ok().filter(|i| *i < seen.len()) else { continue };
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        if let Some(Effect::System(s)) = effect(&nif.blocks[i])? {
            let data = match block(s.data).map(effect).transpose()?.flatten() {
                Some(Effect::Data(d)) => Some(d),
                _ => None,
            };
            let mut modifiers = Vec::new();
            for m in &s.modifiers {
                if let Some(Effect::Modifier(m)) = block(*m).map(effect).transpose()?.flatten() {
                    modifiers.push(m);
                }
            }
            modifiers.sort_by_key(|m| m.order);
            out.push(Placed {
                block: i,
                world: parent.then(&s.transform),
                hidden: hidden || s.flags & 1 != 0,
                system: s,
                data,
                modifiers,
            });
        } else if let Some(Parsed::Node(n)) = parse_block(&nif.blocks[i], nif.header.bs_version)? {
            let world = parent.then(&n.av.transform);
            let hidden = hidden || n.av.hidden();
            // Stack: children in file order.
            stack.extend(n.children.into_iter().rev().map(|c| (c, world, hidden)));
        }
    }
    Ok(out)
}
