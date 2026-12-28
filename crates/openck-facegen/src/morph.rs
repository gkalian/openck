//! Face morphs: head part vertices from the NPC_ record, the model and the TRI.
//!
//! The rule was taken from the FaceGeom of the test set and gives the same f32 bits as the CK
//! (docs/formats/facegen.md#морфы).

use std::collections::HashMap;
use std::sync::Arc;

use openck_data::DataFs;
use openck_esp::{FormId, Record};
use openck_mesh::nif::Nif;
use openck_mesh::nif::scene::{Mesh, scene};
use openck_plugins::{GlobalId, PluginSet};

use crate::head::{HeadPart, find, form, text, tri_kind, u32_at};
use crate::tri::{Morph, Tri};

/// NAM9 slider morphs in order: for a positive and for a negative value.
pub const SLIDERS: [(&str, &str); 18] = [
    ("NoseLong", "NoseShort"),
    ("NoseUp", "NoseDown"),
    ("JawDown", "JawUp"),
    ("JawWide", "JawNarrow"),
    ("JawForward", "JawBack"),
    ("CheeksUp", "CheeksDown"),
    ("CheeksOut", "CheeksIn"),
    ("EyesMoveUp", "EyesMoveDown"),
    ("EyesMoveOut", "EyesMoveIn"),
    ("BrowUp", "BrowDown"),
    ("BrowOut", "BrowIn"),
    ("BrowForward", "BrowBack"),
    ("LipMoveUp", "LipMoveDown"),
    ("LipMoveOut", "LipMoveIn"),
    ("ChinWide", "ChinThin"),
    ("ChinMoveDown", "ChinMoveUp"),
    ("Underbite", "Overbite"),
    ("EyesForward", "EyesBack"),
];

/// NAMA morphs: field number and name prefix.
const TYPES: [(usize, &str); 3] = [(0, "NoseType"), (2, "EyesType"), (3, "LipType")];

/// The Vampire keyword: races with it get `VampireMorph`.
const VAMPIRE: GlobalId = GlobalId(0xA82BB);

/// A vertex block is applied if it has a delta component at least this large.
const THRESHOLD: f32 = 0.01;
/// Vertices per block.
const BLOCK: usize = 4;

/// One weighted morph: TRI kind ([`tri_kind`]), name, weight.
#[derive(Clone, Debug, PartialEq)]
pub struct Weight {
    pub tri: u32,
    pub name: String,
    pub value: f32,
}

/// The race morph name (NAM8, or the race itself if there is none) and whether it is a vampire.
fn race_morph(set: &PluginSet, race: GlobalId) -> Option<(String, bool)> {
    let edid = |id| {
        let (_, r) = set.winner(id).filter(|(_, r)| r.sig().0 == *b"RACE")?;
        Some(
            find(&r.fields().ok()?, b"EDID")
                .map(text)
                .unwrap_or_default(),
        )
    };
    let (p, rec) = set.winner(race).filter(|(_, r)| r.sig().0 == *b"RACE")?;
    let f = rec.fields().ok()?;
    let vampire = find(&f, b"KWDA").is_some_and(|b| {
        b.as_chunks::<4>()
            .0
            .iter()
            .any(|c| set.to_global(p, FormId(u32::from_le_bytes(*c))) == VAMPIRE)
    });
    let name = find(&f, b"NAM8")
        .and_then(|b| form(set, p, b))
        .and_then(edid)
        .or_else(|| edid(race))?;
    Some((name, vampire))
}

/// NPC morphs in the order the CK adds them up. Each part takes from the list those that are in
/// its TRI.
pub fn weights(set: &PluginSet, p: usize, rec: &Record) -> openck_esp::Result<Vec<Weight>> {
    let f = rec.fields()?;
    let mut out = Vec::new();
    let mut push = |tri, name: String, value: f32| {
        if value != 0.0 && value.is_finite() {
            out.push(Weight { tri, name, value });
        }
    };
    let race = find(&f, b"RNAM")
        .and_then(|b| form(set, p, b))
        .and_then(|r| race_morph(set, r));
    let vampire = race.as_ref().is_some_and(|r| r.1);
    if let Some((name, _)) = race {
        push(tri_kind::RACE, name, 1.0);
    }
    if let Some(w) = find(&f, b"NAM7").and_then(|b| u32_at(b, 0)) {
        let skinny = 1.0 - f32::from_bits(w) * 0.01;
        push(tri_kind::EXPRESSIONS, "SkinnyMorph".into(), skinny);
    }
    if let Some(b) = find(&f, b"NAMA") {
        for (i, prefix) in TYPES {
            if let Some(n) = u32_at(b, 4 * i).filter(|n| *n != u32::MAX) {
                push(tri_kind::CHARGEN, format!("{prefix}{n}"), 1.0);
            }
        }
    }
    if let Some(b) = find(&f, b"NAM9") {
        for (i, (plus, minus)) in SLIDERS.iter().enumerate() {
            if let Some(v) = u32_at(b, 4 * i).map(f32::from_bits) {
                let name = if v > 0.0 { plus } else { minus };
                push(tri_kind::CHARGEN, name.to_string(), v.abs());
            }
        }
    }
    if vampire {
        push(tri_kind::CHARGEN, "VampireMorph".into(), 1.0);
    }
    Ok(out)
}

