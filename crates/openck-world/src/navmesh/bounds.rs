//! The NVMI island: a simplified hull of the navmesh, as the CK builds it on save (docs/formats/navmesh.md#остров). The
//! rules
//! are from the CK code, the implementation is our own (ADR-0014).

use crate::navmesh::navi::Island;

/// Edges and vertices closer than this in height count as obstructing.
const CLEARANCE: f32 = 180.0;
/// The check segment is shortened at both ends.
const SHORTEN: f32 = 0.1;
/// The area may decrease by at most this much.
const LOSS: f32 = 1.0;
/// Height margin of a cell's navmesh bounds when checking overlap.
const REACH: f32 = 180.0;

type V = [f32; 3];

struct Mesh {
    pos: Vec<V>,
    /// Live vertices in order.
    order: Vec<usize>,
    /// Triangles (the index is permanent); `None` means removed.
    tris: Vec<Option<[usize; 3]>>,
    /// Live triangles in order. Removal everywhere moves the last one into the removed one's place, as in the CK.
    list: Vec<usize>,
    /// A vertex's triangles, in order of addition.
    fans: Vec<Vec<usize>>,
    /// Bounds in plan.
    lo: [f32; 2],
    hi: [f32; 2],
}

fn area(a: V, b: V, c: V) -> f32 {
    (((c[1] - a[1]) * (b[0] - a[0])) - ((b[1] - a[1]) * (c[0] - a[0]))).abs() * 0.5
}

/// A triangle's (unit) normal.
fn normal(a: V, b: V, c: V) -> V {
    let (u, w) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let n = [w[2] * u[1] - w[1] * u[2], w[0] * u[2] - w[2] * u[0], w[1] * u[0] - w[0] * u[1]];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l > 1e-6 { n.map(|x| x / l) } else { [0.0; 3] }
}

/// A point's height above a triangle at its projection, if the projection is inside.
fn above(a: V, b: V, c: V, p: V) -> Option<f32> {
    let d = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if d == 0.0 {
        return None;
    }
    let k = 1.0 / d;
    let u = ((b[0] - p[0]) * (c[1] - p[1]) - (b[1] - p[1]) * (c[0] - p[0])) * k;
    let v = ((a[1] - p[1]) * (c[0] - p[0]) - (a[0] - p[0]) * (c[1] - p[1])) * k;
    let w = ((a[0] - p[0]) * (b[1] - p[1]) - (a[1] - p[1]) * (b[0] - p[0])) * k;
    (u >= 0.0 && v >= 0.0 && w >= 0.0).then(|| u * a[2] + v * b[2] + w * c[2] - p[2])
}

/// Intersection of segments in plan: the point on the first one.
fn cross(a: V, b: V, c: V, d: V) -> Option<V> {
    let s1 = (a[0] - d[0]) * (b[1] - d[1]) - (a[1] - d[1]) * (b[0] - d[0]);
    let s2 = (a[0] - c[0]) * (b[1] - c[1]) - (a[1] - c[1]) * (b[0] - c[0]);
    if s1 * s2 > 0.0 {
        return None;
    }
    let s3 = (c[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (c[1] - a[1]);
    let s4 = s3 + s2 - s1;
    if s4 * s3 >= 0.0 {
        return None;
    }
    let t = s3 / (s3 - s4);
    Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t])
}

impl Mesh {
    fn tri(&self, t: usize) -> [usize; 3] {
        self.tris[t].unwrap_or([0; 3])
    }

