//! Animation inside NIF: controllers, interpolators, keys, sequences, docs/formats/nif.md#анимация. Layouts are
//! per nif.xml (knowledge), checked on all game models: blocks are parsed to the last byte.

use crate::nif::blocks::Ref;
use crate::nif::collision::R;
use crate::nif::{Block, Nif, Result};

/// Curve kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    Linear,
    /// Hermite: a key has tangents.
    Quadratic,
    /// Tension, bias, continuity.
    Tbc,
    /// A step.
    Step,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key<const N: usize> {
    pub time: f32,
    pub value: [f32; N],
    /// Forward and backward tangents (for [`Curve::Quadratic`]) or tension, bias, continuity.
    pub forward: [f32; N],
    pub backward: [f32; N],
    pub tbc: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keys<const N: usize> {
    pub curve: Curve,
    pub keys: Vec<Key<N>>,
}

impl<const N: usize> Keys<N> {
    /// The value at a point in time; before the first and after the last key, the edge ones. No keys means `None`.
    pub fn at(&self, time: f32) -> Option<[f32; N]> {
        let k = &self.keys;
        let first = k.first()?;
        // NaN and a time before the start give the first key.
        if time.is_nan() || time <= first.time {
            return Some(first.value);
        }
        // In a broken file keys come in any order: the index must not be below 1.
        let i = k.partition_point(|x| x.time <= time).max(1);
        if i >= k.len() {
            return k.last().map(|x| x.value);
        }
        let (a, b) = (&k[i - 1], &k[i]);
        let len = b.time - a.time;
        let t = if len > 0.0 { (time - a.time) / len } else { 0.0 };
        let v = match self.curve {
            Curve::Step => a.value,
            Curve::Linear => std::array::from_fn(|n| a.value[n] + (b.value[n] - a.value[n]) * t),
            Curve::Quadratic => hermite(a.value, b.value, a.forward, b.backward, t),
            Curve::Tbc => {
                let out = self.tangent(i - 1, true);
                hermite(a.value, b.value, out, self.tangent(i, false), t)
            }
        };
        // Tangents in a few game models are NaN: keep the previous key.
        Some(if v.iter().all(|x| x.is_finite()) { v } else { a.value })
    }

    /// The value of the last key passed, whatever the curve is.
    fn held(&self, time: f32) -> Option<[f32; N]> {
        let i = self.keys.partition_point(|x| x.time <= time);
        self.keys.get(i.saturating_sub(1)).map(|k| k.value)
    }

    /// Kochanek–Bartels tangent.
    fn tangent(&self, i: usize, out: bool) -> [f32; N] {
        let k = &self.keys;
        let (p, c, n) = (&k[i.saturating_sub(1)], &k[i], &k[(i + 1).min(k.len() - 1)]);
        let [t, b, s] = c.tbc;
        let s = if out { s } else { -s };
        std::array::from_fn(|j| {
            (1.0 - t) * (1.0 + b) * (1.0 + s) / 2.0 * (c.value[j] - p.value[j]) + (1.0 - t) * (1.0 - b) * (1.0 - s) / 2.0 * (n.value[j] - c.value[j])
        })
    }
}

fn hermite<const N: usize>(a: [f32; N], b: [f32; N], out: [f32; N], into: [f32; N], t: f32) -> [f32; N] {
    let (t2, t3) = (t * t, t * t * t);
    let w = [2.0 * t3 - 3.0 * t2 + 1.0, t3 - 2.0 * t2 + t, t3 - t2, -2.0 * t3 + 3.0 * t2];
    std::array::from_fn(|n| a[n] * w[0] + out[n] * w[1] + into[n] * w[2] + b[n] * w[3])
}

/// Rotation keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Rotation {
    None,
    /// Quaternions w, x, y, z.
    Quat(Keys<4>),
    /// Angles around X, Y, Z, in radians.
    Euler([Keys<1>; 3]),
}

