//! Mesh finishing after Recast, as in the CK (the current CK's Recast-Based Generation). The rules are from the CK code
//! (docs/formats/navmesh.md#доводка-после-recast, ADR-0014); the implementation is our own.
//!
//! Order: Recast polygons are cut as fans, vertices closer than 2.5 are welded → triangles steeper than 45° are removed
//! →
//! edges longer than 64 are cut → triangles without 64 inward from a free edge are removed → simplification (up to six
//! passes: vertex collapse, diagonal flips).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use crate::Mesh;

const NONE: usize = usize::MAX;
/// Vertices closer than this are welded when Recast polygons are transferred.
const WELD: f32 = 2.5;
/// Steeper: the triangle is removed (45° in radians, as the CK computes it); simplification does not create such or
/// steeper ones.
const STEEP_REMOVE: f32 = 45.0 * 0.017_453_292;
const STEEP: f32 = std::f32::consts::FRAC_PI_4;
/// Longer edges are cut in half; there must be at least this much inward from a free edge.
const EDGE: f32 = 64.0;
/// A vertex closer than this to the cell boundary is not touched when filtering bottlenecks.
const NEAR: f32 = 2.0;
/// The largest collapse cost and the largest curvature (after Melax).
const COST: f32 = 2.5;
const CURVE: f32 = 0.495;
/// An edge after a collapse is no longer than 512 (squared).
const LONG2: f32 = 262_144.0;
/// A free vertex moves along the edge only if the edge is almost straight: the cosine of the angle is at most −0.9.
const STRAIGHT: f32 = 0.9;
/// The diagonal is flipped for triangles whose planes diverge by at most 25°.
const FLIP: f32 = 25.0;
const LOCK: u16 = 0x400;
/// Triangle flags, as in the CK: 0x20 is zero area, 0x400 is thin.
const ZERO: u16 = 0x20;
const SLIVER: u16 = 0x400;
/// Thin: the vertex height relative to the length of the opposite edge is below this, and the vertex angle has a cosine
/// below `FLAT`.
const THIN: f32 = 0.005;
const FLAT: f32 = -0.9999;
/// T-junction: a vertex closer than this to another triangle's edge.
const JOINT: f32 = 0.5;

#[derive(Clone)]
struct Vert {
    p: [f32; 3],
    tris: Vec<usize>,
    nbrs: Vec<usize>,
    /// Neighbours along the free edge.
    links: Vec<usize>,
    cost: f32,
    dist: f32,
    target: usize,
    steep: u32,
    /// 0 means inside; otherwise on the edge; `LOCK` means do not move.
    class: u16,
    live: bool,
}

#[derive(Clone)]
struct Tri {
    v: [usize; 3],
    n: [f32; 3],
    area: f32,
    min_angle: f32,
    flags: u16,
    live: bool,
    partner: usize,
    score: f32,
    edge: usize,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|x| x * k)
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}
/// Normalization as in the engine: a length of at most 1e-6 gives the zero vector.
fn unitize(a: [f32; 3]) -> ([f32; 3], f32) {
    let l = len(a);
    if l > 1e-6 {
        (a.map(|x| x / l), l)
    } else {
        ([0.0; 3], 0.0)
    }
}
/// The angle at `p` between the directions to `q` and `r`, in degrees.
fn angle(p: [f32; 3], q: [f32; 3], r: [f32; 3]) -> f32 {
    let (u, w) = (sub(r, p), sub(q, p));
    let c = (dot(u, w) / (dot(u, u) * dot(w, w)).sqrt()).clamp(-1.0, 1.0);
    c.acos() * 57.295_776
}
/// Distance from `p` to segment `a`–`b`, and whether the projection lies strictly inside (as in the CK).
fn segment(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> (f32, bool) {
    let d = sub(b, a);
    let s = dot(sub(p, a), d);
    if s <= 0.0 {
        return (len(sub(p, a)), false);
    }
    let l = dot(d, d);
    if s >= l {
        return (len(sub(p, b)), false);
    }
    (len(sub(p, add(a, scale(d, s / l)))), true)
}

fn min(a: f32, b: f32) -> f32 {
    if b <= a { b } else { a }
}
fn max(a: f32, b: f32) -> f32 {
    if a <= b { b } else { a }
}

/// Queue key: f32 in total order.
#[derive(Clone, Copy, PartialEq)]
struct Key(f32);
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Key) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Key {
    fn cmp(&self, o: &Key) -> Ordering {
        self.0.total_cmp(&o.0)
    }
}

pub(crate) struct Gen {
    v: Vec<Vert>,
    t: Vec<Tri>,
    /// Bounds of an exterior cell (x, y); for an interior, infinity.
    lo: [f32; 2],
    hi: [f32; 2],
    /// LAND heights of an exterior cell, 33 × 33 (NaN means no point).
    ground: Option<Vec<f32>>,
}

/// LAND cell side.
const LAND_STEP: f32 = 128.0;

/// LAND heights of the cell with corner `lo` from the terrain collision triangles (their vertices lie on a 128 grid).
pub(crate) fn ground_of(soup: &openck_world::collision::Soup, lo: [f32; 2]) -> Option<Vec<f32>> {
    let mut h = vec![f32::NAN; 33 * 33];
    let mut any = false;
    for (t, src) in soup.triangles.iter().zip(&soup.source) {
        if src.is_some() {
            continue;
        }
        for p in t {
            let (c, r) = ((p[0] - lo[0]) / LAND_STEP, (p[1] - lo[1]) / LAND_STEP);
            if c.fract() != 0.0 || r.fract() != 0.0 || !(0.0..=32.0).contains(&c) || !(0.0..=32.0).contains(&r) || !p[2].is_finite() {
                continue;
            }
            h[r as usize * 33 + c as usize] = p[2];
            any = true;
        }
    }
    any.then_some(h)
}

/// LAND height at a point (from the CK code): a point outside the cell has no height; on a grid line the cell to the
/// left/below is taken; the cell diagonal goes from corner (0, 0) to (1, 1) when the sum of the cell indices is even,
/// otherwise the other one; the height is from the plane of its triangle.
fn ground_at(h: &[f32], lo: [f32; 2], x: f32, y: f32) -> Option<f32> {
    let (dx, dy) = (x - lo[0], y - lo[1]);
    if !(0.0..=32.0 * LAND_STEP).contains(&dx) || !(0.0..=32.0 * LAND_STEP).contains(&dy) {
        return None;
    }
    let cell = |d: f32| {
        let i = (d / LAND_STEP) as usize;
        if i > 0 && d == i as f32 * LAND_STEP { i - 1 } else { i }
    };
    let (c, r) = (cell(dx), cell(dy));
    let (fx, fy) = ((dx - c as f32 * LAND_STEP) / LAND_STEP, (dy - r as f32 * LAND_STEP) / LAND_STEP);
    let z = |rr: usize, cc: usize| h[(r + rr) * 33 + c + cc];
    let v = if (c + r) % 2 == 0 {
        if fx <= fy { z(0, 0) + (z(1, 1) - z(1, 0)) * fx + (z(1, 0) - z(0, 0)) * fy } else { z(0, 0) + (z(0, 1) - z(0, 0)) * fx + (z(1, 1) - z(0, 1)) * fy }
    } else if fx + fy <= 1.0 {
        z(0, 0) + (z(0, 1) - z(0, 0)) * fx + (z(1, 0) - z(0, 0)) * fy
    } else {
        z(1, 1) - (z(1, 1) - z(1, 0)) * (1.0 - fx) - (z(1, 1) - z(0, 1)) * (1.0 - fy)
    };
    v.is_finite().then_some(v)
}

