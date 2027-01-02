//! Reports of the menus World, NavMesh and Character: tables over the whole set, each row with the form it is about
//! (docs/ck/reports.md). Where the CK writes a file, the columns and their order are the CK's.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use openck_dialogue::voice::{Report as Voices, Speakers};
use openck_esp::{Field, RecordFlags, Sig};
use openck_lang::{pick, tr};
use openck_mesh::nif::Nif;
use openck_plugins::GlobalId;
use openck_world::rooms::Rooms;
use openck_world::{CellKind, World};

use crate::dialogue::link;
use crate::folders::{find, u32_at};
use crate::{Error, Result, Session, other};

/// The base of map markers.
const MAP_MARKER: GlobalId = GlobalId(0x10);
/// More triangles in a cell, or fewer in a navmesh, are a warning of the CK's audit.
const MANY: usize = 1499;
const FEW: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Report {
    CocData,
    /// What the shared parts of forms hold.
    Components,
    CellPlacements,
    ChosenPlacements,
    Models,
    Textures,
    Cells,
    Interiors,
    ModelSizes,
    Archives,
    Condition,
    Locks,
    LeveledActors,
    Water,
    MapMarkers,
    Rooms,
    /// Of the cell in the Render Window; of the whole set.
    CellNavmeshes,
    NavAudit,
    Relationships,
    NeutralDialogue,
    VoiceTotals,
    /// The files of voice of topics that are not in the player's menu.
    VoiceList,
    PlayerDialogue,
    Aliases,
    SceneLines,
    /// Read from a file ([`Session::read_report`]).
    Comments,
    RenderFailures,
}

impl Report {
    pub const ALL: [Report; 27] = {
        use Report::*;
        [CocData, Components, CellPlacements, ChosenPlacements, Models, Textures, Cells, Interiors, ModelSizes, Archives, Condition, Locks, LeveledActors, Water, MapMarkers, Rooms, CellNavmeshes, NavAudit, Relationships, NeutralDialogue, VoiceTotals, VoiceList, PlayerDialogue, Aliases, SceneLines, Comments, RenderFailures]
    };
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportRow {
    pub form: Option<GlobalId>,
    pub cells: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportTable {
    pub columns: &'static [&'static str],
    pub rows: Vec<ReportRow>,
}

impl ReportTable {
    pub(crate) fn new(columns: &'static [&'static str]) -> ReportTable {
        ReportTable { columns, rows: Vec::new() }
    }

    pub(crate) fn add(&mut self, form: Option<GlobalId>, cells: Vec<String>) {
        self.rows.push(ReportRow { form, cells });
    }

    /// With tabs, or with commas and quotes.
    pub fn text(&self, comma: bool) -> String {
        let quoted = |s: &str| {
            if comma && s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.replace(['\t', '\r', '\n'], " ") }
        };
        let line = |v: Vec<String>| v.join(if comma { "," } else { "\t" }) + "\r\n";
        let mut out = line(self.columns.iter().map(|c| quoted(c)).collect());
        out.extend(self.rows.iter().map(|r| line(r.cells.iter().map(|c| quoted(c)).collect())));
        out
    }
}

pub(crate) fn hex(g: GlobalId) -> String {
    format!("{:08X}", g.0)
}

fn text(d: &[u8]) -> String {
    String::from_utf8_lossy(d).trim_end_matches('\0').to_string()
}

/// `f` of every item on several threads, in order.
fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(items.len()));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(x) = items.get(i) else { return };
                    let r = f(x);
                    out.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap();
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

/// The size of a model's bounds and its triangles.
fn measure(nif: &Nif) -> ([f32; 3], usize) {
    let Ok(scene) = openck_mesh::nif::scene(nif) else { return ([0.0; 3], 0) };
    let size = openck_world::bounds::scene_bounds(&scene).map_or([0.0; 3], |(lo, hi)| std::array::from_fn(|i| hi[i] - lo[i]));
    (size, scene.meshes.iter().map(|m| m.shape.triangles.len()).sum())
}

