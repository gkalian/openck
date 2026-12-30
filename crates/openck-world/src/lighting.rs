//! Interior lighting: the cell's `XCLL`, the `LTMP` template (LGTM) and the result after inheritance,
//! docs/formats/world.md#освещение-ячейки.

use openck_esp::Field;
use openck_plugins::{GlobalId, PluginSet};

use crate::u32_at;

/// What the cell takes from the template (bits of the last `XCLL` field).
pub mod inherit {
    pub const AMBIENT: u32 = 1;
    pub const DIRECTIONAL: u32 = 2;
    pub const FOG_COLOR: u32 = 4;
    pub const FOG_NEAR: u32 = 8;
    pub const FOG_FAR: u32 = 0x10;
    pub const ROTATION: u32 = 0x20;
    pub const FADE: u32 = 0x40;
    pub const CLIP: u32 = 0x80;
    pub const POWER: u32 = 0x100;
    pub const FOG_MAX: u32 = 0x200;
    pub const LIGHT_FADE: u32 = 0x400;
}

/// Lighting values. Colors are RGB plus a padding byte.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lighting {
    pub ambient: [u8; 4],
    pub directional: [u8; 4],
    pub fog_near_color: [u8; 4],
    pub fog_near: f32,
    pub fog_far: f32,
    /// Directional light rotation, in degrees.
    pub rotation: [i32; 2],
    pub fade: f32,
    pub clip: f32,
    pub power: f32,
    /// Colors for six sides (X+, X−, Y+, Y−, Z+, Z−), specular.
    pub sides: [[u8; 4]; 7],
    pub fresnel: f32,
    pub fog_far_color: [u8; 4],
    pub fog_max: f32,
    /// Light fade: begin and end.
    pub light_fade: [f32; 2],
    /// [`inherit`] bits.
    pub inherits: u32,
}

const SIZE: usize = 92;

fn f32_at(d: &[u8], at: usize) -> Option<f32> {
    u32_at(d, at).map(f32::from_bits)
}

