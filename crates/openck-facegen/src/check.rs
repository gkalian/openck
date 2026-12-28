//! FaceGen checks: whether the files exist, whether their contents are right, whether there are extras ("dark face").

use std::collections::{BTreeMap, BTreeSet, HashMap};

use openck_data::{DataFs, Source};
use openck_esp::{FormId, RecordFlags};
use openck_mesh::nif::Nif;
use openck_mesh::nif::scene::{Material, scene};
use openck_plugins::{GlobalId, PluginSet};

use crate::head::{Head, HeadPart, NpcHead, RaceHead, head_of, part_type};
use crate::morph::{Parts, positions, weights};
use crate::tri::Tri;

pub const GEOM_DIR: &str = "meshes/actors/character/facegendata/facegeom";
pub const TINT_DIR: &str = "textures/actors/character/facegendata/facetint";

/// Bethesda masters: their FaceGen lies in the shared `Skyrim - …` archives.
const OFFICIAL: [&str; 5] = [
    "skyrim.esm",
    "update.esm",
    "dawnguard.esm",
    "hearthfires.esm",
    "dragonborn.esm",
];

/// Tolerance for a vertex position: fresh FaceGen matches bit for bit.
pub const VERTEX_TOLERANCE: f32 = 0.005;

/// What a FaceGen file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Geom,
    Tint,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// The NPC; `None` for a file without an NPC.
    pub npc: Option<GlobalId>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The NPC should have a file, but it is missing.
    Missing(File),
    /// The FaceGeom cannot be read.
    Unreadable(String),
    /// The head parts in the file differ: the record was edited, FaceGen was not rebuilt.
    Parts {
        /// In the record, not in the file.
        missing: Vec<String>,
        /// In the file, not in the record.
        extra: Vec<String>,
        /// Where the file came from.
        source: String,
    },
    /// The winning record changes the appearance, but the file comes from someone else's archive.
    NotRegenerated { plugin: String, source: String },
    /// Part vertices differ from what the record's morphs give: the part and the largest difference (infinity means a
    /// different vertex count). The sliders, types, weight or race of the NPC changed after FaceGen was built.
    Vertices { parts: Vec<(String, f32)> },
    /// The head in the FaceGeom refers to a FaceTint that is not this NPC's.
    TintPath { path: String },
    /// The head part is not in the set (or it is not an HDPT).
    PartMissing(GlobalId),
    /// The part is unused: the NPC has another part of the same type earlier.
    PartIgnored(GlobalId),
    /// A needless file: there is no such NPC, or it does not need FaceGen.
    Needless { file: File, path: String },
    /// A file in the folder of a plugin that is not in the set.
    NoPlugin { file: File, path: String },
}

/// FaceGen path of a form relative to Data: `<folder>/<plugin>/<8 hex>.<extension>`. The plugin is the one
/// where the form is defined; the number is without the plugin index.
pub fn path_of(set: &PluginSet, id: GlobalId, file: File) -> Option<String> {
    let p = *set.chain(id).first()?;
    let local = set.to_local(p, id)?;
    // For an override without an original, the first record in the chain is not from the plugin that defined the form.
    let l = &set.plugins[p];
    let owner = l
        .masters
        .get(local.master_index() as usize)
        .copied()
        .unwrap_or(p);
    let name = set.plugins[owner].entry.name.to_lowercase();
    let (dir, ext) = match file {
        File::Geom => (GEOM_DIR, "nif"),
        File::Tint => (TINT_DIR, "dds"),
    };
    Some(format!("{dir}/{name}/{:08x}.{ext}", local.object_id()))
}

/// NPC_ data the face depends on. FormIDs are global; from ACBS only the sex. The order of head parts
/// and tint layers does not matter: the CK itself changes it on save.
#[derive(PartialEq)]
struct FaceData {
    single: Vec<([u8; 4], Vec<u8>)>,
    parts: Vec<GlobalId>,
    /// A layer is a run of TINI, TINC, TINV, TIAS.
    tints: Vec<Vec<u8>>,
}

