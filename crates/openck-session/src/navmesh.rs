//! Navmesh editing of the Render Window (docs/ck/navmesh-edit.md): what is shown and the operations, one undo step each.
//! NAVI is rebuilt when the plugin is saved, not on every edit.

use std::collections::{BTreeMap, BTreeSet};

use openck_esp::{FormId, RecordFlags, Sig};
use openck_lang::{pick, tr};
use openck_navgen::{Built, Extras};
use openck_plugins::{GlobalId, PluginSet};
use openck_world::navmesh::edit::{Edge, Editor, NavmeshEdit, apply};
use openck_world::navmesh::nvnm::{Geometry, tri_flags};
use openck_world::navmesh::navi::NavmeshInfo;
use openck_world::navmesh::rebuild;
use openck_world::navmesh::{self, NVMI, geometry_of};
use openck_world::{CellPart, World};

use crate::{Error, Result, Session, other};

mod more;
mod test;

pub use more::EdgeCover;
pub use test::{NavTest, NavWay};

/// The game's NAVI.
const NAVI: GlobalId = GlobalId(0x1_2FB4);

/// What lies on the other side of a triangle's edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavEdge {
    Free,
    /// A triangle of the same navmesh.
    Inner(usize),
    /// A way into another navmesh.
    Portal,
    /// A jump; `down` as seen from this side.
    Ledge { down: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavTriangle {
    pub vertices: [u16; 3],
    /// Edge `i` goes from corner `i` to the next one.
    pub edges: [NavEdge; 3],
    /// [`tri_flags`].
    pub flags: u16,
    pub cover: u16,
    /// A deleted triangle keeps its number.
    pub live: bool,
}

impl NavTriangle {
    pub fn has(&self, f: NavFlag) -> bool {
        self.live && self.flags & f.bit() != 0
    }

    /// It leads to a door.
    pub fn door(&self) -> bool {
        self.live && self.flags & tri_flags::DOOR != 0
    }
}

/// What a map of navmeshes (NAVI) holds, in numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NavmeshMap {
    pub navmeshes: usize,
    pub islands: usize,
    pub links: usize,
    pub doors: usize,
    /// There are precomputed paths.
    pub paths: bool,
}

/// A navmesh for drawing, in world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneNavmesh {
    pub form: GlobalId,
    pub cell: GlobalId,
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<NavTriangle>,
}

/// The flags of a triangle set by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavFlag {
    Preferred,
    Water,
    NoLarge,
}

impl NavFlag {
    fn bit(self) -> u16 {
        match self {
            NavFlag::Preferred => tri_flags::PREFERRED,
            NavFlag::Water => tri_flags::WATER,
            NavFlag::NoLarge => tri_flags::NO_LARGE_CREATURES,
        }
    }
}

/// A corner of a new triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NavCorner {
    At(GlobalId, usize),
    New([f32; 3]),
}

/// An operation's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavDone<T> {
    pub value: T,
    /// Triangles of the changed navmeshes that cannot be reached from their first one: saving moves them into navmeshes
    /// of their own, as in the CK.
    pub unreached: usize,
}

/// What [`Session::nav_finalize`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavFinal {
    pub linked: usize,
    pub unlinked: usize,
    pub doors: usize,
    /// Doors with no triangle nearby.
    pub lost_doors: usize,
}

/// Door → its navmesh and triangle.
type DoorPlaces = BTreeMap<GlobalId, (GlobalId, i16)>;

struct Ready<T> {
    value: T,
    edits: Vec<NavmeshEdit>,
    emptied: Vec<GlobalId>,
    doors: DoorPlaces,
    /// Doors the changed navmeshes had before.
    old_doors: DoorPlaces,
}

