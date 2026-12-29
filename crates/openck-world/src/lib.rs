//! The world over a plugin set: worlds (WRLD), cells (CELL), placed references (REFR, ACHR, P***) as
//! the game sees them after all overrides.
//!
//! [`World::build`] goes through all plugins once in load order. For each form the
//! winning (last) version is taken, together with its place in the tree: a reference's cell is given by the G8/G9 group
//! the winner's record lies in, a cell's world by the G1 group.
//!
//! Persistent exterior references lie in the world's persistent cell (the first CELL in G1), but are shown
//! in the cell of their coordinates: [`World::refs_in`] returns them together with the cell's own references.
//!
//! Modules: [`transform`]: a reference's position, rotation and scale; [`edit`]: copying a record between
//! plugins (override) and moving a reference into another cell; [`check`]: reference checks; [`bounds`]:
//! OBND from the model.

use std::collections::HashMap;

use openck_esp::{FormId, GroupType, Record, Sig};
use openck_lang::tr;
use openck_plugins::{GlobalId, PluginSet};

pub mod bounds;
pub mod lighting;
pub mod max_height;
pub mod occlusion;
pub mod rooms;
pub mod check;
pub mod edit;
pub mod flow;
pub mod transform;
pub mod water;

pub use transform::{Mat3, Transform};

/// Exterior cell side in game units.
pub const CELL_SIZE: f32 = 4096.0;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Model(#[from] openck_model::Error),
    #[error(transparent)]
    History(#[from] openck_history::Error),
    #[error("{}", tr!("form {_0} is not in the loaded plugins", "формы {_0} нет в наборе"))]
    NoForm(GlobalId),
    #[error("{}", tr!("{_0} is not a reference", "{_0} не ссылка"))]
    NotRef(GlobalId),
    #[error("{}", tr!("world {world} has no cell ({x}, {y})", "в мире {world} нет ячейки ({x}, {y})"))]
    NoCell { world: GlobalId, x: i32, y: i32 },
    #[error("{}", tr!("plugin {plugin} cannot link to {form}: its file is not among the masters",
        "плагин {plugin} не может сослаться на {form}: её файла нет среди его мастеров"))]
    Unreachable { plugin: String, form: GlobalId },
    #[error("{}", tr!("type {_0} is not decoded by the schema", "тип {_0} не разбирается схемой"))]
    NoSchema(Sig),
    #[error("{}", tr!("{_0} {_1}: some subrecords are not decoded by the schema, the FormIDs in them cannot be converted",
        "{_0} {_1}: часть подзаписей не разобрана схемой, FormID в них не перевести"))]
    RawFields(Sig, GlobalId),
    #[error("{}", tr!("{_0}: copying an lstring into a localized plugin is not supported",
        "{_0}: копия lstring в локализованный плагин не поддержана"))]
    LocalizedTarget(GlobalId),
    #[error("{}", tr!("no string {_1} for {_0}", "нет строки {_1} для {_0}"))]
    NoString(Sig, u32),
    #[error("{}", tr!("world {_0} has no persistent cell", "у мира {_0} нет постоянной ячейки"))]
    NoPersistentCell(GlobalId),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The exterior cell for world coordinates: `floor(x / 4096)`, `floor(y / 4096)`.
pub fn grid_of(x: f32, y: f32) -> (i32, i32) {
    (
        (x / CELL_SIZE).floor() as i32,
        (y / CELL_SIZE).floor() as i32,
    )
}

/// Where the cell is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellKind {
    Interior,
    Exterior {
        world: GlobalId,
        x: i32,
        y: i32,
    },
    /// The world's persistent cell (the first CELL in G1).
    Persistent {
        world: GlobalId,
    },
}

impl CellKind {
    pub fn world(self) -> Option<GlobalId> {
        match self {
            CellKind::Interior => None,
            CellKind::Exterior { world, .. } | CellKind::Persistent { world } => Some(world),
        }
    }
}

