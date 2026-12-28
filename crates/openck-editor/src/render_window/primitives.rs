//! Making triggers, rooms, portals and planes in the Render Window (docs/ck/render-window.md#примитивы).

use eframe::egui::{self, Key, PointerButton, Pos2};
use glam::{Mat4, Vec3};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{PLANE, PrimitiveKind, Session, Shape};
use openck_world::Transform;

use super::gizmo::Screen;
use super::lines::{box_corners, push_box, push_sphere};
use super::{Outcome, RenderWindow, moves};
use crate::i18n::tl;
use crate::render::{Line, Renderer};

/// Half the size of a primitive that is put by a click ⚠.
const DEFAULT: f32 = 64.0;
/// The same of an acoustic space.
const ACOUSTIC: f32 = 512.0;
/// Half the thickness of the line of a sound emitter, as in the files of the game.
const LINE: f32 = 8.0;
/// A shorter way of the pointer is a click, points.
const CLICK: f32 = 4.0;
const NEW: [u8; 4] = [255, 220, 60, 255];

/// What the buttons of the toolbar make.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Make {
    Trigger,
    Multibound,
    Occlusion,
    Room,
    Collision,
    /// A hole in the navmesh while the game runs.
    NavCut,
    Current,
    Sound,
    Acoustic,
}

impl Make {
    /// The type of the form to be chosen first.
    pub fn form(self) -> Option<Sig> {
        match self {
            Make::Trigger => Some(Sig(*b"ACTI")),
            Make::Sound => Some(Sig(*b"SOUN")),
            Make::Acoustic => Some(Sig(*b"ASPC")),
            _ => None,
        }
    }

    /// `None` without the form it needs.
    pub fn kind(self, form: Option<GlobalId>) -> Option<PrimitiveKind> {
        Some(match self {
            Make::Trigger => PrimitiveKind::Trigger(form?),
            Make::Sound => PrimitiveKind::Sound(form?),
            Make::Acoustic => PrimitiveKind::Acoustic(form?),
            Make::Multibound => PrimitiveKind::Multibound,
            Make::Occlusion => PrimitiveKind::Occlusion,
            Make::Room => PrimitiveKind::Room,
            Make::Collision => PrimitiveKind::Collision,
            Make::NavCut => PrimitiveKind::NavCut,
            Make::Current => PrimitiveKind::Current,
        })
    }

    /// The CK puts these round what is selected.
    fn round(self, shape: Shape) -> bool {
        matches!(self, Make::Trigger | Make::Multibound | Make::Occlusion | Make::Room) || self == Make::Collision && shape == Shape::Box
    }
}

/// A primitive that is being drawn out.
pub struct New {
    kind: PrimitiveKind,
    shape: Shape,
    /// Where the button was pressed: on the screen and in the scene.
    from: Option<(Pos2, Vec3)>,
    now: Option<(Transform, [f32; 3])>,
}

/// A primitive standing on the horizontal plane of `a`, drawn from it to `b`; the points and the place are of the scene.
fn drawn(kind: PrimitiveKind, shape: Shape, a: Vec3, b: Option<Vec3>) -> (Transform, [f32; 3]) {
    let side = if matches!(kind, PrimitiveKind::Acoustic(_)) { ACOUSTIC } else { DEFAULT };
    let mut t = Transform::default();
    let Some(b) = b else {
        let half = match shape {
            Shape::Plane => [side, PLANE, side],
            Shape::Line => [side, LINE, LINE],
            _ => [side; 3],
        };
        t.pos = (a + Vec3::Z * half[2]).to_array();
        return (t, half);
    };
    let (d, middle) = (b - a, (a + b) * 0.5);
    let long = (d.truncate().length() * 0.5).max(1.0);
    let half = match shape {
        Shape::Box => [(d.x.abs() * 0.5).max(1.0), (d.y.abs() * 0.5).max(1.0), side],
        Shape::Sphere => [long * 2.0; 3],
        Shape::Plane => [long, PLANE, side],
        Shape::Line => [long, LINE, LINE],
    };
    t.pos = match shape {
        Shape::Sphere => a.to_array(),
        _ => (middle.truncate().extend(a.z) + Vec3::Z * half[2]).to_array(),
    };
    if matches!(shape, Shape::Plane | Shape::Line) {
        // The angles of the game go clockwise.
        t.rotate_world(2, -d.y.atan2(d.x));
    }
    (t, half)
}

impl RenderWindow {
    /// A button of the toolbar: a primitive round the selection at once, or one to be drawn in the scene.
    pub fn make(&mut self, what: Make, shape: Shape, form: Option<GlobalId>, s: &mut Session, r: &mut Renderer) -> Outcome {
        let mut out = Outcome::default();
        let Some(kind) = what.kind(form) else { return out };
        match self.around(r).filter(|_| what.round(shape)) {
            Some((t, mut half)) => {
                if shape == Shape::Sphere {
                    half = [half.into_iter().fold(1.0, f32::max); 3];
                }
                self.put_new(s, kind, shape, t, half, &mut out);
            }
            None => self.new = Some(New { kind, shape, from: None, now: None }),
        }
        out
    }

    fn put_new(&mut self, s: &mut Session, kind: PrimitiveKind, shape: Shape, t: Transform, half: [f32; 3], out: &mut Outcome) {
        let Some(cell) = self.cell else { return };
        let r = s.place_primitive(kind, shape, half, cell, t);
        if let Some(g) = self.done(r, out) {
            self.show.primitives = true;
            self.adopt(vec![g], out);
        }
    }