impl Gen {
    /// Polygons (vertices in winding order) → triangles as a fan from the first vertex.
    pub(crate) fn new(polygons: &[Vec<[f32; 3]>], cell: Option<([f32; 2], [f32; 2])>) -> Gen {
        let (lo, hi) = cell.unwrap_or(([f32::MIN; 2], [f32::MAX; 2]));
        let mut g = Gen {
            v: Vec::new(),
            t: Vec::new(),
            lo,
            hi,
            ground: None,
        };
        let mut grid: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        let key = |p: [f32; 3]| p.map(|x| (x / WELD).floor() as i32);
        for poly in polygons {
            let mut poly = poly.clone();
            let area: f32 = (0..poly.len())
                .map(|i| {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum();
            if area < 0.0 {
                poly.reverse();
            }
            for i in 2..poly.len() {
                let c = [poly[0], poly[i - 1], poly[i]].map(|p| {
                    let k = key(p);
                    let mut best = (WELD, NONE);
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            for dz in -1..=1 {
                                for &v in grid
                                    .get(&[k[0] + dx, k[1] + dy, k[2] + dz])
                                    .into_iter()
                                    .flatten()
                                {
                                    let d = len(sub(g.v[v].p, p));
                                    if d < best.0 || (d == best.0 && best.1 != NONE && v < best.1) {
                                        best = (d, v);
                                    }
                                }
                            }
                        }
                    }
                    if best.1 != NONE {
                        return best.1;
                    }
                    let v = g.vertex(p);
                    grid.entry(k).or_default().push(v);
                    v
                });
                if c[0] != c[1] && c[1] != c[2] && c[0] != c[2] {
                    g.triangle(c[0], c[1], c[2], 0);
                }
            }
        }
        g
    }

    /// LAND heights of the cell for filtering buried triangles.
    pub(crate) fn set_ground(&mut self, ground: Option<Vec<f32>>) {
        self.ground = ground;
    }

    /// Whether a triangle is buried (from the CK code): all three points "0.875 of its own vertex + 0.0625 of each of
    /// the
    /// other two" are strictly below LAND; a point without a height is not below.
    fn buried(&self, t: usize) -> bool {
        let Some(h) = &self.ground else { return false };
        let c = self.corners(t);
        (0..3).all(|i| {
            let p = add(scale(c[i], 0.875), add(scale(c[(i + 1) % 3], 0.0625), scale(c[(i + 2) % 3], 0.0625)));
            ground_at(h, self.lo, p[0], p[1]).is_some_and(|z| p[2] < z)
        })
    }

    /// How many vertices the mesh has: [`Gen::mesh`] numbers them with 16 bits.
    pub(crate) fn vertices(&self) -> usize {
        self.v.iter().filter(|v| v.live && !v.tris.is_empty()).count()
    }

    pub(crate) fn mesh(&self) -> Mesh {
        let mut at = vec![u16::MAX; self.v.len()];
        let mut out = Mesh::default();
        for t in self.t.iter().filter(|t| t.live) {
            let v = t.v.map(|v| {
                if at[v] == u16::MAX {
                    at[v] = out.vertices.len() as u16;
                    out.vertices.push(self.v[v].p);
                }
                at[v]
            });
            out.triangles.push(v);
        }
        out
    }

    /// All finishing after the transfer. For an exterior, the cut along the cell boundary comes first.
    pub(crate) fn finish(&mut self) {
        if self.lo[0] > f32::MIN {
            self.clip_cell();
        }
        self.remove_steep(STEEP_REMOVE);
        self.cut_long_edges(EDGE);
        self.remove_thin();
    }

    fn vertex(&mut self, p: [f32; 3]) -> usize {
        self.v.push(Vert {
            p,
            tris: Vec::new(),
            nbrs: Vec::new(),
            links: Vec::new(),
            cost: f32::MAX,
            dist: f32::MAX,
            target: NONE,
            steep: 0,
            class: 0,
            live: true,
        });
        self.v.len() - 1
    }

    fn nbr_add(&mut self, a: usize, b: usize) {
        if a != b && !self.v[a].nbrs.contains(&b) {
            self.v[a].nbrs.push(b);
        }
    }

    fn nbr_remove(&mut self, a: usize, b: usize) {
        self.v[a].nbrs.retain(|x| *x != b);
    }

    fn has(&self, t: usize, v: usize) -> bool {
        self.t[t].v.contains(&v)
    }

    /// A new triangle; if an identical one (the same vertices) already exists, that one is returned.
    fn triangle(&mut self, a: usize, b: usize, c: usize, flags: u16) -> usize {
        if let Some(&t) = self.v[a]
            .tris
            .iter()
            .find(|&&t| self.has(t, b) && self.has(t, c))
        {
            self.t[t].flags |= flags | 1;
            return t;
        }
        let t = self.t.len();
        self.t.push(Tri {
            v: [a, b, c],
            n: [0.0; 3],
            area: 0.0,
            min_angle: 0.0,
            flags,
            live: true,
            partner: NONE,
            score: 0.0,
            edge: 0,
        });
        for v in [a, b, c] {
            self.v[v].tris.push(t);
        }
        for i in [a, b, c] {
            for j in [a, b, c] {
                self.nbr_add(i, j);
            }
        }
        self.normal(t);
        self.t[t].min_angle = self.min_angle(t);
        t
    }

    fn corners(&self, t: usize) -> [[f32; 3]; 3] {
        self.t[t].v.map(|v| self.v[v].p)
    }

    fn normal(&mut self, t: usize) {
        let [a, b, c] = self.corners(t);
        let (n, l) = unitize(cross(sub(b, a), sub(c, a)));
        let tri = &mut self.t[t];
        tri.n = n;
        tri.area = 0.5 * l;
        if tri.area < 0.25 {
            tri.flags |= if tri.area == 0.0 { ZERO } else { 0x80 };
        }
    }

    /// The smallest angle of a triangle, in degrees.
    fn min_angle(&self, t: usize) -> f32 {
        let [a, b, c] = self.corners(t);
        let (x, y) = (angle(a, b, c), angle(b, a, c));
        if x + y < 180.0 {
            let m = if x <= y { x } else { y };
            if 180.0 - (x + y) < m {
                angle(c, b, a)
            } else {
                m
            }
        } else {
            0.0
        }
    }

    fn kill(&mut self, t: usize) {
        if !self.t[t].live {
            return;
        }
        self.t[t].live = false;
        let v = self.t[t].v;
        for x in v {
            self.v[x].tris.retain(|y| *y != t);
        }
        for i in v {
            for j in v {
                if i != j && !self.v[i].tris.iter().any(|&o| self.has(o, j)) {
                    self.nbr_remove(i, j);
                }
            }
        }
        for x in v {
            for i in 0..self.v[x].tris.len() {
                let o = self.v[x].tris[i];
                if self.t[o].partner == t {
                    self.t[o].partner = NONE;
                }
            }
        }
    }

    /// The ends of edge `e` (0 is v0 v1, 1 is v1 v2, 2 is v2 v0) and the opposite vertex.
    fn ends(&self, t: usize, e: usize) -> (usize, usize, usize) {
        let v = self.t[t].v;
        (v[e], v[(e + 1) % 3], v[(e + 2) % 3])
    }

    /// Other live triangles at the edge and their indices of this edge.
    fn shared(&self, t: usize, e: usize) -> Vec<(usize, usize)> {
        let (a, b, _) = self.ends(t, e);
        let mut out = Vec::new();
        for &o in &self.v[a].tris {
            if o == t || !self.has(o, b) || self.t[o].flags & 0x10 != 0 {
                continue;
            }
            let w = self.t[o].v;
            let i = (0..3)
                .find(|&i| (w[i] == a && w[(i + 1) % 3] == b) || (w[i] == b && w[(i + 1) % 3] == a))
                .unwrap_or(0);
            out.push((o, i));
        }
        out
    }

    fn live_tris(&self) -> Vec<usize> {
        (0..self.t.len()).filter(|&t| self.t[t].live).collect()
    }

    /// Steeper than the limit and zero area go away; vertices without triangles too.
    pub(crate) fn remove_steep(&mut self, limit: f32) {
        for t in self.live_tris() {
            if self.t[t].n[2].acos() > limit || self.t[t].flags & ZERO != 0 {
                self.kill(t);
            }
        }
        for v in &mut self.v {
            if v.nbrs.is_empty() {
                v.live = false;
            }
        }
    }

    /// The longest edge if it is longer than the limit.
    fn longest(&self, t: usize, limit: f32) -> Option<(usize, f32)> {
        let [a, b, c] = self.corners(t);
        let mut best = (NONE, -1.0f32);
        for (e, l) in [len(sub(b, a)), len(sub(c, b)), len(sub(a, c))]
            .into_iter()
            .enumerate()
        {
            if limit < l && best.1 < l {
                best = (e, l);
            }
        }
        (best.0 != NONE).then_some(best)
    }

