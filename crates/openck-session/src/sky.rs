//! The sky over a cell (docs/ck/sky.md): which weather there is, and what it looks like at a time of the day. No drawing.

use openck_esp::{Field, FormId};
use openck_plugins::GlobalId;
use openck_world::CellKind;
use openck_world::region::{Region, data_kind};

use crate::folders::{find, u32_at};
use crate::{Session, texture_path};

/// The engine's own climate and weather, for a world that has none.
const DEFAULT_CLIMATE: GlobalId = GlobalId(0x15F);
const DEFAULT_WEATHER: GlobalId = GlobalId(0x15E);
/// When the sunrise begins and ends and the sunset does, if the climate does not tell.
const CLIMATE_TIMES: [f32; 4] = [6.0, 10.0, 17.0, 20.0];

/// Places of the colours in NAM0.
pub mod sky_color {
    pub const UPPER: usize = 0;
    pub const FOG_NEAR: usize = 1;
    pub const AMBIENT: usize = 3;
    pub const SUNLIGHT: usize = 4;
    pub const SUN: usize = 5;
    pub const STARS: usize = 6;
    pub const LOWER: usize = 7;
    pub const HORIZON: usize = 8;
    pub const FOG_FAR: usize = 12;
    pub const SUN_GLARE: usize = 15;
}
const COLORS: usize = 17;
pub const CLOUD_LAYERS: usize = 32;

type Rgb = [f32; 3];

/// The hours at which the sunrise begins and ends, then the sunset, and the textures of the sun.
#[derive(Clone, Debug, PartialEq)]
pub struct Climate {
    pub times: [f32; 4],
    pub sun: String,
    pub glare: String,
}

impl Default for Climate {
    fn default() -> Self {
        Climate { times: CLIMATE_TIMES, sun: "textures/sky/sun.dds".into(), glare: "textures/sky/sunglare.dds".into() }
    }
}

impl Climate {
    fn of(f: &[Field]) -> Climate {
        let old = Climate::default();
        let path = |sig: &[u8; 4], other: String| {
            let p = find(f, sig).map(|x| String::from_utf8_lossy(&x.data).trim_end_matches('\0').to_string());
            p.filter(|p| !p.is_empty()).map_or(other, |p| texture_path(&p))
        };
        // Tens of minutes.
        let times = find(f, b"TNAM").and_then(|x| x.data.first_chunk::<4>()).map(|t| t.map(|b| f32::from(b) / 6.0));
        Climate { times: times.filter(|t| t.is_sorted()).unwrap_or(old.times), sun: path(b"FNAM", old.sun), glare: path(b"GNAM", old.glare) }
    }
}

/// A layer of clouds at all four times.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudLayer {
    /// The mesh of `clouds.nif` it is on.
    pub layer: usize,
    pub texture: String,
    pub color: [Rgb; 4],
    pub alpha: [f32; 4],
    /// Turns of the texture in a second.
    pub speed: [f32; 2],
}

/// A weather at all four times: sunrise, day, sunset, night.
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherLook {
    pub colors: [[Rgb; 4]; COLORS],
    /// DALC: the ambient light of each time by the way it goes: X+, X−, Y+, Y−, Z+, Z−.
    pub sides: [[Rgb; 6]; 4],
    pub clouds: Vec<CloudLayer>,
    /// FNAM: near and far by day and by night, the powers, the most it covers.
    pub fog: [f32; 8],
    /// How strong the wind is, 0..1, and where it goes, degrees from the east to the north.
    pub wind: [f32; 2],
    /// What falls (MNAM); it is another record, so [`WeatherLook::of`] leaves it empty.
    pub falls: Option<Precipitation>,
}

/// Rain or snow (SPGD).
#[derive(Clone, Debug, PartialEq)]
pub struct Precipitation {
    pub texture: String,
    /// Units a second, down.
    pub gravity: f32,
    /// Degrees a second.
    pub spin: f32,
    pub size: [f32; 2],
    /// The least and the most a particle is shifted.
    pub offset: [f32; 2],
    /// The range of the turn at the beginning, degrees.
    pub turn: f32,
    /// Pictures in the texture.
    pub tiles: [u32; 2],
    pub snow: bool,
    /// The cube they fill.
    pub cube: f32,
    pub density: f32,
}

