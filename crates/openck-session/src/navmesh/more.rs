//! What the menu NavMesh does with whole cells (docs/ck/navmesh-edit.md).

use std::collections::{BTreeSet, HashMap};

use openck_lang::{pick, tr};
use openck_world::CellKind;

use super::*;

/// The record flag AutoGen.
const AUTO_GEN: u32 = 0x0400_0000;
/// The bit of the cover field that Find Cover Edges sets ⚠.
const COMPUTED: u16 = 0x4000;
const HEIGHT: u16 = 0xF;

/// The cover of an edge: the height in 16 units and the open sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgeCover {
    pub height: u8,
    pub left: bool,
    pub right: bool,
}

impl Session {
    /// The cells of a world, or the interiors, that have a navmesh; `own`: with one the active plugin has a version of.
    pub fn nav_cells(&mut self, world: Option<GlobalId>, own: bool) -> Result<Vec<GlobalId>> {
        self.build_world()?;
        let (w, p) = (self.world.as_ref().unwrap(), self.active);
        let mut cells: Vec<GlobalId> = w.cells.values().filter(|c| !c.deleted && c.kind.world() == world && !matches!(c.kind, CellKind::Persistent { .. })).map(|c| c.id).collect();
        cells.retain(|c| self.navmeshes_of(*c).iter().any(|n| !own || self.set.record(p, *n).is_some()));
        cells.sort_unstable();
        Ok(cells)
    }

    /// The exterior cells of a world that have a landscape and no navmesh.
    pub fn nav_bare_cells(&mut self, world: GlobalId) -> Result<Vec<GlobalId>> {
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let mut cells: Vec<GlobalId> = w.cells.values().filter(|c| !c.deleted && matches!(c.kind, CellKind::Exterior { world: x, .. } if x == world)).map(|c| c.id).collect();
        cells.retain(|c| w.land_of(*c).is_some() && self.navmeshes_of(*c).is_empty());
        cells.sort_unstable();
        Ok(cells)
    }

    /// How many portals finalizing a cell would make and remove; the plugin is not changed.
    pub fn nav_unfinished(&mut self, cell: GlobalId) -> Result<(usize, usize)> {
        self.build_world()?;
        let list = self.navmeshes_of(cell);
        let (ready, _) = self.nav_try(|ed, _, _| {
            let mut out = (0, 0);
            for n in &list {
                ed.touch_changed(*n)?;
                let f = ed.finalize(*n)?;
                out = (out.0 + f.linked, out.1 + f.unlinked);
            }
            Ok(out)
        })?;
        Ok(ready.value)
    }

    /// Take the cover off the navmeshes of a cell; `computed`: only what Find Cover Edges has put.
    pub fn nav_clear_cover(&mut self, cell: GlobalId, computed: bool) -> Result<NavDone<usize>> {
        self.build_world()?;
        let list = self.navmeshes_of(cell);
        if list.is_empty() {
            return other(pick("there is no navmesh in the cell", "в ячейке нет навмеша"));
        }
        self.nav_edit(pick("Clear Navmesh Cover", "Очистка укрытий навмеша"), &list, |ed, _, _| {
            let mut n = 0;
            for id in &list {
                let old: Vec<u16> = ed.geometry(*id)?.triangles.iter().map(|t| t.cover).collect();
                let new: Vec<u16> = old.iter().map(|c| if computed && c & COMPUTED == 0 { *c } else { 0 }).collect();
                if old != new {
                    n += old.iter().zip(&new).filter(|(a, b)| a != b && **a & 0xFFF != 0).count();
                    ed.set_cover(*id, &new)?;
                }
            }
            Ok(n)
        })
    }

