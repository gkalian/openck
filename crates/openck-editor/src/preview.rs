//! Preview Window: the model of one form or file (docs/ck/preview-window.md). As in the CK, while it is open it follows
//! the selection of the Object Window.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, Color32, Key, PointerButton, RichText, Sense, vec2};
use glam::{Mat4, Vec3};
use openck_mesh::nif::cloud::Live;
use openck_mesh::nif::play::{Frame, Play, behavior};
use openck_mesh::nif::blocks::Transform;
use openck_mesh::nif::{Nif, Tree};
use openck_plugins::GlobalId;
use openck_session::{Clip, ClipTable, ModelRef, Project, Session};

use crate::animation_pages::{Clock, Note, col, notes_of, show_events_of};
use crate::forms::NONE;
use crate::i18n::tl;
use crate::list_box::{self, Can};
use crate::portrait::{self, Figure};
use crate::render::camera::Camera;
use crate::render::load::GROUND;
use crate::render::{Ambient, Draw, ModelState, Renderer, Target, View};

const BACKGROUND: [u8; 3] = [107, 115, 128];
/// Width of the controls on the left.
const CONTROLS: f32 = 200.0;
/// The height of the lists of animations under the picture of an actor, and what is left to the picture at least.
const LISTS: f32 = 230.0;
const PICTURE: f32 = 160.0;
const RED: Color32 = Color32::from_rgb(200, 60, 40);

/// What is shown.
#[derive(Clone, Debug, Default, PartialEq)]
enum Subject {
    #[default]
    None,
    Form(GlobalId),
    /// A dropped file, by its path under `Data\Meshes`.
    File(String),
}

/// An actor that is shown.
struct Actor {
    npc: GlobalId,
    female: bool,
    figure: Figure,
    /// The chosen row of the list of animations.
    row: usize,
}

/// A model that is shown, with its sequences.
#[derive(Default)]
struct Machine {
    path: String,
    play: Play,
    /// Its particles.
    live: Live,
    /// What the behavior of the model understands and which clips it has.
    table: ClipTable,
    /// The project of the behavior, if the model has no sequences: its animations are listed instead.
    project: Option<Project>,
    /// Where the nodes of such a model are at rest.
    rest: HashMap<Vec<u8>, Transform>,
    /// The chosen one of them.
    clip: Option<Clip>,
    error: Option<String>,
    /// The chosen row of the list of sequences; 0 is none.
    row: usize,
    clock: Clock,
}

#[derive(Default)]
pub struct Preview {
    subject: Subject,
    model: Option<ModelRef>,
    /// Of `model`, once its file was read.
    machine: Option<Machine>,
    /// The row of the list of sequences to choose when it is there.
    asked: usize,
    /// Instead of a model.
    actor: Option<Actor>,
    /// The session's generation `model` was read in.
    generation: u64,
    /// The last selection of the Object Window taken into account.
    followed: Option<GlobalId>,
    picture: Picture,
    screen: Option<Screen>,
}

/// What a picture is drawn into, and its name for egui.
pub type Screen = (Target, egui::TextureId);

pub fn screen(r: &Renderer, frame: &mut eframe::Frame) -> Result<Screen, String> {
    let t = r.target()?;
    let id = frame.register_native_glow_texture(t.texture);
    Ok((t, id))
}

/// A model that is turned with the mouse: the Preview Window and the Model Data dialog.
pub struct Picture {
    camera: Camera,
    /// The camera must be put before the model when its size is known.
    pub refocus: bool,
    /// Radius of the shown model around its centre.
    radius: f32,
    pub ground: bool,
    /// How much larger the models are drawn: the height of an actor.
    pub tall: f32,
    /// How far the model is above the ground (the CK moves the plane from −100 to 0).
    height: f32,
    pub background: [u8; 3],
    wireframe: bool,
}

impl Picture {
    /// Without the ground and a little from the side, for the pictures the CK does not have.
    pub fn aside() -> Picture {
        Picture { camera: Camera::default(), ground: false, ..Picture::default() }
    }
}

