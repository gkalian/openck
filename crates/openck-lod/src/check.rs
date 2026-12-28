//! Checks: the records LOD depends on, and finished LOD files.

use std::collections::{BTreeSet, HashMap, HashSet};

use openck_data::DataFs;
use openck_esp::{Record, RecordFlags};
use openck_mesh::nif::Nif;
use openck_plugins::{GlobalId, PluginSet};
use openck_world::World;

use crate::Result;
use crate::files::{BlockName, LodSettings, decode_btt, decode_lst, lst_path, settings_path};

/// STAT/TREE/ACTI… record flag: Has Distant LOD.
pub const HAS_DISTANT_LOD: u32 = 0x0000_8000;
/// REFR record flag: Is Full LOD.
pub const FULL_LOD: u32 = 0x0001_0000;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    /// A form or a file.
    pub subject: Subject,
    pub kind: Kind,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Subject {
    Form(GlobalId),
    File(String),
    /// World (EDID).
    World(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Has Distant LOD is set, but MNAM has no LOD models. A generator may pick a model by its own rules.
    NoLodModels,
    /// There are LOD models but no Has Distant LOD flag: the CK generator will skip them ⚠.
    NoFlag,
    /// The LOD model file does not exist.
    MissingModel { level: usize, path: String },
    /// A world with LOD blocks but no `lodsettings`.
    NoSettings,
    /// The file does not parse.
    Unreadable(String),
    /// The block is not on the world grid.
    OffGrid,
    /// The BTR has no texture.
    NoTexture(String),
    /// The world has tree LOD, but no type list or atlas.
    NoTreeFile(String),
    /// A block's tree type that is not in the LST.
    UnknownTreeType(i32),
    /// Tree LOD whose reference is no longer in the world (deleted or moved to another cell).
    GoneTrees(Vec<u32>),
}

/// STAT LOD model paths (MNAM: 4 buffers of 260 bytes, garbage after the zero).
pub fn lod_models(rec: &Record) -> Result<[String; 4]> {
    let f = rec.fields()?;
    let d = f.iter().find(|f| f.sig.0 == *b"MNAM").map(|f| &f.data[..]);
    Ok([0, 1, 2, 3].map(|i| {
        let b = d.and_then(|d| d.get(i * 260..(i + 1) * 260)).unwrap_or(&[]);
        let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..n]).into_owned()
    }))
}

/// A model from `meshes\`, the way the game looks for it.
fn mesh_path(path: &str) -> String {
    let p = path.replace('/', "\\");
    let l = p.to_lowercase();
    if l.starts_with("meshes\\") {
        p
    } else {
        format!("meshes\\{p}")
    }
}

/// Check the STATs of the set (or only the winners from plugin `only`).
pub fn check_statics(set: &PluginSet, fs: &DataFs, only: Option<usize>) -> Result<Vec<Problem>> {
    let mut ids: Vec<GlobalId> = set.forms().collect();
    ids.sort();
    let mut out = Vec::new();
    for id in ids {
        let Some((p, rec)) = set.winner(id) else {
            continue;
        };
        if rec.sig().0 != *b"STAT"
            || only.is_some_and(|o| o != p)
            || rec.header.flags.has(RecordFlags::DELETED)
        {
            continue;
        }
        let models = lod_models(rec)?;
        let mut add = |kind| {
            out.push(Problem {
                subject: Subject::Form(id),
                kind,
            })
        };
        let any = models.iter().any(|m| !m.is_empty());
        match (rec.header.flags.has(HAS_DISTANT_LOD), any) {
            (true, false) => add(Kind::NoLodModels),
            (false, true) => add(Kind::NoFlag),
            _ => {}
        }
        for (level, m) in models.iter().enumerate().filter(|(_, m)| !m.is_empty()) {
            let path = mesh_path(m);
            if !fs.exists(&path) {
                add(Kind::MissingModel { level, path });
            }
        }
    }
    Ok(out)
}

/// LOD files of one world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    pub terrain: Vec<String>,
    pub objects: Vec<String>,
    pub trees: Vec<String>,
}

/// LOD files of worlds: world name (folder, lowercase) → files.
pub fn inventory(fs: &DataFs) -> HashMap<String, Inventory> {
    let mut out: HashMap<String, Inventory> = HashMap::new();
    for p in fs.paths_under("meshes\\terrain\\") {
        let s = String::from_utf8_lossy(p).into_owned();
        let parts: Vec<&str> = s.split('\\').collect();
        let ext = s.rsplit('.').next().unwrap_or("");
        let inv = match (parts.len(), ext) {
            (4, "btr") | (5, "bto" | "btt") => out.entry(parts[2].to_owned()).or_default(),
            _ => continue,
        };
        match ext {
            "btr" => inv.terrain.push(s),
            "bto" => inv.objects.push(s),
            _ => inv.trees.push(s),
        }
    }
    for i in out.values_mut() {
        i.terrain.sort();
        i.objects.sort();
        i.trees.sort();
    }
    out
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('\\').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |x| x.0)
}