fn face_data(set: &PluginSet, id: GlobalId, p: usize) -> Option<FaceData> {
    let mut d = FaceData {
        single: Vec::new(),
        parts: Vec::new(),
        tints: Vec::new(),
    };
    let form = |b: &[u8]| -> Option<GlobalId> {
        let x = b.get(..4)?.try_into().unwrap();
        Some(set.to_global(p, FormId(u32::from_le_bytes(x))))
    };
    for f in set.record(p, id)?.fields().ok()? {
        match &f.sig.0 {
            b"PNAM" => d.parts.push(form(&f.data)?),
            b"RNAM" | b"HCLF" | b"FTST" => {
                let g = form(&f.data)?.0.to_le_bytes().to_vec();
                d.single.push((f.sig.0, g));
            }
            b"ACBS" => d.single.push((f.sig.0, vec![f.data.first()? & 1])),
            b"QNAM" | b"NAM9" | b"NAMA" | b"NAM7" => d.single.push((f.sig.0, f.data.to_vec())),
            b"TINI" => d.tints.push(f.data.to_vec()),
            b"TINC" | b"TINV" | b"TIAS" => d.tints.last_mut()?.extend(&f.data[..]),
            _ => {}
        }
    }
    d.parts.sort();
    d.tints.sort();
    Some(d)
}

/// Whether a source is foreign for plugin `p`: an archive that could not have been built together with this plugin.
fn foreign(set: &PluginSet, fs: &DataFs, p: usize, s: Source) -> bool {
    if s == Source::Loose {
        return false; // loose files could have been made for any plugin
    }
    let archive = fs.describe(s).to_lowercase();
    let own = |plugin: &str| {
        let n = plugin.to_lowercase();
        let stem = n.rsplit_once('.').map_or(&n[..], |x| x.0);
        archive == format!("{stem}.bsa") || archive == format!("{stem} - textures.bsa")
    };
    let name = &set.plugins[p].entry.name;
    if own(name) {
        return false;
    }
    // Another plugin's archive is foreign; a shared game archive is foreign to everyone except Bethesda masters.
    set.plugins.iter().any(|l| own(&l.entry.name)) || !OFFICIAL.contains(&&name.to_lowercase()[..])
}

/// FaceGeom: part names and FaceTint paths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GeomInfo {
    /// Part names in alphabetical order.
    pub shapes: Vec<String>,
    /// Texture slot 6 of each part where it is not empty: part name and path.
    pub tints: Vec<(String, String)>,
    /// Part vertices by name.
    pub vertices: HashMap<String, Vec<[f32; 3]>>,
}

impl GeomInfo {
    pub fn read(b: &[u8]) -> openck_mesh::nif::Result<GeomInfo> {
        let nif = Nif::parse(b)?;
        let mut g = GeomInfo::default();
        for m in scene(&nif)?.meshes {
            if let Some(Material::Lighting { textures, .. }) = &m.material
                && let Some(t) = textures.get(6).filter(|t| !t.is_empty())
            {
                g.tints.push((m.name.clone(), t.clone()));
            }
            g.vertices.insert(m.name.clone(), positions(&m));
            g.shapes.push(m.name);
        }
        g.shapes.sort();
        Ok(g)
    }
}

/// What is in `a` and not in `b`, counting repeats.
fn minus(a: &[String], b: &[String]) -> Vec<String> {
    let mut rest = b.to_vec();
    let mut out = Vec::new();
    for x in a {
        match rest.iter().position(|y| y == x) {
            Some(i) => {
                rest.remove(i);
            }
            None => out.push(x.clone()),
        }
    }
    out
}

/// The largest coordinate difference; a different vertex count or a non-number gives infinity.
fn distance(a: &[[f32; 3]], b: &[[f32; 3]]) -> f32 {
    if a.len() != b.len() {
        return f32::INFINITY;
    }
    let pairs = a.iter().flatten().zip(b.iter().flatten());
    pairs.fold(0.0, |max, (x, y)| {
        let d = (x - y).abs();
        if d.is_nan() {
            f32::INFINITY
        } else {
            max.max(d)
        }
    })
}

/// NPCs of the set and what the check needs.
struct Entry {
    plugin: usize,
    needs: bool,
    head: Head,
}

