//! World LOD (docs/ck/world-lod.md): the worlds with their LOD files, the checks, the settings of a world, what has
//! changed since the last generation, and the order of the plugins for an outside generator (ADR-0009).

use std::path::{Path, PathBuf};

use openck_esp::{Backups, Sig, save_atomic};
use openck_lang::{pick, tr};
use openck_lod::check::{self, Inventory, Problem};
use openck_lod::files::{LodSettings, decode_btt, decode_lst, lst_path, settings_path};
use openck_lod::state::{Part, State};
use openck_lod::tools::write_plugins;
use openck_plugins::{GlobalId, LoadOrder, parse_ccc};

use crate::{Error, Result, Session, other};

/// The snapshot of the data a LOD was made from, in the generator's output folder.
const STATE: &str = "OpenCK_lod_state.txt";

/// A world and its LOD in the game's files.
#[derive(Clone, Debug)]
pub struct LodWorld {
    pub form: GlobalId,
    pub edid: String,
    /// `lodsettings\<world>.lod`: the game draws no LOD without it.
    pub settings: Option<LodSettings>,
    /// What the settings would be by the bounds of the world.
    pub suggested: Option<LodSettings>,
    pub files: Inventory,
}

fn text(e: impl std::fmt::Display) -> Error {
    Error::Other(e.to_string())
}

/// A block that is not what it was: the world, the part and the south-west cell.
pub type LodChange = (String, Part, i32, i32);

/// A square of a world as it is seen from afar: the south-west cell and the files there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LodBlock {
    pub level: i32,
    pub x: i32,
    pub y: i32,
    pub land: Option<String>,
    pub objects: Option<String>,
}

/// The distant trees of a square of 4 × 4 cells: flat pictures out of one texture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LodTrees {
    pub atlas: String,
    /// Width, height and the place in the atlas (U0, V0, U1, V1).
    pub types: Vec<([f32; 2], [f32; 4])>,
    pub trees: Vec<LodTree>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodTree {
    /// Among [`LodTrees::types`].
    pub kind: usize,
    /// World coordinates.
    pub pos: [f32; 3],
    pub rotation: f32,
    pub scale: f32,
}

/// ⚠ Nearer than this a block of 8, 16, 32 cells gives way to four smaller ones; the first two are fBlockLevel0Distance and
/// fBlockLevel1Distance of the game's defaults, the last is ours.
const SPLIT: [(i32, f32); 3] = [(8, 35_000.0), (16, 70_000.0), (32, 140_000.0)];

/// How far a cell is from a square of cells, in units.
fn gap(at: [i32; 2], x: i32, y: i32, side: i32) -> f32 {
    let d = |v: i32, lo: i32| (lo - v).max(v - (lo + side - 1)).max(0) as f32 * 4096.0;
    d(at[0], x).hypot(d(at[1], y))
}

/// The editor ID a world's LOD goes by, for [`Session::lod_blocks`].
#[derive(Clone, Debug, PartialEq)]
pub struct LodOf {
    pub world: String,
    settings: LodSettings,
}

impl Session {
    /// The LOD the game shows in a world: its own, or its parent's. `None`: there is none.
    pub fn lod_of(&self, mut world: GlobalId) -> Option<LodOf> {
        const USE_LOD: u8 = 0x2;
        for _ in 0..16 {
            let name = self.editor_id(world);
            if let Some(settings) = self.lod_settings(&name) {
                return Some(LodOf { world: name, settings });
            }
            let (p, f) = self.shown_fields(world)?;
            let first = |sig: &[u8; 4]| f.iter().find(|x| x.sig.0 == *sig).map(|x| &x.data);
            if first(b"PNAM")?.first()? & USE_LOD == 0 {
                return None;
            }
            let up = u32::from_le_bytes(first(b"WNAM")?.get(..4)?.try_into().ok()?);
            world = self.set.to_global(p, openck_esp::FormId(up));
        }
        None
    }

    /// The blocks seen from a cell up to `far` units: large ones far away, small ones near.
    pub fn lod_blocks(&self, of: &LodOf, cell: [i32; 2], far: f32) -> Vec<LodBlock> {
        let (w, st) = (&of.world, &of.settings);
        let one = |level: i32, x: i32, y: i32| {
            let have = |path: String| self.fs.exists(&path).then_some(path);
            LodBlock {
                level,
                x,
                y,
                land: have(format!("meshes\\terrain\\{w}\\{w}.{level}.{x}.{y}.btr")),
                objects: have(format!("meshes\\terrain\\{w}\\objects\\{w}.{level}.{x}.{y}.bto")),
            }
        };
        let some = |b: &LodBlock| b.land.is_some() || b.objects.is_some();
        let top = st.levels().last().unwrap_or(32);
        let (x0, y0) = (i32::from(st.x), i32::from(st.y));
        let mut open: Vec<LodBlock> = Vec::new();
        for y in (y0..y0 + st.stride).step_by(top as usize) {
            for x in (x0..x0 + st.stride).step_by(top as usize) {
                if gap(cell, x, y, top) <= far {
                    open.push(one(top, x, y));
                }
            }
        }
        let mut out = Vec::new();
        while let Some(b) = open.pop() {
            let near = SPLIT.iter().find(|s| s.0 == b.level).is_some_and(|s| gap(cell, b.x, b.y, b.level) < s.1);
            if near && b.level > st.min_level {
                let h = b.level / 2;
                let four = [(0, 0), (h, 0), (0, h), (h, h)].map(|(dx, dy)| one(h, b.x + dx, b.y + dy));
                if four.iter().any(some) {
                    open.extend(four);
                    continue;
                }
            }
            if some(&b) {
                out.push(b);
            }
        }
        out
    }