impl Session {
    /// Make a report. `cell` is the cell of the Render Window, `chosen` the references selected there.
    pub fn report(&mut self, what: Report, cell: Option<GlobalId>, chosen: &[GlobalId]) -> Result<ReportTable> {
        self.build_world()?;
        let here = || cell.ok_or_else(|| Error::Other(pick("open a cell in the Render Window",
            "откройте ячейку в окне рендера").into()));
        match what {
            Report::CocData => Ok(self.coc_data()),
            Report::Components => Ok(self.components()),
            Report::CellPlacements => {
                let refs = self.world().unwrap().refs_in(here()?);
                Ok(self.placements(&refs))
            }
            Report::ChosenPlacements if chosen.is_empty() => other(pick("nothing is selected in the Render Window",
                "ничего не выделено в окне рендера")),
            Report::ChosenPlacements => Ok(self.placements(chosen)),
            Report::Models => Ok(self.bad_models()),
            Report::Textures => Ok(self.missing_textures()),
            Report::Cells => Ok(self.bad_refs(false)),
            Report::Interiors => Ok(self.bad_refs(true)),
            Report::ModelSizes => Ok(self.model_sizes()),
            Report::Archives => Ok(self.archives()),
            Report::Condition => Ok(self.condition()),
            Report::Locks => Ok(self.locks()),
            Report::LeveledActors => Ok(self.leveled_actors()),
            Report::Water => Ok(self.placed_water()),
            Report::MapMarkers => Ok(self.map_markers()),
            Report::Rooms => Ok(self.room_problems()),
            Report::CellNavmeshes => {
                let c = here()?;
                Ok(self.navmesh_problems(c))
            }
            Report::NavAudit => Ok(self.nav_audit()),
            Report::Relationships => Ok(self.relationships()),
            Report::NeutralDialogue => Ok(self.neutral_dialogue()),
            Report::VoiceTotals => Ok(self.voice_totals()),
            Report::VoiceList => Ok(self.voice_list()),
            Report::PlayerDialogue => Ok(self.player_dialogue()),
            Report::Aliases => self.all_aliases(),
            Report::SceneLines => Ok(self.scene_lines()),
            Report::Comments | Report::RenderFailures => other(pick("the report is read from a file",
                "отчёт читается из файла")),
        }
    }

    fn w(&self) -> &World {
        self.world().expect("built by `report`")
    }

    /// The live references of the set that `f` takes, by FormID.
    fn refs_where(&self, f: impl Fn(&openck_world::RefInfo) -> bool) -> Vec<GlobalId> {
        let mut v: Vec<GlobalId> = self.w().refs.values().filter(|r| !r.deleted && f(r)).map(|r| r.id).collect();
        v.sort_unstable();
        v
    }

    /// The editor ID of a cell, or its world and coordinates.
    fn cell_name(&self, g: GlobalId) -> String {
        let Some(c) = self.w().cells.get(&g) else { return hex(g) };
        match c.kind {
            CellKind::Exterior { world, x, y } => format!("{} ({x}, {y}) {}", self.editor_id(world), c.edid).trim_end().to_string(),
            _ if c.edid.is_empty() => hex(g),
            _ => c.edid.clone(),
        }
    }

    fn place_name(&self, r: GlobalId) -> String {
        let w = self.w();
        w.refs.get(&r).map_or_else(String::new, |i| self.cell_name(w.shown_cell(i).unwrap_or(i.cell)))
    }

    /// The four things the CK writes into COCInfo.dat for each named exterior cell.
    fn coc_data(&self) -> ReportTable {
        let mut t = ReportTable::new(&["Cell", "World", "X", "Y"]);
        let mut cells: Vec<_> = self.w().cells.values().filter(|c| !c.deleted && !c.edid.is_empty()).collect();
        cells.sort_by_key(|c| c.id);
        for c in cells {
            if let CellKind::Exterior { world, x, y } = c.kind {
                t.add(Some(c.id), vec![c.edid.clone(), self.editor_id(world), x.to_string(), y.to_string()]);
            }
        }
        t
    }

    fn placements(&self, refs: &[GlobalId]) -> ReportTable {
        let mut t = ReportTable::new(&["Form ID", "Editor ID", "Base", "Type", "X", "Y", "Z", "Rot X", "Rot Y", "Rot Z", "Scale"]);
        for &g in refs {
            let Some(r) = self.w().refs.get(&g).filter(|r| !r.deleted) else { continue };
            let base = r.base.map_or_else(String::new, |b| Some(self.editor_id(b)).filter(|e| !e.is_empty()).unwrap_or_else(|| hex(b)));
            let sig = r.base.and_then(|b| self.sig_of(b)).map_or_else(String::new, |s| s.to_string());
            let mut cells = vec![hex(g), self.editor_id(g), base, sig];
            cells.extend(r.transform.pos.iter().map(|v| format!("{v:.4}")));
            cells.extend(r.transform.degrees().iter().map(|v| format!("{v:.4}")));
            cells.push(format!("{:.4}", r.transform.scale));
            t.add(Some(g), cells);
        }
        t
    }