/// Add a morph. Vertices come in blocks of 4: a block where all delta components are below 0.01
/// is skipped entirely. An incomplete last block is always applied.
fn add(v: &mut [[f32; 3]], m: &Morph, weight: f32) {
    let factor = m.scale * weight;
    let blocks = v.chunks_mut(BLOCK).zip(m.deltas.chunks(BLOCK));
    for (v, d) in blocks {
        let big = |d: &[i16; 3]| d.iter().any(|x| (*x as f32 * m.scale).abs() >= THRESHOLD);
        if d.len() == BLOCK && !d.iter().any(big) {
            continue;
        }
        for (v, d) in v.iter_mut().zip(d) {
            for (v, d) in v.iter_mut().zip(d) {
                *v += *d as f32 * factor;
            }
        }
    }
}

/// Part vertices: the model plus morphs. A TRI with a different vertex count is skipped.
pub fn apply(base: &[[f32; 3]], tris: &[(u32, Arc<Tri>)], weights: &[Weight]) -> Vec<[f32; 3]> {
    let mut v = base.to_vec();
    for w in weights {
        for (_, t) in tris.iter().filter(|(k, _)| *k == w.tri) {
            if t.vertices.len() == v.len()
                && let Some(m) = t.morph(&w.name)
            {
                add(&mut v, m, w.value);
            }
        }
    }
    v
}

/// Mesh vertex positions: the dynamic ones for BSDynamicTriShape.
pub fn positions(m: &Mesh) -> Vec<[f32; 3]> {
    if m.shape.dynamic.is_empty() {
        m.shape.vertices.positions.clone()
    } else {
        m.shape.dynamic.iter().map(|p| [p[0], p[1], p[2]]).collect()
    }
}

/// Model and TRI meshes of a head part. Unreadable and missing files are skipped:
/// [`crate::check::check_part`] reports them.
#[derive(Debug, Default)]
pub struct PartData {
    pub meshes: Vec<Vec<[f32; 3]>>,
    pub tris: Vec<(u32, Arc<Tri>)>,
}

/// Model and TRI cache.
pub struct Parts<'a> {
    fs: &'a DataFs,
    parts: HashMap<GlobalId, Arc<PartData>>,
    tris: HashMap<String, Option<Arc<Tri>>>,
}

impl<'a> Parts<'a> {
    pub fn new(fs: &'a DataFs) -> Self {
        Parts {
            fs,
            parts: HashMap::new(),
            tris: HashMap::new(),
        }
    }

    pub fn get(&mut self, part: &HeadPart) -> Arc<PartData> {
        if let Some(d) = self.parts.get(&part.id) {
            return d.clone();
        }
        let fs = self.fs;
        let read = |path: &str| fs.read(&format!("meshes/{path}")).ok().flatten();
        let mut d = PartData::default();
        if !part.model.is_empty()
            && let Some(b) = read(&part.model)
            && let Ok(s) = Nif::parse(&b).and_then(|n| scene(&n))
        {
            d.meshes = s.meshes.iter().map(positions).collect();
        }
        for (kind, path) in &part.tris {
            let t = self
                .tris
                .entry(path.to_lowercase())
                .or_insert_with(|| Tri::decode(&read(path)?).ok().map(Arc::new));
            if let Some(t) = t {
                d.tris.push((*kind, t.clone()));
            }
        }
        let d = Arc::new(d);
        self.parts.insert(part.id, d.clone());
        d
    }

    /// Part vertices for an NPC with these weights. `None` means no model or not exactly one mesh in it.
    pub fn vertices(&mut self, part: &HeadPart, weights: &[Weight]) -> Option<Vec<[f32; 3]>> {
        let d = self.get(part);
        match &d.meshes[..] {
            [m] => Some(apply(m, &d.tris, weights)),
            _ => None,
        }
    }
}