impl Rotation {
    /// Rotation w, x, y, z.
    pub fn at(&self, time: f32) -> Option<[f32; 4]> {
        match self {
            Rotation::None => None,
            Rotation::Quat(k) => {
                let i = k.keys.partition_point(|x| x.time <= time);
                let (a, b) = (k.keys.get(i.saturating_sub(1))?, k.keys.get(i));
                let Some(b) = b.filter(|_| i > 0) else { return Some(a.value) };
                let len = b.time - a.time;
                let t = if len > 0.0 && k.curve != Curve::Step { (time - a.time) / len } else { 0.0 };
                Some(slerp(a.value, b.value, t))
            }
            Rotation::Euler(k) => {
                let [x, y, z]: [f32; 3] = std::array::from_fn(|i| k[i].at(time).map_or(0.0, |v| v[0]) / 2.0);
                let half = |a: f32, i: usize| {
                    let mut q = [a.cos(), 0.0, 0.0, 0.0];
                    q[i] = a.sin();
                    q
                };
                // Gamebryo order: X, then Y, then Z.
                Some(product(half(z, 3), product(half(y, 2), half(x, 1))))
            }
        }
    }
}

fn product(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

fn slerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let (b, dot) = if dot < 0.0 { (b.map(|x| -x), -dot) } else { (b, dot) };
    let (p, q) = match dot < 0.9995 {
        true => {
            let w = dot.acos();
            (((1.0 - t) * w).sin() / w.sin(), (t * w).sin() / w.sin())
        }
        false => (1.0 - t, t),
    };
    let v: [f32; 4] = std::array::from_fn(|i| a[i] * p + b[i] * q);
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 { v.map(|x| x / n) } else { [1.0, 0.0, 0.0, 0.0] }
}

/// A block with keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Float(Keys<1>),
    /// The value is 0 or 1 (and other byte values).
    Bool(Keys<1>),
    Pos(Keys<3>),
    Transform { rotation: Rotation, translation: Keys<3>, scale: Keys<1> },
}

/// The "none" value: an interpolator with keys has it.
pub const NO_VALUE: f32 = -f32::MAX;

/// Interpolator: a constant value and keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Interpolator {
    Float { value: f32, data: Ref },
    /// `timeline`: values are not blended but switched by time.
    Bool { value: u8, data: Ref, timeline: bool },
    Point { value: [f32; 3], data: Ref },
    Transform { translation: [f32; 3], rotation: [f32; 4], scale: f32, data: Ref },
    Path { flags: u16, bank_direction: i32, max_bank: f32, smoothing: f32, axis: u16, path: Ref, percent: Ref },
    LookAt { flags: u16, target: Ref, name: Ref, translation: [f32; 3], rotation: [f32; 4], scale: f32, interpolators: [Ref; 3] },
    /// Sequence blending: there are no keys, `NiControllerManager` provides the value.
    Blend,
}

/// What a controller controls beyond the common part.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A node transform.
    Transform,
    /// Node visibility.
    Visibility,
    /// Transforms of several nodes (the manager provides the values).
    Multi(Vec<Ref>),
    /// A shader number or color: the variable index.
    Shader { effect: bool, color: bool, variable: u32 },
    AlphaTest,
    /// A lagging bone: linear speed, angular speed, limit.
    Lag([f32; 3]),
    Fov,
    /// An extra data number: the name.
    ExtraData(Ref),
    /// A particle modifier (name) and controller kind; an emitter also has a visibility interpolator.
    Particles { modifier: Ref, visibility: Option<Ref> },
    /// Particle system progress and its restart.
    ParticleTime,
    Lightning(Box<Lightning>),
    Manager { cumulative: bool, sequences: Vec<Ref>, palette: Ref },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Controller {
    pub next: Ref,
    pub flags: u16,
    pub frequency: f32,
    pub phase: f32,
    pub start: f32,
    pub stop: f32,
    pub target: Ref,
    pub interpolator: Ref,
    pub what: Target,
}