impl Precipitation {
    /// From the subrecords of an SPGD. As in the CK, no density is one, and no texture is the smoke's.
    pub fn of(fields: &[Field]) -> Precipitation {
        let d = find(fields, b"DATA").map_or(&[][..], |f| &f.data[..]);
        let real = |i: usize| u32_at(d, i * 4).map(f32::from_bits).filter(|x| x.is_finite()).unwrap_or(0.0);
        let whole = |i: usize| u32_at(d, i * 4).unwrap_or(0);
        let path = find(fields, b"ICON").map(|f| String::from_utf8_lossy(&f.data).trim_end_matches('\0').to_string()).unwrap_or_default();
        Precipitation {
            texture: texture_path(if path.is_empty() { "effects/FXSmokeSoftSub.dds" } else { &path }),
            gravity: real(0),
            spin: real(1),
            size: [real(2), real(3)],
            offset: [real(4), real(5)],
            turn: real(6),
            tiles: [whole(7), whole(8)].map(|n| n.clamp(1, 64)),
            snow: whole(9) == 1,
            cube: whole(10) as f32,
            density: if real(11).abs() < 1e-4 { 1.0 } else { real(11) },
        }
    }
}

/// How much of each of the four times there is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayPart(pub [f32; 4]);

impl DayPart {
    /// One of the four times alone.
    pub fn only(time: usize) -> DayPart {
        DayPart(std::array::from_fn(|i| if i == time { 1.0 } else { 0.0 }))
    }

    /// The hour `t`, as the CK blends it: a sunrise is at its fullest in the middle between its beginning and its end,
    /// before that it mixes with the night and after that with the day; so is a sunset the other way round.
    pub fn at(t: f32, times: [f32; 4]) -> DayPart {
        let [rise, risen, set, dark] = times;
        let mut w = [0.0; 4];
        let mut mix = |from: f32, to: f32, main: usize, before: usize, after: usize| {
            let half = (to - from) * 0.5;
            let away = t - (from + half);
            let k = (1.0 - away.abs() / half).clamp(0.0, 1.0);
            w[main] = k;
            w[if away <= 0.0 { before } else { after }] = 1.0 - k;
        };
        match t {
            _ if t > rise && t < risen => mix(rise, risen, 0, 3, 1),
            _ if t >= risen && t <= set => w[1] = 1.0,
            _ if t > set && t < dark => mix(set, dark, 2, 1, 3),
            _ => w[3] = 1.0,
        }
        DayPart(w)
    }

    pub fn number(self, v: [f32; 4]) -> f32 {
        self.0.iter().zip(v).map(|(k, x)| k * x).sum()
    }

    pub fn color(self, v: [Rgb; 4]) -> Rgb {
        std::array::from_fn(|c| self.number(v.map(|x| x[c])))
    }

    /// How much of the day there is against the night, for what has only these two.
    pub fn day(self) -> f32 {
        1.0 - self.0[3]
    }
}

impl WeatherLook {
    /// From the subrecords of a WTHR.
    pub fn of(fields: &[Field]) -> WeatherLook {
        let data = |sig: &[u8; 4]| find(fields, sig).map_or(&[][..], |f| &f.data[..]);
        let rgb = |d: &[u8], at: usize| d.get(at..at + 3).map_or([0.0; 3], |c| [c[0], c[1], c[2]].map(|x| f32::from(x) / 255.0));
        let real = |d: &[u8], at: usize| u32_at(d, at).map(f32::from_bits).filter(|x| x.is_finite());
        let (nam0, pnam, jnam) = (data(b"NAM0"), data(b"PNAM"), data(b"JNAM"));
        let off = u32_at(data(b"NAM1"), 0).unwrap_or(0);
        // 127 stands still.
        let speed = |sig: &[u8; 4], i: usize| data(sig).get(i).map_or(0.0, |b| (f32::from(*b) - 127.0) / 1270.0);
        let clouds = (0..CLOUD_LAYERS).filter(|i| off >> i & 1 == 0).filter_map(|i| {
            let path = find(fields, &[b'0' + i as u8, b'0', b'T', b'X'])?;
            let path = String::from_utf8_lossy(&path.data).trim_end_matches('\0').to_string();
            Some(CloudLayer {
                layer: i,
                texture: texture_path(&path),
                color: std::array::from_fn(|t| rgb(pnam, (i * 4 + t) * 4)),
                alpha: std::array::from_fn(|t| real(jnam, (i * 4 + t) * 4).unwrap_or(1.0).clamp(0.0, 1.0)),
                speed: [speed(b"QNAM", i), speed(b"RNAM", i)],
            })
        });
        let dalc: Vec<&Field> = fields.iter().filter(|f| f.sig.0 == *b"DALC").collect();
        WeatherLook {
            sides: std::array::from_fn(|t| std::array::from_fn(|i| rgb(dalc.get(t).map_or(&[][..], |f| &f.data[..]), i * 4))),
            colors: std::array::from_fn(|c| std::array::from_fn(|t| rgb(nam0, (c * 4 + t) * 4))),
            clouds: clouds.filter(|c| !c.texture.is_empty()).collect(),
            fog: std::array::from_fn(|i| real(data(b"FNAM"), i * 4).unwrap_or(0.0)),
            wind: [data(b"DATA").first().map_or(0.0, |b| f32::from(*b) / 255.0), data(b"DATA").get(17).map_or(0.0, |b| f32::from(*b) / 255.0 * 360.0)],
            falls: None,
        }
    }

