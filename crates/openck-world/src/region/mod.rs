//! Regions (REGN): parsing and building, editing areas together with cells' XCLR ([`edit`]), checks
//! ([`check`]). The rules are in docs/formats/regions.md.

use openck_esp::{Field, Sig};
use openck_lang::tr;

pub mod area;
pub mod check;
pub mod edit;
pub mod cover;
pub mod objects;
pub mod rock;

pub use area::Area;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    World(#[from] crate::Error),
    #[error(transparent)]
    History(#[from] openck_history::Error),
    #[error(transparent)]
    Land(#[from] crate::land::Error),
    #[error("{}", tr!("region {_0} does not exist or is not visible from the plugin",
        "региона {_0} нет или он не виден из плагина"))]
    NoRegion(openck_plugins::GlobalId),
    #[error("{}", tr!("plugin {plugin} cannot link to {form}: its file is not among the masters",
        "плагин {plugin} не может сослаться на {form}: её файла нет среди его мастеров"))]
    Unreachable {
        plugin: String,
        form: openck_plugins::GlobalId,
    },
    #[error("{}", tr!("plugin {_0} has no object IDs left", "в плагине {_0} кончились object ID"))]
    NoObjectIds(String),
    #[error("{}", tr!("area {_0}: at least three points are needed", "область {_0}: нужно не меньше трёх точек"))]
    FewPoints(usize),
    #[error("{}", tr!("area {_0}: a coordinate is not a number", "область {_0}: координата — не число"))]
    NotFinite(usize),
    #[error("{}", tr!("area {_0}: the border crosses itself", "область {_0}: граница пересекает сама себя"))]
    SelfCrossing(usize),
    #[error("{}", tr!("object {_0}: {_1}", "объект {_0}: {_1}"))]
    Object(usize, &'static str),
    #[error("{}", tr!("the region has no world", "у региона нет мира"))]
    NoWorld,
    #[error("{}", tr!("more than {_0} objects: make the area or the density smaller",
        "объектов больше {_0}: уменьшите область или плотность"))]
    TooMany(usize),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Region data kind (RDAT).
pub mod data_kind {
    pub const OBJECTS: u32 = 2;
    pub const WEATHER: u32 = 3;
    pub const MAP: u32 = 4;
    pub const LAND: u32 = 5;
    pub const GRASS: u32 = 6;
    pub const SOUND: u32 = 7;
}

/// Region data: the RDAT header and the subrecords up to the next RDAT.
#[derive(Clone, PartialEq, Debug)]
pub struct Data {
    pub kind: u32,
    /// Bit 0 is Override.
    pub flags: u8,
    pub priority: u8,
    pub pad: u16,
    pub fields: Vec<Field>,
}

/// Region weather (RDWT).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Weather {
    pub weather: u32,
    pub chance: u32,
    pub global: u32,
}

/// Region sound (RDSA).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sound {
    pub sound: u32,
    /// Weather: 1 clear, 2 cloudy, 4 rain, 8 snow.
    pub flags: u32,
    pub chance: f32,
}

/// Region grass (RDGS): which grass grows and on which landscape texture. The game's files have none; the layout is the
/// CK's own reading and writing of it (docs/formats/regions.md).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Grass {
    pub grass: u32,
    /// LTEX; 0: on any texture.
    pub texture: u32,
}

const RDGS: Sig = Sig(*b"RDGS");
const RDWT: Sig = Sig(*b"RDWT");
const RDSA: Sig = Sig(*b"RDSA");

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

impl Data {
    /// Weather; `None` means no subrecord or a size not divisible by 12.
    pub fn weathers(&self) -> Option<Vec<Weather>> {
        let d = &self.fields.iter().find(|f| f.sig == RDWT)?.data;
        let (rows, tail) = d.as_chunks::<12>();
        tail.is_empty().then(|| {
            rows.iter()
                .map(|r| Weather {
                    weather: u32_at(r, 0),
                    chance: u32_at(r, 4),
                    global: u32_at(r, 8),
                })
                .collect()
        })
    }

    pub fn set_weathers(&mut self, v: &[Weather]) {
        let b = v
            .iter()
            .flat_map(|w| [w.weather, w.chance, w.global])
            .flat_map(u32::to_le_bytes)
            .collect();
        self.set(RDWT, b);
    }

    pub fn sounds(&self) -> Option<Vec<Sound>> {
        let d = &self.fields.iter().find(|f| f.sig == RDSA)?.data;
        let (rows, tail) = d.as_chunks::<12>();
        tail.is_empty().then(|| {
            rows.iter()
                .map(|r| Sound {
                    sound: u32_at(r, 0),
                    flags: u32_at(r, 4),
                    chance: f32::from_bits(u32_at(r, 8)),
                })
                .collect()
        })
    }

