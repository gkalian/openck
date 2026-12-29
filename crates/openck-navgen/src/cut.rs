//! A generator without Recast, in the order of the CK's own one (Havok-Based Generation; docs/formats/navmesh.md): the
//! floors of the collision are cut by what stands on them, joined over steps and simplified as in [`crate::finish`].
//!
//! ⚠ The passes and the numbers are the CK's, the way of cutting is ours: a floor loses what lies under an obstacle and a
//! margin round it, where the CK cuts along the crossings and drops what is contained.

use std::collections::HashMap;

use openck_lang::pick;
use openck_world::collision::Soup;

use crate::finish::Gen;
use crate::{Area, Error, Mesh, Result, distance};

const SIDE: f64 = 4096.0;
/// Floors closer than this in height are one floor.
const SAME: f64 = 0.5;
/// How near the corners of pieces must be in plan to become one vertex.
const NEAR: f64 = 1.5;
/// Pieces smaller than this are dust.
const DUST: f64 = 1.0;
/// The side of a square of the index.
const STEP: f64 = 256.0;

/// The fields of the CK's dialog «NavMesh Generation» with its defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Walk over a grid of heights of this step instead of the floors themselves (Height Map Only).
    pub height_map: Option<f32>,
    /// Max Walkable Angle, degrees.
    pub slope: f32,
    /// Overlap Distance: this much free height is needed.
    pub height: f32,
    /// Step Collapse Height.
    pub step: f32,
    /// ⚠ Ours: the margin from walls. The CK has only the thin areas.
    pub radius: f32,
    /// Remove Thin Areas.
    pub thin: bool,
    /// Min Valid Island Area, the side of its square.
    pub island: f32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { height_map: None, slope: 45.0, height: 128.0, step: 25.0, radius: 16.0, thin: true, island: 150.0 }
    }
}

impl Settings {
    fn check(&self) -> Result<()> {
        let range = |v: f32, lo: f32, hi: f32| v >= lo && v <= hi;
        let grid = self.height_map.is_none_or(|h| range(h, 32.0, 256.0));
        if !grid || !range(self.slope, 1.0, 89.0) || !range(self.height, 32.0, 1024.0) || !range(self.step, 1.0, 128.0) || self.step >= self.height || !range(self.radius, 0.0, 128.0) || !range(self.island, 0.0, 4096.0) {
            return Err(Error::Params(pick("height grid 32…256, slope 1…89°, height 32…1024, step 1…128 and less than the height, margin 0…128, island 0…4096",
                "сетка высот 32…256, уклон 1…89°, высота 32…1024, ступень 1…128 и меньше высоты, отступ 0…128, остров 0…4096")));
        }
        Ok(())
    }
}

type P = [f64; 2];
type Poly = Vec<P>;

fn turn(a: P, b: P, c: P) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn area(p: &[P]) -> f64 {
    (1..p.len().max(1) - 1).map(|i| turn(p[0], p[i], p[i + 1])).sum::<f64>() * 0.5
}

/// The parts of a convex polygon left and right of the line from `a` to `b`.
fn cut(p: &[P], a: P, b: P) -> (Poly, Poly) {
    let long = (b[0] - a[0]).hypot(b[1] - a[1]);
    let at: Vec<f64> = p.iter().map(|q| turn(a, b, *q) / long).map(|d| if d.abs() < 1e-6 { 0.0 } else { d }).collect();
    let (mut left, mut right) = (Poly::new(), Poly::new());
    for i in 0..p.len() {
        let j = (i + 1) % p.len();
        if at[i] >= 0.0 {
            left.push(p[i]);
        }
        if at[i] <= 0.0 {
            right.push(p[i]);
        }
        if at[i] * at[j] < 0.0 {
            let k = at[i] / (at[i] - at[j]);
            let m = [p[i][0] + (p[j][0] - p[i][0]) * k, p[i][1] + (p[j][1] - p[i][1]) * k];
            left.push(m);
            right.push(m);
        }
    }
    (left, right)
}

fn bounds(p: &[P]) -> [f64; 4] {
    p.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])])
}

fn apart(a: [f64; 4], b: [f64; 4]) -> bool {
    a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1]
}

