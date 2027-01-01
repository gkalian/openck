//! Navmesh editing over the Render Window: the mode, its mouse, keys and dialogs (docs/ck/navmesh-edit.md). Its toolbar is
//! a window of its own ([`crate::commands::NAVMESH`]).

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{self, Key, PointerButton, Pos2};
use glam::Vec3;
use openck_plugins::GlobalId;
use openck_session::{BaseKind, EdgeCover, NavCorner, NavDone, NavEdge, NavFlag, NavHow, NavPass, NavTest, NavWay, SceneNavmesh, Session};

use super::gizmo::{Screen, segment_distance};
use super::{CTRL, Drag, Mods, Outcome, PLAIN, RenderWindow, moves};
use crate::dock;
use crate::i18n::tl;
use crate::render::pick::Ray;
use crate::render::{Face, Line, Renderer};

/// The mesh is drawn above the floor it lies on.
const LIFT: f32 = 4.0;
/// How near the pointer takes a vertex or an edge, points.
const REACH: f32 = 8.0;
/// How far under what is seen the mesh still answers to the pointer.
const DEPTH: f32 = 64.0;
/// The CK drops a vertex from this height above it.
const DROP: f32 = 32.0;
const FAR: f32 = 60_000.0;

// ⚠ Ours: the colours of the CK are not read from it.
const PLAIN_FACE: [u8; 4] = [200, 70, 60, 80];
const PREFERRED: [u8; 4] = [70, 200, 70, 95];
const WATER: [u8; 4] = [60, 110, 240, 95];
const NO_LARGE: [u8; 4] = [240, 150, 40, 95];
const DOOR: [u8; 4] = [235, 215, 60, 110];
const CHOSEN: [u8; 4] = [255, 255, 130, 150];
const INNER: [u8; 4] = [120, 40, 35, 200];
const FREE: [u8; 4] = [255, 255, 255, 230];
const PORTAL: [u8; 4] = [60, 230, 120, 255];
const LEDGE: [u8; 4] = [230, 80, 230, 255];
const POINT: [u8; 4] = [255, 160, 90, 255];
const LOOSE: [u8; 4] = [120, 230, 255, 255];
const HOT: [u8; 4] = [255, 255, 60, 255];
const COVER: [u8; 4] = [255, 130, 0, 255];
const WAY: [u8; 4] = [80, 255, 80, 255];

/// What the pointer selects: in the CK each is switched by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Kinds {
    triangles: bool,
    vertices: bool,
    edges: bool,
}

impl Default for Kinds {
    fn default() -> Self {
        Kinds { triangles: true, vertices: false, edges: false }
    }
}

/// The actions of the mode, by a key, a button or the menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NavAct {
    Triangles,
    Vertices,
    Edges,
    Standard,
    OnTop,
    Only,
    /// The next of the three looks.
    NextLook,
    Create,
    Flood,
    Inverse,
    Water,
    Preferred,
    NoLarge,
    Drop,
    Rotate,
    Merge,
    Delete,
    Deselect,
    Finalize,
    Cover,
    /// Open the dialog.
    Generate,
    /// The same without Recast.
    GenerateOwn,
    Advanced,
    /// Open the dialog.
    Find,
    MarkWater,
    Hide,
    Unhide,
    Focus,
    /// Show the cover on the edges.
    DrawCover,
    /// Open the dialog of the cover of an edge.
    EdgeCover,
    ClearComputed,
    ClearCover,
    RemoveCell,
    Separate,
    SetAuto,
    ClearAuto,
    /// Show the way between two clicks.
    Path(NavTest),
    /// What is seen of a test.
    Paint(Paint),
    /// Generation on the selected references.
    GenerateOn,
}

/// What the test of a path shows besides the way.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Paint {
    #[default]
    Way,
    /// The triangles by the way behind them, ahead of them, and both.
    Cost,
    Heuristic,
    Fitness,
    /// The edges the way is pulled tight between.
    Gates,
}

/// The CK's draw modes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum See {
    #[default]
    Normal,
    /// The navmesh over everything.
    Through,
    /// The navmesh alone.
    Only,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Point {
    At(GlobalId, usize),
    /// Among [`NavEdit::free`].
    Free(usize),
}

type Tri = (GlobalId, usize);
type Edge = (GlobalId, usize, usize);

pub(super) struct NavDrag {
    /// The points and where they were, world coordinates.
    from: Vec<(Point, [f32; 3])>,
    grabbed: Vec3,
    upright: bool,
    start: f32,
}

#[derive(Default)]
struct PathTest {
    kind: NavTest,
    from: Option<[f32; 3]>,
    /// The second click.
    to: Option<[f32; 3]>,
    done: Option<NavWay>,
}

#[derive(Default)]
pub(super) struct NavEdit {
    pub(super) on: bool,
    kinds: Kinds,
    see: See,
    meshes: Vec<SceneNavmesh>,
    /// The scene the meshes were read with.
    read: Option<u64>,
    points: Vec<Point>,
    tris: Vec<Tri>,
    edges: Vec<Edge>,
    /// Vertices that no triangle has yet, world coordinates. The plugin does not know of them.
    free: Vec<[f32; 3]>,
    hidden: BTreeSet<Tri>,
    pub(super) drag: Option<NavDrag>,
    number: usize,
    /// The dialog «Select Triangle»; `Some(true)` when it has just been opened.
    find: Option<bool>,
    /// The dialog of generation: the cell and the parameters.
    generate: Option<(GlobalId, NavHow)>,
    /// The window of the passes: the numbers they take, in the order of [`NavPass::ALL`].
    advanced: Option<[f32; NavPass::ALL.len()]>,
    show_cover: bool,
    /// The dialog of the cover of an edge; `None` inside for no cover.
    cover: Option<(Edge, Option<EdgeCover>)>,
    /// The test of a path: where it begins, and the way.
    test: Option<PathTest>,
    paint: Paint,
    /// The references the open dialog of generation is for; empty: the cell.
    only: Vec<GlobalId>,
    /// What the last action has come to; `true` for an error.
    note: Option<(String, bool)>,
}

impl NavEdit {
    /// The settings outlive the session, its forms do not.
    pub(super) fn kept(self) -> NavEdit {
        NavEdit { on: self.on, kinds: self.kinds, see: self.see, show_cover: self.show_cover, paint: self.paint, ..Default::default() }
    }

    fn mesh(&self, g: GlobalId) -> Option<&SceneNavmesh> {
        self.meshes.iter().find(|m| m.form == g)
    }

    fn place(&self, p: Point) -> Option<[f32; 3]> {
        match p {
            Point::At(g, v) => self.mesh(g)?.vertices.get(v).copied(),
            Point::Free(i) => self.free.get(i).copied(),
        }
    }

    fn put(&mut self, p: Point, to: [f32; 3]) {
        let place = match p {
            Point::At(g, v) => self.meshes.iter_mut().find(|m| m.form == g).and_then(|m| m.vertices.get_mut(v)),
            Point::Free(i) => self.free.get_mut(i),
        };
        if let Some(x) = place {
            *x = to;
        }
    }

    fn deselect(&mut self) {
        self.points.clear();
        self.tris.clear();
        self.edges.clear();
    }

    fn seen(&self) -> impl Iterator<Item = (&SceneNavmesh, usize)> {
        self.meshes.iter().flat_map(|m| (0..m.triangles.len()).map(move |t| (m, t))).filter(|(m, t)| m.triangles[*t].live && !self.hidden.contains(&(m.form, *t)))
    }

    /// An edge between two triangles has two names: the one of the lower triangle is used.
    fn named(m: &SceneNavmesh, t: usize, e: usize) -> Edge {
        if let NavEdge::Inner(n) = m.triangles[t].edges[e]
            && n < t
            && let Some(k) = m.triangles.get(n).and_then(|x| x.edges.iter().position(|y| *y == NavEdge::Inner(t)))
        {
            return (m.form, n, k);
        }
        (m.form, t, e)
    }

    /// The vertices of everything selected.
    fn moving(&self) -> Vec<Point> {
        let mut out = self.points.clone();
        let mut add = |p: Point| {
            if !out.contains(&p) {
                out.push(p);
            }
        };
        for (g, t) in &self.tris {
            let v = self.mesh(*g).map(|m| m.triangles[*t].vertices).unwrap_or_default();
            v.iter().for_each(|v| add(Point::At(*g, usize::from(*v))));
        }
        for (g, t, e) in &self.edges {
            let v = self.mesh(*g).map(|m| m.triangles[*t].vertices).unwrap_or_default();
            [v[*e], v[(*e + 1) % 3]].iter().for_each(|v| add(Point::At(*g, usize::from(*v))));
        }
        out
    }

