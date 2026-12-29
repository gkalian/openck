//! Max height data: how high things stand over a cell, for creatures in flight. `MHDT` of a cell holds a number for every
//! square of 128 units, `MHDT` of a world four rough ones for every cell (docs/formats/max-height.md).

use crate::collision::Soup;
use openck_lang::tr;

pub const SIDE: usize = 32;
const STEP: f32 = 128.0;
/// The step of height of a world's numbers and the height of its zero.
const ROUGH: i32 = 256;
pub const FLOOR: i32 = -16_384;

/// The heights over a cell: the lowest, and how many times 128 each square is over it. The squares go by x, then by y.
#[derive(Clone, Debug, PartialEq)]
pub struct MaxHeights {
    pub base: f32,
    pub over: Vec<u8>,
    /// The very heights of the quarters, by y, then by x. Read from a plugin they are what the squares give.
    pub quarters: [i32; 4],
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("{}", tr!("there is nothing above the cell", "над ячейкой ничего нет"))]
    Empty,
    #[error("{}", tr!("the height difference {_0} does not fit in a byte with a step of 128",
        "перепад высот {_0} не помещается в байт с шагом 128"))]
    Spread(f32),
    #[error("{}", tr!("the height {_0} does not fit in a byte with a step of 256",
        "высота {_0} не помещается в байт с шагом 256"))]
    Rough(i32),
}

impl MaxHeights {
    /// Over everything in the soup that is within the cell; `water` is its level.
    pub fn of(soup: &Soup, x: i32, y: i32, water: Option<f32>) -> Result<MaxHeights, Error> {
        let corner = [x as f32 * 4096.0, y as f32 * 4096.0];
        let mut top = vec![f32::MIN; SIDE * SIDE];
        for t in &soup.triangles {
            let range = |k: usize| {
                let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |r, v| (r.0.min(v[k]), r.1.max(v[k])));
                let at = |v: f32| ((v - corner[k]) / STEP).floor();
                (at(lo).max(0.0) as i32, at(hi).min(SIDE as f32 - 1.0) as i32)
            };
            let (xs, ys) = (range(0), range(1));
            for i in xs.0..=xs.1 {
                for j in ys.0..=ys.1 {
                    let lo = [corner[0] + i as f32 * STEP, corner[1] + j as f32 * STEP];
                    let z = highest(t, lo);
                    let at = &mut top[i as usize * SIDE + j as usize];
                    *at = at.max(z);
                }
            }
        }
        let water = water.unwrap_or(f32::MIN);
        let top: Vec<f32> = top.iter().map(|z| z.max(water)).collect();
        if top.iter().all(|z| *z == f32::MIN) {
            return Err(Error::Empty);
        }
        let known: Vec<f32> = top.iter().filter(|z| **z > f32::MIN).map(|z| (z / STEP).ceil() * STEP).collect();
        let (base, most) = known.iter().fold((f32::MAX, f32::MIN), |r, z| (r.0.min(*z), r.1.max(*z)));
        if most - base > 255.0 * STEP {
            return Err(Error::Spread(most - base));
        }
        let over = top.iter().map(|z| if *z == f32::MIN { 0 } else { (((z / STEP).ceil() * STEP - base) / STEP) as u8 }).collect();
        let quarters = quarters(|x, y| top[x * SIDE + y].max(base - STEP) as i32);
        Ok(MaxHeights { base, over, quarters })
    }

    pub fn decode(b: &[u8]) -> Option<MaxHeights> {
        let base = f32::from_le_bytes(b.get(..4)?.try_into().ok()?);
        let over = b.get(4..4 + SIDE * SIDE)?.to_vec();
        let quarters = quarters(|x, y| (base + f32::from(over[x * SIDE + y]) * STEP) as i32);
        Some(MaxHeights { base, over, quarters })
    }

    pub fn encode(&self) -> Vec<u8> {
        [self.base.to_le_bytes().as_slice(), &self.over].concat()
    }

    /// The four numbers of the world: quarters by y, then by x.
    pub fn rough(&self) -> Result<[u8; 4], Error> {
        let mut out = [0; 4];
        for (z, o) in self.quarters.into_iter().zip(&mut out) {
            let n = (z - FLOOR) / ROUGH + 1;
            *o = u8::try_from(n).ok().filter(|_| z >= FLOOR).ok_or(Error::Rough(z))?;
        }
        Ok(out)
    }
}

fn quarters(at: impl Fn(usize, usize) -> i32) -> [i32; 4] {
    let half = SIDE / 2;
    std::array::from_fn(|k| (0..half * half).map(|i| at((k % 2) * half + i / half, (k / 2) * half + i % half)).max().unwrap_or(0))
}

/// The highest point of the part of a triangle over a square.
fn highest(t: &[[f32; 3]; 3], lo: [f32; 2]) -> f32 {
    let mut p: Vec<[f32; 3]> = t.to_vec();
    for (k, limit, sign) in [(0, lo[0], 1.0), (0, lo[0] + STEP, -1.0), (1, lo[1], 1.0), (1, lo[1] + STEP, -1.0f32)] {
        let mut out = Vec::with_capacity(p.len() + 1);
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            let (x, y) = ((a[k] - limit) * sign, (b[k] - limit) * sign);
            if x >= 0.0 {
                out.push(a);
            }
            if x * y < 0.0 {
                let f = x / (x - y);
                out.push(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f));
            }
        }
        p = out;
    }
    p.iter().map(|v| v[2]).fold(f32::MIN, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slope_and_a_pole() {
        let mut s = Soup::default();
        s.push([[0.0, 0.0, 0.0], [4096.0, 0.0, 1024.0], [4096.0, 4096.0, 1024.0]], None);
        s.push([[0.0, 0.0, 0.0], [4096.0, 4096.0, 1024.0], [0.0, 4096.0, 0.0]], None);
        s.push([[1000.0, 2000.0, 100.0], [1001.0, 2000.0, 100.0], [1000.0, 2000.0, 1500.0]], None);
        let m = MaxHeights::of(&s, 0, 0, Some(200.0)).unwrap();
        // Under water the water is the height.
        assert_eq!((m.base, m.over[0], m.over[31 * 32 + 5], m.over[7 * 32 + 15]), (256.0, 0, 6, 10));
        let read = MaxHeights::decode(&m.encode()).unwrap();
        assert_eq!((&read.over, read.quarters[0]), (&m.over, 1536));
        let n = |z: i32| ((z - FLOOR) / 256 + 1) as u8;
        assert_eq!(m.rough().unwrap(), [n(1500), n(1024), n(512), n(1024)]);
        assert_eq!(MaxHeights::of(&s, 5, 5, None), Err(Error::Empty));
        s.push([[0.0, 0.0, 90_000.0], [1.0, 0.0, 90_000.0], [0.0, 1.0, 90_000.0]], None);
        assert!(matches!(MaxHeights::of(&s, 0, 0, None), Err(Error::Spread(_))));
    }
}
