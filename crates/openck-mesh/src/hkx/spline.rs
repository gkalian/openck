//! A spline-compressed animation block. A track: a mask (4 bytes), then translation, rotation, scale, each a spline, a
//! constant or nothing.

use crate::hkx::anim::Transform;
use crate::hkx::{Error, Result};
use openck_lang::pick;

pub(crate) struct Layout {
    pub tracks: usize,
    pub floats: usize,
    /// Mask length including padding.
    pub mask: usize,
}

/// A B-spline: control points of `N` numbers each.
#[derive(Clone, Debug)]
struct Curve<const N: usize> {
    degree: usize,
    knots: Vec<u8>,
    points: Vec<[f32; N]>,
}

#[derive(Clone, Debug)]
enum Channel<const N: usize> {
    Still([f32; N]),
    Moving(Curve<N>),
}

impl<const N: usize> Channel<N> {
    fn at(&self, frame: f32) -> [f32; N] {
        match self {
            Channel::Still(v) => *v,
            Channel::Moving(c) => c.at(frame),
        }
    }
}

impl<const N: usize> Curve<N> {
    /// De Boor.
    fn at(&self, u: f32) -> [f32; N] {
        let n = self.points.len() - 1;
        let p = self.degree;
        let k = |i: usize| f32::from(self.knots[i]);
        // The knot interval the time falls into.
        let mut s = p;
        while s < n && u >= k(s + 1) {
            s += 1;
        }
        let mut d: Vec<[f32; N]> = (0..=p).map(|j| self.points[s + j - p]).collect();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let (a, b) = (k(j + s - p), k(j + 1 + s - r));
                let t = if b > a { (u - a) / (b - a) } else { 0.0 };
                d[j] = std::array::from_fn(|i| d[j - 1][i] * (1.0 - t) + d[j][i] * t);
            }
        }
        d[p]
    }
}

#[derive(Clone, Debug)]
struct Track {
    pos: Channel<3>,
    rot: Channel<4>,
    scale: Channel<3>,
}

#[derive(Clone, Debug)]
pub(crate) struct Block {
    tracks: Vec<Track>,
    floats: Vec<Channel<1>>,
    pub unread: usize,
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let s = self.b.get(self.at..self.at + n).ok_or(Error::Animation(pick("a block is shorter", "блок короче")))?;
        self.at += n;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn align(&mut self, n: usize) {
        self.at = self.at.next_multiple_of(n);
    }

    /// Point count minus one, degree, knots.
    fn shape(&mut self) -> Result<(usize, usize, Vec<u8>)> {
        let n = usize::from(self.u16()?);
        let p = usize::from(self.u8()?);
        if p == 0 || p > 3 || n < p {
            return Err(Error::Animation(pick("the degree of a spline", "степень сплайна")));
        }
        let knots = self.take(n + p + 2)?.to_vec();
        if knots.windows(2).any(|w| w[0] > w[1]) {
            return Err(Error::Animation(pick("the knots are out of order", "узлы не по порядку")));
        }
        Ok((n, p, knots))
    }

    /// Numbers per axis: a spline, a constant or `default`.
    fn axes<const N: usize>(&mut self, flags: u8, wide: bool, default: f32) -> Result<Channel<N>> {
        let spline = |i: usize| flags >> (4 + i) & 1 != 0;
        let fixed = |i: usize| flags >> i & 1 != 0;
        if !(0..N).any(spline) {
            let mut v = [default; N];
            for (i, v) in v.iter_mut().enumerate() {
                if fixed(i) {
                    *v = self.f32()?;
                }
            }
            return Ok(Channel::Still(v));
        }
        let (n, degree, knots) = self.shape()?;
        self.align(4);
        let mut range = [[default; 2]; N];
        for (i, r) in range.iter_mut().enumerate() {
            if spline(i) {
                *r = [self.f32()?, self.f32()?];
            } else if fixed(i) {
                *r = [self.f32()?; 2];
            }
        }
        let mut points = Vec::with_capacity(n + 1);
        for _ in 0..=n {
            let mut p = [0.0; N];
            for (i, p) in p.iter_mut().enumerate() {
                let [a, b] = range[i];
                *p = match (spline(i), wide) {
                    (false, _) => a,
                    (true, false) => a + (b - a) * f32::from(self.u8()?) / 255.0,
                    (true, true) => a + (b - a) * f32::from(self.u16()?) / 65535.0,
                };
            }
            points.push(p);
        }
        Ok(Channel::Moving(Curve { degree, knots, points }))
    }