impl Default for Picture {
    fn default() -> Self {
        Picture {
            camera: Camera::front(),
            refocus: true,
            radius: 1.0,
            ground: true,
            tall: 1.0,
            height: 0.0,
            background: BACKGROUND,
            wireframe: false,
        }
    }
}

/// The path under `Data\Meshes` of a model file, or `None` for any other file.
pub fn under_meshes(data: &Path, file: &Path) -> Option<String> {
    let lower = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let (file, root) = (lower(file), lower(&data.join("meshes")));
    let rest = file.strip_prefix(root.trim_end_matches('\\'))?.strip_prefix('\\')?;
    rest.ends_with(".nif").then(|| rest.to_string())
}

impl Preview {
    /// Forget the session's model; the camera, the ground and the colours stay.
    pub fn reset(&mut self) {
        self.subject = Subject::None;
        self.model = None;
        self.machine = None;
        self.actor = None;
        self.followed = None;
    }

    fn set(&mut self, subject: Subject, model: Option<ModelRef>) {
        if self.subject != subject {
            self.picture.refocus = true;
        }
        self.subject = subject;
        self.model = model;
        self.actor = None;
    }

    /// Choose an animation of the actor or a sequence of the model by its row.
    pub fn play(&mut self, row: usize) {
        match &mut self.actor {
            Some(a) => a.row = row,
            None => self.asked = row,
        }
    }

    /// Read the sequences of a model that has not been shown before.
    fn ready(&mut self, s: &Session) {
        let Some(m) = &mut self.model else {
            self.machine = None;
            return;
        };
        if self.machine.as_ref().is_none_or(|x| x.path != m.path) {
            let (speed, loud) = self.machine.as_ref().map_or((1.0, true), |x| (x.clock.speed, x.clock.loud));
            // What is wrong with the file is said where the model is loaded.
            let mut new = s.fs.read(&m.path).ok().flatten().map_or_else(Machine::default, |b| Machine::read(&b, s));
            new.path.clone_from(&m.path);
            (new.clock.speed, new.clock.loud) = (speed, loud);
            new.choose(s, std::mem::take(&mut self.asked));
            self.machine = Some(new);
        }
        m.plays = self.machine.as_ref().is_some_and(Machine::alive);
    }

    /// Show the model of a form (of its base object for a reference) or an actor; `false` if it has nothing to show.
    pub fn show_form(&mut self, s: &Session, g: GlobalId) -> bool {
        let Some(m) = s.model_of(g) else {
            let Some(npc) = s.actor_of(g) else { return false };
            // The same actor goes on with what it does.
            let old = self.actor.take();
            self.set(Subject::Form(g), None);
            self.actor = Some(match old {
                Some(a) if a.npc == npc => a,
                old => {
                    let mut figure = Figure::default();
                    figure.moves.clock.loud = true;
                    if let Some(a) = old {
                        figure.moves = a.figure.moves.anew();
                    }
                    Actor { npc, female: s.actor_female(npc), figure, row: NONE }
                }
            });
            return true;
        };
        self.set(Subject::Form(g), Some(m));
        true
    }

    /// Show a file by its path under `Data\Meshes`.
    pub fn show_file(&mut self, path: String) {
        let model = ModelRef::file(&path);
        self.set(Subject::File(path), Some(model));
    }

    /// Follow the Object Window: a newly selected form with a model is shown, others leave the picture as it is.
    pub fn follow(&mut self, s: &Session, selected: Option<GlobalId>) {
        if self.followed == selected {
            return;
        }
        self.followed = selected;
        if let Some(g) = selected {
            self.show_form(s, g);
        }
    }