    /// The files named by the subrecords of forms outside cells: the path and the first form that names it.
    fn named_files(&self, sigs: &[&[u8; 4]], root: &str) -> Vec<(String, GlobalId)> {
        let mut out: BTreeMap<String, GlobalId> = BTreeMap::new();
        for l in &self.set.plugins {
            for r in l.plugin.records() {
                if matches!(&r.sig().0, b"REFR" | b"ACHR" | b"CELL" | b"LAND" | b"NAVM" | b"INFO" | b"DIAL") {
                    continue;
                }
                let Some(g) = self.set.plugins.iter().position(|x| std::ptr::eq(x, l)).map(|p| self.set.to_global(p, r.form_id())) else { continue };
                // Only what is in effect.
                if !self.set.winner(g).is_some_and(|(_, w)| std::ptr::eq(w, r)) {
                    continue;
                }
                for f in r.fields().unwrap_or_default().iter().filter(|f| sigs.iter().any(|s| f.sig.0 == **s)) {
                    let path = text(&f.data).to_lowercase().replace('/', "\\");
                    if !path.trim().is_empty() {
                        let path = path.trim_start_matches('\\');
                        let full = if path.starts_with(root) { path.to_string() } else { format!("{root}{path}") };
                        out.entry(full).or_insert(g);
                    }
                }
            }
        }
        out.into_iter().collect()
    }

    fn models(&self) -> Vec<(String, GlobalId)> {
        let mut v = self.named_files(&[b"MODL", b"MOD2", b"MOD3", b"MOD4", b"MOD5"], "meshes\\");
        // MODL of an outfit part is a form, and of an effect shader there is none.
        v.retain(|(p, _)| p.ends_with(".nif"));
        v
    }

    fn bad_models(&self) -> ReportTable {
        let all = self.models();
        let found = each(&all, |(path, _)| match self.fs.read(path) {
            Ok(None) => Some(pick("no file", "нет файла").to_string()),
            Err(e) => Some(e.to_string()),
            Ok(Some(b)) => Nif::parse(&b).err().map(|e| e.to_string()),
        });
        let mut t = ReportTable::new(&["Model", "Form", "Problem"]);
        for ((path, g), why) in all.into_iter().zip(found) {
            if let Some(why) = why {
                t.add(Some(g), vec![path, self.describe(g), why]);
            }
        }
        t
    }

    fn model_sizes(&self) -> ReportTable {
        let all = self.models();
        let found = each(&all, |(path, _)| {
            let b = self.fs.read(path).ok()??;
            let (size, triangles) = Nif::parse(&b).ok().map(|n| measure(&n))?;
            Some((b.len(), size, triangles))
        });
        let mut t = ReportTable::new(&["Model", "Form", "Bytes", "Triangles", "X", "Y", "Z"]);
        for ((path, g), m) in all.into_iter().zip(found) {
            if let Some((bytes, size, triangles)) = m {
                let mut cells = vec![path, self.describe(g), bytes.to_string(), triangles.to_string()];
                cells.extend(size.map(|v| format!("{v:.1}")));
                t.add(Some(g), cells);
            }
        }
        t
    }

    fn missing_textures(&self) -> ReportTable {
        let mut t = ReportTable::new(&["Texture", "Form"]);
        let sigs = [b"ICON", b"MICO", b"ICO2", b"MIC2", b"TX00", b"TX01", b"TX02", b"TX03", b"TX04", b"TX05", b"TX06", b"TX07"];
        for (path, g) in self.named_files(&sigs, "textures\\") {
            if !self.fs.exists(&path) {
                t.add(Some(g), vec![path, self.describe(g)]);
            }
        }
        t
    }

    fn bad_refs(&self, inside: bool) -> ReportTable {
        let w = self.w();
        let mut found: Vec<(GlobalId, String)> = Vec::new();
        let mut models: HashMap<GlobalId, bool> = HashMap::new();
        for r in w.refs.values().filter(|r| !r.deleted) {
            let Some(b) = r.base else {
                found.push((r.id, pick("no base object", "нет базового объекта").into()));
                continue;
            };
            match self.set.winner(b) {
                None => found.push((r.id, tr!("base object {b} is not in the loaded plugins",
                    "базового объекта {b} нет в наборе"))),
                Some((_, x)) if x.header.flags.has(RecordFlags::DELETED) => found.push((r.id, tr!("base object {b} is deleted",
                    "базовый объект {b} удалён"))),
                _ => {
                    let missing = *models.entry(b).or_insert_with(|| self.model_of(b).is_some_and(|m| !self.fs.exists(&m.path)));
                    if missing {
                        found.push((r.id, tr!("no model of {}", "нет модели {}", self.describe(b))));
                    }
                }
            }
        }
        found.extend(openck_world::check::check(w, &self.set, &[]).into_iter().map(|p| (p.reference(), format!("{p:?}"))));
        let mut t = ReportTable::new(&["Cell", "Reference", "Problem"]);
        let interior = |g: GlobalId| w.refs.get(&g).and_then(|r| w.cells.get(&r.cell)).is_some_and(|c| c.kind == CellKind::Interior);
        found.retain(|(g, _)| !inside || interior(*g));
        found.sort();
        for (g, why) in found {
            t.add(Some(g), vec![self.place_name(g), hex(g), why]);
        }
        t.rows.sort_by(|a, b| a.cells[0].cmp(&b.cells[0]));
        t
    }