    /// Triangles that can be walked to from the selected ones without leaving their navmeshes; `inverse`: all the others.
    fn flood(&mut self, inverse: bool) {
        let mut have: BTreeSet<Tri> = self.tris.iter().copied().collect();
        let mut open: Vec<Tri> = self.tris.clone();
        while let Some((g, t)) = open.pop() {
            let Some(m) = self.mesh(g) else { continue };
            for e in m.triangles[t].edges {
                if let NavEdge::Inner(n) = e
                    && m.triangles.get(n).is_some_and(|x| x.live)
                    && have.insert((g, n))
                {
                    open.push((g, n));
                }
            }
        }
        self.tris = match inverse {
            false => have.into_iter().collect(),
            // As in the CK, in the cell of the first selected one.
            true => {
                let cell = self.tris.first().and_then(|t| self.mesh(t.0)).map(|m| m.cell);
                self.seen().filter(|(m, t)| Some(m.cell) == cell && !have.contains(&(m.form, *t))).map(|(m, t)| (m.form, t)).collect()
            }
        };
    }

    /// The triangle that has an edge between two vertices, if there is one and the edge is free, and the edge.
    fn free_edge(&self, a: Point, b: Point) -> Option<Edge> {
        let (Point::At(g, a), Point::At(h, b)) = (a, b) else { return None };
        let m = self.mesh(g).filter(|_| g == h)?;
        let same = |x: [u16; 2]| x.map(usize::from) == [a, b] || x.map(usize::from) == [b, a];
        self.meshes.iter().filter(|x| x.form == g).flat_map(|m| (0..m.triangles.len()).filter(|t| m.triangles[*t].live)).find_map(|t| {
            let x = &m.triangles[t];
            let e = (0..3).find(|e| same([x.vertices[*e], x.vertices[(*e + 1) % 3]]))?;
            (x.edges[e] == NavEdge::Free).then_some((g, t, e))
        })
    }

    /// Four vertices of two free edges facing each other: the two triangles that fill the gap, by the places in
    /// [`NavEdit::points`]. The shorter diagonal is taken if it lies inside.
    fn gap(&self) -> Option<[[usize; 3]; 2]> {
        let p: [Point; 4] = self.points.clone().try_into().ok()?;
        for [a, b, c, d] in [[0, 1, 2, 3], [0, 2, 1, 3], [0, 3, 1, 2]] {
            let (Some(x), Some(y)) = (self.free_edge(p[a], p[b]), self.free_edge(p[c], p[d])) else { continue };
            // The ends in the order of the triangles; the gap goes round the other way.
            let along = |e: Edge, i: usize, j: usize| {
                let first = self.mesh(e.0).map(|m| usize::from(m.triangles[e.1].vertices[e.2]));
                if matches!(p[i], Point::At(_, v) if Some(v) == first) { (i, j) } else { (j, i) }
            };
            let ((a, b), (c, d)) = (along(x, a, b), along(y, c, d));
            let ring = [b, a, d, c];
            let at = |i: usize| self.place(p[ring[i]]).map(Vec3::from);
            let q = [at(0)?, at(1)?, at(2)?, at(3)?];
            let left = |a: Vec3, b: Vec3, c: Vec3| (b - a).truncate().perp_dot((c - a).truncate()) > 0.0;
            let mut ways = [
                (q[0].distance(q[2]), [[0, 1, 2], [0, 2, 3]]),
                (q[1].distance(q[3]), [[0, 1, 3], [1, 2, 3]]),
            ];
            ways.sort_by(|a, b| a.0.total_cmp(&b.0));
            return ways.iter().map(|w| w.1).find(|w| w.iter().all(|t| left(q[t[0]], q[t[1]], q[t[2]]))).map(|w| w.map(|t| t.map(|i| ring[i])));
        }
        None
    }
}

fn toggled<T: PartialEq>(list: &mut Vec<T>, x: Option<T>) {
    if let Some(x) = x {
        match list.iter().position(|y| *y == x) {
            Some(i) => {
                list.remove(i);
            }
            None => list.push(x),
        }
    }
}

impl RenderWindow {
    pub fn nav_mode(&self) -> bool {
        self.nav.on
    }

    /// Turn the mode on or off, as the CK's Ctrl+E does.
    pub fn set_nav_mode(&mut self, on: bool, r: Option<&mut Renderer>) {
        if on && self.land_mode() {
            self.set_land_mode(false, r);
        }
        self.cancel_nav();
        self.nav.on = on;
        self.nav.read = None;
        self.nav.note = None;
        if on {
            self.picking = None;
        }
    }

    /// References, landscapes and water are not drawn.
    pub(super) fn nav_only(&self) -> bool {
        self.nav.on && self.nav.see == See::Only
    }

    pub(super) fn nav_through(&self) -> bool {
        self.nav.see != See::Normal
    }

    /// Read the navmeshes of the scene, if it has been read anew.
    pub(super) fn read_navmeshes(&mut self, s: &Session) {
        if !self.nav.on || self.nav.read == self.read {
            return;
        }
        let n = &mut self.nav;
        n.read = self.read;
        n.drag = None;
        n.meshes = self.cells.iter().flat_map(|c| s.scene_navmeshes(c.form)).collect();
        let live = |t: &Tri, meshes: &[SceneNavmesh]| meshes.iter().any(|m| m.form == t.0 && m.triangles.get(t.1).is_some_and(|x| x.live));
        let (meshes, free) = (&n.meshes, n.free.len());
        n.tris.retain(|t| live(t, meshes));
        n.edges.retain(|e| live(&(e.0, e.1), meshes));
        n.hidden.retain(|t| live(t, meshes));
        n.points.retain(|p| match p {
            Point::At(g, v) => meshes.iter().any(|m| m.form == *g && *v < m.vertices.len()),
            Point::Free(i) => *i < free,
        });
    }

    fn scene_point(&self, p: [f32; 3]) -> Vec3 {
        Vec3::from(p) - self.origin + Vec3::Z * LIFT
    }

    fn corners(&self, m: &SceneNavmesh, t: usize) -> [Vec3; 3] {
        m.triangles[t].vertices.map(|v| self.scene_point(m.vertices[usize::from(v)]))
    }

    /// The cell the actions of a whole cell work on: that of the selection, or the middle one.
    pub fn nav_cell(&self) -> Option<GlobalId> {
        let form = self.nav.tris.first().map(|t| t.0).or(self.nav.edges.first().map(|e| e.0));
        let form = form.or(self.nav.points.iter().find_map(|p| match p {
            Point::At(g, _) => Some(*g),
            Point::Free(_) => None,
        }));
        form.and_then(|g| self.nav.mesh(g)).map(|m| m.cell).or(self.cell)
    }

    /// The distance at which the scene hides the mesh from the pointer.
    fn nav_limit(&self, r: &mut Renderer, ray: &Ray) -> f32 {
        if self.nav_through() {
            return f32::INFINITY;
        }
        let refs = self.hit_ref(r, ray, &[]).map(|(t, _)| t);
        refs.into_iter().chain(self.hit_land(r, ray)).fold(f32::INFINITY, f32::min) + DEPTH
    }

