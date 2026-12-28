//! Cell water.

use openck_esp::{Field, FormId, Sig};
use openck_plugins::{GlobalId, PluginSet};

use crate::flow::Water;
use crate::{CellKind, World};

/// The water level of an exterior cell: its own (`XCLW`) or the world's (`DNAM`, taking the parent world into account).
/// In interiors Bethesda almost never sets the water flag: `None`.
pub fn level(world: &World, set: &PluginSet, cell: GlobalId) -> Option<f32> {
    let CellKind::Exterior { world: w, .. } = world.cells.get(&cell)?.kind else { return None };
    let (_, r) = set.winner(cell)?;
    let f = r.fields().ok()?;
    let get = |f: &[openck_esp::Field], s: &[u8; 4]| f.iter().find(|x| x.sig.0 == *s).map(|x| x.data.to_vec());
    let num = |d: &[u8], at: usize| d.get(at..at + 4).map(|b| f32::from_le_bytes(b.try_into().unwrap()));
    // Bit 1 means the cell has water.
    if get(&f, b"DATA").and_then(|d| d.first().copied()).unwrap_or(0) & 2 == 0 {
        return None;
    }
    // "Same as the world" is written as a huge number.
    if let Some(h) = get(&f, b"XCLW").and_then(|d| num(&d, 0)).filter(|h| h.abs() < 1e6) {
        return Some(h);
    }
    let mut w = w;
    for _ in 0..16 {
        let (q, r) = set.winner(w)?;
        let f = r.fields().ok()?;
        let up = get(&f, b"WNAM").and_then(|d| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?))).filter(|x| *x != 0);
        let inherit = get(&f, b"PNAM").and_then(|d| d.first().copied()).unwrap_or(0) & 1 != 0;
        match up {
            Some(x) if inherit => w = set.to_global(q, openck_esp::FormId(x)),
            _ => return get(&f, b"DNAM").and_then(|d| num(&d, 4)).filter(|h| h.is_finite()),
        }
    }
    None
}

/// The water of an exterior cell: the form of the cell (`XCWT`) or of the world (`NAM2`, taking the parent world into
/// account). `None` for a cell without water or a form that is not there.
pub fn of_cell(world: &World, set: &PluginSet, cell: GlobalId) -> Option<Water> {
    let form = form_of(world, set, cell)?;
    let (_, r) = set.winner(form).filter(|(_, r)| r.sig() == Sig(*b"WATR"))?;
    let f = r.fields().ok()?;
    Some(Water::new(form, get(&f, b"FNAM").unwrap_or_default(), get(&f, b"DNAM").unwrap_or_default()))
}

fn get<'a>(f: &'a [Field], s: &[u8; 4]) -> Option<&'a [u8]> {
    f.iter().find(|x| x.sig.0 == *s).map(|x| &x.data[..])
}

/// The water type of an exterior cell, see [`of_cell`].
pub fn form_of(world: &World, set: &PluginSet, cell: GlobalId) -> Option<GlobalId> {
    let id = |q: usize, f: &[Field], s: &[u8; 4]| {
        let id = u32::from_le_bytes(get(f, s)?.get(..4)?.try_into().ok()?);
        (id != 0).then(|| set.to_global(q, FormId(id)))
    };
    let CellKind::Exterior { world: mut w, .. } = world.cells.get(&cell)?.kind else { return None };
    let (q, r) = set.winner(cell)?;
    let f = r.fields().ok()?;
    if get(&f, b"DATA").and_then(|d| d.first().copied()).unwrap_or(0) & 2 == 0 {
        return None;
    }
    let mut form = id(q, &f, b"XCWT");
    for _ in 0..16 {
        if form.is_some() {
            break;
        }
        let (q, r) = set.winner(w)?;
        let f = r.fields().ok()?;
        // Bit 3 of PNAM is "Use Water Data".
        let inherit = get(&f, b"PNAM").and_then(|d| d.first().copied()).unwrap_or(0) & 8 != 0;
        match id(q, &f, b"WNAM") {
            Some(up) if inherit => w = up,
            _ => form = Some(id(q, &f, b"NAM2")?),
        }
    }
    form
}

/// How a water type looks: the numbers its shader takes (docs/ck/render-window.md).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterLook {
    /// 0..1.
    pub shallow: [f32; 3],
    pub deep: [f32; 3],
    pub reflection: [f32; 3],
    /// How much of the surroundings is in the reflection; the rest of it is its own colour.
    pub reflectivity: f32,
    /// What is reflected looking straight down.
    pub fresnel: f32,
    /// How far the normal of the waves turns the reflection.
    pub bend: f32,
    /// Near and far of the murk and its power.
    pub murk: [f32; 3],
    /// How much the depth has to do with the reflection, the refraction, the waves and the specular.
    pub by_depth: [f32; 4],
    /// Power and magnitude of the sun's reflection, then of its sparkle.
    pub sun: [f32; 4],
    /// By layer: how many units a texture takes, how high the waves are, where they go (degrees) and how fast.
    pub scale: [f32; 3],
    pub amplitude: [f32; 3],
    pub wind: [f32; 3],
    pub speed: [f32; 3],
    /// Normal maps of the layers, as in the record.
    pub noise: [String; 3],
}

