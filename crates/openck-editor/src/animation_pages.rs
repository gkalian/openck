//! The pages Animation and Face Anim Preview of an actor and the buttons of events of a race
//! (docs/ck/animations.md).

use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

use eframe::egui::{self, Color32, DragValue, Sense, Ui, pos2, vec2};
use glam::{Mat4, Vec3};
use openck_mesh::hkx::tables::Movement;
use openck_mesh::nif::{Nif, Tree};
use openck_plugins::GlobalId;
use openck_session::{Clip, ClipTable, EventData, EventRow, FaceMorphs, Form, Mark, Project, Session};

use crate::actor::ATTACKS;
use crate::forms::{FormView, NONE};
use crate::i18n::{short, tl};
use crate::layout::{self, button, slider, tick};
use crate::list_box::{self, Can, Col};
use crate::render::load::matrix;
use crate::render::rig::{Bones, Moved};
use crate::sound;

/// The names as they are in the code of the CK; the files of the forms of a face have the same.
const PHONEMES: [&str; 16] = ["Aah", "BigAah", "BMP", "ChJSh", "DST", "Eee", "Eh", "FV", "I", "K", "N", "Oh", "OohQ", "R", "Th", "W"];
#[rustfmt::skip]
const MODIFIERS: [&str; 17] = [
    "BlinkLeft", "BlinkRight", "BrowDownLeft", "BrowDownRight", "BrowInLeft", "BrowInRight", "BrowUpLeft", "BrowUpRight",
    "LookDown", "LookLeft", "LookRight", "LookUp", "SquintLeft", "SquintRight", "HeadPitch", "HeadRoll", "HeadYaw",
];
#[rustfmt::skip]
const EXPRESSIONS: [&str; 17] = [
    "DialogueAnger", "DialogueFear", "DialogueHappy", "DialogueSad", "DialogueSurprise", "DialoguePuzzled", "DialogueDisgusted",
    "MoodNeutral", "MoodAnger", "MoodFear", "MoodHappy", "MoodSad", "MoodSurprise", "MoodPuzzled", "MoodDisgusted", "CombatAnger", "CombatShout",
];
const NEUTRAL: usize = 7;
/// The colors of the notes on the line of time: of the animation and of the clip.
const NOTE: Color32 = Color32::from_rgb(214, 140, 40);
const CLIP: Color32 = Color32::from_rgb(70, 140, 220);
/// The numbers of the modifiers HeadPitch, HeadRoll and HeadYaw.
const TURNS: [usize; 3] = [14, 15, 16];
const HEAD: &[u8] = b"npc head [head]";
pub const LIST: &str = "animations";

pub const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

/// The face put on by the sliders.
#[derive(Clone, PartialEq)]
struct Face {
    phonemes: [f32; 16],
    modifiers: [f32; 17],
    expression: usize,
}

impl Default for Face {
    fn default() -> Self {
        Face { phonemes: [0.0; 16], modifiers: [0.0; 17], expression: NEUTRAL }
    }
}

/// Something that happens in an animation.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub time: f32,
    pub text: String,
    /// It is of the clip of the behavior, not of the animation itself.
    pub clip: bool,
}

/// How far an actor goes, by the table of clips.
#[derive(Clone, Debug, Default, PartialEq)]
struct Way(Movement);

impl Way {
    /// The place at a time of an animation that lasts `duration`. The table may have the time of an older animation.
    fn at(&self, time: f32, duration: f32) -> Mat4 {
        let t = if duration > 0.0 { time / duration * self.0.duration } else { 0.0 };
        Mat4::from_translation(self.0.at(t).into()) * Mat4::from_rotation_z(self.0.turned(t))
    }
}

/// The notes of an animation and the events of its clip by time; what both have is there once.
pub fn notes_of(own: Vec<(f32, String)>, clip: &[(String, f32)]) -> Vec<Note> {
    let mut all: Vec<Note> = own.into_iter().map(|(time, text)| Note { time, text, clip: false }).collect();
    for (text, time) in clip {
        if !all.iter().any(|n| n.text.eq_ignore_ascii_case(text) && (n.time - time).abs() < 0.02) {
            all.push(Note { time: *time, text: text.clone(), clip: true });
        }
    }
    all.sort_by(|a, b| a.time.total_cmp(&b.time));
    all
}

/// Turn the head by the modifiers: they are angles in radians, no more than a quarter of a circle (docs/ck/animations.md).
fn turn_head(bones: &mut Bones, tree: &Tree, face: &Face) {
    let [pitch, roll, yaw] = TURNS.map(|i| face.modifiers[i].clamp(-FRAC_PI_2, FRAC_PI_2));
    let Some(at) = bones.get(HEAD).copied().filter(|_| [pitch, roll, yaw] != [0.0; 3]) else { return };
    // The bone looks along Y, Z is up: a nod first, then to the shoulder, then to the side.
    // The signs are those of the CK's matrices: down, to the left shoulder, to the right.
    let turn = Mat4::from_rotation_z(-yaw) * Mat4::from_rotation_y(-roll) * Mat4::from_rotation_x(-pitch);
    let all = at * turn * at.inverse();
    for n in tree.under(HEAD) {
        if let Some(b) = bones.get_mut(n) {
            *b = all * *b;
        }
    }
}