    fn archives(&self) -> ReportTable {
        let mut all: BTreeMap<&str, [usize; 2]> = BTreeMap::new();
        for p in self.fs.paths() {
            let sources = self.fs.sources(&String::from_utf8_lossy(p));
            for (i, s) in sources.iter().enumerate() {
                let n = all.entry(self.fs.describe(*s)).or_default();
                n[0] += 1;
                // The last one wins.
                n[1] += usize::from(i + 1 < sources.len());
            }
        }
        let mut t = ReportTable::new(&["Archive", "Files", "Overridden"]);
        // Loose files are named one by one.
        let (archives, loose): (Vec<_>, Vec<_>) = all.into_iter().partition(|(n, _)| n.to_lowercase().ends_with(".bsa"));
        for (name, [files, lost]) in archives {
            t.add(None, vec![name.to_string(), files.to_string(), lost.to_string()]);
        }
        let sum = loose.iter().fold([0, 0], |a, (_, n)| [a[0] + n[0], a[1] + n[1]]);
        t.add(None, vec!["Data".into(), sum[0].to_string(), sum[1].to_string()]);
        t
    }

    /// Weapons and armour, placed and in containers, that nothing says is worn down.
    fn condition(&mut self) -> ReportTable {
        let mut t = ReportTable::new(&[
            "REFERENCE ID", "REFERENCE NAME", "CELL ID", "CELL NAME", "CONTAINER ID", "CONTAINER NAME", "OBJECT ID", "OBJECT NAME",
        ]);
        let gear = |s: &Session, g: GlobalId| matches!(s.sig_of(g).map(|x| x.0), Some([b'W', b'E', b'A', b'P'] | [b'A', b'R', b'M', b'O']));
        for g in self.refs_where(|r| r.base.is_some()) {
            let (base, cell) = (self.w().refs[&g].base.unwrap(), self.w().refs[&g].cell);
            if !gear(self, base) {
                continue;
            }
            let worn = self.shown_fields(g).and_then(|(_, f)| Some(f32::from_bits(u32_at(&find(&f, b"XHLP")?.data, 0)?)));
            if worn.is_none_or(|h| h >= 1.0) {
                t.add(Some(g), vec![hex(g), self.editor_id(g), hex(cell), self.cell_name(cell), String::new(), String::new(), hex(base), self.editor_id(base)]);
            }
        }
        for g in self.forms_of(Sig(*b"CONT")) {
            let Some((p, f)) = self.shown_fields(g) else { continue };
            for (i, x) in f.iter().enumerate().filter(|(_, x)| x.sig.0 == *b"CNTO") {
                let item = u32_at(&x.data, 0).map(|id| self.set.to_global(p, openck_esp::FormId(id)));
                let coed = f.get(i + 1).filter(|n| n.sig.0 == *b"COED").and_then(|n| u32_at(&n.data, 8)).map(f32::from_bits);
                if let Some(item) = item.filter(|x| gear(self, *x))
                    && coed.is_none_or(|h| h >= 1.0)
                {
                    let none = String::new;
                    t.add(Some(g), vec![none(), none(), none(), none(), hex(g), self.editor_id(g), hex(item), self.editor_id(item)]);
                }
            }
        }
        t
    }

