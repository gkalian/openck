//! Which model a form shows (the Preview Window, later the Render Window): the NIF path and the texture sets that
//! replace the model's own textures (MODS and its siblings).

use openck_esp::{Field, FormId, Sig};
use openck_plugins::GlobalId;

use crate::{Form, Result, Session};
use crate::folders::{find, model_path, u32_at};
use crate::uses::is_placed;

/// A model with its alternate textures. The path is lowercase with `/`, from the data folder: `meshes/…`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModelRef {
    pub path: String,
    pub textures: Vec<AltTextures>,
    /// Shapes of which the part in a biped slot is not drawn: hair under a helmet.
    pub hidden: (Vec<String>, u16),
    /// Part of an actor.
    pub body: Option<Box<BodyLook>>,
    /// Its own sequences move it in the Preview Window: nobody else has this one.
    pub plays: bool,
}

/// What an actor does to the models of its body.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BodyLook {
    /// The colour of the skin, bits of f32; none leaves the model's own.
    pub tone: Option<[u32; 3]>,
    /// Textures of the skin by NIF slot, as in [`AltTextures`].
    pub skin: [String; 8],
    /// The weight in hundredths: the shape is between the models `_0` and `_1`.
    pub weight: Option<u32>,
    /// The skeleton of the race; empty leaves the bones of the model's file.
    pub skeleton: String,
    /// Not 0 for models that move: whose they are, so that nobody else has them.
    pub live: u32,
    /// The bone that holds what is not skinned if its file does not name one: a shield, a weapon. Empty leaves it at the
    /// origin.
    pub holder: &'static str,
}

/// A texture set for one shape of the model.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AltTextures {
    /// The shape's name in the NIF.
    pub shape: String,
    /// The shape's index in the NIF: tells apart shapes with one name.
    pub index: i32,
    /// Texture paths by NIF slot, as `textures/…`; empty where the set gives nothing.
    pub slots: [String; 8],
}

/// An entry of MODS as a form keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alternate {
    /// The shape's name as it is in the file: it goes back byte for byte.
    pub shape: Vec<u8>,
    pub set: GlobalId,
    pub index: i32,
}

impl Alternate {
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.shape).trim_end_matches('\0').to_string()
    }
}

/// Which of the entries (name and index) is for the shape `name` with this index. Shapes may share a name: then the
/// index decides, and without a match by it the first one of the name is taken.
pub fn alternate_for<'a>(entries: impl Iterator<Item = (&'a str, i32)> + Clone, name: &str, index: i32) -> Option<usize> {
    let mut same = entries.enumerate().filter(|(_, e)| e.0.eq_ignore_ascii_case(name));
    same.clone().find(|(_, e)| e.1 == index).or_else(|| same.next()).map(|(i, _)| i)
}

impl ModelRef {
    /// A model by its path under `Data\Meshes` (a leading `meshes\` is allowed).
    pub fn file(path: &str) -> ModelRef {
        let path = model_path(path).to_lowercase().replace('\\', "/");
        ModelRef { path: if path.is_empty() { path } else { format!("meshes/{path}") }, ..Default::default() }
    }
}

/// A texture path as in the archives: `textures/…`, lowercase with `/`. Some models of the game keep the path of the
/// artist's folder (`skyrimhd/build/pc/data/textures/…`): it counts from the data folder.
pub fn texture_path(path: &str) -> String {
    let p = path.trim_end_matches('\0').trim().to_lowercase().replace('\\', "/");
    let p = p.trim_start_matches('/');
    let p = p.strip_prefix("data/").unwrap_or(p);
    let p = p.find("/data/textures/").map_or(p, |i| &p[i + "/data/".len()..]);
    if p.is_empty() || p.starts_with("textures/") { p.to_string() } else { format!("textures/{p}") }
}

/// The NIF texture slot of each TXST path, TX00…TX07. ⚠ Slots 0–3 are checked on FaceGen meshes, the others follow from
/// the meaning of the fields (TX04 height, TX05 environment, TX06 inner layer, TX07 backlight or specular).
const SLOTS: [usize; 8] = [0, 1, 5, 2, 3, 4, 6, 7];