/// Take a convex polygon, corners counterclockwise, out of the pieces.
fn subtract(pieces: &mut Vec<Poly>, q: &[P]) {
    let box_q = bounds(q);
    let mut out = Vec::with_capacity(pieces.len());
    for p in pieces.drain(..) {
        if apart(bounds(&p), box_q) {
            out.push(p);
            continue;
        }
        let (mut rest, mut kept) = (p.clone(), Vec::new());
        for i in 0..q.len() {
            let (inside, outside) = cut(&rest, q[i], q[(i + 1) % q.len()]);
            rest = inside;
            if rest.len() < 3 || area(&rest) < DUST {
                rest.clear();
                break;
            }
            if outside.len() >= 3 && area(&outside) > 1e-3 {
                kept.push(outside);
            }
        }
        // Not touched: it stays whole.
        if rest.is_empty() { out.push(p) } else { out.append(&mut kept) }
    }
    *pieces = out;
}

/// The convex hull, counterclockwise.
fn hull(mut p: Vec<P>) -> Poly {
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let half = |it: &mut dyn Iterator<Item = P>| {
        let mut h: Poly = Vec::new();
        for q in it {
            while h.len() >= 2 && turn(h[h.len() - 2], h[h.len() - 1], q) <= 1e-9 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
        h
    };
    let mut out = half(&mut p.iter().copied());
    out.extend(half(&mut p.iter().rev().copied()));
    out
}

/// A shape with a margin round it, square along its longest side with a right angle: halves of a rectangle then give the
/// rectangle with its margin. Without right angles, along the longest side.
fn widened(p: &[P], r: f64) -> Poly {
    let n = p.len();
    let side = |i: usize| {
        let (a, b) = (p[i % n], p[(i + 1) % n]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0].hypot(d[1]).max(1e-9);
        (l, [d[0] / l, d[1] / l])
    };
    let mut best = (false, 1e-6, [1.0, 0.0]);
    for i in 0..n {
        let ((l, d), (m, e)) = (side(i), side(i + 1));
        let square = l > 1.0 && m > 1.0 && (d[0] * e[0] + d[1] * e[1]).abs() < 0.02;
        let (l, d) = if square && m > l { (m, e) } else { (l, d) };
        if (square, l) > (best.0, best.1) {
            best = (square, l, d);
        }
    }
    let along = best.2;
    let (u, v) = ([along[0] * r, along[1] * r], [-along[1] * r, along[0] * r]);
    let around = |q: &P| [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(a, b)| [q[0] + u[0] * a + v[0] * b, q[1] + u[1] * a + v[1] * b]);
    hull(p.iter().flat_map(around).collect())
}

/// A triangle of the collision; `floor` is its plane if it can be walked on: z = f0·x + f1·y + f2.
struct Tri {
    p: [[f64; 3]; 3],
    floor: Option<[f64; 3]>,
    around: [f64; 4],
}

impl Tri {
    fn new(t: &[[f32; 3]; 3], slope: f64) -> Option<Tri> {
        let mut p = t.map(|v| v.map(f64::from));
        let plan = p.map(|v| [v[0], v[1]]);
        let twice = turn(plan[0], plan[1], plan[2]);
        // Collision may be wound any way: the slope is taken by its size.
        if twice < 0.0 {
            p.swap(1, 2);
        }
        let d = |i: usize| [p[i][0] - p[0][0], p[i][1] - p[0][1], p[i][2] - p[0][2]];
        let (a, b) = (d(1), d(2));
        let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l < 1e-3 {
            return None;
        }
        let floor = (n[2] / l >= slope.to_radians().cos() - 1e-9 && n[2] > DUST).then(|| {
            let (x, y) = (-n[0] / n[2], -n[1] / n[2]);
            [x, y, p[0][2] - x * p[0][0] - y * p[0][1]]
        });
        Some(Tri { p, floor, around: bounds(&plan) })
    }

    /// The part whose height over a plane is between `lo` and `hi`, in plan. It may be a line: a wall.
    fn over(&self, f: [f64; 3], lo: f64, hi: f64) -> Poly {
        let mut p: Vec<([f64; 2], f64)> = self.p.iter().map(|v| ([v[0], v[1]], v[2] - (f[0] * v[0] + f[1] * v[1] + f[2]))).collect();
        for (limit, sign) in [(lo, 1.0), (hi, -1.0)] {
            let mut out = Vec::with_capacity(p.len() + 1);
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                let (x, y) = ((a.1 - limit) * sign, (b.1 - limit) * sign);
                if x >= 0.0 {
                    out.push(a);
                }
                if x * y < 0.0 {
                    let k = x / (x - y);
                    out.push(([a.0[0] + (b.0[0] - a.0[0]) * k, a.0[1] + (b.0[1] - a.0[1]) * k], a.1 + (b.1 - a.1) * k));
                }
            }
            p = out;
        }
        p.into_iter().map(|x| x.0).collect()
    }
}

