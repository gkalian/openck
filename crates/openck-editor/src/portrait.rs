//! The picture of an actor in its window, with the CK's Full and Head under it (docs/ck/form-windows.md#актёр).

use std::sync::atomic::{AtomicU64, Ordering};

use eframe::egui::{self, Ui};
use openck_esp::Field;
use openck_model::Item;
use openck_plugins::GlobalId;
use openck_session::{ActorLook, Form, ModelRef, Session};

use crate::animation_pages::{Moves, skeleton_of};
use crate::forms::FormView;
use crate::i18n::tl;
use crate::preview::{Picture, Screen, image};
use crate::render::{ModelState, Renderer};

/// The picture, the checkboxes and the line of status of the actor's window.
pub fn place(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    view.portrait.show(ui);
}

pub fn full(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    view.portrait.switch(ui, Shown::Full, "Full");
}

pub fn head(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    view.portrait.switch(ui, Shown::Head, "Head");
}

pub fn status(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let (text, bad) = view.portrait.note();
    if bad {
        let ink = ui.visuals().error_fg_color;
        ui.visuals_mut().override_text_color = Some(ink);
    }
    crate::layout::button_like(ui, &text);
    let id = ui.id().with("status");
    ui.interact(ui.max_rect(), id, egui::Sense::hover()).on_hover_text(view.portrait.figure.errors.join("\n"));
}

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Full,
    Head,
}

/// What a look was made of.
#[derive(Clone, PartialEq)]
pub struct Key {
    /// Whose it is, and of a woman of the race.
    pub form: GlobalId,
    pub female: bool,
    /// The session's generation.
    pub generation: u64,
    /// The fields of an open form as they are being edited.
    pub seen: Vec<Field>,
}

impl Key {
    pub fn new(form: GlobalId, female: bool, generation: u64) -> Key {
        Key { form, female, generation, seen: Vec::new() }
    }
}

/// The body of an actor that moves: in its own window and in the Preview Window.
#[derive(Default)]
pub struct Figure {
    made: Option<Key>,
    look: ActorLook,
    /// The files of `look` are under this name.
    folder: String,
    /// The new look with its folder, until its models are loaded.
    next: Option<(ActorLook, String)>,
    pub errors: Vec<String>,
    pub moves: Moves,
}

/// Names of made files are never the same twice.
static TAG: AtomicU64 = AtomicU64::new(1 << 32);

impl Figure {
    /// Make the look again when the `key` has changed. `live` is whose the models are: they move, and no other window
    /// may have the same; 0 is nobody's. The old look stays until the models of the new one are loaded.
    pub fn make(&mut self, r: &mut Renderer, key: Key, live: u32, look: impl FnOnce(u64) -> openck_session::Result<ActorLook>) {
        if self.made.as_ref() != Some(&key) {
            let tag = TAG.fetch_add(1, Ordering::Relaxed);
            let mut look = look(tag).unwrap_or_else(|e| ActorLook { error: Some(e.to_string()), ..Default::default() });
            for b in look.head.iter_mut().chain(&mut look.body).filter_map(|m| m.body.as_mut()) {
                b.live = live;
            }
            let skipped = self.next.take().map_or_else(|| "made/none/".into(), |n| n.1);
            r.put(&skipped, std::mem::take(&mut look.files));
            self.next = Some((look, format!("made/{:08x}/{tag}/", key.form.0)));
            // Another body is not to be seen in the place of this one.
            if self.made.replace(key.clone()).is_some_and(|k| k.form != key.form) {
                self.look = ActorLook::default();
            }
        }
        let ready = self.next.as_ref().is_some_and(|(n, _)| {
            // All of them are asked for: that is what starts the loading.
            let mut waits = false;
            for m in n.body.iter().chain(&n.head) {
                let id = r.model(m);
                waits |= matches!(r.state(id), ModelState::Loading);
            }
            !waits || self.look.body.is_empty()
        });
        if let Some((look, folder)) = self.next.take_if(|_| ready) {
            self.look = look;
            let old = std::mem::replace(&mut self.folder, folder);
            if !old.is_empty() {
                r.put(&old, Vec::new());
            }
        }
    }

    /// The number the models are to be made larger by.
    pub fn tall(&self) -> f32 {
        if self.look.tall > 0.0 { self.look.tall } else { 1.0 }
    }

    /// Why the look is not whole.
    pub fn trouble(&self) -> Option<&str> {
        self.look.error.as_deref()
    }

    pub fn body(&self) -> &[ModelRef] {
        &self.look.body
    }

    /// Gather what is wrong with the models that are shown.
    pub fn check(&mut self, r: &mut Renderer, models: &[ModelRef]) {
        self.errors = self.look.error.iter().cloned().collect();
        for m in models {
            let id = r.model(m);
            if let ModelState::Failed(e) = r.state(id) {
                self.errors.push(format!("{}: {e}", m.path));
            }
            self.errors.extend(r.failed_textures(id).iter().map(|(p, e)| format!("{p}: {e}")));
        }
    }

