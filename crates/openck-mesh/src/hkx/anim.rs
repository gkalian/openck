//! Animation: transform tracks over time.

use crate::hkx::spline::{Block, Layout};
use crate::hkx::{Error, Result, View};
use openck_lang::pick;

/// Translation, rotation (x, y, z, w), scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub pos: [f32; 3],
    pub rot: [f32; 4],
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Transform {
        Transform { pos: [0.0; 3], rot: [0.0, 0.0, 0.0, 1.0], scale: [1.0; 3] }
    }
}

impl Transform {
    /// `self`, then `o` inside it.
    pub fn mul(&self, o: &Transform) -> Transform {
        let p = turn(self.rot, std::array::from_fn(|i| o.pos[i] * self.scale[i]));
        Transform {
            pos: std::array::from_fn(|i| self.pos[i] + p[i]),
            rot: product(self.rot, o.rot),
            scale: std::array::from_fn(|i| self.scale[i] * o.scale[i]),
        }
    }
}

fn product(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

/// Rotate a point.
pub fn turn(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let c = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let u = [q[0], q[1], q[2]];
    let t = c(u, v).map(|x| 2.0 * x);
    let w = c(u, t);
    std::array::from_fn(|i| v[i] + q[3] * t[i] + w[i])
}

/// An animation event: time and text (`FootLeft`, `weaponSwing`…).
#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub time: f32,
    pub text: String,
}

/// `hkaSplineCompressedAnimation`.
#[derive(Clone, Debug)]
pub struct Animation {
    pub duration: f32,
    pub tracks: usize,
    pub float_tracks: usize,
    pub frames: usize,
    pub frame_duration: f32,
    block_duration: f32,
    frames_per_block: usize,
    blocks: Vec<Block>,
    /// Track names (often empty) and their events.
    pub annotations: Vec<(String, Vec<Annotation>)>,
    /// Where the animation carries the actor and how it turns it, by frames; nearly all of the game's have none here.
    pub movement: Vec<[f32; 4]>,
}

/// There are never more tracks, frames and blocks: a broken file must not take up memory.
const MANY: usize = 1 << 20;

/// `hkaDefaultAnimatedReferenceFrame`.
fn movement(v: &View) -> Result<Vec<[f32; 4]>> {
    let Some(m) = v.ptr(32) else { return Ok(Vec::new()) };
    let (p, n) = m.array(56, 16)?;
    (0..n.min(MANY)).map(|i| Ok([p.f32(16 * i)?, p.f32(16 * i + 4)?, p.f32(16 * i + 8)?, p.f32(16 * i + 12)?])).collect()
}

impl Animation {
    pub(crate) fn read(v: View) -> Result<Animation> {
        let n = |off: usize| v.u32(off).map(|x| x as usize);
        let (tracks, float_tracks, frames, count) = (n(24)?, n(28)?, n(56)?, n(60)?);
        if [tracks, float_tracks, frames, count].iter().any(|x| *x > MANY) {
            return Err(Error::Animation(pick("the numbers are too large", "числа слишком велики")));
        }
        let (list, k) = v.array(40, 24)?;
        let mut annotations = Vec::with_capacity(k);
        for i in 0..k {
            let t = list.step(24 * i);
            let (a, m) = t.array(8, 16)?;
            let one = |j: usize| -> Result<Annotation> { Ok(Annotation { time: a.f32(16 * j)?, text: a.text(16 * j + 8)? }) };
            annotations.push((t.text(0)?, (0..m).map(one).collect::<Result<_>>()?));
        }
        let (off, m) = v.array(88, 4)?;
        let (data, len) = v.array(152, 1)?;
        let data = if len == 0 { &[][..] } else { data.bytes(0, len)? };
        if m != count {
            return Err(Error::Animation(pick("the number of block offsets is not the number of blocks",
                "смещений блоков не столько, сколько блоков")));
        }
        let (floats, fm) = v.array(104, 4)?;
        let layout = Layout { tracks, floats: float_tracks, mask: n(68)? };
        let mut blocks = Vec::with_capacity(count.min(m));
        for i in 0..m {
            let from = off.u32(4 * i)? as usize;
            let to = if i + 1 < m { off.u32(4 * i + 4)? as usize } else { len };
            let part = data.get(from..to).ok_or(Error::Animation(pick("a block outside the data", "блок вне данных")))?;
            let float_at = if i < fm { floats.u32(4 * i)? as usize } else { part.len() };
            blocks.push(Block::read(part, &layout, float_at)?);
        }
        let a = Animation { duration: v.f32(20)?, tracks, float_tracks, frames, frame_duration: v.f32(80)?, block_duration: v.f32(72)?, frames_per_block: n(64)?, blocks, annotations, movement: movement(&v)? };
        if !(a.duration.is_finite() && a.frame_duration.is_finite() && a.block_duration.is_finite()) || a.frames == 0 || a.frames_per_block < 2 {
            return Err(Error::Animation(pick("time or frames", "время или кадры")));
        }
        Ok(a)
    }

    /// The block and the place in it (in frames) for a time.
    fn place(&self, time: f32) -> (usize, f32) {
        let frame = match self.frame_duration > 0.0 {
            true => (time / self.frame_duration).clamp(0.0, (self.frames - 1) as f32),
            false => 0.0,
        };
        let step = self.frames_per_block - 1;
        let b = (frame as usize / step).min(self.blocks.len().saturating_sub(1));
        (b, frame - (b * step) as f32)
    }

    /// The pose of all tracks at a point in time.
    pub fn sample(&self, time: f32) -> Vec<Transform> {
        let (b, f) = self.place(time);
        self.blocks.get(b).map_or_else(Vec::new, |b| b.sample(f))
    }

    /// How far the actor has gone by a point in time, and its turn in radians.
    pub fn moved(&self, time: f32) -> [f32; 4] {
        let (Some(last), true) = (self.movement.last(), self.duration > 0.0) else { return [0.0; 4] };
        let at = (time / self.duration).clamp(0.0, 1.0) * (self.movement.len() - 1) as f32;
        let (a, b) = (self.movement[at as usize], self.movement.get(at as usize + 1).unwrap_or(last));
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * at.fract())
    }

    pub fn sample_floats(&self, time: f32) -> Vec<f32> {
        let (b, f) = self.place(time);
        self.blocks.get(b).map_or_else(Vec::new, |b| b.sample_floats(f))
    }

    /// How many block bytes were not read (0 means fully parsed).
    pub fn unread(&self) -> usize {
        self.blocks.iter().map(|b| b.unread).sum()
    }

    pub fn blocks(&self) -> usize {
        self.blocks.len()
    }
}