/// Which triangles are near a place.
struct Near {
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl Near {
    fn squares(b: [f64; 4], r: f64) -> impl Iterator<Item = (i32, i32)> {
        let k = |v: f64| (v / STEP).floor() as i32;
        let (x, y) = ((k(b[0] - r), k(b[2] + r)), (k(b[1] - r), k(b[3] + r)));
        (x.0..=x.1).flat_map(move |i| (y.0..=y.1).map(move |j| (i, j)))
    }

    fn new(t: &[Tri]) -> Near {
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, t) in t.iter().enumerate() {
            for c in Near::squares(t.around, 0.0) {
                cells.entry(c).or_default().push(i as u32);
            }
        }
        Near { cells }
    }

    fn find(&self, b: [f64; 4], r: f64) -> Vec<u32> {
        let mut out: Vec<u32> = Near::squares(b, r).filter_map(|c| self.cells.get(&c)).flatten().copied().collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Floors as a grid of the highest things there are, as Height Map Only takes them.
fn height_map(soup: &Soup, corner: [f64; 2], size: [f64; 2], step: f64) -> Vec<[[f32; 3]; 3]> {
    let n = size.map(|s| ((s / step).ceil() as usize).clamp(1, 256));
    let at = |i: usize, k: usize| (corner[k] + i as f64 * step).min(corner[k] + size[k]) as f32;
    let node = |x: usize, y: usize| {
        let (x, y) = (at(x, 0), at(y, 1));
        // On the very border both sides answer; a gap of a hair must not make a hole.
        let z = [(0.0, 0.0), (0.05, 0.05), (-0.05, -0.05)].iter().flat_map(|(a, b)| soup.heights(x + a, y + b)).map(|h| h.0).reduce(f32::max)?;
        Some([x, y, z])
    };
    let grid: Vec<Option<[f32; 3]>> = (0..=n[0]).flat_map(|x| (0..=n[1]).map(move |y| (x, y))).map(|(x, y)| node(x, y)).collect();
    let g = |x: usize, y: usize| grid[x * (n[1] + 1) + y];
    let mut out = Vec::new();
    for (x, y) in (0..n[0]).flat_map(|x| (0..n[1]).map(move |y| (x, y))) {
        let c = [g(x, y), g(x + 1, y), g(x + 1, y + 1), g(x, y + 1)];
        let normal = |t: [[f32; 3]; 3]| {
            let [a, b, c] = t.map(glam::Vec3::from);
            (b - a).cross(c - a).normalize_or_zero()
        };
        let tri = |i: [usize; 3]| Some([c[i[0]]?, c[i[1]]?, c[i[2]]?]);
        let ways = [[[0, 1, 2], [0, 2, 3]], [[1, 2, 3], [1, 3, 0]]].map(|w| w.map(tri));
        // The diagonal along which the two halves are more alike; the first if it is flat.
        let alike = ways.map(|w| match w {
            [Some(a), Some(b)] => normal(a).dot(normal(b)),
            _ => -1.0,
        });
        let first = alike[0] + 1e-4 >= 1.0 || alike[0] >= alike[1];
        out.extend(ways[usize::from(!first)].iter().flatten());
    }
    out
}

/// Build the mesh of a cell. `seeds` are where walking starts from: what cannot be reached from them is dropped.
pub fn build_cut(soup: &Soup, area_of: Area, seeds: &[[f32; 3]], s: &Settings) -> Result<Mesh> {
    s.check()?;
    let cell = match area_of {
        Area::All => None,
        Area::Cell { x, y } => Some([f64::from(x) * SIDE, f64::from(y) * SIDE]),
    };
    let slope = f64::from(s.slope);
    let (step, high, radius) = (f64::from(s.step), f64::from(s.height), f64::from(s.radius));
    let all: Vec<Tri> = soup.triangles.iter().filter_map(|t| Tri::new(t, slope)).collect();
    let grid = s.height_map.map(|h| {
        let b = all.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, t| [b[0].min(t.around[0]), b[1].min(t.around[1]), b[2].max(t.around[2]), b[3].max(t.around[3])]);
        let (corner, size) = cell.map_or(([b[0], b[1]], [b[2] - b[0], b[3] - b[1]]), |c| (c, [SIDE; 2]));
        let flat = if all.is_empty() { Vec::new() } else { height_map(soup, corner, size, f64::from(h)) };
        flat.iter().filter_map(|t| Tri::new(t, slope)).collect::<Vec<Tri>>()
    });
    let near = Near::new(&all);
    let floors = grid.as_ref().unwrap_or(&all);
    // Pieces of floors with their heights.
    let mut pieces: Vec<Vec<[f64; 3]>> = Vec::new();
    for (i, t) in floors.iter().enumerate() {
        let Some(f) = t.floor else { continue };
        let mut mine: Vec<Poly> = vec![t.p.iter().map(|v| [v[0], v[1]]).collect()];
        if let Some(c) = cell {
            let corners = [c, [c[0] + SIDE, c[1]], [c[0] + SIDE, c[1] + SIDE], [c[0], c[1] + SIDE]];
            for k in 0..4 {
                mine = mine.iter().map(|p| cut(p, corners[k], corners[(k + 1) % 4]).0).filter(|p| p.len() >= 3 && area(p) > DUST).collect();
            }
        }
        for j in near.find(t.around, radius) {
            if mine.is_empty() {
                break;
            }
            let o = &all[j as usize];
            // Another floor over this one, no higher than a step: the upper one is walked on. Of two in one place the first.
            if grid.is_none() && j as usize != i && o.floor.is_some() {
                let shade = o.over(f, if (j as usize) < i { -SAME } else { SAME }, step);
                if shade.len() >= 3 && area(&shade) > DUST {
                    subtract(&mut mine, &shade);
                }
            }
            let wall = o.over(f, step, high);
            if !wall.is_empty() {
                let q = widened(&wall, radius.max(0.1));
                if q.len() >= 3 {
                    subtract(&mut mine, &q);
                }
            }
        }
        let z = |p: &P| [p[0], p[1], f[0] * p[0] + f[1] * p[1] + f[2]];
        pieces.extend(mine.iter().map(|p| p.iter().map(z).collect()));
    }
    let (points, triangles) = joined(pieces, step);
    let kept = reached(&points, triangles, seeds, high);
    let polygons: Vec<Vec<[f32; 3]>> = kept.iter().map(|t| t.iter().map(|v| points[*v]).collect()).collect();
    let bounds = cell.map(|c| (c.map(|v| v as f32), c.map(|v| (v + SIDE) as f32)));
    let mut g = Gen::new(&polygons, bounds);
    drop(polygons);
    g.simplify();
    if s.thin {
        g.remove_thin();
    }
    if g.vertices() > usize::from(u16::MAX) {
        return Err(Error::Many(g.vertices()));
    }
    let mut m = g.mesh();
    crate::build::manifold(&mut m);
    islands(&mut m, s.island * s.island);
    Ok(m)
}

/// Pieces as triangles over common vertices: a corner on another's side divides it, and corners over each other within a
/// step become one, so that stairs are walked.
fn joined(mut pieces: Vec<Vec<[f64; 3]>>, step: f64) -> (Vec<[f32; 3]>, Vec<[usize; 3]>) {
    const FINE: f64 = 64.0;
    let key = |v: f64| (v / FINE).floor() as i32;
    let mut corners: HashMap<(i32, i32), Vec<[f64; 3]>> = HashMap::new();
    for v in pieces.iter().flatten() {
        corners.entry((key(v[0]), key(v[1]))).or_default().push(*v);
    }
    for list in corners.values_mut() {
        list.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
        list.dedup();
    }
    for p in &mut pieces {
        let mut out: Vec<[f64; 3]> = Vec::with_capacity(p.len());
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            out.push(a);
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let long = d[0].hypot(d[1]);
            if long < NEAR * 2.0 {
                continue;
            }
            let mut on: Vec<f64> = Vec::new();
            for x in key(a[0].min(b[0]) - 1.0)..=key(a[0].max(b[0]) + 1.0) {
                for y in key(a[1].min(b[1]) - 1.0)..=key(a[1].max(b[1]) + 1.0) {
                    for v in corners.get(&(x, y)).into_iter().flatten() {
                        let e = [v[0] - a[0], v[1] - a[1]];
                        let along = (e[0] * d[0] + e[1] * d[1]) / long;
                        let aside = (e[0] * d[1] - e[1] * d[0]) / long;
                        if along > NEAR && along < long - NEAR && aside.abs() < SAME && (a[2] + d[2] * along / long - v[2]).abs() <= step {
                            on.push(along);
                        }
                    }
                }
            }
            on.sort_by(f64::total_cmp);
            on.dedup_by(|x, y| *x - *y < NEAR);
            out.extend(on.iter().map(|k| std::array::from_fn(|i| a[i] + d[i] * k / long)));
        }
        *p = out;
    }
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut at: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let small = |v: f64| (v / 4.0).floor() as i32;
    let mut order: Vec<(usize, usize)> = pieces.iter().enumerate().flat_map(|(i, p)| (0..p.len()).map(move |k| (i, k))).collect();
    // From above: a flight becomes a slope over its edges, and not under them.
    order.sort_by(|a, b| pieces[b.0][b.1][2].total_cmp(&pieces[a.0][a.1][2]));
    let mut ids: Vec<Vec<usize>> = pieces.iter().map(|p| vec![usize::MAX; p.len()]).collect();
    for (i, k) in order {
        let v = pieces[i][k];
        let (x, y) = (small(v[0]), small(v[1]));
        let mut best: Option<(f64, usize)> = None;
        for c in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (x + a, y + b))) {
            for &n in at.get(&c).into_iter().flatten() {
                let p = points[n];
                let d = (p[0] - v[0]).hypot(p[1] - v[1]);
                // Of several over each other the nearest in height.
                let far = d + (p[2] - v[2]).abs();
                if d < NEAR && (p[2] - v[2]).abs() <= step && best.is_none_or(|b| far < b.0) {
                    best = Some((far, n));
                }
            }
        }
        ids[i][k] = best.map_or_else(
            || {
                points.push(v);
                at.entry((x, y)).or_default().push(points.len() - 1);
                points.len() - 1
            },
            |b| b.1,
        );
    }
    let mut triangles = Vec::new();
    for ring in &mut ids {
        ring.dedup();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        match ring[..] {
            [a, b, c] => triangles.push([a, b, c]),
            // Round the middle: corners on the sides would give flat triangles from any of them.
            [_, _, _, _, ..] => {
                let n = ring.len() as f64;
                let mid = ring.iter().fold([0.0; 3], |m, v| std::array::from_fn(|k| m[k] + points[*v][k] / n));
                points.push(mid);
                let mid = points.len() - 1;
                triangles.extend((0..ring.len()).map(|i| [mid, ring[i], ring[(i + 1) % ring.len()]]));
            }
            _ => {}
        }
    }
    (points.into_iter().map(|p| p.map(|v| v as f32)).collect(), triangles)
}