    fn rotation(&mut self, flags: u8, kind: u8) -> Result<Channel<4>> {
        if flags & 0xF0 == 0 {
            if flags & 0x0F == 0 {
                return Ok(Channel::Still([0.0, 0.0, 0.0, 1.0]));
            }
            self.align(place(kind)?);
            return Ok(Channel::Still(self.quat(kind)?));
        }
        let (n, degree, knots) = self.shape()?;
        self.align(place(kind)?);
        let mut points: Vec<[f32; 4]> = Vec::with_capacity(n + 1);
        for _ in 0..=n {
            points.push(self.quat(kind)?);
        }
        Ok(Channel::Moving(Curve { degree, knots, points }))
    }

    fn quat(&mut self, kind: u8) -> Result<[f32; 4]> {
        Ok(match kind {
            // 12 bits for each of three numbers, 2 bits for which one is omitted, a sign bit.
            1 => {
                let b = self.take(5)?;
                let v = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], 0, 0, 0]);
                let part = |k: u64| ((v >> (12 * k) & 0xFFF) as f32 - 2047.0) * (std::f32::consts::FRAC_1_SQRT_2 / 2047.0);
                restore([part(0), part(1), part(2)], (v >> 36 & 3) as usize, v >> 38 & 1 != 0)
            }
            // 15 bits each, the top bits are the omitted one and the sign.
            2 => {
                let v = [self.u16()?, self.u16()?, self.u16()?];
                let part = |x: u16| (f32::from(x & 0x7FFF) - 16383.0) * (std::f32::consts::FRAC_1_SQRT_2 / 16383.0);
                restore(v.map(part), usize::from((v[1] >> 14 & 2) | (v[0] >> 15 & 1)), v[2] >> 15 != 0)
            }
            5 => [self.f32()?, self.f32()?, self.f32()?, self.f32()?],
            _ => return Err(Error::Animation(pick("the kind of rotation compression", "вид сжатия поворота"))),
        })
    }
}

/// Rotation alignment.
fn place(kind: u8) -> Result<usize> {
    match kind {
        1 => Ok(1),
        2 => Ok(2),
        5 => Ok(4),
        _ => Err(Error::Animation(pick("the kind of rotation compression", "вид сжатия поворота"))),
    }
}

/// The omitted number comes from the unit length.
fn restore(v: [f32; 3], lost: usize, negative: bool) -> [f32; 4] {
    let w = (1.0 - v.iter().map(|x| x * x).sum::<f32>()).max(0.0).sqrt();
    let w = if negative { -w } else { w };
    let mut out = [0.0; 4];
    let mut it = v.into_iter();
    for (i, o) in out.iter_mut().enumerate() {
        *o = if i == lost { w } else { it.next().unwrap_or(0.0) };
    }
    out
}