/// The time of an animation that is played, of an actor or of a model.
pub struct Clock {
    pub time: f32,
    /// How long the animation is, 0 without one.
    pub whole: f32,
    /// It stops at the end instead of going round.
    pub once: bool,
    pub speed: f32,
    pub stopped: bool,
    pub notes: Vec<Note>,
    /// The notes play their sounds.
    pub loud: bool,
    /// Nothing has been passed yet, not even the start.
    fresh: bool,
    /// The numbers of the notes passed since the sounds were last played.
    now: Vec<usize>,
    /// The sounds the notes name, and the one played last.
    voices: HashMap<String, GlobalId>,
    last: String,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            time: 0.0,
            whole: 0.0,
            once: false,
            speed: 1.0,
            stopped: false,
            notes: Vec::new(),
            loud: false,
            fresh: true,
            now: Vec::new(),
            voices: HashMap::new(),
            last: String::new(),
        }
    }
}

impl Clock {
    /// Another animation, from its start; the speed and the pause stay.
    pub fn start(&mut self, whole: f32, once: bool, notes: Vec<Note>) {
        (self.time, self.whole, self.once, self.notes) = (0.0, whole, once, notes);
        (self.fresh, self.now) = (true, Vec::new());
        self.voices.clear();
    }

    /// What goes once has come to its end.
    fn ended(&self) -> bool {
        self.once && self.time >= self.whole
    }

    pub fn plays(&self) -> bool {
        self.whole > 0.0 && !self.stopped && !self.ended()
    }

    pub fn step(&mut self, seconds: f32) {
        if self.plays() {
            let t = self.time + seconds * self.speed;
            let from = if std::mem::take(&mut self.fresh) { -1.0 } else { self.time };
            self.time = if self.once { t.clamp(0.0, self.whole) } else { t.rem_euclid(self.whole) };
            let (to, round) = (self.time, !self.once && t >= self.whole);
            let passed = |n: &Note| if round { n.time > from || n.time <= to } else { n.time > from && n.time <= to };
            self.now.extend(self.notes.iter().enumerate().filter(|(_, n)| passed(n)).map(|x| x.0));
        }
    }

    /// The sound of what was played before does not go on over the next.
    pub fn hush(&self) {
        if self.loud && !self.last.is_empty() {
            sound::stop();
        }
    }

    /// Find the sounds of the notes.
    pub fn tune(&mut self, s: &Session) {
        self.voices = sound::voices(s, self.notes.iter().map(|n| &n.text[..]));
    }

    /// Play the sounds of the notes that were passed.
    pub fn sound(&mut self, s: &Session) {
        for i in std::mem::take(&mut self.now) {
            if self.loud {
                sound::hear(s, &self.notes[i].text, &self.voices, &mut self.last);
            }
        }
    }

    /// Go on by the time of a frame of the window.
    pub fn tick(&mut self, ui: &Ui) {
        self.step(ui.input(|i| i.stable_dt).min(0.1));
        if self.plays() {
            ui.ctx().request_repaint();
        }
    }

    /// Go to a moment of the animation.
    pub fn seek(&mut self, time: f32) {
        self.time = time.clamp(0.0, self.whole);
    }

    /// The last note that has been passed.
    pub fn passed(&self) -> Option<usize> {
        self.notes.iter().rposition(|n| n.time <= self.time)
    }

    /// Pause and go on; what has ended goes from the start.
    fn switch(&mut self) {
        if self.ended() && self.whole > 0.0 {
            (self.time, self.stopped, self.fresh) = (0.0, false, true);
        } else {
            self.stopped = !self.stopped;
        }
    }
}

/// What moves in the picture of an actor.
pub struct Moves {
    /// The race and the sex the project is of.
    of: Option<(GlobalId, bool)>,
    project: Result<Project, String>,
    clip: Option<(String, Clip)>,
    pub error: Option<String>,
    /// What the behavior of the project says of its animations, once it was asked.
    table: Option<Result<ClipTable, String>>,
    way: Option<Way>,
    pub clock: Clock,
    walk: bool,
    face: Face,
    /// By the generation of the session.
    morphs: Option<(u64, FaceMorphs)>,
    tree: Option<(String, Tree)>,
    /// The models are not in the pose they were loaded in.
    pub touched: bool,
}

impl Default for Moves {
    fn default() -> Self {
        Moves {
            of: None,
            project: Err(String::new()),
            clip: None,
            error: None,
            table: None,
            way: None,
            clock: Clock::default(),
            walk: false,
            face: Face::default(),
            morphs: None,
            tree: None,
            touched: false,
        }
    }
}

impl Moves {
    /// Those of another actor, with the same speed and movement.
    pub fn anew(&self) -> Moves {
        let clock = Clock { speed: self.clock.speed, stopped: self.clock.stopped, loud: self.clock.loud, ..Clock::default() };
        Moves { clock, walk: self.walk, ..Moves::default() }
    }

    /// What the behavior says of the animations of the project.
    pub fn table(&mut self, s: &Session) -> Option<&ClipTable> {
        let p = self.project.as_ref().ok()?;
        self.table.get_or_insert_with(|| s.clip_table(p).map_err(|e| e.to_string())).as_ref().ok()
    }

    pub fn project(&mut self, s: &Session, race: Option<GlobalId>, female: bool) {
        let Some(race) = race else { return };
        if self.of != Some((race, female)) {
            self.of = Some((race, female));
            self.project = s.project_of(race, female).map_err(|e| e.to_string());
            (self.clip, self.error, self.table, self.way) = (None, None, None, None);
            self.clock.start(0.0, false, Vec::new());
        }
    }