/// Lightning made on the spot, [`bolt`](crate::nif::bolt).
#[derive(Clone, Debug, PartialEq)]
pub struct Lightning {
    /// When it is made, when it is bent anew, then those of the seven numbers that follow, `child_width` aside.
    pub interpolators: [Ref; 9],
    /// A line has two to this power pieces.
    pub halves: u16,
    /// How many lines branch off, and how many more or less.
    pub branches: u16,
    pub branches_more: u16,
    pub length: f32,
    pub length_more: f32,
    pub width: f32,
    /// How wide a branch is against its parent.
    pub child_width: f32,
    /// How far it goes aside.
    pub arc: f32,
    pub fade_main: bool,
    pub fade_children: bool,
    /// Between two bends the bolt goes wider with the arc.
    pub animate_arc: bool,
    pub shader: Ref,
}

impl Controller {
    pub fn active(&self) -> bool {
        self.flags & 8 != 0
    }

    /// Key time for game time: frequency, phase, cycle (bits 1–2: 0 is loop, 1 is back and forth, 2 is stop).
    pub fn time(&self, t: f32) -> f32 {
        cycle(t * self.frequency + self.phase, self.start, self.stop, self.flags >> 1 & 3)
    }
}

/// Time within the range.
pub fn cycle(t: f32, start: f32, stop: f32, kind: u16) -> f32 {
    let len = stop - start;
    if len.is_nan() || len <= 0.0 || !t.is_finite() {
        return start;
    }
    match kind {
        0 => start + (t - start).rem_euclid(len),
        1 => {
            let x = (t - start).rem_euclid(2.0 * len);
            start + if x > len { 2.0 * len - x } else { x }
        }
        _ => t.clamp(start, stop),
    }
}

/// What a sequence animates.
#[derive(Clone, Debug, PartialEq)]
pub struct Controlled {
    pub interpolator: Ref,
    pub controller: Ref,
    pub priority: u8,
    /// String indices of the file: node, property kind, controller kind, its id, interpolator id.
    pub node: Ref,
    pub property: Ref,
    pub kind: Ref,
    pub id: Ref,
    pub interpolator_id: Ref,
}

/// A sequence (`Open`, `Close`, `SpecialIdle`…).
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    pub name: Ref,
    pub blocks: Vec<Controlled>,
    pub weight: f32,
    pub text_keys: Ref,
    /// 0 is loop, 1 back and forth, 2 once.
    pub cycle: u32,
    pub frequency: f32,
    pub start: f32,
    pub stop: f32,
    pub manager: Ref,
    pub root: Ref,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Controller(Controller),
    Interpolator(Interpolator),
    Data(Data),
    Sequence(Sequence),
    /// Node name → block.
    Palette { scene: Ref, objects: Vec<(Vec<u8>, Ref)> },
    /// Sequence events: time and string index.
    TextKeys { name: Ref, keys: Vec<(f32, Ref)> },
}

fn keys<const N: usize>(r: &mut R, read: impl Fn(&mut R) -> Result<[f32; N]>) -> Result<Keys<N>> {
    let n = r.count(5)?;
    if n == 0 {
        return Ok(Keys { curve: Curve::Linear, keys: Vec::new() });
    }
    let curve = curve(r)?;
    Ok(Keys { curve, keys: list(r, n, curve, read)? })
}

fn curve(r: &mut R) -> Result<Curve> {
    Ok(match r.u32()? {
        1 => Curve::Linear,
        2 => Curve::Quadratic,
        3 => Curve::Tbc,
        5 => Curve::Step,
        k => return Err(crate::nif::Error::KeyKind { block: r.b.type_name.clone(), kind: k }),
    })
}

fn list<const N: usize>(r: &mut R, n: usize, curve: Curve, read: impl Fn(&mut R) -> Result<[f32; N]>) -> Result<Vec<Key<N>>> {
    (0..n)
        .map(|_| {
            let mut k = Key { time: r.f32()?, value: read(r)?, forward: [0.0; N], backward: [0.0; N], tbc: [0.0; 3] };
            match curve {
                // Quaternions have no tangents.
                Curve::Quadratic if N != 4 => (k.forward, k.backward) = (read(r)?, read(r)?),
                Curve::Tbc => k.tbc = r.v3()?,
                _ => {}
            }
            Ok(k)
        })
        .collect()
}

