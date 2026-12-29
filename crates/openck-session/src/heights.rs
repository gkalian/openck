//! The Heightmap Editor's side of the plugin (docs/ck/heightmap.md): a map is read from the landscapes of a world, edited
//! apart from the session, and written back as one undo step.

use std::collections::BTreeMap;
use std::path::PathBuf;

use openck_esp::{Backups, CellPlace, Field, Record, RecordHeader, Sig, save_atomic};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_world::land::format::Land;
use openck_world::land::map::HeightMap;
use openck_world::land::terrain::{Fill, State};
use openck_world::{CellInfo, CellKind};

use crate::{Result, Session, other};

/// A world and where its landscape is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandWorld {
    pub form: GlobalId,
    pub edid: String,
    /// The south-western and the north-eastern cells with a landscape; `None` if there is none.
    pub bounds: Option<[[i32; 2]; 2]>,
    /// Every cell with a landscape.
    pub cells: Vec<[i32; 2]>,
}

/// What [`Session::height_save`] has written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeightSaved {
    /// Landscapes, the new ones among them.
    pub lands: usize,
    /// New cells of the world.
    pub cells: usize,
    /// Points moved to make a cliff no steeper than the format holds.
    pub eased: usize,
}

impl Session {
    /// The worlds by their Editor IDs. One that takes the landscape of its parent has no cells of its own here.
    pub fn land_worlds(&mut self) -> Result<Vec<LandWorld>> {
        let w = self.build_world()?;
        let mut cells: BTreeMap<GlobalId, Vec<[i32; 2]>> = BTreeMap::new();
        for c in w.cells.values() {
            if let CellKind::Exterior { world, x, y } = c.kind
                && w.land_of(c.id).is_some()
            {
                cells.entry(world).or_default().push([x, y]);
            }
        }
        let mut out: Vec<LandWorld> = w
            .worlds
            .values()
            .map(|i| {
                let cells = cells.remove(&i.id).unwrap_or_default();
                let of = |f: fn(i32, i32) -> i32| Some([0, 1].map(|a| cells.iter().map(|c| c[a]).reduce(f).unwrap_or(0)));
                let bounds = of(i32::min).zip(of(i32::max)).filter(|_| !cells.is_empty()).map(|(a, b)| [a, b]);
                LandWorld { form: i.id, edid: i.edid.clone(), bounds, cells }
            })
            .collect();
        out.sort_by_key(|w| w.edid.to_lowercase());
        Ok(out)
    }

    /// The heights of `cells` × `cells` cells of a world from the south-western `corner`. Where there is no landscape,
    /// the default height of the world.
    pub fn height_map(&mut self, space: GlobalId, corner: [i32; 2], cells: usize) -> Result<HeightMap> {
        self.build_world()?;
        let w = self.world().unwrap();
        if !w.worlds.contains_key(&space) {
            return other(tr!("no world {space}", "мира {space} нет"));
        }
        let mut z = 0.0;
        self.terrain(w, space, State::default(), |t| {
            z = t.default_height()?;
            Ok(())
        })?;
        let mut out = HeightMap::new(corner, cells, z);
        // With the cells round the map: its edge is theirs too.
        for y in corner[1] - 1..=corner[1] + cells as i32 {
            for x in corner[0] - 1..=corner[0] + cells as i32 {
                let land = w.cell_at(space, x, y).and_then(|c| w.land_of(c)).and_then(|g| self.shown(g));
                if let Some(h) = land.and_then(|(_, r)| Land::decode(&r.fields().ok()?).heights) {
                    out.put(x, y, &h);
                }
            }
        }
        Ok(out)
    }

    /// Write the changes of a map into the active plugin as one undo step, with the cells and the landscapes that were
    /// not there. The map is eased first ([`HeightMap::settle`]), so it may look a little different afterwards.
    pub fn height_save(&mut self, space: GlobalId, map: &mut HeightMap) -> Result<HeightSaved> {
        let eased = map.settle();
        let changes = map.changes();
        if changes.points.is_empty() {
            map.mark_saved();
            return Ok(HeightSaved::default());
        }
        self.build_world()?;
        let done = self.placing(pick("Height Map", "Карта высот"), |s| {
            let w = s.world.as_ref().unwrap();
            let missing: Vec<_> = changes.cells.iter().copied().filter(|(x, y)| w.cell_at(space, *x, *y).is_none()).collect();
            s.add_cells(space, &missing)?;
            let mut sources = Default::default();
            let mut lands = 0;
            let state = s.terrain(s.world.as_ref().unwrap(), space, State::default(), |t| {
                for &(x, y) in &changes.cells {
                    t.create(x, y, Fill::Default)?;
                }
                t.set_heights(&changes.points)?;
                sources = t.sources();
                lands = t.dirty().len();
                Ok(())
            })?;
            s.store_land(space, state, sources)?;
            Ok(HeightSaved { lands, cells: missing.len(), eased })
        })?;
        map.mark_saved();
        Ok(done)
    }

