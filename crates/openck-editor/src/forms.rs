//! Form windows laid out as in the CK (docs/ck/form-windows.md). A type that has none here is edited by the list of its
//! fields ([`crate::fields`]), and every laid out window has that list too, under "All Fields".

use std::collections::HashMap;

use eframe::egui::{self, DragValue, RichText, Ui};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, SUBTYPES, Session, Slot, info_flag, RaceFace, Relation, StatSettings};

use crate::batch::{Choices, form_combo, forms};
use crate::conditions::CondView;
use crate::dialogs;
use crate::fields;
use openck_session::logic::package::Package;
use crate::fragments::{self, Draft};
use crate::i18n::tl;
use crate::item_dialogs as goods;
use crate::magic_dialogs as spells;
use crate::model_window::ModelView;
use crate::portrait::Portrait;
use crate::ref_pick::{self, Kind, RefPick, Want};
use crate::reference_dialogs::SHOTS;
use crate::scripts::ScriptView;
use crate::service_forms;
use crate::world_dialogs as world;
use crate::layout::{self, Layout, Push, UNIT, W};

/// What a form window remembers besides the form.
#[derive(Default)]
pub struct FormView {
    pub all: bool,
    pub lists: HashMap<&'static str, Choices>,
    /// The Render Window shows an exterior.
    pub outdoors: bool,
    /// What the control being drawn shows when nothing is chosen, if not `NONE`: see [`crate::layout::W::Blank`].
    pub blank: Option<&'static str>,
    /// The cells of a location, once they are found.
    pub location_cells: Option<Vec<crate::rule_knobs::LocationCell>>,
    /// Its actors, each with the location it stands in.
    pub location_actors: Option<Vec<(GlobalId, Option<GlobalId>)>>,
    /// The control being drawn has a place of the CK's: it takes all of it.
    pub exact: bool,
    /// A button of the window was pressed.
    pub press: Option<Push>,
    /// The window of the destruction data is open.
    pub destruct: bool,
    /// The markers in the model of a piece of furniture, by its path: the animation type and the entry points.
    pub markers: Option<(String, Vec<(u16, u16)>)>,
    /// What tables say of the kind of a form ([`crate::columns::own_type`]).
    pub kinds: HashMap<u32, String>,
    /// The fields under this member of the record are open in a window ([`layout::W::Under`]).
    pub under: Option<&'static str>,
    /// The dialog of an effect is open: the form as it was before it.
    pub effect: Option<Box<Form>>,
    /// The casting and the delivery of the magic item a frame ago; they changed, and the effects are to be looked through.
    pub effect_way: Option<(GlobalId, (u32, u32))>,
    pub effects_unfit: bool,
    /// The dialog of an element of a list is open: the list and the form as it was before it.
    pub element: Option<(&'static str, Box<Form>)>,
    /// Pictures of icons with the files they are from.
    pub pictures: HashMap<&'static [u8; 4], (String, Option<egui::TextureHandle>)>,
    /// The actor's window: the settings of statistics, relationships, the face of the race and sex, a skill is edited.
    pub stats: Option<StatSettings>,
    pub relations: Option<Vec<Relation>>,
    /// The window of a race shows women.
    pub female: bool,
    /// The aliases of another quest an alias is filled from.
    pub other_aliases: Option<(GlobalId, Vec<(i64, String)>)>,
    /// The actors of a faction and the window with the place of a vendor.
    pub members: Option<Vec<(GlobalId, i8)>>,
    pub location: bool,
    pub face: Option<((Option<GlobalId>, bool), RaceFace)>,
    /// What the fields other fields follow were a frame ago.
    pub seen: Option<(GlobalId, Vec<Vec<u8>>)>,
    /// Settings of the game a window counts with.
    pub settings: HashMap<&'static str, f32>,
    /// This relationship is to be deleted, if the answer is yes.
    pub drop_relation: Option<GlobalId>,
    /// Models of an armor for other races are listed too.
    pub all_models: bool,
    /// The names of the slots of a race.
    pub slots: Option<(Option<GlobalId>, Vec<String>)>,
    /// Preview Calculated Result: what was asked and what came out.
    pub preview_level: Option<u16>,
    pub preview_count: Option<u16>,
    /// Training of a class was put on or off here; the talk of this actor is to be shown.
    pub trains: Option<bool>,
    pub talk: Option<GlobalId>,
    /// The phonemes of a race that had the game's are edited.
    pub own_phonemes: bool,
    /// The weights of the phonemes in the races of the game.
    pub phonemes: Option<Vec<Vec<f32>>>,
    pub result: Option<Vec<openck_session::Found>>,
    /// The model of an addon node the flag of its cap was last set by.
    pub addon_model: Option<String>,
    /// The question about its index was answered.
    pub addon_sure: bool,
    /// References are being chosen.
    pub refs: RefPick,
    pub reference: crate::reference::State,
    row: usize,
    /// The chosen tab and the chosen rows of lists.
    pub page: usize,
    pub rows: HashMap<&'static str, usize>,
    typed: HashMap<&'static str, String>,
    conds: CondView,
    pub scripts: ScriptView,
    /// The properties of the script of fragments.
    pub fragment_scripts: ScriptView,
    /// The scripts of the alias with this number.
    pub alias_scripts: ScriptView,
    pub alias: i16,
    /// Names of the aliases a number in the form means.
    pub aliases: Vec<(i64, String)>,
    /// Which of them are places, not references.
    pub places: std::collections::HashSet<i64>,
    /// Code of fragments being edited, and the script to compile after it was written.
    pub drafts: Vec<Draft>,
    pub compile: Option<String>,
    /// Scenes of the quest.
    pub scenes: Option<Vec<(GlobalId, String)>>,
    /// The tree of idle animations; their order was changed in the plugin.
    pub idles: crate::idle::Tree,
    pub moved: bool,
    /// The paths of the camera in their order.
    pub cameras: Option<openck_session::Idles>,
    /// The default objects of all the files.
    pub defaults: Option<Vec<([u8; 4], u32)>>,
    /// The infos of the topic of an action of a scene.
    pub said: Option<(GlobalId, Vec<(GlobalId, openck_session::TalkInfo)>)>,
    /// What is said in the topics of a scene.
    pub lines: Option<Vec<(GlobalId, Vec<String>)>>,
    /// Whose data a part of an actor is, by its template and the number of the part; those actors.
    givers: HashMap<(GlobalId, u32), Option<GlobalId>>,
    pub others: HashMap<GlobalId, Form>,
    /// The attacks of an actor with those of its race.
    pub attacks: Option<crate::attacks::Merged>,
    /// The template of the package, and all of them.
    template: Option<(u32, Option<Package>)>,
    pub templates: Option<Choices>,
    /// "Use existing data" of the palette of procedures is off.
    pub fresh: bool,
    pub error: Option<String>,
    /// The other forms in the window of a quest.
    pub parts: crate::quest_tabs::Parts,
    /// The window Event Data of a race is open.
    pub events: Option<crate::animation_pages::Events>,
    /// It is to be opened.
    pub ask_events: bool,
    /// The picture of an actor.
    pub portrait: Portrait,
    /// The model beside the fields.
    pub pane: crate::model_pane::ModelPane,
    /// The Model Data dialog.
    pub model: Option<ModelView>,
    /// Sounds are being put into a category.
    pub categorize: Option<crate::categorize::Choice>,
    /// The projects the event of an object of animations is looked for in.
    pub projects: Option<crate::unload_event::Projects>,
    /// The sound a reverb is tried on.
    pub trial: crate::reverb::Trial,
    /// A form to open next to this one.
    pub open: Option<GlobalId>,
    /// Another form of the window's own list was chosen: the window goes over to it.
    pub switch: Option<GlobalId>,
    /// The window has a list of forms on the left: Cancel asks about the changes.
    pub listed: bool,
}

type Draw = fn(&mut Ui, &mut Session, &mut Form, &mut FormView);

#[rustfmt::skip]
pub static LAYOUTS: [&Layout; 120] = [
    &dialogs::ACTOR, &crate::faction_dialogs::FACTION, &crate::rule_dialogs::CLASS, &crate::race_dialogs::RACE, &crate::quest_dialogs::QUEST, &crate::package_dialogs::PACKAGE, &crate::perk_dialogs::PERK, &crate::scene_dialogs::SCEN,
    &dialogs::WEAPON, &goods::ARMOR, &goods::AMMO, &goods::BOOK, &goods::MISC, &goods::POTION,
    &spells::SPELL, &spells::SCROLL, &spells::ENCHANTMENT, &crate::rule_dialogs::EFFECT, &spells::INGREDIENT, &world::LEVELED_SPELL,
    &world::STATIC, &world::MOVABLE, &world::ACTIVATOR, &world::TALKING, &dialogs::CONTAINER, &world::DOOR, &world::LIGHT,
    &world::FLORA, &world::TREE, &world::FURNITURE, &world::KEY, &world::SOUL_GEM, &world::APPARATUS,
    &dialogs::LEVELED_ITEM, &world::LEVELED_NPC, &world::RECIPE, &world::OUTFIT, &world::FORM_LIST, &world::KEYWORD,
    &world::GLOBAL, &world::PROJECTILE,
    &crate::effect_dialogs::EXPLOSION, &crate::effect_dialogs::HAZARD, &crate::effect_dialogs::SHADER, &crate::effect_dialogs::VISUAL, &crate::effect_dialogs::DUAL, &crate::effect_dialogs::ART,
    &crate::effect_dialogs::ANIM_OBJECT, &crate::effect_dialogs::ADDON, &crate::effect_dialogs::IMPACT, &crate::effect_dialogs::IMPACT_SET, &crate::effect_dialogs::DEBRIS, &crate::effect_dialogs::PARTICLES,
    &crate::sky_dialogs::IMAGE_SPACE, &crate::sky_dialogs::IMAGE_SPACE_MOD, &crate::effect_dialogs::LENS_FLARE, &crate::effect_dialogs::VOLUMETRIC, &crate::page_dialogs::DESCRIPTOR, &crate::sound_dialogs::MARKER,
    &crate::sound_dialogs::CATEGORY, &crate::sound_dialogs::OUTPUT, &crate::sound_dialogs::REVERB, &crate::sound_dialogs::ACOUSTIC, &crate::sound_dialogs::MUSIC, &crate::page_dialogs::TRACK,
    &crate::sound_dialogs::FOOTSTEP, &crate::sound_dialogs::FOOTSTEP_SET, &crate::combat_dialogs::COMBAT, &crate::rule_dialogs::SHOUT, &crate::rule_dialogs::WORD, &crate::rule_dialogs::LOCATION, &crate::rule_dialogs::REF_TYPE,
    &crate::rule_dialogs::ACTION, &crate::rule_dialogs::MESSAGE, &crate::rule_dialogs::ENCOUNTER_ZONE, &crate::rule_dialogs::EQUIP_SLOT, &crate::rule_dialogs::RELATIONSHIP, &crate::rule_dialogs::ASSOCIATION,
    &crate::rule_dialogs::VOICE, &crate::rule_dialogs::MOVEMENT, &crate::rule_dialogs::COLLISION, &crate::rule_dialogs::ACTOR_VALUE, &crate::rule_dialogs::LOAD_SCREEN, &crate::tree_dialogs::IDLE,
    &crate::rule_dialogs::IDLE_MARKER, &crate::rule_dialogs::CAMERA, &crate::rule_dialogs::CAMERA_PATH, &crate::tree_dialogs::QUEST_NODE, &crate::tree_dialogs::BRANCH_NODE, &crate::tree_dialogs::EVENT_NODE,
    &crate::tree_dialogs::DEFAULTS, &crate::sky_dialogs::WEATHER, &crate::outdoor_dialogs::CLIMATE, &crate::page_dialogs::WATER, &crate::outdoor_dialogs::LIGHTING, &crate::outdoor_dialogs::GRASS,
    &crate::outdoor_dialogs::LAND_TEXTURE, &crate::outdoor_dialogs::TEXTURE_SET, &crate::outdoor_dialogs::MATERIAL_OBJECT, &crate::outdoor_dialogs::MATERIAL, &crate::outdoor_dialogs::WORLDSPACE, &crate::page_dialogs::CELL,
    &crate::outdoor_dialogs::STATIC_COLLECTION, &crate::outdoor_dialogs::ARMOR_ADDON, &crate::outdoor_dialogs::HEAD_PART, &crate::outdoor_dialogs::EYES, &crate::outdoor_dialogs::COLOR, &crate::outdoor_dialogs::BODY,
    &crate::settings_window::SETTINGS, &crate::reference_dialogs::REFERENCE, &crate::reference_dialogs::ACTOR, &crate::quest_tabs::VIEW,
    &SHOTS[0], &SHOTS[1], &SHOTS[2], &SHOTS[3], &SHOTS[4], &SHOTS[5], &SHOTS[6], &SHOTS[7],
];

fn laid(sig: Sig) -> Option<&'static Layout> {
    LAYOUTS.iter().copied().find(|l| *l.sig == sig.0)
}

