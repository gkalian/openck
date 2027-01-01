//! Manual editing of a plugin's navmeshes: vertices, triangles, flags, doors, transitions, a new navmesh.
//!
//! [`Editor`] takes navmeshes in the version the plugin sees (its own or a copy of the master's), edits them in
//! memory and keeps track of both ends of transitions: editing one navmesh may change a neighbouring one.
//! [`Editor::finalize`] links navmeshes along exterior cell edges, [`Editor::edits`] returns the new
//! records, [`apply`] puts them into the plugin in one history step. After that the plugin must be reindexed
//! and NAVI rebuilt ([`crate::navmesh::rebuild`]).

use std::collections::{BTreeMap, BTreeSet};

use openck_esp::{
    Field, FormId, ObjectIds, Plugin, Record, RecordFlags, RecordHeader, RefGroup, Sig,
};
use openck_history::History;
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};
use crate::edit::{
    CellCopies, StringLookup, apply_cell, copy_as_override, plan_cell, visible_version,
};
use crate::{CELL_SIZE, CellKind, World};

use crate::navmesh::nvnm::{Door, EdgeLink, Geometry, Parent, tri_flags};
use crate::navmesh::{Error, NVNM, Result, geometry_of, grid};

/// crc of the cell/world class name in NVNM: the same for all navmeshes of the set.
pub const PARENT_CRC: u32 = 0xA5E9_A03C;
/// crc of a door in NVNM: the same for all doors of the set.
pub const DOOR_CRC: u32 = 0xE48B_73F3;
/// The largest height difference between two edges of one portal (up to 64 in the data).
pub const PORTAL_HEIGHT: f32 = 64.0;
/// An edge lies on the cell edge if both ends are no farther than this (with 1, 2.3 % of the set's portals are not
/// found).
const BORDER: f32 = 16.0;

/// The record flag AutoGen.
pub const AUTO_GEN: u32 = 0x0400_0000;

/// An edge of a navmesh triangle.
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub struct Edge {
    pub navmesh: GlobalId,
    pub triangle: usize,
    pub edge: usize,
}

struct Loaded {
    cell: GlobalId,
    kind: CellKind,
    record: Record,
    /// The FormID is in the plugin's numbering.
    geometry: Geometry,
    own: bool,
    created: bool,
    dirty: bool,
    /// Triangles that were edited: [`Editor::finalize`] revisits their edges.
    touched: BTreeSet<usize>,
    /// Vertices that were moved: their portals may have drifted apart.
    moved: BTreeSet<u16>,
    /// Triangles deleted in this edit, still in place: [`Editor::compact`].
    removed: BTreeSet<usize>,
}

/// A new version of a NAVM for the plugin.
#[derive(Clone, Debug)]
pub struct NavmeshEdit {
    pub cell: GlobalId,
    pub navmesh: FormId,
    pub record: Record,
    pub cell_local: FormId,
    pub replace: bool,
    pub copies: CellCopies,
    pub created: bool,
    /// Triangles that cannot be reached from triangle 0 ([`Geometry::mark_reachable`]): [`Editor::split`] moves them into
    /// navmeshes of their own.
    pub unreached: Vec<usize>,
}

/// What [`Editor::finalize`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Finalized {
    pub linked: usize,
    pub unlinked: usize,
}

pub struct Editor<'a> {
    world: &'a World,
    set: &'a PluginSet,
    p: usize,
    strings: Option<StringLookup<'a>>,
    loaded: BTreeMap<GlobalId, Loaded>,
    ids: Option<ObjectIds>,
}

/// An edge segment: the coordinate along the edge and the height of its ends (ascending), the direction.
struct Segment {
    lo: [f32; 2],
    hi: [f32; 2],
    forward: bool,
}

impl Segment {
    /// The edge on line `axis = line`, if both ends are on it.
    fn new(p: [[f32; 3]; 2], axis: usize, line: f32) -> Option<Segment> {
        if p.iter().any(|v| (v[axis] - line).abs() > BORDER) {
            return None;
        }
        let o = 1 - axis;
        let (a, b) = ([p[0][o], p[0][2]], [p[1][o], p[1][2]]);
        let forward = a[0] <= b[0];
        let (lo, hi) = if forward { (a, b) } else { (b, a) };
        Some(Segment { lo, hi, forward })
    }

    fn z(&self, at: f32) -> f32 {
        let d = self.hi[0] - self.lo[0];
        if d <= 0.0 {
            return self.lo[1];
        }
        self.lo[1] + (self.hi[1] - self.lo[1]) * (at - self.lo[0]) / d
    }

    /// The length of the shared part of two edges, if they can be one portal.
    fn overlap(&self, o: &Segment) -> Option<f32> {
        let (a, b) = (self.lo[0].max(o.lo[0]), self.hi[0].min(o.hi[0]));
        let mid = (a + b) / 2.0;
        (b > a && self.forward != o.forward && (self.z(mid) - o.z(mid)).abs() <= PORTAL_HEIGHT)
            .then_some(b - a)
    }
}

