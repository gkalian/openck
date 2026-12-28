//! Image spaces (IMGS): how the finished picture of a place is brought to what is seen (docs/ck/image-space.md). No
//! drawing.

use std::collections::BTreeMap;

use openck_esp::{Field, FormId, Sig};
use openck_plugins::GlobalId;
use openck_world::lighting::{self, Lighting};
use openck_world::rooms::Rooms;

use crate::Session;
use crate::folders::{find, u32_at};

/// The numbers of [`ImageSpace::hdr`], in the order of the record; the first eight are those of a modifier too.
pub mod hdr {
    pub const EYE_SPEED: usize = 0;
    pub const BLOOM_RADIUS: usize = 1;
    pub const BLOOM_THRESHOLD: usize = 2;
    pub const BLOOM_SCALE: usize = 3;
    /// How bright a place may be to take the bloom.
    pub const BLOOM_UNDER: usize = 4;
    pub const WHITE: usize = 5;
    pub const SUNLIGHT: usize = 6;
    pub const SKY: usize = 7;
    pub const EYE_STRENGTH: usize = 8;
    pub const COUNT: usize = 9;
}

/// Which of the two sides of the focus are out of it, whether the sky is, and how much.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Focus {
    pub strength: f32,
    pub distance: f32,
    pub range: f32,
    pub near: bool,
    pub far: bool,
    pub sky: bool,
    /// 1 to 15.
    pub radius: f32,
}

