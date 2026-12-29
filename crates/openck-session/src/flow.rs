//! Water flow maps (docs/ck/water-flow.md). They are files in `Data`: a stroke is a step of the common history, and the
//! files are written together with the plugin ([`Session::save`]), as the CK does.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use openck_esp::{Backups, save_atomic};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_world::flow::{self, Change, FlowMap};
use openck_world::land::terrain::exterior_of;
use openck_world::{CellKind, water};

use crate::land::Brush;
use crate::{Result, Session, other};

/// What a brush of the CK's Water Flow Mode changes; several at once are possible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowTool {
    /// Turn the water along the way of the brush.
    pub direction: bool,
    /// How much a pass adds at the centre, −1..1.
    pub speed: f32,
    pub scale: f32,
    /// How much of the way to the new direction a pass goes, 0..1.
    pub strength: f32,
}

type Maps = BTreeMap<GlobalId, Option<Arc<FlowMap>>>;

/// A stroke that is being drawn.
pub struct FlowStroke {
    space: GlobalId,
    /// The touched cells before the stroke; `None` for one without a map.
    old: Maps,
    now: BTreeMap<GlobalId, FlowMap>,
}

/// The maps of a session.
#[derive(Default)]
pub(crate) struct Flows {
    /// The maps read or drawn so far.
    maps: HashMap<GlobalId, Option<Arc<FlowMap>>>,
    /// The edits by the numbers the history has: the maps before and after.
    edits: Vec<(Maps, Maps)>,
    /// What the files hold, for the cells that were edited.
    written: Maps,
}

impl Flows {
    fn set(&mut self, maps: &Maps) {
        self.maps.extend(maps.iter().map(|(g, m)| (*g, m.clone())));
    }

    /// Undo or redo the edit `n`.
    pub fn turn(&mut self, n: u64, redo: bool) {
        let Some((old, new)) = self.edits.get(n as usize) else { return };
        let maps = if redo { new.clone() } else { old.clone() };
        self.set(&maps);
    }
}

impl Session {
    /// The water of an exterior cell with its flow; `None` if it has none.
    pub fn flow_water(&self, cell: GlobalId) -> Option<flow::Water> {
        water::of_cell(self.world()?, &self.set, cell)
    }

    /// The path of a cell's map in `Data`.
    fn flow_path(&self, cell: GlobalId) -> Option<String> {
        let CellKind::Exterior { x, y, .. } = self.world()?.cells.get(&cell)?.kind else { return None };
        let &p = self.set.chain(cell).first()?;
        Some(flow::path(&self.set.plugins[p].entry.name, x, y))
    }

    /// The flow map of a cell as it is now, with the edits that are not saved.
    pub fn flow_map(&mut self, cell: GlobalId) -> Option<Arc<FlowMap>> {
        if let Some(m) = self.flows.maps.get(&cell) {
            return m.clone();
        }
        let path = self.flow_path(cell)?;
        // A file written after the start is not in the index of `fs`.
        let file = std::fs::read(self.game.join("Data").join(&path)).ok().or_else(|| self.fs.read(&path).ok().flatten());
        let map = match file.map(|f| FlowMap::parse(&f)) {
            Some(Ok(m)) => Some(Arc::new(m)),
            Some(Err(e)) => {
                self.warnings.push(format!("{path}: {e}"));
                None
            }
            None => None,
        };
        self.flows.maps.insert(cell, map.clone());
        map
    }

    /// Begin a stroke over the water of `cell`.
    pub fn flow_begin(&mut self, cell: GlobalId) -> Result<FlowStroke> {
        let Some((space, ..)) = exterior_of(self.build_world()?, cell) else {
            return other(pick("an interior has no flow map", "в интерьере нет карты течения"));
        };
        match self.flow_water(cell) {
            None => return other(pick("there is no water in the cell", "в ячейке нет воды")),
            Some(w) if !w.flows => {
                return other(tr!("water {} has the Enable Flowmap flag off: the game will not read the flow map",
                    "у воды {} выключен флаг Enable Flowmap: игра не прочтёт карту течения", self.describe(w.form)));
            }
            _ => {}
        }
        Ok(FlowStroke { space, old: Maps::new(), now: BTreeMap::new() })
    }