fn drawn(sig: Sig) -> Option<(Draw, [f32; 2])> {
    Some(match &sig.0 {
        b"INFO" => (info, [960.0, 800.0]),
        b"DIAL" => (topic, [620.0, 320.0]),
        b"DLBR" => (branch, [420.0, 260.0]),
        b"LAND" => (service_forms::land, [560.0, 520.0]),
        b"NAVM" => (service_forms::navmesh, [420.0, 320.0]),
        b"NAVI" => (service_forms::navmesh_map, [420.0, 240.0]),
        _ => return None,
    })
}

/// The size a window of the type opens with.
pub fn size(sig: Sig) -> [f32; 2] {
    if let Some(v) = laid(sig).filter(|l| placed(l)).map(|l| egui::Vec2::from(l.size) * UNIT) {
        return v.into();
    }
    laid(sig).map(|l| l.size).or(drawn(sig).map(|(_, s)| s)).unwrap_or([620.0, 520.0])
}

/// The window stands at the CK's places.
fn placed(l: &Layout) -> bool {
    matches!(l.top, [[W::Place(_)]])
}

/// Such a window is of one size and has its own buttons.
pub fn exact(sig: Sig, view: &FormView) -> bool {
    !view.all && laid(sig).is_some_and(placed)
}

/// The first model of a type, as its button in the window would open it.
/// The models of a form: the path, the subrecord counted from the file, the name.
pub fn models(sig: Sig) -> Vec<(&'static [u8; 4], &'static [u8; 4], &'static str)> {
    let mut out = Vec::new();
    if let Some(l) = laid(sig) {
        l.top.iter().chain(l.pages.iter().flat_map(|p| p.cols)).for_each(|ws| layout::models(ws, &mut out));
    }
    out
}