fn one(r: &mut R) -> Result<[f32; 1]> {
    Ok([r.f32()?])
}

/// Parse an animation block; a different block gives `None`.
pub fn part(b: &Block) -> Result<Option<Part>> {
    let mut r = R { b, p: 0 };
    let out = match &b.type_name[..] {
        "NiFloatData" => Part::Data(Data::Float(keys(&mut r, one)?)),
        "NiBoolData" => Part::Data(Data::Bool(keys(&mut r, |r| Ok([f32::from(r.u8()?)]))?)),
        "NiPosData" => Part::Data(Data::Pos(keys(&mut r, |r| r.v3())?)),
        "NiTransformData" => {
            let n = r.count(4)?;
            let rotation = match n {
                0 => Rotation::None,
                _ => match r.u32()? {
                    4 => Rotation::Euler([keys(&mut r, one)?, keys(&mut r, one)?, keys(&mut r, one)?]),
                    _ => {
                        r.p -= 4;
                        let c = curve(&mut r)?;
                        Rotation::Quat(Keys { curve: c, keys: list(&mut r, n, c, |r| r.v4())? })
                    }
                },
            };
            Part::Data(Data::Transform { rotation, translation: keys(&mut r, |r| r.v3())?, scale: keys(&mut r, one)? })
        }
        "NiFloatInterpolator" => Part::Interpolator(Interpolator::Float { value: r.f32()?, data: r.i32()? }),
        t @ ("NiBoolInterpolator" | "NiBoolTimelineInterpolator") => {
            let timeline = t == "NiBoolTimelineInterpolator";
            Part::Interpolator(Interpolator::Bool { value: r.u8()?, data: r.i32()?, timeline })
        }
        "NiPoint3Interpolator" => Part::Interpolator(Interpolator::Point { value: r.v3()?, data: r.i32()? }),
        "NiTransformInterpolator" => Part::Interpolator(Interpolator::Transform { translation: r.v3()?, rotation: r.v4()?, scale: r.f32()?, data: r.i32()? }),
        "NiPathInterpolator" => Part::Interpolator(Interpolator::Path {
            flags: r.u16()?,
            bank_direction: r.i32()?,
            max_bank: r.f32()?,
            smoothing: r.f32()?,
            axis: r.u16()?,
            path: r.i32()?,
            percent: r.i32()?,
        }),
        "NiLookAtInterpolator" => Part::Interpolator(Interpolator::LookAt {
            flags: r.u16()?,
            target: r.i32()?,
            name: r.i32()?,
            translation: r.v3()?,
            rotation: r.v4()?,
            scale: r.f32()?,
            interpolators: [r.i32()?, r.i32()?, r.i32()?],
        }),
        // Flags, size, weight threshold and value: the engine fills them itself.
        "NiBlendBoolInterpolator" => blend(&mut r, 1)?,
        "NiBlendFloatInterpolator" => blend(&mut r, 4)?,
        "NiBlendPoint3Interpolator" => blend(&mut r, 12)?,
        "NiControllerSequence" => {
            let name = r.i32()?;
            let n = r.count(29)?;
            r.u32()?;
            let block = |r: &mut R| -> Result<Controlled> {
                Ok(Controlled {
                    interpolator: r.i32()?,
                    controller: r.i32()?,
                    priority: r.u8()?,
                    node: r.i32()?,
                    property: r.i32()?,
                    kind: r.i32()?,
                    id: r.i32()?,
                    interpolator_id: r.i32()?,
                })
            };
            let blocks = (0..n).map(|_| block(&mut r)).collect::<Result<_>>()?;
            let s = Sequence {
                name,
                blocks,
                weight: r.f32()?,
                text_keys: r.i32()?,
                cycle: r.u32()?,
                frequency: r.f32()?,
                start: r.f32()?,
                stop: r.f32()?,
                manager: r.i32()?,
                root: r.i32()?,
            };
            let notes = r.u16()?;
            (0..notes).try_for_each(|_| r.i32().map(drop))?;
            Part::Sequence(s)
        }
        "NiDefaultAVObjectPalette" => {
            let scene = r.i32()?;
            let n = r.count(8)?;
            let item = |r: &mut R| -> Result<(Vec<u8>, Ref)> {
                let len = r.count(1)?;
                Ok((r.take(len)?.to_vec(), r.i32()?))
            };
            Part::Palette { scene, objects: (0..n).map(|_| item(&mut r)).collect::<Result<_>>()? }
        }
        "NiTextKeyExtraData" => {
            let name = r.i32()?;
            let n = r.count(8)?;
            Part::TextKeys { name, keys: (0..n).map(|_| Ok((r.f32()?, r.i32()?))).collect::<Result<_>>()? }
        }
        t => match controller(t, &mut r)? {
            Some(c) => Part::Controller(c),
            None => return Ok(None),
        },
    };
    r.end()?;
    Ok(Some(out))
}