    fn choose(&mut self, s: &Session, i: Option<usize>) {
        self.way = None;
        self.clock.start(0.0, false, Vec::new());
        let Ok(p) = &self.project else { return };
        let Some((_, path)) = i.and_then(|i| p.animations.get(i)).cloned() else {
            (self.clip, self.error) = (None, None);
            return;
        };
        let c = match s.clip(p, &path) {
            Ok(c) => c,
            Err(e) => {
                (self.clip, self.error) = (None, Some(e.to_string()));
                return;
            }
        };
        let way = self.table(s).and_then(|t| t.find(&path, c.animation.duration)).and_then(|(_, m)| m.cloned());
        let events = self.table(s).map(|t| t.events_of(&path, c.animation.duration)).unwrap_or_default();
        self.clock.start(c.animation.duration, false, notes_of(c.notes(), &events));
        self.clock.tune(s);
        self.way = way.map(Way);
        (self.clip, self.error) = (Some((path, c)), None);
    }

    /// Where the actor has gone by now.
    fn gone(&self) -> Mat4 {
        let Some((_, c)) = self.clip.as_ref().filter(|_| self.walk) else { return Mat4::IDENTITY };
        // The table says nothing of an animation that has a movement of its own.
        match (c.animation.moved(c.animation.duration), &self.way) {
            ([0.0, 0.0, 0.0, 0.0], Some(w)) => w.at(self.clock.time, c.animation.duration),
            _ => {
                let [x, y, z, a] = c.animation.moved(self.clock.time);
                Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_z(a)
            }
        }
    }

    /// Put an expression on by its number, with the mouth open.
    pub fn express(&mut self, i: usize) {
        self.face.expression = i.min(EXPRESSIONS.len() - 1);
        self.face.phonemes[1] = 1.0;
    }

    /// Put a modifier on by its number, to the end.
    pub fn modify(&mut self, i: usize) {
        if let Some(x) = self.face.modifiers.get_mut(i) {
            *x = 1.0;
        }
    }

    /// The bones and the forms of the face of this moment; `None` when the models are right as they are.
    pub fn pose(&mut self, s: &Session, npc: GlobalId, skeleton: &str, generation: u64) -> Option<(Bones, Moved)> {
        let still = self.clip.is_none() && self.face == Face::default();
        if still && !self.touched {
            return None;
        }
        if self.tree.as_ref().is_none_or(|t| t.0 != skeleton) {
            let tree = s.fs.read(skeleton).ok().flatten().and_then(|b| Nif::parse(&b).ok()).and_then(|n| Tree::read(&n).ok())?;
            self.tree = Some((skeleton.into(), tree));
        }
        let put = self.clip.as_ref().map(|(_, c)| c.pose(self.clock.time)).unwrap_or_default();
        let way = self.gone();
        let tree = &self.tree.as_ref()?.1;
        let mut bones: Bones = tree.posed(&put).into_iter().map(|(n, t)| (n, way * matrix(&t))).collect();
        turn_head(&mut bones, tree, &self.face);
        if self.morphs.as_ref().is_none_or(|m| m.0 != generation) {
            self.morphs = Some((generation, s.face_morphs(npc)));
        }
        let f = &self.face;
        let mut weights: Vec<(&str, f32)> = PHONEMES.into_iter().zip(f.phonemes).chain(MODIFIERS.into_iter().zip(f.modifiers)).collect();
        // The neutral mood is a form of its own; the head as it is made is without it.
        weights.push((EXPRESSIONS[f.expression], if f.expression == NEUTRAL { 0.0 } else { 1.0 }));
        let moved = self.morphs.as_ref().map(|m| m.1.moved(&weights)).unwrap_or_default();
        self.touched = !still;
        Some((bones, moved))
    }
}

fn female(form: &Form) -> bool {
    form.bytes(b"ACBS").and_then(|b| b.first().copied()).unwrap_or(0) & 1 != 0
}

/// The list of animations, ` NONE` first.
pub fn list(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let race = s.actor_race(form.form).or_else(|| form.link(b"RNAM"));
    view.portrait.figure.moves.project(s, race, female(form));
    let row = view.row_of(LIST);
    let size = ui.available_size();
    if let Some(row) = view.portrait.figure.moves.choice(ui, s, size, row) {
        view.rows.insert(LIST, row);
        let e = view.portrait.figure.moves.error.clone();
        view.error = e;
    }
}

impl Moves {
    /// The list of animations, ` NONE` first, and the time of the chosen one goes on. Another row is returned.
    pub fn choice(&mut self, ui: &mut Ui, s: &Session, size: egui::Vec2, row: usize) -> Option<usize> {
        let id = ui.id().with(LIST);
        let names = match &self.project {
            Ok(p) => &p.animations,
            Err(e) => {
                ui.label(e);
                return None;
            }
        };
        let can = Can { fixed: true, ..Can::default() };
        let shown = if row == NONE { 0 } else { row };
        let out = list_box::show(ui, id, size, &[col("Havok Anim", 1.0)], names.len() + 1, shown, can, &mut |i, _| {
            i.checked_sub(1).map_or(" NONE".to_string(), |i| names[i].0.clone()).into()
        });
        let asked = self.clip.is_none() && self.error.is_none() && shown > 0;
        let other = out.row != shown || asked;
        // A click on the chosen one plays it from the start.
        if other || out.again.is_some() {
            self.clock.hush();
            self.choose(s, out.row.checked_sub(1));
        }
        self.clock.tick(ui);
        self.clock.sound(s);
        other.then_some(out.row)
    }