/// Check the finished LOD of world `name` (the LOD folder is the world's EDID). `parse` also parses NIF (BTR, BTO):
/// slow on large worlds.
pub fn check_world(
    fs: &DataFs,
    world: &World,
    name: &str,
    inv: &Inventory,
    parse: bool,
) -> Result<Vec<Problem>> {
    let mut out = Vec::new();
    let file = |p: &str, kind| Problem {
        subject: Subject::File(p.to_owned()),
        kind,
    };
    let whole = |kind| Problem {
        subject: Subject::World(name.to_owned()),
        kind,
    };
    let settings = match fs.read(&settings_path(name))? {
        None => {
            out.push(whole(Kind::NoSettings));
            None
        }
        Some(b) => match LodSettings::decode(&b) {
            Ok(s) => Some(s),
            Err(e) => {
                out.push(file(&settings_path(name), Kind::Unreadable(e.to_string())));
                None
            }
        },
    };
    for p in inv.terrain.iter().chain(&inv.objects).chain(&inv.trees) {
        let Some(b) = BlockName::parse(stem(p)) else {
            out.push(file(p, Kind::OffGrid));
            continue;
        };
        if settings.is_some_and(|s| !s.on_grid(b.level, b.x, b.y)) {
            out.push(file(p, Kind::OffGrid));
        }
    }
    for p in &inv.terrain {
        for suffix in ["", "_n"] {
            let t = format!("textures\\terrain\\{name}\\{}{suffix}.dds", stem(p));
            if !fs.exists(&t) {
                out.push(file(p, Kind::NoTexture(t)));
            }
        }
    }
    if parse {
        for p in inv.terrain.iter().chain(&inv.objects) {
            let b = fs.read(p)?.unwrap_or_default();
            if let Err(e) = Nif::parse(&b).map_err(|e| e.to_string()).and_then(|n| {
                openck_mesh::nif::scene::scene(&n)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }) {
                out.push(file(p, Kind::Unreadable(e)));
            }
        }
    }
    if inv.trees.is_empty() {
        return Ok(out);
    }
    let mut types: Option<HashSet<i32>> = None;
    match fs.read(&lst_path(name))? {
        None => out.push(whole(Kind::NoTreeFile(lst_path(name)))),
        Some(b) => match decode_lst(&b) {
            Ok(t) => types = Some(t.iter().map(|t| t.index).collect()),
            Err(e) => out.push(file(&lst_path(name), Kind::Unreadable(e.to_string()))),
        },
    }
    let atlas = format!("textures\\terrain\\{name}\\trees\\{name}treelod.dds");
    if !fs.exists(&atlas) {
        out.push(whole(Kind::NoTreeFile(atlas)));
    }
    // Live references of a world: low 24 bits → places.
    let space = world
        .worlds
        .values()
        .find(|w| w.edid.eq_ignore_ascii_case(name))
        .map(|w| w.id);
    let mut live: HashMap<u32, Vec<[f32; 3]>> = HashMap::new();
    for r in world.refs.values().filter(|r| !r.deleted) {
        let w = world.cells.get(&r.cell).and_then(|c| c.kind.world());
        if w.is_some() && w == space {
            let key = set_object(r.id);
            live.entry(key).or_default().push(r.transform.pos);
        }
    }
    for p in &inv.trees {
        let trees = match decode_btt(&fs.read(p)?.unwrap_or_default()) {
            Ok(t) => t,
            Err(e) => {
                out.push(file(p, Kind::Unreadable(e.to_string())));
                continue;
            }
        };
        let mut gone = BTreeSet::new();
        for (index, list) in &trees.groups {
            if types.as_ref().is_some_and(|t| !t.contains(index)) {
                out.push(file(p, Kind::UnknownTreeType(*index)));
            }
            for t in list {
                let here = live.get(&(t.form & 0x00FF_FFFF)).is_some_and(|v| {
                    v.iter()
                        .any(|q| (q[0] - t.pos[0]).abs() < MOVED && (q[1] - t.pos[1]).abs() < MOVED)
                });
                if !here {
                    gone.insert(t.form);
                }
            }
        }
        if space.is_some() && !gone.is_empty() {
            out.push(file(p, Kind::GoneTrees(gone.into_iter().collect())));
        }
    }
    Ok(out)
}

/// A tree LOD is out of place if the reference is farther away.
const MOVED: f32 = 64.0;

fn set_object(id: GlobalId) -> u32 {
    match (id.0 >> 24) as u8 {
        0xFE => id.0 & 0xFFF,
        _ => id.0 & 0x00FF_FFFF,
    }
}