impl Focus {
    /// The bits as the engine reads them: the side in the first two, the sky left out, the radius; 0 is 3.
    pub fn new(strength: f32, distance: f32, range: f32, bits: u32) -> Focus {
        let side = bits & 3;
        let radius = match bits >> 3 & 15 {
            0 => 3,
            r => r,
        };
        Focus { strength, distance, range, near: side < 2, far: side & 1 == 0, sky: bits & 4 == 0, radius: radius as f32 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageSpace {
    pub hdr: [f32; hdr::COUNT],
    /// Saturation, brightness and contrast.
    pub cinematic: [f32; 3],
    /// Red, green, blue and how much of them.
    pub tint: [f32; 4],
    pub focus: Focus,
}

impl ImageSpace {
    /// From the subrecords of an IMGS; `None` for an old record without HDR.
    pub fn of(fields: &[Field]) -> Option<ImageSpace> {
        let data = |sig: &[u8; 4]| find(fields, sig).map_or(&[][..], |f| &f.data[..]);
        let real = |d: &[u8], i: usize| u32_at(d, i * 4).map(f32::from_bits).filter(|x| x.is_finite());
        let (hnam, cnam, tnam, dnam) = (data(b"HNAM"), data(b"CNAM"), data(b"TNAM"), data(b"DNAM"));
        if hnam.len() < 32 {
            return None;
        }
        let part = |i| real(tnam, i).unwrap_or(0.0);
        // The bits are the higher half of a number kept as a fraction.
        let bits = u32_at(dnam, 12).map_or(2, |x| f32::from_bits(x & 0xFFFF_0000) as u32);
        Some(ImageSpace {
            hdr: std::array::from_fn(|i| real(hnam, i).unwrap_or(0.0)),
            cinematic: std::array::from_fn(|i| real(cnam, i).unwrap_or(1.0)),
            tint: [part(1), part(2), part(3), part(0)],
            focus: Focus::new(real(dnam, 0).unwrap_or(0.0), real(dnam, 1).unwrap_or(0.0), real(dnam, 2).unwrap_or(0.0), bits),
        })
    }

    /// Several at once by their weights, which make 1: a weather between two times of the day.
    pub fn mix(all: &[(f32, ImageSpace)]) -> Option<ImageSpace> {
        let sum: f32 = all.iter().map(|x| x.0).sum();
        if sum <= 0.0 {
            return None;
        }
        let of = |get: &dyn Fn(&ImageSpace) -> f32| all.iter().map(|(k, i)| k * get(i)).sum::<f32>() / sum;
        // What is not a number is of the one there is the most of.
        let main = all.iter().max_by(|a, b| a.0.total_cmp(&b.0))?.1;
        Some(ImageSpace {
            hdr: std::array::from_fn(|i| of(&|x| x.hdr[i])),
            cinematic: std::array::from_fn(|i| of(&|x| x.cinematic[i])),
            tint: std::array::from_fn(|i| of(&|x| x.tint[i])),
            focus: Focus { strength: of(&|x| x.focus.strength), distance: of(&|x| x.focus.distance), range: of(&|x| x.focus.range), ..main.focus },
        })
    }
}

/// The rooms of a cell with the image spaces and the lighting of those that have their own.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomImages {
    pub rooms: Rooms,
    pub images: BTreeMap<GlobalId, ImageSpace>,
    pub lights: BTreeMap<GlobalId, Lighting>,
}

impl RoomImages {
    /// The image space of the room a point is in; `None` leaves that of the cell.
    pub fn at(&self, p: [f32; 3]) -> Option<ImageSpace> {
        self.images.get(&self.rooms.room_at(p)?).copied()
    }

    /// The same for the lighting. The template of a room takes the place of the whole lighting of the cell.
    pub fn light_at(&self, p: [f32; 3]) -> Option<&Lighting> {
        self.lights.get(&self.rooms.room_at(p)?)
    }
}

impl Session {
    pub fn image_space(&self, g: GlobalId) -> Option<ImageSpace> {
        let (_, rec) = self.shown(g).filter(|(_, r)| r.sig() == Sig(*b"IMGS"))?;
        ImageSpace::of(&rec.fields().ok()?)
    }

    /// The image space of a cell itself.
    pub fn cell_image(&self, cell: GlobalId) -> Option<ImageSpace> {
        let (p, f) = self.shown_fields(cell)?;
        let x = u32_at(&find(&f, b"XCIM")?.data, 0).filter(|x| *x != 0)?;
        self.image_space(self.set.to_global(p, FormId(x)))
    }

    /// The rooms of an interior, if any of them has an image space or a lighting of its own.
    pub fn room_images(&self, cell: GlobalId) -> Option<RoomImages> {
        let rooms = Rooms::of_cell(self.world()?, &self.set, cell);
        let own = |room: GlobalId| {
            let (p, f) = self.shown_fields(room)?;
            let x = u32_at(&find(&f, b"INAM")?.data, 0).filter(|x| *x != 0)?;
            self.image_space(self.set.to_global(p, FormId(x)))
        };
        let images: BTreeMap<GlobalId, ImageSpace> = rooms.rooms.keys().filter_map(|r| Some((*r, own(*r)?))).collect();
        let lit = |g: GlobalId| self.shown(g).filter(|(_, r)| r.sig() == Sig(*b"LGTM")).and_then(|(_, r)| lighting::template(&r.fields().ok()?));
        let lights: BTreeMap<GlobalId, Lighting> = rooms.rooms.values().filter_map(|r| Some((r.id, lit(r.lighting?)?))).collect();
        (!images.is_empty() || !lights.is_empty()).then_some(RoomImages { rooms, images, lights })
    }

    /// The image spaces of a weather at its four times.
    pub fn weather_images(&self, weather: GlobalId) -> [Option<ImageSpace>; 4] {
        let Some((p, f)) = self.shown_fields(weather) else { return [None; 4] };
        let d = find(&f, b"IMSP").map_or(&[][..], |x| &x.data[..]);
        std::array::from_fn(|t| u32_at(d, t * 4).filter(|x| *x != 0).and_then(|x| self.image_space(self.set.to_global(p, FormId(x)))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_of_the_focus() {
        let f = |bits| {
            let f = Focus::new(1.0, 0.0, 1.0, bits);
            (f.near, f.far, f.sky, f.radius)
        };
        assert_eq!([f(0), f(1), f(2 | 4), f(2 | 7 << 3)], [(true, true, true, 3.0), (true, false, true, 3.0), (false, true, false, 3.0), (false, true, true, 7.0)]);
    }

    /// The rooms of the game that have an image space of their own: it is that of the middle of the room, unless a smaller
    /// room stands there, and a point outside of all rooms has none.
    #[test]
    fn rooms() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&crate::OpenOptions { game, plugins: vec!["Update.esm".into()], active: crate::Active::New("OpenCK-rooms-test.esp".into()) }).unwrap();
        let cells: Vec<GlobalId> = s.build_world().unwrap().cells.keys().copied().collect();
        let (mut n, mut own, mut differ) = (0, 0, 0);
        for c in cells {
            let Some(r) = s.room_images(c) else { continue };
            for (g, i) in &r.images {
                n += 1;
                let at = r.rooms.rooms[g].transform.pos;
                own += usize::from(r.rooms.room_at(at) == Some(*g) && r.at(at) == Some(*i));
                differ += usize::from(s.cell_image(c) != Some(*i));
            }
            assert!(r.at([1e7; 3]).is_none());
        }
        eprintln!("комнат со своей Image Space {n}, своя в середине {own}, не как у ячейки {differ}");
        assert!(n > 80 && own * 10 > n * 9 && differ > 20);
    }

    #[test]
    fn mixed() {
        let f = |v: f32| Field { sig: Sig(*b"HNAM"), data: [v; 9].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>().into() };
        let (a, b) = (ImageSpace::of(&[f(1.0)]).unwrap(), ImageSpace::of(&[f(3.0)]).unwrap());
        assert_eq!(ImageSpace::mix(&[(0.25, a), (0.75, b)]).unwrap().hdr, [2.5; 9]);
        // One of the times has none: the other counts whole.
        assert_eq!(ImageSpace::mix(&[(0.25, a)]), Some(a));
        assert!(ImageSpace::mix(&[]).is_none() && ImageSpace::of(&[]).is_none());
    }
}