fn blend(r: &mut R, value: usize) -> Result<Part> {
    r.take(6 + value)?;
    Ok(Part::Interpolator(Interpolator::Blend))
}

fn controller(t: &str, r: &mut R) -> Result<Option<Controller>> {
    let shader = t.strip_prefix("BSEffectShaderProperty").map(|x| (true, x)).or(t.strip_prefix("BSLightingShaderProperty").map(|x| (false, x)));
    let shader = match shader {
        Some((effect, "FloatController")) => Some((effect, false)),
        Some((effect, "ColorController")) => Some((effect, true)),
        _ => None,
    };
    let known = ["BSProceduralLightningController", "NiTransformController", "NiVisController", "NiMultiTargetTransformController", "BSNiAlphaPropertyTestRefController", "BSLagBoneController", "BSFrustumFOVController", "NiFloatExtraDataController", "NiControllerManager"];
    let particles = (t.starts_with("NiPSys") || t == "BSPSysMultiTargetEmitterCtlr") && (t.ends_with("Ctlr") || t.ends_with("Controller"));
    if shader.is_none() && !known.contains(&t) && !particles {
        return Ok(None);
    }
    let mut c = Controller {
        next: r.i32()?,
        flags: r.u16()?,
        frequency: r.f32()?,
        phase: r.f32()?,
        start: r.f32()?,
        stop: r.f32()?,
        target: r.i32()?,
        interpolator: -1,
        what: Target::ParticleTime,
    };
    match t {
        "NiMultiTargetTransformController" => {
            let n = r.u16()?;
            c.what = Target::Multi((0..n).map(|_| r.i32()).collect::<Result<_>>()?);
            return Ok(Some(c));
        }
        "NiControllerManager" => {
            c.what = Target::Manager { cumulative: r.u8()? != 0, sequences: r.refs()?, palette: r.i32()? };
            return Ok(Some(c));
        }
        "BSLagBoneController" => {
            c.what = Target::Lag(r.v3()?);
            return Ok(Some(c));
        }
        "NiPSysUpdateCtlr" | "NiPSysResetOnLoopCtlr" => return Ok(Some(c)),
        _ => {}
    }
    c.interpolator = r.i32()?;
    c.what = match (t, shader) {
        (_, Some((effect, color))) => Target::Shader { effect, color, variable: r.u32()? },
        ("NiTransformController", _) => Target::Transform,
        ("NiVisController", _) => Target::Visibility,
        ("BSProceduralLightningController", _) => {
            let mut interpolators = [c.interpolator; 9];
            for i in &mut interpolators[1..] {
                *i = r.i32()?;
            }
            Target::Lightning(Box::new(Lightning {
                interpolators,
                halves: r.u16()?,
                branches: r.u16()?,
                branches_more: r.u16()?,
                length: r.f32()?,
                length_more: r.f32()?,
                width: r.f32()?,
                child_width: r.f32()?,
                arc: r.f32()?,
                fade_main: r.u8()? != 0,
                fade_children: r.u8()? != 0,
                animate_arc: r.u8()? != 0,
                shader: r.i32()?,
            }))
        }
        ("BSNiAlphaPropertyTestRefController", _) => Target::AlphaTest,
        ("BSFrustumFOVController", _) => Target::Fov,
        ("NiFloatExtraDataController", _) => Target::ExtraData(r.i32()?),
        ("NiPSysEmitterCtlr", _) => Target::Particles { modifier: r.i32()?, visibility: Some(r.i32()?) },
        ("BSPSysMultiTargetEmitterCtlr", _) => {
            let what = Target::Particles { modifier: r.i32()?, visibility: Some(r.i32()?) };
            // The largest number of emitters and the shared particle system.
            r.u16()?;
            r.i32()?;
            what
        }
        _ => Target::Particles { modifier: r.i32()?, visibility: None },
    };
    Ok(Some(c))
}