impl Session {
    /// The model of form `g`: of the version the active plugin sees, for a placed object of its base. `None` if the form
    /// has no single model (actors are put together from parts, lists have none).
    pub fn model_of(&self, g: GlobalId) -> Option<ModelRef> {
        let (p, rec) = self.shown(g)?;
        let (sig, fields) = (rec.sig(), rec.fields().ok()?);
        if is_placed(sig) {
            let base = find(&fields, b"NAME").and_then(|f| u32_at(&f.data, 0)).filter(|&id| id != 0)?;
            let base = self.set.to_global(p, FormId(base));
            // A base cannot be a placed object: a broken plugin must not make a loop here.
            return if self.shown(base).is_some_and(|(_, r)| !is_placed(r.sig())) { self.model_of(base) } else { None };
        }
        let via = |sub: &[u8; 4], at: usize| {
            let id = find(&fields, sub).and_then(|f| u32_at(&f.data, at)).filter(|&id| id != 0)?;
            self.shown_fields(self.set.to_global(p, FormId(id)))
        };
        match &sig.0 {
            b"LSCR" => via(b"NNAM", 0).and_then(|(p, f)| self.model_in(p, &f, b"MODL", b"MODS")),
            b"MGEF" => via(b"DATA", 0x60).and_then(|(p, f)| self.model_in(p, &f, b"MODL", b"MODS")),
            // The world model; an armor addon's MOD2 is the third person male one.
            b"ARMO" | b"ARMA" => self
                .model_in(p, &fields, b"MOD2", b"MO2S")
                .or_else(|| self.model_in(p, &fields, b"MOD3", b"MO3S"))
                .or_else(|| self.model_in(p, &fields, b"MOD4", b"MO4S")),
            _ => self.model_in(p, &fields, b"MODL", b"MODS"),
        }
    }

    pub(crate) fn model_in(&self, p: usize, fields: &[Field], path: &[u8; 4], alternates: &[u8; 4]) -> Option<ModelRef> {
        let mut all = find(fields, alternates).map(|f| alternates_of(&f.data)).unwrap_or_default();
        for a in &mut all {
            a.set = self.set.to_global(p, FormId(a.set.0));
        }
        self.model_with(&self.encoding.decode(&find(fields, path)?.data), &all)
    }

    fn model_with(&self, path: &str, alternates: &[Alternate]) -> Option<ModelRef> {
        let mut m = ModelRef::file(path);
        if m.path.is_empty() {
            return None;
        }
        for a in alternates {
            if let Some(slots) = self.texture_slots(a.set) {
                m.textures.push(AltTextures { shape: a.name(), index: a.index, slots });
            }
        }
        Some(m)
    }

    /// The model of an open form as it is being edited: `path` and `alternates` are the subrecords (MODL and MODS, MOD2
    /// and MO2S…).
    pub fn form_model(&self, form: &Form, path: &[u8; 4], alternates: &[u8; 4]) -> Option<ModelRef> {
        self.model_with(&self.form_text(form, &form.path(path)?), &form.alternates(alternates))
    }

    /// The same of a set that is being edited.
    pub(crate) fn form_slots(&self, set: &Form) -> [String; 8] {
        let mut out: [String; 8] = Default::default();
        for (n, to) in SLOTS.into_iter().enumerate() {
            let text = set.path(&[b'T', b'X', b'0', b'0' + n as u8]).map(|p| self.form_text(set, &p));
            if let Some(t) = text.filter(|t| !t.is_empty()) {
                out[to] = texture_path(&t);
            }
        }
        out
    }

