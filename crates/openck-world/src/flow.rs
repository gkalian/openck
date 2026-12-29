//! Flow maps of water (docs/ck/water-flow.md): one picture of 64 × 64 for an exterior cell, a file in `Data` and not a
//! record of a plugin.
//!
//! The first row is the north one. Red and green are the direction (to the east and to the south, −1…1 in 0…255: the
//! picture's own axes), blue is the scale of the waves, alpha the speed. Which way green goes is checked on the rivers of
//! the game: they run to the cells with lower water.

use openck_lang::tr;
use openck_mesh::dds::Dds;
use openck_plugins::GlobalId;

/// Points on a side of a map.
pub const SIDE: usize = 64;
/// World units between two points.
pub const SPACING: f32 = 4096.0 / SIDE as f32;

/// The levels of the picture, as in the game's files.
const LEVELS: usize = 6;
const DDS_HEADER: usize = 128;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Dds(#[from] openck_mesh::dds::Error),
    #[error("{}", tr!("the flow map is {_0} × {_1}, but 64 × 64 is needed", "карта течения {_0} × {_1}, а нужна 64 × 64"))]
    Size(u32, u32),
}

/// The flow of a cell's water.
#[derive(Clone, PartialEq, Eq)]
pub struct FlowMap {
    /// Blue, green, red, alpha, as in the file.
    points: Vec<[u8; 4]>,
}

impl std::fmt::Debug for FlowMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FlowMap({:?}…)", self.points[0])
    }
}

/// What a brush does with the points under it; the parts are independent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    /// The unit vector to turn to, and how much of the way (0..1).
    pub turn: Option<([f32; 2], f32)>,
    /// Added to the speed, −1..1.
    pub speed: f32,
    /// Added to the scale.
    pub scale: f32,
}

fn byte(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The direction of a point, to the east and to the north.
fn course([_, g, r, _]: [u8; 4]) -> [f32; 2] {
    [f32::from(r) / 127.5 - 1.0, 1.0 - f32::from(g) / 127.5]
}

impl FlowMap {
    /// The map the CK begins a cell with: all of it flows by `angle` (degrees from the east to the south) at full speed.
    pub fn still(angle: f32) -> FlowMap {
        let (sin, cos) = angle.to_radians().sin_cos();
        // Cut and not rounded: so are the game's files.
        let half = |v: f32| ((v * 0.5 + 0.5) * 255.0) as u8;
        FlowMap { points: vec![[255, half(sin), half(cos), 255]; SIDE * SIDE] }
    }

    pub fn parse(file: &[u8]) -> Result<FlowMap, Error> {
        let d = Dds::parse(file)?;
        if (d.width, d.height) != (SIDE as u32, SIDE as u32) {
            return Err(Error::Size(d.width, d.height));
        }
        let i = d.decode(file, 0, 0)?;
        Ok(FlowMap { points: i.rgba.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| [b, g, r, a]).collect() })
    }

    /// A DDS as the game has: B8G8R8A8 without the DX10 header, six levels.
    pub fn to_dds(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21968);
        out.extend(b"DDS ");
        let mut put = |v: &[u32]| v.iter().for_each(|x| out.extend(x.to_le_bytes()));
        // Size, flags (caps, size, pitch, format, levels), height, width, bytes in a row, depth, levels.
        put(&[124, 0x2_100F, SIDE as u32, SIDE as u32, SIDE as u32 * 4, 1, LEVELS as u32]);
        put(&[0; 11]);
        // Uncompressed with alpha.
        put(&[32, 0x41, 0, 32, 0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000]);
        // Texture, complex, levels.
        put(&[0x40_1008, 0, 0, 0, 0]);
        debug_assert_eq!(out.len(), DDS_HEADER);
        let (mut level, mut side) = (self.points.clone(), SIDE);
        for _ in 0..LEVELS {
            out.extend(level.iter().flatten());
            let next = side / 2;
            level = (0..next * next)
                .map(|i| {
                    let (r, c) = (i / next * 2, i % next * 2);
                    let of = |k: usize| [(0, 0), (0, 1), (1, 0), (1, 1)].iter().map(|(y, x)| u32::from(level[(r + y) * side + c + x][k])).sum::<u32>();
                    std::array::from_fn(|k| ((of(k) + 2) / 4) as u8)
                })
                .collect();
            side = next;
        }
        out
    }

    /// The same picture as TGA: the CK writes one next to the DDS.
    pub fn to_tga(&self) -> Vec<u8> {
        let mut out = vec![0; 18];
        // Not compressed, colour.
        out[2] = 2;
        (out[12], out[14]) = (SIDE as u8, SIDE as u8);
        // 32 bits; eight of alpha, the first row is the top one.
        (out[16], out[17]) = (32, 0x28);
        out.extend(self.points.iter().flatten());
        out
    }

    fn at(&self, r: usize, c: usize) -> [u8; 4] {
        self.points[r * SIDE + c]
    }

    /// Where the water flows at a point of the picture: to the east and to the north, about a unit long.
    pub fn direction(&self, r: usize, c: usize) -> [f32; 2] {
        course(self.at(r, c))
    }

    pub fn speed(&self, r: usize, c: usize) -> f32 {
        f32::from(self.at(r, c)[3]) / 255.0
    }

    pub fn scale(&self, r: usize, c: usize) -> f32 {
        f32::from(self.at(r, c)[0]) / 255.0
    }

    /// Change the points by their weights; `false` if nothing has come of it. `weight` is asked by the place in the cell,
    /// from its south-west corner.
    pub fn draw(&mut self, change: &Change, weight: impl Fn([f32; 2]) -> f32) -> bool {
        let mut changed = false;
        for (i, p) in self.points.iter_mut().enumerate() {
            let (r, c) = (i / SIDE, i % SIDE);
            let w = weight([(c as f32 + 0.5) * SPACING, ((SIDE - 1 - r) as f32 + 0.5) * SPACING]).clamp(0.0, 1.0);
            if w <= 0.0 {
                continue;
            }
            let old = *p;
            if let Some((to, k)) = change.turn {
                let from = course(old);
                let k = k.clamp(0.0, 1.0) * w;
                let v = [0, 1].map(|a| from[a] + (to[a] - from[a]) * k);
                let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
                // Straight against the old direction there is no middle: the new one wins.
                let v = if len > 0.05 { v.map(|x| x / len) } else { to };
                (p[2], p[1]) = (byte(v[0] * 0.5 + 0.5), byte(0.5 - v[1] * 0.5));
            }
            for (at, by) in [(3, change.speed), (0, change.scale)] {
                // A step too small for a byte still moves it by one.
                let step = by * w * 255.0;
                let step = if step == 0.0 { 0 } else { step.signum() as i32 * (step.abs().round() as i32).max(1) };
                p[at] = (i32::from(p[at]) + step).clamp(0, 255) as u8;
            }
            changed |= *p != old;
        }
        changed
    }
}