    /// Put the models in the pose of this moment.
    pub fn pose(&mut self, s: &Session, r: &mut Renderer, npc: GlobalId, generation: u64, models: &[ModelRef]) {
        if let Some((bones, moved)) = skeleton_of(models).and_then(|k| self.moves.pose(s, npc, k, generation)) {
            for m in models {
                let id = r.model(m);
                r.pose(id, &bones, &moved);
            }
        }
    }
}

pub struct Portrait {
    /// The CK has two checkboxes; with none of them there is no picture.
    shown: Option<Shown>,
    picture: Picture,
    pub screen: Option<Screen>,
    /// The size in pixels the window wants in this frame.
    want: Option<[u32; 2]>,
    /// A button of the mouse is down: a slider that is dragged does not make the look at each step.
    held: bool,
    pub figure: Figure,
    seen: Option<(Vec<Item>, Vec<Field>)>,
}

/// The CK's before a cell is open; after that it is the colour behind the cell.
const BACKGROUND: [u8; 3] = [127; 3];

impl Default for Portrait {
    fn default() -> Self {
        let mut picture = Picture::default();
        picture.background = BACKGROUND;
        Portrait { shown: Some(Shown::Full), picture, screen: None, want: None, held: false, figure: Figure::default(), seen: None }
    }
}

impl Portrait {
    /// Whether a renderer is needed.
    pub fn on(&self) -> bool {
        self.shown.is_some()
    }

    /// No picture until it is asked for: so is the window of a race in the CK.
    pub fn off(&mut self) {
        self.shown = None;
    }

    /// Only the head, as after a click on Head.
    pub fn head(&mut self) {
        self.shown = Some(Shown::Head);
    }

    /// The place in the window. The picture itself is drawn by [`Portrait::draw`] later in the frame.
    fn show(&mut self, ui: &mut Ui) {
        if self.shown.is_none() {
            ui.painter().rect_filled(ui.max_rect(), 0.0, ui.visuals().extreme_bg_color);
            return;
        }
        self.held = ui.input(|i| i.pointer.any_down());
        let rect = self.picture.input(ui, ui.available_size());
        let size = (rect.size() * ui.ctx().pixels_per_point()).round();
        self.want = Some([size.x as u32, size.y as u32]);
        if let Some((_, id)) = &self.screen {
            image(ui, *id, rect);
        }
    }

    fn switch(&mut self, ui: &mut Ui, what: Shown, label: &'static str) {
        let mut on = self.shown == Some(what);
        if crate::layout::tick(ui, &mut on, label) {
            self.shown = on.then_some(what);
            self.picture.refocus = true;
        }
    }

    /// The first trouble, or how tall the actor is.
    fn note(&self) -> (String, bool) {
        match self.figure.errors.first() {
            // A texture that is not there does not spoil the picture.
            Some(e) => (e.clone(), self.models().is_empty()),
            None if self.shown.is_none() => (String::new(), false),
            None if self.figure.made.is_some() && self.models().is_empty() => (tl("Nothing to show").into(), false),
            None => (format!("{}: {:.2}", tl("Actor height"), self.figure.tall()), false),
        }
    }

    fn models(&self) -> &[openck_session::ModelRef] {
        match self.shown {
            // A creature has no head of its own.
            Some(Shown::Head) if !self.figure.look.head.is_empty() => &self.figure.look.head,
            Some(_) => self.figure.body(),
            None => &[],
        }
    }

    pub fn wanted(&self) -> bool {
        self.want.is_some()
    }

    /// What of the form the look is made of; counted anew only after an edit.
    fn seen(&mut self, form: &Form) -> Vec<Field> {
        if self.seen.as_ref().is_none_or(|x| x.0 != form.value.items) {
            self.seen = Some((form.value.items.clone(), form.seen()));
        }
        self.seen.as_ref().map(|x| x.1.clone()).unwrap_or_default()
    }

    pub fn draw(&mut self, s: &mut Session, r: &mut Renderer, form: &Form, female: bool, generation: u64) {
        let (Some(size), Some(mut screen)) = (self.want.take(), self.screen.take()) else { return };
        let mut key = Key { form: form.form, female, generation, seen: self.seen(form) };
        // The last edits wait for the button to go up.
        if let Some(made) = self.figure.made.as_ref().filter(|_| self.held) {
            key = made.clone();
        }
        self.figure.make(r, key, form.form.0.max(1), |tag| {
            s.with_draft(form, |s| if form.sig.0 == *b"RACE" { s.race_look(form.form, female, tag) } else { s.actor_look(form.form, tag) })
        });
        self.picture.tall = self.figure.tall();
        // As in the CK, only the whole actor stands on something.
        self.picture.ground = self.shown == Some(Shown::Full);
        let models = self.models().to_vec();
        self.figure.check(r, &models);
        if form.sig.0 == *b"NPC_" {
            self.figure.pose(s, r, form.form, generation, &models);
        }
        if let Err(e) = self.picture.draw(r, &mut screen, size, &models) {
            self.figure.errors.push(e);
        }
        self.screen = Some(screen);
    }
}