    /// Remove the navmeshes of a cell; `auto`: only the generated ones. A master's navmesh cannot be removed.
    pub fn nav_remove(&mut self, cell: GlobalId, auto: bool) -> Result<NavDone<()>> {
        self.build_world()?;
        let all: Vec<(GlobalId, usize)> = self.scene_navmeshes(cell).iter().filter(|m| !auto || self.is_auto(m.form)).flat_map(|m| (0..m.triangles.len()).filter(|t| m.triangles[*t].live).map(|t| (m.form, t)).collect::<Vec<_>>()).collect();
        if all.is_empty() {
            return other(pick("there is no navmesh in the cell", "в ячейке нет навмеша"));
        }
        self.nav_delete(&all, &[])
    }

    /// A pass of «Advanced NavMesh Generation» over the navmeshes of a cell: each is made anew in its place. The flags
    /// set by hand and the cover are lost. A master's navmesh cannot be made anew.
    pub fn nav_refine(&mut self, cell: GlobalId, pass: openck_navgen::refine::Pass, value: f32) -> Result<NavDone<(usize, usize)>> {
        self.build_world()?;
        let list = self.navmeshes_of(cell);
        if list.is_empty() {
            return other(pick("there is no navmesh in the cell", "в ячейке нет навмеша"));
        }
        let world = self.world.as_ref().unwrap();
        let corner = match world.cells.get(&cell).map(|c| c.kind) {
            Some(openck_world::CellKind::Exterior { x, y, .. }) => Some([x as f32 * 4096.0, y as f32 * 4096.0]),
            _ => None,
        };
        let auto: Vec<bool> = list.iter().map(|n| self.is_auto(*n)).collect();
        let col = openck_world::collision::Collider::new(&self.set, &self.fs, self.world.as_ref().unwrap());
        let (soup, ..) = openck_navgen::cell(&col, self.world.as_ref().unwrap(), &self.set, cell)?;
        drop(col);
        self.nav_edit(pick("Pass over the Navmesh", "Проход по навмешу"), &list, |ed, w, set| {
            let mut count = (0, 0);
            for (n, auto) in list.iter().zip(&auto) {
                let g = ed.geometry(*n)?;
                let live: Vec<usize> = (0..g.triangles.len()).filter(|t| !g.degenerate(&g.triangles[*t])).collect();
                let corners: Vec<[[f32; 3]; 3]> = live.iter().map(|t| g.triangles[*t].vertices.map(|v| g.vertices[usize::from(v)])).collect();
                let loose = g.loose();
                let mesh = openck_navgen::refine(&corners, corner, pass, value)?;
                count = (count.0 + live.len(), count.1 + mesh.triangles.len());
                for t in live {
                    ed.remove_triangle(*n, t)?;
                }
                ed.drop_loose(*n, &loose)?;
                if mesh.triangles.is_empty() {
                    continue;
                }
                let b = openck_navgen::place(ed, w, set, cell, &mesh, openck_navgen::Extras { soup: Some(&soup), beside: true, ..Default::default() })?;
                if *auto {
                    ed.set_auto(b.navmesh, true)?;
                }
            }
            Ok(count)
        })
    }