    /// Edges longer than the limit are halved, starting with the longest; the triangles on both sides are cut together.
    pub(crate) fn cut_long_edges(&mut self, limit: f32) {
        let mut queue: Vec<(f32, usize, usize)> = Vec::new();
        let mut open = vec![false; self.t.len()];
        for t in self.live_tris() {
            if let Some((e, l)) = self.longest(t, limit) {
                queue.push((l, t, e));
                open[t] = true;
            }
        }
        queue.sort_by(|a, b| a.0.total_cmp(&b.0));
        while let Some((_, t, e)) = queue.pop() {
            if !open.get(t).copied().unwrap_or(false) || !self.t[t].live {
                continue;
            }
            open[t] = false;
            let (a, b, _) = self.ends(t, e);
            let (pa, pb) = (self.v[a].p, self.v[b].p);
            let m = self.vertex(add(pa, scale(sub(pb, pa), 0.5)));
            let mut adj = self.shared(t, e);
            for (o, _) in &adj {
                open[*o] = false;
            }
            adj.push((t, e));
            for (x, ex) in adj {
                for n in self.split(x, ex, m) {
                    if let Some((e, l)) = self.longest(n, limit) {
                        let at = queue.partition_point(|q| q.0 <= l);
                        queue.insert(at, (l, n, e));
                        if open.len() <= n {
                            open.resize(n + 1, false);
                        }
                        open[n] = true;
                    }
                }
            }
        }
    }

    /// The cut along the cell boundary (from the CK code: the walls of the cell box cut the mesh, then triangles with a
    /// vertex
    /// beyond the boundary go away; those on the boundary itself stay). Edges crossing the boundary line are cut at the
    /// crossing point together with the triangles on both sides.
    fn clip_cell(&mut self) {
        for (k, c) in [(0, self.lo[0]), (0, self.hi[0]), (1, self.lo[1]), (1, self.hi[1])] {
            let mut t = 0;
            while t < self.t.len() {
                if !self.t[t].live {
                    t += 1;
                    continue;
                }
                let [a, b, d] = self.corners(t);
                let cut = [(a, b), (b, d), (d, a)].iter().position(|(p, q)| (p[k] - c) * (q[k] - c) < 0.0);
                let Some(e) = cut else {
                    t += 1;
                    continue;
                };
                let (x, y, _) = self.ends(t, e);
                let (px, py) = (self.v[x].p, self.v[y].p);
                let mut p = add(px, scale(sub(py, px), (c - px[k]) / (py[k] - px[k])));
                p[k] = c;
                let m = self.vertex(p);
                let mut adj = self.shared(t, e);
                adj.push((t, e));
                for (o, eo) in adj {
                    self.split(o, eo, m);
                }
            }
        }
        for t in self.live_tris() {
            if self.corners(t).iter().any(|p| p[0] < self.lo[0] || p[0] > self.hi[0] || p[1] < self.lo[1] || p[1] > self.hi[1]) || self.buried(t) {
                self.kill(t);
            }
        }
        for v in &mut self.v {
            if v.nbrs.is_empty() {
                v.live = false;
            }
        }
    }

    /// Cut a triangle along edge `e` at vertex `m`.
    fn split(&mut self, x: usize, e: usize, m: usize) -> Vec<usize> {
        if self.has(x, m) {
            self.kill(x);
            return Vec::new();
        }
        let (a, b, o) = self.ends(x, e);
        let one = self.triangle(o, a, m, 4);
        let two = self.triangle(b, o, m, 4);
        self.kill(x);
        vec![one, two]
    }

    fn near_cell_edge(&self, t: usize) -> bool {
        self.corners(t).iter().any(|p| {
            let inside = p[1] + NEAR < self.hi[1]
                && self.lo[1] < p[1] - NEAR
                && p[0] + NEAR < self.hi[0]
                && self.lo[0] < p[0] - NEAR;
            !inside
        })
    }

    /// Bottlenecks: a triangle with a free edge is removed if the mesh ends within 64 inward from the edge midpoint.
    pub(crate) fn remove_thin(&mut self) {
        loop {
            let mut removed = 0;
            for t in self.live_tris() {
                if !self.t[t].live || self.t[t].flags & 0x10 != 0 {
                    continue;
                }
                for e in 0..3 {
                    if !self.shared(t, e).is_empty() || self.near_cell_edge(t) {
                        continue;
                    }
                    let (a, b, _) = self.ends(t, e);
                    let (pa, pb) = (self.v[a].p, self.v[b].p);
                    let mid = scale(add(pa, pb), 0.5);
                    let (dir, _) = unitize(cross([0.0, 0.0, 1.0], sub(pb, pa)));
                    let start = add(mid, scale(dir, 0.1));
                    if !self.walk(t, start, scale(dir, EDGE)) {
                        self.kill(t);
                        removed += 1;
                        break;
                    }
                }
            }
            if removed == 0 {
                break;
            }
        }
        self.simplify();
    }

    /// Walk the mesh from triangle `t` along segment `s`…`s + r`: is the end inside the mesh?
    fn walk(&self, t: usize, s: [f32; 3], r: [f32; 3]) -> bool {
        let (mut cur, mut e) = (t, self.exit(t, NONE, s, r));
        for _ in 0..100_000 {
            let Some(i) = e else { return true };
            let adj = self.shared(cur, i);
            let [(n, ne)] = adj[..] else { return false };
            if n == t {
                return false;
            }
            e = self.exit(n, ne, s, r);
            cur = n;
        }
        false
    }

    /// The edge through which the segment leaves the triangle (`entry` is the one it entered through).
    fn exit(&self, t: usize, entry: usize, s: [f32; 3], r: [f32; 3]) -> Option<usize> {
        let q = add(s, r);
        let (mut at_entry, mut at_exit, mut found) = ([0.0f32; 3], [0.0f32; 3], NONE);
        for e in 0..3 {
            let (a, b, _) = self.ends(t, e);
            let hit = cross_segments(s, q, self.v[a].p, self.v[b].p);
            if e == entry {
                if let Some(p) = hit {
                    at_entry = p;
                }
            } else if let Some(p) = hit {
                at_exit = p;
                found = e;
            }
        }
        if found == NONE {
            return None;
        }
        if entry == NONE || len(sub(s, at_entry)) < len(sub(s, at_exit)) {
            Some(found)
        } else {
            None
        }
    }

    /// Slivers and T-junctions, while there are any.
    pub(crate) fn clean(&mut self) {
        for _ in 0..6 {
            if self.slivers() + self.joints_free() + self.joints_chains() == 0 {
                break;
            }
        }
    }

    /// Only the turning of common sides.
    pub(crate) fn swap(&mut self) {
        self.classify();
        self.flip_all();
    }

    /// Simplification: up to six passes, while something changes.
    pub(crate) fn simplify(&mut self) {
        for _ in 0..6 {
            self.classify();
            let mut changed = self.collapse_all();
            changed += self.flip_all();
            changed += self.slivers();
            changed += self.joints_free() + self.joints_chains();
            if changed == 0 {
                break;
            }
        }
    }

    /// Thin and zero triangles (from the CK code). Thin ones are flagged once at the start; then, while a flagged one
    /// exists,
    /// it is removed and the neighbour across its longest edge is cut at the vertex opposite that edge. Returns the
    /// number
    /// fixed.
    fn slivers(&mut self) -> usize {
        for t in self.live_tris() {
            if self.t[t].flags & ZERO != 0 {
                continue;
            }
            let c = self.corners(t);
            let thin = (0..3).any(|i| {
                let (a, b, d) = (c[i], c[(i + 1) % 3], c[(i + 2) % 3]);
                let r = segment(a, b, d).0 / len(sub(d, b));
                r < THIN && dot(unitize(sub(b, a)).0, unitize(sub(d, a)).0) < FLAT
            });
            if thin {
                self.t[t].flags |= SLIVER;
            }
        }
        let mut fixed = 0;
        // The CK has no limit; we have one in case of circular fixing: each fix cuts a neighbour, and the new triangles
        // can
        // be thin again (AngasMillExterior02 with the grid shifted by 7.5: 3,606 flagged out of 6,312 would take
        // hours).
        // The limit is based on live triangles, not the whole array: it holds dead ones too.
        let cap = 4 * self.live_tris().len() + 16;
        let bad = |g: &Gen, t: usize| g.t[t].live && g.t[t].flags & (ZERO | SLIVER) != 0;
        // The first flagged one, as in the CK. New triangles go at the end, so the search continues from the previous
        // place; if
        // nothing is found, it starts again from the beginning (earlier ones could have been flagged too).
        let mut from = 0;
        while let Some(t) = (from..self.t.len()).find(|&t| bad(self, t)).or_else(|| (0..from).find(|&t| bad(self, t))) {
            self.fix_sliver(t);
            from = t;
            fixed += 1;
            if fixed > cap {
                break;
            }
        }
        fixed
    }

