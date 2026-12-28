//! The mouse and the keys of the Render Window (docs/ck/render-window.md).

use eframe::egui::{self, Key, PointerButton, Pos2};
use glam::Vec3;
use openck_plugins::GlobalId;
use openck_session::{BaseKind, LampPart, Session};
use openck_world::Transform;
use openck_world::rooms::{PORTAL, ROOM};

use super::gizmo::{Screen, Tool, segment_distance};
use super::lines::{box_corners, box_edges};
use super::keys::Chord;
use super::moves;
use super::{Drag, Outcome, RenderWindow, View, corner};
use crate::objects::Action;
use crate::render::pick::Ray;
use crate::render::{Renderer, camera::Camera};

/// How near to an edge of a trigger the pointer takes it, points.
const EDGE: f32 = 5.0;
/// A drag in the plane does not go farther than this: near the horizon a point of the picture is a mile.
const FAR: f32 = 60_000.0;
/// Radians, and the logarithm of the scale, in one point of the pointer's way.
const TURN_SPEED: f32 = 0.01;
const SCALE_SPEED: f32 = 0.005;

/// The next of the standard views: from the top, then from four sides.
fn next_view(c: &mut Camera) {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    const TOP: f32 = -1.55;
    if c.pitch > TOP + 0.01 && c.pitch.abs() > 0.01 {
        (c.yaw, c.pitch) = (0.0, TOP);
    } else if c.pitch.abs() > 0.01 {
        // From the south, looking north.
        (c.yaw, c.pitch) = (0.0, 0.0);
    } else {
        let quarter = ((c.yaw / FRAC_PI_2).round() * FRAC_PI_2 + FRAC_PI_2).rem_euclid(TAU);
        // After a full turn the top again.
        (c.yaw, c.pitch) = if !(0.01..=PI * 1.5 + 0.01).contains(&quarter) { (0.0, TOP) } else { (quarter, 0.0) };
    }
}

impl RenderWindow {
    pub(super) fn ray(&self, screen: &Screen, p: Pos2) -> Ray {
        let (x, y) = screen.unit(p);
        self.camera.ray(x, y, screen.rect.width() / screen.rect.height())
    }

    /// The nearest hit of a reference by its triangles, or by its box if it has none.
    pub(super) fn hit_ref(&self, r: &mut Renderer, ray: &Ray, skip: &[GlobalId]) -> Option<(f32, GlobalId)> {
        let mut best: Option<(f32, GlobalId)> = None;
        for it in &self.items {
            if it.primitive.is_some() || !self.visible(it) || skip.contains(&it.form) {
                continue;
            }
            let t = match Self::model_of(it, r) {
                _ if self.body_of(it).is_some() => self.body_of(it).and_then(|b| b.hit(it, r, ray)),
                Some(id) => r.hit(id, &it.world, ray),
                None => ray.placed_box(&it.world, it.bounds.0, it.bounds.1),
            };
            if let Some(t) = t.filter(|t| best.is_none_or(|b| *t < b.0)) {
                best = Some((t, it.form));
            }
        }
        best
    }

    pub(super) fn hit_land(&self, r: &Renderer, ray: &Ray) -> Option<f32> {
        let cells = self.cells.iter().filter(|_| self.show.land);
        let grounds = cells.filter_map(|c| Some((self.ground.get(&c.form)?, corner(c.grid?) - self.origin)));
        grounds.filter_map(|(g, at)| r.hit(g.model, &glam::Mat4::from_translation(at), ray)).min_by(f32::total_cmp)
    }