/// An interpolator value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Float(f32),
    Bool(bool),
    Point([f32; 3]),
    /// Translation, rotation w, x, y, z, scale; `None` means the interpolator does not touch this part.
    Transform { translation: Option<[f32; 3]>, rotation: Option<[f32; 4]>, scale: Option<f32> },
}

/// An interpolator with its keys, read once to be asked many times.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    of: Interpolator,
    keys: Option<Data>,
    /// Of a path: how far along it.
    percent: Option<Keys<1>>,
    /// Of a path that goes at an even speed: the length and the key time by small steps.
    lengths: Vec<[f32; 2]>,
}

/// The value of interpolator `i` at a key time. `None` means no value, the kind is not computed or the block is broken.
pub fn sample(nif: &Nif, i: Ref, time: f32) -> Option<Value> {
    Channel::read(nif, i)?.at(time)
}

/// A path is measured in this many pieces between two keys.
const PIECES: usize = 16;

/// The bits of a path (from the CK's code): the node leans where the path bends, an even speed along it, the node looks
/// along it, or back. 0x8 leans it by the bend yet: no path of the game with it has an angle to lean by.
const LEAN: u16 = 0x4;
const EVEN: u16 = 0x10;
const FOLLOW: u16 = 0x20;
const BACK: u16 = 0x40;

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (n > 1e-6).then(|| v.map(|x| x / n))
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The side of a node that looks along `way` and is as upright as it can be.
fn upright(way: [f32; 3]) -> Option<[f32; 3]> {
    let up = if way[2].abs() > 0.999 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    unit(cross(up, way))
}

/// The rotation w, x, y, z whose axis `axis` looks along `way`; `side` is across it.
fn along(way: [f32; 3], side: [f32; 3], axis: u16) -> [f32; 4] {
    let (over, back) = (cross(way, side), |v: [f32; 3]| v.map(|x| -x));
    // The columns of the matrix.
    let [x, y, z] = match axis {
        0 => [way, side, over],
        1 => [back(side), way, over],
        _ => [back(over), side, way],
    };
    let (a, b, c) = (x[0], y[1], z[2]);
    let q = if a + b + c > 0.0 {
        [1.0 + a + b + c, y[2] - z[1], z[0] - x[2], x[1] - y[0]]
    } else if a >= b && a >= c {
        [y[2] - z[1], 1.0 + a - b - c, x[1] + y[0], z[0] + x[2]]
    } else if b >= c {
        [z[0] - x[2], x[1] + y[0], 1.0 + b - a - c, y[2] + z[1]]
    } else {
        [x[1] - y[0], z[0] + x[2], y[2] + z[1], 1.0 + c - a - b]
    };
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    q.map(|v| v / n)
}