    /// The controls of the time with Allow Movement.
    pub fn controls(&mut self, ui: &mut Ui) {
        self.clock.controls(ui, Some(&mut self.walk));
    }

    /// Script Events: what the behavior understands.
    pub fn show_events(&mut self, ui: &mut Ui, s: &Session, size: egui::Vec2) {
        show_events_of(ui, self.table(s).map_or(&[][..], |t| &t.events), size);
    }
}

/// The list Script Events.
pub fn show_events_of(ui: &mut Ui, events: &[String], size: egui::Vec2) {
    let id = ui.id().with("script events");
    let can = Can { fixed: true, ..Can::default() };
    let row = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(NONE);
    let out = list_box::show(ui, id.with(0), size, &[col("Script Events", 1.0)], events.len(), row, can, &mut |i, _| events[i].clone().into());
    ui.data_mut(|d| d.insert_temp(id, out.row));
}

impl Clock {
    /// Pause, the speed, Allow Movement where there is one, and the line of time with the notes on it, in one row.
    pub fn controls(&mut self, ui: &mut Ui, walk: Option<&mut bool>) {
        ui.horizontal(|ui| {
            let still = self.stopped || self.ended();
            if ui.button(if still { "Play" } else { "Pause" }).clicked() {
                self.switch();
                if self.loud && self.stopped {
                    sound::stop();
                }
            }
            ui.add_enabled(!self.stopped, DragValue::new(&mut self.speed).speed(0.02).range(0.0..=10.0).min_decimals(2)).on_hover_text(tl("Animation Speed"));
            if ui.checkbox(&mut self.loud, tl("Sounds")).on_hover_text(tl("Play the sounds the notes name")).changed() && !self.loud {
                sound::stop();
            }
            if let Some(walk) = walk {
                ui.checkbox(walk, tl("Allow Movement"));
            }
            self.line(ui);
        });
    }

    /// The line of time: a click or a pull goes to a moment.
    fn line(&mut self, ui: &mut Ui) {
        let whole = self.whole;
        ui.label(egui::RichText::new(format!("{:.2} / {whole:.2}", self.time)).monospace());
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(40.0), 20.0), Sense::click_and_drag());
        let v = ui.visuals();
        let (from, to) = (rect.left() + 5.0, rect.right() - 5.0);
        let x = |t: f32| from + (to - from) * if whole > 0.0 { (t / whole).clamp(0.0, 1.0) } else { 0.0 };
        let p = ui.painter();
        p.hline(from..=to, rect.center().y, egui::Stroke::new(2.0_f32, v.widgets.inactive.bg_fill));
        for n in &self.notes {
            let ink = if n.clip { CLIP } else { NOTE };
            p.vline(x(n.time), rect.shrink(4.0).y_range(), egui::Stroke::new(2.0_f32, ink));
        }
        if whole <= 0.0 {
            return;
        }
        p.circle_filled(pos2(x(self.time), rect.center().y), 4.0, v.widgets.active.fg_stroke.color);
        let at = resp.interact_pointer_pos().map(|p| (p.x - from) / (to - from) * whole);
        if let Some(t) = at.filter(|_| resp.clicked() || resp.dragged()) {
            self.seek(t);
        }
        if let Some(p) = resp.hover_pos() {
            let near: Vec<String> = self.notes.iter().filter(|n| (x(n.time) - p.x).abs() < 4.0).map(|n| format!("{:.2} {}", n.time, n.text)).collect();
            if !near.is_empty() {
                resp.on_hover_text(near.join("\n"));
            }
        }
    }

    /// The notes: the last one passed is chosen, a click goes to one.
    pub fn show_notes(&mut self, ui: &mut Ui, size: egui::Vec2) {
        let can = Can { fixed: true, ..Can::default() };
        let row = self.passed().unwrap_or(NONE);
        let notes = &self.notes;
        let out = list_box::show(ui, ui.id().with("notes"), size, &[col("Time", 0.25), col("Animation Notes", 0.75)], notes.len(), row, can, &mut |i, c| {
            let n = &notes[i];
            let text = if c == 0 { format!("{:.2}", n.time) } else { n.text.clone() };
            list_box::Cell { text, color: (c > 0 && n.clip).then_some(CLIP), ..Default::default() }
        });
        if let Some(t) = notes.get(out.row).map(|n| n.time).filter(|_| out.row != row) {
            self.seek(t);
        }
    }
}

pub fn speed(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let m = &mut view.portrait.figure.moves.clock;
    if m.stopped {
        ui.disable();
    }
    ui.add_sized(ui.available_size(), DragValue::new(&mut m.speed).speed(0.02).range(0.0..=10.0).min_decimals(2));
}

pub fn walk(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    tick(ui, &mut view.portrait.figure.moves.walk, "Allow Movement");
}

pub fn pause(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let m = &mut view.portrait.figure.moves.clock;
    if button(ui, short(if m.stopped { "Resume" } else { "Pause" })).clicked() {
        m.stopped = !m.stopped;
    }
}

pub fn expression(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let f = &mut view.portrait.figure.moves.face;
    egui::ComboBox::from_id_salt("expression").width(ui.available_width()).selected_text(EXPRESSIONS[f.expression]).show_ui(ui, |ui| {
        for (i, n) in EXPRESSIONS.iter().enumerate() {
            ui.selectable_value(&mut f.expression, i, *n);
        }
    });
}