fn entries(set: &PluginSet) -> BTreeMap<GlobalId, Entry> {
    let mut races: HashMap<GlobalId, RaceHead> = HashMap::new();
    let mut npcs = BTreeMap::new();
    for id in set.forms() {
        let Some((p, rec)) = set.winner(id) else {
            continue;
        };
        if rec.sig().0 != *b"NPC_" || rec.header.flags.has(RecordFlags::DELETED) {
            continue;
        }
        let Ok(npc) = NpcHead::read(set, p, rec) else {
            continue;
        };
        let mut e = Entry {
            plugin: p,
            needs: false,
            head: Head::default(),
        };
        if let Some(r) = npc.race {
            let race = races
                .entry(r)
                .or_insert_with(|| RaceHead::load(set, r).unwrap_or_default());
            // Creatures and NPCs whose appearance comes from a template do not get a built head.
            if race.facegen && !npc.traits_from_template {
                e.head = head_of(set, &npc, race);
                e.needs = npc.needs_facegen(race, &e.head);
            }
        }
        npcs.insert(id, e);
    }
    npcs
}

/// Check the FaceGen of a set. `only` restricts to NPCs whose winning record is in this plugin and extra
/// files in this plugin's folder.
pub fn check(set: &PluginSet, fs: &DataFs, only: Option<usize>) -> Vec<Problem> {
    let npcs = entries(set);
    let mut out = Vec::new();
    let mut parts = Parts::new(fs);
    let mut expected: BTreeSet<String> = BTreeSet::new();
    for (&id, e) in &npcs {
        let paths = [File::Geom, File::Tint].map(|f| path_of(set, id, f));
        if e.needs {
            expected.extend(paths.iter().flatten().cloned());
        }
        if only.is_some_and(|o| o != e.plugin) {
            continue;
        }
        let mut kinds = Vec::new();
        kinds.extend(e.head.missing.iter().map(|h| Kind::PartMissing(*h)));
        kinds.extend(e.head.ignored.iter().map(|h| Kind::PartIgnored(*h)));
        if let ([Some(geom), Some(tint)], true) = (&paths, e.needs) {
            check_files(set, &mut parts, fs, id, &e.head, [geom, tint], &mut kinds);
        }
        out.extend(kinds.into_iter().map(|kind| Problem {
            npc: Some(id),
            kind,
        }));
    }
    out.extend(extra_files(set, fs, only, &npcs, &expected));
    out
}

fn check_files(
    set: &PluginSet,
    cache: &mut Parts,
    fs: &DataFs,
    id: GlobalId,
    head: &Head,
    [geom, tint]: [&str; 2],
    out: &mut Vec<Kind>,
) {
    let chain = set.chain(id);
    let regenerated = |s: Source| match chain[..] {
        [.., prev, last] => {
            !foreign(set, fs, last, s) || face_data(set, id, prev) == face_data(set, id, last)
        }
        _ => true,
    };
    let not_regenerated = |s: Source| Kind::NotRegenerated {
        plugin: set.plugins[chain[chain.len() - 1]].entry.name.clone(),
        source: fs.describe(s).to_string(),
    };
    match fs.source(tint) {
        None => out.push(Kind::Missing(File::Tint)),
        Some(s) if !regenerated(s) => out.push(not_regenerated(s)),
        _ => {}
    }
    let Some(source) = fs.source(geom) else {
        out.push(Kind::Missing(File::Geom));
        return;
    };
    if !regenerated(source) {
        out.push(not_regenerated(source));
    }
    let info = fs
        .read(geom)
        .map_err(|e| e.to_string())
        .and_then(|b| GeomInfo::read(&b.unwrap_or_default()).map_err(|e| e.to_string()));
    let info = match info {
        Ok(i) => i,
        Err(e) => {
            out.push(Kind::Unreadable(e));
            return;
        }
    };
    let want = head.shape_names();
    if info.shapes != want {
        out.push(Kind::Parts {
            missing: minus(&want, &info.shapes),
            extra: minus(&info.shapes, &want),
            source: fs.describe(source).to_string(),
        });
    }
    if let Some(w) = set.winner(id).and_then(|(p, r)| weights(set, p, r).ok()) {
        let mut parts = Vec::new();
        for h in &head.parts {
            let Some(file) = info.vertices.get(&h.edid) else {
                continue;
            };
            let Some(want) = cache.vertices(h, &w) else {
                continue;
            };
            let d = distance(file, &want);
            if d > VERTEX_TOLERANCE {
                parts.push((h.edid.clone(), d));
            }
        }
        if !parts.is_empty() {
            out.push(Kind::Vertices { parts });
        }
    }
    // FaceTint: only for the face.
    let face = head.parts.iter().find(|h| h.kind == part_type::FACE);
    for (shape, path) in &info.tints {
        if face.is_some_and(|h| h.edid == *shape) && !path.ends_with(tint) {
            out.push(Kind::TintPath { path: path.clone() });
        }
    }
}