/// The path of a cell's map in `Data`. `plugin` is the file that the cell comes from: maps of two worlds of one plugin
/// with the same coordinates are one file, that is how the game looks for them.
pub fn path(plugin: &str, x: i32, y: i32) -> String {
    format!("Textures\\Water\\{plugin}\\Flow.{x}.{y}.dds")
}

/// The water of a cell as far as the flow is concerned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    /// The WATR record.
    pub form: GlobalId,
    /// "Enable Flowmap": without it the game does not read the map.
    pub flows: bool,
    /// Degrees from the east to the south; where the water flows in a cell that has no map yet.
    pub angle: f32,
}

impl Water {
    /// From FNAM and DNAM of a WATR.
    pub fn new(form: GlobalId, fnam: &[u8], dnam: &[u8]) -> Water {
        // "Wind Direction", the second layer of the noise: the game's maps are filled with it.
        let angle = dnam.get(104..108).map_or(0.0, |b| f32::from_le_bytes(b.try_into().unwrap()));
        Water { form, flows: fnam.first().is_some_and(|f| f & 8 != 0), angle: if angle.is_finite() { angle } else { 0.0 } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        let mut m = FlowMap::still(267.0);
        assert_eq!(m.points[0], [255, 0, 120, 255], "what most points of the game's maps are");
        assert_eq!(FlowMap::still(210.0).points[0], [255, 63, 17, 255]);
        assert!(m.direction(0, 0)[1] > 0.99, "to the north");
        m.points[5] = [1, 2, 3, 4];
        let b = m.to_dds();
        assert_eq!(b.len(), 21968);
        assert_eq!(FlowMap::parse(&b).unwrap(), m);
        assert_eq!(Dds::parse(&b).unwrap().expected_len(), b.len());
        // The south-western quarter of the second level: the mean of four points.
        assert_eq!(b[DDS_HEADER + SIDE * SIDE * 4 + 8..][..4], [192, 1, 91, 192]);
        let t = m.to_tga();
        assert_eq!((t.len(), &t[18 + 20..18 + 24]), (18 + SIDE * SIDE * 4, &[1, 2, 3, 4][..]));
        assert!(FlowMap::parse(b"DDS ").is_err());
    }

    #[test]
    fn brushes() {
        let mut m = FlowMap::still(0.0);
        // The north-eastern corner of the cell is the end of the first row.
        let corner = |p: [f32; 2]| if p[0] > 4000.0 && p[1] > 4000.0 { 1.0 } else { 0.0 };
        let north = Change { turn: Some(([0.0, 1.0], 1.0)), ..Default::default() };
        assert!(m.draw(&north, corner));
        assert!(!m.draw(&north, corner), "it is so already");
        let [x, y] = m.direction(0, SIDE - 1);
        assert!(x.abs() < 0.01 && y > 0.99);
        assert!(m.direction(1, SIDE - 1)[0] > 0.99);
        // Half of the way from the east to the north.
        let mut m = FlowMap::still(0.0);
        m.draw(&Change { turn: Some(([0.0, 1.0], 0.5)), ..Default::default() }, corner);
        let [x, y] = m.direction(0, SIDE - 1);
        assert!((x - y).abs() < 0.02 && (x - 0.707).abs() < 0.02, "{x} {y}");
        // Straight back.
        let mut m = FlowMap::still(0.0);
        m.draw(&Change { turn: Some(([-1.0, 0.0], 0.5)), ..Default::default() }, corner);
        assert!(m.direction(0, SIDE - 1)[0] < -0.99);
        let slower = Change { speed: -0.25, scale: -0.0001, ..Default::default() };
        assert!(m.draw(&slower, corner));
        assert_eq!((m.at(0, SIDE - 1)[3], m.at(0, SIDE - 1)[0]), (191, 254));
        assert!(!m.draw(&Change { speed: 0.5, ..Default::default() }, |_| 0.0));
    }
}