    /// A vertex's neighbours and how many times each occurs in its triangles, in traversal order.
    fn around(&self, v: usize) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for t in &self.fans[v] {
            for x in self.tri(*t) {
                match out.iter_mut().find(|e| e.0 == x) {
                    Some(e) => e.1 += 1,
                    None => out.push((x, 1)),
                }
            }
        }
        out
    }

    fn border(&self, v: usize) -> bool {
        self.around(v).iter().any(|e| e.1 == 1)
    }

    /// The new edge `a`–`b` does not cross a triangle edge closer than the height tolerance.
    fn clear(&self, a: V, b: V, t: [usize; 3]) -> bool {
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let l2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        let d = if l2 > 1.0 { let l = l2.sqrt(); if l > 1e-6 { d.map(|x| x / l) } else { d } } else { d };
        let a = [a[0] + d[0] * SHORTEN, a[1] + d[1] * SHORTEN, a[2] + d[2] * SHORTEN];
        let b = [b[0] - d[0] * SHORTEN, b[1] - d[1] * SHORTEN, b[2] - d[2] * SHORTEN];
        let p = t.map(|i| self.pos[i]);
        let n = normal(p[0], p[1], p[2]);
        for k in 0..3 {
            let Some(x) = cross(a, b, p[k], p[(k + 1) % 3]) else { continue };
            // A point's height above a triangle's plane along the vertical.
            let h = ((x[0] - p[0][0]) * n[0] + (x[1] - p[0][1]) * n[1] + (x[2] - p[0][2]) * n[2]) / n[2];
            // NaN obstructs too.
            if h.abs().partial_cmp(&CLEARANCE).is_none_or(|o| o.is_lt()) {
                return false;
            }
        }
        true
    }

    /// Step 1: close a dent at a boundary vertex with two boundary neighbours.
    fn fill(&mut self, others: &[&Mesh]) -> bool {
        let mut changed = false;
        for i in 0..self.order.len() {
            let v = self.order[i];
            let rim: Vec<usize> = self.around(v).into_iter().filter(|e| e.1 == 1 && e.0 != v).map(|e| e.0).collect();
            let [a, b] = rim[..] else { continue };
            let ok = self.list.iter().all(|&t| {
                let x = self.tri(t);
                let has = |q: usize| x.contains(&q);
                if has(a) && has(v) && has(b) {
                    return false;
                }
                (has(a) && has(b)) || self.clear(self.pos[a], self.pos[b], x)
            });
            // And the set's other navmeshes: everything that crosses the new edge in plan closer than 180 in height.
            let (pa, pb) = (self.pos[a], self.pos[b]);
            let lo = [pa[0].min(pb[0]), pa[1].min(pb[1])];
            let hi = [pa[0].max(pb[0]), pa[1].max(pb[1])];
            let near = |o: &&&Mesh| o.lo[0] <= hi[0] && o.hi[0] >= lo[0] && o.lo[1] <= hi[1] && o.hi[1] >= lo[1];
            let ok = ok && others.iter().filter(near).all(|o| o.list.iter().all(|&t| o.clear(pa, pb, o.tri(t))));
            if !ok {
                continue;
            }
            let (pa, pv, pb) = (self.pos[a], self.pos[v], self.pos[b]);
            let side = (pb[0] - pv[0]) * (pa[1] - pv[1]) - (pa[0] - pv[0]) * (pb[1] - pv[1]);
            let t = if side >= 0.0 { [a, v, b] } else { [b, v, a] };
            let id = self.tris.len();
            self.tris.push(Some(t));
            self.list.push(id);
            for q in [a, v, b] {
                self.fans[q].push(id);
            }
            changed = true;
        }
        changed
    }

    /// The vertex's triangles not shared with `n`: removal moves the last one, in the order of `n`'s triangles.
    fn without(&self, v: usize, n: usize) -> (Vec<usize>, Vec<usize>) {
        let mut rest = self.fans[v].clone();
        let mut shared = Vec::new();
        for t in &self.fans[n] {
            if let Some(i) = rest.iter().position(|x| x == t) {
                rest.swap_remove(i);
                shared.push(*t);
            }
        }
        (rest, shared)
    }

    /// Cost of collapsing `v` into `n`: the growth of the area in plan; `None` means not allowed.
    fn cost(&self, v: usize, n: usize) -> Option<f32> {
        let old: f32 = self.fans[v].iter().map(|t| { let x = self.tri(*t).map(|i| self.pos[i]); area(x[0], x[1], x[2]) }).sum();
        let mut sum = -old;
        for t in &self.without(v, n).0 {
            let x = self.tri(*t).map(|i| if i == v { self.pos[n] } else { self.pos[i] });
            if normal(x[0], x[1], x[2])[2] < 0.0 {
                return None;
            }
            if above(x[0], x[1], x[2], self.pos[v]).is_some_and(|h| h.abs() > CLEARANCE) {
                return None;
            }
            sum += area(x[0], x[1], x[2]);
        }
        Some(sum)
    }

    fn collapse(&mut self, v: usize, n: usize) {
        let (rest, shared) = self.without(v, n);
        for t in shared {
            for q in self.tri(t) {
                if let Some(i) = self.fans[q].iter().position(|x| *x == t) {
                    self.fans[q].swap_remove(i);
                }
            }
            if let Some(i) = self.list.iter().position(|x| *x == t) {
                self.list.swap_remove(i);
            }
            self.tris[t] = None;
        }
        for t in rest {
            if let Some(x) = &mut self.tris[t] {
                x.iter_mut().filter(|q| **q == v).for_each(|q| *q = n);
            }
            self.fans[n].push(t);
        }
        self.fans[v].clear();
    }

    /// Step 2: remove inner vertices without losing area.
    fn reduce(&mut self) -> bool {
        let mut changed = false;
        let mut i = 0;
        while i < self.order.len() {
            let v = self.order[i];
            if !self.border(v) {
                let next = self.around(v).into_iter().map(|e| e.0).filter(|x| *x != v).find(|n| self.cost(v, *n).is_some_and(|c| c >= -LOSS));
                if let Some(n) = next {
                    self.collapse(v, n);
                    self.order.swap_remove(i);
                    changed = true;
                    // The CK moves on by index: the next vertex in this pass is skipped.
                    i += 1;
                    continue;
                }
            }
            i += 1;
        }
        changed
    }
}