    /// Move triangles of one navmesh into a new one of the same cell; the flags and the cover go with them, the doors are
    /// joined again by finalizing.
    pub fn nav_separate(&mut self, triangles: &[(GlobalId, usize)]) -> Result<NavDone<GlobalId>> {
        self.build_world()?;
        let from: BTreeSet<GlobalId> = triangles.iter().map(|t| t.0).collect();
        let [from] = from.into_iter().collect::<Vec<_>>()[..] else { return other(pick("select triangles of one navmesh",
            "выделите треугольники одного навмеша")) };
        let Some(cell) = self.world.as_ref().unwrap().navmeshes.get(&from).map(|n| n.cell) else { return other(tr!("no navmesh {from}",
            "навмеша {from} нет")) };
        let chosen: BTreeSet<usize> = triangles.iter().map(|t| t.1).collect();
        self.nav_edit(pick("Separate Navmesh", "Отдельный навмеш"), &[from], |ed, _, _| {
            let g = ed.geometry(from)?.clone();
            if (0..g.triangles.len()).all(|t| chosen.contains(&t) || g.degenerate(&g.triangles[t])) {
                return other(pick("the whole navmesh is selected: there is nothing to separate",
                    "выделен весь навмеш: отделять нечего"));
            }
            let new = ed.create(cell)?;
            let mut at: HashMap<u16, u16> = HashMap::new();
            let mut cover = Vec::new();
            for t in &chosen {
                let x = *g.live(*t).map_err(navmesh::Error::from)?;
                let mut v = [0; 3];
                for (to, from) in v.iter_mut().zip(x.vertices) {
                    *to = match at.get(&from) {
                        Some(k) => *k,
                        None => {
                            let k = ed.add_vertex(new, g.vertices[usize::from(from)])?;
                            at.insert(from, k);
                            k
                        }
                    };
                }
                let n = ed.add_triangle(new, v)?;
                for f in [tri_flags::NO_LARGE_CREATURES, tri_flags::PREFERRED, tri_flags::WATER] {
                    if x.flags & f != 0 {
                        ed.set_flags(new, n, f, true)?;
                    }
                }
                cover.push(x.cover);
            }
            if cover.iter().any(|c| *c != 0) {
                ed.set_cover(new, &cover)?;
            }
            let loose = g.loose();
            for t in &chosen {
                ed.remove_triangle(from, *t)?;
            }
            ed.drop_loose(from, &loose)?;
            Ok(new)
        })
    }

    /// Set or clear the flag AutoGen of the navmeshes of a cell. Returns how many have changed.
    pub fn nav_auto(&mut self, cell: GlobalId, on: bool) -> Result<usize> {
        self.build_world()?;
        let p = self.active;
        let list: Vec<GlobalId> = self.navmeshes_of(cell).into_iter().filter(|n| self.is_auto(*n) != on).collect();
        if list.is_empty() {
            return Ok(0);
        }
        self.placing(pick("Navmesh Auto-Generation Flag", "Флаг автогенерации навмеша"), |s| {
            for n in &list {
                s.ensure_override(*n)?;
            }
            let new: Vec<_> = list
                .iter()
                .map(|n| {
                    let mut r = s.set.record(p, *n).unwrap().clone();
                    r.header.flags.set(AUTO_GEN, on);
                    r
                })
                .collect();
            s.edit_refs(|_, history, plugin| {
                for r in new {
                    history.replace(plugin, r.header.form_id, r)?;
                }
                Ok(Vec::new())
            })?;
            for n in &list {
                let part = CellPart { id: *n, plugin: p, cell, deleted: false };
                s.world.as_mut().unwrap().put_navmesh(part);
            }
            Ok(list.len())
        })
    }

    pub fn is_auto(&self, nav: GlobalId) -> bool {
        self.shown(nav).is_some_and(|(_, r)| r.header.flags.has(AUTO_GEN))
    }

    /// Remove the pieces of the generated navmeshes of a cell that nothing leads to: no portal, no jump, no door. The
    /// largest piece stays. Returns the number of triangles.
    pub fn nav_islands(&mut self, cell: GlobalId) -> Result<NavDone<usize>> {
        self.build_world()?;
        let mut gone: Vec<(GlobalId, usize)> = Vec::new();
        for m in self.scene_navmeshes(cell).iter().filter(|m| self.is_auto(m.form)) {
            let mut seen = vec![false; m.triangles.len()];
            let mut parts: Vec<(Vec<usize>, bool)> = Vec::new();
            for t in 0..m.triangles.len() {
                if seen[t] || !m.triangles[t].live {
                    continue;
                }
                seen[t] = true;
                let (mut part, mut i, mut leads) = (vec![t], 0, false);
                while let Some(&t) = part.get(i) {
                    i += 1;
                    leads |= m.triangles[t].door();
                    for e in m.triangles[t].edges {
                        match e {
                            NavEdge::Inner(k) if m.triangles.get(k).is_some_and(|x| x.live) && !seen[k] => {
                                seen[k] = true;
                                part.push(k);
                            }
                            NavEdge::Portal | NavEdge::Ledge { .. } => leads = true,
                            _ => {}
                        }
                    }
                }
                parts.push((part, leads));
            }
            let largest = parts.iter().map(|p| p.0.len()).max().unwrap_or(0);
            let keep = parts.iter().position(|p| p.0.len() == largest);
            for (i, (part, leads)) in parts.into_iter().enumerate() {
                if !leads && Some(i) != keep {
                    gone.extend(part.into_iter().map(|t| (m.form, t)));
                }
            }
        }
        if gone.is_empty() {
            return Ok(NavDone { value: 0, unreached: 0 });
        }
        let done = self.nav_delete(&gone, &[])?;
        Ok(NavDone { value: gone.len(), unreached: done.unreached })
    }