    pub fn set_sounds(&mut self, v: &[Sound]) {
        let b = v
            .iter()
            .flat_map(|s| [s.sound, s.flags, s.chance.to_bits()])
            .flat_map(u32::to_le_bytes)
            .collect();
        self.set(RDSA, b);
    }

    /// Grass; `None` means no subrecord or a size not divisible by 8.
    pub fn grasses(&self) -> Option<Vec<Grass>> {
        let d = &self.fields.iter().find(|f| f.sig == RDGS)?.data;
        let (rows, tail) = d.as_chunks::<8>();
        tail.is_empty().then(|| rows.iter().map(|r| Grass { grass: u32_at(r, 0), texture: u32_at(r, 4) }).collect())
    }

    pub fn set_grasses(&mut self, v: &[Grass]) {
        let b = v.iter().flat_map(|g| [g.grass, g.texture]).flat_map(u32::to_le_bytes).collect();
        self.set(RDGS, b);
    }

    fn set(&mut self, sig: Sig, data: Vec<u8>) {
        let f = Field::new(sig, data);
        match self.fields.iter_mut().find(|f| f.sig == sig) {
            Some(x) => *x = f,
            None => self.fields.push(f),
        }
    }
}

/// A parsed region. FormIDs are in the numbering of the record's plugin.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Region {
    /// Subrecords before the areas, except WNAM: EDID, RCLR.
    pub head: Vec<Field>,
    pub world: Option<u32>,
    pub areas: Vec<Area>,
    pub data: Vec<Data>,
    /// RDAT and RPLI that did not parse, and whatever follows them: written as they were.
    pub tail: Vec<Field>,
}

impl Region {
    pub fn decode(fields: &[Field]) -> Region {
        let mut r = Region::default();
        let mut it = fields.iter().peekable();
        while let Some(f) = it.next_if(|f| !matches!(&f.sig.0, b"RPLI" | b"RDAT" | b"WNAM")) {
            r.head.push(f.clone());
        }
        if let Some(f) = it.next_if(|f| f.sig.0 == *b"WNAM" && f.data.len() == 4) {
            r.world = Some(u32_at(&f.data, 0));
        }
        while let Some(f) = it.next_if(|f| f.sig.0 == *b"RPLI" && f.data.len() == 4) {
            let points = it
                .next_if(|f| f.sig.0 == *b"RPLD" && f.data.len() % 8 == 0)
                .map(|f| {
                    f.data
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .map(|b| [0, 4].map(|k| f32::from_bits(u32_at(b, k))))
                        .collect()
                });
            r.areas.push(Area {
                falloff: u32_at(&f.data, 0),
                points,
            });
        }
        while let Some(f) = it.next_if(|f| f.sig.0 == *b"RDAT" && f.data.len() == 8) {
            let mut d = Data {
                kind: u32_at(&f.data, 0),
                flags: f.data[4],
                priority: f.data[5],
                pad: u16::from_le_bytes([f.data[6], f.data[7]]),
                fields: Vec::new(),
            };
            while let Some(f) = it.next_if(|f| f.sig.0 != *b"RDAT") {
                d.fields.push(f.clone());
            }
            r.data.push(d);
        }
        r.tail = it.cloned().collect();
        r
    }

    pub fn encode(&self) -> Vec<Field> {
        let field = |s: &[u8; 4], d: Vec<u8>| Field::new(Sig(*s), d);
        let mut out = self.head.clone();
        if let Some(w) = self.world {
            out.push(field(b"WNAM", w.to_le_bytes().to_vec()));
        }
        for a in &self.areas {
            out.push(field(b"RPLI", a.falloff.to_le_bytes().to_vec()));
            if let Some(p) = &a.points {
                let b = p.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
                out.push(field(b"RPLD", b));
            }
        }
        for d in &self.data {
            let mut b = d.kind.to_le_bytes().to_vec();
            b.extend([d.flags, d.priority]);
            b.extend(d.pad.to_le_bytes());
            out.push(field(b"RDAT", b));
            out.extend(d.fields.iter().cloned());
        }
        out.extend(self.tail.iter().cloned());
        out
    }

    pub fn edid(&self) -> String {
        self.head
            .iter()
            .find(|f| f.sig.0 == *b"EDID")
            .map(|f| String::from_utf8_lossy(f.data.strip_suffix(b"\0").unwrap_or(&f.data)).into())
            .unwrap_or_default()
    }

    /// Whether the region touches an exterior cell (the world is not compared).
    pub fn covers(&self, x: i32, y: i32) -> bool {
        self.areas.iter().any(|a| a.covers(x, y))
    }
}

#[cfg(test)]
mod tests;
