//! The tests of the menu NavMesh: the way an actor would go over the navmeshes, normal and with a purpose
//! (docs/ck/navmesh-edit.md#тесты-путей). The goals are the CK's.
//!
//! ⚠ The game also counts the costs of triangles (fPathPreferredCost and others), here only the length matters.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use openck_world::collision::Soup;

use super::*;

/// How far the actor runs in the tests «Dodge» and «Flee».
const FLEE: f32 = 2048.0;
/// It is content with this if there is nowhere farther.
const FLED: f32 = 256.0;
/// Cover is looked for this near.
const COVER: f32 = 1024.0;
/// Hiding nearer than this to the enemy does not count; as near as this the close point is.
const NEAR: f32 = 128.0;
/// The radius of the actor and the height of its eyes ⚠.
const BODY: f32 = 24.0;
const EYES: f32 = 112.0;
/// The lowest cover, in 16 units: one can shoot over it. Behind a higher one there must be an open side.
const LOW: u16 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavTest {
    /// From the first point to the second.
    #[default]
    Normal,
    /// To the nearest cover from an enemy at the second point.
    Cover,
    /// Away from the first point, but not farther from the second one.
    Dodge,
    /// Away from the first point.
    Flee,
    /// To where the second point is seen from.
    Sight,
    /// To a cover turned to an enemy at the second point, wherever it is.
    Hide,
    /// As near to the second point as one can get.
    Close,
    /// Straight to the second point, as far as the navmesh goes.
    Straight,
}

impl NavTest {
    /// Whether the second point is needed.
    pub fn two(self) -> bool {
        self != NavTest::Flee
    }
}

/// What a test has come to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavWay {
    pub way: Vec<[f32; 3]>,
    /// The edges crossed: what the way is pulled tight between.
    pub gates: Vec<[[f32; 3]; 2]>,
    /// The triangles looked at: the navmesh, the triangle, the way behind and the way ahead.
    pub seen: Vec<(GlobalId, usize, f32, f32)>,
    /// The way does not come to the second point.
    pub short: bool,
}

/// What is known of a triangle: how far it is, the point it is entered at, and from which triangle through which side.
type Known = (f32, [f32; 3], Option<(Node, [[f32; 3]; 2])>);

/// Triangles looked at, and the one that the search has stopped at.
struct Search {
    known: HashMap<Node, Known>,
    done: HashSet<Node>,
    goal: Option<Node>,
}

/// What a path goes through: a node is a triangle, by the numbers of the navmesh and of the triangle in it.
struct Walk {
    forms: Vec<GlobalId>,
    /// The next triangle beyond a portal or a jump is told by the FormID of its navmesh.
    links: Vec<HashMap<u32, usize>>,
    all: Vec<Geometry>,
}

type Node = (usize, usize);

