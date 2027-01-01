//! Cell View data (docs/ck/cell-view.md): the cells of a world or the interiors, and the objects of a cell with the
//! CK's columns.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use openck_esp::{Entry, Field, FormId, GroupType, Record, RecordFlags, Sig};
use openck_plugins::GlobalId;
use openck_world::{CellInfo, CellKind, INITIALLY_DISABLED, World};

use crate::edit::CELL_PARTS;
use crate::{Result, RowState, Session};

/// NAVM made by the CK's generator.
const AUTO_GEN: u32 = 0x0400_0000;

/// The Persistent flag of a reference.
const PERSISTENT: u32 = 0x0000_0400;

/// A cell in the list of Cell View. Texts are of the version the active plugin sees.
#[derive(Clone, Debug, PartialEq)]
pub struct CellRow {
    pub form: GlobalId,
    /// Empty if the cell has none.
    pub edid: String,
    pub name: String,
    pub kind: CellKind,
    /// Editor ID of the location: the encounter zone's, else the cell's, else the world's.
    pub location: String,
    /// Editor ID of the owner: the cell's, else the encounter zone's.
    pub owner: String,
    pub state: RowState,
    pub deleted: bool,
}

impl CellRow {
    pub fn grid(&self) -> Option<(i32, i32)> {
        match self.kind {
            CellKind::Exterior { x, y, .. } => Some((x, y)),
            _ => None,
        }
    }
}

/// What an object of a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Reference,
    Landscape,
    /// No external links and no doors is an island.
    NavMesh { triangles: usize, island: bool, auto: bool },
}

/// An object of a cell. The texts are the CK's; those that do not apply are empty.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectRow {
    pub form: GlobalId,
    pub kind: ObjectKind,
    /// The object's own editor ID, else its base object's.
    pub edid: String,
    /// Type of the base object, or the object's own if there is no base.
    pub sig: Sig,
    pub base: Option<GlobalId>,
    pub ownership: String,
    /// The level and whether it is a leveled lock.
    pub lock: Option<(u8, bool)>,
    pub loc_ref_type: String,
    /// `(all)` for a persistent reference, else the location, else `--`.
    pub persist_location: String,
    pub disabled: bool,
    pub leveled_item: String,
    pub state: RowState,
}

impl ObjectRow {
    /// The CK's text of the Lock Level column.
    pub fn lock_text(&self) -> String {
        self.lock.map_or_else(String::new, |(l, leveled)| format!("{l}{}", if leveled { " - Leveled" } else { "" }))
    }
}

fn sub<'a>(fields: &'a [Field], sig: &[u8; 4]) -> Option<&'a [u8]> {
    fields.iter().find(|f| f.sig.0 == *sig).map(|f| f.data.as_ref())
}

/// Locations of zones and worlds already looked up: cells share them.
#[derive(Default)]
struct Inherited {
    zones: HashMap<GlobalId, Option<GlobalId>>,
    worlds: HashMap<GlobalId, Option<GlobalId>>,
}

impl Session {
    /// The world index for Cell View, built if there is none or an edit made it stale (0.8 s on the game masters).
    pub fn build_world(&mut self) -> Result<&World> {
        if self.world.is_none() {
            self.world = Some(World::build(&self.set)?);
        }
        Ok(self.world.as_ref().unwrap())
    }

    /// The world index if it is up to date.
    pub fn world(&self) -> Option<&World> {
        self.world.as_ref()
    }

    /// The form at `at` in a subrecord of plugin `p`; `None` for NULL.
    fn link(&self, p: usize, data: Option<&[u8]>, at: usize) -> Option<GlobalId> {
        let id = u32::from_le_bytes(data?.get(at..at + 4)?.try_into().ok()?);
        (id != 0).then(|| self.set.to_global(p, FormId(id)))
    }

    /// Location and owner of a cell's encounter zone (ECZN DATA: owner, location).
    fn zone(&self, g: Option<GlobalId>) -> (Option<GlobalId>, Option<GlobalId>) {
        let Some((p, rec)) = g.and_then(|g| self.shown(g)) else { return (None, None) };
        let fields = rec.fields().unwrap_or_default();
        let data = sub(&fields, b"DATA");
        (self.link(p, data, 4), self.link(p, data, 0))
    }