    pub fn title(&mut self, s: &Session, r: &mut Renderer) -> String {
        self.ready(s);
        let what = match &self.subject {
            Subject::None => return tl("Preview Window").to_string(),
            Subject::Form(g) => s.describe(*g),
            Subject::File(f) => f.clone(),
        };
        let mut all = 0;
        for m in self.models() {
            let id = r.model(m);
            if let ModelState::Ready { triangles, .. } = r.state(id) {
                all += triangles;
            }
        }
        match all {
            0 => format!("{}: {what}", tl("Preview")),
            _ => format!("{}: {what} — {all} {}", tl("Preview"), tl("triangles")),
        }
    }

    fn models(&self) -> &[ModelRef] {
        self.actor.as_ref().map_or(self.model.as_slice(), |a| a.figure.body())
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Session, r: &mut Renderer, frame: &mut eframe::Frame, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            // An edit may have changed the model path or its textures.
            if let Subject::Form(g) = self.subject {
                self.model = s.model_of(g);
                if let Some(a) = &mut self.actor {
                    a.female = s.actor_female(a.npc);
                }
            }
        }
        self.ready(s);
        // The whole space is taken at once: a window shrinks to what its content uses.
        let (rect, _) = ui.allocate_exact_size(ui.available_size().max(vec2(320.0, 200.0)), Sense::hover());
        let (left, mut right) = rect.split_left_right_at_x(rect.left() + CONTROLS);
        let part = |r: egui::Rect| egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min));
        let machine = self.machine.as_mut().filter(|m| self.actor.is_none() && m.alive());
        let mut under = egui::Rect::NOTHING;
        if self.actor.is_some() || machine.is_some() {
            (right, under) = right.split_top_bottom_at_y((right.bottom() - LISTS).max(right.top() + PICTURE).min(right.bottom()));
        }
        if let (Some(x), Some(m)) = (machine, &self.model) {
            ui.allocate_new_ui(part(under.with_min_y(under.top() + 6.0)), |ui| x.lists(ui, s));
            let id = r.model(m);
            x.live.distance = self.picture.camera.distance;
            let f = x.frame();
            r.play(id, &f, [self.picture.camera.right(), self.picture.camera.up()]);
        }
        if let Some(a) = &mut self.actor {
            ui.allocate_new_ui(part(under.with_min_y(under.top() + 6.0)), |ui| a.lists(ui, s));
            // Not the number the actor's own window has: the two do different things.
            a.figure.make(r, portrait::Key::new(a.npc, a.female, generation), !a.npc.0, |tag| s.actor_look(a.npc, tag));
            let models = a.figure.body().to_vec();
            a.figure.check(r, &models);
            a.figure.pose(s, r, a.npc, generation, &models);
        }
        self.picture.tall = self.actor.as_ref().map_or(1.0, |a| a.figure.tall());
        ui.allocate_new_ui(part(left.with_max_x(left.right() - 8.0)), |ui| self.controls(ui, r));
        ui.allocate_new_ui(part(right), |ui| {
            if self.screen.is_none() {
                match screen(r, frame) {
                    Ok(t) => self.screen = Some(t),
                    Err(e) => {
                        ui.colored_label(RED, e);
                    }
                }
            }
            if let Some(t) = &mut self.screen {
                let models = self.actor.as_ref().map_or(self.model.as_slice(), |a| a.figure.body());
                self.picture.show(ui, r, t, models);
            }
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui, r: &mut Renderer) {
        self.picture.controls(ui);
        if let Some(a) = &self.actor {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for e in a.figure.errors.iter().chain(&a.figure.moves.error) {
                    ui.add(egui::Label::new(RichText::new(e).color(RED)).wrap());
                }
            });
            return;
        }
        let Some(m) = &self.model else {
            if self.subject != Subject::None {
                ui.label(tl("The form has no model"));
            }
            return;
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(&m.path).weak()).wrap());
            state(ui, r, m);
            if let Some(e) = self.machine.as_ref().and_then(|x| x.error.as_ref()) {
                ui.add(egui::Label::new(RichText::new(e).color(RED)).wrap());
            }
        });
    }
}