fn mid(p: [[f32; 3]; 2]) -> [f32; 3] {
    std::array::from_fn(|i| (p[0][i] + p[1][i]) * 0.5)
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

/// Twice the area of a triangle seen from above; above zero if `c` is to the left of `ab`.
fn side(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

impl Walk {
    /// The triangle under or over a point: of several the nearest by height.
    fn at(&self, p: [f32; 3]) -> Option<Node> {
        let mut best: Option<(f32, Node)> = None;
        for (n, g) in self.all.iter().enumerate() {
            for (t, x) in g.triangles.iter().enumerate().filter(|(_, x)| !g.degenerate(x)) {
                let v = x.vertices.map(|v| g.vertices.get(usize::from(v)).copied().unwrap_or_default());
                let area = side(v[0], v[1], v[2]);
                let w = [side(v[1], v[2], p), side(v[2], v[0], p), side(v[0], v[1], p)];
                if area.abs() < 1e-3 || w.iter().any(|x| x / area < -1e-4) {
                    continue;
                }
                let z: f32 = (0..3).map(|i| w[i] / area * v[i][2]).sum();
                let d = (z - p[2]).abs();
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, (n, t)));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The ways out of a triangle: the edge, the next triangle, and whether it is a jump.
    fn ways(&self, (n, t): Node) -> Vec<(usize, Node, bool)> {
        let g = &self.all[n];
        (0..3)
            .filter_map(|e| match g.link_of(t, e) {
                Some(l) => {
                    let to = *self.links[n].get(&l.navmesh)?;
                    let t = usize::try_from(l.triangle).ok().filter(|t| *t < self.all[to].triangles.len())?;
                    Some((e, (to, t), l.kind == 1 || l.kind == 2))
                }
                None => usize::try_from(g.triangles[t].edges[e]).ok().filter(|k| *k < g.triangles.len()).map(|k| (e, (n, k), false)),
            })
            .collect()
    }

    fn new(session: &Session, cells: &[GlobalId]) -> Walk {
        let list: Vec<(GlobalId, usize, Geometry)> = cells
            .iter()
            .flat_map(|c| session.navmeshes_of(*c))
            .filter_map(|n| {
                let (p, r) = session.shown(n)?;
                Some((n, p, geometry_of(r).ok()??))
            })
            .collect();
        let ids: HashMap<GlobalId, usize> = list.iter().enumerate().map(|(i, x)| (x.0, i)).collect();
        let links = list
            .iter()
            .map(|(_, p, g)| {
                let edges = (0..g.triangles.len()).flat_map(|t| (0..3).filter_map(move |e| g.link_of(t, e)));
                edges.filter_map(|l| Some((l.navmesh, *ids.get(&session.set.to_global(*p, FormId(l.navmesh)))?))).collect()
            })
            .collect();
        Walk { links, forms: list.iter().map(|x| x.0).collect(), all: list.into_iter().map(|x| x.2).collect() }
    }

    fn corners(&self, (n, t): Node) -> [[f32; 3]; 3] {
        let g = &self.all[n];
        g.triangles[t].vertices.map(|v| g.vertices.get(usize::from(v)).copied().unwrap_or_default())
    }

    fn center(&self, at: Node) -> [f32; 3] {
        let c = self.corners(at);
        std::array::from_fn(|i| (c[0][i] + c[1][i] + c[2][i]) / 3.0)
    }

    /// The nearest triangles first until one is the goal; `ahead` guesses how far the goal is.
    fn search(&self, from: [f32; 3], ahead: impl Fn([f32; 3]) -> f32, mut goal: impl FnMut(Node) -> bool) -> Option<Search> {
        let start = self.at(from)?;
        // The length in tenths, so that it can be ordered.
        let key = |x: f32| (x * 10.0) as u64;
        let mut open = BinaryHeap::from([(Reverse(key(ahead(from))), start)]);
        let mut s = Search { known: HashMap::from([(start, (0.0, from, None))]), done: HashSet::new(), goal: None };
        while let Some((_, at)) = open.pop() {
            if !s.done.insert(at) {
                continue;
            }
            if goal(at) {
                s.goal = Some(at);
                break;
            }
            let (cost, place, _) = s.known[&at];
            for (e, next, jump) in self.ways(at) {
                let Ok(p) = self.all[at.0].edge_points(at.1, e) else { continue };
                let m = mid(p);
                let c = cost + far(place, m);
                if s.known.get(&next).is_none_or(|k| c < k.0) {
                    // The corners of a triangle go counterclockwise: the end of the edge is on the left of the way out.
                    let gate = if jump { [m, m] } else { [p[1], p[0]] };
                    s.known.insert(next, (c, m, Some((at, gate))));
                    open.push((Reverse(key(c + ahead(m))), next));
                }
            }
        }
        Some(s)
    }

    /// The way of a search to the triangle `at` and in it to `to`.
    fn way(&self, s: &Search, at: Node, from: [f32; 3], to: [f32; 3]) -> NavWay {
        let mut gates = Vec::new();
        let mut x = at;
        while let Some((back, edge)) = s.known[&x].2 {
            gates.push(edge);
            x = back;
        }
        gates.reverse();
        let seen = s.known.iter().map(|((n, t), k)| (self.forms[*n], *t, k.0, far(k.1, to))).collect();
        NavWay { way: tighten(from, to, &gates), gates, seen, short: false }
    }

    /// The covers of a triangle: the edge and the cover on it. The third edge has none.
    fn covers(&self, (n, t): Node) -> impl Iterator<Item = (usize, u16)> + '_ {
        let x = &self.all[n].triangles[t];
        (0..2).map(|e| (e, x.cover >> (6 * e) & 0x3F)).filter(|c| c.1 & 0xF != 0)
    }

    /// The nearest place behind a cover from `enemy`, near `from`.
    fn covered(&self, from: [f32; 3], enemy: [f32; 3]) -> Option<(Node, [f32; 3])> {
        let mut best: Option<(f32, (Node, [f32; 3]))> = None;
        for (n, g) in self.all.iter().enumerate() {
            for t in (0..g.triangles.len()).filter(|t| !g.degenerate(&g.triangles[*t])) {
                let (at, c) = ((n, t), self.corners((n, t)));
                let d = far(self.center(at), from);
                if d > COVER || best.as_ref().is_some_and(|b| b.0 <= d) {
                    continue;
                }
                for (e, bits) in self.covers(at) {
                    let high = bits & 0xF;
                    if high < LOW || high > LOW && bits & 0x30 == 0 {
                        continue;
                    }
                    let (a, b) = (c[e], c[(e + 1) % 3]);
                    let m = mid([a, b]);
                    // Inside is on the left of the edge.
                    let long = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-3);
                    let place = [m[0] - (b[1] - a[1]) / long * BODY, m[1] + (b[0] - a[0]) / long * BODY, m[2]];
                    // The cover is between the place and the enemy.
                    if side(a, b, enemy) < 0.0 && side(place, enemy, a) * side(place, enemy, b) < 0.0 {
                        best = Some((d, (at, place)));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The enemy is beyond an edge with a cover.
    fn hidden(&self, at: Node, enemy: [f32; 3]) -> bool {
        let c = self.corners(at);
        far(self.center(at), enemy) >= NEAR && self.covers(at).any(|(e, _)| side(c[e], c[(e + 1) % 3], enemy) < 0.0)
    }

    /// Straight on from triangle to triangle: the last point that is still on the navmesh, and whether it is the end.
    fn straight(&self, from: [f32; 3], to: [f32; 3]) -> Option<([f32; 3], bool)> {
        let mut at = self.at(from)?;
        let (mut last, mut seen) = (from, HashSet::new());
        while seen.insert(at) {
            let c = self.corners(at);
            if (0..3).all(|e| side(c[e], c[(e + 1) % 3], to) >= 0.0) {
                // The same place on another floor is not the end.
                let end = self.at(to) == Some(at);
                return Some((if end { to } else { last }, end));
            }
            // The edge the line goes out through: the farthest crossing of those the end is beyond.
            let out = (0..3)
                .filter_map(|e| {
                    let (a, b) = (c[e], c[(e + 1) % 3]);
                    let (s, t) = (side(a, b, from), side(a, b, to));
                    let (l, r) = (side(from, to, b), side(from, to, a));
                    (t < 0.0 && l >= 0.0 && r <= 0.0 && l > r).then(|| {
                        let k = (s / (s - t)).clamp(0.0, 1.0);
                        let along = -r / (l - r);
                        (k, e, [from[0] + (to[0] - from[0]) * k, from[1] + (to[1] - from[1]) * k, a[2] + (b[2] - a[2]) * along])
                    })
                })
                .max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, e, p)) = out else { break };
            last = p;
            let Some((_, next, _)) = self.ways(at).into_iter().find(|w| w.0 == e && !w.2) else { break };
            at = next;
        }
        Some((last, false))
    }
}

/// Pull the way through the gates (left and right ends) tight.
fn tighten(from: [f32; 3], to: [f32; 3], gates: &[[[f32; 3]; 2]]) -> Vec<[f32; 3]> {
    let gate = |i: usize| gates.get(i).copied().unwrap_or([to, to]);
    let mut out = vec![from];
    let (mut apex, mut left, mut right) = (from, from, from);
    let (mut li, mut ri) = (0, 0);
    let mut i = 0;
    while i <= gates.len() {
        let [l, r] = gate(i);
        let mut turn = None;
        if side(apex, right, r) >= 0.0 {
            if apex == right || side(apex, left, r) < 0.0 {
                (right, ri) = (r, i);
            } else {
                turn = Some((left, li));
            }
        }
        if turn.is_none() && side(apex, left, l) <= 0.0 {
            if apex == left || side(apex, right, l) > 0.0 {
                (left, li) = (l, i);
            } else {
                turn = Some((right, ri));
            }
        }
        match turn {
            Some((corner, k)) => {
                if out.last() != Some(&corner) {
                    out.push(corner);
                }
                (apex, left, right) = (corner, corner, corner);
                (li, ri) = (k, k);
                i = k + 1;
            }
            None => i += 1,
        }
    }
    if out.last() != Some(&to) {
        out.push(to);
    }
    out
}

impl Session {
    /// A test of the menu NavMesh over the navmeshes of `cells`. `None`: a point is beside the navmesh, or there is no
    /// such way.
    pub fn nav_test(&self, cells: &[GlobalId], test: NavTest, from: [f32; 3], to: [f32; 3]) -> Option<NavWay> {
        let w = Walk::new(self, cells);
        let straight = |p: [f32; 3]| far(p, to);
        let to_place = |at: Node, place: [f32; 3]| {
            let s = w.search(from, |p| far(p, place), |x| x == at)?;
            Some(w.way(&s, s.goal?, from, place))
        };
        match test {
            NavTest::Normal => to_place(w.at(to)?, to),
            NavTest::Cover => w.covered(from, to).and_then(|(at, place)| to_place(at, place)),
            NavTest::Dodge | NavTest::Flee => {
                let dodge = test == NavTest::Dodge;
                let (goal, whole) = (w.at(to).filter(|_| dodge), far(from, to));
                let fits = |x: Node| !dodge || far(w.center(x), to) <= whole;
                let s = w.search(from, |p| if dodge { straight(p) } else { 0.0 }, |x| Some(x) == goal || far(w.center(x), from) >= FLEE && fits(x))?;
                let away = |x: &Node| far(w.center(*x), from);
                let at = s.goal.or_else(|| s.done.iter().copied().filter(|x| fits(*x) && away(x) > FLED).max_by(|a, b| away(a).total_cmp(&away(b))))?;
                Some(w.way(&s, at, from, if Some(at) == goal { to } else { w.center(at) }))
            }
            NavTest::Hide => {
                let s = w.search(from, |_| 0.0, |x| w.hidden(x, to))?;
                let at = s.goal?;
                Some(w.way(&s, at, from, w.center(at)))
            }
            NavTest::Sight => {
                let soup = self.nav_walls(cells, from);
                let eye = |p: [f32; 3]| [p[0], p[1], p[2] + EYES];
                let s = w.search(from, |_| 0.0, |x| {
                    let place = if Some(x) == w.at(from) { from } else { w.center(x) };
                    far(place, from) <= FLEE && !soup.blocked(eye(place), eye(to))
                })?;
                let at = s.goal?;
                let place = if Some(at) == w.at(from) { from } else { w.center(at) };
                Some(w.way(&s, at, from, place))
            }
            NavTest::Close => {
                let near = (straight(from) * 0.8).min(NEAR);
                let close = |x: Node| far(nearest(&w.corners(x), to), to);
                let s = w.search(from, straight, |x| close(x) <= near)?;
                let at = s.goal.or_else(|| s.done.iter().copied().min_by(|a, b| close(*a).total_cmp(&close(*b))))?;
                let place = nearest(&w.corners(at), to);
                Some(NavWay { short: far(place, to) > near, ..w.way(&s, at, from, place) })
            }
            NavTest::Straight => {
                let (end, whole) = w.straight(from, to)?;
                Some(NavWay { way: vec![from, end], short: !whole, ..Default::default() })
            }
        }
    }

    /// The collision of the cells within the reach of the test of sight.
    fn nav_walls(&self, cells: &[GlobalId], from: [f32; 3]) -> Soup {
        let (mut soup, mut report) = Default::default();
        let Some(world) = &self.world else { return soup };
        let col = openck_world::collision::Collider::new(&self.set, &self.fs, world);
        for c in cells {
            let near = match world.cells.get(c).map(|c| c.kind) {
                Some(openck_world::CellKind::Exterior { x, y, .. }) => [x, y].iter().zip(from).all(|(g, p)| (p / 4096.0 - (*g as f32 + 0.5)).abs() < 0.5 + FLEE / 4096.0),
                _ => true,
            };
            if near {
                // What cannot be read hides nothing.
                let _ = col.add_refs(*c, &mut soup, &mut report);
                if let Some(openck_world::CellKind::Exterior { x, y, .. }) = world.cells.get(c).map(|c| c.kind) {
                    let _ = col.add_land(*c, x, y, &mut soup);
                }
            }
        }
        soup
    }
}

/// The point of a triangle nearest to `p` as seen from above, a little inside.
fn nearest(c: &[[f32; 3]; 3], p: [f32; 3]) -> [f32; 3] {
    let area = side(c[0], c[1], c[2]);
    if (0..3).all(|e| side(c[e], c[(e + 1) % 3], p) >= 0.0) && area > 1e-3 {
        let w = [side(c[1], c[2], p), side(c[2], c[0], p), side(c[0], c[1], p)];
        return [p[0], p[1], (0..3).map(|i| w[i] / area * c[i][2]).sum()];
    }
    let flat = |q: &[f32; 3]| (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2);
    (0..3)
        .map(|e| {
            let (a, b) = (c[e], c[(e + 1) % 3]);
            let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
            let k = ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-6);
            std::array::from_fn(|i| a[i] + d[i] * k.clamp(0.0, 1.0))
        })
        .min_by(|a, b| flat(a).total_cmp(&flat(b)))
        .unwrap_or(c[0])
}

#[cfg(test)]
mod tests {
    use openck_world::navmesh::nvnm::{Parent, Triangle};

    use super::*;

    #[test]
    fn tight_ways() {
        let p = |x: f32, y: f32| [x, y, 0.0];
        // Straight through wide gates; round a corner through a gate aside.
        assert_eq!(tighten(p(0.0, 0.0), p(30.0, 0.0), &[[p(10.0, 5.0), p(10.0, -5.0)], [p(20.0, 5.0), p(20.0, -5.0)]]), [p(0.0, 0.0), p(30.0, 0.0)]);
        assert_eq!(
            tighten(p(0.0, 0.0), p(30.0, 0.0), &[[p(10.0, 20.0), p(10.0, 10.0)], [p(20.0, 20.0), p(20.0, 10.0)]]),
            [p(0.0, 0.0), p(10.0, 10.0), p(20.0, 10.0), p(30.0, 0.0)]
        );
    }

    fn strip(cover: u16) -> Walk {
        // Ten squares of 300 in a row, two triangles each: v0 v1 / v2 v3.
        let mut g = Geometry {
            version: 12,
            crc: 0,
            parent: Parent::Cell(1),
            vertices: Vec::new(),
            triangles: Vec::new(),
            edge_links: Vec::new(),
            doors: Vec::new(),
            cover_triangles: Vec::new(),
            grid: None,
            tail: Vec::new(),
        };
        for i in 0..=10 {
            g.vertices.extend([[i as f32 * 300.0, 0.0, 0.0], [i as f32 * 300.0, 300.0, 0.0]]);
        }
        for i in 0..10i16 {
            let v = i as u16 * 2;
            let t = i * 2;
            let tri = |vertices, edges, cover| Triangle { vertices, edges, flags: 0, cover };
            g.triangles.push(tri([v, v + 2, v + 1], [-1, t + 1, if i == 0 { -1 } else { t - 1 }], if i == 3 { cover } else { 0 }));
            g.triangles.push(tri([v + 2, v + 3, v + 1], [if i == 9 { -1 } else { t + 2 }, -1, t], 0));
        }
        Walk { forms: vec![GlobalId(1)], links: vec![HashMap::new()], all: vec![g] }
    }

    #[test]
    fn straight_on() {
        let w = strip(0);
        let from = [10.0, 100.0, 0.0];
        assert_eq!(w.straight(from, [2900.0, 200.0, 0.0]), Some(([2900.0, 200.0, 0.0], true)));
        let (end, whole) = w.straight(from, [1010.0, 600.0, 0.0]).unwrap();
        assert!(!whole && (end[0] - 410.0).abs() < 1.0 && (end[1] - 300.0).abs() < 1.0, "{end:?}");
        assert!(w.straight([10.0, 500.0, 0.0], from).is_none());
    }

    #[test]
    fn covers() {
        // On the lower edge of the fourth square, a low one.
        let w = strip(LOW);
        let (from, enemy) = ([700.0, 150.0, 0.0], [1000.0, -400.0, 0.0]);
        let (at, place) = w.covered(from, enemy).unwrap();
        assert_eq!((at, place), ((0, 6), [1050.0, BODY, 0.0]));
        assert!(w.covered(from, [1000.0, 700.0, 0.0]).is_none(), "from behind");
        assert!(w.covered([2900.0, 150.0, 0.0], enemy).is_none(), "too far");
        // Higher ones need an open side.
        assert!(strip(9).covered(from, enemy).is_none());
        assert!(strip(9 | 0x10).covered(from, enemy).is_some());
        assert!(w.hidden((0, 6), enemy) && !w.hidden((0, 4), enemy));
    }

    #[test]
    fn nearest_points() {
        let c = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 100.0, 50.0]];
        assert_eq!(nearest(&c, [10.0, 20.0, 99.0]), [10.0, 20.0, 10.0]);
        assert_eq!(nearest(&c, [50.0, -30.0, 0.0]), [50.0, 0.0, 0.0]);
    }
}
