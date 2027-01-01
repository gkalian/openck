//! Editing the geometry of one navmesh: vertices, triangles, flags, transition indices.
//!
//! Triangle indices do not change during an edit. A deleted triangle becomes degenerate: all three vertices are the
//! same, with no edges or flags. In a master's navmesh it stays so, because transitions of other plugins refer to the
//! indices (the idea of CKPE `NavMeshPseudoDelete`; how the game takes it is not verified ⚠). From a navmesh of the
//! plugin itself it is then taken out as the CK does ([`Geometry::take_triangle`]).

use openck_lang::tr;
use std::collections::{BTreeMap, BTreeSet};

use crate::navmesh::nvnm::{EdgeLink, Geometry, Triangle, tri_flags};

#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum MeshError {
    #[error("{}", tr!("no vertex {_0}", "вершины {_0} нет"))]
    NoVertex(usize),
    #[error("{}", tr!("triangle {_0} does not exist or is deleted", "треугольника {_0} нет или он удалён"))]
    NoTriangle(usize),
    #[error("{}", tr!("a coordinate of a vertex is not a number", "координата вершины — не число"))]
    NotFinite,
    #[error("{}", tr!("the triangle has no area when seen from above", "у треугольника нет площади в плане"))]
    Flat,
    #[error("{}", tr!("triangle {_0} would turn over", "треугольник {_0} от этого перевернётся"))]
    Flipped(usize),
    #[error("{}", tr!("the edge is taken by triangle {_0}", "ребро занято треугольником {_0}"))]
    EdgeTaken(usize),
    #[error("{}", tr!("more vertices or triangles than NVNM holds", "вершин или треугольников больше, чем помещается в NVNM"))]
    TooMany,
    #[error("{}", tr!("edge {edge} of triangle {triangle} already has a neighbour or a link",
        "у ребра {edge} треугольника {triangle} уже есть сосед или переход"))]
    HasNeighbour { triangle: usize, edge: usize },
    #[error("{}", tr!("there is no triangle on the other side of the edge", "у ребра нет треугольника с другой стороны"))]
    NotShared,
    #[error("{}", tr!("the quadrilateral of the two triangles is not convex: the edge cannot be flipped",
        "четырёхугольник двух треугольников не выпуклый: перекинуть ребро нельзя"))]
    NotConvex,
    #[error("{}", tr!("these flag bits are set by the editor itself", "эти биты флагов ставит сам редактор"))]
    ReservedFlags,
}

type Result<T> = std::result::Result<T, MeshError>;

/// Triangle flags that can be changed by hand.
pub const EDITABLE_FLAGS: u16 = tri_flags::NO_LARGE_CREATURES
    | tri_flags::OVERLAPPING
    | tri_flags::PREFERRED
    | tri_flags::WATER;