    fn near_point(&self, r: &mut Renderer, screen: &Screen, p: Pos2) -> Option<Point> {
        let ray = self.ray(screen, p);
        let limit = self.nav_limit(r, &ray);
        let mut all: BTreeMap<(GlobalId, usize), [f32; 3]> = BTreeMap::new();
        for (m, t) in self.nav.seen() {
            all.extend(m.triangles[t].vertices.map(|v| ((m.form, usize::from(v)), m.vertices[usize::from(v)])));
        }
        let all = all.into_iter().map(|((g, v), at)| (Point::At(g, v), at));
        let free = self.nav.free.iter().enumerate().map(|(i, at)| (Point::Free(i), *at));
        let near = all.chain(free).filter_map(|(x, at)| {
            let at = self.scene_point(at);
            let depth = (at - ray.origin).dot(ray.dir);
            (screen.project(at)?.distance(p) < REACH && depth < limit).then_some((depth, x))
        });
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    fn near_triangle(&self, r: &mut Renderer, screen: &Screen, p: Pos2) -> Option<Tri> {
        let ray = self.ray(screen, p);
        let limit = self.nav_limit(r, &ray);
        let hits = self.nav.seen().filter_map(|(m, t)| Some((ray.triangle(self.corners(m, t), true).filter(|d| *d < limit)?, (m.form, t))));
        hits.min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    fn near_edge(&self, r: &mut Renderer, screen: &Screen, p: Pos2) -> Option<Edge> {
        let ray = self.ray(screen, p);
        let limit = self.nav_limit(r, &ray);
        let mut best: Option<(f32, Edge)> = None;
        for (m, t) in self.nav.seen() {
            let c = self.corners(m, t);
            for e in 0..3 {
                let (a, b) = (c[e], c[(e + 1) % 3]);
                let (Some(x), Some(y)) = (screen.project(a), screen.project(b)) else { continue };
                let d = segment_distance(p, x, y);
                if d < best.map_or(REACH, |b| b.0) && ((a + b) * 0.5 - ray.origin).dot(ray.dir) < limit + a.distance(b) * 0.5 {
                    best = Some((d, NavEdit::named(m, t, e)));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Where a new vertex goes: onto what is seen. With the navmesh alone it is the mesh itself, and past it the height of
    /// the last selected vertex.
    fn nav_spot(&self, r: &mut Renderer, screen: &Screen, p: Pos2) -> Option<Vec3> {
        if !self.nav_only() {
            return self.spot_at(r, screen, p);
        }
        let ray = self.ray(screen, p);
        let mesh = self.nav.seen().filter_map(|(m, t)| ray.triangle(self.corners(m, t), true)).min_by(f32::total_cmp);
        let level = self.nav.points.last().and_then(|p| self.nav.place(*p)).map_or(self.camera.target, |p| self.scene_point(p));
        let t = mesh.or_else(|| ray.plane(level, Vec3::Z)).filter(|t| *t < FAR)?;
        Some(ray.at(t) - Vec3::Z * LIFT)
    }

    fn nav_choose(&mut self, r: &mut Renderer, screen: &Screen, p: Pos2, add: bool) {
        // ⚠ Which kind goes first when several are on is ours: the smaller thing.
        let k = self.nav.kinds;
        let point = k.vertices.then(|| self.near_point(r, screen, p)).flatten();
        let edge = (k.edges && point.is_none()).then(|| self.near_edge(r, screen, p)).flatten();
        let tri = (k.triangles && point.is_none() && edge.is_none()).then(|| self.near_triangle(r, screen, p)).flatten();
        if !add {
            self.nav.deselect();
        }
        toggled(&mut self.nav.points, point);
        toggled(&mut self.nav.edges, edge);
        toggled(&mut self.nav.tris, tri);
    }

    fn nav_frame(&mut self, screen: &Screen, frame: egui::Rect, add: bool) {
        if !add {
            self.nav.deselect();
        }
        let k = self.nav.kinds;
        let inside = |p: Vec3| screen.project(p).is_some_and(|p| frame.contains(p));
        let (mut points, mut tris, mut edges) = (Vec::new(), Vec::new(), Vec::new());
        for (m, t) in self.nav.seen() {
            let c = self.corners(m, t);
            if k.vertices {
                points.extend((0..3).filter(|i| inside(c[*i])).map(|i| Point::At(m.form, usize::from(m.triangles[t].vertices[i]))));
            }
            if k.triangles && inside((c[0] + c[1] + c[2]) / 3.0) {
                tris.push((m.form, t));
            }
            if k.edges {
                edges.extend((0..3).filter(|e| inside((c[*e] + c[(*e + 1) % 3]) * 0.5)).map(|e| NavEdit::named(m, t, e)));
            }
        }
        if k.vertices {
            points.extend((0..self.nav.free.len()).filter(|i| inside(self.scene_point(self.nav.free[*i]))).map(Point::Free));
        }
        fn join<T: PartialEq>(to: &mut Vec<T>, more: Vec<T>) {
            for x in more {
                if !to.contains(&x) {
                    to.push(x);
                }
            }
        }
        join(&mut self.nav.points, points);
        join(&mut self.nav.tris, tris);
        join(&mut self.nav.edges, edges);
    }

    /// The mouse while the mode is on. The camera is moved by [`RenderWindow::input`].
    pub(super) fn nav_input(&mut self, ui: &egui::Ui, resp: &egui::Response, screen: &Screen, s: &mut Session, r: &mut Renderer) -> Outcome {
        let mut out = Outcome::default();
        let typing = ui.ctx().wants_keyboard_input();
        let (mods, delta, press, escape, upright) =
            ui.input(|i| (i.modifiers, i.pointer.delta(), i.pointer.press_origin(), i.key_pressed(Key::Escape), i.key_down(Key::Z)));
        if escape && !typing {
            self.cancel_nav();
            self.drag = None;
            self.nav.test = None;
        }
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            match self.nav.test.is_some() {
                true => {
                    if let Some(at) = self.nav_spot(r, screen, p) {
                        self.nav_test(s, (at + self.origin).to_array());
                    }
                }
                false => self.nav_choose(r, screen, p, mods.ctrl),
            }
        }
        if resp.secondary_clicked()
            && mods.ctrl
            && let Some(at) = resp.interact_pointer_pos().and_then(|p| self.nav_spot(r, screen, p))
        {
            // A new vertex; the selected ones stay, so that A makes a triangle at once.
            if !self.nav.kinds.vertices {
                self.nav.deselect();
                self.nav.kinds.vertices = true;
            }
            self.nav.free.push((at + self.origin).to_array());
            self.nav.points.push(Point::Free(self.nav.free.len() - 1));
        }
        if let Some(p) = press {
            if resp.drag_started_by(PointerButton::Primary) {
                self.start_nav(r, screen, p, upright && !typing);
            } else if resp.drag_started_by(PointerButton::Secondary) {
                self.drag = Some(Drag::Orbit);
            }
        }
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            if matches!(self.drag, Some(Drag::Orbit)) {
                self.orbit(delta);
            }
            self.go_on_nav(screen, p);
        }
        if resp.drag_stopped() {
            if let (Some(Drag::Frame(a)), Some(b)) = (self.drag.take(), resp.interact_pointer_pos()) {
                self.nav_frame(screen, egui::Rect::from_two_pos(a, b), mods.ctrl);
            }
            if let Some(d) = self.nav.drag.take() {
                let mut moves = Vec::new();
                for (p, old) in &d.from {
                    if let (Point::At(g, v), Some(now)) = (*p, self.nav.place(*p))
                        && now != *old
                    {
                        moves.push((g, v, now));
                    }
                }
                if !moves.is_empty() {
                    let made = s.nav_move(&moves);
                    if self.nav_done(s, made, &mut out).is_none() {
                        d.from.iter().for_each(|(p, old)| self.nav.put(*p, *old));
                    }
                }
            }
        }
        out
    }

    /// Only a selected thing is dragged; from anywhere else a frame begins.
    fn start_nav(&mut self, r: &mut Renderer, screen: &Screen, p: Pos2, upright: bool) {
        let k = self.nav.kinds;
        let mut on = None;
        if k.vertices {
            on = self.near_point(r, screen, p).filter(|x| self.nav.points.contains(x)).and_then(|x| self.nav.place(x));
        }
        if k.edges && on.is_none() {
            on = self.near_edge(r, screen, p).filter(|x| self.nav.edges.contains(x)).and_then(|(g, t, e)| {
                let m = self.nav.mesh(g)?;
                m.vertices.get(usize::from(m.triangles[t].vertices[e])).copied()
            });
        }
        if k.triangles && on.is_none() {
            on = self.near_triangle(r, screen, p).filter(|x| self.nav.tris.contains(x)).and_then(|(g, t)| {
                let m = self.nav.mesh(g)?;
                let ray = self.ray(screen, p);
                Some((ray.at(ray.triangle(self.corners(m, t), true)?) + self.origin - Vec3::Z * LIFT).to_array())
            });
        }
        let Some(grabbed) = on.map(|x| self.scene_point(x)) else {
            self.drag = Some(Drag::Frame(p));
            return;
        };
        let ray = self.ray(screen, p);
        let start = if upright { ray.along(grabbed, Vec3::Z).unwrap_or(0.0) } else { 0.0 };
        // The point of the plane under the pointer, not the vertex itself: it does not jump.
        let grabbed = if upright { grabbed } else { ray.plane(grabbed, Vec3::Z).map_or(grabbed, |t| ray.at(t)) };
        let from = self.nav.moving().into_iter().filter_map(|x| Some((x, self.nav.place(x)?))).collect();
        self.nav.drag = Some(NavDrag { from, grabbed, upright, start });
    }

    fn go_on_nav(&mut self, screen: &Screen, p: Pos2) {
        let ray = self.ray(screen, p);
        let grid = if self.snap.move_on { self.snap.grid } else { 0.0 };
        let Some(d) = &self.nav.drag else { return };
        let way = if d.upright {
            let Some(t) = ray.along(d.grabbed, Vec3::Z).filter(|t| t.abs() < FAR) else { return };
            Vec3::Z * (t - d.start)
        } else {
            let Some(t) = ray.plane(d.grabbed, Vec3::Z).filter(|t| *t < FAR) else { return };
            (ray.at(t) - d.grabbed).truncate().extend(0.0)
        };
        let way = moves::snap_delta(d.from.first().map_or(Vec3::ZERO, |x| x.1.into()), way, grid);
        for (x, old) in d.from.clone() {
            self.nav.put(x, (Vec3::from(old) + way).to_array());
        }
    }

    pub(super) fn cancel_nav(&mut self) {
        if let Some(d) = self.nav.drag.take() {
            d.from.iter().for_each(|(p, old)| self.nav.put(*p, *old));
        }
    }

    /// Saving has moved pieces of navmeshes into new ones: the numbers of the selected are others now.
    pub fn navmeshes_split(&mut self) {
        self.nav.deselect();
        self.nav.note = None;
    }

    /// An error is told in the status line: a box over every triangle that would flip is too much.
    fn nav_done<T>(&mut self, s: &Session, r: Result<NavDone<T>, openck_session::Error>, out: &mut Outcome) -> Option<T> {
        match r {
            Ok(d) => {
                out.changed = true;
                let text = (d.unreached > 0).then(|| format!("{}: {}", tl("Cut off from the first triangle, saving moves them into a new navmesh. Triangles"), d.unreached));
                self.nav.note = text.map(|t| (t, false));
                Some(d.value)
            }
            Err(e) => {
                self.nav.note = Some((e.to_string(), true));
                if s.world().is_none() {
                    self.read = None;
                }
                None
            }
        }
    }

    fn nav_say(&mut self, text: String) {
        let old = self.nav.note.take().map(|n| format!(". {}", n.0)).unwrap_or_default();
        self.nav.note = Some((text + &old, false));
    }

    fn nav_wrong(&mut self, text: &'static str) {
        self.nav.note = Some((tl(text).into(), true));
    }

    /// Take away free vertices; the numbers of the others and the selection follow.
    fn drop_free(&mut self, gone: &[usize]) {
        let old = std::mem::take(&mut self.nav.free);
        let kept: Vec<usize> = (0..old.len()).filter(|i| !gone.contains(i)).collect();
        self.nav.free = kept.iter().map(|i| old[*i]).collect();
        let points = std::mem::take(&mut self.nav.points);
        self.nav.points = points
            .into_iter()
            .filter_map(|p| match p {
                Point::Free(i) => kept.iter().position(|k| *k == i).map(Point::Free),
                p => Some(p),
            })
            .collect();
    }

    fn nav_add(&mut self, s: &mut Session, out: &mut Outcome) {
        let n = self.nav.points.len();
        let triangles = match n {
            3 => vec![[0, 1, 2]],
            4 => match self.nav.gap() {
                Some(t) => t.to_vec(),
                None => return self.nav_wrong("Four vertices must be the ends of two free edges facing each other"),
            },
            _ => return self.nav_wrong("Select three vertices"),
        };
        let Some(cell) = self.nav_cell() else { return };
        let old = self.nav.points.clone();
        let corners: Vec<NavCorner> = old
            .iter()
            .filter_map(|p| match *p {
                Point::At(g, v) => Some(NavCorner::At(g, v)),
                Point::Free(i) => self.nav.free.get(i).map(|p| NavCorner::New(*p)),
            })
            .collect();
        // With only new vertices the cell is the one they lie in.
        let cell = match corners[..] {
            [NavCorner::New(p), NavCorner::New(_), NavCorner::New(_)] => s.cell_for(cell, p).unwrap_or(cell),
            _ => cell,
        };
        let made = s.nav_add(cell, &corners, &triangles);
        let Some((nav, at)) = self.nav_done(s, made, out) else { return };
        let used: Vec<usize> = old.iter().filter_map(|p| if let Point::Free(i) = p { Some(*i) } else { None }).collect();
        self.drop_free(&used);
        self.nav.points = at.into_iter().map(|v| Point::At(nav, v)).collect();
        if n == 4 {
            self.nav.points.clear();
            return;
        }
        // As in the CK: the vertex opposite the first free edge is let go, the next triangle goes on from that edge.
        self.nav.meshes.retain(|m| m.form != nav);
        self.nav.meshes.extend(s.scene_navmeshes(cell_of(s, nav).unwrap_or(cell)).into_iter().filter(|m| m.form == nav));
        let p = &self.nav.points;
        if let Some(i) = (0..3).find(|i| self.nav.free_edge(p[(i + 1) % 3], p[(i + 2) % 3]).is_some()) {
            self.nav.points.remove(i);
        }
    }

    fn nav_merge(&mut self, s: &mut Session, out: &mut Outcome) {
        let Some((&first, rest)) = self.nav.points.split_first().filter(|(_, r)| !r.is_empty()) else {
            return self.nav_wrong("Select two or more vertices");
        };
        let free: Vec<usize> = rest.iter().filter_map(|p| if let Point::Free(i) = p { Some(*i) } else { None }).collect();
        let theirs: Vec<Tri> = rest.iter().filter_map(|p| if let Point::At(g, v) = p { Some((*g, *v)) } else { None }).collect();
        match first {
            _ if theirs.is_empty() => {}
            Point::At(g, v) if theirs.iter().all(|x| x.0 == g) => {
                let made = s.nav_merge(g, v, &theirs.iter().map(|x| x.1).collect::<Vec<_>>());
                let Some(v) = self.nav_done(s, made, out) else { return };
                self.nav.deselect();
                self.nav.points = vec![Point::At(g, v)];
            }
            Point::At(..) => return self.nav_wrong("The vertices are of different navmeshes"),
            Point::Free(_) => return self.nav_wrong("Select a vertex of the navmesh first: the others go to its place"),
        }
        self.nav.points.truncate(1);
        self.drop_free(&free);
    }

    fn nav_delete(&mut self, s: &mut Session, out: &mut Outcome) {
        let mut tris: BTreeSet<Tri> = self.nav.tris.iter().copied().collect();
        for (g, t, e) in &self.nav.edges {
            tris.insert((*g, *t));
            if let Some(NavEdge::Inner(n)) = self.nav.mesh(*g).map(|m| m.triangles[*t].edges[*e]) {
                tris.insert((*g, n));
            }
        }
        let free: Vec<usize> = self.nav.points.iter().filter_map(|p| if let Point::Free(i) = p { Some(*i) } else { None }).collect();
        let points: Vec<Tri> = self.nav.points.iter().filter_map(|p| if let Point::At(g, v) = p { Some((*g, *v)) } else { None }).collect();
        if !tris.is_empty() || !points.is_empty() {
            let made = s.nav_delete(&tris.into_iter().collect::<Vec<_>>(), &points);
            if self.nav_done(s, made, out).is_none() {
                return;
            }
        }
        self.drop_free(&free);
        self.nav.deselect();
    }

    /// Let the vertices down onto what is below them, from a little above as the CK does.
    fn nav_drop(&mut self, s: &mut Session, r: &mut Renderer, out: &mut Outcome) {
        let skip: Vec<GlobalId> = self.items.iter().filter(|i| !matches!(i.kind, BaseKind::Object | BaseKind::Tree)).map(|i| i.form).collect();
        let mut moves = Vec::new();
        for p in self.nav.points.clone() {
            let Some(at) = self.nav.place(p) else { continue };
            let ray = Ray { origin: Vec3::from(at) - self.origin + Vec3::Z * DROP, dir: Vec3::NEG_Z };
            let object = self.hit_ref(r, &ray, &skip).map(|(t, _)| t);
            // The ground counts where it is nearer to the vertex than the object is.
            let gap = |t: f32| (t - DROP).abs();
            let land = self.hit_land(r, &ray);
            let Some(t) = object.into_iter().chain(land).min_by(|a, b| gap(*a).total_cmp(&gap(*b))) else { continue };
            let to = [at[0], at[1], at[2] + DROP - t];
            if (to[2] - at[2]).abs() < 0.01 {
                continue;
            }
            match p {
                Point::At(g, v) => moves.push((g, v, to)),
                Point::Free(_) => self.nav.put(p, to),
            }
        }
        if !moves.is_empty() {
            let made = s.nav_move(&moves);
            self.nav_done(s, made, out);
        }
    }

    fn nav_flag(&mut self, s: &mut Session, f: NavFlag, out: &mut Outcome) {
        if self.nav.tris.is_empty() {
            return self.nav_wrong("Select triangles");
        }
        let made = s.nav_flag(&self.nav.tris, f);
        self.nav_done(s, made, out);
    }

    fn nav_ledge(&mut self, s: &mut Session, out: &mut Outcome) {
        let [a, b] = self.nav.edges[..] else { return self.nav_wrong("Select two free edges") };
        let inner = |e: Edge| self.nav.mesh(e.0).is_none_or(|m| matches!(m.triangles[e.1].edges[e.2], NavEdge::Inner(_)));
        if inner(a) || inner(b) {
            return self.nav_wrong("Select two free edges");
        }
        let made = s.nav_ledge(a, b);
        self.nav_done(s, made, out);
    }

    fn nav_focus(&mut self) {
        let at: Vec<Vec3> = self.nav.moving().into_iter().filter_map(|p| self.nav.place(p)).map(|p| self.scene_point(p)).collect();
        if let (Some(lo), Some(hi)) = (at.iter().copied().reduce(Vec3::min), at.iter().copied().reduce(Vec3::max)) {
            self.camera.focus((lo + hi) * 0.5, ((hi - lo).length() * 0.5).clamp(150.0, 8000.0) * 1.6);
        }
    }

    fn nav_find(&mut self) {
        let cell = self.nav_cell();
        let n = self.nav.number;
        let mut all = self.nav.meshes.iter().filter(|m| Some(m.cell) == cell);
        match all.find(|m| m.triangles.get(n).is_some_and(|t| t.live)).map(|m| m.form) {
            Some(g) => {
                self.nav.deselect();
                self.nav.kinds.triangles = true;
                self.nav.tris = vec![(g, n)];
                (self.nav.note, self.nav.find) = (None, None);
                self.nav_focus();
            }
            None => self.nav_wrong("There is no such triangle in the cell"),
        }
    }

    fn nav_cell_action(&mut self, s: &mut Session, act: NavAct, out: &mut Outcome) {
        let Some(cell) = self.nav_cell() else { return };
        match act {
            NavAct::Finalize => {
                let made = s.nav_finalize(cell);
                if let Some(f) = self.nav_done(s, made, out) {
                    let text = [("Portals made", f.linked), ("removed", f.unlinked), ("doors joined", f.doors), ("doors without a triangle", f.lost_doors)];
                    self.nav_say(text.map(|(t, n)| format!("{}: {n}", tl(t))).join(", "));
                }
            }
            NavAct::Cover => {
                let made = s.nav_cover(cell);
                if let Some(n) = self.nav_done(s, made, out) {
                    self.nav_say(format!("{}: {n}", tl("Triangles with cover")));
                }
            }
            NavAct::Generate => {
                self.nav.only.clear();
                self.nav.generate = Some((cell, s.nav_settings()));
            }
            // As in the CK, without a selection it is the whole cell.
            NavAct::GenerateOn => {
                self.nav.only = self.selected();
                self.nav.generate = Some((cell, NavHow { own: true, ..s.nav_settings() }));
            }
            NavAct::GenerateOwn => self.nav.generate = Some((cell, NavHow { own: true, ..s.nav_settings() })),
            NavAct::Advanced => self.nav.advanced = Some(NavPass::ALL.map(|p| p.value().map_or(0.0, |v| v.0))),
            NavAct::ClearComputed | NavAct::ClearCover => {
                let made = s.nav_clear_cover(cell, act == NavAct::ClearComputed);
                if let Some(n) = self.nav_done(s, made, out) {
                    self.nav_say(format!("{}: {n}", tl("Cover taken off triangles")));
                }
            }
            NavAct::RemoveCell => {
                let made = s.nav_remove(cell, false);
                if self.nav_done(s, made, out).is_some() {
                    self.nav.deselect();
                }
            }
            NavAct::SetAuto | NavAct::ClearAuto => {
                let made = s.nav_auto(cell, act == NavAct::SetAuto).map(|value| NavDone { value, unreached: 0 });
                if let Some(n) = self.nav_done(s, made, out) {
                    self.nav_say(format!("{}: {n}", tl("Navmeshes changed")));
                }
            }
            _ => {
                let made = s.nav_water(cell);
                if let Some(n) = self.nav_done(s, made, out) {
                    self.nav_say(format!("{}: {n}", tl("Triangles marked as water")));
                }
            }
        }
    }

    fn nav_generate(&mut self, s: &mut Session, cell: GlobalId, how: &NavHow, out: &mut Outcome) {
        let made = match &self.nav.only[..] {
            [] => s.nav_generate(cell, how, false),
            only => s.nav_generate_on(cell, only, how),
        };
        if let Some(b) = self.nav_done(s, made, out) {
            self.nav_say(format!("{}: {}, {}: {}", tl("Triangles made"), b.triangles, tl("doors joined"), b.doors));
        }
    }

    /// The keys of the CK's navmesh mode; `false`: the key is one of the common ones.
    pub(super) fn nav_key(&mut self, mods: Mods, key: Key, s: &mut Session, r: &mut Renderer, out: &mut Outcome) -> bool {
        if (mods, key) == (CTRL, Key::E) {
            self.set_nav_mode(!self.nav.on, Some(r));
            return true;
        }
        if !self.nav.on {
            return false;
        }
        let act = match (mods, key) {
            (PLAIN, Key::V) => NavAct::Vertices,
            (PLAIN, Key::T) => NavAct::Triangles,
            (PLAIN, Key::G) => NavAct::Edges,
            (PLAIN, Key::A) => NavAct::Create,
            (PLAIN, Key::R | Key::Delete) => NavAct::Delete,
            (PLAIN, Key::Q | Key::M) => NavAct::Merge,
            (PLAIN, Key::S) => NavAct::Rotate,
            (PLAIN, Key::F) if self.nav.tris.is_empty() && !self.nav.points.is_empty() => NavAct::Drop,
            (PLAIN, Key::F) => NavAct::Flood,
            (PLAIN, Key::I) => NavAct::Inverse,
            (PLAIN, Key::P) => NavAct::Preferred,
            (PLAIN, Key::O) => NavAct::Water,
            (CTRL, Key::L) => NavAct::NoLarge,
            (CTRL, Key::F) => NavAct::Find,
            // The digits are in the code of the CK, the function keys in the tips of its buttons.
            (CTRL, Key::Num1 | Key::F1) => NavAct::Finalize,
            (CTRL, Key::Num2 | Key::F2) => NavAct::Cover,
            (PLAIN, Key::Num3) | (CTRL, Key::F3) => NavAct::Generate,
            (PLAIN, Key::Num4) | (CTRL, Key::F4) => NavAct::Advanced,
            ((true, true, false), Key::W) => NavAct::MarkWater,
            (PLAIN, Key::H) => NavAct::Hide,
            (CTRL, Key::H) => NavAct::Unhide,
            (PLAIN, Key::W) => NavAct::NextLook,
            (PLAIN, Key::C) => NavAct::Focus,
            (PLAIN, Key::D) => NavAct::Deselect,
            (PLAIN, Key::E) => NavAct::EdgeCover,
            (PLAIN, Key::Tab) => {
                self.nav_next(false);
                return true;
            }
            (CTRL, Key::Tab) => {
                self.nav_next(true);
                return true;
            }
            _ => return false,
        };
        self.nav_act(act, s, r, out);
        true
    }

    pub(super) fn nav_act(&mut self, act: NavAct, s: &mut Session, r: &mut Renderer, out: &mut Outcome) {
        let n = &mut self.nav;
        match act {
            // What can no longer be pointed at does not stay selected.
            NavAct::Triangles => {
                n.kinds.triangles = !n.kinds.triangles;
                n.tris.clear();
            }
            NavAct::Vertices => {
                n.kinds.vertices = !n.kinds.vertices;
                n.points.clear();
            }
            NavAct::Edges => {
                n.kinds.edges = !n.kinds.edges;
                n.edges.clear();
            }
            NavAct::Standard => n.see = See::Normal,
            NavAct::OnTop => n.see = See::Through,
            NavAct::Only => n.see = See::Only,
            NavAct::NextLook => {
                n.see = match n.see {
                    See::Normal => See::Through,
                    See::Through => See::Only,
                    See::Only => See::Normal,
                }
            }
            NavAct::Create => self.nav_add(s, out),
            NavAct::Flood => n.flood(false),
            NavAct::Inverse => n.flood(true),
            NavAct::Water => self.nav_flag(s, NavFlag::Water, out),
            // As in the CK: with triangles selected it is their flag, with two free edges a ledge between them.
            NavAct::Preferred if n.tris.is_empty() && !n.edges.is_empty() => self.nav_ledge(s, out),
            NavAct::Preferred => self.nav_flag(s, NavFlag::Preferred, out),
            NavAct::NoLarge => self.nav_flag(s, NavFlag::NoLarge, out),
            NavAct::Drop if n.points.is_empty() => self.nav_wrong("Select vertices"),
            NavAct::Drop => self.nav_drop(s, r, out),
            NavAct::Rotate => match n.edges[..] {
                [(g, t, e)] => {
                    let made = s.nav_swap(g, t, e);
                    if let Some((t, e)) = self.nav_done(s, made, out) {
                        self.nav.edges = vec![(g, t, e)];
                    }
                }
                _ => self.nav_wrong("Select one edge"),
            },
            NavAct::Merge => self.nav_merge(s, out),
            NavAct::Delete => self.nav_delete(s, out),
            NavAct::Deselect => n.deselect(),
            NavAct::DrawCover => n.show_cover = !n.show_cover,
            NavAct::Paint(p) => n.paint = p,
            NavAct::Path(kind) => {
                n.test = if n.test.as_ref().is_some_and(|t| t.kind == kind) { None } else { Some(PathTest { kind, ..Default::default() }) };
                if n.test.is_some() {
                    self.nav_say(tl("Click where the path begins").into());
                }
            }
            NavAct::EdgeCover => match n.edges[..] {
                [e] if n.mesh(e.0).is_some_and(|m| m.triangles[e.1].edges[e.2] == NavEdge::Free) => n.cover = Some((e, s.nav_cover_of(e.0, e.1, e.2))),
                _ => self.nav_wrong("Select one free edge"),
            },
            NavAct::Separate if n.tris.is_empty() => self.nav_wrong("Select triangles"),
            NavAct::Separate => {
                let made = s.nav_separate(&self.nav.tris);
                if self.nav_done(s, made, out).is_some() {
                    self.nav.deselect();
                }
            }
            NavAct::Finalize
            | NavAct::Cover
            | NavAct::Generate
            | NavAct::GenerateOwn
            | NavAct::GenerateOn
            | NavAct::Advanced
            | NavAct::MarkWater
            | NavAct::ClearComputed
            | NavAct::ClearCover
            | NavAct::RemoveCell
            | NavAct::SetAuto
            | NavAct::ClearAuto => self.nav_cell_action(s, act, out),
            NavAct::Find => n.find = Some(true),
            NavAct::Hide => {
                n.hidden.extend(n.tris.iter().copied());
                n.deselect();
            }
            NavAct::Unhide => n.hidden.clear(),
            NavAct::Focus => self.nav_focus(),
        }
    }

    /// Whether the button of an action is down; `None` for one that is not a switch.
    pub(super) fn nav_down(&self, act: NavAct) -> Option<bool> {
        let n = &self.nav;
        Some(match act {
            NavAct::Triangles => n.kinds.triangles,
            NavAct::Vertices => n.kinds.vertices,
            NavAct::Edges => n.kinds.edges,
            NavAct::Standard => n.see == See::Normal,
            NavAct::OnTop => n.see == See::Through,
            NavAct::Only => n.see == See::Only,
            NavAct::DrawCover => n.show_cover,
            NavAct::Path(kind) => n.test.as_ref().is_some_and(|t| t.kind == kind),
            NavAct::Paint(p) => n.paint == p,
            _ => return None,
        })
    }

    pub(super) fn push_navmeshes(&self, faces: &mut Vec<Face>, lines: &mut Vec<Line>, over: &mut Vec<Line>) {
        let n = &self.nav;
        if !n.on {
            return;
        }
        let eye = self.camera.eye();
        let reach = |p: Vec3| p.distance(eye) < self.camera.distance * 6.0 + 8000.0;
        let mut points: BTreeSet<(GlobalId, u16)> = BTreeSet::new();
        let chosen: BTreeSet<Tri> = n.tris.iter().copied().collect();
        for (m, t) in n.seen() {
            let (x, c) = (&m.triangles[t], self.corners(m, t));
            if !reach(c[0]) {
                continue;
            }
            let color = match () {
                _ if chosen.contains(&(m.form, t)) => CHOSEN,
                _ if x.door() => DOOR,
                _ if x.has(NavFlag::Preferred) => PREFERRED,
                _ if x.has(NavFlag::Water) => WATER,
                _ if x.has(NavFlag::NoLarge) => NO_LARGE,
                _ => PLAIN_FACE,
            };
            faces.push(Face { points: c, color });
            for e in 0..3 {
                let color = match x.edges[e] {
                    // Drawn once.
                    NavEdge::Inner(k) if k < t => continue,
                    NavEdge::Inner(_) => INNER,
                    NavEdge::Free => FREE,
                    NavEdge::Portal => PORTAL,
                    NavEdge::Ledge { .. } => LEDGE,
                };
                lines.push(Line { a: c[e], b: c[(e + 1) % 3], color });
            }
            // A cover is a frame of its height on the edge; an open side is a slanting line.
            for e in 0..if n.show_cover { 2 } else { 0 } {
                let bits = x.cover >> (6 * e);
                let up = Vec3::Z * (f32::from(bits & 0xF) * 16.0);
                if bits & 0xF == 0 {
                    continue;
                }
                let (a, b) = (c[e], c[(e + 1) % 3]);
                let mut line = |a, b| lines.push(Line { a, b, color: COVER });
                line(a + up, b + up);
                line(a, a + up);
                line(b, b + up);
                let quarter = (b - a) * 0.25;
                if bits & 0x10 != 0 {
                    line(b + up, b - quarter);
                }
                if bits & 0x20 != 0 {
                    line(a + up, a + quarter);
                }
            }
            if n.kinds.vertices {
                points.extend(x.vertices.map(|v| (m.form, v)));
            }
        }
        for (g, t, e) in &n.edges {
            if let Some(m) = n.mesh(*g) {
                let c = self.corners(m, *t);
                over.push(Line { a: c[*e], b: c[(*e + 1) % 3], color: HOT });
            }
        }
        // A vertex is a little star of one size on the screen.
        let star = |to: &mut Vec<Line>, at: Vec3, color: [u8; 4]| {
            let k = self.camera.unit_at(at, 800.0) * 4.0;
            to.extend(Vec3::AXES.map(|a| Line { a: at - a * k, b: at + a * k, color }));
        };
        for (g, v) in points {
            if let Some(p) = n.place(Point::At(g, usize::from(v))) {
                star(lines, self.scene_point(p), POINT);
            }
        }
        for p in &n.free {
            star(over, self.scene_point(*p), LOOSE);
        }
        if let Some(t) = &n.test {
            let up = Vec3::Z * 8.0;
            let done = t.done.as_ref();
            for p in t.from.iter().chain(done.iter().flat_map(|d| &d.way)) {
                star(over, self.scene_point(*p) + up, WAY);
            }
            for p in t.to.iter().filter(|_| t.kind != NavTest::Normal) {
                star(over, self.scene_point(*p) + up, HOT);
            }
            let line = |a: [f32; 3], b: [f32; 3], color| Line { a: self.scene_point(a) + up, b: self.scene_point(b) + up, color };
            over.extend(done.iter().flat_map(|d| d.way.windows(2)).map(|w| line(w[0], w[1], WAY)));
            if n.paint == Paint::Gates {
                over.extend(done.iter().flat_map(|d| &d.gates).map(|g| line(g[0], g[1], CHOSEN)));
            }
            let value = |cost: f32, ahead: f32| match n.paint {
                Paint::Cost => Some(cost),
                Paint::Heuristic => Some(ahead),
                Paint::Fitness => Some(cost + ahead),
                Paint::Way | Paint::Gates => None,
            };
            let seen: Vec<(GlobalId, usize, f32)> = done.iter().flat_map(|d| &d.seen).filter_map(|x| Some((x.0, x.1, value(x.2, x.3)?))).collect();
            let (lo, hi) = seen.iter().fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x.2), hi.max(x.2)));
            for (g, i, v) in seen {
                let Some(m) = n.mesh(g).filter(|m| i < m.triangles.len()) else { continue };
                // Green for the least, red for the most.
                let k = ((v - lo) / (hi - lo).max(1.0) * 255.0) as u8;
                faces.push(Face { points: self.corners(m, i).map(|p| p + up * 0.5), color: [k, 255 - k, 40, 150] });
            }
        }
        for p in n.points.iter().filter_map(|p| n.place(*p)) {
            star(over, self.scene_point(p), HOT);
        }
    }

    /// The status line tells of an error.
    pub(super) fn nav_is_wrong(&self) -> bool {
        self.nav.on && self.nav.note.as_ref().is_some_and(|n| n.1)
    }

    pub(super) fn nav_status(&self) -> String {
        let n = &self.nav;
        let kinds = [(n.kinds.triangles, "Triangles"), (n.kinds.vertices, "Vertices"), (n.kinds.edges, "Edges")];
        let mode = kinds.iter().filter(|k| k.0).map(|k| tl(k.1)).collect::<Vec<_>>().join(", ");
        let mut t = format!("{}: {mode}", tl("Navmesh editing"));
        if let Some(p) = n.points.last().and_then(|p| n.place(*p)) {
            t += &format!("  {:.0}, {:.0}, {:.0}", p[0], p[1], p[2]);
        }
        if let Some((g, i)) = n.tris.last() {
            t += &format!("  {i} [{:08X}]", g.0);
        }
        let all = n.points.len() + n.tris.len() + n.edges.len();
        if all > 0 {
            t += &format!("  {}: {all}", tl("Selected"));
        }
        if let Some((e, _)) = &n.note {
            t += &format!("  {e}");
        }
        t
    }

    /// The dialogs of the mode.
    pub fn nav_dialogs(&mut self, ctx: &egui::Context, s: &mut Session) -> Outcome {
        let mut out = Outcome::default();
        if !self.nav.on {
            return out;
        }
        self.find_dialog(ctx);
        self.cover_dialog(ctx, s, &mut out);
        self.advanced_dialog(ctx, s, &mut out);
        if let Some((cell, mut how)) = self.nav.generate.take() {
            match generation_dialog(ctx, s, cell, &mut how) {
                None => self.nav.generate = Some((cell, how)),
                Some(true) => self.nav_generate(s, cell, &how, &mut out),
                Some(false) => {}
            }
        }
        out
    }

    /// The next click of the test of a path: its beginning, its end, and again.
    fn nav_test(&mut self, s: &Session, at: [f32; 3]) {
        let cells: Vec<GlobalId> = self.cells.iter().map(|c| c.form).collect();
        let Some(t) = &mut self.nav.test else { return };
        let from = match t.from.filter(|_| t.done.is_none() && t.kind.two()) {
            Some(from) => from,
            None => {
                *t = PathTest { kind: t.kind, from: Some(at), ..Default::default() };
                if t.kind.two() {
                    let what = match t.kind {
                        NavTest::Cover | NavTest::Hide => "Click where the enemy is",
                        NavTest::Sight => "Click what must be seen",
                        _ => "Click where the path ends",
                    };
                    return self.nav_say(tl(what).into());
                }
                at
            }
        };
        t.to = t.kind.two().then_some(at);
        match s.nav_test(&cells, t.kind, from, at) {
            Some(d) => {
                let long: f32 = d.way.windows(2).map(|w| Vec3::from(w[0]).distance(Vec3::from(w[1]))).sum();
                let mut text = format!("{}: {long:.0}, {}: {}", tl("Length of the path"), tl("turns"), d.way.len().saturating_sub(2));
                if d.short {
                    text += &format!(", {}", tl("it does not come to the second point"));
                }
                t.done = Some(d);
                self.nav_say(text);
            }
            None => self.nav_wrong("There is no path"),
        }
    }

    /// The CK's Tab: a pair of selected vertices goes on along the free edge from its second one; `back`: from its first.
    fn nav_next(&mut self, back: bool) {
        let n = &mut self.nav;
        let [mut a, mut b] = n.points[..] else { return self.nav_wrong("Select two vertices of a free edge") };
        if back {
            (a, b) = (b, a);
        }
        let Point::At(g, v) = b else { return self.nav_wrong("Select two vertices of a free edge") };
        let next = n.mesh(g).and_then(|m| {
            m.triangles.iter().filter(|t| t.live).find_map(|t| {
                (0..3).filter(|e| t.edges[*e] == NavEdge::Free).find_map(|e| {
                    let (x, y) = (usize::from(t.vertices[e]), usize::from(t.vertices[(e + 1) % 3]));
                    let to = if x == v { y } else if y == v { x } else { return None };
                    (Point::At(g, to) != a).then_some(Point::At(g, to))
                })
            })
        });
        match next {
            Some(p) => n.points = if back { vec![p, b] } else { vec![b, p] },
            None => self.nav_wrong("Select two vertices of a free edge"),
        }
    }

    /// The cover of an edge: its height and the sides one can look out from.
    fn cover_dialog(&mut self, ctx: &egui::Context, s: &mut Session, out: &mut Outcome) {
        let Some((edge, mut now)) = self.nav.cover.take() else { return };
        let (mut open, mut ok, mut cancel) = (true, false, false);
        dock::window(ctx, tl("Edit cover for edge")).id(egui::Id::new("nav_cover")).default_pos(dock::middle(ctx)).open(&mut open).resizable(false).show(ctx, |ui| {
            let name = |h: u8| match h {
                0 => tl("No cover").to_string(),
                2 => tl("Ledge cover").to_string(),
                15 => format!("240+ ({})", tl("Max cover")),
                h => (u32::from(h) * 16).to_string(),
            };
            let mut c = now.unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(tl("Height"));
                egui::ComboBox::from_id_salt("cover_height").selected_text(name(c.height)).show_ui(ui, |ui| {
                    for h in [0, 2].into_iter().chain(4..=15) {
                        ui.selectable_value(&mut c.height, h, name(h));
                    }
                });
            });
            ui.add_enabled_ui(c.height != 0, |ui| {
                ui.checkbox(&mut c.left, tl("Open on the left"));
                ui.checkbox(&mut c.right, tl("Open on the right"));
            });
            now = (c.height != 0).then_some(c);
            ui.horizontal(|ui| {
                ok = ui.button(tl("OK")).clicked();
                cancel = ui.button(tl("Cancel")).clicked();
            });
        });
        if ok {
            let (g, t, e) = edge;
            let made = s.nav_set_cover(g, t, e, now);
            if let Some(e) = self.nav_done(s, made, out) {
                self.nav.edges = vec![(g, t, e)];
                self.nav.show_cover = true;
            }
        } else if open && !cancel {
            self.nav.cover = Some((edge, now));
        }
    }

    /// The CK's «Advanced NavMesh Generation»: passes one by one over the navmeshes of the cell.
    fn advanced_dialog(&mut self, ctx: &egui::Context, s: &mut Session, out: &mut Outcome) {
        let (Some(mut values), Some(cell)) = (self.nav.advanced, self.nav_cell()) else { return };
        let (mut open, mut run) = (true, None);
        dock::window(ctx, tl("Advanced NavMesh Generation")).id(egui::Id::new("nav_advanced")).default_pos(dock::middle(ctx)).open(&mut open).resizable(false).show(ctx, |ui| {
            ui.label(tl("The navmeshes are made anew: flags set by hand are lost"));
            egui::Grid::new("nav_passes").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
                for (pass, v) in NavPass::ALL.into_iter().zip(&mut values) {
                    let (label, number) = pass_label(pass);
                    if ui.button(tl(label)).clicked() {
                        run = Some((pass, *v));
                    }
                    if let Some((_, lo, hi)) = pass.value() {
                        ui.label(tl(number));
                        ui.add_sized([60.0, 18.0], egui::DragValue::new(v).range(lo..=hi).max_decimals(1));
                    }
                    ui.end_row();
                }
            });
        });
        self.nav.advanced = open.then_some(values);
        if let Some((pass, v)) = run {
            let made = s.nav_refine(cell, pass, v);
            if let Some((was, now)) = self.nav_done(s, made, out) {
                self.nav_say(format!("{}: {was} → {now}", tl("Triangles")));
            }
        }
    }

    /// The CK's «Select Triangle».
    fn find_dialog(&mut self, ctx: &egui::Context) {
        let Some(fresh) = self.nav.find else { return };
        self.nav.find = Some(false);
        let (mut open, mut ok, mut cancel) = (true, false, false);
        dock::window(ctx, tl("Select Triangle")).id(egui::Id::new("nav_find")).default_pos(dock::middle(ctx)).open(&mut open).resizable(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tl("Triangle number"));
                let field = ui.add(egui::DragValue::new(&mut self.nav.number).range(0..=32_767));
                if fresh {
                    field.request_focus();
                }
                ok = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
            ui.horizontal(|ui| {
                ok |= ui.button(tl("OK")).clicked();
                cancel = ui.button(tl("Cancel")).clicked();
            });
        });
        if ok {
            self.nav_find();
        }
        if cancel || !open {
            self.nav.find = None;
        }
    }
}