    /// Every door and container. A door without a lock or an owner of its own has those of the door it leads to.
    fn locks(&self) -> ReportTable {
        let mut t = ReportTable::new(&["Cell", "Reference", "Type", "Base", "Lock Level", "Leveled", "Key", "Owner"]);
        let mut kinds: HashMap<GlobalId, Option<&str>> = HashMap::new();
        for g in self.refs_where(|r| r.base.is_some()) {
            let Some(base) = self.w().refs[&g].base else { continue };
            let kind = *kinds.entry(base).or_insert_with(|| match self.sig_of(base).map(|s| s.0) {
                Some([b'D', b'O', b'O', b'R']) => Some("Door"),
                Some([b'C', b'O', b'N', b'T']) => Some("Container"),
                _ => None,
            });
            let Some((kind, (p, f))) = kind.zip(self.shown_fields(g)) else { continue };
            let far = link(self, p, &f, b"XTEL").and_then(|d| self.shown_fields(d));
            let sides = || [(p, &f)].into_iter().chain(far.as_ref().map(|(q, f)| (*q, f)));
            let lock = sides().find_map(|(q, f)| Some((q, find(f, b"XLOC")?.data.to_vec())));
            let rating = match lock.as_ref().map(|(_, d)| d.first().copied().unwrap_or(0)) {
                None => "0: Unlocked".into(),
                Some(0) => "1: Novice".into(),
                Some(1) => "1: Novice (1)".into(),
                Some(25) => "2: Apprentice (25)".into(),
                Some(50) => "3: Adept (50)".into(),
                Some(75) => "4: Expert (75)".into(),
                Some(100) => "5: Master (100)".into(),
                Some(255) => "6: Requires Key (255)".into(),
                Some(x) => x.to_string(),
            };
            let leveled = lock.as_ref().is_some_and(|(_, d)| d.get(8).is_some_and(|x| x & 4 != 0));
            let key = lock.as_ref().and_then(|(q, d)| Some(self.set.to_global(*q, openck_esp::FormId(u32_at(d, 4).filter(|x| *x != 0)?))));
            let edid = |x: Option<GlobalId>| x.map_or_else(String::new, |x| self.editor_id(x));
            let owner = sides().find_map(|(q, f)| link(self, q, f, b"XOWN"));
            let leveled = if leveled { "Y" } else { "N" };
            t.add(Some(g), vec![self.place_name(g), hex(g), kind.into(), self.editor_id(base), rating, leveled.into(), edid(key), edid(owner)]);
        }
        t.rows.sort_by(|a, b| a.cells[0].cmp(&b.cells[0]));
        t
    }

    /// The encounter zone of a reference: its own, of its cell, or of its world.
    fn zone_of(&self, g: GlobalId) -> Option<GlobalId> {
        let of = |x: GlobalId| self.shown_fields(x).and_then(|(p, f)| link(self, p, &f, b"XEZN"));
        let w = self.w();
        let cell = w.refs.get(&g).map(|r| w.shown_cell(r).unwrap_or(r.cell))?;
        of(g).or_else(|| of(cell)).or_else(|| w.cells.get(&cell)?.kind.world().and_then(of))
    }

    /// Actors whose level goes with the player's or who come from a leveled list.
    fn leveled_actors(&self) -> ReportTable {
        const PC_LEVEL_MULT: u32 = 0x80;
        let mut leveled: HashMap<GlobalId, bool> = HashMap::new();
        let mut t = ReportTable::new(&["Encounter Zone", "Min", "Max", "Cell", "Reference", "Actor"]);
        for g in self.refs_where(|r| r.sig.0 == *b"ACHR") {
            let Some(b) = self.w().refs[&g].base else { continue };
            let is = *leveled.entry(b).or_insert_with(|| {
                let mut at = b;
                for _ in 0..16 {
                    let Some((p, f)) = self.shown_fields(at) else { return false };
                    if self.sig_of(at).is_some_and(|s| s.0 == *b"LVLN") || find(&f, b"ACBS").and_then(|x| u32_at(&x.data, 0)).unwrap_or(0) & PC_LEVEL_MULT != 0 {
                        return true;
                    }
                    let Some(next) = link(self, p, &f, b"TPLT") else { return false };
                    at = next;
                }
                false
            });
            if !is {
                continue;
            }
            let zone = self.zone_of(g);
            let data = zone.and_then(|z| self.shown_fields(z)).and_then(|(_, f)| find(&f, b"DATA").map(|d| d.data.to_vec())).unwrap_or_default();
            let level = |i: usize| data.get(i).map_or_else(String::new, |x| (*x as i8).to_string());
            t.add(Some(g), vec![zone.map_or_else(String::new, |z| self.editor_id(z)), level(9), level(11), self.place_name(g), hex(g), self.editor_id(b)]);
        }
        t.rows.sort_by(|a, b| a.cells[0].cmp(&b.cells[0]));
        t
    }

    /// Placed water that is tilted, or lies in the plane of the water of its cell, where the two flicker.
    fn placed_water(&self) -> ReportTable {
        let mut t = ReportTable::new(&["Cell", "Reference", "Base", "Problem"]);
        let mut water: HashMap<GlobalId, bool> = HashMap::new();
        for g in self.refs_where(|r| r.base.is_some()) {
            let r = &self.w().refs[&g];
            let b = r.base.unwrap();
            if !*water.entry(b).or_insert_with(|| self.is_water(b)) {
                continue;
            }
            let cell = self.w().shown_cell(r).unwrap_or(r.cell);
            let level = openck_world::water::level(self.w(), &self.set, cell);
            let d = r.transform.degrees();
            let tilted = d[..2].iter().any(|a| a.min(360.0 - a) > 0.1);
            let why = match level {
                _ if tilted => pick("tilted", "наклонена"),
                Some(z) if (z - r.transform.pos[2]).abs() < 1.0 => pick("at the water level of the cell",
                    "на уровне воды ячейки"),
                _ => continue,
            };
            t.add(Some(g), vec![self.cell_name(cell), hex(g), self.editor_id(b), why.into()]);
        }
        t
    }