pub fn reset(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    if button(ui, short("Reset")).clicked() {
        view.portrait.figure.moves.face = Face::default();
    }
}

fn table(ui: &mut Ui, view: &mut FormView, key: &'static str, names: &[&str], x: &[f32]) {
    let id = ui.id().with(key);
    let row = view.row_of(key);
    let can = Can { fixed: true, ..Can::default() };
    let out = list_box::show(ui, id, ui.available_size(), &[col("Strength", 0.4), col("Name", 0.6)], names.len(), row, can, &mut |i, c| {
        if c == 0 { format!("{:.2}", x[i]) } else { names[i].to_string() }.into()
    });
    view.rows.insert(key, out.row);
}

const SPOKEN: &str = "face phonemes";
const MODIFIED: &str = "face modifiers";

pub fn phonemes(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let x = view.portrait.figure.moves.face.phonemes;
    table(ui, view, SPOKEN, &PHONEMES, &x);
}

pub fn modifiers(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let x = view.portrait.figure.moves.face.modifiers;
    table(ui, view, MODIFIED, &MODIFIERS, &x);
}

fn bar(ui: &mut Ui, x: Option<&mut f32>) {
    ui.spacing_mut().slider_width = ui.available_width();
    match x {
        Some(x) => slider(ui, egui::Slider::new(x, 0.0..=1.0)),
        None => ui.add_enabled_ui(false, |ui| slider(ui, egui::Slider::new(&mut 0.0, 0.0..=1.0))).inner,
    };
}

pub fn phoneme(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let i = view.row_of(SPOKEN);
    bar(ui, view.portrait.figure.moves.face.phonemes.get_mut(i));
}

pub fn modifier(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let i = view.row_of(MODIFIED);
    bar(ui, view.portrait.figure.moves.face.modifiers.get_mut(i));
}

/// Update Events: the attacks of the race become those its behavior knows.
pub fn update_events(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl("Update Events")).clicked() {
        match s.update_attacks(form) {
            Ok((came, gone)) => view.fail(format!("{}: {came}, {}: {gone}", tl("Attacks added"), tl("removed"))),
            Err(e) => view.fail(e.to_string()),
        }
    }
}

/// The window Event Data.
pub struct Events {
    /// The events of the race with their chance.
    of: Vec<(String, f32)>,
    data: EventData,
    /// The chosen set of things in the hands, from 1; 0 is all.
    set: usize,
}

fn events_of(s: &Session, form: &Form) -> Vec<(String, f32)> {
    let Some(at) = form.list(ATTACKS.name) else { return Vec::new() };
    let one = |i: usize| {
        let el = layout::element(form, &at, i);
        let chance = layout::float_at(form, &[&el[..], &[0]].concat(), "Attack Chance").unwrap_or(0.0);
        let name = form.bytes_at(&[&el[..], &[1]].concat()).map(|b| s.encoding.decode(&b).trim_end_matches('\0').to_string());
        name.map(|n| (n, chance))
    };
    (0..form.value.element_count(&at)).filter_map(one).collect()
}

pub fn show_events(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl("Display Event Data")).clicked() || std::mem::take(&mut view.ask_events) {
        let of = events_of(s, form);
        match s.event_data(form.form, &of, &[]) {
            Ok(data) => view.events = Some(Events { of, data, set: 0 }),
            Err(e) => view.fail(e.to_string()),
        }
    }
    let Some(mut w) = view.events.take() else { return };
    let screen = ui.ctx().screen_rect().size();
    let size = egui::vec2((screen.x - 80.0).min(1000.0), (screen.y - 160.0).min(560.0));
    let mut close = false;
    let left = crate::look::dialog_of(ui.ctx(), "event_data", tl("Event Data"), Some(size), |ui| close = w.show(ui, s, form.form, size));
    if !close && !left {
        view.events = Some(w);
    }
}

fn place(v: [f32; 3]) -> String {
    format!("{:.2} ({:.0}, {:.0}, {:.0})", Vec3::from(v).length(), v[0], v[1], v[2])
}

fn cell(r: &EventRow, c: usize) -> String {
    match (r, c) {
        (EventRow::Missing(e), 0) => format!("*** {e} *** MISSING"),
        (EventRow::Event(e), 0) => e.clone(),
        (EventRow::Clip { mark, .. }, 0) => match mark {
            Mark::None => "",
            Mark::Mirrored => "M",
            Mark::Twice => "***",
        }
        .into(),
        (EventRow::Clip { name, .. }, 1) => name.clone(),
        (EventRow::Clip { sets, .. }, 2) => sets.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" "),
        (EventRow::Clip { hit, .. }, 3) => format!("{hit:.2}"),
        (EventRow::Clip { to_hit, .. }, 4) => place(*to_hit),
        (EventRow::Clip { whole, .. }, 5) => place(*whole),
        _ => String::new(),
    }
}