    fn fix_sliver(&mut self, t: usize) {
        let v = self.t[t].v;
        if v[0] == v[1] || v[1] == v[2] || v[0] == v[2] {
            self.kill(t);
            return;
        }
        let c = self.corners(t);
        let l = [len(sub(c[0], c[1])), len(sub(c[1], c[2])), len(sub(c[2], c[0]))];
        let mut e = 0;
        if l[0] < l[1] {
            e = 1;
        }
        if l[e] < l[2] {
            e = 2;
        }
        let (_, _, o) = self.ends(t, e);
        let across = self.shared(t, e);
        let others = self.shared(t, (e + 1) % 3).len() + self.shared(t, (e + 2) % 3).len();
        self.kill(t);
        if others == 0 {
            return;
        }
        for (n, en) in across {
            if !self.t[n].live || self.has(n, o) {
                continue;
            }
            if self.t[n].flags & ZERO != 0 {
                // ⚠ the CK welds vertices here; we simply drop the zero neighbour.
                self.kill(n);
            } else {
                self.split(n, en, o);
            }
        }
    }

    /// T-junctions at free edges (from the CK code): for a free edge, a vertex of the triangles at its ends is searched
    /// for
    /// that is closer than 0.5 to the edge with its projection inside; the edge is cut at the nearest one. After each
    /// cut,
    /// start over. Returns the number of cuts.
    fn joints_free(&mut self) -> usize {
        let mut count = 0;
        loop {
            let mut cut = None;
            'find: for t in 0..self.t.len() {
                if !self.t[t].live || self.t[t].flags & ZERO != 0 {
                    continue;
                }
                for e in 0..3 {
                    if !self.shared(t, e).is_empty() {
                        continue;
                    }
                    let (a, b, _) = self.ends(t, e);
                    let (pa, pb) = (self.v[a].p, self.v[b].p);
                    let mut best = (f32::MAX, NONE);
                    for end in [a, b] {
                        for &o in &self.v[end].tris {
                            if o == t || self.t[o].flags & (ZERO | 0x10) != 0 {
                                continue;
                            }
                            for w in self.t[o].v {
                                if w == a || w == b {
                                    continue;
                                }
                                let (d, inside) = segment(self.v[w].p, pa, pb);
                                if inside && d <= JOINT && d < best.0 {
                                    best = (d, w);
                                }
                            }
                        }
                    }
                    if best.1 != NONE && self.keeps_side(t, e, best.1) {
                        cut = Some((t, e, best.1));
                        break 'find;
                    }
                }
            }
            let Some((t, e, w)) = cut else { return count };
            self.split(t, e, w);
            count += 1;
        }
    }

    /// T-junctions inside the mesh (from the CK code): for neighbouring vertices u, v (v later than u in the list), a
    /// chain
    /// of neighbours of u lying closer than 0.5 to segment u–v with the projection inside leads to v; then edge u–v is
    /// cut at
    /// the last vertex of the chain, the edge from u to it at the second-to-last, and so on, if the triangles of the
    /// edge do
    /// not have that vertex yet. Returns the number of chains (as in the CK).
    fn joints_chains(&mut self) -> usize {
        let mut chains: Vec<Vec<usize>> = Vec::new();
        for u in 0..self.v.len() {
            if !self.v[u].live {
                continue;
            }
            for v in self.v[u].nbrs.clone() {
                if v <= u || !self.v[v].live {
                    continue;
                }
                let (pu, pv) = (self.v[u].p, self.v[v].p);
                for w in self.v[u].nbrs.clone() {
                    if w == v {
                        continue;
                    }
                    let (d, inside) = segment(self.v[w].p, pu, pv);
                    if !inside || d >= JOINT {
                        continue;
                    }
                    let mut chain = vec![u, w];
                    if self.extend(u, v, w, &mut chain) {
                        chain.push(v);
                        chains.push(chain);
                    }
                }
            }
        }
        let n = chains.len();
        for mut chain in chains {
            while chain.len() > 2 {
                let (front, back, mid) = (chain[0], chain[chain.len() - 1], chain[chain.len() - 2]);
                let both: Vec<usize> = self.v[front].tris.iter().copied().filter(|&t| self.has(t, back)).collect();
                if !both.iter().any(|&t| self.has(t, mid)) {
                    for t in both {
                        if !self.t[t].live || self.t[t].flags & 0x10 != 0 {
                            continue;
                        }
                        let w = self.t[t].v;
                        let e = (0..3).find(|&i| (w[i] == front && w[(i + 1) % 3] == back) || (w[i] == back && w[(i + 1) % 3] == front));
                        if let Some(e) = e.filter(|&e| self.keeps_side(t, e, mid)) {
                            self.split(t, e, mid);
                        }
                    }
                }
                chain.pop();
            }
        }
        n
    }

    /// Both halves of cutting edge `e` at `m` face up, like the triangle itself. ⚠ No such check was found in the CK;
    /// without it, cutting an almost degenerate triangle flips one half.
    fn keeps_side(&self, t: usize, e: usize, m: usize) -> bool {
        let (a, b, o) = self.ends(t, e);
        let up = |x: usize, y: usize, z: usize| {
            let (p, q, r) = (self.v[x].p, self.v[y].p, self.v[z].p);
            (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
        };
        let whole = up(a, b, o);
        whole * up(o, a, m) > 0.0 && whole * up(b, o, m) > 0.0
    }

    /// Continue the chain from `cur` towards `v`: if `v` is a neighbour, that is the end; otherwise the first suitable
    /// neighbour is added and the chain continues from it.
    fn extend(&self, u: usize, v: usize, cur: usize, chain: &mut Vec<usize>) -> bool {
        let (pu, pv) = (self.v[u].p, self.v[v].p);
        for &x in &self.v[cur].nbrs {
            if x == v {
                return true;
            }
            if chain.contains(&x) {
                continue;
            }
            let (d, inside) = segment(self.v[x].p, pu, pv);
            if inside && d < JOINT {
                chain.push(x);
                self.extend(u, v, x, chain);
                return true;
            }
        }
        false
    }

    fn link(&mut self, a: usize, b: usize) {
        if a == b {
            return;
        }
        for (x, y) in [(a, b), (b, a)] {
            if !self.v[x].links.contains(&y) {
                self.v[x].links.push(y);
                if self.v[x].links.len() > 2 {
                    self.v[x].class = LOCK;
                }
            }
        }
    }

    fn unlink(&mut self, a: usize, b: usize) {
        self.v[a].links.retain(|x| *x != b);
        self.v[b].links.retain(|x| *x != a);
    }

    /// Edges: which vertices are on the free edge, which cannot be moved.
    fn classify(&mut self) {
        for v in &mut self.v {
            v.links.clear();
            v.class = 0;
        }
        for t in self.live_tris() {
            let v = self.t[t].v;
            let mut mask = 0;
            for e in 0..3 {
                let c = self.shared(t, e).len();
                let (a, b) = (v[e], v[(e + 1) % 3]);
                if c > 1 {
                    self.v[a].class = LOCK;
                    self.v[b].class = LOCK;
                    self.link(a, b);
                }
                if c != 0 {
                    mask += 2 << e;
                }
            }
            let [v0, v1, v2] = v;
            let inc = |g: &mut Gen, x: usize| g.v[x].class = g.v[x].class.wrapping_add(1);
            match mask {
                0 => {
                    for x in v {
                        self.v[x].class = LOCK;
                    }
                    self.link(v0, v1);
                    self.link(v0, v2);
                    self.link(v1, v2);
                }
                2 => {
                    inc(self, v0);
                    inc(self, v1);
                    self.v[v2].class = LOCK;
                    self.link(v2, v1);
                    self.link(v2, v0);
                }
                4 => {
                    self.v[v0].class = LOCK;
                    inc(self, v1);
                    inc(self, v2);
                    self.link(v0, v1);
                    self.link(v0, v2);
                }
                6 => {
                    inc(self, v2);
                    inc(self, v0);
                }
                8 => {
                    inc(self, v0);
                    self.v[v1].class = LOCK;
                    inc(self, v2);
                    self.link(v1, v0);
                    self.link(v1, v2);
                }
                10 => {
                    inc(self, v1);
                    inc(self, v2);
                }
                12 => {
                    inc(self, v0);
                    inc(self, v1);
                }
                _ => {}
            }
        }
        for v in 0..self.v.len() {
            if self.v[v].live {
                self.lock_check(v);
            }
        }
    }

    /// A vertex on the edge can be moved only if the edge through it is almost straight.
    fn lock_check(&mut self, v: usize) {
        if self.v[v].class == 0 || self.v[v].nbrs.is_empty() {
            return;
        }
        if self.v[v].class > LOCK {
            self.v[v].class = LOCK;
        }
        let edge: Vec<usize> = self.v[v]
            .nbrs
            .iter()
            .copied()
            .filter(|&w| self.v[w].class != 0)
            .collect();
        let (a, b);
        if edge.len() == 2 {
            (a, b) = (edge[0], edge[1]);
            self.link(v, a);
            self.link(v, b);
        } else {
            let mut count = vec![0u32; edge.len()];
            for &t in &self.v[v].tris {
                for (k, &w) in edge.iter().enumerate() {
                    if self.has(t, w) {
                        count[k] += 1;
                    }
                }
            }
            let mut found = 0;
            let mut ab = [NONE; 2];
            for (k, &w) in edge.iter().enumerate() {
                if count[k] == 1 {
                    if found < 2 {
                        ab[found] = w;
                    }
                    found += 1;
                    self.link(v, w);
                }
            }
            if found > 2 {
                self.v[v].class = LOCK;
                return;
            }
            if ab[0] == NONE || ab[1] == NONE {
                return;
            }
            (a, b) = (ab[0], ab[1]);
        }
        if self.v[v].class == LOCK {
            return;
        }
        let p = self.v[v].p;
        let (da, db) = (sub(self.v[a].p, p), sub(self.v[b].p, p));
        let (ua, la) = unitize(da);
        let (ub, lb) = unitize(db);
        let (fa, ka) = unitize([da[0], da[1], 0.0]);
        let (fb, kb) = unitize([db[0], db[1], 0.0]);
        let c = if 0.25 <= (ka + kb) / (la + lb) {
            dot(fa, fb)
        } else {
            dot(ua, ub)
        };
        if -c < STRAIGHT {
            self.v[v].class = LOCK;
        }
    }

    /// A triangle after moving `v` to `n`: its area, if it is acceptable (edges up to 512, not steeper than 45°).
    fn moved(&self, t: usize, v: usize, n: usize) -> Option<f32> {
        let mut p = self.corners(t);
        let i = self.t[t].v.iter().position(|x| *x == v)?;
        p[i] = self.v[n].p;
        let (e01, e02, e12) = (sub(p[1], p[0]), sub(p[2], p[0]), sub(p[1], p[2]));
        if dot(e01, e01) > LONG2 || dot(e02, e02) > LONG2 || dot(e12, e12) > LONG2 {
            return None;
        }
        let (c, l) = unitize(cross(e01, e02));
        if STEEP <= c[2].acos() {
            return None;
        }
        Some(l * 0.5)
    }

    /// Average area of the triangles of `v` that will remain after moving it to `n`.
    fn collapse_ok(&self, v: usize, n: usize) -> Option<f32> {
        let (mut sum, mut k) = (0.0, 0);
        for &t in &self.v[v].tris {
            if !self.has(t, n) {
                sum += self.moved(t, v, n)?;
                k += 1;
            }
        }
        (k != 0).then(|| sum / k as f32)
    }

    /// Cost of moving `v` to `n` (Melax): edge length × curvature.
    fn melax(&mut self, v: usize, n: usize) -> f32 {
        let d = len(sub(self.v[v].p, self.v[n].p));
        let sides: Vec<usize> = self.v[v]
            .tris
            .iter()
            .copied()
            .filter(|&t| self.has(t, n))
            .collect();
        for &s in &sides {
            if STEEP <= self.t[s].n[2].acos() {
                self.v[v].steep += 1;
            }
        }
        let mut curve = 0.0f32;
        for &t in &self.v[v].tris {
            let mut m = 1.0f32;
            for &s in &sides {
                let mut c = dot(self.t[t].n, self.t[s].n);
                if c > 0.999_999 {
                    c = 1.0;
                }
                m = min(m, (1.0 - c) * 0.5);
            }
            curve = max(curve, m);
        }
        if curve <= CURVE { d * curve } else { f32::MAX }
    }

    /// A vertex's cost and where to move it. 0 means a vertex without neighbours, 3 one that does not move, 2 the rest.
    fn cost(&mut self, v: usize) -> u8 {
        let x = &mut self.v[v];
        x.target = NONE;
        x.dist = f32::MAX;
        x.steep = 0;
        if x.nbrs.is_empty() {
            x.cost = -0.01;
            return 0;
        }
        x.cost = 5e6;
        if x.class >= LOCK {
            return 3;
        }
        let mut best_avg = f32::MIN;
        for n in self.v[v].nbrs.clone() {
            let free = self.v[v].class == 0 || self.v[v].links.contains(&n);
            let Some(avg) = free.then(|| self.collapse_ok(v, n)).flatten() else {
                continue;
            };
            let c = self.melax(v, n);
            let x = &self.v[v];
            let mut take = c < x.cost;
            let mut d = None;
            if !take && c == x.cost && x.target != NONE {
                let t = &self.v[x.target];
                let nn = &self.v[n];
                if t.class < nn.class {
                    take = true;
                } else if t.class == nn.class {
                    let dd = len(sub(x.p, nn.p));
                    d = Some(dd);
                    if dd < x.dist {
                        take = true;
                    } else if dd == x.dist {
                        if avg > best_avg {
                            take = true;
                        } else if avg == best_avg {
                            let (a, b) = (nn.nbrs.len(), t.nbrs.len());
                            take = a < b
                                || (a == b && nn.tris.len() > 1 && nn.tris.len() < t.tris.len());
                        }
                    }
                }
            }
            if take {
                let dd = d.unwrap_or_else(|| len(sub(self.v[v].p, self.v[n].p)));
                let x = &mut self.v[v];
                x.cost = c;
                x.dist = dd;
                x.target = n;
                best_avg = avg;
            }
        }
        let x = &mut self.v[v];
        if x.cost == 0.0 && x.dist < 1024.0 {
            x.cost = -1024.0 + x.dist;
        }
        2
    }

    /// Collapse vertices in order of increasing cost while it is at most 2.5.
    fn collapse_all(&mut self) -> usize {
        let mut queue: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
        for v in 0..self.v.len() {
            if !self.v[v].live {
                continue;
            }
            match self.cost(v) {
                0 => self.drop_vertex(v),
                2 if self.v[v].cost <= COST => {
                    queue.entry(Key(self.v[v].cost)).or_default().push(v)
                }
                _ => {}
            }
        }
        let mut count = 0;
        while let Some(mut entry) = queue.first_entry() {
            let list = entry.get_mut();
            let mut pick = 0;
            for i in 1..list.len() {
                let (a, b) = (&self.v[list[pick]], &self.v[list[i]]);
                let class = |x: usize| if x == NONE { 0 } else { self.v[x].class };
                let (ca, cb) = (class(a.target), class(b.target));
                if ca < cb || (ca == cb && a.steep < b.steep) {
                    pick = i;
                }
            }
            let v = list.remove(pick);
            if list.is_empty() {
                entry.remove();
            }
            let tgt = self.v[v].target;
            if !self.v[v].live || tgt == NONE || !self.v[tgt].live || !self.v[v].nbrs.contains(&tgt)
            {
                continue;
            }
            let affected: Vec<(f32, usize)> = self.v[v]
                .nbrs
                .iter()
                .map(|&w| (self.v[w].cost, w))
                .collect();
            self.collapse(v, tgt);
            for (old, w) in affected {
                if self.cost(w) == 0 {
                    self.drop_vertex(w);
                }
                if w != tgt && self.v[w].class > LOCK - 1 {
                    self.v[w].class = 1;
                    self.lock_check(w);
                }
                let new = self.v[w].cost;
                if old <= COST {
                    if old == new {
                        continue;
                    }
                    if let Some(l) = queue.get_mut(&Key(old)) {
                        l.retain(|x| *x != w);
                        if l.is_empty() {
                            queue.remove(&Key(old));
                        }
                    }
                }
                if new <= COST && self.v[w].live {
                    queue.entry(Key(new)).or_default().push(w);
                }
            }
            count += 1;
        }
        count
    }

    fn drop_vertex(&mut self, v: usize) {
        self.v[v].live = false;
        self.v[v].cost = f32::MAX;
    }

    /// Move `v` to `tgt`: triangles with both go away, the rest switch to `tgt`.
    fn collapse(&mut self, v: usize, tgt: usize) {
        for t in self.v[v].tris.clone() {
            if self.has(t, tgt) {
                self.kill(t);
            }
        }
        if self.v[v].class != 0 {
            self.unlink(v, tgt);
            let was = self.v[tgt].class != 0;
            while let Some(&w) = self.v[v].links.first() {
                self.unlink(v, w);
                self.link(tgt, w);
                if !was {
                    self.v[tgt].class = self.v[tgt].class.wrapping_add(1);
                }
            }
        }
        while let Some(&t) = self.v[v].tris.first() {
            let i = self.t[t].v.iter().position(|x| *x == v).unwrap_or(0);
            self.t[t].v[i] = tgt;
            self.v[v].tris.remove(0);
            self.v[tgt].tris.push(t);
            let c = self.t[t].v;
            for x in c {
                self.nbr_remove(v, x);
                self.nbr_remove(x, v);
            }
            for i in c {
                for j in c {
                    self.nbr_add(i, j);
                }
            }
            self.normal(t);
            if self.t[t].area > 0.0 {
                self.t[t].min_angle = self.min_angle(t);
            }
            let w = self.t[t].v;
            while let Some(&d) = self.v[w[0]]
                .tris
                .iter()
                .find(|&&d| d != t && self.has(d, w[1]) && self.has(d, w[2]))
            {
                self.kill(d);
            }
        }
        self.drop_vertex(v);
        self.lock_check(tgt);
    }

    /// Diagonal flips: the pair is almost in one plane (up to 25°), the quadrilateral is convex, the new triangles are
    /// not
    /// steeper than 45°, and the smallest angle grows. Those where it grows most go first.
    fn flip_all(&mut self) -> usize {
        for t in &mut self.t {
            t.partner = NONE;
        }
        for t in self.live_tris() {
            self.best_flip(t, NONE);
        }
        let mut count = 0;
        loop {
            let mut pick = (NONE, f32::MAX);
            for t in 0..self.t.len() {
                let x = &self.t[t];
                if x.live && x.partner != NONE && x.score < pick.1 {
                    pick = (t, x.score);
                }
            }
            if pick.0 == NONE {
                break;
            }
            let t = pick.0;
            let (u, e) = (self.t[t].partner, self.t[t].edge);
            if !self.t[u].live {
                self.t[t].partner = NONE;
                continue;
            }
            self.flip(t, u, e);
            count += 1;
        }
        count
    }

    fn best_flip(&mut self, t: usize, exclude: usize) {
        let mut best = (f32::MAX, NONE, 0);
        for e in 0..3 {
            let adj = self.shared(t, e);
            let [(u, ue)] = adj[..] else { continue };
            if self.t[u].partner == t || u == exclude {
                continue;
            }
            let c = dot(self.t[t].n, self.t[u].n).clamp(-1.0, 1.0);
            if c.acos() * 57.295_776 > FLIP {
                continue;
            }
            let (a, b, ot) = self.ends(t, e);
            let (_, _, ou) = self.ends(u, ue);
            let [pa, pb, pt, pu] = [a, b, ot, ou].map(|x| self.v[x].p);
            let (n1, _) = unitize(cross(sub(pa, pt), sub(pu, pt)));
            if n1[2].acos() >= STEEP {
                continue;
            }
            let (n2, _) = unitize(cross(sub(pu, pt), sub(pb, pt)));
            if n2[2].acos() >= STEEP {
                continue;
            }
            let sa = angle(pa, pb, pt) + angle(pa, pb, pu);
            if sa >= 180.0 {
                continue;
            }
            let sb = angle(pb, pa, pt) + angle(pb, pa, pu);
            if sb >= 180.0 {
                continue;
            }
            let old = min(self.t[t].min_angle, self.t[u].min_angle);
            let (x1, x2) = (angle(pt, pa, pu), angle(pt, pb, pu));
            let (r1, r2) = (180.0 - (x1 + sa), 180.0 - (x2 + sb));
            if r1 < 0.0 || r2 < 0.0 {
                continue;
            }
            let m1 = min(min(x1, sa), r1);
            let m2 = min(min(x2, sb), r2);
            let score = old - min(m1, m2);
            if score < -1e-4 && score < best.0 {
                best = (score, u, e);
            }
        }
        if best.1 != NONE {
            let x = &mut self.t[t];
            x.score = best.0;
            x.partner = best.1;
            x.edge = best.2;
        }
    }

    fn adjacent(&self, t: usize) -> Vec<usize> {
        (0..3)
            .flat_map(|e| self.shared(t, e))
            .map(|x| x.0)
            .collect()
    }

    fn flip(&mut self, t: usize, u: usize, e: usize) {
        let (a, b, ot) = self.ends(t, e);
        let ou = self.t[u]
            .v
            .into_iter()
            .find(|x| *x != a && *x != b)
            .unwrap_or(NONE);
        if ou == NONE {
            self.t[t].partner = NONE;
            return;
        }
        let near_t = self.adjacent(t);
        let mut near_u = self.adjacent(u);
        near_u.retain(|x| *x != t);
        let one = self.triangle(ou, b, ot, 0x800);
        let two = self.triangle(ot, a, ou, 0x800);
        self.kill(t);
        self.kill(u);
        self.best_flip(one, two);
        self.best_flip(two, one);
        for x in near_t.into_iter().chain(near_u) {
            if self.t[x].live {
                self.best_flip(x, NONE);
            }
        }
    }
}