    /// «DeleteAllCells»: take the cells of the map with all that is in them out of the active plugin: its own ones are gone,
    /// those of the masters are again as the masters have them. Returns how many.
    pub fn height_delete(&mut self, space: GlobalId, corner: [i32; 2], cells: usize) -> Result<usize> {
        let w = self.build_world()?;
        let area = |v: i32, i: usize| (corner[i]..corner[i] + cells as i32).contains(&v);
        let all: Vec<GlobalId> = w.cells.values().filter(|c| matches!(c.kind, CellKind::Exterior { world, x, y } if world == space && area(x, 0) && area(y, 1))).map(|c| c.id).collect();
        let p = self.active;
        let ours: Vec<_> = all.into_iter().filter(|g| self.set.record(p, *g).is_some()).filter_map(|g| self.set.to_local(p, g)).collect();
        if ours.is_empty() {
            return Ok(0);
        }
        self.placing(pick("Delete Height Map Cells", "Удаление ячеек карты высот"), |s| {
            for id in &ours {
                s.history.remove(&mut s.set.plugins[p].plugin, *id)?;
            }
            s.set.reindex(p)?;
            Ok(())
        })?;
        self.world = None;
        Ok(ours.len())
    }

    /// Where the CK keeps the RAW pictures of the Heightmap Editor.
    pub fn height_folder(&self) -> PathBuf {
        self.game.join("Data").join("HeightField")
    }

    /// The four quarters of a map of 64 cells as `Q1.raw`–`Q4.raw`; what was there goes to `OpenCK_backup\\HeightField`.
    pub fn height_export(&self, map: &HeightMap, shift: i32) -> Result<()> {
        let dir = self.height_folder();
        std::fs::create_dir_all(&dir)?;
        let backups = Backups { dir: self.game.join("OpenCK_backup").join("HeightField"), keep: 5 };
        for q in 1..=4 {
            let Some(raw) = map.to_raw(q, shift) else { return other(pick("only a map of 64 cells can be RAW",
                "RAW бывает только у карты в 64 ячейки")) };
            save_atomic(&dir.join(format!("Q{q}.raw")), &raw, Some(&backups))?;
        }
        Ok(())
    }

    /// Take the quarters that are in the folder; returns how many. The map is not touched if one of them does not fit.
    pub fn height_import(&self, map: &mut HeightMap, shift: i32) -> Result<usize> {
        let mut new = map.clone();
        let mut n = 0;
        for q in 1..=4 {
            let path = self.height_folder().join(format!("Q{q}.raw"));
            if !path.exists() {
                continue;
            }
            if !new.from_raw(q, &std::fs::read(&path)?, shift) {
                return other(tr!("{}: a 1024 × 1024 RAW of 16 bits is needed",
                    "{}: нужен RAW 1024 × 1024 по 16 бит", path.display()));
            }
            n += 1;
        }
        if n > 0 {
            *map = new;
        }
        Ok(n)
    }

    /// New exterior cells inside an open step, with what the CK writes into an empty one.
    fn add_cells(&mut self, space: GlobalId, at: &[(i32, i32)]) -> Result<()> {
        if at.is_empty() {
            return Ok(());
        }
        self.ensure_override(space)?;
        // Copying the world may have dropped the index.
        self.build_world()?;
        let p = self.active;
        let Some(world) = self.set.to_local(p, space) else { return other(tr!("world {space} is not visible to the active plugin",
            "мир {space} не виден активному плагину")) };
        let mut ids = self.set.plugins[p].plugin.object_ids();
        let mut made = Vec::new();
        for &(x, y) in at {
            let Some(id) = ids.alloc() else { return other(pick("the active plugin has no object IDs left",
                "в активном плагине кончились object ID")) };
            made.push((id, x, y));
        }
        let new = made.clone();
        self.edit_refs(|_, history, plugin| {
            for (id, x, y) in new {
                let mut r = Record::new(RecordHeader::new(Sig(*b"CELL"), id), Vec::new());
                let mut grid = x.to_le_bytes().to_vec();
                grid.extend(y.to_le_bytes());
                grid.extend([0; 4]);
                let field = |s: &[u8; 4], d: Vec<u8>| Field::new(Sig(*s), d);
                r.set_fields(vec![
                    // Has Water.
                    field(b"DATA", vec![2, 0]),
                    field(b"XCLC", grid),
                    field(b"LTMP", vec![0; 4]),
                    // The largest number: the water height of the world.
                    field(b"XCLW", f32::MAX.to_le_bytes().to_vec()),
                ]);
                history.insert_cell(plugin, r, None, CellPlace::Exterior { world, x, y })?;
                history.reserve_id(plugin, id);
            }
            Ok(Vec::new())
        })?;
        for (id, x, y) in made {
            let id = self.set.to_global(p, id);
            let kind = CellKind::Exterior { world: space, x, y };
            self.world.as_mut().unwrap().put_cell(CellInfo { id, plugin: p, edid: String::new(), kind, deleted: false });
        }
        Ok(())
    }
}