pub fn first_model(sig: Sig) -> Option<ModelView> {
    let l = laid(sig)?;
    let all = l.top.iter().chain(l.pages.iter().flat_map(|p| p.cols));
    layout::first_model(all)
}

/// The fields of a form.
pub fn show(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (own, laid) = (drawn(form.sig), laid(form.sig));
    if exact(form.sig, view) {
        // The checkbox is among the buttons.
    } else if own.is_some() || laid.is_some() {
        ui.checkbox(&mut view.all, tl("All Fields"));
    }
    match (own, laid) {
        (Some((draw, _)), _) if !view.all => draw(ui, s, form, view),
        (_, Some(l)) if !view.all => layout::show(ui, s, form, view, l),
        _ => {
            fields::record(ui, s, form);
        }
    }
    if let Some(e) = &view.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
}

/// The number of the chosen row while nothing is chosen, as in every table of a window just opened.
pub const NONE: usize = usize::MAX;

impl FormView {
    /// Of a window just opened.
    pub fn of(sig: Sig) -> FormView {
        let mut v = FormView::default();
        if sig.0 == *b"RACE" {
            v.portrait.off();
        }
        v
    }

    /// The chosen row of a table.
    pub fn row_of(&self, key: &str) -> usize {
        self.rows.get(key).copied().unwrap_or(NONE)
    }