    /// A trigger or a plane whose edge is under the pointer.
    fn hit_edge(&self, screen: &Screen, p: Pos2) -> Option<GlobalId> {
        let mut best: Option<(f32, GlobalId)> = None;
        for it in self.items.iter().filter(|i| self.visible(i) && self.pickable(i)) {
            let Some(prim) = it.primitive else { continue };
            if self.portal_mode && !matches!(it.base, Some(ROOM | PORTAL)) {
                continue;
            }
            let half = Vec3::from(prim.half);
            let c = box_corners(-half, half).map(|p| screen.project(it.world.transform_point3(p)));
            let near = box_edges().filter_map(|(a, b)| Some(segment_distance(p, c[a]?, c[b]?))).fold(EDGE, f32::min);
            if near < best.map_or(EDGE, |b| b.0) {
                best = Some((near, it.form));
            }
        }
        best.map(|b| b.1)
    }

    /// The reference under the pointer and the point it is touched at.
    fn pick(&self, r: &mut Renderer, screen: &Screen, p: Pos2) -> Option<(GlobalId, Vec3)> {
        let ray = self.ray(screen, p);
        if let Some(g) = self.hit_edge(screen, p) {
            return Some((g, self.item(g)?.world.w_axis.truncate()));
        }
        if self.portal_mode {
            return None;
        }
        let land = self.hit_land(r, &ray).unwrap_or(f32::INFINITY);
        let skip: Vec<GlobalId> = self.items.iter().filter(|i| !self.pickable(i)).map(|i| i.form).collect();
        self.hit_ref(r, &ray, &skip).filter(|(t, _)| *t < land).map(|(t, g)| (g, ray.at(t)))
    }

    /// The point of the scene under the pointer: of anything seen, or of the horizontal plane through the camera's target.
    pub(super) fn spot_at(&self, r: &mut Renderer, screen: &Screen, p: Pos2) -> Option<Vec3> {
        let ray = self.ray(screen, p);
        let refs = self.hit_ref(r, &ray, &[]).map(|(t, _)| t);
        let hit = refs.into_iter().chain(self.hit_land(r, &ray)).min_by(f32::total_cmp);
        hit.or_else(|| ray.plane(self.camera.target, Vec3::Z)).filter(|t| *t < FAR * 2.0).map(|t| ray.at(t))
    }

    /// What the CK's one key does: a portal and rooms are linked, rooms alone joined or parted.
    pub(super) fn link_or_join(&self, s: &Session) -> View {
        if self.selection.iter().any(|g| s.is_portal(*g)) { View::LinkPortal } else { View::JoinRooms }
    }

    fn choose(&mut self, g: Option<GlobalId>, add: bool) {
        match g {
            Some(g) if add => match self.selection.iter().position(|x| *x == g) {
                Some(i) => {
                    self.selection.remove(i);
                }
                None => self.selection.push(g),
            },
            Some(g) => self.selection = vec![g],
            None if !add => self.selection.clear(),
            None => {}
        }
    }