impl Default for WaterLook {
    /// For water whose record is not there.
    fn default() -> Self {
        WaterLook {
            shallow: [0.16, 0.27, 0.32],
            deep: [0.05, 0.1, 0.13],
            reflection: [0.4, 0.48, 0.52],
            reflectivity: 0.5,
            fresnel: 0.1,
            bend: 0.5,
            murk: [0.0, 1000.0, 1.0],
            by_depth: [0.0, 0.0, 0.0, 0.0],
            sun: [50.0, 0.0, 50.0, 0.0],
            scale: [1000.0; 3],
            amplitude: [0.0; 3],
            wind: [0.0; 3],
            speed: [0.0; 3],
            noise: Default::default(),
        }
    }
}

impl WaterLook {
    /// From the fields of a WATR; a number that is not there is taken from the default look.
    pub fn of(fields: &[Field]) -> WaterLook {
        let d = get(fields, b"DNAM").unwrap_or_default();
        let base = WaterLook::default();
        let num = |at: usize, or: f32| d.get(at..at + 4).map_or(or, |b| f32::from_le_bytes(b.try_into().unwrap()));
        let num = |at: usize, or: f32| Some(num(at, or)).filter(|v| v.is_finite()).unwrap_or(or);
        let color = |at: usize, or: [f32; 3]| d.get(at..at + 3).map_or(or, |c| std::array::from_fn(|i| f32::from(c[i]) / 255.0));
        let three = |at: usize, or: [f32; 3]| std::array::from_fn(|i| num(at + 4 * i, or[i]));
        let text = |sig: &[u8; 4]| get(fields, sig).map(|b| String::from_utf8_lossy(b).trim_end_matches('\0').to_string()).unwrap_or_default();
        WaterLook {
            shallow: color(40, base.shallow),
            deep: color(44, base.deep),
            reflection: color(48, base.reflection),
            reflectivity: num(20, base.reflectivity),
            fresnel: num(24, base.fresnel),
            bend: num(196, base.bend),
            murk: [num(32, base.murk[0]), num(36, base.murk[1]), num(132, base.murk[2])],
            by_depth: std::array::from_fn(|i| num(208 + 4 * i, base.by_depth[i])),
            sun: [num(16, base.sun[0]), num(204, base.sun[1]), num(224, base.sun[2]), num(200, base.sun[3])],
            scale: three(172, base.scale),
            amplitude: three(184, base.amplitude),
            wind: three(100, base.wind),
            speed: three(112, base.speed),
            noise: [text(b"NAM2"), text(b"NAM3"), text(b"NAM4")],
        }
    }

    /// The far end of the murk and its length, as the CK mends them: neither is nothing.
    pub fn depths(&self) -> [f32; 2] {
        let long = self.murk[1] - self.murk[0];
        [self.murk[1].max(1.0), if long == 0.0 { 1e-5 } else { long }]
    }
}

/// The look of a WATR; `None` if there is no such record.
pub fn look_of(set: &PluginSet, form: GlobalId) -> Option<WaterLook> {
    let (_, r) = set.winner(form).filter(|(_, r)| r.sig() == Sig(*b"WATR"))?;
    Some(WaterLook::of(&r.fields().ok()?))
}

/// The LOD water of a world (`NAM3`), taking the parent world into account.
pub fn lod_form(set: &PluginSet, mut w: GlobalId) -> Option<GlobalId> {
    for _ in 0..16 {
        let (q, r) = set.winner(w)?;
        let f = r.fields().ok()?;
        let id = |s: &[u8; 4]| {
            let id = u32::from_le_bytes(get(&f, s)?.get(..4)?.try_into().ok()?);
            (id != 0).then(|| set.to_global(q, FormId(id)))
        };
        // Bit 1 of PNAM is "Use LOD Data".
        match id(b"WNAM") {
            Some(up) if get(&f, b"PNAM").and_then(|d| d.first().copied()).unwrap_or(0) & 2 != 0 => w = up,
            _ => return id(b"NAM3"),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks() {
        let mut d = vec![0u8; 232];
        let mut put = |at: usize, v: f32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        for (at, v) in [(16, 40.0), (20, 0.75), (24, 0.2), (32, 5.0), (36, 105.0), (132, 1.5), (176, 700.0), (192, 0.25), (196, 0.6), (204, 3.0), (208, 0.1), (220, 0.4), (104, 90.0), (120, 2.0)] {
            put(at, v);
        }
        put(172, f32::NAN);
        d[40..52].copy_from_slice(&[255, 0, 51, 0, 0, 255, 0, 0, 0, 0, 255, 0]);
        let field = |s: &[u8; 4], d: &[u8]| Field { sig: Sig(*s), data: d.to_vec().into() };
        let l = WaterLook::of(&[field(b"DNAM", &d), field(b"NAM3", b"Water\\b.dds\0")]);
        assert_eq!((l.shallow, l.deep, l.reflection), ([1.0, 0.0, 0.2], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
        assert_eq!((l.reflectivity, l.fresnel, l.bend, l.murk), (0.75, 0.2, 0.6, [5.0, 105.0, 1.5]));
        assert_eq!((l.by_depth, l.sun), ([0.1, 0.0, 0.0, 0.4], [40.0, 3.0, 0.0, 0.0]));
        assert_eq!((l.scale, l.amplitude, l.wind, l.speed), ([1000.0, 700.0, 0.0], [0.0, 0.0, 0.25], [0.0, 90.0, 0.0], [0.0, 0.0, 2.0]));
        assert_eq!(l.noise, ["", "Water\\b.dds", ""]);
        assert_eq!(l.depths(), [105.0, 100.0]);
        assert_eq!(WaterLook { murk: [0.5, 0.5, 1.0], ..l }.depths(), [1.0, 1e-5]);
        // An empty record is the default one, but for the colours nothing is lost.
        assert_eq!(WaterLook::of(&[]), WaterLook::default());
    }
}
