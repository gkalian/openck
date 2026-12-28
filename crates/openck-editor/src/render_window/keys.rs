//! The keys of the Render Window: what each does, by which it is called now, and what they do to the scene
//! (docs/ck/render-window.md#клавиши-ck). The landscape and the navmesh have keys of their own.

use eframe::egui::{self, Key};
use glam::Vec3;
use openck_plugins::GlobalId;
use openck_session::{LampPart, Session, Shape};
use openck_world::Transform;

use super::gizmo::{Screen, Tool};
use super::moves::{self, Quick};
use super::{ALT, CTRL, Make, Mods, Outcome, PLAIN, RenderWindow, SHIFT, View, filter};
use crate::commands::Cmd;
use crate::i18n::tl;
use crate::objects::Action;
use crate::render::Renderer;
use crate::render::made::CELL;
use crate::render::pick::Ray;

const CTRL_SHIFT: Mods = (true, false, true);
/// The CK's fRaiseObjectDistance:General.
const RAISE: f32 = 3.0;
/// How high over the ground «Drop camera» leaves it.
const EYES: f32 = 128.0;

/// A key with its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub mods: Mods,
    pub key: Key,
}

impl Chord {
    pub fn text(self) -> String {
        let (ctrl, alt, shift) = self.mods;
        let mut t = String::new();
        for (on, name) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
            if on {
                t += name;
            }
        }
        t += match self.key {
            Key::OpenBracket => "[",
            Key::CloseBracket => "]",
            Key::Minus => "-",
            Key::Equals => "=",
            Key::Slash => "/",
            Key::Backslash => "\\",
            Key::Semicolon => ";",
            Key::Quote => "'",
            Key::Backtick => "`",
            Key::Comma => ",",
            Key::Period => ".",
            Key::Delete => "Del",
            k => k.name(),
        };
        t
    }

    pub fn parse(t: &str) -> Option<Chord> {
        let (mut mods, mut rest) = (PLAIN, t.trim());
        loop {
            let (on, cut) = match () {
                () if rest.len() > 5 && rest.starts_with("Ctrl+") => (&mut mods.0, 5),
                () if rest.len() > 4 && rest.starts_with("Alt+") => (&mut mods.1, 4),
                () if rest.len() > 6 && rest.starts_with("Shift+") => (&mut mods.2, 6),
                () => break,
            };
            *on = true;
            rest = &rest[cut..];
        }
        let key = Key::ALL.iter().copied().find(|k| Chord { mods: PLAIN, key: *k }.text() == rest)?;
        Some(Chord { mods, key })
    }

    /// From an event: with Shift a digit is reported as the sign over it, in another layout a letter by its place.
    pub fn of(key: Key, physical: Option<Key>, m: egui::Modifiers) -> Chord {
        let digit = |k: Key| (Key::Num0 as u8..=Key::Num9 as u8).contains(&(k as u8));
        let signs = physical.filter(|p| digit(*p) || matches!(p, Key::OpenBracket | Key::CloseBracket | Key::Minus | Key::Equals | Key::Slash));
        Chord { mods: (m.ctrl, m.alt, m.shift), key: signs.unwrap_or(key) }
    }
}

/// What is told by the next click on a reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Snap,
    Position,
    Rotation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    View(View),
    /// Done by the application.
    Ask(Cmd),
    Tool(Option<Tool>),
    /// The step of the grid times this.
    Step(f32),
    Ortho,
    Veil,
    Unveil,
    /// Hide the selected or show them again, without the step between.
    HideChosen,
    Children { opposite: bool },
    Focus,
    DropCamera,
    Follow,
    DropDown,
    Raise,
    Clear,
    Quick(Quick),
    Aim(Aim),
    ForgetSnap,
    Resnap,
    ToCell,
    MoveHere { in_place: bool },
    PickTrees,
    Batch,
    LinkRooms,
    Delete,
}

pub struct Bind {
    pub label: &'static str,
    pub chord: Chord,
    pub act: Act,
}

const fn b(label: &'static str, mods: Mods, key: Key, act: Act) -> Bind {
    Bind { label, chord: Chord { mods, key }, act }
}

const fn show(label: &'static str, mods: Mods, key: Key) -> Bind {
    b(label, mods, key, Act::View(View::Show(label)))
}