    fn map_markers(&self) -> ReportTable {
        let mut t = ReportTable::new(&["Form ID", "Editor ID", "Name", "Type", "Visible", "Can Travel To", "Radius", "World", "X", "Y", "Z"]);
        for g in self.refs_where(|r| r.base == Some(MAP_MARKER)) {
            let Some((p, f)) = self.shown_fields(g) else { continue };
            let flags = find(&f, b"FNAM").and_then(|x| x.data.first().copied()).unwrap_or(0);
            let kind = find(&f, b"TNAM").and_then(|x| x.data.first().copied()).unwrap_or(0);
            let radius = find(&f, b"XRDS").and_then(|x| u32_at(&x.data, 0)).map_or(0.0, f32::from_bits);
            let r = &self.w().refs[&g];
            let world = self.w().cells.get(&r.cell).and_then(|c| c.kind.world());
            let yes = |b: u8| if flags & b != 0 { "1" } else { "0" }.to_string();
            let mut cells = vec![hex(g), self.editor_id(g), find(&f, b"FULL").map_or_else(String::new, |x| self.string_of(p, Sig(*b"REFR"), x)), kind.to_string(), yes(1), yes(2), format!("{radius}")];
            cells.push(world.map_or_else(|| self.cell_name(r.cell), |w| self.editor_id(w)));
            cells.extend(r.transform.pos.map(|v| format!("{v:.1}")));
            t.add(Some(g), cells);
        }
        t
    }

    fn room_problems(&self) -> ReportTable {
        let mut t = ReportTable::new(&["Cell", "Reference", "Problem"]);
        for c in self.w().interiors() {
            for (g, p) in Rooms::of_cell(self.w(), &self.set, c.id).check(&self.set) {
                t.add(Some(g), vec![c.edid.clone(), hex(g), format!("{p:?}")]);
            }
        }
        t
    }

    fn navmesh_problems(&self, cell: GlobalId) -> ReportTable {
        let mut t = ReportTable::new(&["Navmesh", "Problem"]);
        let here: HashSet<GlobalId> = self.w().navmeshes_in(cell).iter().copied().collect();
        for p in openck_world::navmesh::check::check(self.w(), &self.set, None) {
            if here.contains(&p.navmesh) {
                t.add(Some(p.navmesh), vec![hex(p.navmesh), format!("{:?}", p.kind)]);
            }
        }
        t
    }

    /// The CK's NavMeshAudit….csv.
    fn nav_audit(&self) -> ReportTable {
        let mut t = ReportTable::new(&["WORLDSPACE", "CELL NAME", "TOTAL NAVMESHES", "TOTAL TRIANGLES", "MIN NAVMESH", "MAX NAVMESH", "COMMENT"]);
        let w = self.w();
        let mut cells: Vec<_> = w.cells.values().filter(|c| !c.deleted).collect();
        cells.sort_by_key(|c| c.id);
        for c in cells {
            let sizes: Vec<(usize, bool)> = w
                .navmeshes_in(c.id)
                .iter()
                .filter(|g| w.navmeshes.get(g).is_some_and(|n| !n.deleted))
                .filter_map(|g| openck_world::navmesh::geometry_of(self.shown(*g)?.1).ok()?)
                // Without an edge link and a door nothing leads to it.
                .map(|g| (g.triangles.len(), g.edge_links.is_empty() && g.doors.is_empty()))
                .collect();
            let (Some(min), Some(max)) = (sizes.iter().map(|x| x.0).min(), sizes.iter().map(|x| x.0).max()) else { continue };
            let total: usize = sizes.iter().map(|x| x.0).sum();
            let alone = if sizes.len() > 1 { sizes.iter().filter(|x| x.1).count() } else { 0 };
            let mut why = match alone {
                0 => String::new(),
                1 => " (Warning 1 Unconnected NavMesh) ".into(),
                n => format!(" (Warning {n} Unconnected NavMeshes) "),
            };
            if total > MANY {
                why += " (Warning large number of total triangles)";
            }
            if min < FEW {
                why += " (Warning small number of triangles in a single navmesh) ";
            }
            let place = match c.kind {
                CellKind::Exterior { world, x, y } => format!("'{}' ({:08X}) ({x}, {y})", self.editor_id(world), world.0),
                _ => "Interior".into(),
            };
            t.add(Some(c.id), vec![place, format!("'{}' ({:08X})", c.edid, c.id.0), sizes.len().to_string(), total.to_string(), min.to_string(), max.to_string(), why]);
        }
        t
    }