/// The parameters of the chosen way of generation: of Recast as in the CK's «Recast Navmesh Generation», of the other one
/// those of «NavMesh Generation».
pub fn generation_fields(ui: &mut egui::Ui, how: &mut NavHow) {
    let real = |ui: &mut egui::Ui, label: &'static str, v: &mut f32, lo: f32, hi: f32| {
        ui.label(tl(label));
        ui.add_sized([60.0, 18.0], egui::DragValue::new(v).range(lo..=hi).max_decimals(2));
    };
    if how.own {
        let c = &mut how.cut;
        let mut heights = c.height_map.is_some();
        ui.horizontal(|ui| {
            ui.checkbox(&mut heights, tl("Height Map Only Generation Mode"));
            let mut step = c.height_map.unwrap_or(64.0);
            ui.add_enabled_ui(heights, |ui| real(ui, "Height Map Resolution", &mut step, 32.0, 256.0));
            c.height_map = heights.then_some(step);
        });
        egui::Grid::new("own_generation").num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
            real(ui, "Max Walkable Angle", &mut c.slope, 1.0, 89.0);
            real(ui, "Overlap Distance", &mut c.height, 32.0, 1024.0);
            ui.end_row();
            let most = (c.height - 1.0).min(128.0);
            real(ui, "Step Collapse Height", &mut c.step, 1.0, most);
            real(ui, "Margin from walls", &mut c.radius, 0.0, 128.0);
            ui.end_row();
            real(ui, "Min Valid Island Area, side", &mut c.island, 0.0, 4096.0);
            ui.end_row();
        });
        ui.checkbox(&mut c.thin, tl("Remove Thin Areas"));
        return;
    }
    egui::Grid::new("recast").num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
        real(ui, "Cell Size", &mut how.recast.cell_size, 1.0, 256.0);
        real(ui, "Cell Height", &mut how.recast.cell_height, 0.5, 64.0);
        ui.end_row();
        real(ui, "Agent Radius", &mut how.recast.radius, 0.0, 512.0);
        real(ui, "Agent Height", &mut how.recast.height, 1.0, 900.0);
        ui.end_row();
        real(ui, "Agent Max Slope", &mut how.recast.slope, 1.0, 89.0);
        real(ui, "Agent Max Climb", &mut how.recast.climb, 0.0, 512.0);
        ui.end_row();
        for (label, v) in [("Region Min Size", &mut how.recast.min_region), ("Region Merge Size", &mut how.recast.merge_region)] {
            ui.label(tl(label));
            ui.add_sized([60.0, 18.0], egui::DragValue::new(v).range(0..=255));
            ui.end_row();
        }
        real(ui, "Edge Max Length", &mut how.recast.edge_length, 0.0, 65_535.0);
        ui.end_row();
        real(ui, "Edge Max Error", &mut how.recast.edge_error, 0.0, 64.0);
        ui.end_row();
    });
}