    /// Choose the first row of every table drawn so far that has none chosen; whether there was one.
    #[cfg(test)]
    pub fn choose_first(&mut self) -> bool {
        self.rows.values_mut().filter(|x| **x == NONE).map(|x| *x = 0).count() > 0
    }

    /// The same in a table of `n` rows: after the last one is gone, the one before it.
    pub fn row_in(&self, key: &str, n: usize) -> usize {
        match self.row_of(key) {
            NONE => NONE,
            i => i.min(n.saturating_sub(1)),
        }
    }

    /// The model beside the fields.
    pub fn model_beside(&mut self, ui: &mut Ui, s: &mut Session, form: &Form) {
        crate::model_pane::prepare(s, form, self);
        let mut pane = std::mem::take(&mut self.pane);
        pane.show(ui, s, form, self);
        self.pane = pane;
    }

    /// The lists of forms are read again: the session has changed.
    pub fn stale(&mut self) {
        self.lists.clear();
        self.kinds.clear();
        self.scenes = None;
        self.slots = None;
        self.stats = None;
        self.relations = None;
        self.settings.clear();
        self.members = None;
        self.other_aliases = None;
        self.said = None;
        self.lines = None;
        self.idles.stale();
        self.defaults = None;
        self.location_cells = None;
        self.location_actors = None;
        self.face = None;
        self.pictures.clear();
        self.template = None;
        self.templates = None;
        self.givers.clear();
        self.others.clear();
        self.attacks = None;
        self.conds.stale();
        self.refs.stale();
        self.reference.stale();
        self.parts.stale();
    }

    /// The actor that gives this one the part of a Template Flag; it is put into [`FormView::others`].
    pub fn taken_from(&mut self, s: &Session, form: &Form, part: u32) -> Option<GlobalId> {
        let first = form.link(b"TPLT")?;
        let g = (*self.givers.entry((first, part)).or_insert_with(|| s.template_actor(first, part)))?;
        if let std::collections::hash_map::Entry::Vacant(e) = self.others.entry(g) {
            e.insert(s.open_form(g).ok()?);
        }
        Some(g)
    }

    /// The template of a package: `None` if it has none, `Some(None)` if it does not parse.
    pub fn template_of(&mut self, s: &Session, p: &Package) -> Option<Option<Package>> {
        if p.is_template() {
            return None;
        }
        if self.template.as_ref().is_none_or(|t| t.0 != p.template.0) {
            self.template = Some((p.template.0, s.template(p).ok().flatten()));
        }
        self.template.as_ref().map(|t| t.1.clone())
    }

    pub fn fail(&mut self, e: String) {
        self.error = Some(e);
    }

    #[cfg(test)]
    pub fn conds_mut(&mut self) -> &mut CondView {
        &mut self.conds
    }

    /// The conditions of the list at `at`.
    pub fn conditions(&mut self, ui: &mut Ui, s: &mut Session, form: &mut Form, at: &[u16]) {
        // The table needs the rest of the view.
        let mut conds = std::mem::take(&mut self.conds);
        let e = conds.show(ui, s, form, self, at);
        self.conds = conds;
        if e.is_some() {
            self.error = e;
        }
    }

    pub fn note<T, E: std::fmt::Display>(&mut self, r: Result<T, E>) {
        self.error = r.err().map(|e| e.to_string());
    }
}

/// Part of a subrecord: `at..at + n` of its bytes, zeros if it is missing.
fn part(form: &Form, sig: &[u8; 4], at: usize, n: usize) -> u32 {
    let b = form.bytes(sig).unwrap_or_default();
    (0..n).rev().fold(0, |x, i| x << 8 | u32::from(b.get(at + i).copied().unwrap_or(0)))
}

fn set_part(form: &mut Form, view: &mut FormView, sig: &[u8; 4], at: usize, n: usize, size: usize, x: u32) {
    let mut b = form.bytes(sig).unwrap_or_default();
    if b.len() < size {
        b.resize(size, 0);
    }
    b[at..at + n].copy_from_slice(&x.to_le_bytes()[..n]);
    view.note(form.set_bytes(sig, Some(&b)));
}

/// One line of text; an empty one removes a subrecord that was not there when the form was opened.
pub fn text(ui: &mut Ui, s: &Session, form: &mut Form, view: &mut FormView, path: &[u16], rows: usize) {
    let mut t = s.form_text(form, path);
    if view.exact {
        text_in_place(ui, s, form, view, path, rows, t);
        return;
    }
    let edit = if rows > 1 { egui::TextEdit::multiline(&mut t).desired_rows(rows) } else { egui::TextEdit::singleline(&mut t) };
    if ui.add(edit.desired_width(f32::INFINITY)).changed() {
        write_text(s, form, view, path, &t);
    }
}