#[derive(Clone, Debug)]
pub struct WorldInfo {
    pub id: GlobalId,
    /// The plugin of the winning version.
    pub plugin: usize,
    pub edid: String,
    /// The parent world (WNAM).
    pub parent: Option<GlobalId>,
    /// The world's persistent cell (the winner among the plugins that have it).
    pub persistent_cell: Option<GlobalId>,
}

#[derive(Clone, Debug)]
pub struct CellInfo {
    pub id: GlobalId,
    pub plugin: usize,
    pub edid: String,
    pub kind: CellKind,
    pub deleted: bool,
}

/// Enable parent (XESP).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EnableParent {
    pub parent: GlobalId,
    /// Bit 0 is "opposite" (enabled when the parent is disabled), bit 1 Pop In.
    pub flags: u8,
}

/// Linked reference (XLKR).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Linked {
    pub keyword: Option<GlobalId>,
    pub target: GlobalId,
}

#[derive(Clone, Debug)]
pub struct RefInfo {
    pub id: GlobalId,
    pub plugin: usize,
    pub sig: Sig,
    /// The base object (NAME).
    pub base: Option<GlobalId>,
    /// The cell in whose group the winner's record lies.
    pub cell: GlobalId,
    /// Lies in G8 (persistent).
    pub persistent: bool,
    pub deleted: bool,
    /// Initially Disabled (record flag 0x800).
    pub disabled: bool,
    pub transform: Transform,
    pub enable_parent: Option<EnableParent>,
    pub linked: Vec<Linked>,
}

/// A cell record that is not a reference: LAND or NAVM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPart {
    pub id: GlobalId,
    /// The plugin of the winning version.
    pub plugin: usize,
    pub cell: GlobalId,
    pub deleted: bool,
}

/// The Initially Disabled reference record flag.
pub const INITIALLY_DISABLED: u32 = 0x0000_0800;

/// The set's world.
#[derive(Debug, Default)]
pub struct World {
    pub worlds: HashMap<GlobalId, WorldInfo>,
    pub cells: HashMap<GlobalId, CellInfo>,
    pub refs: HashMap<GlobalId, RefInfo>,
    /// The set's LAND.
    pub lands: HashMap<GlobalId, CellPart>,
    /// The set's NAVM.
    pub navmeshes: HashMap<GlobalId, CellPart>,
    /// The cell's LAND.
    cell_land: HashMap<GlobalId, GlobalId>,
    /// The cell's NAVMs.
    cell_navmeshes: HashMap<GlobalId, Vec<GlobalId>>,
    grid: HashMap<(GlobalId, i32, i32), GlobalId>,
    /// References lying in the cell's groups.
    cell_refs: HashMap<GlobalId, Vec<GlobalId>>,
    /// References of the world's persistent cell, by the cell of their coordinates.
    by_position: HashMap<(GlobalId, i32, i32), Vec<GlobalId>>,
}