/// The CK's keys. A label is what the settings know a key by.
pub const KEYS: &[Bind] = &[
    b("Select", PLAIN, Key::R, Act::Tool(None)),
    b("Move", PLAIN, Key::E, Act::Tool(Some(Tool::Move))),
    b("Rotate", PLAIN, Key::W, Act::Tool(Some(Tool::Rotate))),
    b("Scale", PLAIN, Key::Num2, Act::Tool(Some(Tool::Scale))),
    b("Local gizmo orientation", PLAIN, Key::G, Act::View(View::LocalAxes)),
    b("Snap to grid", PLAIN, Key::Q, Act::View(View::SnapGrid)),
    b("Snap to angle", CTRL, Key::Q, Act::View(View::SnapAngle)),
    b("Smaller snap units", PLAIN, Key::OpenBracket, Act::Step(0.5)),
    b("Larger snap units", PLAIN, Key::CloseBracket, Act::Step(2.0)),
    b("Snap to a reference: click it", SHIFT, Key::Q, Act::Aim(Aim::Snap)),
    b("Forget the snap reference", ALT, Key::Q, Act::ForgetSnap),
    b("Snap the selected again", SHIFT, Key::K, Act::Resnap),
    b("Take the rotation of the clicked", CTRL, Key::A, Act::Aim(Aim::Rotation)),
    b("Take the position of the clicked", CTRL_SHIFT, Key::A, Act::Aim(Aim::Position)),
    b("Drop to the ground", PLAIN, Key::F, Act::DropDown),
    b("Raise", ALT, Key::G, Act::Raise),
    b("Reset rotation", CTRL, Key::K, Act::Quick(Quick::ResetRotation)),
    b("Duplicate", CTRL, Key::D, Act::View(View::Duplicate)),
    b("Delete", PLAIN, Key::Delete, Act::Delete),
    b("Clear the selection", PLAIN, Key::D, Act::Clear),
    b("Move the copied here", CTRL, Key::M, Act::MoveHere { in_place: false }),
    b("Move the copied to the same place of this cell", CTRL_SHIFT, Key::M, Act::MoveHere { in_place: true }),
    b("Reference Batch Action…", PLAIN, Key::Minus, Act::Batch),
    b("Search & Replace…", CTRL, Key::F, Act::Ask(Cmd::Swap)),
    b("Object Palette", SHIFT, Key::O, Act::Ask(Cmd::Palette)),
    b("Isometric", PLAIN, Key::C, Act::View(View::NextAngle)),
    b("Top", PLAIN, Key::T, Act::View(View::Top)),
    b("Orthographic", PLAIN, Key::Num0, Act::Ortho),
    b("Focus camera", SHIFT, Key::F, Act::Focus),
    b("Put the camera on the ground", ALT, Key::Z, Act::DropCamera),
    b("Read cells round the camera", ALT, Key::A, Act::Follow),
    b("Open the cell of the selected", CTRL, Key::L, Act::ToCell),
    b("Refresh", PLAIN, Key::F5, Act::View(View::Refresh)),
    b("Next visibility", PLAIN, Key::Num1, Act::Veil),
    b("Next visibility of the opposite children", SHIFT, Key::Num1, Act::Children { opposite: true }),
    b("Next visibility of the children", CTRL, Key::Num1, Act::Children { opposite: false }),
    b("Hide or show the selected", CTRL_SHIFT, Key::C, Act::HideChosen),
    b("Show all hidden", ALT, Key::Num1, Act::Unveil),
    show("Objects", SHIFT, Key::C),
    show("Landscape", SHIFT, Key::L),
    show("Water", PLAIN, Key::O),
    show("Markers", PLAIN, Key::M),
    show("Light markers", CTRL, Key::I),
    show("Sound markers", CTRL, Key::N),
    show("Trees", ALT, Key::T),
    show("Grass", PLAIN, Key::Num8),
    show("Collision Geometry", PLAIN, Key::F4),
    show("Occlusion Planes", PLAIN, Key::U),
    show("Fog", CTRL, Key::Num5),
    show("Sky", PLAIN, Key::Num6),
    show("Shadows", PLAIN, Key::Num5),
    show("Bright lights", PLAIN, Key::A),
    show("Light radius", PLAIN, Key::L),
    show("Cell borders", PLAIN, Key::B),
    show("Grid", PLAIN, Key::Equals),
    show("Wireframe", PLAIN, Key::Num7),
    show("Single cell", PLAIN, Key::N),
    b("Do not pick trees", CTRL, Key::T, Act::PickTrees),
    b("Picking Preferences", PLAIN, Key::Slash, Act::Ask(Cmd::PickPrefs)),
    b("Create a Multibound Cube", CTRL, Key::B, Act::View(View::Make(Make::Multibound, Shape::Box))),
    b("Portal mode: only rooms and portals are chosen", CTRL, Key::P, Act::View(View::PortalMode)),
    b("Link a portal to rooms, join rooms", ALT, Key::L, Act::LinkRooms),
];

