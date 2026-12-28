//! Cover and ledges of the built mesh (docs/formats/navmesh.md#укрытия-и-уступы). Cover rules are from the CK code, the
//! implementation is our own (ADR-0014).

use std::collections::{HashMap, HashSet};

use openck_world::collision::Soup;

use crate::Mesh;

/// Cover values at an edge: 2 is a drop-off, 4…15 the obstacle height divided by 16 (15 is "Max Cover").
pub const DROP: u16 = 2;
pub const MAX: u16 = 15;
/// Side cover: past the edge end the contour turns by at least this many degrees.
const CORNER: f32 = 50.0;

/// An obstacle is searched for behind the edge no farther than this.
const REACH: f32 = 96.0;

/// Triangles by plan cells.
pub struct Walls<'a> {
    soup: &'a Soup,
    grid: HashMap<(i32, i32), Vec<u32>>,
}

const STEP: f32 = 128.0;

impl<'a> Walls<'a> {
    pub fn new(soup: &'a Soup) -> Walls<'a> {
        let mut grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, t) in soup.triangles.iter().enumerate() {
            let key = |k: usize, f: fn(f32, f32) -> f32, s: f32| {
                (t.iter().map(|v| v[k]).fold(s, f) / STEP).floor() as i32
            };
            let (x0, x1, y0, y1) = (key(0, f32::min, f32::MAX), key(0, f32::max, f32::MIN), key(1, f32::min, f32::MAX), key(1, f32::max, f32::MIN));
            // Broken collision (NaN, infinity, a triangle spanning half the world) does not go into the grid: the cell
            // walk would be
            // endless.
            if t.iter().flatten().any(|v| !v.is_finite()) || i64::from(x1) - i64::from(x0) > 4096 || i64::from(y1) - i64::from(y0) > 4096 {
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    grid.entry((x, y)).or_default().push(i as u32);
                }
            }
        }
        Walls { soup, grid }
    }

    /// Whether a segment crosses the collision.
    pub fn blocked(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let k = |v: f32| (v / STEP).floor() as i32;
        let (x0, x1) = (k(a[0].min(b[0])), k(a[0].max(b[0])));
        let (y0, y1) = (k(a[1].min(b[1])), k(a[1].max(b[1])));
        (x0..=x1).any(|x| {
            (y0..=y1).any(|y| {
                self.grid.get(&(x, y)).is_some_and(|v| {
                    v.iter()
                        .any(|i| hit(&self.soup.triangles[*i as usize], a, b).is_some())
                })
            })
        })
    }
}

/// Möller–Trumbore: the fraction of the segment up to the intersection.
fn hit(t: &[[f32; 3]; 3], a: [f32; 3], b: [f32; 3]) -> Option<f32> {
    let s = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| a[k] - b[k]) };
    let c = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let d = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (dir, e1, e2) = (s(b, a), s(t[1], t[0]), s(t[2], t[0]));
    let q = c(dir, e2);
    let det = d(e1, q);
    if det.abs() < 1e-6 {
        return None;
    }
    let w = s(a, t[0]);
    let (u, r) = (d(w, q) / det, c(w, e1));
    let (v, k) = (d(dir, r) / det, d(e2, r) / det);
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&k)).then_some(k)
}

/// The edge's outward normal (winding is counter-clockwise: outward is to the right) and its length in plan.
fn outward(a: [f32; 3], b: [f32; 3]) -> Option<([f32; 2], f32)> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = d[0].hypot(d[1]);
    (l >= 16.0).then(|| ([d[1] / l, -d[0] / l], l))
}

/// Shorter edges are not examined.
const SHORT: f32 = 48.0;
const SEGMENT: f32 = 128.0;

impl Walls<'_> {
    /// Ray length to the first obstacle.
    fn reach(&self, a: [f32; 3], b: [f32; 3]) -> Option<f32> {
        let k = |v: f32| (v / STEP).floor() as i32;
        let mut best: Option<f32> = None;
        for x in k(a[0].min(b[0]))..=k(a[0].max(b[0])) {
            for y in k(a[1].min(b[1]))..=k(a[1].max(b[1])) {
                for t in self.grid.get(&(x, y)).into_iter().flatten() {
                    if let Some(d) = hit(&self.soup.triangles[*t as usize], a, b) {
                        best = Some(best.map_or(d, |m| m.min(d)));
                    }
                }
            }
        }
        best.map(|d| d * (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f32>().sqrt())
    }
}