    /// The interiors (`None`) or the cells of a world, its persistent cell included, by editor ID; the cells without
    /// one follow by their coordinates. Empty until [`Session::build_world`].
    pub fn cell_rows(&self, world: Option<GlobalId>) -> Vec<CellRow> {
        let Some(w) = &self.world else { return Vec::new() };
        let cells: Vec<&CellInfo> = w.cells.values().filter(|c| c.kind.world() == world).collect();
        let world_location = world.and_then(|g| self.shown(g)).and_then(|(p, rec)| self.link(p, sub(&rec.fields().ok()?, b"XLCN"), 0));
        // Neighbouring cells share zones, locations and owners.
        let mut zones: HashMap<GlobalId, _> = HashMap::new();
        let mut names: HashMap<GlobalId, String> = HashMap::new();
        let mut name = |g: Option<GlobalId>| g.map_or_else(String::new, |g| names.entry(g).or_insert_with(|| self.editor_id(g)).clone());
        let mut rows: Vec<CellRow> = cells
            .into_iter()
            .filter_map(|c| {
                let (p, rec) = self.shown(c.id)?;
                let fields = rec.fields().unwrap_or_default();
                let (edid, full) = self.names_of(p, rec);
                let zone = self.link(p, sub(&fields, b"XEZN"), 0);
                let (zone_location, zone_owner) = zone.map_or((None, None), |z| *zones.entry(z).or_insert_with(|| self.zone(Some(z))));
                Some(CellRow {
                    form: c.id,
                    edid,
                    name: full,
                    kind: c.kind,
                    location: name(zone_location.or_else(|| self.link(p, sub(&fields, b"XLCN"), 0)).or(world_location)),
                    owner: name(self.link(p, sub(&fields, b"XOWN"), 0).or(zone_owner)),
                    state: self.state_of(c.id),
                    deleted: rec.header.flags.has(RecordFlags::DELETED),
                })
            })
            .collect();
        rows.sort_by_cached_key(|r| (r.edid.is_empty(), r.edid.to_lowercase(), r.grid(), r.form));
        rows
    }

    /// The cells of a location, as the CK finds them: the location of the encounter zone goes before that of the cell, and
    /// a cell with neither has that of its world. Interiors go first. Empty until [`Session::build_world`].
    pub fn cells_of_location(&self, location: GlobalId) -> Vec<(GlobalId, CellKind)> {
        let Some(w) = &self.world else { return Vec::new() };
        let mut seen = Inherited::default();
        let mut v: Vec<(GlobalId, CellKind)> =
            w.cells.values().filter(|c| self.location_of(c, &mut seen) == Some(location)).map(|c| (c.id, c.kind)).collect();
        v.sort_by_key(|(g, k)| (k.world(), *g));
        v
    }

    /// The location of a cell that is not deleted.
    fn location_of(&self, c: &CellInfo, seen: &mut Inherited) -> Option<GlobalId> {
        let (p, rec) = self.shown(c.id)?;
        if rec.header.flags.has(RecordFlags::DELETED) {
            return None;
        }
        let fields = rec.fields().ok()?;
        let zone = self.link(p, sub(&fields, b"XEZN"), 0).and_then(|z| *seen.zones.entry(z).or_insert_with(|| self.zone(Some(z)).0));
        zone.or_else(|| self.link(p, sub(&fields, b"XLCN"), 0)).or_else(|| {
            let g = c.kind.world()?;
            *seen.worlds.entry(g).or_insert_with(|| self.shown(g).and_then(|(p, rec)| self.link(p, sub(&rec.fields().ok()?, b"XLCN"), 0)))
        })
    }

    /// The actors of a location, each with the location of the cell it stands in: those that persist in the location
    /// (its XLCN) and stand elsewhere, then all who stand in its cells. Empty until [`Session::build_world`].
    pub fn actors_of_location(&self, location: GlobalId) -> Vec<(GlobalId, Option<GlobalId>)> {
        let Some(w) = &self.world else { return Vec::new() };
        let here: Vec<GlobalId> = self.cells_of_location(location).into_iter().flat_map(|c| self.actors_in(c.0)).collect();
        let inside: HashSet<GlobalId> = here.iter().copied().collect();
        let mut seen = Inherited::default();
        let mut v: Vec<(GlobalId, Option<GlobalId>)> = w
            .refs
            .iter()
            .filter(|(g, r)| r.sig == Sig(*b"ACHR") && !r.deleted && !inside.contains(g) && self.persists_in(**g) == Some(location))
            .map(|(g, r)| (*g, w.shown_cell(r).and_then(|c| w.cells.get(&c)).and_then(|c| self.location_of(c, &mut seen))))
            .collect();
        v.sort_by_key(|x| x.0);
        v.extend(here.into_iter().map(|g| (g, Some(location))));
        v
    }

    /// The actors that stand in a cell. Empty until [`Session::build_world`].
    pub fn actors_in(&self, cell: GlobalId) -> Vec<GlobalId> {
        let Some(w) = &self.world else { return Vec::new() };
        let actor = |g: &GlobalId| w.refs.get(g).is_some_and(|r| r.sig == Sig(*b"ACHR") && !r.deleted);
        w.refs_in(cell).into_iter().filter(actor).collect()
    }

    /// The type of a reference in its location (its XLRT).
    pub fn ref_type(&self, g: GlobalId) -> Option<GlobalId> {
        let (p, rec) = self.shown(g)?;
        self.link(p, sub(&rec.fields().ok()?, b"XLRT"), 0)
    }

