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

/// Read a palette file (`.opl`). The objects are FormIDs of the load order the palette was saved in. The CK sorts the
/// items by name when it loads them.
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

    /// Saved by the CK 1.7.99 (2027-01-01): the numbers of Barrel were typed in its window, in degrees.
    #[test]
    fn file_of_the_ck() {
        #[rustfmt::skip]
        let b: &[u8] = &[
            0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x42, 0x61, 0x72, 0x72,
            0x65, 0x6C, 0x00, 0x56, 0x24, 0x0B, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0xE0, 0x40, 0x00,
            0x00, 0x40, 0x40, 0x00, 0x00, 0xC0, 0x3F, 0x00, 0x00, 0x00, 0x3F, 0xC2, 0xB8, 0x32, 0x3E, 0xC2,
            0xB8, 0xB2, 0x3E, 0x92, 0x0A, 0x06, 0x3F, 0xC2, 0xB8, 0x32, 0x3F, 0xF3, 0x66, 0x5F, 0x3F, 0x92,
            0x0A, 0x86, 0x3F, 0x05, 0x00, 0x00, 0x00, 0x43, 0x68, 0x65, 0x73, 0x74, 0x00, 0xE6, 0xFD, 0x10,
            0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0xA0,
            0x3F, 0x00, 0x00, 0x80, 0x3E, 0xA9, 0xD0, 0xCC, 0x3D, 0xA9, 0xD0, 0x4C, 0x3E, 0x7F, 0x9C, 0x99,
            0x3E, 0xA9, 0xD0, 0xCC, 0x3E, 0x6A, 0x02, 0x00, 0x3F, 0x7F, 0x9C, 0x19, 0x3F,
        ];
        let all = read_palette(b).unwrap();
        let (barrel, chest) = (&all[0], &all[1]);
        assert_eq!((barrel.name.as_str(), barrel.object, barrel.conform), ("Barrel", Some(GlobalId(0x0B2456)), true));
        assert_eq!((barrel.sink, barrel.scale), (Spread { value: 7.0, around: 3.0 }, Spread { value: 1.5, around: 0.5 }));
        for (got, want) in barrel.turn.iter().zip([(10.0, 20.0), (30.0, 40.0), (50.0, 60.0)]) {
            assert!((got.value.to_degrees() - want.0).abs() < 1e-3 && (got.around.to_degrees() - want.1).abs() < 1e-3, "{got:?}");
        }
        assert_eq!((chest.name.as_str(), chest.object, chest.conform), ("Chest", Some(GlobalId(0x10FDE6)), true));
        assert_eq!(write_palette(&all), b);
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