/// Where the path bends to at a part 0…1 of the way from the key `i` to the next, across it.
fn bend(path: &Keys<3>, i: usize, part: f32) -> Option<[f32; 3]> {
    let (from, to) = (path.keys.get(i)?.time, path.keys.get(i + 1)?.time);
    // Three points inside the piece: over a key the curve may turn at once.
    let near = 0.01;
    let middle = part.clamp(near, 1.0 - near);
    let p = |k: f32| path.at(from + (to - from) * (middle + k));
    let (a, b, c) = (p(-near)?, p(0.0)?, p(near)?);
    let way: [f32; 3] = std::array::from_fn(|i| (c[i] - a[i]) / (2.0 * near));
    let turn: [f32; 3] = std::array::from_fn(|i| (c[i] - 2.0 * b[i] + a[i]) / (near * near));
    let dot = |a: [f32; 3], b: [f32; 3]| a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>();
    let long = dot(way, way);
    let off: [f32; 3] = std::array::from_fn(|i| turn[i] - way[i] * dot(way, turn) / long.max(1e-12));
    // The points are single numbers: what is less than this is their rounding.
    if dot(off, off).sqrt() > 0.02 * long.sqrt() {
        return unit(off);
    }
    // A straight piece.
    let [x, y, z] = unit(way)?;
    unit(if x.abs() > 1e-6 || y.abs() > 1e-6 { [y, -x, 0.0] } else { [0.0, -z, y] })
}

/// The same, passing from piece to piece over the share `smooth` of each before the key and after it.
fn bends(path: &Keys<3>, time: f32, smooth: f32) -> Option<[f32; 3]> {
    let last = path.keys.len().checked_sub(2)?;
    let i = path.keys.partition_point(|k| k.time <= time).saturating_sub(1).min(last);
    let (from, to) = (path.keys[i].time, path.keys[i + 1].time);
    let part = if to > from { ((time - from) / (to - from)).clamp(0.0, 1.0) } else { 0.0 };
    let (other, share, here, there) = if smooth.abs() > 1e-4 && part >= 1.0 - smooth && i < last {
        (i + 1, (part - 1.0 + smooth) * 0.5 / smooth, 1.0 - smooth, smooth)
    } else if smooth.abs() > 1e-4 && part <= smooth && i > 0 {
        (i - 1, (smooth - part) * 0.5 / smooth, smooth, 1.0 - smooth)
    } else {
        return bend(path, i, part);
    };
    let (a, b) = (bend(path, i, here)?, bend(path, other, there)?);
    unit(std::array::from_fn(|n| a[n] * (1.0 - share) + b[n] * share)).or(Some(a))
}

/// The lengths of a path from its start, with the key times.
fn lengths(path: &Keys<3>) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = Vec::new();
    let (mut far, mut last) = (0.0, None::<[f32; 3]>);
    for (i, k) in path.keys.iter().enumerate() {
        let to = path.keys.get(i + 1).map_or(k.time, |n| n.time);
        for n in 0..if i + 1 < path.keys.len() { PIECES } else { 1 } {
            let t = k.time + (to - k.time) * n as f32 / PIECES as f32;
            let Some(p) = path.at(t) else { continue };
            far += last.map_or(0.0, |l| l.iter().zip(&p).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt());
            last = Some(p);
            out.push([far, t]);
        }
    }
    out
}

impl Channel {
    /// The value comes from the sequences.
    pub fn blends(&self) -> bool {
        self.of == Interpolator::Blend
    }

    fn on_path(&self, flags: u16, axis: u16, smooth: f32, path: &Keys<3>, time: f32) -> Option<Value> {
        let part = self.percent.as_ref().and_then(|k| k.at(time)).map_or(0.0, |v| v[0]).clamp(0.0, 1.0);
        let (first, last) = (path.keys.first()?.time, path.keys.last()?.time);
        let when = |part: f32| {
            if flags & EVEN == 0 {
                return part;
            }
            let want = part * self.lengths.last().map_or(0.0, |l| l[0]);
            let i = self.lengths.partition_point(|l| l[0] < want);
            match (i.checked_sub(1).and_then(|i| self.lengths.get(i)), self.lengths.get(i)) {
                (Some(a), Some(b)) => a[1] + (b[1] - a[1]) * (want - a[0]) / (b[0] - a[0]).max(1e-6),
                (None, Some(b)) => b[1],
                _ => last,
            }
        };
        let t = when(part);
        let translation = path.at(t).filter(|v| v.iter().all(|x| x.is_finite()));
        let near = (last - first) * 1e-3;
        let way = (flags & FOLLOW != 0).then(|| {
            let (a, b) = (path.at((t - near).max(first))?, path.at((t + near).min(last))?);
            let way = unit(std::array::from_fn(|i| b[i] - a[i]))?;
            let side = if flags & LEAN != 0 { bends(path, t, smooth)?.map(|x| -x) } else { upright(way)? };
            let sign = if flags & BACK != 0 { -1.0 } else { 1.0 };
            Some(along(way.map(|x| x * sign), side.map(|x| x * sign), axis))
        });
        Some(Value::Transform { translation, rotation: way.flatten(), scale: None })
    }