/// The triangles that can be walked to from the seeds; all of them if no seed is over the mesh.
fn reached(points: &[[f32; 3]], triangles: Vec<[usize; 3]>, seeds: &[[f32; 3]], high: f64) -> Vec<[usize; 3]> {
    const REACH: f32 = 96.0;
    let mut edges: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut near: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let key = |v: f32| (f64::from(v) / STEP).floor() as i32;
    for (i, t) in triangles.iter().enumerate() {
        for e in 0..3 {
            let (a, b) = (t[e], t[(e + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(i);
        }
        let c = t.map(|v| points[v]);
        let of = |k: usize| (c.iter().map(|p| p[k]).fold(f32::MAX, f32::min), c.iter().map(|p| p[k]).fold(f32::MIN, f32::max));
        let (x, y) = (of(0), of(1));
        for i2 in key(x.0)..=key(x.1) {
            for j in key(y.0)..=key(y.1) {
                near.entry((i2, j)).or_default().push(i);
            }
        }
    }
    let mut seen = vec![false; triangles.len()];
    let mut open = Vec::new();
    for s in seeds {
        // Furniture stands in its own margin: the floor beside it counts.
        let mut best: Option<(f32, usize)> = None;
        for c in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (key(s[0]) + a, key(s[1]) + b))) {
            for &t in near.get(&c).into_iter().flatten() {
                let [plan, up] = distance(triangles[t].map(|v| points[v]), *s);
                if plan <= REACH && f64::from(up.abs()) <= high && best.is_none_or(|b| plan + up.abs() < b.0) {
                    best = Some((plan + up.abs(), t));
                }
            }
        }
        if let Some((_, t)) = best.filter(|b| !seen[b.1]) {
            seen[t] = true;
            open.push(t);
        }
    }
    if open.is_empty() {
        return triangles;
    }
    while let Some(t) = open.pop() {
        for e in 0..3 {
            let (a, b) = (triangles[t][e], triangles[t][(e + 1) % 3]);
            for &n in &edges[&(a.min(b), a.max(b))] {
                if !seen[n] {
                    seen[n] = true;
                    open.push(n);
                }
            }
        }
    }
    triangles.into_iter().zip(seen).filter(|x| x.1).map(|x| x.0).collect()
}

/// Remove Islands: pieces smaller than `least`.
pub(crate) fn islands(m: &mut Mesh, least: f32) {
    let parts = m.parts();
    let mut size: HashMap<usize, f32> = HashMap::new();
    for (t, p) in parts.iter().enumerate() {
        let [a, b, c] = m.corners(t).map(glam::Vec3::from);
        *size.entry(*p).or_default() += (b - a).cross(c - a).length() * 0.5;
    }
    let mut i = 0;
    m.triangles.retain(|_| {
        i += 1;
        size[&parts[i - 1]] >= least
    });
    let mut at = vec![u16::MAX; m.vertices.len()];
    let mut used = Vec::new();
    for v in m.triangles.iter_mut().flatten() {
        let old = usize::from(*v);
        if at[old] == u16::MAX {
            at[old] = used.len() as u16;
            used.push(m.vertices[old]);
        }
        *v = at[old];
    }
    m.vertices = used;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(s: &mut Soup, c: [[f32; 3]; 4]) {
        s.push([c[0], c[1], c[2]], None);
        s.push([c[0], c[2], c[3]], None);
    }

    fn slab(s: &mut Soup, lo: [f32; 3], hi: [f32; 3]) {
        let v = |x: usize, y: usize, z: usize| [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]];
        quad(s, [v(0, 0, 1), v(1, 0, 1), v(1, 1, 1), v(0, 1, 1)]);
        quad(s, [v(0, 0, 0), v(0, 1, 0), v(1, 1, 0), v(1, 0, 0)]);
        quad(s, [v(0, 0, 0), v(1, 0, 0), v(1, 0, 1), v(0, 0, 1)]);
        quad(s, [v(1, 1, 0), v(0, 1, 0), v(0, 1, 1), v(1, 1, 1)]);
        quad(s, [v(0, 1, 0), v(0, 0, 0), v(0, 0, 1), v(0, 1, 1)]);
        quad(s, [v(1, 0, 0), v(1, 1, 0), v(1, 1, 1), v(1, 0, 1)]);
    }

    fn size(m: &Mesh) -> f32 {
        (0..m.triangles.len()).map(|t| { let [a, b, c] = m.corners(t).map(glam::Vec3::from); (b - a).cross(c - a).z * 0.5 }).sum()
    }

    #[test]
    fn a_pillar_a_table_and_a_box() {
        let mut s = Soup::default();
        slab(&mut s, [0.0, 0.0, -20.0], [1000.0, 1000.0, 0.0]);
        let set = Settings { radius: 16.0, ..Default::default() };
        let m = build_cut(&s, Area::All, &[], &set).unwrap();
        assert!((size(&m) - 1e6).abs() < 1.0 && m.triangles.len() == 2, "{} {}", size(&m), m.triangles.len());
        // A pillar takes its square with the margin.
        slab(&mut s, [400.0, 400.0, 0.0], [500.0, 500.0, 300.0]);
        let m = build_cut(&s, Area::All, &[[50.0, 50.0, 0.0]], &set).unwrap();
        assert!((size(&m) - (1e6 - 132.0 * 132.0)).abs() < 50.0, "{}", size(&m));
        assert_eq!(m.parts().iter().collect::<std::collections::HashSet<_>>().len(), 1);
        // The top of the pillar is not reached; without seeds it stays, but is an island.
        let m = build_cut(&s, Area::All, &[], &set).unwrap();
        assert!(m.vertices.iter().all(|v| v[2] < 1.0));
        // Under a table one does not walk, over a threshold one does.
        slab(&mut s, [700.0, 100.0, 70.0], [800.0, 300.0, 80.0]);
        slab(&mut s, [100.0, 700.0, 0.0], [300.0, 800.0, 10.0]);
        let m = build_cut(&s, Area::All, &[[50.0, 50.0, 0.0]], &set).unwrap();
        assert!((size(&m) - (1e6 - 132.0 * 132.0 - 132.0 * 232.0)).abs() < 100.0, "{}", size(&m));
    }

    #[test]
    fn stairs_are_walked() {
        let mut s = Soup::default();
        slab(&mut s, [0.0, 0.0, -20.0], [400.0, 300.0, 0.0]);
        for i in 0..10 {
            let x = 400.0 + i as f32 * 32.0;
            slab(&mut s, [x, 0.0, -20.0], [x + 32.0, 300.0, 20.0 * (i + 1) as f32]);
        }
        slab(&mut s, [720.0, 0.0, 100.0], [1100.0, 300.0, 200.0]);
        let m = build_cut(&s, Area::All, &[[50.0, 50.0, 0.0]], &Settings::default()).unwrap();
        assert!(m.vertices.iter().any(|v| v[2] > 199.0 && v[0] > 1000.0), "{m:?}");
        assert_eq!(m.parts().iter().collect::<std::collections::HashSet<_>>().len(), 1);
        // A step too high stops.
        let m = build_cut(&s, Area::All, &[[50.0, 50.0, 0.0]], &Settings { step: 15.0, ..Default::default() }).unwrap();
        assert!(m.vertices.iter().all(|v| v[2] < 1.0));
    }

    #[test]
    fn heights_of_a_cell() {
        let mut s = Soup::default();
        quad(&mut s, [[-500.0, -500.0, 0.0], [5000.0, -500.0, 0.0], [5000.0, 5000.0, 0.0], [-500.0, 5000.0, 0.0]]);
        slab(&mut s, [1000.0, 1000.0, 0.0], [1300.0, 1300.0, 500.0]);
        for h in [None, Some(64.0)] {
            let m = build_cut(&s, Area::Cell { x: 0, y: 0 }, &[[100.0, 100.0, 0.0]], &Settings { height_map: h, ..Default::default() }).unwrap();
            let all = 4096.0f32 * 4096.0;
            assert!(size(&m) < all - 300.0 * 300.0 && size(&m) > all - 520.0 * 520.0, "{h:?} {}", size(&m));
            assert!(m.vertices.iter().all(|v| (0.0..=4096.0).contains(&v[0]) && v[2] < 1.0));
        }
        assert!(build_cut(&s, Area::All, &[], &Settings { slope: 0.0, ..Default::default() }).is_err());
        assert!(build_cut(&Soup::default(), Area::All, &[], &Settings { height_map: Some(64.0), ..Default::default() }).unwrap().triangles.is_empty());
    }
}