/// Edges of two navmeshes on a shared cell edge that must be portals: greedily, from the longest
/// shared part (the rule was derived from the data: docs/formats/navmesh.md#переходы-на-краю-ячейки).
/// `usable` selects the edges that may be taken.
pub fn match_border(
    a: &Geometry,
    b: &Geometry,
    axis: usize,
    line: f32,
    usable: impl Fn(bool, usize, usize) -> bool,
) -> Vec<((usize, usize), (usize, usize))> {
    let segments = |g: &Geometry, second: bool| {
        let mut out = Vec::new();
        for t in 0..g.triangles.len() {
            for e in 0..3 {
                if usable(second, t, e)
                    && let Ok(p) = g.edge_points(t, e)
                    && let Some(s) = Segment::new(p, axis, line)
                {
                    out.push(((t, e), s));
                }
            }
        }
        out
    };
    let (sa, sb) = (segments(a, false), segments(b, true));
    let mut pairs = Vec::new();
    for (i, (_, x)) in sa.iter().enumerate() {
        for (j, (_, y)) in sb.iter().enumerate() {
            if let Some(l) = x.overlap(y) {
                pairs.push((l, i, j));
            }
        }
    }
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0).then((x.1, x.2).cmp(&(y.1, y.2))));
    let (mut ua, mut ub) = (BTreeSet::new(), BTreeSet::new());
    let mut out = Vec::new();
    for (_, i, j) in pairs {
        if ua.contains(&i) || ub.contains(&j) {
            continue;
        }
        ua.insert(i);
        ub.insert(j);
        out.push((sa[i].0, sb[j].0));
    }
    out
}

/// The line of the shared edge with neighbour `(dx, dy)`: the axis and the coordinate.
pub fn border_line(x: i32, y: i32, dx: i32, dy: i32) -> (usize, f32) {
    if dx != 0 {
        (0, (x + dx.max(0)) as f32 * CELL_SIZE)
    } else {
        (1, (y + dy.max(0)) as f32 * CELL_SIZE)
    }
}