    pub fn color(&self, which: usize, part: DayPart) -> Rgb {
        part.color(self.colors[which])
    }

    pub fn sides_at(&self, part: DayPart) -> [Rgb; 6] {
        std::array::from_fn(|i| part.color(self.sides.map(|s| s[i])))
    }

    /// Near, far, the power and the most it covers.
    pub fn fog_at(&self, part: DayPart) -> [f32; 4] {
        let k = part.day();
        let mix = |day: usize, night: usize| self.fog[day] * k + self.fog[night] * (1.0 - k);
        [mix(0, 2), mix(1, 3), mix(4, 5), mix(6, 7)]
    }
}

/// Where the sun is at the hour `t`: towards it, not of unit length. It goes from the east to the west, a little to the
/// north, and is highest at noon (the CK's fSunXExtreme and fSunYExtreme); at night it is below.
pub fn sun_at(t: f32, times: [f32; 4]) -> [f32; 3] {
    const X: f32 = 400.0;
    const Y: f32 = 25.0;
    /// fSunAlphaTransTime.
    const TRANSITION: f32 = 2.0;
    let rise = (times[0] + times[1] - TRANSITION) * 0.5;
    let set = (times[2] + times[3] + TRANSITION) * 0.5;
    let night = (24.0 - (set - rise)).max(0.01);
    let x = match t {
        _ if t > rise && t < set => 1.0 - 2.0 * (t - rise) / (set - rise),
        _ if t >= set => 2.0 * (t - set) / night - 1.0,
        _ => 2.0 * (t + 24.0 - set) / night - 1.0,
    } * X;
    let z = X - x.abs();
    [x, Y, if t > rise && t < set { z } else { -z }]
}

/// Towards the light at the hour `t`, not of unit length: it goes with the sun, by night the other way, but is always as
/// high (the CK's fSunDirXExtreme and fSunZExtreme).
pub fn sunlight_at(t: f32, times: [f32; 4]) -> [f32; 3] {
    let [x, y, _] = sun_at(t, times);
    [x, y, 100.0]
}

/// How much of the sun there is at the hour `t`: it comes and goes in two hours about the middles of the sunrise and of the
/// sunset.
pub fn sun_seen(t: f32, times: [f32; 4]) -> f32 {
    let (rise, set) = ((times[0] + times[1]) * 0.5, (times[2] + times[3]) * 0.5);
    ((t - rise + 1.0) * 0.5).min((set + 1.0 - t) * 0.5).clamp(0.0, 1.0)
}

/// The sky of a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneSky {
    pub weather: GlobalId,
    pub climate: Climate,
    pub look: WeatherLook,
    pub images: [Option<crate::ImageSpace>; 4],
}

impl Session {
    /// The sky over an exterior cell; `None` for an interior or where there is no weather at all.
    ///
    /// ⚠ The weather is the likeliest one, so that the picture stays the same: the CK draws lots among those of the
    /// region, then of the climate.
    pub fn scene_sky(&self, cell: GlobalId) -> Option<SceneSky> {
        let CellKind::Exterior { world, .. } = self.world()?.cells.get(&cell)?.kind else { return None };
        let climate = self.climate_of(world).unwrap_or(DEFAULT_CLIMATE);
        let fields = self.shown_fields(climate);
        let own = fields.as_ref().map(|(_, f)| Climate::of(f));
        let from_climate = || {
            let (p, f) = fields.as_ref()?;
            let rows = find(f, b"WLST")?.data.as_chunks::<12>().0.iter();
            self.likeliest(*p, rows.filter_map(|r| Some((u32_at(r, 0)?, u32_at(r, 4)?, u32_at(r, 8)?))))
        };
        let all = [self.region_weather(cell), from_climate(), Some(DEFAULT_WEATHER)];
        let (weather, look) = all.into_iter().flatten().find_map(|w| {
            let (p, r) = self.shown(w).filter(|(_, r)| &r.sig().0 == b"WTHR")?;
            let f = r.fields().ok()?;
            let falls = find(&f, b"MNAM").and_then(|x| u32_at(&x.data, 0)).filter(|x| *x != 0);
            let falls = falls.and_then(|x| self.precipitation(self.set.to_global(p, FormId(x))));
            Some((w, WeatherLook { falls, ..WeatherLook::of(&f) }))
        })?;
        Some(SceneSky { weather, climate: own.unwrap_or_default(), look, images: self.weather_images(weather) })
    }