    /// The objects of a cell: LAND, NAVMs and references, the world's persistent ones standing in it included. As in
    /// the CK, deleted objects and references to a deleted base are left out. Empty until [`Session::build_world`].
    pub fn object_rows(&self, cell: GlobalId) -> Vec<ObjectRow> {
        let Some(w) = &self.world else { return Vec::new() };
        // Editor ID, type and whether it is deleted, by base object.
        let mut bases: HashMap<GlobalId, Option<(String, Sig, bool)>> = HashMap::new();
        let parts = w.land_of(cell).into_iter().chain(w.navmeshes_in(cell).iter().copied());
        let mut out: Vec<ObjectRow> = parts.filter_map(|g| self.part_row(g)).collect();
        for g in w.refs_in(cell) {
            let Some((p, rec)) = self.shown(g) else { continue };
            if rec.header.flags.has(RecordFlags::DELETED) {
                continue;
            }
            let fields = rec.fields().unwrap_or_default();
            let base = self.link(p, sub(&fields, b"NAME"), 0);
            let found = base.and_then(|b| {
                bases
                    .entry(b)
                    .or_insert_with(|| {
                        let (_, r) = self.shown(b)?;
                        Some((self.editor_id(b), r.sig(), r.header.flags.has(RecordFlags::DELETED)))
                    })
                    .clone()
            });
            if matches!(found, Some((_, _, true))) {
                continue;
            }
            let own = self.names_of(p, rec).0;
            let (base_edid, sig) = found.map_or((String::new(), rec.sig()), |(e, s, _)| (e, s));
            let name = |g: Option<GlobalId>| g.map(|g| self.editor_id(g));
            let lock = sub(&fields, b"XLOC").and_then(|d| Some((*d.first()?, d.get(8).is_some_and(|f| f & 4 != 0))));
            out.push(ObjectRow {
                form: g,
                kind: ObjectKind::Reference,
                edid: if own.is_empty() { base_edid } else { own },
                sig,
                base,
                ownership: self.owner_text(self.link(p, sub(&fields, b"XOWN"), 0)),
                lock,
                loc_ref_type: name(self.link(p, sub(&fields, b"XLRT"), 0)).unwrap_or_else(|| "--".into()),
                persist_location: if rec.header.flags.has(PERSISTENT) {
                    "(all)".into()
                } else {
                    name(self.link(p, sub(&fields, b"XLCN"), 0)).unwrap_or_else(|| "--".into())
                },
                disabled: rec.header.flags.has(INITIALLY_DISABLED),
                leveled_item: name(self.link(p, sub(&fields, b"XLIB"), 0)).unwrap_or_default(),
                state: self.state_of(g),
            });
        }
        out
    }

    /// A LAND or a NAVM of a cell.
    fn part_row(&self, g: GlobalId) -> Option<ObjectRow> {
        let (_, rec) = self.shown(g)?;
        if rec.header.flags.has(RecordFlags::DELETED) {
            return None;
        }
        let kind = if rec.sig() == Sig(*b"NAVM") {
            let geo = openck_world::navmesh::geometry_of(rec).ok().flatten();
            ObjectKind::NavMesh {
                triangles: geo.as_ref().map_or(0, |n| n.triangles.len()),
                island: geo.is_some_and(|n| n.edge_links.is_empty() && n.doors.is_empty()),
                auto: rec.header.flags.has(AUTO_GEN),
            }
        } else {
            ObjectKind::Landscape
        };
        Some(ObjectRow {
            form: g,
            kind,
            edid: self.editor_id(g),
            sig: rec.sig(),
            base: None,
            ownership: String::new(),
            lock: None,
            loc_ref_type: String::new(),
            persist_location: String::new(),
            disabled: false,
            leveled_item: String::new(),
            state: self.state_of(g),
        })
    }

    fn owner_text(&self, owner: Option<GlobalId>) -> String {
        let Some(g) = owner else { return String::new() };
        let edid = self.editor_id(g);
        match self.shown(g) {
            Some((_, r)) if r.sig() == Sig(*b"FACT") => format!("Faction - {edid}"),
            _ => edid,
        }
    }

    /// Whether an edit of a form of type `sig` changes the world index.
    pub(crate) fn in_world(sig: Sig) -> bool {
        sig == Sig(*b"WRLD") || CELL_PARTS.contains(&&sig.0)
    }

    /// Hash of what the active plugin has in cells and worlds: undo and redo do not say what they changed.
    pub(crate) fn cells_hash(&self) -> u64 {
        fn record(r: &Record, h: &mut DefaultHasher) {
            (r.sig().0, r.header.form_id.0, r.header.flags.0).hash(h);
            for f in r.fields().unwrap_or_default() {
                (f.sig.0, f.data.as_ref()).hash(h);
            }
        }
        fn go(es: &[Entry], h: &mut DefaultHasher) {
            for e in es {
                match e {
                    Entry::Record(r) => record(r, h),
                    Entry::Group(g) => {
                        g.header.label.hash(h);
                        go(&g.entries, h);
                    }
                }
            }
        }
        let mut h = DefaultHasher::new();
        for e in &self.set.plugins[self.active].plugin.entries {
            if let Entry::Group(g) = e
                && g.header.group_type == GroupType::Top
                && [*b"CELL", *b"WRLD"].contains(&g.header.label)
            {
                go(std::slice::from_ref(e), &mut h);
            }
        }
        h.finish()
    }
}