    pub(super) fn input(&mut self, ui: &egui::Ui, resp: &egui::Response, s: &mut Session, r: &mut Renderer, out: &mut Outcome) {
        let screen = self.screen(resp.rect);
        let (mods, delta, wheel, press) =
            ui.input(|i| (i.modifiers, i.pointer.delta(), i.smooth_scroll_delta, i.pointer.press_origin()));
        let typing = ui.ctx().wants_keyboard_input();
        let held = |k: Key| !typing && ui.input(|i| i.key_down(k));
        let height = resp.rect.height();

        if !self.land_mode()
            && !self.nav_mode()
            && let Some(base) = resp.dnd_release_payload::<GlobalId>()
            && let Some(at) = ui.input(|i| i.pointer.latest_pos()).and_then(|p| self.spot_at(r, &screen, p))
        {
            self.place(s, *base, at, out);
        }

        // The camera.
        let idle = self.drag.is_none() && !self.drawing();
        if resp.dragged_by(PointerButton::Middle) || (resp.hovered() && idle && held(Key::Space)) {
            self.camera.pan(delta.x, delta.y, height);
        } else if resp.hovered() && idle && mods.shift && !ui.input(|i| i.pointer.any_down()) {
            self.orbit(delta);
        } else if resp.hovered() && idle && held(Key::V) && !mods.ctrl && !self.nav_mode() {
            self.zoom(-delta.y / 20.0);
        }
        if resp.hovered() {
            // With Shift the wheel goes sideways.
            let w = wheel.x + wheel.y;
            if w != 0.0 {
                self.zoom(w / 50.0);
            }
        }

        if self.land_mode() {
            self.land_input(ui, resp, &screen, s, r, out);
            if resp.hovered() && !typing && !self.drawing() {
                self.keys(ui, &screen, s, r, out);
            }
            return;
        }

        if self.nav_mode() {
            if self.new_input(ui, resp, &screen, s, r, out) {
                return;
            }
            let done = self.nav_input(ui, resp, &screen, s, r);
            out.changed |= done.changed;
            if resp.hovered() && !typing && !self.drawing() && self.drag.is_none() {
                self.keys(ui, &screen, s, r, out);
            }
            return;
        }

        if self.new_input(ui, resp, &screen, s, r, out) {
            return;
        }

        // Clicks.
        let picking = self.picking.is_some();
        if let Some(want) = self.picking.clone() {
            // An edit may have made the index of the world stale.
            let known = s.build_world().is_ok();
            let mut at = |p: Pos2| self.pick(r, &screen, p).map(|(g, _)| g).filter(|g| known && want.fits(s, *g));
            let end = if !typing && ui.input(|i| i.key_pressed(Key::Escape)) || resp.secondary_clicked() {
                Some(None)
            } else if resp.double_clicked() {
                Some(Some(resp.interact_pointer_pos().and_then(&mut at)))
            } else {
                None
            };
            let aimed = resp.hover_pos().filter(|_| delta != egui::Vec2::ZERO).map(|p| at(p).is_some());
            self.aimed = aimed.unwrap_or(self.aimed);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(if self.aimed { egui::CursorIcon::Crosshair } else { egui::CursorIcon::NotAllowed });
            }
            if let Some(target) = end {
                self.picking = None;
                self.aimed = false;
                out.target = target;
            }
        } else if let Some(a) = self.aim {
            if !typing && ui.input(|i| i.key_pressed(Key::Escape)) || resp.secondary_clicked() {
                self.aim = None;
            } else if (resp.clicked() || resp.double_clicked())
                && let Some((g, _)) = resp.interact_pointer_pos().and_then(|p| self.pick(r, &screen, p))
            {
                self.aim = None;
                self.aimed_at(a, g, s, out);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        } else if self.palette.is_some() {
            if !typing && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.palette_end = true;
            } else if (resp.clicked() || resp.double_clicked())
                && let Some(at) = resp.interact_pointer_pos().and_then(|p| self.spot_at(r, &screen, p))
            {
                self.put_palette(s, r, at, out);
            }
        } else if resp.double_clicked() {
            if let Some((g, _)) = resp.interact_pointer_pos().and_then(|p| self.pick(r, &screen, p)) {
                self.selection = vec![g];
                out.action = Some(Action::Open(self.owner(g)));
            }
        } else if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let g = self.pick(r, &screen, p).map(|(g, _)| g);
            self.choose(g, mods.ctrl);
        }
        if resp.secondary_clicked()
            && !picking
            && let Some(p) = resp.interact_pointer_pos()
        {
            // The menu is for what is under the pointer; a selected one keeps the others selected.
            if let Some((g, _)) = self.pick(r, &screen, p) {
                match self.selection.iter().position(|x| *x == g) {
                    Some(i) => {
                        let g = self.selection.remove(i);
                        self.selection.push(g);
                    }
                    None => self.selection = vec![g],
                }
            }
            self.spot = self.spot_at(r, &screen, p);
        }

        // Drags.
        let axis = [Key::X, Key::Y, Key::Z].into_iter().position(|k| held(k) && !mods.ctrl);
        if let Some(p) = press {
            // Nothing is moved while a reference is pointed at.
            if resp.drag_started_by(PointerButton::Primary) && !picking {
                self.start_left(r, &screen, p, axis, Self::lamp_part(ui).filter(|_| !typing));
            } else if resp.drag_started_by(PointerButton::Secondary) {
                let on = !picking && self.pick(r, &screen, p).is_some_and(|(g, _)| self.selection.contains(&g));
                self.drag = Some(if on {
                    let from = self.chosen();
                    let pivot = moves::pivot(&from);
                    Drag::Turn { from, pivot, axis: Vec3::AXES[axis.unwrap_or(2)], angle: 0.0, by_ring: false }
                } else {
                    Drag::Orbit
                });
            }
        }
        if self.drag.is_some() && !typing && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.cancel();
        }
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            self.go_on(&screen, p, delta);
        }
        if resp.drag_stopped() {
            self.finish(&screen, resp.interact_pointer_pos(), mods.ctrl, s, out);
        }

        if resp.hovered() && !typing && self.drag.is_none() {
            self.keys(ui, &screen, s, r, out);
        }
    }

    /// Round the last selected reference (the CK's bRotateCameraAroundLastSelection), or in front of the camera.
    pub(super) fn orbit(&mut self, d: egui::Vec2) {
        let pivot = self.primary().and_then(|g| self.item(g)).map_or(self.camera.target, |i| i.world.w_axis.truncate());
        self.camera.orbit(pivot, d.x, d.y);
    }

    fn zoom(&mut self, steps: f32) {
        // Up close the camera goes on forward instead of stopping before its target.
        let before = self.camera.distance;
        self.camera.zoom(steps);
        if steps > 0.0 && self.camera.distance < 100.0 {
            self.camera.distance = before.min(100.0);
            self.camera.target += self.camera.forward() * 12.0 * steps;
        }
    }

    fn start_left(&mut self, r: &mut Renderer, screen: &Screen, p: Pos2, held: Option<usize>, part: Option<LampPart>) {
        let ray = self.ray(screen, p);
        let from = self.chosen();
        let pivot = moves::pivot(&from);
        let along = |from, axis: Vec3, world| {
            let start = ray.along(pivot - self.origin, axis)?;
            Some(Drag::Along { from, start, pivot, axis, world })
        };
        if let Some(part) = part.filter(|_| !from.is_empty()) {
            // As in the CK: a lamp has its light changed, not its size.
            let (lamps, from): (moves::Places, moves::Places) = from.into_iter().partition(|(g, _)| self.item(*g).is_some_and(|i| i.light.is_some()));
            let lamps: Vec<(GlobalId, f32)> = lamps.iter().filter_map(|(g, _)| Some((*g, self.item(*g)?.light?.radius))).collect();
            if !lamps.is_empty() {
                self.drag = Some(Drag::Lamp { lamps, part, from: if part == LampPart::Radius { from } else { Vec::new() }, way: 0.0 });
            } else if part == LampPart::Radius {
                self.drag = Some(Drag::Scale { from, way: 0.0 });
            }
            return;
        }
        if !from.is_empty()
            && let Some(i) = held
        {
            self.drag = along(from, Vec3::AXES[i], true);
            return;
        }
        if let (Some(tool), Some(i)) = (self.tool, self.gizmo(screen).and_then(|g| g.hit(p))) {
            if tool == Tool::Scale
                && let [(form, t)] = from[..]
                && let Some(p) = self.item(form).and_then(|i| i.primitive)
            {
                let dir = moves::axis(Some(&t), i);
                let start = ray.along(pivot - self.origin, dir);
                self.drag = start.map(|start| Drag::Size { form, from: p.half, pivot, axis: i, dir, start });
                return;
            }
            let axis = moves::axis(from.last().map(|(_, t)| t).filter(|_| self.local), i);
            self.drag = match tool {
                Tool::Move => along(from, axis, !self.local),
                Tool::Rotate => Some(Drag::Turn { from, pivot, axis, angle: 0.0, by_ring: true }),
                Tool::Scale => Some(Drag::Scale { from, way: 0.0 }),
            };
            return;
        }
        // Only a selected reference is moved: a wall must not go with a frame that has begun on it.
        let Some((_, touched)) = self.pick(r, screen, p).filter(|(g, _)| self.selection.contains(g)) else {
            self.drag = Some(Drag::Frame(p));
            return;
        };
        // The grabbed point stays under the pointer, at its height.
        let start = ray.plane(touched, Vec3::Z).map_or(touched, |t| ray.at(t));
        self.drag = Some(Drag::Plane { from: self.chosen(), start });
    }

    /// Show the references where the drag has brought them.
    fn go_on(&mut self, screen: &Screen, p: Pos2, delta: egui::Vec2) {
        let ray = self.ray(screen, p);
        let (origin, grid) = (self.origin, if self.snap.move_on { self.snap.grid } else { 0.0 });
        let step = if self.snap.turn_on { self.snap.angle.to_radians() } else { 0.0 };
        let eye = self.camera.eye();
        let first = |from: &[(GlobalId, Transform)]| from.last().map_or(Vec3::ZERO, |(_, t)| Vec3::from(t.pos));
        let frame = self.snap_frame().filter(|_| grid > 0.0);
        // With a snap reference the first goes by its grid, the others with it.
        let by_frame = |from: &[(GlobalId, Transform)], d: Vec3| frame.as_ref().map(|f| moves::on_grid_of(f, first(from) + d, grid) - first(from));
        let places = match &mut self.drag {
            None | Some(Drag::Frame(_)) => return,
            Some(Drag::Orbit) => return self.orbit(delta),
            Some(Drag::Size { form, from, pivot, axis, dir, start }) => {
                let (form, axis) = (*form, *axis);
                let Some(t) = ray.along(*pivot - origin, *dir).filter(|t| t.abs() < FAR) else { return };
                let mut half = *from;
                let Some(it) = self.index.get(&form).map(|i| &mut self.items[*i]) else { return };
                let Some(p) = &mut it.primitive else { return };
                let long = moves::snap(half[axis] + (t - *start) / it.at.scale, grid * 0.5).max(1.0);
                match p.shape {
                    2 => half = [long; 3],
                    // A plane has no thickness to change.
                    3 if axis == 1 => {}
                    _ => half[axis] = long,
                }
                p.half = half;
                return;
            }
            Some(Drag::Along { from, start, pivot, axis, world }) => {
                let Some(t) = ray.along(*pivot - origin, *axis).filter(|t| t.abs() < FAR) else { return };
                let way = t - *start;
                // On the grid of the world; along a tilted axis by whole steps.
                let free = if *world { moves::snap_delta(first(from), *axis * way, grid) } else { *axis * moves::snap(way, grid) };
                let d = by_frame(from, *axis * way).unwrap_or(free);
                moves::moved(from, d)
            }
            Some(Drag::Plane { from, start }) => {
                let Some(t) = ray.plane(*start, Vec3::Z).filter(|t| *t < FAR) else { return };
                let mut d = ray.at(t) - *start;
                d.z = 0.0;
                moves::moved(from, by_frame(from, d).unwrap_or_else(|| moves::snap_delta(first(from), d, grid)))
            }
            Some(Drag::Turn { from, pivot, axis, angle, by_ring }) => {
                *angle += if *by_ring {
                    let Some(c) = screen.project(*pivot - origin) else { return };
                    let (a, b) = (p - delta - c, p - c);
                    // Counterclockwise on the screen, where Y goes down.
                    let turn = -(a.x * b.y - a.y * b.x).atan2(a.x * b.x + a.y * b.y);
                    if axis.dot(eye + origin - *pivot) >= 0.0 { turn } else { -turn }
                } else {
                    delta.x * TURN_SPEED
                };
                moves::turned(from, *pivot, *axis, moves::snap(*angle, step))
            }
            Some(Drag::Scale { from, way }) => {
                *way += delta.x - delta.y;
                moves::scaled(from, (*way * SCALE_SPEED).exp())
            }
            Some(Drag::Lamp { lamps, part, from, way }) => {
                *way += delta.x - delta.y;
                let k = (*way * SCALE_SPEED).exp();
                if *part == LampPart::Radius {
                    for (g, was) in lamps.iter() {
                        if let Some(l) = self.index.get(g).and_then(|i| self.items[*i].light.as_mut()) {
                            l.radius = was * k;
                        }
                    }
                }
                moves::scaled(from, k)
            }
        };
        self.put(&places);
    }

    /// Put everything back where it was.
    fn cancel(&mut self) {
        if let Some(Drag::Size { form, from, .. }) = &self.drag
            && let Some(p) = self.index.get(form).and_then(|i| self.items[*i].primitive.as_mut())
        {
            p.half = *from;
        }
        if let Some(Drag::Lamp { lamps, .. }) = &self.drag {
            for (g, was) in lamps {
                if let Some(l) = self.index.get(g).and_then(|i| self.items[*i].light.as_mut()) {
                    l.radius = *was;
                }
            }
        }
        if let Some(Drag::Along { from, .. } | Drag::Plane { from, .. } | Drag::Turn { from, .. } | Drag::Scale { from, .. } | Drag::Lamp { from, .. }) = self.drag.take()
        {
            self.put(&from);
        }
    }

    fn finish(&mut self, screen: &Screen, p: Option<Pos2>, add: bool, s: &mut Session, out: &mut Outcome) {
        match self.drag.take() {
            None | Some(Drag::Orbit) => {}
            Some(Drag::Lamp { lamps, part, from, way }) => {
                let lamps: Vec<GlobalId> = lamps.iter().map(|l| l.0).collect();
                let r = s.scale_lamps(&lamps, part, (way * SCALE_SPEED).exp());
                out.changed |= self.done(r, out).unwrap_or(false);
                let places: moves::Places = from.iter().filter_map(|(g, _)| Some((*g, self.item(*g)?.at))).collect();
                if places != from {
                    self.commit(s, &places, out);
                }
            }
            Some(Drag::Size { form, from, .. }) => {
                let Some(p) = self.item(form).and_then(|i| i.primitive).filter(|p| p.half != from) else { return };
                let r = s.resize_primitive(form, p.half, None);
                out.changed |= self.done(r, out).is_some();
            }
            Some(Drag::Frame(a)) => {
                let Some(b) = p else { return };
                let frame = egui::Rect::from_two_pos(a, b);
                let middle = |i: &super::Item| i.world.transform_point3((i.bounds.0 + i.bounds.1) * 0.5);
                let inside = self.items.iter().filter(|i| self.visible(i) && self.pickable(i) && screen.project(middle(i)).is_some_and(|p| frame.contains(p)));
                let found: Vec<GlobalId> = inside.map(|i| i.form).collect();
                if !add {
                    self.selection.clear();
                }
                for g in found {
                    if !self.selection.contains(&g) {
                        self.selection.push(g);
                    }
                }
            }
            Some(Drag::Along { from, .. } | Drag::Plane { from, .. } | Drag::Turn { from, .. } | Drag::Scale { from, .. }) => {
                let places: moves::Places = from.iter().filter_map(|(g, _)| Some((*g, self.item(*g)?.at))).collect();
                if places != from {
                    self.commit(s, &places, out);
                }
            }
        }
    }

    /// Let each selected reference down onto what is below it; one that is under everything stays.
    pub(super) fn drop_down(&mut self, s: &mut Session, r: &mut Renderer, out: &mut Outcome) {
        // Markers are not the ground.
        let marks = self.items.iter().filter(|i| !matches!(i.kind, BaseKind::Object | BaseKind::Tree)).map(|i| i.form);
        let skip: Vec<GlobalId> = marks.chain(self.selection.iter().copied()).collect();
        let mut places = Vec::new();
        for (g, mut t) in self.chosen() {
            let Some(it) = self.item(g) else { continue };
            let (lo, hi) = self.box_of(it, r);
            let c = box_corners(lo, hi).map(|p| it.world.transform_point3(p));
            let bottom = c.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
            let top = c.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max);
            let middle = it.world.transform_point3((lo + hi) * 0.5);
            // From the middle: a thing sunk into the ground a little comes up.
            let ray = Ray { origin: middle.truncate().extend((bottom + top) * 0.5), dir: Vec3::NEG_Z };
            let refs = self.hit_ref(r, &ray, &skip).map(|(t, _)| t);
            if let Some(d) = refs.into_iter().chain(self.hit_land(r, &ray)).min_by(f32::total_cmp) {
                let up = ray.origin.z - d - bottom;
                if up.abs() > 0.01 {
                    t.pos[2] += up;
                    places.push((g, t));
                }
            }
        }
        self.commit(s, &places, out);
    }

    pub(super) fn next_view(&mut self) {
        next_view(&mut self.camera);
    }

    /// The camera over the selection.
    pub(super) fn look_down(&mut self) {
        self.focus();
        (self.camera.yaw, self.camera.pitch) = (0.0, -1.55);
    }

    fn keys(&mut self, ui: &egui::Ui, screen: &Screen, s: &mut Session, r: &mut Renderer, out: &mut Outcome) {
        // Without the repeats of a held key, which would flicker the switches.
        let (keys, copy, cut, paste, pointer) = ui.input(|i| {
            let mut keys: Vec<Chord> = Vec::new();
            let (mut copy, mut cut, mut paste) = (false, false, false);
            for e in &i.events {
                match e {
                    egui::Event::Key { key, physical_key, pressed: true, repeat: false, modifiers } => keys.push(Chord::of(*key, *physical_key, *modifiers)),
                    egui::Event::Copy => copy = true,
                    egui::Event::Cut => cut = true,
                    egui::Event::Paste(_) => paste = true,
                    _ => {}
                }
            }
            (keys, copy, cut, paste.then_some(i.modifiers.shift), i.pointer.hover_pos())
        });
        let (copy, cut, paste) = if self.land_mode() || self.nav_mode() { (false, false, None) } else { (copy, cut, paste) };
        if (copy || cut) && !self.selection.is_empty() {
            self.copy(ui.ctx());
        }
        if cut {
            self.delete(s, out);
        }
        match paste {
            Some(true) => self.paste(s, None, out),
            Some(false) => {
                if let Some(p) = pointer.and_then(|p| self.spot_at(r, screen, p)) {
                    self.paste(s, Some(p), out);
                }
            }
            None => {}
        }
        for c in keys {
            if self.nav_key(c.mods, c.key, s, r, out) || self.land_key(c.mods, c.key, r) {
                continue;
            }
            self.bound(ui.ctx(), c, pointer, screen, s, r, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_go_round() {
        let mut c = Camera::default();
        let mut seen = Vec::new();
        for _ in 0..6 {
            next_view(&mut c);
            seen.push(((c.yaw.to_degrees()).round() as i32, c.pitch < -1.0));
        }
        assert_eq!(seen, [(0, true), (0, false), (90, false), (180, false), (270, false), (0, true)]);
    }

    #[test]
    fn zoom_goes_through() {
        let mut w = RenderWindow { camera: Camera { distance: 60.0, ..Default::default() }, ..Default::default() };
        let (eye, f) = (w.camera.eye(), w.camera.forward());
        w.zoom(2.0);
        assert!((w.camera.eye() - eye).dot(f) > 20.0);
        assert_eq!(w.camera.distance, 60.0);
    }

    #[test]
    fn choosing() {
        let mut w = RenderWindow::default();
        let (a, b) = (GlobalId(1), GlobalId(2));
        w.choose(Some(a), false);
        w.choose(Some(b), true);
        assert_eq!(w.selection, [a, b]);
        w.choose(Some(a), true);
        w.choose(None, true);
        assert_eq!(w.selection, [b]);
        w.choose(None, false);
        assert!(w.selection.is_empty());
    }
}
