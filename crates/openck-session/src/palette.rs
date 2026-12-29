//! Object Palette: objects put into the world with a chance turn, size and depth, and the CK's file of them
//! (docs/ck/main-window.md#палитра-объектов).

use openck_lang::pick;
use openck_plugins::GlobalId;
use openck_world::Transform;

use crate::{Result, other};

/// A number and how far from it chance may lead, to both sides.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spread {
    pub value: f32,
    pub around: f32,
}

impl Spread {
    /// `chance` is -1..1.
    fn at(self, chance: f32) -> f32 {
        self.value + self.around * chance
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaletteItem {
    pub name: String,
    pub object: Option<GlobalId>,
    /// Stand across the slope of the ground, not upright.
    pub conform: bool,
    /// How deep into the ground, by the size of the object.
    pub sink: Spread,
    pub scale: Spread,
    /// Radians.
    pub turn: [Spread; 3],
}

impl Default for PaletteItem {
    fn default() -> Self {
        let scale = Spread { value: 1.0, around: 0.0 };
        PaletteItem { name: String::new(), object: None, conform: false, sink: Spread::default(), scale, turn: Default::default() }
    }
}

impl PaletteItem {
    /// How the object stands at `at`, where the ground looks along `up`. `chance`: six numbers of -1..1.
    pub fn stand(&self, at: [f32; 3], up: [f32; 3], chance: [f32; 6]) -> Transform {
        let scale = self.scale.at(chance[1]).max(0.01);
        let mut t = Transform { pos: at, rot: std::array::from_fn(|i| self.turn[i].at(chance[3 + i])), scale };
        t.pos[2] -= self.sink.at(chance[0]) * scale;
        let long = up.iter().map(|v| v * v).sum::<f32>().sqrt();
        if self.conform && long > 0.0 {
            let [x, y, z] = up.map(|v| v / long);
            t.rotate_world(0, y.clamp(-1.0, 1.0).asin());
            t.rotate_world(1, (-x).atan2(z));
        }
        t
    }
}

/// The bytes of a palette after the name: the object, the switch and ten numbers.
const TAIL: usize = 48;

/// Read a palette file (`.opl`). ⚠ By the code of the CK alone: there is no such file to compare with. The objects are
/// FormIDs of the load order the palette was saved in.
pub fn read_palette(b: &[u8]) -> Result<Vec<PaletteItem>> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let (Some(0), Some(n)) = (u(0), u(4)) else { return other(pick("this is not an object palette file",
        "это не файл палитры объектов")) };
    let mut at = 8;
    let mut out = Vec::new();
    for _ in 0..n {
        let one = || -> Option<(PaletteItem, usize)> {
            let len = u(at)? as usize;
            // The length is without the zero at the end, which is there only after a name.
            let name = if len == 0 { &[][..] } else { b.get(at + 4..(at + 4).checked_add(len)?)? };
            let p = at + 4 + if len == 0 { 0 } else { len + 1 };
            let f = |i: usize| f32::from_bits(u(p + i * 4).unwrap_or(0));
            b.get(p..p + TAIL)?;
            let pair = |i: usize| Spread { value: f(i), around: f(i + 1) };
            let item = PaletteItem {
                name: String::from_utf8_lossy(name).into_owned(),
                object: u(p).filter(|g| *g != 0).map(GlobalId),
                conform: b[p + 4] != 0,
                sink: pair(2),
                scale: pair(4),
                turn: [pair(6), pair(8), pair(10)],
            };
            Some((item, p + TAIL))
        };
        let Some((item, next)) = one() else { return other(pick("the palette file is cut off", "файл палитры обрывается")) };
        out.push(item);
        at = next;
    }
    Ok(out)
}

pub fn write_palette(items: &[PaletteItem]) -> Vec<u8> {
    let mut out = [0u32.to_le_bytes(), (items.len() as u32).to_le_bytes()].concat();
    for i in items {
        out.extend((i.name.len() as u32).to_le_bytes());
        if !i.name.is_empty() {
            out.extend(i.name.as_bytes());
            out.push(0);
        }
        out.extend(i.object.map_or(0, |g| g.0).to_le_bytes());
        out.extend(u32::from(i.conform).to_le_bytes());
        for s in [i.sink, i.scale].into_iter().chain(i.turn) {
            out.extend([s.value, s.around].iter().flat_map(|v| v.to_le_bytes()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_round_trip() {
        let a = PaletteItem { name: "Rocks".into(), object: Some(GlobalId(0x12345)), conform: true, sink: Spread { value: 4.0, around: 2.0 }, ..Default::default() };
        let all = vec![a, PaletteItem::default()];
        let b = write_palette(&all);
        assert_eq!(b.len(), 8 + 4 + 6 + 48 + 4 + 48);
        assert_eq!(read_palette(&b).unwrap(), all);
        assert!(read_palette(&b[..b.len() - 1]).is_err() && read_palette(b"TES4").is_err());
    }

    #[test]
    fn stands_on_a_slope() {
        let i = PaletteItem { conform: true, sink: Spread { value: 10.0, around: 0.0 }, scale: Spread { value: 1.0, around: 0.5 }, ..Default::default() };
        let up = [0.36, 0.48, 0.8];
        let t = i.stand([1.0, 2.0, 100.0], up, [0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!((t.pos, t.scale), ([1.0, 2.0, 85.0], 1.5));
        let end = t.apply([0.0, 0.0, 1.0]);
        for k in 0..3 {
            assert!((end[k] - t.pos[k] - up[k] * 1.5).abs() < 1e-3, "{end:?}");
        }
    }
}