/// The same over the whole place of a control.
fn text_in_place(ui: &mut Ui, s: &Session, form: &mut Form, view: &mut FormView, path: &[u16], rows: usize, mut t: String) {
    let size = ui.available_size();
    let changed = if rows > 1 {
        egui::ScrollArea::vertical()
            .id_salt(path)
            .auto_shrink([false, false])
            .show(ui, |ui| ui.add_sized(size, egui::TextEdit::multiline(&mut t).desired_width(size.x)).changed())
            .inner
    } else {
        let edit = egui::TextEdit::singleline(&mut t).desired_width(size.x).margin(egui::Margin::symmetric(4, 0));
        ui.add_sized(size, edit.vertical_align(egui::Align::Center)).changed()
    };
    if changed {
        write_text(s, form, view, path, &t);
    }
}

fn write_text(s: &Session, form: &mut Form, view: &mut FormView, path: &[u16], t: &str) {
    {
        match s.encoding.encode(t) {
            Ok(b) => {
                if b.is_empty() && path.len() == 1 && form.original.get_path(path).is_none() {
                    form.value.remove_path(path);
                    view.error = None;
                } else {
                    view.note(form.set_text(path, b));
                }
            }
            Err(c) => view.error = Some(format!("{} «{c}» ({})", tl("The code page has no character"), s.encoding.name())),
        }
    }
}

fn text_of(ui: &mut Ui, s: &Session, form: &mut Form, view: &mut FormView, sig: &[u8; 4], rows: usize) {
    if let Some(p) = form.path(sig) {
        text(ui, s, form, view, &p, rows);
    }
}

/// A drop-down list of forms of `types` and the button that opens the chosen one.
pub fn choose(ui: &mut Ui, s: &mut Session, view: &mut FormView, id: &'static str, types: &[Sig], cur: Option<GlobalId>) -> Option<Option<GlobalId>> {
    // At a place of the CK's there is no room to type an ID; All Fields has it.
    if types.is_empty() && view.exact {
        ui.disable();
        layout::button_like(ui, &cur.map_or_else(|| tl("NONE").to_string(), |g| s.describe(g)));
        return None;
    }
    if view.exact && ref_pick::only_refs(types) {
        return ref_pick::button(ui, s, view, id, &Want::new(view.refs.kind, types), cur, None);
    }
    // References are too many for a list, and most have no name; any form is too much too.
    if types.is_empty() || types.iter().any(|t| matches!(&t.0, b"REFR" | b"ACHR")) {
        return typed(ui, s, view, id, types, cur);
    }
    let list = view.lists.entry(id).or_insert_with(|| forms(s, types));
    if view.exact {
        let shown = cur.map_or_else(|| tl(view.blank.unwrap_or("NONE")).to_string(), |g| Some(s.editor_id(g)).filter(|t| !t.is_empty()).unwrap_or_else(|| s.describe(g)));
        let w = ui.available_width();
        let (pick, r) = crate::batch::combo_at(ui, id, &shown, list.len(), |i| list[i].1.clone(), w);
        let pick = pick.map(|p| p.map(|i| list[i].0));
        if let Some(g) = cur {
            // The CK has no way to the form from here.
            r.context_menu(|ui| {
                if ui.button(tl("Open")).clicked() {
                    view.open = Some(g);
                    ui.close_menu();
                }
            });
        }
        return pick;
    }
    let r = form_combo(ui, id, s, cur, list);
    if let Some(g) = cur
        && ui.small_button("…").on_hover_text(tl("Open")).clicked()
    {
        view.open = Some(g);
    }
    r
}

/// The width of the small buttons after a typed form.
const SMALL: f32 = 18.0;

/// A form given by its FormID or editor ID.
pub fn typed(ui: &mut Ui, s: &mut Session, view: &mut FormView, id: &'static str, types: &[Sig], cur: Option<GlobalId>) -> Option<Option<GlobalId>> {
    let mut pick = None;
    if view.exact {
        // There is room for one line: the field shows what is chosen until something is typed in it.
        let shown = cur.map_or_else(|| tl("FormID or ID").to_string(), |g| s.describe(g));
        let wide = ui.available_width() - 2.0 * SMALL;
        let t = view.typed.entry(id).or_default();
        let r = ui.add_sized([wide, ui.available_height()], egui::TextEdit::singleline(t).hint_text(&shown)).on_hover_text(shown);
        if r.lost_focus() && !t.trim().is_empty() {
            match s.form_typed(types, t) {
                Some(g) => (pick, *t) = (Some(Some(g)), String::new()),
                None => view.error = Some(format!("{} {t}", tl("No form with the ID"))),
            }
        }
        let size = [SMALL, ui.available_height()];
        ui.add_enabled_ui(cur.is_some(), |ui| {
            if ui.add_sized(size, egui::Button::new("…")).on_hover_text(tl("Open")).clicked() {
                view.open = cur;
            }
            if ui.add_sized(size, egui::Button::new("×")).on_hover_text(tl("Clear")).clicked() {
                pick = Some(None);
            }
        });
        return pick;
    }
    ui.horizontal(|ui| {
        let t = view.typed.entry(id).or_default();
        ui.add(egui::TextEdit::singleline(t).hint_text(tl("FormID or ID")).desired_width(100.0));
        if ui.button(tl("Set")).clicked() {
            match s.form_typed(types, t) {
                Some(g) => pick = Some(Some(g)),
                None => view.error = Some(format!("{} {t}", tl("No form with the ID"))),
            }
        }
        if ref_pick::only_refs(types)
            && let Some(g) = ref_pick::button(ui, s, view, id, &Want::new(Kind::Any, types), cur, Some("Select"))
        {
            pick = Some(g);
        }
        if ui.add_enabled(cur.is_some(), egui::Button::new(tl("Clear"))).clicked() {
            pick = Some(None);
        }
        let shown = cur.map_or_else(|| format!("({})", tl("none")), |g| s.describe(g));
        if ui.add(egui::Button::new(shown).frame(false).truncate()).clicked() {
            view.open = cur;
        }
    });
    pick
}