impl Lighting {
    /// `XCLL` (or `LGTM DATA`: the same layout) of full length.
    pub fn decode(d: &[u8]) -> Option<Lighting> {
        if d.len() != SIZE {
            return None;
        }
        let c = |at: usize| -> [u8; 4] { d[at..at + 4].try_into().unwrap() };
        Some(Lighting {
            ambient: c(0),
            directional: c(4),
            fog_near_color: c(8),
            fog_near: f32_at(d, 12)?,
            fog_far: f32_at(d, 16)?,
            rotation: [u32_at(d, 20)? as i32, u32_at(d, 24)? as i32],
            fade: f32_at(d, 28)?,
            clip: f32_at(d, 32)?,
            power: f32_at(d, 36)?,
            sides: std::array::from_fn(|i| c(40 + 4 * i)),
            fresnel: f32_at(d, 68)?,
            fog_far_color: c(72),
            fog_max: f32_at(d, 76)?,
            light_fade: [f32_at(d, 80)?, f32_at(d, 84)?],
            inherits: u32_at(d, 88)?,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = [self.ambient, self.directional, self.fog_near_color].concat();
        let f = |b: &mut Vec<u8>, v: f32| b.extend(v.to_le_bytes());
        f(&mut b, self.fog_near);
        f(&mut b, self.fog_far);
        self.rotation.iter().for_each(|r| b.extend(r.to_le_bytes()));
        [self.fade, self.clip, self.power].into_iter().for_each(|v| f(&mut b, v));
        self.sides.iter().for_each(|s| b.extend(s));
        f(&mut b, self.fresnel);
        b.extend(self.fog_far_color);
        [self.fog_max, self.light_fade[0], self.light_fade[1]].into_iter().for_each(|v| f(&mut b, v));
        b.extend(self.inherits.to_le_bytes());
        b
    }

    /// A lighting between two: `k` is the share of the second. The direction of the light is not mixed in the CK.
    pub fn mix(&self, to: &Lighting, k: f32) -> Lighting {
        let k = k.clamp(0.0, 1.0);
        let n = |a: f32, b: f32| a + (b - a) * k;
        let c = |a: [u8; 4], b: [u8; 4]| std::array::from_fn(|i| n(f32::from(a[i]), f32::from(b[i])).round() as u8);
        Lighting {
            ambient: c(self.ambient, to.ambient),
            directional: c(self.directional, to.directional),
            fog_near_color: c(self.fog_near_color, to.fog_near_color),
            fog_far_color: c(self.fog_far_color, to.fog_far_color),
            fog_near: n(self.fog_near, to.fog_near),
            fog_far: n(self.fog_far, to.fog_far),
            fade: n(self.fade, to.fade),
            power: n(self.power, to.power),
            fog_max: n(self.fog_max, to.fog_max),
            sides: std::array::from_fn(|i| c(self.sides[i], to.sides[i])),
            ..*to
        }
    }

    /// What the game sees: fields with an inheritance bit come from the template.
    pub fn with_template(&self, t: &Lighting) -> Lighting {
        use inherit::*;
        let mut o = *self;
        let has = |b: u32| self.inherits & b != 0;
        if has(AMBIENT) {
            (o.ambient, o.sides, o.fresnel) = (t.ambient, t.sides, t.fresnel);
        }
        if has(DIRECTIONAL) {
            o.directional = t.directional;
        }
        if has(FOG_COLOR) {
            (o.fog_near_color, o.fog_far_color) = (t.fog_near_color, t.fog_far_color);
        }
        if has(FOG_NEAR) {
            o.fog_near = t.fog_near;
        }
        if has(FOG_FAR) {
            o.fog_far = t.fog_far;
        }
        if has(ROTATION) {
            o.rotation = t.rotation;
        }
        if has(FADE) {
            o.fade = t.fade;
        }
        if has(CLIP) {
            o.clip = t.clip;
        }
        if has(POWER) {
            o.power = t.power;
        }
        if has(FOG_MAX) {
            o.fog_max = t.fog_max;
        }
        if has(LIGHT_FADE) {
            o.light_fade = t.light_fade;
        }
        o
    }
}

/// Template lighting (LGTM): `DATA`, side colors from `DALC`.
pub fn template(fields: &[Field]) -> Option<Lighting> {
    let get = |s: &[u8; 4]| fields.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
    template_of(get(b"DATA")?, get(b"DALC"))
}

/// The same from the two subrecords.
pub fn template_of(data: &[u8], sides: Option<&[u8]>) -> Option<Lighting> {
    let mut l = Lighting::decode(data)?;
    if let Some(d) = sides.filter(|d| d.len() == 32) {
        l.sides = std::array::from_fn(|i| d[4 * i..4 * i + 4].try_into().unwrap());
        l.fresnel = f32_at(d, 28)?;
    }
    Some(l)
}

/// A finding about a cell's lighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// An interior without `XCLL`: black.
    None,
    /// `XCLL` length is not 92: a record of an old version.
    Size(usize),
    /// Something is inherited, but there is no template.
    NoTemplate,
    /// `LTMP` does not point to an LGTM.
    BadTemplate(GlobalId),
    /// A template of an old version: the values cannot be read.
    OldTemplate(GlobalId),
    /// The near fog boundary is farther than the far one.
    Fog,
}

/// Interior lighting from the winning record: its own, the template and findings. `None` means not an interior, or no
/// record.
pub fn of_cell(set: &PluginSet, cell: GlobalId) -> Option<(Option<Lighting>, Option<Lighting>, Vec<Problem>)> {
    let (p, r) = set.winner(cell)?;
    let f = r.fields().ok()?;
    let get = |s: &[u8; 4]| f.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
    if get(b"DATA").and_then(|d| d.first()).is_none_or(|b| b & 1 == 0) {
        return None;
    }
    let mut out = Vec::new();
    let own = match get(b"XCLL") {
        None => {
            out.push(Problem::None);
            None
        }
        Some(d) => {
            let l = Lighting::decode(d);
            if l.is_none() {
                out.push(Problem::Size(d.len()));
            }
            l
        }
    };
    let link = get(b"LTMP").and_then(|d| u32_at(d, 0)).filter(|x| *x != 0);
    let g = link.map(|x| set.to_global(p, openck_esp::FormId(x)));
    let rec = g.and_then(|g| set.winner(g)).filter(|(_, r)| r.sig().0 == *b"LGTM");
    let t = rec.and_then(|(_, r)| template(&r.fields().ok()?));
    match (g, &t) {
        (Some(g), None) if rec.is_some() => out.push(Problem::OldTemplate(g)),
        (Some(g), None) => out.push(Problem::BadTemplate(g)),
        (None, _) if own.is_some_and(|l| l.inherits != 0) => out.push(Problem::NoTemplate),
        _ => {}
    }
    let eff = own.map(|l| t.map_or(l, |t| l.with_template(&t)));
    if eff.is_some_and(|l| l.fog_near > l.fog_far) {
        out.push(Problem::Fog);
    }
    Some((eff, t, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_two_rooms() {
        let a = Lighting { ambient: [0, 100, 200, 0], sides: [[40; 4]; 7], fog_far: 100.0, rotation: [10, 20], ..Lighting::default() };
        let b = Lighting { ambient: [100, 0, 200, 0], fog_far: 300.0, rotation: [50, 60], ..Lighting::default() };
        let m = a.mix(&b, 0.25);
        assert_eq!((m.ambient, m.fog_far, m.rotation), ([25, 75, 200, 0], 150.0, [50, 60]));
        assert_eq!(m.sides, [[30; 4]; 7]);
        assert_eq!((a.mix(&b, 2.0), a.mix(&b, -1.0).fog_far), (b, 100.0));
    }

    #[test]
    fn inherit_only_marked() {
        let mut d: Vec<u8> = (0..SIZE as u8).collect();
        d[88..].copy_from_slice(&(inherit::FOG_FAR | inherit::AMBIENT).to_le_bytes());
        let l = Lighting::decode(&d).unwrap();
        assert_eq!(l.encode(), d);
        let t = Lighting { fog_far: 7.0, ambient: [9; 4], fog_near: 5.0, ..Lighting::default() };
        let e = l.with_template(&t);
        assert_eq!((e.fog_far, e.ambient, e.fog_near.to_bits()), (7.0, [9; 4], l.fog_near.to_bits()));
        assert!(Lighting::decode(&d[..64]).is_none());
    }
}