    fn relationships(&mut self) -> ReportTable {
        const RANKS: [&str; 9] = ["Lover", "Ally", "Confidant", "Friend", "Acquaintance", "Rival", "Foe", "Enemy", "Archnemesis"];
        let mut t = ReportTable::new(&["Form ID", "Editor ID", "Parent", "Child", "Rank", "Association Type", "Secret"]);
        for g in self.forms_of(Sig(*b"RELA")) {
            let Some((p, f)) = self.shown_fields(g) else { continue };
            let Some(d) = find(&f, b"DATA").map(|x| x.data.to_vec()) else { continue };
            let form = |at| u32_at(&d, at).filter(|x| *x != 0).map_or_else(String::new, |x| self.editor_id(self.set.to_global(p, openck_esp::FormId(x))));
            let rank = d.get(8).map_or("", |r| RANKS.get(*r as usize).copied().unwrap_or("?"));
            let secret = d.get(11).is_some_and(|x| x & 0x80 != 0);
            t.add(Some(g), vec![hex(g), self.editor_id(g), form(0), form(4), rank.into(), form(12), if secret { "1" } else { "0" }.into()]);
        }
        t
    }

    fn neutral_dialogue(&mut self) -> ReportTable {
        let mut t = ReportTable::new(&["Quest", "Topic", "Info", "Response", "Value", "Text"]);
        let talk = self.talk();
        for topic in talk.topics.values() {
            for &i in &topic.infos {
                let Some((p, r)) = self.shown(i) else { continue };
                let f = r.fields().unwrap_or_default();
                for (n, x) in f.iter().enumerate().filter(|(_, x)| x.sig.0 == *b"TRDT") {
                    if u32_at(&x.data, 0) != Some(0) {
                        continue;
                    }
                    let said = f[n..].iter().find(|x| x.sig.0 == *b"NAM1").map(|x| self.string_of(p, Sig(*b"INFO"), x)).unwrap_or_default();
                    let number = x.data.get(12).copied().unwrap_or(0);
                    let quest = topic.quest.map_or_else(String::new, |q| self.editor_id(q));
                    let value = u32_at(&x.data, 4).unwrap_or(0);
                    t.add(Some(i), vec![quest, topic.edid.clone(), hex(i), number.to_string(), value.to_string(), said]);
                }
            }
        }
        t
    }

    /// The text of a subrecord: a line of the plugin's strings, or the subrecord itself.
    fn string_of(&self, p: usize, rec: Sig, f: &Field) -> String {
        if self.localized(p) {
            return u32_at(&f.data, 0).filter(|x| *x != 0).and_then(|id| self.lstring(p, rec, f.sig, id)).unwrap_or_default();
        }
        self.encoding.decode(f.data.strip_suffix(&[0]).unwrap_or(&f.data))
    }

    fn voice_totals(&self) -> ReportTable {
        let sp = Speakers::build(&self.set);
        let r = Voices::build(&self.set, &self.fs, &sp, None);
        // Quest → lines, files, missing files.
        let mut all: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
        for l in &r.lines {
            let n = all.entry(&l.quest).or_default();
            n[0] += l.responses.len();
            n[1] += l.responses.len() * l.voices.len();
        }
        for m in &r.missing {
            all.entry(&r.lines[m.line].quest).or_default()[2] += 1;
        }
        let quests: HashMap<String, GlobalId> = self.set.plugins.iter().enumerate().flat_map(|(p, l)| {
            l.plugin.records().into_iter().filter(|r| r.sig().0 == *b"QUST").map(move |r| (p, r.form_id()))
        }).map(|(p, id)| self.set.to_global(p, id)).map(|g| (self.editor_id(g), g)).collect();
        let mut t = ReportTable::new(&["Quest", "Lines", "Voice files", "Missing"]);
        for (q, n) in all {
            t.add(quests.get(q).copied(), vec![q.to_string(), n[0].to_string(), n[1].to_string(), n[2].to_string()]);
        }
        t
    }

    fn voice_list(&mut self) -> ReportTable {
        let talk = self.talk();
        let menu: BTreeSet<GlobalId> = talk.topics.values().filter(|x| x.category == 0).flat_map(|x| x.infos.iter().copied()).collect();
        let sp = Speakers::build(&self.set);
        let r = Voices::build(&self.set, &self.fs, &sp, None);
        let mut t = ReportTable::new(&["File"]);
        for l in r.lines.iter().filter(|l| !menu.contains(&l.info)) {
            let plugin = &self.set.plugins[l.owner].entry.name;
            for v in &l.voices {
                let voice = sp.voice_types.get(v).map_or("", |x| &x.edid);
                for n in &l.responses {
                    let stem = format!("{}_{:08X}_{n}", l.prefix, l.name_id);
                    t.add(Some(l.info), vec![openck_dialogue::voice::path::voice_path(plugin, voice, &stem, "fuz")]);
                }
            }
        }
        t
    }