impl Block {
    pub fn read(b: &[u8], l: &Layout, float_at: usize) -> Result<Block> {
        let masks = b.get(..l.mask).ok_or(Error::Animation(pick("masks", "маски")))?;
        if l.tracks * 4 + l.floats > l.mask {
            return Err(Error::Animation(pick("masks", "маски")));
        }
        let mut r = Reader { b, at: l.mask };
        let mut tracks = Vec::with_capacity(l.tracks);
        for m in masks.as_chunks::<4>().0.iter().take(l.tracks) {
            let pos = r.axes(m[1], m[0] & 3 == 1, 0.0)?;
            r.align(4);
            let rot = r.rotation(m[2], m[0] >> 2 & 0xF)?;
            r.align(4);
            let scale = r.axes(m[3], m[0] >> 6 == 1, 1.0)?;
            r.align(4);
            tracks.push(Track { pos, rot, scale });
        }
        let end = r.at;
        let mut floats = Vec::with_capacity(l.floats);
        if l.floats > 0 {
            r.at = float_at;
            for m in masks[4 * l.tracks..].iter().take(l.floats) {
                // A number mask: bit 0 is constant, bit 4 is spline, bits 1–2 are the compression kind.
                floats.push(r.axes::<1>(m & 0x11, m >> 1 & 3 == 1, 0.0)?);
                r.align(4);
            }
        }
        let done = r.at.min(b.len());
        // Padding to 16 bytes does not count as unread.
        let gap = if l.floats > 0 { float_at.abs_diff(end) } else { 0 };
        let rest = &b[done..];
        let unread = if rest.len() < 16 && rest.iter().all(|x| *x == 0) { 0 } else { rest.len() };
        Ok(Block { tracks, floats, unread: unread + if gap < 16 { 0 } else { gap } })
    }

    pub fn sample(&self, frame: f32) -> Vec<Transform> {
        let one = |t: &Track| {
            let q = t.rot.at(frame);
            let n = q.iter().map(|x| x * x).sum::<f32>().sqrt();
            let rot = if n > 0.0 { q.map(|x| x / n) } else { [0.0, 0.0, 0.0, 1.0] };
            // 59 game animations have a NaN constant translation and scale: the reference ones are used.
            let fine = |v: [f32; 3], d: f32| v.map(|x| if x.is_finite() { x } else { d });
            Transform { pos: fine(t.pos.at(frame), 0.0), rot, scale: fine(t.scale.at(frame), 1.0) }
        };
        self.tracks.iter().map(one).collect()
    }

    pub fn sample_floats(&self, frame: f32) -> Vec<f32> {
        self.floats.iter().map(|c| c.at(frame)[0]).collect()
    }
}

/// Step between block starts, in frames: the last frame of a block is the first of the next.
pub(crate) const STEP: usize = 255;

pub(crate) struct Encoded {
    pub data: Vec<u8>,
    pub blocks: Vec<u32>,
    pub floats: Vec<u32>,
    pub mask: usize,
}

/// Compress frames: degree 1, a knot per frame, translation and scale 16 bits, rotation 40 bits.
pub(crate) fn encode(frames: &[Vec<Transform>], floats: &[Vec<f32>]) -> Result<Encoded> {
    let (tracks, nf) = (frames[0].len(), floats[0].len());
    let fine = |t: &Transform| t.pos.iter().chain(&t.rot).chain(&t.scale).all(|x| x.is_finite());
    if !frames.iter().flatten().all(fine) || !floats.iter().flatten().all(|x| x.is_finite()) {
        return Err(Error::Animation(pick("not a number", "не число")));
    }
    let mask = (4 * tracks + nf).next_multiple_of(4);
    let mut e = Encoded { data: Vec::new(), blocks: Vec::new(), floats: Vec::new(), mask };
    let count = (frames.len() - 1).div_ceil(STEP).max(1);
    for b in 0..count {
        let range = b * STEP..(b * STEP + STEP + 1).min(frames.len());
        let part = &frames[range.clone()];
        let start = e.data.len();
        e.blocks.push(start as u32);
        let mut out = vec![0u8; mask];
        for t in 0..tracks {
            let p = axes(&mut out, &part.iter().map(|f| f[t].pos).collect::<Vec<_>>(), 0.0);
            let r = rotations(&mut out, &part.iter().map(|f| f[t].rot).collect::<Vec<_>>());
            let s = axes(&mut out, &part.iter().map(|f| f[t].scale).collect::<Vec<_>>(), 1.0);
            // Compression kind: translation 16 bits, rotation 40 bits, scale 16 bits.
            out[4 * t..4 * t + 4].copy_from_slice(&[1 | 1 << 2 | 1 << 6, p, r, s]);
        }
        out.resize(out.len().next_multiple_of(4), 0);
        e.floats.push(out.len() as u32);
        for t in 0..nf {
            let m = axes(&mut out, &floats[range.clone()].iter().map(|f| [f[t]]).collect::<Vec<_>>(), 0.0);
            out[4 * tracks + t] = m | 1 << 1;
        }
        out.resize(out.len().next_multiple_of(16), 0);
        e.data.extend(out);
    }
    Ok(e)
}