/// The parameters before a generation. `Some(true)` for OK, `Some(false)` for Cancel.
fn generation_dialog(ctx: &egui::Context, s: &Session, cell: GlobalId, how: &mut NavHow) -> Option<bool> {
    let (mut open, mut done) = (true, None);
    dock::window(ctx, format!("{}: {}", tl(if how.own { "NavMesh Generation" } else { "Recast Navmesh Generation" }), s.editor_id(cell)))
        .id(egui::Id::new("nav_generate"))
        .default_pos(dock::middle(ctx))
        .open(&mut open)
        .resizable(false)
        .show(ctx, |ui| {
            generation_fields(ui, how);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(tl("OK")).clicked() {
                    done = Some(true);
                }
                if ui.button(tl("Cancel")).clicked() {
                    done = Some(false);
                }
                if ui.button(tl("Default Settings")).clicked() {
                    *how = NavHow { own: how.own, ..Default::default() };
                }
            });
        });
    if open { done } else { Some(false) }
}

fn pass_label(p: NavPass) -> (&'static str, &'static str) {
    match p {
        NavPass::Cleanup => ("Cleanup", ""),
        NavPass::Unwalkable => ("Remove Unwalkable", "Max Walkable Angle"),
        NavPass::Collapse => ("Simplify Edge Collapse", ""),
        NavPass::Swap => ("Simplify Edge Swap", ""),
        NavPass::Balance => ("Balance (Optimize)", "Longest Edge Length"),
        NavPass::Thin => ("Remove Thin Areas", ""),
        NavPass::Islands => ("Remove Islands", "Min Valid Island Area, side"),
    }
}