/// Keys that do the same always: of the modes, of the clipboard, of the undo, and those held while the mouse moves.
pub const FIXED: &[(Mods, Key)] = &[
    (PLAIN, Key::H),
    (CTRL, Key::E),
    (CTRL, Key::C),
    (CTRL, Key::X),
    (CTRL, Key::V),
    (CTRL_SHIFT, Key::V),
    (CTRL, Key::S),
    (CTRL, Key::Z),
    (CTRL, Key::Y),
    (PLAIN, Key::S),
    (ALT, Key::S),
    ((true, true, false), Key::S),
    (ALT, Key::B),
    (PLAIN, Key::X),
    (PLAIN, Key::Y),
    (PLAIN, Key::Z),
    (PLAIN, Key::V),
    (PLAIN, Key::Space),
    (PLAIN, Key::Escape),
];

/// The keys as the user has them, in the order of [`KEYS`]; `None`: not called by a key.
#[derive(Clone, Debug, PartialEq)]
pub struct Keys(Vec<Option<Chord>>);

impl Default for Keys {
    fn default() -> Self {
        Keys(KEYS.iter().map(|k| Some(k.chord)).collect())
    }
}

impl Keys {
    /// Only what differs from the CK's: `label:key`, a bar between them.
    pub fn to_text(&self) -> String {
        let changed = KEYS.iter().zip(&self.0).filter(|(k, c)| **c != Some(k.chord));
        changed.map(|(k, c)| format!("{}:{}", k.label, c.map(Chord::text).unwrap_or_default())).collect::<Vec<_>>().join("|")
    }

    pub fn parse(t: &str) -> Keys {
        let mut keys = Keys::default();
        for (label, key) in t.split('|').filter_map(|p| p.rsplit_once(':').or_else(|| p.split_once(':'))) {
            if let Some(i) = KEYS.iter().position(|k| k.label == label)
                && (key.is_empty() || Chord::parse(key).is_some())
            {
                keys.0[i] = Chord::parse(key);
            }
        }
        // A file edited by hand may give one key twice: the first has it.
        for i in 1..keys.0.len() {
            if keys.0[i].is_some() && keys.0[..i].contains(&keys.0[i]) {
                keys.0[i] = None;
            }
        }
        keys
    }

    pub fn get(&self, i: usize) -> Option<Chord> {
        self.0[i]
    }

    fn find(&self, c: Chord) -> Option<&'static Bind> {
        self.0.iter().position(|x| *x == Some(c)).map(|i| &KEYS[i])
    }

    /// Give the key to an action; the label of the one that has lost it. A key of [`FIXED`] is not given.
    pub fn set(&mut self, i: usize, c: Option<Chord>) -> Result<Option<&'static str>, ()> {
        if c.is_some_and(|c| FIXED.contains(&(c.mods, c.key))) {
            return Err(());
        }
        let other = c.and_then(|c| self.0.iter().position(|x| *x == Some(c))).filter(|o| *o != i);
        if let Some(o) = other {
            self.0[o] = None;
        }
        self.0[i] = c;
        Ok(other.map(|o| KEYS[o].label))
    }

    /// The key of an action for a menu; empty if there is none.
    pub fn text(&self, act: Act) -> String {
        KEYS.iter().position(|k| k.act == act).and_then(|i| self.0[i]).map(Chord::text).unwrap_or_default()
    }
}