    /// `None`: there is no such SPGD.
    pub fn precipitation(&self, g: GlobalId) -> Option<Precipitation> {
        let (_, r) = self.shown(g).filter(|(_, r)| &r.sig().0 == b"SPGD")?;
        Some(Precipitation::of(&r.fields().ok()?))
    }

    /// CNAM of the world, or of its parent if it takes the climate from there.
    fn climate_of(&self, mut world: GlobalId) -> Option<GlobalId> {
        const USE_CLIMATE: u8 = 0x10;
        for _ in 0..16 {
            let (p, f) = self.shown_fields(world)?;
            let id = |sig: &[u8; 4]| find(&f, sig).and_then(|x| u32_at(&x.data, 0)).filter(|x| *x != 0).map(|x| self.set.to_global(p, FormId(x)));
            let inherit = find(&f, b"PNAM").and_then(|x| x.data.first().copied()).unwrap_or(0) & USE_CLIMATE != 0;
            match id(b"WNAM") {
                Some(up) if inherit => world = up,
                _ => return id(b"CNAM"),
            }
        }
        None
    }

    /// The likeliest of (weather, chance, global) in the numbering of plugin `p`.
    fn likeliest(&self, p: usize, rows: impl Iterator<Item = (u32, u32, u32)>) -> Option<GlobalId> {
        let mut best: Option<(f32, GlobalId)> = None;
        for (weather, chance, global) in rows.filter(|r| r.0 != 0) {
            let chance = Some(global).filter(|g| *g != 0).and_then(|g| self.global_value(self.set.to_global(p, FormId(g)))).unwrap_or(chance as f32);
            if best.is_none_or(|b| chance > b.0) {
                best = Some((chance, self.set.to_global(p, FormId(weather))));
            }
        }
        best.map(|b| b.1)
    }