impl<'a> Editor<'a> {
    pub fn new(
        world: &'a World,
        set: &'a PluginSet,
        p: usize,
        strings: Option<StringLookup<'a>>,
    ) -> Editor<'a> {
        Editor {
            world,
            set,
            p,
            strings,
            loaded: BTreeMap::new(),
            ids: None,
        }
    }

    fn local(&self, g: GlobalId) -> Result<FormId> {
        self.set
            .to_local(self.p, g)
            .ok_or_else(|| Error::Unreachable {
                plugin: self.set.plugins[self.p].entry.name.clone(),
                form: g,
            })
    }

    fn global(&self, id: u32) -> GlobalId {
        self.set.to_global(self.p, FormId(id))
    }

    /// The form of a FormID from a geometry, which is in the plugin's numbering.
    pub fn global_id(&self, id: u32) -> GlobalId {
        self.global(id)
    }

    fn load(&mut self, id: GlobalId) -> Result<&mut Loaded> {
        if !self.loaded.contains_key(&id) {
            let part = self.world.navmeshes.get(&id).ok_or(Error::NoNavmesh(id))?;
            let (record, own) = match self.set.record(self.p, id) {
                Some(r) => (r.clone(), true),
                None => {
                    let q = visible_version(self.set, self.p, id).ok_or(Error::NoNavmesh(id))?;
                    let src = self.set.record(q, id).unwrap();
                    (
                        copy_as_override(self.set, q, self.p, src, self.strings)?,
                        false,
                    )
                }
            };
            if record.header.flags.has(RecordFlags::DELETED) {
                return Err(Error::NoNavmesh(id));
            }
            let geometry = geometry_of(&record)?.ok_or(Error::NoNavmesh(id))?;
            let kind = self
                .world
                .cells
                .get(&part.cell)
                .ok_or(Error::NoNavmesh(id))?
                .kind;
            self.loaded.insert(
                id,
                Loaded {
                    cell: part.cell,
                    kind,
                    record,
                    geometry,
                    own,
                    created: false,
                    dirty: false,
                    touched: BTreeSet::new(),
                    moved: BTreeSet::new(),
                    removed: BTreeSet::new(),
                },
            );
        }
        Ok(self.loaded.get_mut(&id).unwrap())
    }

    /// A navmesh's geometry with edits (the FormID is in the plugin's numbering).
    pub fn geometry(&mut self, id: GlobalId) -> Result<&Geometry> {
        Ok(&self.load(id)?.geometry)
    }

    /// Changed navmeshes.
    pub fn dirty(&self) -> BTreeSet<GlobalId> {
        self.loaded
            .iter()
            .filter(|(_, l)| l.dirty)
            .map(|(k, _)| *k)
            .collect()
    }

    /// A new empty navmesh in a cell.
    pub fn create(&mut self, cell: GlobalId) -> Result<GlobalId> {
        let kind = self.world.cells.get(&cell).ok_or(Error::NoCell(cell))?.kind;
        if visible_version(self.set, self.p, cell).is_none() {
            return Err(Error::NoCell(cell));
        }
        let parent = match kind {
            CellKind::Interior => Parent::Cell(self.local(cell)?.0),
            CellKind::Exterior { world, x, y } => Parent::Grid {
                world: self.local(world)?.0,
                x: i16::try_from(x).map_err(|_| Error::NoCell(cell))?,
                y: i16::try_from(y).map_err(|_| Error::NoCell(cell))?,
            },
            CellKind::Persistent { .. } => return Err(Error::NoCell(cell)),
        };
        let plugin = &self.set.plugins[self.p];
        let id = self
            .ids
            .get_or_insert_with(|| plugin.plugin.object_ids())
            .alloc()
            .ok_or_else(|| Error::NoObjectIds(plugin.entry.name.clone()))?;
        let mut header = RecordHeader::new(Sig(*b"NAVM"), id);
        header.flags.set(RecordFlags::COMPRESSED, true);
        let g = self.set.to_global(self.p, id);
        self.loaded.insert(
            g,
            Loaded {
                cell,
                kind,
                record: Record::new(header, Vec::new()),
                geometry: Geometry {
                    version: 12,
                    crc: PARENT_CRC,
                    parent,
                    vertices: Vec::new(),
                    triangles: Vec::new(),
                    edge_links: Vec::new(),
                    doors: Vec::new(),
                    cover_triangles: Vec::new(),
                    grid: None,
                    tail: Vec::new(),
                },
                own: false,
                created: true,
                dirty: true,
                touched: BTreeSet::new(),
                moved: BTreeSet::new(),
                removed: BTreeSet::new(),
            },
        );
        Ok(g)
    }

    /// Set or clear the record flag AutoGen: the CK removes such navmeshes with its commands for generated ones.
    pub fn set_auto(&mut self, id: GlobalId, on: bool) -> Result<()> {
        let l = self.load(id)?;
        l.record.header.flags.set(AUTO_GEN, on);
        l.dirty = true;
        Ok(())
    }

    pub fn add_vertex(&mut self, id: GlobalId, pos: [f32; 3]) -> Result<u16> {
        let l = self.load(id)?;
        let v = l.geometry.add_vertex(pos)?;
        l.dirty = true;
        Ok(v)
    }

    pub fn move_vertex(&mut self, id: GlobalId, v: usize, pos: [f32; 3]) -> Result<()> {
        self.move_vertices(id, &[(v, pos)])
    }

    /// Move several vertices at once ([`Geometry::move_vertices`]).
    pub fn move_vertices(&mut self, id: GlobalId, moves: &[(usize, [f32; 3])]) -> Result<()> {
        let l = self.load(id)?;
        let t = l.geometry.move_vertices(moves)?;
        l.touched.extend(t);
        l.moved.extend(moves.iter().map(|m| m.0 as u16));
        l.dirty = true;
        Ok(())
    }

    /// Join vertices to `keep` ([`Geometry::merge`]); triangles between them go with their transitions.
    pub fn merge(&mut self, id: GlobalId, keep: usize, gone: &[usize]) -> Result<()> {
        let mut all = gone.to_vec();
        all.push(keep);
        for t in self.load(id)?.geometry.between(&all) {
            self.remove_triangle(id, t)?;
        }
        let l = self.load(id)?;
        let t = l.geometry.merge(keep, gone)?;
        l.touched.extend(t);
        l.moved.insert(keep as u16);
        l.dirty = true;
        Ok(())
    }

    /// Turn a shared edge ([`Geometry::swap_edge`]). The transitions of the outer edges stay on them: a transition names
    /// the triangle, and an outer edge may pass to the other one. Returns the edge that is shared now.
    pub fn swap_edge(&mut self, id: GlobalId, t: usize, e: usize) -> Result<Edge> {
        let g = &self.load(id)?.geometry;
        let (n, k) = g.across(t, e).ok_or(crate::navmesh::mesh::MeshError::NotShared)?;
        let mut links = Vec::new();
        // The places of the outer edges after the turn.
        for (from, to) in [((t, (e + 1) % 3), (n, 1)), ((t, (e + 2) % 3), (t, 2)), ((n, (k + 1) % 3), (t, 0)), ((n, (k + 2) % 3), (n, 0))] {
            if let Some(l) = self.load(id)?.geometry.link_of(from.0, from.1) {
                links.push((from, to, l));
            }
        }
        let at = |p: (usize, usize)| Edge { navmesh: id, triangle: p.0, edge: p.1 };
        let mut again = Vec::new();
        for (from, to, l) in links {
            if let Some(o) = self.other_end(at(from))? {
                again.push((at(to), o, l.kind));
            }
            self.unlink(at(from))?;
        }
        let l = self.load(id)?;
        l.geometry.swap_edge(t, e)?;
        l.touched.extend([t, n]);
        l.dirty = true;
        for (a, b, kind) in again {
            // Both ends in the turned pair: the other end has moved too.
            let b = if b.navmesh == id && (b.triangle == t || b.triangle == n) { None } else { Some(b) };
            if let Some(b) = b {
                self.link(a, b, kind)?;
            }
        }
        Ok(at((t, 1)))
    }

    /// The edge the transition of `a` leads to, if it leads back.
    fn other_end(&mut self, a: Edge) -> Result<Option<Edge>> {
        let Some(link) = self.load(a.navmesh)?.geometry.link_of(a.triangle, a.edge) else { return Ok(None) };
        let me = self.local(a.navmesh)?.0;
        let other = self.global(link.navmesh);
        if !self.loaded.contains_key(&other) && !self.world.navmeshes.contains_key(&other) {
            return Ok(None);
        }
        let g = match self.load(other) {
            Ok(l) => &l.geometry,
            Err(Error::NoNavmesh(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        let back = match link.kind {
            1 => 2,
            2 => 1,
            k => k,
        };
        let t = usize::try_from(link.triangle).unwrap_or(usize::MAX);
        let edge = (0..3).find(|e| {
            (other, t, *e) != (a.navmesh, a.triangle, a.edge)
                && g.link_of(t, *e).is_some_and(|l| l.navmesh == me && l.triangle as usize == a.triangle && l.kind == back)
        });
        Ok(edge.map(|edge| Edge { navmesh: other, triangle: t, edge }))
    }

    /// A ledge between two free edges, or none if there was one between them already, as the CK's P does: down from the
    /// higher edge, by the heights of their middles. Whatever else the edges led to is taken away.
    pub fn toggle_ledge(&mut self, a: Edge, b: Edge) -> Result<bool> {
        if a.navmesh == b.navmesh && a.triangle == b.triangle {
            return Err(crate::navmesh::mesh::MeshError::HasNeighbour { triangle: a.triangle, edge: a.edge }.into());
        }
        let mut z = [0.0; 2];
        for (z, x) in z.iter_mut().zip([a, b]) {
            let [p, q] = self.load(x.navmesh)?.geometry.edge_points(x.triangle, x.edge)?;
            *z = (p[2] + q[2]) * 0.5;
        }
        let joined = self.other_end(a)? == Some(b);
        self.unlink(a)?;
        self.unlink(b)?;
        if !joined {
            self.link(a, b, if z[1] < z[0] { 2 } else { 1 })?;
        }
        Ok(!joined)
    }

    /// Prepare [`Editor::finalize`] for edits made earlier and already written: every triangle is looked at, and as moved
    /// count the vertices of places the previous visible version does not have. The game's own portals stay as they are.
    pub fn touch_changed(&mut self, id: GlobalId) -> Result<()> {
        let masters = &self.set.plugins[self.p].masters;
        let before = self.set.chain(id).into_iter().rfind(|q| *q != self.p && masters.contains(q));
        let old = before.and_then(|q| self.set.record(q, id)).map(geometry_of).transpose()?.flatten();
        let key = |v: &[f32; 3]| v.map(f32::to_bits);
        let places: BTreeSet<_> = old.iter().flat_map(|g| g.vertices.iter().map(key)).collect();
        let l = self.load(id)?;
        l.touched = (0..l.geometry.triangles.len()).filter(|t| l.geometry.live(*t).is_ok()).collect();
        l.moved = (0..l.geometry.vertices.len()).filter(|v| !places.contains(&key(&l.geometry.vertices[*v]))).map(|v| v as u16).collect();
        Ok(())
    }

    /// Take away the vertices that only removed triangles had; `before` are those that were loose earlier (the CK's own
    /// leftovers stay). Returns the new number of each vertex.
    pub fn drop_loose(&mut self, id: GlobalId, before: &BTreeSet<u16>) -> Result<Vec<Option<u16>>> {
        let l = self.load(id)?;
        let gone: BTreeSet<u16> = l.geometry.loose().difference(before).copied().collect();
        let map = l.geometry.drop_vertices(&gone);
        if !gone.is_empty() {
            l.moved = std::mem::take(&mut l.moved).into_iter().filter_map(|v| map[usize::from(v)]).collect();
            l.dirty = true;
        }
        Ok(map)
    }

    /// Move the pieces of a navmesh that are not reached from its first triangle into navmeshes of their own, as the CK
    /// does on saving (samples 2027-01-01: the pieces one by one, each from its first triangle, the old navmesh renumbered
    /// after each). Transitions, doors, flags and cover go with the triangles; the neighbours are told. Returns the new
    /// navmeshes. With no FormIDs left the rest stays as it is.
    pub fn split(&mut self, id: GlobalId) -> Result<Vec<GlobalId>> {
        let mut out = Vec::new();
        loop {
            let g = self.load(id)?.geometry.clone();
            let cut: BTreeSet<usize> = g.clone().mark_reachable().into_iter().collect();
            let Some(first) = cut.first().copied() else { break };
            let (cell, auto) = {
                let l = self.load(id)?;
                (l.cell, l.record.header.flags.has(AUTO_GEN))
            };
            let new = match self.create(cell) {
                Ok(n) => n,
                Err(Error::NoObjectIds(_)) => break,
                Err(e) => return Err(e),
            };
            // In a broken navmesh an edge may lead into the part that stays, and not back.
            let mut piece = g.piece(first);
            piece.retain(|t| cut.contains(t));
            let place = |t: i32| piece.iter().position(|p| *p as i32 == t);
            let mut made = Geometry { triangles: Vec::new(), ..self.load(new)?.geometry.clone() };
            let mut at: BTreeMap<u16, u16> = BTreeMap::new();
            for t in &piece {
                let mut x = g.triangles[*t];
                x.vertices = x.vertices.map(|v| {
                    *at.entry(v).or_insert_with(|| {
                        made.vertices.push(g.vertices[usize::from(v)]);
                        (made.vertices.len() - 1) as u16
                    })
                });
                for e in 0..3 {
                    x.edges[e] = match g.link_of(*t, e) {
                        Some(l) => {
                            made.edge_links.push(l);
                            (made.edge_links.len() - 1) as i16
                        }
                        None => place(x.edges[e].into()).map_or(-1, |n| n as i16),
                    };
                }
                made.triangles.push(x);
            }
            let covered: BTreeSet<u16> = g.cover_triangles.iter().filter_map(|c| place((*c).into())).map(|n| n as u16).collect();
            made.cover_triangles = covered.into_iter().collect();
            made.doors = g.doors.iter().filter_map(|d| Some(Door { triangle: place(d.triangle.into())? as i16, ..*d })).collect();

            // The other ends of the transitions: they lead to the new navmesh now.
            let me = self.local(new)?.0;
            for (n, t) in piece.iter().enumerate() {
                for edge in 0..3 {
                    let Some(o) = self.other_end(Edge { navmesh: id, triangle: *t, edge })? else { continue };
                    let inside = (o.navmesh == id).then(|| place(o.triangle as i32)).flatten();
                    let (g, t) = match inside {
                        Some(t) => (&mut made, t),
                        None => {
                            let l = self.load(o.navmesh)?;
                            l.dirty = true;
                            (&mut l.geometry, o.triangle)
                        }
                    };
                    let link = g.triangles[t].edges[o.edge] as usize;
                    g.edge_links[link] = EdgeLink { navmesh: me, triangle: n as i16, ..g.edge_links[link] };
                }
            }
            let (touched, moved) = {
                let l = self.load(id)?;
                let touched = piece.iter().enumerate().filter(|(_, t)| l.touched.contains(t)).map(|(n, _)| n).collect();
                (touched, l.moved.iter().filter_map(|v| at.get(v).copied()).collect())
            };
            let l = self.load(new)?;
            (l.geometry, l.touched, l.moved) = (made, touched, moved);
            l.record.header.flags.set(AUTO_GEN, auto);

            let loose = g.loose();
            for t in &piece {
                let l = self.load(id)?;
                for e in 0..3 {
                    l.geometry.clear_link(*t, e);
                }
                self.remove_triangle(id, *t)?;
            }
            self.compact()?;
            self.drop_loose(id, &loose)?;
            out.push(new);
        }
        Ok(out)
    }

    /// Turn the corners of a triangle ([`Geometry::rotate`]).
    pub fn rotate(&mut self, id: GlobalId, t: usize, n: usize) -> Result<()> {
        let l = self.load(id)?;
        l.geometry.rotate(t, n)?;
        l.dirty = true;
        Ok(())
    }

    /// Leave a navmesh out of [`Editor::edits`]: its record is to be removed.
    pub fn forget(&mut self, id: GlobalId) {
        self.loaded.remove(&id);
    }

    /// Navmeshes without a single live triangle: they are not to be written.
    pub fn emptied(&self) -> Vec<GlobalId> {
        let none = |l: &Loaded| l.geometry.triangles.iter().all(|t| l.geometry.degenerate(t));
        self.loaded.iter().filter(|(_, l)| l.dirty && none(l)).map(|(k, _)| *k).collect()
    }

    pub fn add_triangle(&mut self, id: GlobalId, v: [u16; 3]) -> Result<usize> {
        let l = self.load(id)?;
        let t = l.geometry.add_triangle(v)?;
        l.touched.insert(t);
        l.dirty = true;
        Ok(t)
    }

    /// Remove a triangle together with its transitions (and their reverse ends), doors and cover.
    pub fn remove_triangle(&mut self, id: GlobalId, t: usize) -> Result<()> {
        self.load(id)?.geometry.live(t)?;
        for e in 0..3 {
            self.unlink(Edge {
                navmesh: id,
                triangle: t,
                edge: e,
            })?;
        }
        let l = self.load(id)?;
        l.geometry.remove_triangle(t)?;
        l.touched.remove(&t);
        l.removed.insert(t);
        l.dirty = true;
        Ok(())
    }

    /// Take the triangles deleted in this edit out of the plugin's own navmeshes, as the CK does; transitions to the
    /// moved ones are corrected in the neighbours too. To be called last: triangle indices change here. In a master's
    /// navmesh they stay, other plugins refer to them (ADR-0008).
    pub fn compact(&mut self) -> Result<()> {
        let own = |e: &Editor, id: &GlobalId, l: &Loaded| l.created || e.set.chain(*id).first() == Some(&e.p);
        let ids: Vec<GlobalId> = self.loaded.iter().filter(|(id, l)| !l.removed.is_empty() && own(self, id, l)).map(|(id, _)| *id).collect();
        for id in ids {
            // From the end: then the last triangle is always a live one or the one to go.
            let removed = std::mem::take(&mut self.load(id)?.removed);
            for t in removed.into_iter().rev() {
                let last = self.load(id)?.geometry.triangles.len() - 1;
                let mut ends = Vec::new();
                for edge in 0..3 {
                    ends.extend(self.other_end(Edge { navmesh: id, triangle: last, edge })?);
                }
                let l = self.load(id)?;
                if l.geometry.take_triangle(t).is_none() {
                    continue;
                }
                if l.touched.remove(&last) {
                    l.touched.insert(t);
                }
                for mut o in ends {
                    // A ledge inside the moved triangle's own navmesh may start at the moved triangle itself.
                    if o.navmesh == id && o.triangle == last {
                        o.triangle = t;
                    }
                    let l = self.load(o.navmesh)?;
                    let Ok(n) = usize::try_from(l.geometry.triangles[o.triangle].edges[o.edge]) else { continue };
                    l.geometry.edge_links[n].triangle = t as i16;
                    l.dirty = true;
                }
            }
        }
        Ok(())
    }

    pub fn set_flags(&mut self, id: GlobalId, t: usize, mask: u16, on: bool) -> Result<()> {
        let l = self.load(id)?;
        l.geometry.set_flags(t, mask, on)?;
        l.dirty = true;
        Ok(())
    }

    /// Mark (or clear) a preferred path: the triangles of the shortest route inside the navmesh between two places. In
    /// the CK
    /// this is done by hand (the O key on selected triangles). Returns their indices; empty means there is no route.
    pub fn prefer(&mut self, id: GlobalId, from: [f32; 3], to: [f32; 3], on: bool) -> Result<Vec<usize>> {
        let g = self.geometry(id)?;
        let live = |t: &usize| g.triangles[*t].flags & crate::navmesh::nvnm::tri_flags::DELETED == 0;
        let middle = |t: usize| -> Option<[f32; 3]> {
            let v = g.triangles[t].vertices.map(|v| g.vertices.get(usize::from(v)).copied());
            let [Some(a), Some(b), Some(c)] = v else { return None };
            Some(std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0))
        };
        let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
        let places: Vec<Option<[f32; 3]>> = (0..g.triangles.len()).map(|t| live(&t).then(|| middle(t)).flatten()).collect();
        let nearest = |p: [f32; 3]| (0..places.len()).filter_map(|t| Some((far(places[t]?, p), t))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1);
        let (Some(a), Some(b)) = (nearest(from), nearest(to)) else { return Ok(Vec::new()) };
        // Dijkstra: a navmesh does not have many triangles.
        let mut best: BTreeMap<usize, (f32, usize)> = BTreeMap::from([(a, (0.0, a))]);
        let mut open = BTreeSet::from([a]);
        while let Some(t) = open.iter().copied().min_by(|x, y| best[x].0.total_cmp(&best[y].0)) {
            open.remove(&t);
            if t == b {
                break;
            }
            let tri = &g.triangles[t];
            for e in (0..3).filter(|e| !tri.is_link(*e)) {
                let Some(n) = usize::try_from(tri.edges[e]).ok().filter(|n| *n < places.len()) else { continue };
                let (Some(p), Some(q)) = (places[t], places[n]) else { continue };
                let d = best[&t].0 + far(p, q);
                if best.get(&n).is_none_or(|x| d < x.0) {
                    best.insert(n, (d, t));
                    open.insert(n);
                }
            }
        }
        let mut path = Vec::new();
        let mut t = b;
        while let Some((_, back)) = best.get(&t) {
            path.push(t);
            if t == a {
                break;
            }
            t = *back;
        }
        path.reverse();
        for t in &path {
            self.set_flags(id, *t, crate::navmesh::nvnm::tri_flags::PREFERRED, on)?;
        }
        Ok(path)
    }

    /// The cover field of each triangle. The list of cover triangles is those with the low 12 bits filled (true for
    /// 577,793
    /// of the 577,800 triangles in the game's lists).
    pub fn set_cover(&mut self, id: GlobalId, cover: &[u16]) -> Result<()> {
        let l = self.load(id)?;
        for (t, c) in l.geometry.triangles.iter_mut().zip(cover) {
            t.cover = *c;
        }
        let g = &l.geometry.triangles;
        l.geometry.cover_triangles = (0..g.len()).filter(|i| g[*i].cover & 0xFFF != 0).map(|i| i as u16).collect();
        l.dirty = true;
        Ok(())
    }

    /// Link a door (REFR) to a triangle.
    pub fn add_door(&mut self, id: GlobalId, t: usize, door: GlobalId) -> Result<()> {
        if self
            .world
            .refs
            .get(&door)
            .is_none_or(|r| r.sig.0 != *b"REFR")
        {
            return Err(Error::NotDoor(door));
        }
        let local = self.local(door)?.0;
        let l = self.load(id)?;
        l.geometry.live(t)?;
        let d = Door {
            triangle: t as i16,
            crc: DOOR_CRC,
            door: local,
        };
        if !l.geometry.doors.contains(&d) {
            l.geometry.doors.push(d);
            l.geometry.triangles[t].flags |= tri_flags::DOOR;
            l.dirty = true;
        }
        Ok(())
    }

    /// Unlink doors from a triangle.
    pub fn clear_doors(&mut self, id: GlobalId, t: usize) -> Result<()> {
        let l = self.load(id)?;
        l.geometry.live(t)?;
        l.geometry.doors.retain(|d| d.triangle as i32 != t as i32);
        l.geometry.triangles[t].flags &= !tri_flags::DOOR;
        l.dirty = true;
        Ok(())
    }

    /// Take a door off a navmesh; `false` if it does not have it.
    pub fn remove_door(&mut self, id: GlobalId, door: GlobalId) -> Result<bool> {
        let theirs: Vec<Door> = self.geometry(id)?.doors.clone();
        let theirs: Vec<Door> = theirs.into_iter().filter(|d| self.global_id(d.door) == door).collect();
        let l = self.load(id)?;
        for x in &theirs {
            l.geometry.doors.retain(|d| d != x);
            let t = x.triangle;
            if !l.geometry.doors.iter().any(|d| d.triangle == t)
                && let Some(t) = usize::try_from(t).ok().and_then(|t| l.geometry.triangles.get_mut(t))
            {
                t.flags &= !tri_flags::DOOR;
            }
            l.dirty = true;
        }
        Ok(!theirs.is_empty())
    }

    /// Connect two free edges with a transition. `kind` is from the side of `a`: 0 is a portal, 1 a ledge up,
    /// 2 a ledge down; the reverse end of a portal is a portal, of a ledge the opposite ledge (as in the
    /// data: there are equal numbers of them).
    pub fn link(&mut self, a: Edge, b: Edge, kind: u32) -> Result<()> {
        let (la, lb) = (self.local(a.navmesh)?.0, self.local(b.navmesh)?.0);
        for (x, y) in [(a, b), (b, a)] {
            let g = &self.load(x.navmesh)?.geometry;
            g.live(x.triangle)?;
            if x == y || x.edge > 2 || !g.is_free(x.triangle, x.edge) {
                return Err(crate::navmesh::mesh::MeshError::HasNeighbour {
                    triangle: x.triangle,
                    edge: x.edge,
                }
                .into());
            }
        }
        let back = match kind {
            1 => 2,
            2 => 1,
            k => k,
        };
        for (x, navmesh, to, kind) in [(a, lb, b, kind), (b, la, a, back)] {
            let l = self.load(x.navmesh)?;
            let link = EdgeLink {
                kind,
                navmesh,
                triangle: to.triangle as i16,
            };
            l.geometry.set_link(x.triangle, x.edge, link)?;
            l.dirty = true;
        }
        Ok(())
    }

    /// Remove the transition from the edge and the reverse transition from the other end. `false` means there was none.
    pub fn unlink(&mut self, a: Edge) -> Result<bool> {
        let Some(link) = self.load(a.navmesh)?.geometry.link_of(a.triangle, a.edge) else {
            return Ok(false);
        };
        let me = self.local(a.navmesh)?.0;
        let other = self.global(link.navmesh);
        let back = match link.kind {
            1 => 2,
            2 => 1,
            k => k,
        };
        // The other navmesh may have been deleted or be invisible from the plugin: then there is no reverse end.
        let exists = self.loaded.contains_key(&other)
            || (self.world.navmeshes.contains_key(&other)
                && visible_version(self.set, self.p, other).is_some());
        if exists {
            match self.load(other) {
                Ok(o) => {
                    let t = link.triangle as usize;
                    let edge = (0..3).find(|e| {
                        (other, t, *e) != (a.navmesh, a.triangle, a.edge)
                            && o.geometry.link_of(t, *e).is_some_and(|l| {
                                l.navmesh == me
                                    && l.triangle as usize == a.triangle
                                    && l.kind == back
                            })
                    });
                    if let Some(e) = edge {
                        o.geometry.clear_link(t, e);
                        o.dirty = true;
                    }
                }
                Err(Error::NoNavmesh(_)) => {}
                Err(e) => return Err(e),
            }
        }
        let l = self.load(a.navmesh)?;
        l.geometry.clear_link(a.triangle, a.edge);
        l.dirty = true;
        Ok(true)
    }

    /// Navmeshes of the neighbouring cell visible to the plugin (and those created in this edit).
    fn neighbours(&self, w: GlobalId, x: i32, y: i32) -> Vec<GlobalId> {
        let Some(cell) = self.world.cell_at(w, x, y) else {
            return Vec::new();
        };
        let mut v: Vec<GlobalId> = self
            .world
            .navmeshes_in(cell)
            .iter()
            .copied()
            .filter(|n| {
                visible_version(self.set, self.p, *n).is_some_and(|q| {
                    self.set
                        .record(q, *n)
                        .is_some_and(|r| !r.header.flags.has(RecordFlags::DELETED))
                })
            })
            .collect();
        for (id, l) in &self.loaded {
            if l.created && l.cell == cell {
                v.push(*id);
            }
        }
        v.sort();
        v
    }

    /// Link the edited triangles of an exterior navmesh with the navmeshes of neighbouring cells: portals whose
    /// edges no longer match are removed, free edges on the border get portals. Other
    /// triangles are not touched.
    pub fn finalize(&mut self, id: GlobalId) -> Result<Finalized> {
        let mut out = Finalized::default();
        let l = self.load(id)?;
        let CellKind::Exterior { world, x, y } = l.kind else {
            return Ok(out);
        };
        let touched = l.touched.clone();
        let moved = l.moved.clone();
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (axis, line) = border_line(x, y, dx, dy);
            let near = self.neighbours(world, x + dx, y + dy);
            for &t in &touched {
                for e in 0..3 {
                    let g = &self.load(id)?.geometry;
                    let v = g.live(t)?.vertices;
                    // A portal whose edge was not moved stays, even if it does not satisfy the rule.
                    if !moved.contains(&v[e]) && !moved.contains(&v[(e + 1) % 3]) {
                        continue;
                    }
                    let Some(link) = g.link_of(t, e).filter(|l| l.kind == 0) else {
                        continue;
                    };
                    let other = self.global(link.navmesh);
                    if !near.contains(&other) {
                        continue;
                    }
                    let me = self.local(id)?.0;
                    let mine = Segment::new(self.load(id)?.geometry.edge_points(t, e)?, axis, line);
                    let o = &self.load(other)?.geometry;
                    let tt = link.triangle as usize;
                    let ok = (0..3).any(|k| {
                        o.link_of(tt, k)
                            .is_some_and(|b| b.navmesh == me && b.triangle as usize == t)
                            && o.edge_points(tt, k)
                                .ok()
                                .and_then(|p| Segment::new(p, axis, line))
                                .zip(mine.as_ref())
                                .is_some_and(|(s, m)| m.overlap(&s).is_some())
                    });
                    if !ok {
                        let edge = Edge {
                            navmesh: id,
                            triangle: t,
                            edge: e,
                        };
                        out.unlinked += self.unlink(edge)? as usize;
                    }
                }
            }
            for other in near {
                self.load(other)?;
                let a = &self.loaded[&id].geometry;
                let b = &self.loaded[&other].geometry;
                let pairs = match_border(a, b, axis, line, |second, t, e| {
                    if second {
                        b.is_free(t, e)
                    } else {
                        touched.contains(&t) && a.is_free(t, e)
                    }
                });
                for ((t, e), (tt, ee)) in pairs {
                    let edge = |navmesh, triangle, edge| Edge {
                        navmesh,
                        triangle,
                        edge,
                    };
                    self.link(edge(id, t, e), edge(other, tt, ee), 0)?;
                    out.linked += 1;
                }
            }
        }
        Ok(out)
    }

    /// New records of changed navmeshes: the mesh is recomputed, other subrecords stay as they were.
    pub fn edits(&self) -> Result<Vec<NavmeshEdit>> {
        let mut out = Vec::new();
        for (id, l) in self.loaded.iter().filter(|(_, l)| l.dirty) {
            let mut g = l.geometry.clone();
            // The CK does not write a navmesh without triangles: all navmeshes of the set with NVNM have them.
            if g.triangles.is_empty() {
                return Err(Error::Empty(*id));
            }
            g.spread_deleted();
            let unreached = g.mark_reachable();
            g.grid = grid::build(&g);
            let mut record = l.record.clone();
            let mut fields = record.fields()?;
            let new = Field::new(NVNM, g.encode());
            match fields.iter_mut().find(|f| f.sig == NVNM) {
                Some(f) => *f = new,
                None => fields.push(new),
            }
            record.set_fields(fields);
            let copies = if l.own {
                CellCopies::default()
            } else {
                plan_cell(self.world, self.set, self.p, l.cell, self.strings)?
            };
            out.push(NavmeshEdit {
                cell: l.cell,
                navmesh: self.local(*id)?,
                record,
                cell_local: self.local(l.cell)?,
                replace: l.own,
                copies,
                created: l.created,
                unreached,
            });
        }
        Ok(out)
    }
}

/// Put the edits into the plugin in one history step (or inside an already open step).
pub fn apply(history: &mut History, plugin: &mut Plugin, edits: Vec<NavmeshEdit>) -> Result<()> {
    let own = !history.is_open();
    history.begin(pick("Edit Navmesh", "Правка навмеша"));
    let go = |history: &mut History, plugin: &mut Plugin| -> Result<()> {
        for e in edits {
            if e.replace {
                history.replace(plugin, e.navmesh, e.record)?;
                continue;
            }
            apply_cell(history, plugin, e.copies)?;
            history.insert_ref(plugin, e.cell_local, RefGroup::Temporary, e.record)?;
            if e.created {
                history.reserve_id(plugin, e.navmesh);
            }
        }
        Ok(())
    };
    if let Err(e) = go(history, plugin) {
        if own {
            history.rollback(plugin);
        }
        return Err(e);
    }
    if own {
        history.commit();
    }
    Ok(())
}