impl Events {
    /// Whether it is to be closed.
    fn show(&mut self, ui: &mut Ui, s: &Session, race: GlobalId, size: egui::Vec2) -> bool {
        let can = Can { fixed: true, ..Can::default() };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let sets = &self.data.sets;
            let id = ui.id().with("sets");
            let out = list_box::show(ui, id, egui::vec2(180.0, size.y), &[col("Equip Type", 1.0)], sets.len() + 1, self.set, can, &mut |i, _| {
                i.checked_sub(1).map_or_else(|| tl("All").to_string(), |i| format!("{i} {}", sets[i])).into()
            });
            if out.row != self.set {
                self.set = out.row;
                let only: Vec<usize> = self.set.checked_sub(1).into_iter().collect();
                if let Ok(d) = s.event_data(race, &self.of, &only) {
                    self.data = d;
                }
            }
            let cols = [col("Event", 0.24), col("Clip", 0.24), col("Equip Type", 0.14), col("Hit Frame", 0.08), col("Hit Frame Translation", 0.15), col("Animation Translation", 0.15)];
            let rows = &self.data.rows;
            list_box::show(ui, ui.id().with("events"), egui::vec2(size.x - 186.0, size.y), &cols, rows.len(), NONE, can, &mut |i, c| cell(&rows[i], c).into());
        });
        if let Some(w) = self.data.warnings.first() {
            let text = format!("{}: {}", tl("Clips without data"), self.data.warnings.len());
            ui.label(text).on_hover_text(if self.data.warnings.len() > 30 { w.clone() } else { self.data.warnings.join("\n") });
        }
        ui.button(tl("OK")).clicked()
    }
}