fn link(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], types: &[Sig]) {
    let id = std::str::from_utf8(sig).unwrap_or("?");
    ui.horizontal(|ui| {
        if let Some(g) = choose(ui, s, view, id, types, form.link(sig)) {
            view.note(form.set_link(sig, g));
        }
    });
}

/// FormID and the editor ID; the label is before it.
pub fn id_row(ui: &mut Ui, s: &Session, form: &mut Form, view: &mut FormView) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(form.form.to_string()).weak());
        text_of(ui, s, form, view, b"EDID", 1);
    });
}

fn branch(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    egui::Grid::new("branch").num_columns(2).show(ui, |ui| {
        ui.label(tl("ID"));
        id_row(ui, s, form, view);
        ui.end_row();
        ui.label(tl("Quest"));
        link(ui, s, form, view, b"QNAM", &[Sig(*b"QUST")]);
        ui.end_row();
        ui.label("");
        ui.vertical(|ui| branch_flags(ui, form, view));
        ui.end_row();
        ui.label(tl("Starting Topic"));
        link(ui, s, form, view, b"SNAM", &[Sig(*b"DIAL")]);
        ui.end_row();
    });
}

/// Normal, Top-Level, Blocking and Exclusive of a branch.
pub fn branch_flags(ui: &mut Ui, form: &mut Form, view: &mut FormView) {
    let was = part(form, b"DNAM", 0, 4);
    let mut x = was;
    ui.horizontal(|ui| {
        for (bits, t) in [(0, "Normal"), (1, "Top-Level"), (2, "Blocking")] {
            if ui.radio(x & 3 == bits, tl(t)).clicked() {
                x = x & !3 | bits;
            }
        }
    });
    let mut on = x & 4 != 0;
    if ui.checkbox(&mut on, tl("Exclusive")).changed() {
        x ^= 4;
    }
    if x != was {
        set_part(form, view, b"DNAM", 0, 4, 4, x);
    }
}

fn topic(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    egui::Grid::new("topic").num_columns(2).show(ui, |ui| {
        ui.label(tl("ID"));
        id_row(ui, s, form, view);
        ui.end_row();
        ui.label(tl("Quest"));
        link(ui, s, form, view, b"QNAM", &[Sig(*b"QUST")]);
        ui.end_row();
        ui.label(tl("Branch"));
        link(ui, s, form, view, b"BNAM", &[Sig(*b"DLBR")]);
        ui.end_row();
    });
    topic_head(ui, s, form, view);
}

/// The topic's text, subtype, priority and Do all before repeating.
pub fn topic_head(ui: &mut Ui, s: &Session, form: &mut Form, view: &mut FormView) {
    ui.horizontal(|ui| {
        ui.label(tl("Subtype"));
        let code = form.bytes(b"SNAM").unwrap_or_default();
        let cur = SUBTYPES.iter().position(|t| t.2[..] == code[..]);
        let category = part(form, b"DATA", 1, 1) as u8;
        egui::ComboBox::from_id_salt("subtype").selected_text(cur.map_or("?", |i| SUBTYPES[i].0)).show_ui(ui, |ui| {
            for (i, (name, _, code)) in SUBTYPES.iter().enumerate().filter(|(_, t)| t.1 == category) {
                if ui.selectable_label(cur == Some(i), *name).clicked() && cur != Some(i) {
                    set_part(form, view, b"DATA", 2, 2, 4, i as u32);
                    view.note(form.set_bytes(b"SNAM", Some(&code[..])));
                }
            }
        });
        ui.label(tl("Priority"));
        let was = f32::from_bits(part(form, b"PNAM", 0, 4));
        let mut x = was;
        // The CK keeps only whole numbers here.
        ui.add(DragValue::new(&mut x).range(0.0..=100.0).speed(0.2).fixed_decimals(0));
        if x.to_bits() != was.to_bits() {
            set_part(form, view, b"PNAM", 0, 4, 4, x.round().to_bits());
        }
        let mut all = part(form, b"DATA", 0, 1) != 0;
        if ui.checkbox(&mut all, tl("Do all before repeating")).changed() {
            set_part(form, view, b"DATA", 0, 1, 4, u32::from(all));
        }
    });
    ui.horizontal(|ui| {
        ui.label(tl("Topic Text"));
        text_of(ui, s, form, view, b"FULL", 1);
    });
}

const EMOTIONS: [&str; 8] = ["Neutral", "Anger", "Disgust", "Fear", "Sad", "Happy", "Surprise", "Puzzled"];