    /// Lead the stroke from `from` to `to` (world coordinates): one pass over the points on the way. Returns the maps of
    /// the cells it has changed.
    pub fn flow_draw(&mut self, k: &mut FlowStroke, tool: FlowTool, brush: Brush, from: [f32; 2], to: [f32; 2]) -> Vec<(GlobalId, FlowMap)> {
        const CELL: f32 = 4096.0;
        let way = [to[0] - from[0], to[1] - from[1]];
        let long = (way[0] * way[0] + way[1] * way[1]).sqrt();
        let turn = (tool.direction && long > 0.0).then(|| (way.map(|v| v / long), tool.strength));
        let change = Change { turn, speed: tool.speed, scale: tool.scale };
        if change == Change::default() {
            return Vec::new();
        }
        let radius = brush.radius.max(flow::SPACING * 0.75);
        let full = radius * (1.0 - brush.falloff.clamp(0.0, 1.0));
        // By the distance to the segment.
        let weight = |p: [f32; 2]| {
            let t = if long > 0.0 { (((p[0] - from[0]) * way[0] + (p[1] - from[1]) * way[1]) / (long * long)).clamp(0.0, 1.0) } else { 0.0 };
            let d = ((p[0] - from[0] - way[0] * t).powi(2) + (p[1] - from[1] - way[1] * t).powi(2)).sqrt();
            if d >= radius {
                0.0
            } else if d <= full {
                1.0
            } else {
                1.0 - (d - full) / (radius - full)
            }
        };
        let low = [0, 1].map(|a| ((from[a].min(to[a]) - radius) / CELL).floor() as i32);
        let high = [0, 1].map(|a| ((from[a].max(to[a]) + radius) / CELL).floor() as i32);
        let mut out = Vec::new();
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                let Some(cell) = self.world().and_then(|w| w.cell_at(k.space, x, y)) else { continue };
                let Some(water) = self.flow_water(cell).filter(|w| w.flows) else { continue };
                let corner = [x as f32 * CELL, y as f32 * CELL];
                let old = self.flow_map(cell);
                let mut map = k.now.get(&cell).cloned().unwrap_or_else(|| old.as_deref().cloned().unwrap_or_else(|| FlowMap::still(water.angle)));
                if map.draw(&change, |p| weight([p[0] + corner[0], p[1] + corner[1]])) {
                    k.old.entry(cell).or_insert(old);
                    k.now.insert(cell, map.clone());
                    out.push((cell, map));
                }
            }
        }
        out
    }

    /// Make the stroke an undo step. `false` if it has changed nothing.
    pub fn flow_commit(&mut self, k: FlowStroke) -> bool {
        if k.now.is_empty() {
            return false;
        }
        let new: Maps = k.now.into_iter().map(|(g, m)| (g, Some(Arc::new(m)))).collect();
        for (g, m) in &k.old {
            self.flows.written.entry(*g).or_insert_with(|| m.clone());
        }
        self.flows.set(&new);
        self.history.outside(pick("Water Flow", "Течение воды"), self.flows.edits.len() as u64);
        self.flows.edits.push((k.old, new));
        true
    }

    /// Write the maps that differ from their files, DDS and TGA; one that was undone to nothing is taken away. Old files
    /// go to `OpenCK_backup\Water`.
    pub(crate) fn write_flows(&mut self) -> Result<Vec<PathBuf>> {
        let backups = Backups { dir: self.game.join("OpenCK_backup").join("Water"), keep: 20 };
        let mut out = Vec::new();
        for cell in self.flows.written.keys().copied().collect::<Vec<_>>() {
            let now = self.flows.maps.get(&cell).cloned().flatten();
            if self.flows.written[&cell] == now {
                continue;
            }
            let Some(path) = self.flow_path(cell).map(|p| self.game.join("Data").join(p)) else { continue };
            for (ext, data) in [("dds", now.as_ref().map(|m| m.to_dds())), ("tga", now.as_ref().map(|m| m.to_tga()))] {
                let file = path.with_extension(ext);
                match data {
                    Some(d) => {
                        std::fs::create_dir_all(file.parent().unwrap())?;
                        save_atomic(&file, &d, Some(&backups))?;
                        out.push(file);
                    }
                    None if file.exists() => std::fs::remove_file(&file)?,
                    None => {}
                }
            }
            self.flows.written.insert(cell, now);
        }
        Ok(out)
    }
}