/// FaceGen files nobody needs, in alphabetical order.
fn extra_files(
    set: &PluginSet,
    fs: &DataFs,
    only: Option<usize>,
    npcs: &BTreeMap<GlobalId, Entry>,
    expected: &BTreeSet<String>,
) -> Vec<Problem> {
    let by_name: HashMap<String, usize> = set
        .plugins
        .iter()
        .enumerate()
        .map(|(i, l)| (l.entry.name.to_lowercase(), i))
        .collect();
    let mut found: BTreeMap<String, Problem> = BTreeMap::new();
    for (dir, file, ext) in [
        (GEOM_DIR, File::Geom, ".nif"),
        (TINT_DIR, File::Tint, ".dds"),
    ] {
        for p in fs.paths_under(dir) {
            let path = String::from_utf8_lossy(p).replace('\\', "/");
            let parts = path
                .strip_prefix(dir)
                .and_then(|x| x.strip_prefix('/'))
                .and_then(|x| x.split_once('/'))
                .and_then(|(plugin, name)| Some((plugin, name.strip_suffix(ext)?)));
            let Some((plugin, num)) = parts else {
                continue;
            };
            let problem = match by_name.get(plugin) {
                None if only.is_none() => Problem {
                    npc: None,
                    kind: Kind::NoPlugin {
                        file,
                        path: path.clone(),
                    },
                },
                Some(&pi) if only.is_none_or(|o| o == pi) && !expected.contains(&path) => {
                    let slot = set.plugins[pi].entry.slot;
                    Problem {
                        npc: u32::from_str_radix(num, 16)
                            .ok()
                            .map(|n| GlobalId(slot.global(n)))
                            .filter(|g| npcs.contains_key(g)),
                        kind: Kind::Needless {
                            file,
                            path: path.clone(),
                        },
                    }
                }
                _ => continue,
            };
            found.insert(path, problem);
        }
    }
    found.into_values().collect()
}

/// A head part error.
#[derive(Clone, Debug, PartialEq)]
pub enum PartKind {
    ModelMissing(String),
    ModelUnreadable(String),
    TriMissing(String),
    TriUnreadable {
        path: String,
        error: String,
    },
    /// The TRI has a different vertex count than the model: the morph does not fit the model.
    TriVertices {
        path: String,
        tri: usize,
        model: Vec<usize>,
    },
}

/// Check an HDPT: the model and TRI exist, are readable, and have the same vertex count.
pub fn check_part(fs: &DataFs, part: &HeadPart) -> Vec<PartKind> {
    let mut out = Vec::new();
    let mut counts = None;
    let read = |p: &str| fs.read(&format!("meshes/{p}")).map_err(|e| e.to_string());
    if !part.model.is_empty() {
        match read(&part.model) {
            Ok(Some(b)) => match Nif::parse(&b).and_then(|n| scene(&n)) {
                Ok(s) => {
                    let n = |m: &openck_mesh::nif::scene::Mesh| {
                        m.shape.vertices.positions.len().max(m.shape.dynamic.len())
                    };
                    counts = Some(s.meshes.iter().map(n).collect::<Vec<_>>());
                }
                Err(e) => out.push(PartKind::ModelUnreadable(e.to_string())),
            },
            Ok(None) => out.push(PartKind::ModelMissing(part.model.clone())),
            Err(e) => out.push(PartKind::ModelUnreadable(e)),
        }
    }
    for (_, path) in part.tris.iter().filter(|t| !t.1.is_empty()) {
        let path = path.clone();
        let tri = match read(&path) {
            Ok(Some(b)) => Tri::decode(&b).map_err(|e| e.to_string()),
            Ok(None) => {
                out.push(PartKind::TriMissing(path));
                continue;
            }
            Err(e) => Err(e),
        };
        match (tri, &counts) {
            (Ok(t), Some(c)) if !c.contains(&t.vertices.len()) => {
                out.push(PartKind::TriVertices {
                    path,
                    tri: t.vertices.len(),
                    model: c.clone(),
                });
            }
            (Ok(_), _) => {}
            (Err(error), _) => out.push(PartKind::TriUnreadable { path, error }),
        }
    }
    out
}