    /// The box round the selected references: along the axes of the reference if it is one, else of the world.
    fn around(&self, r: &mut Renderer) -> Option<(Transform, [f32; 3])> {
        let items: Vec<_> = self.selection.iter().filter_map(|g| self.item(*g)).collect();
        let mut t = Transform { rot: if let [one] = items[..] { one.at.rot } else { [0.0; 3] }, ..Default::default() };
        let back = moves::matrix(&t, Vec3::ZERO).inverse();
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for it in &items {
            let (a, b) = self.box_of(it, r);
            for p in box_corners(a, b) {
                let p = back.transform_point3(it.world.transform_point3(p));
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        if items.is_empty() {
            return None;
        }
        t.pos = (back.inverse().transform_point3((lo + hi) * 0.5) + self.origin).to_array();
        Some((t, ((hi - lo) * 0.5).max(Vec3::ONE).to_array()))
    }

    /// The mouse while a primitive is being drawn. `false`: it is not.
    pub(super) fn new_input(&mut self, ui: &egui::Ui, resp: &egui::Response, screen: &Screen, s: &mut Session, r: &mut Renderer, out: &mut Outcome) -> bool {
        if self.new.is_none() {
            return false;
        }
        if resp.secondary_clicked() || !ui.ctx().wants_keyboard_input() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.new = None;
            return true;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let grid = if self.snap.move_on { self.snap.grid } else { 0.0 };
        let origin = self.origin;
        let snapped = |p: Vec3| {
            let w = p + origin;
            Vec3::new(moves::snap(w.x, grid), moves::snap(w.y, grid), w.z) - origin
        };
        let (down, up, press) = ui.input(|i| {
            (i.pointer.button_pressed(PointerButton::Primary), i.pointer.button_released(PointerButton::Primary), i.pointer.interact_pos())
        });
        if down
            && resp.hovered()
            && let Some(p) = press
            && let Some(at) = self.spot_at(r, screen, p)
        {
            self.new.as_mut().unwrap().from = Some((p, snapped(at)));
        }
        let from = self.new.as_ref().unwrap().from;
        if let (Some((p0, a)), Some(p)) = (from, press) {
            let ray = self.ray(screen, p);
            let b = ray.plane(a, Vec3::Z).map(|t| snapped(ray.at(t))).filter(|_| p.distance(p0) > CLICK);
            let n = self.new.as_mut().unwrap();
            n.now = Some(drawn(n.kind, n.shape, a, b));
            ui.ctx().request_repaint();
        }
        if up
            && from.is_some()
            && let Some(New { kind, shape, now: Some((mut t, half)), .. }) = self.new.take()
        {
            t.pos = (Vec3::from(t.pos) + origin).to_array();
            self.put_new(s, kind, shape, t, half, out);
        }
        true
    }

    pub(super) fn push_new(&self, out: &mut Vec<Line>) {
        let Some(New { shape, now: Some((t, half)), .. }) = &self.new else { return };
        push_primitive(out, &moves::matrix(t, Vec3::ZERO), *shape as u32, Vec3::from(*half), NEW);
    }

    pub(super) fn new_status(&self) -> Option<String> {
        self.new.as_ref().map(|_| tl("Drag to draw the primitive, click for the usual size; Esc or a right click cancels").to_string())
    }

    /// Portal mode, linking and joining.
    pub(super) fn rooms(&mut self, what: super::View, s: &mut Session, out: &mut Outcome) {
        use super::View;
        let chosen = self.selected();
        let r = match what {
            View::Portal => {
                let Some(cell) = self.cell else { return };
                // In the order of choosing.
                let rooms = self.selection.clone();
                let r = s.place_portal(&rooms, cell, [DEFAULT, PLANE, DEFAULT]);
                if let Some(g) = self.done(r, out) {
                    self.adopt(vec![g], out);
                }
                return;
            }
            View::LinkPortal => s.link_portals(&chosen),
            View::DetachPortal => s.detach_portals(&chosen),
            _ => s.join_rooms(&chosen).map(drop),
        };
        if self.done(r, out).is_some() {
            self.read = None;
            out.changed = true;
        }
    }
}

pub(super) fn push_primitive(out: &mut Vec<Line>, world: &Mat4, shape: u32, half: Vec3, color: [u8; 4]) {
    match shape {
        2 => push_sphere(out, world, half, color),
        _ => push_box(out, world, (-half, half), color),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing() {
        let (a, b) = (Vec3::new(10.0, 10.0, 5.0), Vec3::new(110.0, 10.0, 5.0));
        let (t, half) = drawn(PrimitiveKind::Room, Shape::Box, a, Some(b + Vec3::Y * 40.0));
        assert_eq!((t.pos, half), ([60.0, 30.0, 5.0 + DEFAULT], [50.0, 20.0, DEFAULT]));
        assert_eq!(drawn(PrimitiveKind::Collision, Shape::Sphere, a, Some(b)), (Transform { pos: a.to_array(), ..Default::default() }, [100.0; 3]));
        // A plane goes from one point to the other.
        let c = a + Vec3::new(0.0, 100.0, 0.0);
        let (t, half) = drawn(PrimitiveKind::Occlusion, Shape::Plane, a, Some(c));
        let end = t.apply([half[0], 0.0, -half[2]]);
        assert!((Vec3::from(end) - c).length() < 1e-3, "{end:?}");
        assert_eq!(drawn(PrimitiveKind::Acoustic(GlobalId(1)), Shape::Box, a, None).1, [ACOUSTIC; 3]);
    }
}