    fn player_dialogue(&mut self) -> ReportTable {
        let mut t = ReportTable::new(&["Quest", "Topic", "Info", "Text"]);
        let talk = self.talk();
        for topic in talk.topics.values().filter(|x| x.category == 0) {
            let quest = topic.quest.map_or_else(String::new, |q| self.editor_id(q));
            if !topic.text.is_empty() {
                t.add(Some(topic.form), vec![quest.clone(), topic.edid.clone(), String::new(), topic.text.clone()]);
            }
            for &i in &topic.infos {
                let said = self.shown_fields(i).and_then(|(p, f)| Some(self.string_of(p, Sig(*b"INFO"), find(&f, b"RNAM")?)));
                if let Some(x) = said.filter(|x| !x.is_empty()) {
                    t.add(Some(i), vec![quest.clone(), topic.edid.clone(), hex(i), x]);
                }
            }
        }
        t.rows.sort_by(|a, b| a.cells[..2].cmp(&b.cells[..2]));
        t
    }

    fn all_aliases(&mut self) -> Result<ReportTable> {
        let mut t = ReportTable::new(&["Quest", "Alias", "Name", "Type"]);
        for g in self.forms_of(Sig(*b"QUST")) {
            let Some((_, f)) = self.shown_fields(g) else { continue };
            let quest = self.editor_id(g);
            for (i, x) in f.iter().enumerate().filter(|(_, x)| matches!(&x.sig.0, b"ALST" | b"ALLS")) {
                let name = f[i..].iter().find(|n| n.sig.0 == *b"ALID").map(|n| text(&n.data)).unwrap_or_default();
                let kind = if x.sig.0 == *b"ALLS" { "Location" } else { "Reference" };
                t.add(Some(g), vec![quest.clone(), u32_at(&x.data, 0).unwrap_or(0).to_string(), name, kind.into()]);
            }
        }
        Ok(t)
    }

    /// The dialogue of scenes in the order of their actions.
    fn scene_lines(&mut self) -> ReportTable {
        let mut t = ReportTable::new(&["Quest", "Scene", "Phase", "Alias", "Topic", "Text"]);
        let talk = self.talk();
        for g in self.forms_of(Sig(*b"SCEN")) {
            let Some((p, f)) = self.shown_fields(g) else { continue };
            // The last one: a PNAM of an action, before it, is a package.
            let at = f.iter().rposition(|x| x.sig.0 == *b"PNAM").unwrap_or(0);
            let quest = link(self, p, &f[at..], b"PNAM").map_or_else(String::new, |q| self.editor_id(q));
            let edid = self.editor_id(g);
            let starts: Vec<usize> = f.iter().enumerate().filter(|(_, x)| x.sig.0 == *b"ANAM" && x.data.len() == 2).map(|(i, _)| i).collect();
            let mut lines = Vec::new();
            for (k, &i) in starts.iter().enumerate() {
                let part = &f[i..starts.get(k + 1).copied().unwrap_or(f.len())];
                let num = |sig| find(part, sig).and_then(|x| u32_at(&x.data, 0));
                let kind = u16::from_le_bytes([f[i].data[0], f[i].data[1]]);
                let Some(topic) = link(self, p, part, b"DATA").filter(|_| kind == 0) else { continue };
                let alias = num(b"ALID").map_or_else(String::new, |x| (x as i32).to_string());
                for &i in talk.topics.get(&topic).map_or(&[][..], |x| &x.infos) {
                    lines.push((num(b"SNAM").unwrap_or(0), i, vec![quest.clone(), edid.clone(), String::new(), alias.clone(), self.editor_id(topic), self.talk_info(i).text]));
                }
            }
            lines.sort_by_key(|x| x.0);
            for (phase, i, mut cells) in lines {
                cells[2] = phase.to_string();
                t.add(Some(i), cells);
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_as_text() {
        let mut t = ReportTable::new(&["A", "B"]);
        t.add(None, vec!["x, \"y\"".into(), "a\tb".into()]);
        assert_eq!(t.text(true), "A,B\r\n\"x, \"\"y\"\"\",a b\r\n");
        assert_eq!(t.text(false), "A\tB\r\nx, \"y\"\ta b\r\n");
    }

    #[test]
    fn threads_keep_the_order() {
        let v: Vec<usize> = (0..500).collect();
        assert_eq!(each(&v, |x| x * 2), v.iter().map(|x| x * 2).collect::<Vec<_>>());
    }
}