    /// The weather of the region of the highest priority among those of the cell that have one.
    fn region_weather(&self, cell: GlobalId) -> Option<GlobalId> {
        let (p, f) = self.shown_fields(cell)?;
        let mut best: Option<(u8, GlobalId)> = None;
        for id in find(&f, b"XCLR")?.data.as_chunks::<4>().0 {
            let g = self.set.to_global(p, FormId(u32::from_le_bytes(*id)));
            let Some((q, f)) = self.shown_fields(g) else { continue };
            for d in Region::decode(&f).data.iter().filter(|d| d.kind == data_kind::WEATHER) {
                let rows = d.weathers().unwrap_or_default();
                let found = self.likeliest(q, rows.iter().map(|w| (w.weather, w.chance, w.global)));
                if let Some(w) = found.filter(|_| best.is_none_or(|b| d.priority > b.0)) {
                    best = Some((d.priority, w));
                }
            }
        }
        best.map(|b| b.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_esp::Sig;

    const TIMES: [f32; 4] = [5.0, 9.0, 17.0, 21.0];

    #[test]
    fn parts_of_the_day() {
        let at = |t| DayPart::at(t, TIMES).0;
        assert_eq!(at(0.0), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(at(6.0), [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(at(7.0), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(at(8.0), [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(at(12.0), [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(at(18.0), [0.0, 0.5, 0.5, 0.0]);
        assert_eq!(at(20.0), [0.0, 0.0, 0.5, 0.5]);
        assert_eq!(at(24.0), [0.0, 0.0, 0.0, 1.0]);
        // A climate whose sunrise takes no time does not divide by zero.
        assert!(DayPart::at(6.0, [6.0, 6.0, 18.0, 18.0]).0.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn sun_goes_west() {
        let at = |t| sun_at(t, TIMES);
        assert!(at(8.0)[0] > 0.0 && at(8.0)[2] > 0.0);
        assert!(at(13.0)[0].abs() < 1.0 && at(13.0)[2] > 399.0);
        assert!(at(18.0)[0] < 0.0 && at(18.0)[2] > 0.0);
        assert!(at(1.0)[2] < 0.0 && at(23.0)[2] < 0.0);
        assert_eq!([3.0, 7.0, 13.0, 19.0, 21.0].map(|t| sun_seen(t, TIMES)), [0.0, 0.5, 1.0, 0.5, 0.0]);
        // The light is as high at any hour and goes back by night.
        assert_eq!(sunlight_at(8.0, TIMES), [at(8.0)[0], 25.0, 100.0]);
        assert_eq!(sunlight_at(1.0, TIMES), [at(1.0)[0], 25.0, 100.0]);
        // No jump at midnight.
        assert!((at(0.0)[0] - at(24.0)[0]).abs() < 0.01);
    }

    #[test]
    fn weather_from_bytes() {
        let mut nam0 = vec![0; COLORS * 16];
        nam0[(sky_color::LOWER * 4 + 1) * 4] = 255;
        let mut jnam = vec![0; CLOUD_LAYERS * 16];
        jnam[16 + 4..16 + 8].copy_from_slice(&0.5f32.to_le_bytes());
        let fog: Vec<u8> = [1.0f32, 100.0, 3.0, 300.0, 0.5, 1.0, 0.8, 0.9].iter().flat_map(|f| f.to_le_bytes()).collect();
        let field = |s: &[u8; 4], d: Vec<u8>| Field::new(Sig(*s), d);
        let mut q = vec![127; 32];
        q[1] = 254;
        let f = [
            field(b"00TX", b"Sky\\A.dds\0".to_vec()),
            field(b"10TX", b"Sky\\B.dds\0".to_vec()),
            field(b"QNAM", q),
            field(b"JNAM", jnam),
            field(b"NAM0", nam0),
            field(b"FNAM", fog),
            field(b"NAM1", vec![1, 0, 0, 0]),
            field(b"DALC", vec![0; 32]),
            field(b"DALC", [vec![0; 20], vec![255; 12]].concat()),
            field(b"DATA", [vec![51], vec![0; 16], vec![255, 0]].concat()),
        ];
        let w = WeatherLook::of(&f);
        assert_eq!(w.color(sky_color::LOWER, DayPart::only(1)), [1.0, 0.0, 0.0]);
        assert_eq!(w.sides_at(DayPart([0.5, 0.5, 0.0, 0.0])), [[0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.5; 3]]);
        assert_eq!(w.clouds.len(), 1, "the first layer is switched off");
        assert_eq!((w.clouds[0].layer, w.clouds[0].texture.as_str(), w.clouds[0].alpha[1]), (1, "textures/sky/b.dds", 0.5));
        assert!((w.clouds[0].speed[0] - 0.1).abs() < 1e-6);
        assert_eq!(w.fog_at(DayPart([0.0, 0.5, 0.0, 0.5])), [2.0, 200.0, 0.75, 0.85]);
        assert_eq!((w.wind, w.falls), ([0.2, 360.0], None));
        assert!(WeatherLook::of(&[]).clouds.is_empty());
    }

    #[test]
    fn rain_and_snow() {
        let data = |kind: u32, density: f32| -> Vec<u8> {
            let real = |v: f32| v.to_bits();
            [real(1300.0), real(90.0), real(2.0), real(60.0), real(-5.0), real(5.0), real(45.0), 0, 4, kind, 1000, real(density)].iter().flat_map(|x| x.to_le_bytes()).collect()
        };
        let field = |s: &[u8; 4], d: Vec<u8>| Field::new(Sig(*s), d);
        let p = Precipitation::of(&[field(b"DATA", data(1, 3.0)), field(b"ICON", b"Effects\\Snow.dds\0".to_vec())]);
        assert_eq!((p.texture.as_str(), p.gravity, p.spin, p.size, p.offset, p.turn), ("textures/effects/snow.dds", 1300.0, 90.0, [2.0, 60.0], [-5.0, 5.0], 45.0));
        assert_eq!((p.tiles, p.snow, p.cube, p.density), ([1, 4], true, 1000.0, 3.0));
        let p = Precipitation::of(&[field(b"DATA", data(0, 0.0))]);
        assert_eq!((p.texture.as_str(), p.snow, p.density), ("textures/effects/fxsmokesoftsub.dds", false, 1.0));
    }
}