fn info(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let actors = [Sig(*b"NPC_")];
    egui::Grid::new("info").num_columns(4).show(ui, |ui| {
        ui.label(tl("ID"));
        id_row(ui, s, form, view);
        ui.end_row();
        ui.label(tl("Prompt"));
        ui.scope(|ui| {
            ui.set_width(360.0);
            text_of(ui, s, form, view, b"RNAM", 1);
        });
        ui.label(tl("Speaker"));
        link(ui, s, form, view, b"ANAM", &actors);
        ui.end_row();
    });
    let flags = part(form, b"ENAM", 0, 2);
    let mut now = flags;
    ui.horizontal_wrapped(|ui| {
        for (f, t) in [
            (info_flag::GOODBYE, "Goodbye"),
            (info_flag::RANDOM, "Random"),
            (info_flag::RANDOM_END, "Random End"),
            (info_flag::SAY_ONCE, "Say Once"),
            (info_flag::ON_ACTIVATION, "On Activation"),
            (info_flag::FORCE_SUBTITLE, "Force Subtitle"),
            (info_flag::CAN_MOVE, "Can Move While Greeting"),
            (info_flag::SPENDS_FAVOR, "Spends Favor Points"),
            (info_flag::INVISIBLE_CONTINUE, "Invisible Continue"),
            (info_flag::POST_PROCESS, "Requires post-processing"),
        ] {
            let mut on = now & u32::from(f) != 0;
            if ui.checkbox(&mut on, tl(t)).changed() {
                now ^= u32::from(f);
            }
        }
        // The flag in the file says the opposite.
        let mut lip = now & u32::from(info_flag::NO_LIP) == 0;
        if ui.checkbox(&mut lip, tl("Has LIP File")).changed() {
            now ^= u32::from(info_flag::NO_LIP);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(tl("Favor Level"));
        let favor = part(form, b"CNAM", 0, 1);
        let names = ["None", "Small", "Medium", "Large"];
        egui::ComboBox::from_id_salt("favor").width(80.0).selected_text(names.get(favor as usize).map_or("?", |t| tl(t))).show_ui(ui, |ui| {
            for (i, t) in names.iter().enumerate() {
                if ui.selectable_label(favor as usize == i, tl(t)).clicked() {
                    set_part(form, view, b"CNAM", 0, 1, 1, i as u32);
                }
            }
        });
        ui.label(tl("Hours until reset"));
        // A day fills u16.
        let raw = part(form, b"ENAM", 2, 2);
        let mut hours = raw as f32 / RESET;
        if ui.add(DragValue::new(&mut hours).range(0.0..=24.0).speed(0.1).max_decimals(2)).changed() {
            set_part(form, view, b"ENAM", 2, 2, 4, (hours * RESET).min(65535.0) as u32);
        }
        let mut walk = now & u32::from(info_flag::WALK_AWAY) != 0;
        if ui.checkbox(&mut walk, tl("Walk Away")).changed() {
            now ^= u32::from(info_flag::WALK_AWAY);
        }
        ui.add_enabled_ui(walk, |ui| {
            let mut hidden = now & u32::from(info_flag::WALK_AWAY_INVISIBLE) != 0;
            if ui.checkbox(&mut hidden, tl("Walk Away Invisible In Menu")).changed() {
                now ^= u32::from(info_flag::WALK_AWAY_INVISIBLE);
            }
        });
        link(ui, s, form, view, b"TWAT", &[Sig(*b"DIAL")]);
    });
    if now != flags {
        set_part(form, view, b"ENAM", 0, 2, 4, now);
    }
    ui.separator();
    ui.columns(2, |c| {
        responses(&mut c[0], s, form, view);
        links(&mut c[1], s, form, view);
    });
    ui.separator();
    ui.strong(tl("Conditions"));
    if let Some(list) = form.list("Conditions") {
        view.conditions(ui, s, form, &list);
    }
    ui.separator();
    ui.columns(3, |c| {
        fragments::show(&mut c[0], s, form, view, Slot::InfoBegin, "Begin Fragment");
        fragments::show(&mut c[1], s, form, view, Slot::InfoEnd, "End Fragment");
        crate::scripts::list(&mut c[2], s, form, view);
    });
}

/// Units of Hours until reset in an hour; the CK drops the fraction (0.5 is 1365, 1 is 2730).
const RESET: f32 = 65535.0 / 24.0;

fn responses(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const LIST: &str = "Responses";
    let n = form.list_len(LIST);
    view.row = view.row.min(n.saturating_sub(1));
    let Some(list) = form.list(LIST) else { return };
    let at = |i: usize, k: u16| [&list[..], &[i as u16, k]].concat();
    ui.horizontal(|ui| {
        ui.strong(tl("Responses"));
        if ui.button(tl("New")).clicked() {
            // Files are named by the number, so the others keep theirs.
            let last = (0..n).filter_map(|i| form.bytes_at(&at(i, 0)).and_then(|b| b.get(12).copied())).max().unwrap_or(0);
            let r = form.list_add(LIST).and_then(|_| {
                let mut b = [0; 24];
                b[4] = 50;
                b[12] = last.saturating_add(1);
                form.set_bytes_at(&at(n, 0), &b)?;
                form.set_text(&at(n, 1), Vec::new())
            });
            view.note(r);
            view.row = n;
        }
        if ui.add_enabled(n > 0, egui::Button::new(tl("Delete"))).clicked() {
            let r = form.list_remove(LIST, view.row);
            view.note(r);
        }
    });
    let n = form.list_len(LIST);
    egui::ScrollArea::vertical().id_salt("responses").max_height(90.0).show(ui, |ui| {
        for i in 0..n {
            let t = s.form_text(form, &at(i, 1));
            let t = if t.is_empty() { tl("(empty)").to_string() } else { t };
            if ui.add(egui::Button::new(t).selected(view.row == i).frame(view.row == i).truncate()).clicked() {
                view.row = i;
            }
        }
    });
    let i = view.row;
    if i >= n {
        return;
    }
    ui.push_id(("response", i), |ui| {
        ui.label(tl("Response Text"));
        text(ui, s, form, view, &at(i, 1), 2);
        ui.label(tl("Script Notes"));
        text(ui, s, form, view, &at(i, 2), 1);
        ui.label(tl("Edits"));
        text(ui, s, form, view, &at(i, 3), 1);
        if let Some(mut b) = form.bytes_at(&at(i, 0)).filter(|b| b.len() >= 21) {
            let was = b.clone();
            ui.horizontal(|ui| {
                ui.label(tl("Emotion"));
                let e = usize::from(b[0]);
                egui::ComboBox::from_id_salt("emotion").width(90.0).selected_text(EMOTIONS.get(e).map_or("?", |t| tl(t))).show_ui(ui, |ui| {
                    for (k, t) in EMOTIONS.iter().enumerate() {
                        if ui.selectable_label(k == e, tl(t)).clicked() {
                            b[0] = k as u8;
                        }
                    }
                });
                ui.add(DragValue::new(&mut b[4]).range(0..=100));
                let mut on = b[20] != 0;
                if ui.checkbox(&mut on, tl("Use Emotion Animation")).changed() {
                    b[20] = u8::from(on);
                }
                ui.label(RichText::new(format!("№ {}", b[12])).weak()).on_hover_text(tl("The number in the names of voice files"));
            });
            ui.horizontal(|ui| {
                ui.label(tl("Sound"));
                let cur = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
                if let Some(g) = choose(ui, s, view, "sound", &[Sig(*b"SNDR")], Some(GlobalId(cur)).filter(|g| g.0 != 0)) {
                    b[16..20].copy_from_slice(&g.map_or(0, |g| g.0).to_le_bytes());
                }
            });
            if b != was {
                view.note(form.set_bytes_at(&at(i, 0), &b));
            }
        }
        for (k, id, t) in [(4, "speaker_idle", "Speaker Idle"), (5, "listener_idle", "Listener Idle")] {
            ui.horizontal(|ui| {
                ui.label(tl(t));
                let p = at(i, k);
                let cur = form.bytes_at(&p).and_then(|b| Some(GlobalId(u32::from_le_bytes(b.get(..4)?.try_into().ok()?)))).filter(|g| g.0 != 0);
                match choose(ui, s, view, id, &[Sig(*b"IDLE")], cur) {
                    Some(Some(g)) => view.note(form.set_bytes_at(&p, &g.0.to_le_bytes())),
                    Some(None) => {
                        form.value.remove_path(&p);
                    }
                    None => {}
                }
            });
        }
    });
}

fn links(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    ui.strong(tl("Link To"));
    let mut gone = None;
    for (i, g) in form.links("Link To").into_iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button("✖").on_hover_text(tl("Remove")).clicked() {
                gone = Some(i);
            }
            if ui.add(egui::Button::new(s.describe(g)).frame(false).truncate()).double_clicked() {
                view.open = Some(g);
            }
        });
    }
    if let Some(i) = gone {
        view.note(form.list_remove("Link To", i));
    }
    ui.horizontal(|ui| {
        ui.label(tl("Add"));
        if let Some(Some(g)) = choose(ui, s, view, "add_link", &[Sig(*b"DIAL")], None) {
            view.note(form.add_link("Link To", g));
        }
    });
    ui.add_space(6.0);
    ui.strong(tl("Share Response Data From Info"));
    if !view.lists.contains_key("shared") {
        // Infos have no editor IDs as a rule: the ones to share lie in topics of subtype SharedInfo.
        let talk = s.talk();
        let topics = talk.topics.values().filter(|t| SUBTYPES[t.subtype as usize].2 == b"IDAT");
        let mut v: Choices = topics
            .flat_map(|t| &t.infos)
            .map(|&i| {
                let r = s.talk_info(i);
                (i, format!("{} {}", r.edid, r.text.replace('\n', " ")).trim().to_string())
            })
            .collect();
        v.sort_by_cached_key(|(_, t)| t.to_lowercase());
        view.lists.insert("shared", v);
    }
    ui.horizontal(|ui| {
        if let Some(g) = choose(ui, s, view, "shared", &[], form.link(b"DNAM")) {
            view.note(form.set_link(b"DNAM", g));
        }
    });
    ui.add_space(6.0);
    ui.strong(tl("Audio Output Override"));
    link(ui, s, form, view, b"ONAM", &[Sig(*b"SOPM")]);
}