impl Mesh {
    fn new(vertices: &[V], triangles: &[[u16; 3]]) -> Option<Mesh> {
        let mut m = Mesh { pos: vertices.to_vec(), order: Vec::new(), tris: Vec::new(), list: Vec::new(), fans: vec![Vec::new(); vertices.len()], lo: [f32::MAX; 2], hi: [f32::MIN; 2] };
        for t in triangles {
            let t = t.map(usize::from);
            if t.iter().any(|i| *i >= vertices.len()) {
                return None;
            }
            let id = m.tris.len();
            m.tris.push(Some(t));
            m.list.push(id);
            for q in t {
                m.fans[q].push(id);
            }
        }
        m.order = (0..vertices.len()).filter(|v| !m.fans[*v].is_empty()).collect();
        for p in &m.pos {
            for (k, x) in p.iter().take(2).enumerate() {
                m.lo[k] = m.lo[k].min(*x);
                m.hi[k] = m.hi[k].max(*x);
            }
        }
        Some(m)
    }

    fn island(&self) -> Option<Island> {
        let tris: Vec<[usize; 3]> = self.list.iter().map(|t| self.tri(*t)).collect();
        if tris.len() > 255 || self.order.len() > 255 || tris.is_empty() {
            return None;
        }
        let index = |v: usize| self.order.iter().position(|x| *x == v).unwrap_or(0) as u16;
        let vertices: Vec<V> = self.order.iter().map(|v| self.pos[*v]).collect();
        // The bounds are of the whole navmesh, not of the island.
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &self.pos {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        Some(Island { min, max, triangles: tris.iter().map(|t| t.map(index)).collect(), vertices })
    }
}

/// Islands of the set's navmeshes, in order: the CK simplifies them one after another, and other meshes (already
/// simplified
/// or not yet) prevent closing dents. `None` means more than 255 triangles or vertices.
pub fn islands(navmeshes: &[(&[V], &[[u16; 3]])]) -> Vec<Option<Island>> {
    simplify(navmeshes).into_iter().map(|m| m.and_then(|m| m.island())).collect()
}

/// Islands of one cell's navmeshes, as the CK hands them out on save (from the CK code;
/// docs/formats/navmesh.md#остров).
/// The navmeshes are the live ones, in cell list order. A single navmesh has no island. If the navmesh bounds (by
/// triangle vertices, with a 180 height margin both ways) do not overlap pairwise, everyone but the last gets an
/// island of bounds only. If they overlap, the hulls are simplified in turn, and everyone gets an island with a hull
/// except the navmesh with the most hull vertices (of equal ones, the last).
pub fn cell_islands(navmeshes: &[(&[V], &[[u16; 3]])]) -> Vec<Option<Island>> {
    let n = navmeshes.len();
    if n < 2 {
        return vec![None; n];
    }
    // Without triangles the bounds are the whole space.
    let boxes: Vec<(V, V)> = navmeshes.iter().map(|(v, t)| {
        let (mut lo, mut hi) = ([f32::MIN; 3], [f32::MAX; 3]);
        for (i, q) in t.iter().flatten().filter_map(|i| v.get(*i as usize)).enumerate() {
            if i == 0 {
                (lo, hi) = (*q, *q);
            }
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        (lo, hi)
    }).collect();
    let grow = |b: (V, V)| ([b.0[0], b.0[1], b.0[2] - REACH], [b.1[0], b.1[1], b.1[2] + REACH]);
    let over = |a: usize, b: usize| {
        let (x, y) = (grow(boxes[a]), grow(boxes[b]));
        (0..3).all(|k| y.0[k] < x.1[k] && x.0[k] < y.1[k])
    };
    if !(0..n).any(|a| (a + 1..n).any(|b| over(a, b))) {
        return boxes.iter().enumerate().map(|(i, b)| (i + 1 < n).then(|| Island { min: b.0, max: b.1, triangles: Vec::new(), vertices: Vec::new() })).collect();
    }
    let hulls = simplify(navmeshes);
    let mut keep = (0, 0);
    for (i, m) in hulls.iter().enumerate() {
        let c = m.as_ref().map_or(0, |m| m.order.len());
        if c >= keep.0 {
            keep = (c, i);
        }
    }
    hulls.into_iter().zip(boxes).enumerate().map(|(i, (m, b))| {
        let mut o = m.filter(|_| i != keep.1)?.island()?;
        (o.min, o.max) = b;
        Some(o)
    }).collect()
}

fn simplify(navmeshes: &[(&[V], &[[u16; 3]])]) -> Vec<Option<Mesh>> {
    let mut meshes: Vec<Option<Mesh>> = navmeshes.iter().map(|(v, t)| Mesh::new(v, t)).collect();
    for i in 0..meshes.len() {
        let Some(mut m) = meshes[i].take() else { continue };
        {
            let others: Vec<&Mesh> = meshes.iter().flatten().collect();
            for _ in 0..10_000 {
                if !m.fill(&others) {
                    break;
                }
            }
        }
        for _ in 0..10_000 {
            if !m.reduce() {
                break;
            }
        }
        meshes[i] = Some(m);
    }
    meshes
}

/// The island of a single navmesh, without neighbours.
pub fn island(vertices: &[V], triangles: &[[u16; 3]]) -> Option<Island> {
    islands(&[(vertices, triangles)]).pop().flatten()
}