    /// The cover of edge `e`, if there is any. The third edge of a triangle has no place for it.
    pub fn nav_cover_of(&self, nav: GlobalId, t: usize, e: usize) -> Option<EdgeCover> {
        let c = geometry_of(self.shown(nav)?.1).ok()??.triangles.get(t)?.cover;
        let c = if e < 2 { c >> (6 * e) } else { return None };
        (c & HEIGHT != 0).then_some(EdgeCover { height: (c & HEIGHT) as u8, left: c & 0x10 != 0, right: c & 0x20 != 0 })
    }

    /// Put cover on a free edge, or take it off. For the third edge the triangle is turned, so the edge may get another
    /// number, which is returned.
    pub fn nav_set_cover(&mut self, nav: GlobalId, t: usize, e: usize, cover: Option<EdgeCover>) -> Result<NavDone<usize>> {
        self.nav_edit(pick("Cover on an Edge", "Укрытие на ребре"), &[nav], |ed, _, _| {
            let g = ed.geometry(nav)?;
            let x = *g.live(t).map_err(navmesh::Error::from)?;
            if !g.is_free(t, e) {
                return other(pick("cover is set only on a free edge", "укрытие ставится только на свободное ребро"));
            }
            let mut e = e;
            if e == 2 {
                if cover.is_none() {
                    return Ok(e);
                }
                if x.cover & HEIGHT != 0 && (x.cover >> 6) & HEIGHT != 0 {
                    return other(pick("the triangle already has two covers, there is no place for a third",
                        "у треугольника уже два укрытия, третьему места нет"));
                }
                if x.cover & 0xFFF != 0 {
                    // One of the two moves with the turn, and the free place must become this edge's.
                    let second = (x.cover >> 6) & 0x3F;
                    let first = x.cover & 0x3F;
                    // After a turn by 2 the third edge is the second, the first — the third; by 1: 2 → 1 and 1 → 0.
                    let (n, keep) = if first == 0 { (1, second) } else { (2, first) };
                    ed.rotate(nav, t, n)?;
                    let mut all: Vec<u16> = ed.geometry(nav)?.triangles.iter().map(|t| t.cover).collect();
                    // By 1: edge 1 → 0, edge 2 → 1. By 2: edge 2 → 0, edge 0 → 1.
                    all[t] = if n == 1 { keep } else { keep << 6 };
                    e = if n == 1 { 1 } else { 0 };
                    ed.set_cover(nav, &all)?;
                } else {
                    ed.rotate(nav, t, 2)?;
                    e = 0;
                }
            }
            let mut all: Vec<u16> = ed.geometry(nav)?.triangles.iter().map(|t| t.cover).collect();
            let bits = cover.map_or(0, |c| u16::from(c.height) & HEIGHT | u16::from(c.left) << 4 | u16::from(c.right) << 5);
            all[t] = all[t] & !(0x3F << (6 * e)) & !COMPUTED | bits << (6 * e);
            ed.set_cover(nav, &all)?;
            Ok(e)
        })
    }
}