impl Actor {
    /// The animations, their notes and the events of the behavior.
    fn lists(&mut self, ui: &mut egui::Ui, s: &Session) {
        let m = &mut self.figure.moves;
        m.project(s, s.actor_race(self.npc), self.female);
        m.controls(ui);
        let size = ui.available_size();
        let wide = (size.x - 12.0).max(120.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(row) = m.choice(ui, s, vec2(wide * 0.4, size.y), self.row) {
                self.row = row;
            }
            m.clock.show_notes(ui, vec2(wide * 0.3, size.y));
            m.show_events(ui, s, vec2(wide * 0.3, size.y));
        });
    }
}

impl Machine {
    fn read(file: &[u8], s: &Session) -> Machine {
        let Ok(nif) = Nif::parse(file) else { return Machine::default() };
        let play = Play::read(&nif).unwrap_or_default();
        // A project that is not there leaves the lists empty.
        let named = behavior(&nif);
        let project = named.as_ref().filter(|_| play.acts.is_empty()).and_then(|p| s.model_project(p).ok()).filter(|p| !p.animations.is_empty());
        let table = named.filter(|_| !play.acts.is_empty() || project.is_some()).and_then(|p| s.behavior_table(&p).ok()).unwrap_or_default();
        let rest = project.as_ref().and_then(|_| Tree::read(&nif).ok()).map(|t| t.posed(&HashMap::new())).unwrap_or_default();
        Machine { play, table, project, rest, ..Machine::default() }
    }

    /// Whether there is anything to play.
    fn alive(&self) -> bool {
        self.play.alive() || self.project.is_some()
    }

    /// The model as it is now.
    fn frame(&mut self) -> Frame {
        let put = self.clip.as_ref().map(|c| c.pose_in(self.clock.time, &self.rest)).unwrap_or_default();
        let act = self.row.checked_sub(1).filter(|_| self.project.is_none());
        self.play.run_on(&mut self.live, act, self.clock.time, &put)
    }

    /// Start a sequence or an animation by its row; a row that is not there is none.
    fn choose(&mut self, s: &Session, row: usize) {
        (self.clip, self.error) = (None, None);
        if let Some(p) = &self.project {
            let file = row.checked_sub(1).and_then(|i| p.animations.get(i));
            self.row = if file.is_some() { row } else { 0 };
            match file.map(|f| s.clip(p, &f.1)) {
                Some(Ok(c)) => {
                    let long = c.animation.duration;
                    let events = file.map(|f| self.table.events_of(&f.1, long)).unwrap_or_default();
                    self.clock.start(long, false, notes_of(c.notes(), &events));
                    self.clock.tune(s);
                    self.clip = Some(c);
                }
                other => {
                    self.error = other.and_then(|r| r.err()).map(|e| e.to_string());
                    self.clock.start(self.play.span(), false, Vec::new());
                }
            }
            return;
        }
        let act = row.checked_sub(1).and_then(|i| self.play.acts.get(i));
        self.row = if act.is_some() { row } else { 0 };
        let note = |(time, text): &(f32, String)| Note { time: *time, text: text.clone(), clip: false };
        let (whole, once, notes) = act.map_or((self.play.span(), false, Vec::new()), |a| (a.duration, a.once, a.notes.iter().map(note).collect()));
        self.clock.start(whole, once, notes);
        self.clock.tune(s);
    }

    /// The sequences, the notes of the chosen one and the events of the behavior.
    fn lists(&mut self, ui: &mut egui::Ui, s: &Session) {
        self.clock.controls(ui, None);
        let size = ui.available_size();
        let wide = (size.x - 12.0).max(120.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (acts, files) = (&self.play.acts, self.project.as_ref().map(|p| &p.animations));
            let (title, n) = files.map_or(("Gamebryo Anim", acts.len()), |f| ("Havok Anim", f.len()));
            let can = Can { fixed: true, ..Can::default() };
            let id = ui.id().with(("sequences", &self.path));
            let out = list_box::show(ui, id, vec2(wide * 0.4, size.y), &[col(title, 1.0)], n + 1, self.row, can, &mut |i, _| {
                i.checked_sub(1).map_or(" NONE".to_string(), |i| files.map_or_else(|| acts[i].name.clone(), |f| f[i].0.clone())).into()
            });
            // A click on the chosen one plays it from the start: a door that has opened opens again.
            if out.row != self.row || out.again.is_some() {
                self.clock.hush();
                self.choose(s, out.row);
            }
            self.clock.show_notes(ui, vec2(wide * 0.3, size.y));
            show_events_of(ui, &self.table.events, vec2(wide * 0.3, size.y));
        });
        self.clock.tick(ui);
        self.clock.sound(s);
    }
}