/// The cover value at a point of the edge: `d` points outward.
fn probe(walls: &Walls, p: [f32; 3], d: [f32; 2]) -> u16 {
    let at = |far: f32, up: f32| [p[0] + d[0] * far, p[1] + d[1] * far, p[2] + up];
    let cap = match walls.reach(at(-SHORT, 16.0), at(-SHORT, 256.0)) {
        Some(h) => {
            let h = (h + 16.0) / 16.0;
            (if h - h.floor() >= 0.25 {
                h.ceil()
            } else {
                h.floor()
            } as u16)
                .min(MAX)
        }
        None => MAX,
    };
    let beam = |up: f32| walls.blocked(at(-SHORT, up), at(REACH, up));
    let mut v = 1;
    while v < cap && beam(8.0 + 16.0 * f32::from(v)) && beam(16.0 + 16.0 * f32::from(v)) {
        v += 1;
    }
    match v {
        _ if v == cap && cap > 8 => MAX,
        4.. => v,
        // Empty ahead and the floor is far below.
        _ if v < 2 && !walls.blocked(at(-SHORT, 96.0), at(512.0 - SHORT, 96.0 - 384.0)) => DROP,
        _ => 0,
    }
}

/// Cover by edge segments (equal, about 128 each): empty means the edge is too short.
pub fn segments(walls: &Walls, a: [f32; 3], b: [f32; 3]) -> Vec<u16> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let flat = d[0].hypot(d[1]);
    let l = flat.hypot(b[2] - a[2]);
    if l < SHORT || flat <= 0.0 || !l.is_finite() || l > 65_536.0 {
        return Vec::new();
    }
    let n = [d[1] / flat, -d[0] / flat];
    let count = (l / SEGMENT).ceil() as usize;
    let mut v: Vec<[u16; 2]> = (0..count)
        .map(|i| {
            let three = [0.5, 1.5, 2.5].map(|k| {
                let f = (i as f32 + k / 3.0) / count as f32;
                probe(walls, std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f), n)
            });
            [
                three[0].min(three[1]).min(three[2]),
                three[0].max(three[1]).max(three[2]),
            ]
        })
        .collect();
    for i in 1..v.len() {
        let (p, q) = (v[i - 1], v[i]);
        if p[0] < q[0] {
            v[i - 1][0] = p[1].min(q[0]);
        } else if q[0] < p[0] {
            v[i - 1][0] = q[1].min(p[0]);
        }
    }
    v.into_iter().map(|x| x[0]).collect()
}

/// What is behind the whole free edge: for varying cover, the smallest.
pub fn edge(walls: &Walls, a: [f32; 3], b: [f32; 3]) -> u16 {
    segments(walls, a, b).into_iter().min().unwrap_or(0)
}

/// A triangle's cover field: the low 6 bits are edge 0 (value, bit 4 is left, 5 is right), the next ones edge 1, bit 14
/// means cover is computed (set on triangles whose edge 0 or 1 is free). Edge 2 has no room: see [`turn`].
pub fn field(values: [u16; 2], free: bool) -> u16 {
    values[0] & 63 | (values[1] & 63) << 6 | if free { 0x4000 } else { 0 }
}

/// Free edges of the mesh.
fn free_edges(m: &Mesh) -> Vec<(usize, usize)> {
    let seen: HashSet<(u16, u16)> = m
        .triangles
        .iter()
        .flat_map(|t| (0..3).map(|e| (t[e], t[(e + 1) % 3])))
        .collect();
    let all = (0..m.triangles.len()).flat_map(|t| (0..3).map(move |e| (t, e)));
    all.filter(|(t, e)| !seen.contains(&(m.triangles[*t][(e + 1) % 3], m.triangles[*t][*e])))
        .collect()
}

/// A piece of this length is cut off a wall with a side; a shorter wall stays whole (with one side and with two).
const CUT: f32 = 128.0;
const WHOLE: [f32; 2] = [160.0, 288.0];