/// The skeleton of the models of an actor.
pub fn skeleton_of(models: &[openck_session::ModelRef]) -> Option<&str> {
    models.iter().filter_map(|m| m.body.as_ref()).map(|b| &b.skeleton[..]).find(|k| !k.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    fn open() -> Option<Session> {
        let game = openck_testdata::data_dir()?.parent()?.to_path_buf();
        Some(Session::open(&OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: Active::New("T.esp".into()) }).unwrap())
    }

    /// Ulfric walks: the bones go with the time and come back to rest without an animation.
    #[test]
    fn walks() {
        let Some(s) = open() else { return };
        let npc = GlobalId(0x0001_414D);
        let look = s.actor_look(npc, 0).unwrap();
        let bones = skeleton_of(&look.body).unwrap();
        let mut m = Moves::default();
        assert!(m.pose(&s, npc, bones, 0).is_none());
        m.project(&s, s.actor_race(npc), false);
        let i = m.project.as_ref().unwrap().animations.iter().position(|a| a.0.eq_ignore_ascii_case("mt_walkforward.hkx")).unwrap();
        m.choose(&s, Some(i));
        assert!(m.clock.plays() && m.error.is_none(), "{:?}", m.error);
        let foot = |m: &mut Moves| m.pose(&s, npc, bones, 0).unwrap().0[&b"npc l foot [lft ]"[..]].w_axis.truncate();
        let a = foot(&mut m);
        m.clock.step(0.4);
        let b = foot(&mut m);
        assert!(a.distance(b) > 3.0, "{a} {b}");
        // The way is not in the file: it is in the table of clips.
        assert!(m.clock.notes.iter().any(|n| n.text == "FootLeft") && m.table(&s).unwrap().events.iter().any(|e| e == "moveStart"));
        assert_eq!(m.gone(), Mat4::IDENTITY);
        m.walk = true;
        m.clock.seek(9.0);
        assert!(m.gone().w_axis.y > 50.0, "{}", m.gone().w_axis);
        m.walk = false;
        m.choose(&s, None);
        // Once more to put the models back, then no more.
        assert!(m.touched && m.pose(&s, npc, bones, 0).is_some() && m.pose(&s, npc, bones, 0).is_none());
        m.face.phonemes[1] = 1.0;
        let (_, moved) = m.pose(&s, npc, bones, 0).unwrap();
        assert!(!moved.is_empty());
    }

    /// A click on a row plays it at once from the start, on the chosen one too; a pause holds, but at the new one.
    #[test]
    fn a_click_plays() {
        let Some(s) = open() else { return };
        let mut m = Moves::default();
        m.project(&s, s.actor_race(GlobalId(0x0001_414D)), false);
        let names: Vec<String> = m.project.as_ref().unwrap().animations.iter().map(|a| a.1.clone()).collect();
        let (ctx, mut time, mut row) = (egui::Context::default(), 0.0, NONE);
        let mut click = |m: &mut Moves, k: usize| {
            let at = pos2(40.0, 1.0 + list_box::HEADER + list_box::ROW * (k as f32 + 0.5));
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            // Long enough after the last click not to be the second one of two.
            for (wait, events) in [(1.0, vec![egui::Event::PointerMoved(at)]), (0.1, vec![press(true)]), (0.1, vec![press(false)])] {
                time += wait;
                let input = egui::RawInput { time: Some(time), events, screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 300.0))), ..Default::default() };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| row = m.choice(ui, &s, vec2(300.0, 300.0), row).unwrap_or(row));
                });
            }
            assert_eq!(row, k);
        };
        // The frame of the click itself goes on by no more than a tenth.
        let fresh = |m: &Moves, k: usize| m.clip.as_ref().is_some_and(|c| c.0 == names[k - 1]) && m.clock.time <= 0.1;
        for k in [3, 5, 5, 2] {
            click(&mut m, k);
            assert!(fresh(&m, k) && m.clock.plays(), "{k}: {:?} at {}", m.clip.as_ref().map(|c| &c.0), m.clock.time);
            m.clock.seek(m.clock.whole * 0.9);
        }
        m.clock.stopped = true;
        click(&mut m, 4);
        assert!(fresh(&m, 4) && m.clock.time == 0.0 && !m.clock.plays());
        click(&mut m, 0);
        assert!(m.clip.is_none() && m.error.is_none() && m.clock.whole == 0.0);
    }

    /// A wolf that turns to the left does so by the table of clips.
    #[test]
    fn turns() {
        let Some(s) = open() else { return };
        let mut m = Moves { walk: true, ..Default::default() };
        m.project(&s, s.actor_race(GlobalId(0x0002_3ABE)), false);
        let names: Vec<String> = m.project.as_ref().unwrap().animations.iter().map(|a| a.0.to_lowercase()).collect();
        for (name, x) in [("turncannedl90.hkx", -1.0), ("turncannedr90.hkx", 1.0)] {
            m.choose(&s, names.iter().position(|n| n == name));
            m.clock.seek(9.0);
            let looks = m.gone().transform_vector3(Vec3::Y);
            assert!(looks.distance(Vec3::X * x) < 0.1, "{name}: {looks}");
        }
    }

    #[test]
    fn events() {
        let Some(s) = open() else { return };
        let form = s.open_form(GlobalId(0x0001_3746)).unwrap();
        let of = events_of(&s, &form);
        assert!(of.len() > 20 && of.iter().all(|e| !e.0.is_empty()) && of.iter().any(|e| e.1 > 0.0), "{of:?}");
        let d = s.event_data(form.form, &of, &[]).unwrap();
        assert!(d.rows.iter().any(|r| cell(r, 0) == "M") && d.rows.iter().any(|r| cell(r, 2).contains(' ')));
        let less = s.event_data(form.form, &of, &[1]).unwrap();
        assert!(!less.rows.is_empty() && less.rows.len() < d.rows.len());
    }

    /// What the animation and its clip both have is there once, by time.
    #[test]
    fn notes() {
        let n = notes_of(vec![(0.7, "FootRight".into()), (0.2, "FootLeft".into())], &[("footleft".into(), 0.21), ("HitFrame".into(), 0.5), ("FootRight".into(), 0.9)]);
        let got: Vec<_> = n.iter().map(|n| (n.time, n.text.as_str(), n.clip)).collect();
        assert_eq!(got, [(0.2, "FootLeft", false), (0.5, "HitFrame", true), (0.7, "FootRight", false), (0.9, "FootRight", true)]);
        let mut m = Clock { notes: n, time: 0.6, ..Default::default() };
        assert_eq!(m.passed(), Some(1));
        m.time = 0.1;
        assert_eq!(m.passed(), None);
        m.seek(5.0);
        assert_eq!(m.time, 0.0, "there is no animation");
    }

    /// What goes once stops at the end and goes again from the start; the rest goes round.
    /// Every note is passed once on each round, the one at the start too.
    #[test]
    fn notes_are_passed() {
        let note = |time| Note { time, text: String::new(), clip: false };
        let mut c = Clock::default();
        c.start(2.0, false, vec![note(0.0), note(0.5), note(2.0)]);
        let step = |c: &mut Clock, t| {
            c.step(t);
            std::mem::take(&mut c.now)
        };
        assert_eq!(step(&mut c, 0.1), [0]);
        assert_eq!(step(&mut c, 0.1), [] as [usize; 0]);
        assert_eq!(step(&mut c, 0.3), [1]);
        assert_eq!(step(&mut c, 1.6), [0, 2], "over the end");
        // A jump by hand passes nothing.
        c.seek(1.0);
        assert_eq!(step(&mut c, 0.1), [] as [usize; 0]);
        c.start(2.0, true, vec![note(0.0), note(2.0)]);
        assert_eq!(step(&mut c, 5.0), [0, 1]);
        assert_eq!(step(&mut c, 1.0), [] as [usize; 0]);
        c.switch();
        assert_eq!(step(&mut c, 0.1), [0], "again from the start");
    }

    #[test]
    fn clock() {
        let mut c = Clock::default();
        assert!(!c.plays());
        c.start(2.0, false, Vec::new());
        c.step(2.5);
        assert!(c.plays() && c.time == 0.5);
        c.start(2.0, true, Vec::new());
        assert!(c.plays() && c.time == 0.0);
        c.step(2.5);
        assert!(!c.plays() && c.time == 2.0 && !c.stopped);
        c.switch();
        assert!(c.plays() && c.time == 0.0);
        c.switch();
        c.step(1.0);
        assert!(!c.plays() && c.time == 0.0);
        c.seek(2.0);
        c.switch();
        assert!(c.plays(), "a pause at the end does not hold");
    }

    /// The way is gone whole by the end of the animation, whatever time the table has.
    #[test]
    fn way() {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let w = Way(Movement { id: 1, duration: 2.0, places: vec![(2.0, [0.0, 80.0, 0.0])], turns: vec![(2.0, [0.0, 0.0, half, half])] });
        assert_eq!(w.at(0.5, 1.0).w_axis.truncate(), Vec3::new(0.0, 40.0, 0.0));
        let end = w.at(1.0, 1.0);
        assert_eq!(end.w_axis.truncate(), Vec3::new(0.0, 80.0, 0.0));
        assert!(end.transform_vector3(Vec3::Y).distance(Vec3::NEG_X) < 1e-4, "a quarter to the left");
        assert_eq!(w.at(1.0, 0.0), Mat4::IDENTITY);
    }

    /// The head turns around its own place with what hangs on it, the neck stays.
    #[test]
    fn head() {
        use openck_mesh::nif::blocks::Transform;
        let at = |z: f32| Transform { translation: [0.0, 0.0, z], ..Transform::IDENTITY };
        let nose = Transform { translation: [0.0, 10.0, 0.0], ..Transform::IDENTITY };
        let nodes = vec![(b"npc neck [neck]".to_vec(), None, at(100.0)), (HEAD.to_vec(), Some(0), at(10.0)), (b"nose".to_vec(), Some(1), nose), (b"hand".to_vec(), Some(0), nose)];
        let tree = Tree { nodes };
        let rest: Bones = tree.posed(&Default::default()).into_iter().map(|(n, t)| (n, matrix(&t))).collect();
        let place = |i: usize, x: f32| {
            let mut face = Face::default();
            face.modifiers[i] = x;
            let mut b = rest.clone();
            turn_head(&mut b, &tree, &face);
            for n in [&b"npc neck [neck]"[..], b"hand"] {
                assert_eq!(b[n], rest[n]);
            }
            assert!(b[HEAD].w_axis.truncate().distance(Vec3::new(0.0, 0.0, 110.0)) < 1e-4);
            (b[&b"nose"[..]].w_axis.truncate(), b[HEAD].transform_vector3(Vec3::Z))
        };
        let near = |a: Vec3, b: Vec3| assert!(a.distance(b) < 1e-3, "{a} {b}");
        near(place(14, 9.0).0, Vec3::new(0.0, 0.0, 100.0));
        near(place(15, 9.0).1, Vec3::NEG_X);
        near(place(16, 9.0).0, Vec3::new(10.0, 0.0, 110.0));
        near(place(16, 1.0).0, Vec3::new(10.0 * 1f32.sin(), 10.0 * 1f32.cos(), 110.0));
        near(place(8, 1.0).0, Vec3::new(0.0, 10.0, 110.0));
    }

    /// Unknown bones leave the mesh alone.
    #[test]
    fn rigs() {
        let bones = Bones::new();
        let r = crate::render::rig::Rig { mesh: 0, shape: "A".into(), vertices: Vec::new(), hang: crate::render::rig::Hang::Held(b"x".to_vec(), Mat4::IDENTITY) };
        assert!(r.posed(&bones, &Moved::new()).is_none());
    }

    /// Event Data of seven races and what Update Events makes of them are as in the CK (2027-01-02, with the same plugins
    /// loaded). The CK has lost the crossbow of NordRace, names the spell, the shield and the torch wrong, and its missing
    /// events are in no order. Names differ in letter case, as it keeps the first spelling it has met.
    #[test]
    fn events_as_in_the_ck() {
        const PLUGIN: &str = "OpenCK_ExtE.esp";
        let (Some(data), Some(dir)) = (openck_testdata::data_dir(), std::env::var_os("OPENCK_CK_SAMPLES")) else { return };
        let dir = std::path::Path::new(&dir).join("2027-01-01-attacks");
        if !data.join(PLUGIN).exists() || !dir.exists() {
            return;
        }
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec![PLUGIN.into()], active: Active::Existing(PLUGIN.into()) }).unwrap();
        let races = s.forms_of(openck_esp::Sig(*b"RACE"));
        for name in ["BearBrownRace", "DraugrRace", "GiantRace", "NordRace", "SabreCatRace", "TrollRace", "WolfRace"] {
            let ck = std::fs::read_to_string(dir.join(format!("race-{name}.txt"))).unwrap();
            let of_ck = |k: &str| -> Vec<String> {
                ck.lines().filter_map(|l| l.strip_prefix(k)?.strip_prefix('|')).map(|l| l.trim_end().replace(" |", "|").to_lowercase()).collect()
            };
            // The missing ones are last.
            let sorted = |mut rows: Vec<String>| {
                let n = rows.iter().position(|r| r.contains("missing")).unwrap_or(rows.len());
                rows[n..].sort();
                rows
            };
            let g = races.iter().copied().find(|g| s.editor_id(*g) == name).unwrap();
            let mut form = s.open_form(g).unwrap();
            let d = s.event_data(g, &events_of(&s, &form), &[]).unwrap();
            let mut sets: Vec<String> = d.sets.iter().enumerate().map(|(i, n)| format!("{i} {n}").to_lowercase()).collect();
            let mut rows: Vec<String> = d.rows.iter().map(|r| (0..6).map(|c| cell(r, c)).collect::<Vec<_>>().join("|").to_lowercase()).collect();
            if name == "NordRace" {
                assert_eq!(sets.pop().unwrap(), "25 cbow/cbow");
                rows.iter_mut().for_each(|r| *r = r.replace(" 25|", "|"));
            }
            let right: Vec<String> = of_ck("S").iter().map(|l| l.replace("shield", "torch").replace("spell", "shield").replace("cbow", "spell")).collect();
            assert_eq!(sets, right, "{name}");
            assert_eq!(sorted(rows), sorted(of_ck("E")), "{name}");
            s.update_attacks(&mut form).unwrap();
            let mut names: Vec<String> = events_of(&s, &form).into_iter().map(|e| e.0.to_lowercase()).collect();
            let mut theirs: Vec<String> = of_ck("U").iter().map(|l| l.split('|').nth(1).unwrap().to_string()).collect();
            names.sort();
            theirs.sort();
            assert_eq!(names, theirs, "{name}");
        }
    }
}