fn zstr(b: &[u8]) -> String {
    let b = b.strip_suffix(b"\0").unwrap_or(b);
    String::from_utf8_lossy(b).into_owned()
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A non-zero FormID field → global.
fn global(set: &PluginSet, p: usize, id: u32) -> Option<GlobalId> {
    (id != 0).then(|| set.to_global(p, FormId(id)))
}

/// A reference from a record (without cell and plugin: its place in the tree knows them).
pub fn ref_info(
    set: &PluginSet,
    p: usize,
    r: &Record,
    cell: GlobalId,
    persistent: bool,
) -> Result<RefInfo> {
    let fields = r.fields()?;
    let get = |s: &[u8; 4]| fields.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
    let mut linked = Vec::new();
    for f in fields.iter().filter(|f| f.sig.0 == *b"XLKR") {
        // 8 bytes are a keyword and a reference, 4 only a reference.
        let (kw, target) = match f.data.len() {
            4 => (0, u32_at(&f.data, 0)),
            _ => (u32_at(&f.data, 0).unwrap_or(0), u32_at(&f.data, 4)),
        };
        if let Some(t) = target.and_then(|t| global(set, p, t)) {
            linked.push(Linked {
                keyword: global(set, p, kw),
                target: t,
            });
        }
    }
    let enable_parent = get(b"XESP").and_then(|d| {
        Some(EnableParent {
            parent: global(set, p, u32_at(d, 0)?)?,
            flags: d.get(4).copied().unwrap_or(0),
        })
    });
    Ok(RefInfo {
        id: set.to_global(p, r.form_id()),
        plugin: p,
        sig: r.sig(),
        base: get(b"NAME").and_then(|d| global(set, p, u32_at(d, 0)?)),
        cell,
        persistent,
        deleted: r.header.flags.has(openck_esp::RecordFlags::DELETED),
        disabled: r.header.flags.has(INITIALLY_DISABLED),
        transform: Transform::from_fields(get(b"DATA"), get(b"XSCL")),
        enable_parent,
        linked,
    })
}

impl World {
    /// Build the set's world.
    pub fn build(set: &PluginSet) -> Result<World> {
        let mut w = World::default();
        // The world's persistent cell by plugin: (world → cell), the last one wins.
        for (p, l) in set.plugins.iter().enumerate() {
            let mut err = None;
            l.plugin.visit(|groups, r| {
                if err.is_some() {
                    return;
                }
                if let Err(e) = w.add(set, p, groups, r) {
                    err = Some(e);
                }
            });
            if let Some(e) = err {
                return Err(e);
            }
        }
        w.reindex();
        Ok(w)
    }

    fn add(
        &mut self,
        set: &PluginSet,
        p: usize,
        groups: &[&openck_esp::GroupHeader],
        r: &Record,
    ) -> Result<()> {
        let sig = r.sig();
        let id = set.to_global(p, r.form_id());
        let world_of = || {
            groups
                .iter()
                .find(|g| g.group_type == GroupType::WorldChildren)
                .map(|g| set.to_global(p, g.label_form_id()))
        };
        match &sig.0 {
            b"WRLD" => {
                let fields = r.fields()?;
                let get = |s: &[u8; 4]| fields.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
                let persistent_cell = self.worlds.get(&id).and_then(|x| x.persistent_cell);
                self.worlds.insert(
                    id,
                    WorldInfo {
                        id,
                        plugin: p,
                        edid: get(b"EDID").map(zstr).unwrap_or_default(),
                        parent: get(b"WNAM").and_then(|d| global(set, p, u32_at(d, 0)?)),
                        persistent_cell,
                    },
                );
            }
            b"CELL" => {
                let fields = r.fields()?;
                let get = |s: &[u8; 4]| fields.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
                let kind = match world_of() {
                    None => CellKind::Interior,
                    Some(world) => {
                        let in_block = groups
                            .iter()
                            .any(|g| g.group_type == GroupType::ExteriorSubBlock);
                        match get(b"XCLC") {
                            Some(d) if in_block && d.len() >= 8 => CellKind::Exterior {
                                world,
                                x: u32_at(d, 0).unwrap() as i32,
                                y: u32_at(d, 4).unwrap() as i32,
                            },
                            _ => {
                                if let Some(wi) = self.worlds.get_mut(&world) {
                                    wi.persistent_cell = Some(id);
                                }
                                CellKind::Persistent { world }
                            }
                        }
                    }
                };
                self.cells.insert(
                    id,
                    CellInfo {
                        id,
                        plugin: p,
                        edid: get(b"EDID").map(zstr).unwrap_or_default(),
                        kind,
                        deleted: r.header.flags.has(openck_esp::RecordFlags::DELETED),
                    },
                );
            }
            _ if openck_esp::REF_TYPES.contains(&sig) => {
                let Some(g) = groups.iter().rev().find(|g| {
                    matches!(
                        g.group_type,
                        GroupType::CellPersistent
                            | GroupType::CellTemporary
                            | GroupType::CellVisibleDistant
                    )
                }) else {
                    return Ok(());
                };
                let cell = set.to_global(p, g.label_form_id());
                let info = ref_info(set, p, r, cell, g.group_type == GroupType::CellPersistent)?;
                self.refs.insert(id, info);
            }
            b"LAND" | b"NAVM" => {
                let Some(g) = groups.iter().rev().find(|g| {
                    matches!(
                        g.group_type,
                        GroupType::CellPersistent
                            | GroupType::CellTemporary
                            | GroupType::CellVisibleDistant
                    )
                }) else {
                    return Ok(());
                };
                let part = CellPart {
                    id,
                    plugin: p,
                    cell: set.to_global(p, g.label_form_id()),
                    deleted: r.header.flags.has(openck_esp::RecordFlags::DELETED),
                };
                if sig.0 == *b"LAND" {
                    self.lands.insert(id, part);
                } else {
                    self.navmeshes.insert(id, part);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn reindex(&mut self) {
        self.grid.clear();
        self.cell_refs.clear();
        self.by_position.clear();
        self.cell_land.clear();
        self.cell_navmeshes.clear();
        for l in self.lands.values() {
            // A cell has one LAND; if there are several versions (different FormIDs), take the non-deleted one.
            if !l.deleted || !self.cell_land.contains_key(&l.cell) {
                self.cell_land.insert(l.cell, l.id);
            }
        }
        for n in self.navmeshes.values() {
            self.cell_navmeshes.entry(n.cell).or_default().push(n.id);
        }
        for v in self.cell_navmeshes.values_mut() {
            v.sort();
        }
        for c in self.cells.values() {
            if let CellKind::Exterior { world, x, y } = c.kind {
                self.grid.insert((world, x, y), c.id);
            }
        }
        let ids: Vec<GlobalId> = self.refs.keys().copied().collect();
        for id in ids {
            self.link(id);
        }
        for v in self
            .cell_refs
            .values_mut()
            .chain(self.by_position.values_mut())
        {
            v.sort();
        }
    }

    fn position_key(&self, r: &RefInfo) -> Option<(GlobalId, i32, i32)> {
        let CellKind::Persistent { world } = self.cells.get(&r.cell)?.kind else {
            return None;
        };
        let (x, y) = grid_of(r.transform.pos[0], r.transform.pos[1]);
        Some((world, x, y))
    }

    fn link(&mut self, id: GlobalId) {
        let r = &self.refs[&id];
        let key = self.position_key(r);
        self.cell_refs.entry(r.cell).or_default().push(id);
        if let Some(k) = key {
            self.by_position.entry(k).or_default().push(id);
        }
    }

    fn unlink(&mut self, id: GlobalId) {
        let Some(r) = self.refs.get(&id) else { return };
        let key = self.position_key(r);
        if let Some(v) = self.cell_refs.get_mut(&r.cell) {
            v.retain(|x| *x != id);
        }
        if let Some(k) = key
            && let Some(v) = self.by_position.get_mut(&k)
        {
            v.retain(|x| *x != id);
        }
    }

    /// Update one reference after an edit (for example, after [`edit::apply_move`]).
    pub fn put_ref(&mut self, info: RefInfo) {
        let id = info.id;
        self.unlink(id);
        self.refs.insert(id, info);
        self.link(id);
    }

    /// Remove a reference (its record was removed from the plugin).
    pub fn remove_ref(&mut self, id: GlobalId) {
        self.unlink(id);
        self.refs.remove(&id);
    }

    /// The world's exterior cell by grid coordinates.
    pub fn cell_at(&self, world: GlobalId, x: i32, y: i32) -> Option<GlobalId> {
        self.grid.get(&(world, x, y)).copied()
    }

    /// The exterior cell at a world point.
    pub fn cell_at_pos(&self, world: GlobalId, pos: [f32; 3]) -> Option<GlobalId> {
        let (x, y) = grid_of(pos[0], pos[1]);
        self.cell_at(world, x, y)
    }

    /// The cell's LAND.
    pub fn land_of(&self, cell: GlobalId) -> Option<GlobalId> {
        self.cell_land.get(&cell).copied()
    }

    /// The cell's NAVMs (deleted ones too).
    pub fn navmeshes_in(&self, cell: GlobalId) -> &[GlobalId] {
        self.cell_navmeshes.get(&cell).map_or(&[], |v| v)
    }

    /// Add an exterior cell made by an edit.
    pub fn put_cell(&mut self, cell: CellInfo) {
        if let CellKind::Exterior { world, x, y } = cell.kind {
            self.grid.insert((world, x, y), cell.id);
        }
        self.cells.insert(cell.id, cell);
    }

    /// Update a LAND after an edit.
    pub fn put_land(&mut self, part: CellPart) {
        self.lands.insert(part.id, part);
        self.cell_land.insert(part.cell, part.id);
    }

    /// Remove a LAND from the world (the record was removed from the plugin or its creation was undone).
    pub fn remove_land(&mut self, id: GlobalId) {
        if let Some(part) = self.lands.remove(&id)
            && self.cell_land.get(&part.cell) == Some(&id)
        {
            self.cell_land.remove(&part.cell);
        }
    }

    /// Add or update a NAVM after an edit.
    pub fn put_navmesh(&mut self, part: CellPart) {
        self.navmeshes.insert(part.id, part);
        let list = self.cell_navmeshes.entry(part.cell).or_default();
        if !list.contains(&part.id) {
            list.push(part.id);
        }
    }

    /// Remove a NAVM whose record is gone from the plugin.
    pub fn remove_navmesh(&mut self, id: GlobalId) {
        if let Some(part) = self.navmeshes.remove(&id)
            && let Some(list) = self.cell_navmeshes.get_mut(&part.cell)
        {
            list.retain(|n| *n != id);
        }
    }

    /// References lying in the cell's groups (without the world's persistent references).
    pub fn stored_refs(&self, cell: GlobalId) -> &[GlobalId] {
        self.cell_refs.get(&cell).map_or(&[], |v| v)
    }

    /// The cell's references as Cell View shows them: its own plus (for an exterior) the world's persistent references
    /// standing in this cell.
    pub fn refs_in(&self, cell: GlobalId) -> Vec<GlobalId> {
        let mut v = self.stored_refs(cell).to_vec();
        if let Some(CellInfo {
            kind: CellKind::Exterior { world, x, y },
            ..
        }) = self.cells.get(&cell)
            && let Some(p) = self.by_position.get(&(*world, *x, *y))
        {
            v.extend_from_slice(p);
        }
        v
    }

    /// The cell where the reference is seen: for a persistent world reference, the cell of its coordinates.
    pub fn shown_cell(&self, r: &RefInfo) -> Option<GlobalId> {
        match self.position_key(r) {
            Some((w, x, y)) => self.cell_at(w, x, y),
            None => Some(r.cell),
        }
    }

    /// Interiors by editor ID.
    pub fn interiors(&self) -> Vec<&CellInfo> {
        let mut v: Vec<&CellInfo> = self
            .cells
            .values()
            .filter(|c| c.kind == CellKind::Interior)
            .collect();
        v.sort_by(|a, b| {
            a.edid
                .to_lowercase()
                .cmp(&b.edid.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        v
    }

    /// The world's exterior cells by (x, y).
    pub fn exterior_cells(&self, world: GlobalId) -> Vec<&CellInfo> {
        let mut v: Vec<(i32, i32, &CellInfo)> = self
            .cells
            .values()
            .filter_map(|c| match c.kind {
                CellKind::Exterior { world: w, x, y } if w == world => Some((x, y, c)),
                _ => None,
            })
            .collect();
        v.sort_by_key(|(x, y, c)| (*x, *y, c.id));
        v.into_iter().map(|(_, _, c)| c).collect()
    }

    /// Worlds by editor ID.
    pub fn world_list(&self) -> Vec<&WorldInfo> {
        let mut v: Vec<&WorldInfo> = self.worlds.values().collect();
        v.sort_by(|a, b| {
            a.edid
                .to_lowercase()
                .cmp(&b.edid.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        v
    }
}

#[cfg(test)]
mod tests;

pub mod land;
pub mod region;
pub mod navmesh;
pub mod collision;