/// Fractions of the edge at which it must be cut.
fn cuts(values: &[u16], length: f32, side: u16) -> Vec<f32> {
    let n = values.len();
    if values.windows(2).any(|w| w[0] != w[1]) {
        return (1..n)
            .filter(|i| values[*i] != values[i - 1])
            .map(|i| i as f32 / n as f32)
            .collect();
    }
    if values.first() != Some(&MAX) {
        return Vec::new();
    }
    // Bit 4 is the side at the edge end, 5 at its start.
    let (end, start) = (side & 16 != 0, side & 32 != 0);
    match (start, end) {
        (true, true) if length > WHOLE[1] => vec![CUT / length, 1.0 - CUT / length],
        (true, false) if length > WHOLE[0] => vec![CUT / length],
        (false, true) if length > WHOLE[0] => vec![1.0 - CUT / length],
        _ => Vec::new(),
    }
}

/// Cut edges with varying cover: the mesh covers the same area with more triangles. Returns the number of new vertices.
pub fn split(m: &mut Mesh, soup: &Soup) -> usize {
    let walls = Walls::new(soup);
    let free = free_edges(m);
    let ends: Vec<(u16, u16)> = free
        .iter()
        .map(|e| (m.triangles[e.0][e.1], m.triangles[e.0][(e.1 + 1) % 3]))
        .collect();
    let after: HashMap<u16, u16> = ends.iter().copied().collect();
    let before: HashMap<u16, u16> = ends.iter().map(|e| (e.1, e.0)).collect();
    let mut owner: HashMap<(u16, u16), usize> = (0..m.triangles.len())
        .flat_map(|t| (0..3).map(move |e| (t, e)))
        .map(|(t, e)| ((m.triangles[t][e], m.triangles[t][(e + 1) % 3]), t))
        .collect();
    let mut added = 0;
    for (a, b) in ends {
        let pos = |m: &Mesh, i: u16| m.vertices[usize::from(i)];
        let (p, q) = (pos(m, a), pos(m, b));
        let length = (0..3).map(|k| (q[k] - p[k]).powi(2)).sum::<f32>().sqrt();
        let side = sides(
            before.get(&a).map(|i| pos(m, *i)),
            p,
            q,
            after.get(&b).map(|i| pos(m, *i)),
        );
        let mut start = a;
        for f in cuts(&segments(&walls, p, q), length, side) {
            // A vertex index is 16 bits: no more fit.
            let (Some(t), Ok(v)) = (
                owner.get(&(start, b)).copied(),
                u16::try_from(m.vertices.len()),
            ) else {
                break;
            };
            if m.triangles.len() >= usize::from(u16::MAX >> 1) {
                break;
            }
            let Some(c) = m.triangles[t]
                .iter()
                .copied()
                .find(|x| *x != start && *x != b)
            else {
                break;
            };
            m.vertices
                .push(std::array::from_fn(|k| p[k] + (q[k] - p[k]) * f));
            let new = m.triangles.len();
            m.triangles[t] = [start, v, c];
            m.triangles.push([v, b, c]);
            for (e, t) in [
                ((start, v), t),
                ((v, c), t),
                ((c, start), t),
                ((v, b), new),
                ((b, c), new),
                ((c, v), new),
            ] {
                owner.insert(e, t);
            }
            owner.remove(&(start, b));
            start = v;
            added += 1;
        }
    }
    added
}

/// Rotate triangles so that cover edges take places 0 and 1: edge 2 has no room in the cover field.
pub fn turn(m: &mut Mesh, soup: &Soup) {
    let walls = Walls::new(soup);
    let mut v = vec![[0u16; 3]; m.triangles.len()];
    for (t, e) in free_edges(m) {
        let c = m.corners(t);
        v[t][e] = edge(&walls, c[e], c[(e + 1) % 3]);
    }
    for (t, v) in m.triangles.iter_mut().zip(v) {
        // Place 2 gets the less useful edge.
        let least = (0..3).rev().min_by_key(|e| v[*e]).unwrap_or(2);
        if v[2] > 0 && v[least] < v[2] {
            t.rotate_left((least + 1) % 3);
        }
    }
}