    /// The squares with distant trees round a cell.
    pub fn lod_tree_blocks(&self, of: &LodOf, cell: [i32; 2], far: f32) -> Vec<(i32, i32)> {
        let (x0, y0) = (i32::from(of.settings.x), i32::from(of.settings.y));
        let w = &of.world;
        let mut out = Vec::new();
        for y in (y0..y0 + of.settings.stride).step_by(4) {
            for x in (x0..x0 + of.settings.stride).step_by(4) {
                if gap(cell, x, y, 4) <= far && self.fs.exists(&format!("meshes\\terrain\\{w}\\trees\\{w}.4.{x}.{y}.btt")) {
                    out.push((x, y));
                }
            }
        }
        out
    }

    pub fn lod_trees(&self, of: &LodOf, (x, y): (i32, i32)) -> Result<LodTrees> {
        let w = &of.world;
        let read = |path: String| self.fs.read(&path)?.ok_or_else(|| Error::Other(tr!("{path}: no file",
            "{path}: нет файла")));
        let types = decode_lst(&read(lst_path(w))?).map_err(text)?;
        let b = decode_btt(&read(format!("meshes\\terrain\\{w}\\trees\\{w}.4.{x}.{y}.btt"))?).map_err(text)?;
        let mut out = LodTrees { atlas: format!("textures/terrain/{w}/trees/{w}treelod.dds").to_lowercase(), types: types.iter().map(|t| ([t.width, t.height], t.uv)).collect(), trees: Vec::new() };
        for (index, trees) in &b.groups {
            // A type that is not listed has nothing to show.
            let Some(kind) = types.iter().position(|t| t.index == *index) else { continue };
            out.trees.extend(trees.iter().map(|t| LodTree { kind, pos: t.pos, rotation: t.rotation, scale: t.scale }));
        }
        Ok(out)
    }

    fn lod_settings(&self, world: &str) -> Option<LodSettings> {
        LodSettings::decode(&self.fs.read(&settings_path(world)).ok()??).ok()
    }

    /// The worlds by their editor IDs.
    pub fn lod_worlds(&mut self) -> Vec<LodWorld> {
        let mut files = check::inventory(&self.fs);
        let mut out: Vec<LodWorld> = self
            .forms_of(Sig(*b"WRLD"))
            .into_iter()
            .filter_map(|g| {
                let (p, rec) = self.shown(g)?;
                let edid = self.names_of(p, rec).0;
                Some(LodWorld {
                    form: g,
                    settings: self.lod_settings(&edid),
                    suggested: LodSettings::suggest(rec).ok().flatten(),
                    files: files.remove(&edid.to_lowercase()).unwrap_or_default(),
                    edid,
                })
            })
            .collect();
        out.sort_by_cached_key(|w| w.edid.to_lowercase());
        out
    }

    /// Check the finished LOD of a world: the settings, the places of the blocks, textures and trees. The models are
    /// not opened: it takes long on a large world.
    pub fn lod_check(&mut self, w: &LodWorld) -> Result<Vec<Problem>> {
        self.build_world()?;
        check::check_world(&self.fs, self.world.as_ref().unwrap(), &w.edid, &w.files, false).map_err(text)
    }

    /// Check the distant models of the statics: all of them or only the active plugin's.
    pub fn lod_check_statics(&self, active: bool) -> Result<Vec<Problem>> {
        check::check_statics(&self.set, &self.fs, active.then_some(self.active)).map_err(text)
    }

    /// Write `Data\lodsettings\<world>.lod`; the loose file that was there goes to `OpenCK_backup\lodsettings`.
    pub fn lod_settings_save(&mut self, world: &str, v: LodSettings) -> Result<PathBuf> {
        if world.is_empty() || world.contains(['\\', '/', ':', '"', '.']) {
            return other(tr!("the world name {world} cannot be a file name",
                "имя мира {world} не может быть именем файла"));
        }
        let path = self.game.join("Data").join("lodsettings").join(format!("{world}.lod"));
        std::fs::create_dir_all(path.parent().unwrap())?;
        let backups = Backups { dir: self.game.join("OpenCK_backup").join("lodsettings"), keep: 5 };
        save_atomic(&path, &v.encode(), Some(&backups))?;
        self.reload_files()?;
        Ok(path)
    }

    /// `plugins.txt` of the open set for a generator, in a folder of its own. The game's file is not touched.
    pub fn lod_plugins(&self, dir: &Path) -> Result<PathBuf> {
        if self.is_modified() || !self.path().is_file() {
            return other(pick("save the plugin first: the generator reads the files from the disk",
                "сначала сохраните плагин: генератор читает файлы с диска"));
        }
        let order = LoadOrder { entries: self.set.plugins.iter().map(|l| l.entry.clone()).collect() };
        let ccc = parse_ccc(&std::fs::read_to_string(self.game.join("Skyrim.ccc")).unwrap_or_default());
        write_plugins(dir, &order, &ccc).map_err(text)
    }

    fn lod_state(&mut self) -> Result<State> {
        self.build_world()?;
        State::take(&self.set, self.world.as_ref().unwrap(), |w| self.lod_settings(w)).map_err(text)
    }

    /// Remember what the LOD in `output` was made from.
    pub fn lod_remember(&mut self, output: &Path) -> Result<()> {
        let now = self.lod_state()?;
        Ok(std::fs::write(output.join(STATE), now.to_text())?)
    }

    /// The blocks of 4 × 4 cells that differ from what the LOD in `output` was made from; `None` if it is not known.
    pub fn lod_changed(&mut self, output: &Path) -> Result<Option<Vec<LodChange>>> {
        let old = match std::fs::read_to_string(output.join(STATE)) {
            Ok(t) => State::from_text(&t).map_err(text)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        Ok(Some(old.changed(&self.lod_state()?)))
    }
}