fn show(form: GlobalId, cell: GlobalId, g: Geometry) -> SceneNavmesh {
    let edge = |t: usize, e: usize| match g.link_of(t, e) {
        Some(l) if l.kind == 0 => NavEdge::Portal,
        Some(l) => NavEdge::Ledge { down: l.kind == 2 },
        None => usize::try_from(g.triangles[t].edges[e]).map_or(NavEdge::Free, NavEdge::Inner),
    };
    let one = |(t, x): (usize, &openck_world::navmesh::nvnm::Triangle)| {
        let inside = x.vertices.iter().all(|v| usize::from(*v) < g.vertices.len());
        NavTriangle {
            vertices: x.vertices,
            edges: [0, 1, 2].map(|e| edge(t, e)),
            flags: x.flags,
            cover: x.cover,
            live: inside && !g.degenerate(x),
        }
    };
    SceneNavmesh { form, cell, triangles: g.triangles.iter().enumerate().map(one).collect(), vertices: g.vertices }
}

/// The form that is not seen from the plugin, if that is what went wrong.
fn unseen(e: &Error) -> Option<GlobalId> {
    match e {
        Error::Navmesh(navmesh::Error::Unreachable { form, .. })
        | Error::Navgen(openck_navgen::Error::Navmesh(navmesh::Error::Unreachable { form, .. })) => Some(*form),
        _ => None,
    }
}

fn doors_of(ed: &Editor, id: GlobalId, g: &Geometry, out: &mut DoorPlaces) {
    for d in &g.doors {
        out.entry(ed.global_id(d.door)).or_insert((id, d.triangle));
    }
}

/// How to generate a navmesh: through Recast, or in the CK's old way («Havok-Based Generation»).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NavHow {
    pub own: bool,
    pub recast: openck_navgen::ck::Settings,
    pub cut: openck_navgen::cut::Settings,
}

impl Session {
    pub fn navmesh_map(&self, navi: GlobalId) -> Option<NavmeshMap> {
        let (_, f) = self.shown_fields(navi)?;
        let mut m = NavmeshMap { paths: f.iter().any(|x| x.sig.0 == *b"NVPP" && !x.data.is_empty()), ..NavmeshMap::default() };
        for i in f.iter().filter(|x| x.sig == NVMI).filter_map(|x| NavmeshInfo::decode(&x.data).ok()) {
            m.navmeshes += 1;
            m.islands += usize::from(i.island.is_some());
            m.links += i.edge_links.len();
            m.doors += i.doors.len();
        }
        Some(m)
    }

    /// The navmeshes of a cell as the active plugin sees them.
    pub fn scene_navmeshes(&self, cell: GlobalId) -> Vec<SceneNavmesh> {
        self.navmeshes_of(cell)
            .into_iter()
            .filter_map(|id| {
                let (_, r) = self.shown(id)?;
                Some(show(id, cell, geometry_of(r).ok()??))
            })
            .collect()
    }

    fn navmeshes_of(&self, cell: GlobalId) -> Vec<GlobalId> {
        let Some(w) = self.world() else { return Vec::new() };
        let live = |id: &GlobalId| self.shown(*id).is_some_and(|(_, r)| !r.header.flags.has(RecordFlags::DELETED) && matches!(geometry_of(r), Ok(Some(_))));
        w.navmeshes_in(cell).iter().copied().filter(live).collect()
    }

    /// One undo step: `f` edits navmeshes in memory, then everything that has changed is written. `f` is called again
    /// when the plugin has got a master it needs. `near` are the forms it begins with.
    fn nav_edit<T>(&mut self, label: &str, near: &[GlobalId], f: impl Fn(&mut Editor, &World, &PluginSet) -> Result<T>) -> Result<NavDone<T>> {
        self.build_world()?;
        // Most mistakes are found before anything is written: then the world index stays.
        let masters = &self.set.plugins[self.active].masters;
        let seen = near.iter().all(|g| self.set.chain(*g).iter().all(|q| *q >= self.active || masters.contains(q)));
        let mut first = seen.then(|| self.nav_try(&f));
        if let Some(Err(e)) = &first
            && unseen(e).is_none()
        {
            return Err(first.take().unwrap().err().unwrap());
        }
        self.placing(label, |s| {
            for g in near {
                s.masters_of(*g)?;
            }
            let ready = loop {
                let before = s.set.plugins[s.active].masters.clone();
                let made = first.take().unwrap_or_else(|| s.nav_try(&f));
                let need: Vec<GlobalId> = match &made {
                    Ok((_, dirty)) => dirty.iter().copied().collect(),
                    Err(e) => unseen(e).into_iter().collect(),
                };
                for g in need {
                    s.masters_of(g)?;
                }
                if s.set.plugins[s.active].masters == before {
                    break made?.0;
                }
            };
            s.nav_store(ready)
        })
    }