/// Side cover of edge `ab`: left by the contour turn past `b`, right before `a`. `before` and `after` are the
/// neighbouring contour vertices.
pub fn sides(before: Option<[f32; 3]>, a: [f32; 3], b: [f32; 3], after: Option<[f32; 3]>) -> u16 {
    let corner = |p: [f32; 3], q: [f32; 3], r: [f32; 3]| {
        // Almost a U-turn: a crack, not a corner.
        let turn = -angle(p, q, r);
        (CORNER..=177.5).contains(&turn)
    };
    fn angle(p: [f32; 3], q: [f32; 3], r: [f32; 3]) -> f32 {
        let (u, w) = ([q[0] - p[0], q[1] - p[1]], [r[0] - q[0], r[1] - q[1]]);
        (u[0] * w[1] - u[1] * w[0])
            .atan2(u[0] * w[0] + u[1] * w[1])
            .to_degrees()
    }
    u16::from(after.is_some_and(|c| corner(a, b, c))) << 4
        | u16::from(before.is_some_and(|c| corner(c, a, b))) << 5
}

/// Cover of all triangles.
pub fn cover(m: &Mesh, soup: &Soup) -> Vec<u16> {
    let walls = Walls::new(soup);
    let free = free_edges(m);
    let ends = |e: &(usize, usize)| (m.triangles[e.0][e.1], m.triangles[e.0][(e.1 + 1) % 3]);
    let after: HashMap<u16, u16> = free.iter().map(ends).collect();
    let before: HashMap<u16, u16> = free.iter().map(ends).map(|(a, b)| (b, a)).collect();
    let mut v = vec![([0u16; 2], false); m.triangles.len()];
    let pos = |i: &u16| m.vertices[usize::from(*i)];
    for (t, e) in free.into_iter().filter(|x| x.1 < 2) {
        let (a, b) = ends(&(t, e));
        let x = edge(&walls, pos(&a), pos(&b));
        let s = if x > 0 {
            sides(
                before.get(&a).map(pos),
                pos(&a),
                pos(&b),
                after.get(&b).map(pos),
            )
        } else {
            0
        };
        v[t].0[e] = x | s;
        v[t].1 = true;
    }
    v.into_iter().map(|(x, f)| field(x, f)).collect()
}

/// A ledge: the upper edge (triangle, edge) and the lower one.
pub type Ledge = [(usize, usize); 2];

/// Pairs of free edges to jump down between: facing each other, no farther than 96 apart in plan, 32 to 256 apart in
/// height, with nothing in between. An edge is taken by one ledge, the nearest.
pub fn ledges(m: &Mesh, soup: &Soup) -> Vec<Ledge> {
    let walls = Walls::new(soup);
    let parts = m.parts();
    let mut list = Vec::new();
    for (t, e) in free_edges(m) {
        let c = m.corners(t);
        let (a, b) = (c[e], c[(e + 1) % 3]);
        if let Some((n, _)) = outward(a, b) {
            let mid: [f32; 3] = std::array::from_fn(|k| (a[k] + b[k]) / 2.0);
            list.push(((t, e), mid, n));
        }
    }
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let key = |v: f32| (v / STEP).floor() as i32;
    for (i, x) in list.iter().enumerate() {
        grid.entry((key(x.1[0]), key(x.1[1]))).or_default().push(i);
    }
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (i, (_, p, n)) in list.iter().enumerate() {
        for k in 0..9 {
            for &j in grid
                .get(&(key(p[0]) + k % 3 - 1, key(p[1]) + k / 3 - 1))
                .into_iter()
                .flatten()
            {
                let (o, q, w) = &list[j];
                let (dx, dy, fall) = (q[0] - p[0], q[1] - p[1], p[2] - q[2]);
                let far = dx.hypot(dy);
                let facing = n[0] * w[0] + n[1] * w[1] < -0.5;
                let ahead = dx * n[0] + dy * n[1] > -8.0;
                if !(32.0..=256.0).contains(&fall)
                    || far > 96.0
                    || !facing
                    || !ahead
                    || o.0 == list[i].0.0
                {
                    continue;
                }
                // Step over the edge at chest height and fall down.
                let over = [q[0], q[1], p[2] + 48.0];
                if walls.blocked([p[0], p[1], p[2] + 48.0], over)
                    || walls.blocked(over, [q[0], q[1], q[2] + 24.0])
                {
                    continue;
                }
                // A ledge between pieces is more needed than within one.
                let same = if parts[list[i].0.0] == parts[o.0] {
                    64.0
                } else {
                    0.0
                };
                pairs.push((far + fall * 0.5 + same, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used = vec![false; list.len()];
    let mut out = Vec::new();
    for (_, i, j) in pairs {
        if !used[i] && !used[j] {
            used[i] = true;
            used[j] = true;
            out.push([list[i].0, list[j].0]);
        }
    }
    out
}