    /// Texture paths of a texture set (TXST) by NIF slot.
    pub fn texture_slots(&self, g: GlobalId) -> Option<[String; 8]> {
        let (_, fields) = self.shown_fields(g).filter(|_| self.shown(g).is_some_and(|(_, r)| r.sig() == Sig(*b"TXST")))?;
        let mut out: [String; 8] = Default::default();
        for f in &fields {
            if let [b'T', b'X', b'0', n @ b'0'..=b'7'] = f.sig.0 {
                out[SLOTS[usize::from(n - b'0')]] = texture_path(&self.encoding.decode(&f.data));
            }
        }
        Some(out)
    }
}

impl Form {
    /// The entries of an alternate textures subrecord.
    pub fn alternates(&self, sig: &[u8; 4]) -> Vec<Alternate> {
        self.bytes(sig).map(|b| alternates_of(&b)).unwrap_or_default()
    }

    /// Replace them; without entries the subrecord goes.
    pub fn set_alternates(&mut self, sig: &[u8; 4], all: &[Alternate]) -> Result<()> {
        if all.is_empty() {
            return self.set_bytes(sig, None);
        }
        let mut b = (all.len() as u32).to_le_bytes().to_vec();
        for a in all {
            b.extend((a.shape.len() as u32).to_le_bytes());
            b.extend(&a.shape);
            b.extend(a.set.0.to_le_bytes());
            b.extend(a.index.to_le_bytes());
        }
        self.set_bytes(sig, Some(&b))
    }
}

/// MODS: a count, then the shape's name (with its length), the TXST and the shape's index. What does not fit is dropped.
/// The FormIDs are as in the bytes.
fn alternates_of(b: &[u8]) -> Vec<Alternate> {
    let mut out = Vec::new();
    let mut at = 4;
    for _ in 0..u32_at(b, 0).unwrap_or(0) {
        let Some(name) = u32_at(b, at).and_then(|n| b.get(at + 4..)?.get(..n as usize)) else { break };
        at += 4 + name.len();
        let (Some(set), Some(index)) = (u32_at(b, at), u32_at(b, at + 4)) else { break };
        at += 8;
        out.push(Alternate { shape: name.to_vec(), set: GlobalId(set), index: index as i32 });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(ModelRef::file(r"Meshes\Clutter\A.nif").path, "meshes/clutter/a.nif");
        assert_eq!(ModelRef::file("Clutter\\A.nif\0").path, "meshes/clutter/a.nif");
        assert_eq!(ModelRef::file("").path, "");
        assert_eq!(texture_path("Actors\\X.dds\0"), "textures/actors/x.dds");
        assert_eq!(texture_path(r"Data\Textures\X.dds"), "textures/x.dds");
        assert_eq!(texture_path(r"SkyrimHD\Build\PC\Data\Textures\X.dds"), "textures/x.dds");
        assert_eq!(texture_path(""), "");
    }

    #[test]
    fn alternates() {
        let mut b = 2u32.to_le_bytes().to_vec();
        for (n, set, i) in [("Top", 0x801u32, 3i32), ("Bottom:0", 0x802, -1)] {
            b.extend((n.len() as u32).to_le_bytes());
            b.extend(n.as_bytes());
            b.extend(set.to_le_bytes());
            b.extend(i.to_le_bytes());
        }
        let one = |n: &str, set, index| Alternate { shape: n.into(), set: GlobalId(set), index };
        let all = vec![one("Top", 0x801, 3), one("Bottom:0", 0x802, -1)];
        assert_eq!(alternates_of(&b), all);
        // A cut field gives the whole entries only.
        assert_eq!(alternates_of(&b[..b.len() - 1]), all[..1]);
        assert_eq!(alternates_of(&[]), vec![]);
        assert_eq!(alternates_of(&[1, 0, 0, 0, 255, 255, 255, 255]), vec![]);
    }

    #[test]
    fn which_alternate() {
        let e = [("Blade", 4), ("Grip", 1), ("blade", 7)];
        let of = |n: &str, i| alternate_for(e.iter().copied(), n, i);
        assert_eq!((of("BLADE", 7), of("Blade", 4), of("Blade", 0)), (Some(2), Some(0), Some(0)));
        assert_eq!((of("Grip", 9), of("Guard", 1)), (Some(1), None));
    }
}