    fn nav_try<T>(&self, f: impl Fn(&mut Editor, &World, &PluginSet) -> Result<T>) -> Result<(Ready<T>, BTreeSet<GlobalId>)> {
        let (p, strings, world) = (self.active, &self.strings, self.world.as_ref().unwrap());
        let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> {
            Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec())
        };
        let mut ed = Editor::new(world, &self.set, p, Some(&lookup));
        let value = f(&mut ed, world, &self.set)?;
        ed.compact()?;
        let dirty = ed.dirty();
        let (mut doors, mut old_doors) = (DoorPlaces::new(), DoorPlaces::new());
        let mut old = Editor::new(world, &self.set, p, Some(&lookup));
        for id in &dirty {
            let g = ed.geometry(*id)?.clone();
            doors_of(&ed, *id, &g, &mut doors);
            if world.navmeshes.contains_key(id) {
                let g = old.geometry(*id)?.clone();
                doors_of(&old, *id, &g, &mut old_doors);
            }
        }
        let emptied = ed.emptied();
        for id in &emptied {
            // One made and emptied at once has no record.
            if world.navmeshes.contains_key(id) && self.set.chain(*id).first() != Some(&p) {
                return other(tr!("the last triangle of navmesh {id} cannot be deleted: the navmesh is from a master and the game crashes without it",
                    "последний треугольник навмеша {id} удалить нельзя: навмеш из мастера, а без него игра падает"));
            }
            ed.forget(*id);
        }
        let edits = ed.edits()?;
        Ok((Ready { value, edits, emptied, doors, old_doors }, dirty))
    }

    fn nav_store<T>(&mut self, r: Ready<T>) -> Result<NavDone<T>> {
        let p = self.active;
        let unreached = r.edits.iter().map(|e| e.unreached.len()).sum();
        let parts: Vec<(GlobalId, FormId)> = r.edits.iter().map(|e| (e.cell, e.navmesh)).collect();
        let gone: Vec<FormId> = r.emptied.iter().filter(|g| self.set.record(p, **g).is_some()).filter_map(|g| self.set.to_local(p, *g)).collect();
        if !parts.is_empty() || !gone.is_empty() {
            self.edit_refs(|_, history, plugin| {
                apply(history, plugin, r.edits)?;
                for id in gone {
                    history.remove(plugin, id)?;
                }
                Ok(Vec::new())
            })?;
        }
        let world = self.world.as_mut().unwrap();
        for g in r.emptied {
            world.remove_navmesh(g);
        }
        for (cell, id) in parts {
            world.put_navmesh(CellPart { id: self.set.to_global(p, id), plugin: p, cell, deleted: false });
        }
        // Every door of a navmesh says in its XNDP which triangle it stands at.
        let mut changed = Vec::new();
        let lost = r.old_doors.keys().filter(|d| !r.doors.contains_key(d)).map(|d| (*d, None));
        let kept = r.doors.iter().filter(|(d, at)| r.old_doors.get(d) != Some(at)).map(|(d, at)| (*d, Some(*at)));
        for (door, at) in lost.chain(kept).collect::<Vec<_>>() {
            if self.base_version(door).is_none() {
                continue;
            }
            let mut form = self.open_form(door)?;
            let data = at.map(|(n, t)| [&n.0.to_le_bytes()[..], &t.to_le_bytes(), &[0; 2]].concat());
            crate::batch::set(&mut form, b"XNDP", data.as_deref())?;
            if form.is_changed() {
                self.apply_items(&form)?;
                changed.push(door);
            }
        }
        self.reread(&changed)?;
        Ok(NavDone { value: r.value, unreached })
    }

    /// New triangles by the places of their corners in `corners`. New corners become vertices of the navmesh the others
    /// belong to; if all are new, of the first navmesh of `cell`, or of a new one. Returns the navmesh and the vertices.
    pub fn nav_add(&mut self, cell: GlobalId, corners: &[NavCorner], triangles: &[[usize; 3]]) -> Result<NavDone<(GlobalId, Vec<usize>)>> {
        self.build_world()?;
        let theirs: BTreeSet<GlobalId> = corners.iter().filter_map(|c| match c { NavCorner::At(n, _) => Some(*n), _ => None }).collect();
        if theirs.len() > 1 {
            return other(pick("the vertices are from different navmeshes: a triangle can be in one only",
                "вершины из разных навмешей: треугольник может быть только в одном"));
        }
        let nav = theirs.first().copied().or_else(|| self.navmeshes_of(cell).first().copied());
        self.nav_edit(pick("New Navmesh Triangle", "Новый треугольник навмеша"), &[nav.unwrap_or(cell)], |ed, _, _| {
            let nav = match nav {
                Some(n) => n,
                None => ed.create(cell)?,
            };
            let mut at = Vec::new();
            for c in corners {
                at.push(match c {
                    NavCorner::At(_, v) => *v,
                    NavCorner::New(p) => usize::from(ed.add_vertex(nav, *p)?),
                });
            }
            for t in triangles {
                ed.add_triangle(nav, t.map(|i| at[i] as u16))?;
            }
            Ok((nav, at))
        })
    }

    pub fn nav_move(&mut self, moves: &[(GlobalId, usize, [f32; 3])]) -> Result<NavDone<()>> {
        let mut by: BTreeMap<GlobalId, Vec<(usize, [f32; 3])>> = BTreeMap::new();
        for (n, v, p) in moves {
            by.entry(*n).or_default().push((*v, *p));
        }
        let near: Vec<GlobalId> = by.keys().copied().collect();
        self.nav_edit(pick("Move Navmesh Vertices", "Сдвиг вершин навмеша"), &near, |ed, _, _| {
            for (n, m) in &by {
                ed.move_vertices(*n, m)?;
            }
            Ok(())
        })
    }

    /// Join vertices to `keep`, which stays in its place. Returns its number: the joined ones are gone.
    pub fn nav_merge(&mut self, nav: GlobalId, keep: usize, gone: &[usize]) -> Result<NavDone<usize>> {
        self.nav_edit(pick("Merge Navmesh Vertices", "Слияние вершин навмеша"), &[nav], |ed, _, _| {
            let mut loose = ed.geometry(nav)?.loose();
            loose.retain(|v| !gone.contains(&usize::from(*v)));
            ed.merge(nav, keep, gone)?;
            // What is loose after it and was not before goes away.
            let at = ed.drop_loose(nav, &loose)?;
            Ok(at[keep].map_or(keep, usize::from))
        })
    }

    /// Turn the shared edge of two triangles; returns the new shared edge.
    pub fn nav_swap(&mut self, nav: GlobalId, triangle: usize, edge: usize) -> Result<NavDone<(usize, usize)>> {
        self.nav_edit(pick("Flip Navmesh Edge", "Поворот ребра навмеша"), &[nav], |ed, _, _| {
            let e = ed.swap_edge(nav, triangle, edge)?;
            Ok((e.triangle, e.edge))
        })
    }

    /// A ledge between two free edges, or away with it. `true` if there is one now.
    pub fn nav_ledge(&mut self, a: (GlobalId, usize, usize), b: (GlobalId, usize, usize)) -> Result<NavDone<bool>> {
        let edge = |(navmesh, triangle, edge)| Edge { navmesh, triangle, edge };
        self.nav_edit(pick("Navmesh Ledge", "Уступ навмеша"), &[a.0, b.0], |ed, _, _| Ok(ed.toggle_ledge(edge(a), edge(b))?))
    }

    /// Turn a flag of each triangle over.
    pub fn nav_flag(&mut self, triangles: &[(GlobalId, usize)], flag: NavFlag) -> Result<NavDone<()>> {
        let near: BTreeSet<GlobalId> = triangles.iter().map(|t| t.0).collect();
        self.nav_edit(pick("Navmesh Triangle Flag",
            "Флаг треугольников навмеша"), &near.into_iter().collect::<Vec<_>>(), |ed, _, _| {
            for (n, t) in triangles {
                let on = ed.geometry(*n)?.live(*t).map_err(navmesh::Error::from)?.flags & flag.bit() == 0;
                ed.set_flags(*n, *t, flag.bit(), on)?;
            }
            Ok(())
        })
    }

    /// Delete triangles and vertices with the triangles round them. Vertices left without triangles go too. The last
    /// triangle takes the whole navmesh with it; for a master's navmesh that is an error.
    pub fn nav_delete(&mut self, triangles: &[(GlobalId, usize)], vertices: &[(GlobalId, usize)]) -> Result<NavDone<()>> {
        let near: BTreeSet<GlobalId> = triangles.iter().chain(vertices).map(|t| t.0).collect();
        let near: Vec<GlobalId> = near.into_iter().collect();
        self.nav_edit(pick("Delete from Navmesh", "Удаление из навмеша"), &near, |ed, _, _| {
            for &n in &near {
                let own = |l: &[(GlobalId, usize)]| l.iter().filter(|x| x.0 == n).map(|x| x.1).collect::<BTreeSet<_>>();
                let (mut tris, points) = (own(triangles), own(vertices));
                let g = ed.geometry(n)?;
                let mut loose = g.loose();
                loose.retain(|v| !points.contains(&usize::from(*v)));
                points.iter().for_each(|v| tris.extend(g.around(*v)));
                for t in tris {
                    ed.remove_triangle(n, t)?;
                }
                ed.drop_loose(n, &loose)?;
            }
            Ok(())
        })
    }

    /// Take a door that leads nowhere any more off its navmesh, if that is there and has it.
    pub(crate) fn nav_forget_door(&mut self, nav: GlobalId, door: GlobalId) -> Result<()> {
        self.build_world()?;
        let has = |s: &Session| {
            let (p, r) = s.shown(nav)?;
            let g = geometry_of(r).ok()??;
            Some(g.doors.iter().any(|d| s.set.to_global(p, FormId(d.door)) == door))
        };
        if has(self) != Some(true) || self.base_version(nav).is_none() {
            return Ok(());
        }
        self.nav_edit(pick("Navmesh Door", "Дверь навмеша"), &[nav], |ed, _, _| Ok(ed.remove_door(nav, door)?))?;
        Ok(())
    }

    /// Join the navmeshes of a cell to those of the neighbouring cells and to its doors. The portals of the game whose
    /// edges were not moved stay.
    pub fn nav_finalize(&mut self, cell: GlobalId) -> Result<NavDone<NavFinal>> {
        self.build_world()?;
        let list = self.navmeshes_of(cell);
        if list.is_empty() {
            return other(pick("there is no navmesh in the cell", "в ячейке нет навмеша"));
        }
        self.nav_edit(pick("Finalize Navmeshes of the Cell", "Завершение навмешей ячейки"), &list, |ed, w, set| {
            let mut out = NavFinal::default();
            for n in &list {
                ed.touch_changed(*n)?;
                let f = ed.finalize(*n)?;
                (out.linked, out.unlinked) = (out.linked + f.linked, out.unlinked + f.unlinked);
            }
            let d = openck_navgen::link_doors(ed, w, set, cell, &list)?;
            (out.doors, out.lost_doors) = (d.linked, d.lost);
            Ok(out)
        })
    }

    /// Compute the cover of the cell's navmeshes. Returns how many triangles have it.
    pub fn nav_cover(&mut self, cell: GlobalId) -> Result<NavDone<usize>> {
        self.build_world()?;
        let list = self.navmeshes_of(cell);
        if list.is_empty() {
            return other(pick("there is no navmesh in the cell", "в ячейке нет навмеша"));
        }
        let world = self.world.as_ref().unwrap();
        let col = openck_world::collision::Collider::new(&self.set, &self.fs, world);
        let (soup, ..) = openck_navgen::cell(&col, world, &self.set, cell)?;
        drop(col);
        self.nav_edit(pick("Navmesh Cover", "Укрытия навмеша"), &list, |ed, _, _| {
            let mut n = 0;
            for id in &list {
                n += openck_navgen::find_cover(ed, *id, &soup)?;
            }
            Ok(n)
        })
    }

    /// Mark the triangles that lie under the water of the cell. Returns how many were not marked before.
    pub fn nav_water(&mut self, cell: GlobalId) -> Result<NavDone<usize>> {
        self.build_world()?;
        let Some(level) = openck_navgen::water(self.world.as_ref().unwrap(), &self.set, cell) else { return other(pick("there is no water in the cell",
            "в ячейке нет воды")) };
        let list = self.navmeshes_of(cell);
        self.nav_edit(pick("Water in the Navmesh", "Вода в навмеше"), &list, |ed, _, _| {
            let mut n = 0;
            for id in &list {
                let g = ed.geometry(*id)?;
                let under = |t: &usize| {
                    let x = &g.triangles[*t];
                    let low = |v: &u16| g.vertices.get(usize::from(*v)).is_some_and(|p| p[2] < level);
                    !g.degenerate(x) && x.flags & tri_flags::WATER == 0 && x.vertices.iter().all(low)
                };
                let wet: Vec<usize> = (0..g.triangles.len()).filter(under).collect();
                n += wet.len();
                for t in wet {
                    ed.set_flags(*id, t, tri_flags::WATER, true)?;
                }
            }
            Ok(n)
        })
    }

    /// The settings of generation: of Recast those the user's CK was left with, of the other ways its defaults.
    pub fn nav_settings(&self) -> NavHow {
        let prefs = std::fs::read(self.game.join("CreationKitPrefs.ini")).unwrap_or_default();
        NavHow { recast: openck_navgen::ck::Settings::from_prefs(&String::from_utf8_lossy(&prefs)), ..Default::default() }
    }

    /// Generate the navmesh of a cell without one; `auto`: mark it as made with many others.
    pub fn nav_generate(&mut self, cell: GlobalId, how: &NavHow, auto: bool) -> Result<NavDone<Built>> {
        self.build_world()?;
        if let Some(n) = self.navmeshes_of(cell).first() {
            return Err(openck_navgen::Error::Exists(*n).into());
        }
        let world = self.world.as_ref().unwrap();
        let col = openck_world::collision::Collider::new(&self.set, &self.fs, world);
        let (soup, area, seeds) = openck_navgen::cell(&col, world, &self.set, cell)?;
        drop(col);
        let mesh = if how.own { openck_navgen::build_cut(&soup, area, &seeds, &how.cut)? } else { openck_navgen::build_ck(&soup, area, &how.recast)? };
        self.nav_edit(pick("Generate Navmesh", "Генерация навмеша"), &[cell], |ed, w, set| {
            let b = openck_navgen::place(ed, w, set, cell, &mesh, Extras { soup: Some(&soup), ..Default::default() })?;
            if auto {
                ed.set_auto(b.navmesh, true)?;
            }
            Ok(b)
        })
    }

    /// The CK's «Object-Based Generation»: a navmesh of what these references are, beside those the cell has.
    pub fn nav_generate_on(&mut self, cell: GlobalId, refs: &[GlobalId], how: &NavHow) -> Result<NavDone<Built>> {
        self.build_world()?;
        let world = self.world.as_ref().unwrap();
        let (mut soup, mut report) = Default::default();
        openck_world::collision::Collider::new(&self.set, &self.fs, world)
            .add_some(refs.iter().copied(), &mut soup, &mut report)
            .map_err(openck_navgen::Error::from)?;
        if soup.triangles.is_empty() {
            return other(pick("the selected objects have no collision", "у выделенных объектов нет коллизии"));
        }
        let area = match world.cells.get(&cell).map(|c| c.kind) {
            Some(openck_world::CellKind::Exterior { x, y, .. }) => openck_navgen::Area::Cell { x, y },
            _ => openck_navgen::Area::All,
        };
        let mesh = openck_navgen::build_cut(&soup, area, &[], &how.cut)?;
        self.nav_edit(pick("Generate Navmesh from Objects", "Генерация навмеша по объектам"), &[cell], |ed, w, set| {
            Ok(openck_navgen::place(ed, w, set, cell, &mesh, Extras { soup: Some(&soup), beside: true, ..Default::default() })?)
        })
    }

    /// Move the cut-off pieces of the edited navmeshes into navmeshes of their own and bring the NAVI of the active plugin
    /// in line, if its navmeshes have changed since the last save. Returns how many navmeshes that has made.
    pub(crate) fn refresh_navi(&mut self) -> Result<usize> {
        let p = self.active;
        let Some(&first) = self.set.chain(NAVI).first() else { return Ok(0) };
        let plugin = &self.set.plugins[p].plugin;
        let known: BTreeSet<u32> = plugin.records().into_iter().filter(|r| r.sig().0 == *b"NAVM").map(|r| r.form_id().0).collect();
        let listed: BTreeSet<u32> = match rebuild::navi_of(plugin) {
            Some(r) => r.fields()?.iter().filter(|f| f.sig == NVMI).filter_map(|f| Some(u32::from_le_bytes(f.data.get(..4)?.try_into().ok()?))).collect(),
            None => BTreeSet::new(),
        };
        let own = self.set.plugins[p].masters.len() as u32;
        let changed = self.history.changed_since_save();
        let was = |id: &u32| changed.as_ref().is_none_or(|c| c.contains(&FormId(*id)));
        // Navmeshes of this plugin that are deleted.
        let gone: BTreeSet<u32> = listed.iter().copied().filter(|id| id >> 24 == own && !known.contains(id) && was(id)).collect();
        if gone.is_empty() && !known.iter().any(was) {
            return Ok(0);
        }
        let touched = changed.clone().unwrap_or_else(|| self.history.edited());
        let edited: BTreeSet<GlobalId> = known.iter().map(|id| FormId(*id)).filter(|id| touched.contains(id)).map(|id| self.set.to_global(p, id)).collect();
        // What nobody has touched stays as its author left it.
        let cut = |id: &GlobalId| self.set.record(p, *id).and_then(|r| geometry_of(r).ok()?).is_some_and(|mut g| !g.mark_reachable().is_empty());
        let cut: Vec<GlobalId> = edited.iter().copied().filter(cut).collect();
        self.build_world()?;
        self.placing(pick("Rebuild NAVI", "Пересборка NAVI"), |s| {
            let made = match cut[..] {
                [] => 0,
                _ => s.nav_edit("", &cut, |ed, _, _| cut.iter().try_fold(0, |n, id| Ok(n + ed.split(*id)?.len())))?.value,
            };
            if first != p {
                s.ensure_masters([first])?;
            }
            let mut navi = rebuild::rebuild_navi_after(&s.set, p, Default::default(), |id| edited.contains(&id))?;
            let mut fields = navi.fields()?;
            fields.retain(|f| f.sig != NVMI || f.data.get(..4).is_none_or(|b| !gone.contains(&u32::from_le_bytes(b.try_into().unwrap()))));
            let old = rebuild::navi_of(&s.set.plugins[p].plugin).map(|r| r.fields()).transpose()?;
            let same = |a: &[openck_esp::Field], b: &[openck_esp::Field]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.sig == b.sig && a.data == b.data);
            if old.is_some_and(|o| same(&o, &fields)) {
                return Ok(made);
            }
            navi.set_fields(fields);
            s.edit_refs(|_, history, plugin| {
                rebuild::apply(history, plugin, navi)?;
                Ok(Vec::new())
            })?;
            Ok(made)
        })
    }
}