impl RenderWindow {
    /// Do what a key asks for, if it is one of [`KEYS`] and the mode lets it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bound(&mut self, ctx: &egui::Context, c: Chord, at: Option<egui::Pos2>, screen: &Screen, s: &mut Session, r: &mut Renderer, out: &mut Outcome) {
        let Some(k) = self.keys.find(c) else { return };
        let always = matches!(k.act, Act::View(View::Show(_) | View::Refresh) | Act::Ortho | Act::DropCamera | Act::Follow | Act::Ask(Cmd::PickPrefs));
        let looks = matches!(k.act, Act::View(View::NextAngle | View::Top));
        // The keys that move references have nothing to work on in the other modes.
        if !(always || !self.nav_mode() && (looks || !self.land_mode())) {
            return;
        }
        match k.act {
            Act::View(v) => {
                let done = self.run(v, ctx, s, r);
                out.changed |= done.changed;
                out.error = done.error.or(out.error.take());
                out.action = done.action.or(out.action.take());
            }
            Act::Ask(c) => out.ask = Some(c),
            Act::Tool(t) => self.tool = t,
            Act::Step(k) => self.snap.grid = (self.snap.grid * k).clamp(1.0, 4096.0),
            Act::Ortho => self.camera.ortho = !self.camera.ortho,
            Act::Veil => self.veil(),
            Act::Unveil => self.veiled.clear(),
            Act::HideChosen => {
                for g in &self.selection {
                    if self.veiled.remove(g) != Some(2) {
                        self.veiled.insert(*g, 2);
                    }
                }
            }
            Act::Children { opposite } => {
                let children: Vec<GlobalId> = self.selection.iter().flat_map(|g| s.enable_children(*g)).filter(|c| c.1 == opposite).map(|c| c.0).collect();
                self.next_veil(&children);
            }
            Act::Focus => self.focus(),
            Act::DropCamera => self.drop_camera(r),
            Act::Follow => {
                self.follow = !self.follow;
                out.note = Some(tl(if self.follow { "Cells are read round the camera" } else { "Cells are not read round the camera" }));
            }
            Act::DropDown => self.drop_down(s, r, out),
            Act::Raise => {
                let places = moves::moved(&self.chosen(), Vec3::Z * RAISE);
                self.commit(s, &places, out);
            }
            Act::Clear => self.selection.clear(),
            Act::Quick(q) => self.quick(s, q, out),
            Act::Aim(a) => self.aim = (a == Aim::Snap || !self.selection.is_empty()).then_some(a),
            Act::ForgetSnap => self.snap.to = None,
            Act::Resnap => self.resnap(s, out),
            Act::ToCell => {
                if let Some(g) = self.primary().map(|g| self.owner(g)) {
                    self.go_to(s, g);
                }
            }
            Act::MoveHere { in_place } => {
                let Some(cell) = self.cell.filter(|_| !self.clipboard.is_empty()) else { return };
                let to = if in_place { None } else { at.and_then(|p| self.spot_at(r, screen, p)) };
                if to.is_none() && !in_place {
                    return;
                }
                let delta = to.map_or(Vec3::ZERO, |p| p + self.origin - moves::pivot(&self.clipboard));
                out.action = Some(Action::MoveRefs(moves::moved(&self.clipboard, delta), cell));
            }
            Act::PickTrees => {
                let i = filter::PICKED.iter().position(|k| k.0 == "Trees").unwrap_or(0);
                self.picks[i] = if self.picks[i] == filter::Pick::Exclude { filter::Pick::Plain } else { filter::Pick::Exclude };
            }
            Act::Batch => out.batch = true,
            Act::LinkRooms => self.rooms(self.link_or_join(s), s, out),
            Act::Delete => self.delete(s, out),
        }
    }

    /// The camera at the height of a man over the ground under it.
    fn drop_camera(&mut self, r: &Renderer) {
        let eye = self.camera.eye();
        let up = Ray { origin: eye.truncate().extend(200_000.0), dir: Vec3::NEG_Z };
        if let Some(t) = self.hit_land(r, &up) {
            self.camera.target.z += up.origin.z - t + EYES - eye.z;
        }
    }

    /// The place of the reference the snap goes by, if it is in the scene.
    pub(super) fn snap_frame(&self) -> Option<Transform> {
        self.snap.to.and_then(|g| self.item(g)).map(|i| i.at)
    }

    /// Put the selected on the grid and on the angles of the snap reference, whatever of the two is on.
    fn resnap(&mut self, s: &mut Session, out: &mut Outcome) {
        let Some(frame) = self.snap_frame() else { return };
        let mut places = self.chosen();
        places.retain(|p| Some(p.0) != self.snap.to);
        for (_, t) in &mut places {
            if self.snap.move_on {
                t.pos = moves::on_grid_of(&frame, Vec3::from(t.pos), self.snap.grid).to_array();
            }
            if self.snap.turn_on {
                t.rot = moves::on_angles_of(&frame, t.rot, self.snap.angle);
            }
        }
        self.commit(s, &places, out);
    }

    /// The reference the next click was waited for.
    pub(super) fn aimed_at(&mut self, a: Aim, g: GlobalId, s: &mut Session, out: &mut Outcome) {
        let Some(at) = self.item(g).map(|i| i.at) else { return };
        if a == Aim::Snap {
            self.snap.to = Some(g);
            return;
        }
        let places = self.chosen().into_iter().filter(|p| p.0 != g).map(|(c, t)| {
            (c, if a == Aim::Position { Transform { pos: at.pos, ..t } } else { Transform { rot: at.rot, ..t } })
        });
        let places: moves::Places = places.collect();
        self.commit(s, &places, out);
    }

    pub(super) fn next_veil(&mut self, refs: &[GlobalId]) {
        for g in refs {
            let v = self.veiled.entry(*g).or_default();
            *v = (*v + 1) % 3;
        }
        self.veiled.retain(|_, v| *v != 0);
    }

    /// The part of a lamp the held keys change: the CK's S, Alt+S, Ctrl+Alt+S and Alt+B.
    pub(super) fn lamp_part(ui: &egui::Ui) -> Option<LampPart> {
        ui.input(|i| {
            let m = i.modifiers;
            match (i.key_down(Key::S), i.key_down(Key::B)) {
                (true, _) if m.ctrl && m.alt => Some(LampPart::Fade),
                (true, _) if m.alt => Some(LampPart::Fov),
                (true, _) if !m.ctrl => Some(LampPart::Radius),
                (_, true) if m.alt && !m.ctrl => Some(LampPart::ShadowBias),
                _ => None,
            }
        })
    }

    /// The cell of the camera's eye, for the status line.
    pub(super) fn cell_text(p: Vec3) -> String {
        format!("{}, {}", (p.x / CELL).floor(), (p.y / CELL).floor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_does_two_things() {
        for (i, k) in KEYS.iter().enumerate() {
            assert!(KEYS[..i].iter().all(|o| o.chord != k.chord && o.label != k.label && o.act != k.act), "{}", k.label);
            assert!(!FIXED.contains(&(k.chord.mods, k.chord.key)), "{}", k.label);
            assert_eq!(Chord::parse(&k.chord.text()), Some(k.chord), "{}", k.label);
        }
        let missing: Vec<_> = KEYS.iter().map(|k| k.label).filter(|l| !crate::i18n::has(l)).collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn changed_keys_are_kept() {
        let mut k = Keys::default();
        assert_eq!(k.to_text(), "");
        let of = |l: &str| KEYS.iter().position(|k| k.label == l).unwrap();
        let (raise, water) = (of("Raise"), of("Water"));
        // The key of the water goes to the raising.
        assert_eq!(k.set(raise, Some(Chord { mods: PLAIN, key: Key::O })), Ok(Some("Water")));
        assert_eq!((k.get(water), k.find(Chord { mods: PLAIN, key: Key::O }).unwrap().act), (None, Act::Raise));
        assert_eq!(k.set(water, Some(Chord { mods: PLAIN, key: Key::H })), Err(()));
        assert_eq!(k.set(water, Some(Chord { mods: CTRL_SHIFT, key: Key::Slash })), Ok(None));
        assert_eq!(Keys::parse(&k.to_text()), k);
        assert_eq!(k.text(Act::View(View::Show("Water"))), "Ctrl+Shift+/");
        // Nonsense and a key given twice change nothing and nobody.
        assert_eq!(Keys::parse("Raise:Qwerty|No such:A|"), Keys::default());
        assert_eq!(Keys::parse("Water:R").get(water), None);
        assert_eq!(Keys::parse("Raise:").get(raise), None);
    }

    #[test]
    fn a_digit_with_shift() {
        let m = egui::Modifiers::SHIFT;
        assert_eq!(Chord::of(Key::Exclamationmark, Some(Key::Num1), m), Chord { mods: SHIFT, key: Key::Num1 });
        assert_eq!(Chord::of(Key::A, Some(Key::Q), m).key, Key::A, "the letter of the layout");
    }
}