/// Intersection of segments `p`…`q` and `a`…`b` in plan (the point is on `p`…`q`, with height).
fn cross_segments(p: [f32; 3], q: [f32; 3], a: [f32; 3], b: [f32; 3]) -> Option<[f32; 3]> {
    let f9 = (p[0] - b[0]) * (q[1] - b[1]) - (q[0] - b[0]) * (p[1] - b[1]);
    let f10 = (p[0] - a[0]) * (q[1] - a[1]) - (q[0] - a[0]) * (p[1] - a[1]);
    if f10 * f9 > 0.0 {
        return None;
    }
    let f8 = (a[0] - p[0]) * (b[1] - p[1]) - (a[1] - p[1]) * (b[0] - p[0]);
    let g = (f8 + f10) - f9;
    if g * f8 >= 0.0 {
        return None;
    }
    let k = f8 / (f8 - g);
    Some([
        (q[0] - p[0]) * k + p[0],
        (q[1] - p[1]) * k + p[1],
        (q[2] - p[2]) * k + p[2],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(polys: &[Vec<[f32; 3]>]) -> Gen {
        Gen::new(polys, None)
    }
    fn live(g: &Gen) -> usize {
        g.t.iter().filter(|t| t.live).count()
    }
    fn square(x: f32, y: f32, w: f32, h: f32) -> Vec<[f32; 3]> {
        vec![
            [x, y, 0.0],
            [x + w, y, 0.0],
            [x + w, y + h, 0.0],
            [x, y + h, 0.0],
        ]
    }
    fn longest(g: &Gen) -> f32 {
        (0..g.t.len())
            .filter(|&t| g.t[t].live)
            .flat_map(|t| {
                let c = g.corners(t);
                (0..3).map(move |i| len(sub(c[i], c[(i + 1) % 3])))
            })
            .fold(0.0, f32::max)
    }
    fn area(g: &Gen) -> f32 {
        g.t.iter().filter(|t| t.live).map(|t| t.area).sum()
    }

    /// LAND height: the cell diagonal by the parity of its indices, the cell boundary included, no height beyond it.
    #[test]
    fn ground_height() {
        let lo = [4096.0, -4096.0];
        let mut h = vec![0.0; 33 * 33];
        h[33 + 1] = 128.0;
        let at = |x: f32, y: f32| ground_at(&h, lo, lo[0] + x, lo[1] + y);
        // Cell (0, 0) is even: diagonal from (0, 0) to (1, 1).
        assert_eq!(at(96.0, 32.0), Some(32.0));
        // Cell (1, 0) is odd: diagonal from the cell's (1, 0) to (0, 1).
        assert_eq!(at(160.0, 96.0), Some(96.0));
        assert_eq!(at(128.0, 128.0), Some(128.0));
        assert_eq!(at(4096.0, 4096.0), Some(0.0));
        assert_eq!(at(4096.5, 10.0), None);
        assert_eq!(at(-0.5, 10.0), None);
        h[0] = f32::NAN;
        assert_eq!(ground_at(&h, lo, lo[0] + 10.0, lo[1] + 60.0), None);
    }

    /// A buried triangle goes away if all three of its points are underground; on the ground and above, it stays.
    #[test]
    fn buried_goes() {
        let lo = [0.0, 0.0];
        let tri = |z: [f32; 3]| vec![[100.0, 100.0, z[0]], [400.0, 100.0, z[1]], [100.0, 400.0, z[2]]];
        // One vertex is deep: the "0.875 + 0.0625 + 0.0625" points of the other two are above ground at 7 and 10, below
        // at 6.
        let cases = [([-10.0; 3], false), ([0.0; 3], true), ([10.0; 3], true), ([-10.0, -10.0, 300.0], true), ([-0.1, -0.1, -0.1], false), ([-100.0, 10.0, 10.0], true), ([-100.0, 7.0, 7.0], true), ([-100.0, 6.0, 6.0], false)];
        for (z, keep) in cases {
            let mut g = Gen::new(&[tri(z)], Some((lo, [4096.0, 4096.0])));
            g.set_ground(Some(vec![0.0; 33 * 33]));
            g.clip_cell();
            assert_eq!(live(&g), usize::from(keep), "{z:?}");
            // Without LAND nothing is buried.
            let mut g = Gen::new(&[tri(z)], Some((lo, [4096.0, 4096.0])));
            g.clip_cell();
            assert_eq!(live(&g), 1);
        }
        // Heights from collision: only terrain triangles, only the cell's grid nodes.
        let mut soup = openck_world::collision::Soup::default();
        soup.push([[0.0, 0.0, 5.0], [128.0, 0.0, 6.0], [0.0, 128.0, 7.0]], None);
        soup.push([[0.0, 0.0, 99.0], [64.0, 0.0, 99.0], [0.0, 64.0, 99.0]], Some(openck_plugins::GlobalId(7)));
        soup.push([[4096.0, 4096.0, 1.0], [4224.0, 4096.0, 2.0], [4096.0, 4224.0, 3.0]], None);
        let h = ground_of(&soup, lo).unwrap();
        assert_eq!((h[0], h[1], h[33], h[33 * 33 - 1]), (5.0, 6.0, 7.0, 1.0));
        assert_eq!(h.iter().filter(|z| z.is_finite()).count(), 4);
        assert!(ground_of(&openck_world::collision::Soup::default(), lo).is_none());
    }

    /// A thin triangle goes away, the neighbour across its long edge is cut at its vertex: no T-junction, the same
    /// area.
    #[test]
    fn sliver_goes() {
        let (a, b, c, e, f) = ([0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [50.0, 80.0, 0.0], [50.0, -0.2, 0.0], [50.0, -80.0, 0.0]);
        let mut g = make(&[vec![a, b, c], vec![a, e, b], vec![a, f, e], vec![e, f, b]]);
        let before = area(&g);
        assert_eq!(g.slivers(), 1);
        let tris: Vec<[usize; 3]> = g.t.iter().filter(|t| t.live).map(|t| t.v).collect();
        assert_eq!(tris.len(), 4);
        // Edge A–B is gone: the upper triangle is cut at E.
        let at = |p: [f32; 3]| g.v.iter().position(|v| v.p == p).unwrap();
        let (ia, ib) = (at(a), at(b));
        assert!(!tris.iter().any(|t| t.contains(&ia) && t.contains(&ib)));
        assert!((area(&g) - before).abs() < 0.5, "{} {}", area(&g), before);
        // Without neighbours at the short edges, it simply goes away.
        let mut g = make(&[vec![a, b, c], vec![a, e, b]]);
        assert_eq!(g.slivers(), 1);
        assert_eq!(live(&g), 1);
        // Height 0.4 on a base of 100: ratio 0.004, but the vertex angle has cosine −0.99987, so not thin.
        let mut g = make(&[vec![a, b, c], vec![a, [50.0, -0.4, 0.0], b]]);
        assert_eq!(g.slivers(), 0);
    }

    /// T-junction: a neighbour's vertex 0.3 from a free edge cuts it; 0.7 does not.
    #[test]
    fn joint_cut() {
        for (off, cuts) in [(0.3, 1), (0.7, 0)] {
            let (a, b, c) = ([0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [50.0, 80.0, 0.0]);
            let w = [60.0, -off, 0.0];
            let mut g = make(&[vec![a, b, c], vec![a, [0.0, -50.0, 0.0], w]]);
            assert_eq!(g.joints_free(), cuts, "{off}");
            assert_eq!(live(&g), 2 + cuts);
        }
        // Inside the mesh: at edge u–v, vertex w (a neighbour of u) 0.2 from it, so the edge is cut at w.
        let (u, v, w) = ([0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [40.0, 0.2, 0.0]);
        let mut g = make(&[vec![u, v, [50.0, -60.0, 0.0]], vec![u, w, [0.0, 60.0, 0.0]], vec![w, v, [100.0, 60.0, 0.0]]]);
        assert!(g.joints_chains() >= 1);
        let at = |p: [f32; 3]| g.v.iter().position(|v| v.p == p).unwrap();
        let (iu, iv) = (at(u), at(v));
        assert!(!g.t.iter().any(|t| t.live && t.v.contains(&iu) && t.v.contains(&iv)));
    }

    /// Cut along the cell: exactly the inside part remains, no vertices beyond the boundary, and there are vertices on
    /// the
    /// boundary lines.
    #[test]
    fn clip_keeps_inside() {
        // A 300 by 300 square with a corner beyond the bottom-left corner of cell (0, 0)–(4096, 4096), and a slanted
        // triangle
        // across the right edge.
        let mut g = Gen::new(&[square(-100.0, -50.0, 300.0, 300.0), vec![[4000.0, 1000.0, 0.0], [4200.0, 1100.0, 0.0], [4050.0, 1300.0, 0.0]]], Some(([0.0, 0.0], [4096.0, 4096.0])));
        g.clip_cell();
        let inside = 200.0 * 250.0;
        // Part of the triangle inside: the line x = 4096 cuts edges (4000,1000)–(4200,1100) and
        // (4200,1100)–(4050,1300).
        let (y1, y2) = (1000.0 + 100.0 * 96.0 / 200.0, 1100.0 + 200.0 * 104.0 / 150.0);
        let q = [[4000.0f32, 1000.0], [4096.0, y1], [4096.0, y2], [4050.0, 1300.0]];
        let tri = 0.5 * (0..4).map(|i| q[i][0] * q[(i + 1) % 4][1] - q[(i + 1) % 4][0] * q[i][1]).sum::<f32>();
        let pts: Vec<[f32; 3]> = g.t.iter().filter(|t| t.live).flat_map(|t| t.v).map(|v| g.v[v].p).collect();
        assert!(pts.iter().all(|p| (0.0..=4096.0).contains(&p[0]) && (0.0..=4096.0).contains(&p[1])));
        assert!(pts.iter().any(|p| p[0] == 0.0) && pts.iter().any(|p| p[1] == 0.0) && pts.iter().any(|p| p[0] == 4096.0));
        assert!((area(&g) - inside - tri).abs() < 1.0, "{} против {}", area(&g), inside + tri);
        // Through the whole finishing too.
        let mut g = Gen::new(&[square(-100.0, -50.0, 300.0, 300.0)], Some(([0.0, 0.0], [4096.0, 4096.0])));
        g.finish();
        assert!(g.t.iter().filter(|t| t.live).flat_map(|t| t.v).all(|v| g.v[v].p[0] >= 0.0 && g.v[v].p[1] >= 0.0));
        // An interior (no cell) is not cut.
        let mut g = make(&[square(-100.0, -50.0, 300.0, 300.0)]);
        g.finish();
        assert!(g.t.iter().filter(|t| t.live).flat_map(|t| t.v).any(|v| g.v[v].p[0] < 0.0));
    }

    #[test]
    fn weld_and_fan() {
        // An octagon is a fan of six triangles; a neighbour's vertex 2 away from a shared one is welded, 3 away is not.
        let oct: Vec<[f32; 3]> = (0..8)
            .map(|i| {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                [100.0 * a.cos(), 100.0 * a.sin(), 0.0]
            })
            .collect();
        let g = make(std::slice::from_ref(&oct));
        assert_eq!((live(&g), g.v.len()), (6, 8));
        assert!(g.t.iter().all(|t| t.v[0] == 0));
        let near = |d: f32| {
            make(&[
                vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
                vec![[10.0 + d, 0.0, 0.0], [20.0, 0.0, 0.0], [20.0, 10.0, 0.0]],
            ])
            .v
            .len()
        };
        assert_eq!((near(2.0), near(3.0)), (5, 6));
        // Clockwise is flipped.
        let mut cw = square(0.0, 0.0, 10.0, 10.0);
        cw.reverse();
        assert!(make(&[cw]).t.iter().all(|t| t.n[2] > 0.99));
    }

    #[test]
    fn steep_goes() {
        let ramp = |deg: f32| {
            let h = 100.0 * deg.to_radians().tan();
            let mut g = make(&[
                square(0.0, 0.0, 100.0, 100.0),
                vec![
                    [100.0, 0.0, 0.0],
                    [200.0, 0.0, h],
                    [200.0, 100.0, h],
                    [100.0, 100.0, 0.0],
                ],
            ]);
            g.remove_steep(STEEP_REMOVE);
            live(&g)
        };
        assert_eq!((ramp(40.0), ramp(44.9), ramp(46.0)), (4, 4, 2));
    }

    #[test]
    fn long_edges_cut() {
        let mut g = make(&[square(0.0, 0.0, 256.0, 200.0)]);
        g.cut_long_edges(EDGE);
        assert!(longest(&g) <= 64.0, "{}", longest(&g));
        assert!((area(&g) - 256.0 * 200.0).abs() < 1.0);
        // A mesh without cracks: every edge has one or two triangles, and the boundary is exactly the perimeter.
        let free: f32 = (0..g.t.len())
            .filter(|&t| g.t[t].live)
            .flat_map(|t| (0..3).map(move |e| (t, e)))
            .filter(|&(t, e)| g.shared(t, e).is_empty())
            .map(|(t, e)| {
                let (a, b, _) = g.ends(t, e);
                len(sub(g.v[a].p, g.v[b].p))
            })
            .sum();
        assert!((free - 912.0).abs() < 0.5, "{free}");
    }

    #[test]
    fn thin_goes_wide_stays() {
        for (w, stays) in [(40.0, false), (100.0, true)] {
            let mut g = make(&[
                square(0.0, 0.0, 512.0, 512.0),
                vec![
                    [512.0, 200.0, 0.0],
                    [812.0, 200.0, 0.0],
                    [812.0, 200.0 + w, 0.0],
                    [512.0, 200.0 + w, 0.0],
                ],
            ]);
            // Vertices the strip shares with the square are on its edge.
            g.cut_long_edges(EDGE);
            g.remove_thin();
            let far =
                g.t.iter()
                    .filter(|t| t.live)
                    .flat_map(|t| t.v)
                    .map(|v| g.v[v].p[0])
                    .fold(0.0, f32::max);
            assert_eq!(far > 700.0, stays, "{w}: {far}");
        }
        // At the edge of an exterior cell: not touched.
        let mut g = Gen::new(
            &[square(0.0, 0.0, 40.0, 300.0)],
            Some(([0.0, 0.0], [4096.0, 4096.0])),
        );
        g.cut_long_edges(EDGE);
        g.remove_thin();
        assert!(live(&g) > 0);
    }

    #[test]
    fn flat_collapses_corners_stay() {
        // A flat 256 square: after cutting and simplification, four corners again.
        let mut g = make(&[square(0.0, 0.0, 256.0, 256.0)]);
        g.cut_long_edges(EDGE);
        let cut = live(&g);
        g.simplify();
        let used: std::collections::HashSet<usize> =
            g.t.iter().filter(|t| t.live).flat_map(|t| t.v).collect();
        assert!(
            cut > 20 && live(&g) == 2 && used.len() == 4,
            "{cut} → {} / {}",
            live(&g),
            used.len()
        );
        assert!((area(&g) - 256.0 * 256.0).abs() < 1.0);
        // A 1024 square: simplification does not create edges longer than 512.
        let mut g = make(&[square(0.0, 0.0, 1024.0, 1024.0)]);
        g.cut_long_edges(EDGE);
        g.simplify();
        assert!(longest(&g) <= 512.0 && live(&g) > 2);
        // An L-shaped area: the six corners (a 90° turn) remain.
        let l = vec![
            [0.0, 0.0, 0.0],
            [300.0, 0.0, 0.0],
            [300.0, 100.0, 0.0],
            [100.0, 100.0, 0.0],
            [100.0, 300.0, 0.0],
            [0.0, 300.0, 0.0],
        ];
        let mut g = make(std::slice::from_ref(&l));
        g.cut_long_edges(EDGE);
        g.simplify();
        let used: Vec<[f32; 3]> =
            g.t.iter()
                .filter(|t| t.live)
                .flat_map(|t| t.v)
                .map(|v| g.v[v].p)
                .collect();
        assert!(l.iter().all(|c| used.contains(c)));
        // A hill: vertices at the crease do not collapse (curvature).
        let mut g = make(&[
            vec![
                [0.0, 0.0, 0.0],
                [128.0, 0.0, 0.0],
                [128.0, 128.0, 0.0],
                [0.0, 128.0, 0.0],
            ],
            vec![
                [128.0, 0.0, 0.0],
                [256.0, 0.0, 60.0],
                [256.0, 128.0, 60.0],
                [128.0, 128.0, 0.0],
            ],
        ]);
        g.cut_long_edges(EDGE);
        g.simplify();
        let ridge =
            g.t.iter()
                .filter(|t| t.live)
                .flat_map(|t| t.v)
                .any(|v| g.v[v].p == [128.0, 0.0, 0.0]);
        assert!(ridge);
    }

    #[test]
    fn flip_raises_min_angle() {
        // A square with an unlucky diagonal after collapsing: a rhombus of two narrow triangles.
        let mut g = make(&[
            vec![[0.0, 0.0, 0.0], [100.0, -10.0, 0.0], [200.0, 0.0, 0.0]],
            vec![[0.0, 0.0, 0.0], [200.0, 0.0, 0.0], [100.0, 10.0, 0.0]],
        ]);
        let before =
            g.t.iter()
                .filter(|t| t.live)
                .map(|t| t.min_angle)
                .fold(f32::MAX, f32::min);
        assert_eq!(g.flip_all(), 1);
        let after =
            g.t.iter()
                .filter(|t| t.live)
                .map(|t| t.min_angle)
                .fold(f32::MAX, f32::min);
        assert!(after > before + 5.0, "{before} → {after}");
        // A crease above 25° is not flipped.
        let mut g = make(&[
            vec![[0.0, 0.0, 0.0], [100.0, -10.0, 0.0], [200.0, 0.0, 0.0]],
            vec![[0.0, 0.0, 0.0], [200.0, 0.0, 0.0], [100.0, 10.0, 8.0]],
        ]);
        assert_eq!(g.flip_all(), 0);
    }
}