/// How the loading of a model goes, and what is wrong with it.
pub fn state(ui: &mut egui::Ui, r: &mut Renderer, m: &ModelRef) {
    let id = r.model(m);
    match r.state(id) {
        ModelState::Loading => {
            ui.spinner();
        }
        ModelState::Failed(e) => {
            ui.colored_label(RED, e);
        }
        ModelState::Ready { bounds: None, .. } => {
            ui.label(tl("Nothing to draw in the file"));
        }
        ModelState::Ready { .. } => {}
    }
    for (path, e) in r.failed_textures(id) {
        ui.add(egui::Label::new(RichText::new(format!("{path}: {e}")).color(RED)).wrap());
    }
}

impl Picture {
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(tl("Background")).strong());
        ui.horizontal(|ui| {
            ui.color_edit_button_srgb(&mut self.background);
            if ui.button(tl("Use default")).clicked() {
                self.background = BACKGROUND;
            }
        });
        ui.separator();
        ui.checkbox(&mut self.ground, RichText::new(tl("Ground plane")).strong()).on_hover_text("G");
        ui.horizontal(|ui| {
            ui.label(tl("Height"));
            ui.spacing_mut().slider_width = 80.0;
            ui.add_enabled(self.ground, egui::Slider::new(&mut self.height, 0.0..=100.0));
        });
        ui.separator();
        if ui.button(tl("Focus camera")).clicked() {
            self.refocus = true;
        }
        ui.checkbox(&mut self.wireframe, tl("Wireframe"));
        ui.separator();
    }

    /// Draw it in all the space left.
    pub fn show(&mut self, ui: &mut egui::Ui, r: &mut Renderer, screen: &mut Screen, models: &[ModelRef]) {
        let rect = self.input(ui, ui.available_size().max(vec2(64.0, 64.0)));
        let size = (rect.size() * ui.ctx().pixels_per_point()).round();
        match self.draw(r, screen, [size.x as u32, size.y as u32], models) {
            Ok(()) => image(ui, screen.1, rect),
            Err(e) => {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::default(), RED);
            }
        }
    }

    /// Take the place for the picture and turn the model with the mouse there.
    pub fn input(&mut self, ui: &mut egui::Ui, size: egui::Vec2) -> egui::Rect {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let d = resp.drag_delta();
        if resp.dragged_by(PointerButton::Primary) {
            self.camera.rotate(d.x, d.y);
        } else if resp.dragged_by(PointerButton::Middle) {
            self.camera.pan(d.x, d.y, rect.height());
        }
        if resp.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            if wheel != 0.0 {
                self.camera.zoom(wheel / 50.0);
            }
            if !ui.ctx().wants_keyboard_input() && ui.input(|i| i.key_pressed(Key::G)) {
                self.ground = !self.ground;
            }
        }

        rect
    }

    /// Draw the models together, `size` is in pixels.
    pub fn draw<'a>(&mut self, r: &mut Renderer, (target, _): &mut Screen, size: [u32; 2], models: impl IntoIterator<Item = &'a ModelRef>) -> Result<(), String> {
        let mut draws = Vec::new();
        let mut all: Option<(Vec3, Vec3)> = None;
        let mut loading = false;
        for m in models {
            let id = r.model(m);
            match r.state(id) {
                ModelState::Ready { bounds: Some((lo, hi)), .. } => {
                    all = Some(all.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
                }
                ModelState::Loading => loading = true,
                _ => {}
            }
            draws.push(Draw::new(id, Mat4::from_scale(Vec3::splat(self.tall))));
        }
        // As in the CK, by the size at the first look; the camera stays where it is after an edit.
        let all = all.map(|(lo, hi)| (lo * self.tall, hi * self.tall));
        if let Some((lo, hi)) = all {
            self.radius = (hi - lo).length() * 0.5;
            if self.refocus && !loading {
                self.refocus = false;
                self.camera.fit(lo, hi, size[0] as f32 / size[1].max(1) as f32);
            }
        }
        if self.ground {
            let id = r.model(&ModelRef { path: GROUND.into(), ..Default::default() });
            let world = Mat4::from_translation(Vec3::NEG_Z * self.height);
            draws.push(Draw::new(id, world));
        }

        let c = &self.camera;
        let v = View {
            view: c.view(),
            projection: c.projection(size[0] as f32 / size[1].max(1) as f32, c.target.length() + self.radius + 800.0),
            eye: c.eye(),
            // A lamp by the camera, up and to the left of it, so that the relief is seen.
            to_light: c.up() * 0.6 - c.right() * 0.5 - c.forward(),
            // The CK's iLightDiffuseColor and iLightAmbientColor.
            light: Vec3::ONE,
            ambient: Ambient::flat(Vec3::splat(0.5)),
            fog: None,
            lamps: &[],
            faces: &[],
            through: false,
            lines: &[],
            over: &[],
            sky: None,
            background: self.background.map(|c| f32::from(c) / 255.0),
            wireframe: self.wireframe,
            bare: false,
            effect: None,
            step: 0.0,
            time: 0.0,
            shadows: None,
            rain: None,
        };
        r.draw(target, size, &v, &draws)
    }
}