/// Point count, degree 1, knots per frame.
fn shape(out: &mut Vec<u8>, frames: usize) {
    let n = frames - 1;
    out.extend((n as u16).to_le_bytes());
    out.push(1);
    out.push(0);
    out.extend((0..=n).map(|i| i as u8));
    out.push(n as u8);
}

fn pad(out: &mut Vec<u8>, n: usize) {
    out.resize(out.len().next_multiple_of(n), 0);
}

fn axes<const N: usize>(out: &mut Vec<u8>, v: &[[f32; N]], default: f32) -> u8 {
    let mut flags = 0u8;
    let range: [[f32; 2]; N] = std::array::from_fn(|i| v.iter().fold([f32::MAX, f32::MIN], |r, x| [r[0].min(x[i]), r[1].max(x[i])]));
    for (i, [a, b]) in range.iter().enumerate() {
        if a != b {
            flags |= 0x10 << i;
        } else if *a != default {
            flags |= 1 << i;
        }
    }
    if flags & 0xF0 != 0 {
        shape(out, v.len());
        pad(out, 4);
    }
    for (i, [a, b]) in range.iter().enumerate() {
        if flags >> (4 + i) & 1 != 0 {
            out.extend([a.to_le_bytes(), b.to_le_bytes()].concat());
        } else if flags >> i & 1 != 0 {
            out.extend(a.to_le_bytes());
        }
    }
    for x in v.iter().filter(|_| flags & 0xF0 != 0) {
        for (i, [a, b]) in range.iter().enumerate().filter(|(i, _)| flags >> (4 + i) & 1 != 0) {
            let q = ((f64::from(x[i]) - f64::from(*a)) / (f64::from(*b) - f64::from(*a)) * 65_535.0).round() as u16;
            out.extend(q.to_le_bytes());
        }
    }
    pad(out, 4);
    flags
}

fn rotations(out: &mut Vec<u8>, v: &[[f32; 4]]) -> u8 {
    let same = v.iter().all(|q| q == &v[0]);
    if same && v[0] == [0.0, 0.0, 0.0, 1.0] {
        return 0;
    }
    if !same {
        shape(out, v.len());
    }
    let mut before = [0.0f32; 4];
    for q in v.iter().take(if same { 1 } else { v.len() }) {
        let l = q.iter().map(|x| x * x).sum::<f32>().sqrt();
        let mut q = if l > 0.0 { q.map(|x| x / l) } else { [0.0, 0.0, 0.0, 1.0] };
        // The nearer of the two signs: otherwise the rotation between frames takes the long way.
        if q.iter().zip(&before).map(|(a, b)| a * b).sum::<f32>() < 0.0 {
            q = q.map(|x| -x);
        }
        before = q;
        let lost = (0..4).max_by(|a, b| q[*a].abs().total_cmp(&q[*b].abs())).unwrap_or(3);
        let mut bits = 0u64;
        for (k, x) in (0..4).filter(|i| *i != lost).map(|i| q[i]).enumerate() {
            let n = (x * (2047.0 * std::f32::consts::SQRT_2)).round().clamp(-2047.0, 2047.0) as i64 + 2047;
            bits |= (n as u64) << (12 * k);
        }
        bits |= (lost as u64) << 36 | u64::from(q[lost] < 0.0) << 38;
        out.extend(&bits.to_le_bytes()[..5]);
    }
    pad(out, 4);
    if same { 0x0F } else { 0xF0 }
}