fn cell_of(s: &Session, nav: GlobalId) -> Option<GlobalId> {
    s.world()?.navmeshes.get(&nav).map(|p| p.cell)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::NavTriangle;

    const G: GlobalId = GlobalId(7);

    /// Squares in a row, each of two triangles, with a gap between the second and the third.
    fn window() -> RenderWindow {
        let mut m = SceneNavmesh { form: G, cell: GlobalId(1), vertices: Vec::new(), triangles: Vec::new() };
        for x in [0.0, 100.0, 200.0, 300.0, 400.0] {
            m.vertices.extend([[x, 0.0, 0.0], [x, 100.0, 0.0]]);
        }
        let mut add = |vertices: [u16; 3], edges: [NavEdge; 3]| m.triangles.push(NavTriangle { vertices, edges, flags: 0, cover: 0, live: true });
        use NavEdge::{Free, Inner};
        add([0, 2, 3], [Free, Inner(2), Inner(1)]);
        add([0, 3, 1], [Inner(0), Free, Free]);
        add([2, 4, 3], [Free, Inner(3), Inner(0)]);
        add([4, 5, 3], [Free, Free, Inner(2)]);
        add([6, 8, 9], [Free, Free, Inner(5)]);
        add([6, 9, 7], [Inner(4), Free, Free]);
        let mut w = RenderWindow { cell: Some(GlobalId(1)), ..Default::default() };
        w.nav.on = true;
        w.nav.meshes = vec![m];
        w
    }

    #[test]
    fn flood_and_names() {
        let mut n = window().nav;
        n.tris = vec![(G, 1)];
        n.flood(false);
        assert_eq!(n.tris, [(G, 0), (G, 1), (G, 2), (G, 3)]);
        n.flood(true);
        assert_eq!(n.tris, [(G, 4), (G, 5)]);
        assert_eq!(NavEdit::named(&n.meshes[0], 2, 2), (G, 0, 1), "the lower triangle names the edge");
        assert_eq!(NavEdit::named(&n.meshes[0], 3, 0), (G, 3, 0));
        n.tris = vec![(G, 1), (G, 0)];
        assert_eq!(n.moving().len(), 4);
    }

    #[test]
    fn gap_between_edges() {
        let mut n = window().nav;
        // The ends of the edges in any order.
        for points in [[4, 5, 6, 7], [4, 7, 5, 6], [7, 5, 4, 6]] {
            n.points = points.map(|v| Point::At(G, v)).to_vec();
            let two = n.gap().unwrap();
            let at = |i: usize| Vec3::from(n.place(n.points[i]).unwrap()).truncate();
            let area: f32 = two.iter().map(|t| (at(t[1]) - at(t[0])).perp_dot(at(t[2]) - at(t[0]))).sum();
            assert_eq!(area, 20_000.0, "{points:?} {two:?}");
        }
        n.points = [2, 3, 6, 7].map(|v| Point::At(G, v)).to_vec();
        assert_eq!(n.gap(), None, "2–3 is an inner edge");
    }

    #[test]
    fn free_vertices_leave() {
        let mut w = window();
        w.nav.free = vec![[1.0; 3], [2.0; 3], [3.0; 3]];
        w.nav.points = vec![Point::Free(2), Point::At(G, 0), Point::Free(0)];
        w.drop_free(&[0]);
        assert_eq!((w.nav.points.clone(), w.nav.free.len()), (vec![Point::Free(1), Point::At(G, 0)], 2));
        assert_eq!(w.nav.place(Point::Free(1)), Some([3.0; 3]));
    }

    #[test]
    fn frame_takes_what_the_mode_asks() {
        let mut w = window();
        w.camera.target = Vec3::new(200.0, 50.0, 0.0);
        w.camera.pitch = -1.5;
        w.camera.distance = 1000.0;
        let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        let screen = w.screen(rect);
        let only = |triangles, vertices, edges| Kinds { triangles, vertices, edges };
        w.nav.kinds = only(false, true, false);
        w.nav_frame(&screen, rect, false);
        assert_eq!(w.nav.points.len(), 10, "each once");
        w.nav.kinds = only(false, false, true);
        w.nav.hidden.insert((G, 5));
        w.nav_frame(&screen, rect, false);
        assert_eq!((w.nav.points.len(), w.nav.edges.len()), (0, 12));
        w.nav.kinds = only(true, false, false);
        w.nav_frame(&screen, rect, false);
        assert_eq!(w.nav.tris.len(), 5);
        // As in the CK, several kinds at once.
        w.nav.kinds = only(true, false, true);
        w.nav_frame(&screen, rect, false);
        assert_eq!((w.nav.points.len(), w.nav.tris.len(), w.nav.edges.len()), (0, 5, 12));
    }
}