/// Paint what was drawn into the texture; OpenGL's rows go up.
pub fn image(ui: &egui::Ui, id: egui::TextureId, rect: egui::Rect) {
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 1.0), egui::pos2(1.0, 0.0));
    ui.painter().image(id, rect, uv, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An actor, a leveled list of them and a placed one are shown without a model of their own; an actor goes on after an edit.
    #[test]
    fn actors() {
        use crate::made_game::{game, rec};
        let id = |x: u32| x.to_le_bytes().to_vec();
        let entry = [&[1, 0, 0, 0][..], &id(0x801), &[1, 0, 0, 0]].concat();
        let s = game("preview-actor", vec![
            rec(b"RACE", 0x800, "Folk", vec![]),
            rec(b"NPC_", 0x801, "She", vec![(b"ACBS", [&[1u8][..], &[0; 23]].concat()), (b"RNAM", id(0x800))]),
            rec(b"NPC_", 0x802, "He", vec![(b"ACBS", vec![0; 24]), (b"RNAM", id(0x800))]),
            rec(b"LVLN", 0x803, "Some", vec![(b"LVLO", entry)]),
            rec(b"KYWD", 0x804, "Word", vec![]),
            rec(b"CELL", 0x805, "Hall", vec![(b"DATA", vec![1, 0])]),
            rec(b"ACHR", 0x806, "", vec![(b"NAME", id(0x802)), (b"DATA", vec![0; 24])]),
            rec(b"ACHR", 0x807, "", vec![(b"NAME", id(0x803)), (b"DATA", vec![0; 24])]),
        ]);
        let mut p = Preview::default();
        let shown = |p: &Preview| p.actor.as_ref().map(|a| (a.npc.0, a.female, a.row));
        assert!(p.show_form(&s, GlobalId(0x803)));
        assert_eq!(shown(&p), Some((0x801, true, NONE)));
        p.play(3);
        assert!(p.show_form(&s, GlobalId(0x801)));
        assert_eq!(shown(&p), Some((0x801, true, 3)), "the same actor");
        assert!(p.show_form(&s, GlobalId(0x802)));
        assert_eq!(shown(&p), Some((0x802, false, NONE)));
        assert!(!p.show_form(&s, GlobalId(0x804)) && p.actor.is_some());
        assert_eq!([0x806, 0x807, 0x805].map(|g| s.actor_of(GlobalId(g)).map(|g| g.0)), [Some(0x802), Some(0x801), None], "placed ones");
        p.show_file("a.nif".into());
        assert!(p.actor.is_none() && p.models().len() == 1);
        std::fs::remove_dir_all(&s.game).unwrap();
    }

    /// The sequences of a door are listed and played; an edit does not stop them, another model does.
    #[test]
    fn doors() {
        use crate::made_game::{folder, game, rec};
        let door = |id, path: &str| rec(b"DOOR", id, &format!("D{id:x}"), vec![(b"MODL", [path.as_bytes(), &[0]].concat())]);
        // The files of the folder are listed when the game is opened.
        let meshes = folder("preview-door").join("Data").join("meshes");
        std::fs::create_dir_all(&meshes).unwrap();
        std::fs::write(meshes.join("d.nif"), openck_testdata::door()).unwrap();
        let s = game("preview-door", vec![door(0x800, "d.nif"), door(0x801, "D.NIF"), door(0x802, "plain.nif")]);
        let mut p = Preview::default();
        assert!(p.show_form(&s, GlobalId(0x800)));
        p.play(1);
        p.ready(&s);
        let m = p.machine.as_mut().unwrap();
        let names: Vec<_> = m.play.acts.iter().map(|a| a.name.as_str()).collect();
        assert_eq!((names, m.row, m.clock.once, m.clock.whole), (vec!["Open", "Blink"], 1, true, 2.0));
        assert_eq!(m.clock.notes[1].text, "Sound: Creak");
        m.clock.step(1.0);
        assert!(p.models()[0].plays, "nobody else has this model");
        // Another form with the same file goes on.
        assert!(p.show_form(&s, GlobalId(0x801)));
        p.ready(&s);
        let m = p.machine.as_mut().unwrap();
        assert_eq!((m.row, m.clock.time, p.models()[0].plays), (1, 1.0, true));
        let m = p.machine.as_mut().unwrap();
        m.choose(&s, 9);
        assert_eq!((m.row, m.clock.whole), (0, 0.0));
        assert!(p.show_form(&s, GlobalId(0x802)));
        p.ready(&s);
        assert!(p.machine.as_ref().unwrap().play.acts.is_empty() && !p.models()[0].plays);
        std::fs::remove_dir_all(&s.game).unwrap();
    }

    /// A lever has no sequences: the animations of the project of its behavior are listed instead.
    #[test]
    fn levers() {
        use crate::made_game::game;
        let s = game("preview-lever", vec![]);
        let mut m = Machine::read(&openck_testdata::lever(), &s);
        // Without the project nothing is played.
        assert!(!m.alive() && m.table.events.is_empty());
        m.project = Some(Project { animations: vec![("Pull.hkx".into(), "meshes/levers/animations/pull.hkx".into())], ..Project::default() });
        assert!(m.alive());
        m.choose(&s, 5);
        assert_eq!((m.row, m.error.is_none()), (0, true));
        m.choose(&s, 1);
        assert!(m.row == 1 && m.error.as_ref().is_some_and(|e| e.contains("pull.hkx")), "the file is not there");
        assert_eq!(m.frame().places[&1].translation, [3.0, 0.0, 0.0]);
        std::fs::remove_dir_all(&s.game).unwrap();
    }

    #[test]
    fn files() {
        let data = Path::new(r"D:\Skyrim\Data");
        let at = |f: &str| under_meshes(data, Path::new(f));
        assert_eq!(at(r"d:\skyrim\data\Meshes\Weapons\A.NIF").as_deref(), Some(r"weapons\a.nif"));
        assert_eq!(at(r"D:\Skyrim\Data\Meshes\a.dds"), None);
        assert_eq!(at(r"D:\Skyrim\Data\MeshesOld\a.nif"), None);
        assert_eq!(at(r"C:\a.nif"), None);
    }
}