    /// `None` for a broken block and for a kind that is not computed.
    pub fn read(nif: &Nif, i: Ref) -> Option<Channel> {
        let get = |r: Ref| usize::try_from(r).ok().and_then(|k| nif.blocks.get(k)).and_then(|b| part(b).ok()?);
        let Part::Interpolator(of) = get(i)? else { return None };
        let data = match of {
            Interpolator::Float { data, .. } | Interpolator::Bool { data, .. } | Interpolator::Point { data, .. } | Interpolator::Transform { data, .. } => data,
            Interpolator::Path { path, .. } => path,
            Interpolator::Blend => -1,
            Interpolator::LookAt { .. } => return None,
        };
        let keys = get(data).and_then(|p| if let Part::Data(d) = p { Some(d) } else { None });
        let percent = match of {
            Interpolator::Path { percent, .. } => get(percent).and_then(|p| if let Part::Data(Data::Float(k)) = p { Some(k) } else { None }),
            _ => None,
        };
        let lengths = match (&of, &keys) {
            (Interpolator::Path { flags, .. }, Some(Data::Pos(k))) if flags & EVEN != 0 => lengths(k),
            _ => Vec::new(),
        };
        Some(Channel { of, keys, percent, lengths })
    }

    /// The value at a key time.
    pub fn at(&self, time: f32) -> Option<Value> {
        let has = |v: f32| v > NO_VALUE && v.is_finite();
        match (&self.of, &self.keys) {
            (Interpolator::Float { .. }, Some(Data::Float(k))) => k.at(time).map(|v| v[0]).filter(|v| v.is_finite()).map(Value::Float),
            (Interpolator::Float { value, .. }, _) => has(*value).then_some(Value::Float(*value)),
            // The value does not change between keys.
            (Interpolator::Bool { .. }, Some(Data::Bool(k))) => k.held(time).map(|v| Value::Bool(v[0] != 0.0)),
            (Interpolator::Bool { value, .. }, _) => (*value < 2).then_some(Value::Bool(*value != 0)),
            (Interpolator::Point { .. }, Some(Data::Pos(k))) => k.at(time).filter(|v| v.iter().all(|x| x.is_finite())).map(Value::Point),
            (Interpolator::Point { value, .. }, _) => value.iter().all(|v| has(*v)).then_some(Value::Point(*value)),
            (Interpolator::Transform { translation, rotation, scale, .. }, keys) => {
                let mut v = (
                    translation.iter().all(|x| has(*x)).then_some(*translation),
                    rotation.iter().all(|x| has(*x)).then_some(*rotation),
                    has(*scale).then_some(*scale),
                );
                if let Some(Data::Transform { rotation, translation, scale }) = keys {
                    v = (translation.at(time).or(v.0), rotation.at(time).or(v.1), scale.at(time).map(|s| s[0]).or(v.2));
                }
                // NaN in keys (seven game values have it): treat the part as absent.
                Some(Value::Transform {
                    translation: v.0.filter(|x| x.iter().all(|x| x.is_finite())),
                    rotation: v.1.filter(|x| x.iter().all(|x| x.is_finite())),
                    scale: v.2.filter(|x| x.is_finite()),
                })
            }
            (Interpolator::Path { flags, axis, smoothing, .. }, Some(Data::Pos(k))) => self.on_path(*flags, *axis, *smoothing, k, time),
            _ => None,
        }
    }
}