/// Doubled area in plan: above zero means counter-clockwise winding (as everywhere in the data).
pub fn area2(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f64 {
    let d = |p: [f32; 3], k: usize| p[k] as f64 - a[k] as f64;
    d(b, 0) * d(c, 1) - d(b, 1) * d(c, 0)
}

impl Geometry {
    /// Flag 0x800 before writing, as in the CK (from the CK code, 2026-12-04): clear it on all triangles and set it on
    /// those
    /// reachable from triangle 0 through inner edges (a neighbour exists, the edge is not a transition). Returns the
    /// live
    /// triangles that cannot be reached: the CK moves such pieces into separate navmeshes. The CK does not touch a
    /// navmesh of
    /// one triangle; 680 of the 684 such in the data have the flag, so we set it. 99.3 % of the set's navmeshes are
    /// marked
    /// this way; for the rest, the CK skipped the marking (a navmesh with warnings).
    pub fn mark_reachable(&mut self) -> Vec<usize> {
        let n = self.triangles.len();
        if n == 1 {
            self.triangles[0].flags |= tri_flags::FOUND;
        }
        if n < 2 {
            return Vec::new();
        }
        for t in &mut self.triangles {
            t.flags &= !tri_flags::FOUND;
        }
        // Triangle 0 may be a deleted one in a master's navmesh.
        let Some(first) = self.triangles.iter().position(|t| !self.degenerate(t)) else { return Vec::new() };
        let mut stack = vec![first];
        while let Some(i) = stack.pop() {
            let t = self.triangles[i];
            if t.flags & tri_flags::FOUND != 0 || self.degenerate(&t) {
                continue;
            }
            self.triangles[i].flags |= tri_flags::FOUND;
            for e in 0..3 {
                if !t.is_link(e) && t.edges[e] >= 0 && (t.edges[e] as usize) < n {
                    stack.push(t.edges[e] as usize);
                }
            }
        }
        (0..n)
            .filter(|&i| self.triangles[i].flags & tri_flags::FOUND == 0 && !self.degenerate(&self.triangles[i]))
            .collect()
    }

    /// The triangles reached from `t` through inner edges, `t` first: depth first, the edges of each in turn. In this
    /// order the CK lists a piece that it moves into a navmesh of its own (samples 2027-01-01).
    pub fn piece(&self, t: usize) -> Vec<usize> {
        let mut seen = BTreeSet::from([t]);
        let (mut out, mut stack) = (vec![t], vec![(t, 0)]);
        while let Some((t, e)) = stack.pop() {
            if e == 3 {
                continue;
            }
            stack.push((t, e + 1));
            let x = &self.triangles[t];
            if let Some(n) = usize::try_from(x.edges[e]).ok().filter(|n| !x.is_link(e) && *n < self.triangles.len())
                && seen.insert(n)
            {
                out.push(n);
                stack.push((n, 0));
            }
        }
        out
    }

    /// The triangle, if it exists and is not deleted.
    pub fn live(&self, t: usize) -> Result<&Triangle> {
        self.triangles
            .get(t)
            .filter(|x| !self.degenerate(x))
            .ok_or(MeshError::NoTriangle(t))
    }

    fn vertex(&self, v: usize) -> Result<[f32; 3]> {
        self.vertices.get(v).copied().ok_or(MeshError::NoVertex(v))
    }

    /// The ends of edge `e` of triangle `t`.
    pub fn edge_points(&self, t: usize, e: usize) -> Result<[[f32; 3]; 2]> {
        let v = self.live(t)?.vertices;
        Ok([
            self.vertex(v[e % 3] as usize)?,
            self.vertex(v[(e + 1) % 3] as usize)?,
        ])
    }

    /// The edge is connected to nothing.
    pub fn is_free(&self, t: usize, e: usize) -> bool {
        self.live(t)
            .is_ok_and(|x| !x.is_link(e) && x.edges[e] == -1)
    }

    pub fn add_vertex(&mut self, pos: [f32; 3]) -> Result<u16> {
        if pos.iter().any(|v| !v.is_finite()) {
            return Err(MeshError::NotFinite);
        }
        let i = u16::try_from(self.vertices.len()).map_err(|_| MeshError::TooMany)?;
        self.vertices.push(pos);
        Ok(i)
    }

    /// Triangles at a vertex.
    pub fn around(&self, v: usize) -> Vec<usize> {
        (0..self.triangles.len())
            .filter(|t| {
                self.live(*t)
                    .is_ok_and(|x| x.vertices.contains(&(v as u16)))
            })
            .collect()
    }

    /// Move a vertex. A triangle that would flip or collapse because of it is an error.
    pub fn move_vertex(&mut self, v: usize, pos: [f32; 3]) -> Result<Vec<usize>> {
        self.move_vertices(&[(v, pos)])
    }

    /// Move several vertices at once: triangles are checked where all of them have come. A triangle that was flipped
    /// before is no obstacle.
    pub fn move_vertices(&mut self, moves: &[(usize, [f32; 3])]) -> Result<Vec<usize>> {
        for (v, pos) in moves {
            self.vertex(*v)?;
            if pos.iter().any(|x| !x.is_finite()) {
                return Err(MeshError::NotFinite);
            }
        }
        let moved: BTreeSet<usize> = moves.iter().map(|m| m.0).collect();
        let touched: Vec<usize> = (0..self.triangles.len())
            .filter(|t| self.live(*t).is_ok_and(|x| x.vertices.iter().any(|v| moved.contains(&usize::from(*v)))))
            .collect();
        let good: Vec<usize> = touched.iter().copied().filter(|t| self.area_of(*t) > 0.0).collect();
        let old: Vec<(usize, [f32; 3])> = moves.iter().map(|m| (m.0, self.vertices[m.0])).collect();
        for (v, pos) in moves {
            self.vertices[*v] = *pos;
        }
        if let Some(t) = good.into_iter().find(|t| self.area_of(*t) <= 0.0) {
            // Backwards: a vertex may be named twice.
            for (v, pos) in old.into_iter().rev() {
                self.vertices[v] = pos;
            }
            return Err(MeshError::Flipped(t));
        }
        Ok(touched)
    }

    fn area_of(&self, t: usize) -> f64 {
        let [a, b, c] = self.triangles[t].vertices.map(|i| self.vertices.get(usize::from(i)).copied().unwrap_or([0.0; 3]));
        area2(a, b, c)
    }

    /// Live triangles two of whose vertices are among `list`: merging those vertices removes them.
    pub fn between(&self, list: &[usize]) -> Vec<usize> {
        let has = |x: &Triangle| x.vertices.iter().filter(|v| list.contains(&usize::from(**v))).count() > 1;
        (0..self.triangles.len()).filter(|t| self.live(*t).is_ok_and(has)).collect()
    }

    /// Join the vertices `gone` to `keep`, which stays in its place, as in the CK. Triangles between them are removed
    /// (their transitions must be removed beforehand), the free edges that have met become neighbours. Returns the
    /// triangles that have changed.
    pub fn merge(&mut self, keep: usize, gone: &[usize]) -> Result<Vec<usize>> {
        let mut all = gone.to_vec();
        all.push(keep);
        for v in &all {
            self.vertex(*v)?;
        }
        let mut g = self.clone();
        for t in g.between(&all) {
            g.remove_triangle(t)?;
        }
        let touched: Vec<usize> = (0..g.triangles.len())
            .filter(|t| g.live(*t).is_ok_and(|x| x.vertices.iter().any(|v| gone.contains(&usize::from(*v)))))
            .collect();
        let good: Vec<usize> = touched.iter().copied().filter(|t| g.area_of(*t) > 0.0).collect();
        for x in &mut g.triangles {
            for v in x.vertices.iter_mut().filter(|v| gone.contains(&usize::from(**v))) {
                *v = keep as u16;
            }
        }
        if let Some(t) = good.into_iter().find(|t| g.area_of(*t) <= 0.0) {
            return Err(MeshError::Flipped(t));
        }
        g.sew(keep)?;
        *self = g;
        Ok(touched)
    }

    /// Connect the free edges at vertex `v` that lie on each other; two triangles on one side of an edge are an error.
    fn sew(&mut self, v: usize) -> Result<()> {
        let mut edges: BTreeMap<(u16, u16), (usize, usize)> = BTreeMap::new();
        for t in self.around(v) {
            let x = self.triangles[t].vertices;
            for e in 0..3 {
                if let Some((other, _)) = edges.insert((x[e], x[(e + 1) % 3]), (t, e)) {
                    return Err(MeshError::EdgeTaken(other));
                }
            }
        }
        for (&(a, b), &(t, e)) in &edges {
            let Some(&(u, k)) = edges.get(&(b, a)).filter(|_| a < b) else { continue };
            match (self.is_free(t, e), self.is_free(u, k)) {
                (true, true) => {
                    self.triangles[t].edges[e] = u as i16;
                    self.triangles[u].edges[k] = t as i16;
                }
                (true, false) => return Err(MeshError::HasNeighbour { triangle: u, edge: k }),
                (false, true) => return Err(MeshError::HasNeighbour { triangle: t, edge: e }),
                // Neighbours before the merge; a transition here is a mistake of the data and stays.
                (false, false) => {}
            }
        }
        Ok(())
    }

    /// The triangle and its edge on the other side of an inner edge.
    pub fn across(&self, t: usize, e: usize) -> Option<(usize, usize)> {
        let x = self.live(t).ok().filter(|x| !x.is_link(e))?;
        let n = usize::try_from(x.edges[e]).ok()?;
        let y = self.live(n).ok()?;
        let k = (0..3).find(|k| !y.is_link(*k) && y.edges[*k] as i32 == t as i32)?;
        Some((n, k))
    }

    /// Turn the shared edge of two triangles into the other diagonal of their quadrangle: (a, b, c) and (b, a, d)
    /// become (a, d, c) and (d, b, c). The numbers stay; a flag stays if both had it (the CK keeps the preferred path
    /// this way); cover goes away. Transitions of the four outer edges must be removed beforehand. Returns the other
    /// triangle; the new shared edge is edge 1 of `t`.
    pub fn swap_edge(&mut self, t: usize, e: usize) -> Result<usize> {
        let x = *self.live(t)?;
        let Some((n, k)) = self.across(t, e) else { return Err(MeshError::NotShared) };
        let y = self.triangles[n];
        for (tri, x) in [(t, &x), (n, &y)] {
            if let Some(edge) = (0..3).find(|e| x.is_link(*e)) {
                return Err(MeshError::HasNeighbour { triangle: tri, edge });
            }
        }
        let (a, b, c) = (x.vertices[e], x.vertices[(e + 1) % 3], x.vertices[(e + 2) % 3]);
        let d = y.vertices[(k + 2) % 3];
        let p = |v: u16| self.vertex(usize::from(v));
        let (pa, pb, pc, pd) = (p(a)?, p(b)?, p(c)?, p(d)?);
        if area2(pa, pd, pc) <= 0.0 || area2(pd, pb, pc) <= 0.0 {
            return Err(MeshError::NotConvex);
        }
        // Outer neighbours: b→c and c→a of the first, a→d and d→b of the second.
        let [bc, ca] = [1, 2].map(|i| x.edges[(e + i) % 3]);
        let [ad, db] = [1, 2].map(|i| y.edges[(k + i) % 3]);
        let auto = !(EDITABLE_FLAGS | tri_flags::EDGE_LINK[0] | tri_flags::EDGE_LINK[1] | tri_flags::EDGE_LINK[2]);
        let both = x.flags & y.flags & EDITABLE_FLAGS;
        self.triangles[t] = Triangle { vertices: [a, d, c], edges: [ad, n as i16, ca], flags: x.flags & auto | both, cover: 0 };
        self.triangles[n] = Triangle { vertices: [d, b, c], edges: [db, bc, t as i16], flags: y.flags & auto | both, cover: 0 };
        for (outer, from, to) in [(ad, n, t), (bc, t, n)] {
            if let Some(o) = usize::try_from(outer).ok().and_then(|o| self.triangles.get_mut(o)) {
                for i in 0..3 {
                    if !o.is_link(i) && o.edges[i] as i32 == from as i32 {
                        o.edges[i] = to as i16;
                    }
                }
            }
        }
        self.cover_triangles.retain(|c| usize::from(*c) != t && usize::from(*c) != n);
        Ok(n)
    }

    /// Turn the numbering of a triangle's corners by `n`: edge `n` becomes edge 0. Only edges 0 and 1 have a place for
    /// cover; the old cover goes away.
    pub fn rotate(&mut self, t: usize, n: usize) -> Result<()> {
        let mut x = *self.live(t)?;
        let links = [0, 1, 2].map(|e| x.is_link((e + n) % 3));
        x.vertices.rotate_left(n % 3);
        x.edges.rotate_left(n % 3);
        for (bit, on) in tri_flags::EDGE_LINK.into_iter().zip(links) {
            x.flags = if on { x.flags | bit } else { x.flags & !bit };
        }
        x.cover = 0;
        self.triangles[t] = x;
        self.cover_triangles.retain(|c| usize::from(*c) != t);
        Ok(())
    }

    /// Vertices no live triangle has.
    pub fn loose(&self) -> BTreeSet<u16> {
        let used: BTreeSet<u16> = self.triangles.iter().filter(|t| !self.degenerate(t)).flat_map(|t| t.vertices).collect();
        (0..self.vertices.len()).map(|v| v as u16).filter(|v| !used.contains(v)).collect()
    }

    /// Take away vertices no live triangle has, as the CK does (samples 2027-01-01): from the last one, each time the
    /// last vertex of the navmesh comes to the free place. Nothing outside the navmesh refers to them. Returns the new
    /// number of each vertex.
    pub fn drop_vertices(&mut self, gone: &BTreeSet<u16>) -> Vec<Option<u16>> {
        let mut map = vec![None; self.vertices.len()];
        let mut old: Vec<usize> = (0..map.len()).collect();
        for v in self.loose().into_iter().rev().filter(|v| gone.contains(v)) {
            self.vertices.swap_remove(usize::from(v));
            old.swap_remove(usize::from(v));
        }
        for (new, old) in old.into_iter().enumerate() {
            map[old] = Some(new as u16);
        }
        for t in &mut self.triangles {
            // A deleted triangle keeps some vertex: any will do.
            t.vertices = t.vertices.map(|v| map.get(usize::from(v)).map_or(v, |n| n.unwrap_or(0)));
        }
        map
    }

    /// A new triangle. Clockwise winding is flipped, edges are connected to neighbours.
    /// Flag 0x800 is set on writing ([`Geometry::mark_reachable`]).
    pub fn add_triangle(&mut self, v: [u16; 3]) -> Result<usize> {
        let p = [
            self.vertex(v[0] as usize)?,
            self.vertex(v[1] as usize)?,
            self.vertex(v[2] as usize)?,
        ];
        let a = area2(p[0], p[1], p[2]);
        if a == 0.0 {
            return Err(MeshError::Flat);
        }
        let v = if a > 0.0 { v } else { [v[0], v[2], v[1]] };
        let n = i16::try_from(self.triangles.len()).map_err(|_| MeshError::TooMany)?;
        let mut edges = [-1i16; 3];
        let mut back = Vec::new();
        for e in 0..3 {
            let (x, y) = (v[e], v[(e + 1) % 3]);
            for (t, tri) in self.triangles.iter().enumerate() {
                if self.degenerate(tri) {
                    continue;
                }
                for k in 0..3 {
                    let (s, d) = (tri.vertices[k], tri.vertices[(k + 1) % 3]);
                    // The same direction: there is already a triangle on this side of the edge.
                    if (s, d) == (x, y) {
                        return Err(MeshError::EdgeTaken(t));
                    }
                    if (s, d) == (y, x) {
                        if tri.is_link(k) || tri.edges[k] != -1 {
                            return Err(MeshError::HasNeighbour {
                                triangle: t,
                                edge: k,
                            });
                        }
                        edges[e] = t as i16;
                        back.push((t, k));
                    }
                }
            }
        }
        for (t, k) in back {
            self.triangles[t].edges[k] = n;
        }
        self.triangles.push(Triangle {
            vertices: v,
            edges,
            flags: 0,
            cover: 0,
        });
        Ok(n as usize)
    }

    /// Delete a triangle (by degenerating it): neighbours lose the edge, doors and cover go away. Transitions must be
    /// removed beforehand: [`crate::navmesh::edit::Editor`] does that, it also edits the other end.
    pub fn remove_triangle(&mut self, t: usize) -> Result<()> {
        let tri = *self.live(t)?;
        if let Some(edge) = (0..3).find(|e| tri.is_link(*e)) {
            return Err(MeshError::HasNeighbour { triangle: t, edge });
        }
        for x in self.triangles.iter_mut() {
            for k in 0..3 {
                if !x.is_link(k) && x.edges[k] as i32 == t as i32 {
                    x.edges[k] = -1;
                }
            }
        }
        self.triangles[t] = Triangle {
            vertices: [tri.vertices[0]; 3],
            edges: [-1; 3],
            flags: 0,
            cover: 0,
        };
        self.doors.retain(|d| d.triangle as i32 != t as i32);
        self.cover_triangles.retain(|c| *c as usize != t);
        Ok(())
    }

    /// Take a deleted triangle out as the CK does (sample 2027-01-01): the last one moves to its place, and its index is
    /// corrected in the edges, doors and cover of this navmesh. Returns the old index of the moved triangle. Transitions
    /// that lead to it are for the caller.
    pub fn take_triangle(&mut self, t: usize) -> Option<usize> {
        if !self.triangles.get(t).is_some_and(|x| self.degenerate(x)) {
            return None;
        }
        self.triangles.swap_remove(t);
        let last = self.triangles.len();
        if last == t {
            return None;
        }
        for x in &mut self.triangles {
            for k in 0..3 {
                if !x.is_link(k) && usize::try_from(x.edges[k]) == Ok(last) {
                    x.edges[k] = t as i16;
                }
            }
        }
        for d in self.doors.iter_mut().filter(|d| usize::try_from(d.triangle) == Ok(last)) {
            d.triangle = t as i16;
        }
        if let Some(i) = self.cover_triangles.iter().position(|c| usize::from(*c) == last) {
            self.cover_triangles[i] = t as u16;
            self.cover_triangles.sort_unstable();
        }
        Some(last)
    }

    /// Put each deleted triangle at a vertex of its own. Two at one vertex the CK takes for joined triangles with opposite
    /// normals and fills its log with every pair of them on saving (2027-01-01: hundreds of megabytes).
    pub fn spread_deleted(&mut self) {
        let gone: Vec<usize> = (0..self.triangles.len()).filter(|t| self.degenerate(&self.triangles[*t])).collect();
        let mut taken = BTreeSet::new();
        let crowd: Vec<usize> = gone.into_iter().filter(|t| !taken.insert(self.triangles[*t].vertices[0])).collect();
        let mut free = (0..self.vertices.len() as u16).filter(|v| !taken.contains(v)).collect::<Vec<_>>().into_iter();
        for t in crowd {
            let v = match free.next() {
                Some(v) => v,
                None => {
                    let p = self.vertices[usize::from(self.triangles[t].vertices[0])];
                    let Ok(v) = self.add_vertex(p) else { return };
                    v
                }
            };
            self.triangles[t].vertices = [v; 3];
        }
    }

    /// Set or clear triangle flags ([`EDITABLE_FLAGS`]).
    pub fn set_flags(&mut self, t: usize, mask: u16, on: bool) -> Result<()> {
        if mask & !EDITABLE_FLAGS != 0 {
            return Err(MeshError::ReservedFlags);
        }
        self.live(t)?;
        let f = &mut self.triangles[t].flags;
        *f = if on { *f | mask } else { *f & !mask };
        Ok(())
    }

    /// An edge's transition.
    pub fn link_of(&self, t: usize, e: usize) -> Option<EdgeLink> {
        let x = self.triangles.get(t)?;
        (x.is_link(e) && x.edges[e] >= 0)
            .then(|| self.edge_links.get(x.edges[e] as usize).copied())
            .flatten()
    }

    /// Attach a transition to a free edge.
    pub fn set_link(&mut self, t: usize, e: usize, link: EdgeLink) -> Result<()> {
        self.live(t)?;
        if !self.is_free(t, e) {
            return Err(MeshError::HasNeighbour {
                triangle: t,
                edge: e,
            });
        }
        let n = i16::try_from(self.edge_links.len()).map_err(|_| MeshError::TooMany)?;
        self.edge_links.push(link);
        self.triangles[t].edges[e] = n;
        self.triangles[t].flags |= tri_flags::EDGE_LINK[e];
        Ok(())
    }

    /// Remove a transition from an edge. As in the CK: the last transition takes the removed one's place, the other
    /// indices
    /// stay the same (sample 2026-12-05: the neighbours of deleted navmeshes matched byte for byte).
    pub fn clear_link(&mut self, t: usize, e: usize) -> Option<EdgeLink> {
        let link = self.link_of(t, e)?;
        let n = self.triangles[t].edges[e];
        self.triangles[t].edges[e] = -1;
        self.triangles[t].flags &= !tri_flags::EDGE_LINK[e];
        let last = (self.edge_links.len() - 1) as i16;
        self.edge_links.swap_remove(n as usize);
        if n != last {
            for x in self.triangles.iter_mut() {
                for k in 0..3 {
                    if x.is_link(k) && x.edges[k] == last {
                        x.edges[k] = n;
                    }
                }
            }
        }
        Some(link)
    }
}
