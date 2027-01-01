//! The window of a scene (docs/ck/form-windows.md#сцена): the board where the phases are columns, the actors rows and the
//! actions boxes, and what the dialogs of phases, actions and actors edit.

use eframe::egui::{self, Align, Color32, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use openck_model::{Item, Path};
use openck_plugins::GlobalId;
use openck_session::compile::vmad::Fragments;
use openck_session::{Form, Session, SessionNames, Slot};

use crate::columns::{left, mid};
use crate::forms::FormView;
use crate::fragments;
use crate::i18n::tl;
use crate::layout::{self, button, conditions_in, dialog_begin, dialog_now, element, free, inside, label_in, radio, tick};
use crate::list_box::{self, Can, Col};
use crate::quest::{new_action, new_actor, new_phase, put};
use crate::scene_dialogs as dialogs;

type Place = Option<(Path, &'static str)>;

pub const ACTION: &str = "scene action";
pub const PHASE: &str = "scene phase";
/// The scene checks its conditions again and again.
pub fn repeats(form: &Form, _: &FormView) -> bool {
    form.bytes(b"FNAM").is_some_and(|b| b.first().is_some_and(|x| x >> 3 & 1 == 1))
}

const TAB: &str = "scene phase tab";
const ZOOM: &str = "scene zoom";
const INFO: &str = "scene info";
/// The kinds of actions by their numbers.
const DIALOGUE: i64 = 0;
const PACKAGE: i64 = 1;

const HEAD: f32 = 34.0;
const NAMES: f32 = 110.0;
const LANE: f32 = 46.0;

thread_local! {
    /// The action of Copy Action: its subrecords with paths from the action itself.
    static CLIP: std::cell::RefCell<Vec<Item>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn num(form: &Form, el: &[u16], name: &str) -> Option<i64> {
    crate::quest::number(form, &inside(form, el, name)?)
}

fn rows(form: &Form, list: &str) -> Vec<Path> {
    let Some(at) = form.list(list) else { return Vec::new() };
    (0..form.value.element_count(&at)).map(|i| element(form, &at, i)).collect()
}

fn kind(form: &Form, action: &[u16]) -> i64 {
    crate::quest::number(form, &[action, &[0]].concat()).unwrap_or(-1)
}

fn name_of(view: &FormView, id: i64) -> String {
    match view.aliases.iter().find(|a| a.0 == id) {
        Some(a) => a.1.clone(),
        None if id < 0 => tl("NONE").to_string(),
        None => format!("#{id}"),
    }
}

fn text(s: &Session, form: &Form, el: &[u16], name: &str) -> String {
    inside(form, el, name).map(|p| s.form_text(form, &p)).unwrap_or_default()
}

/// The part of an action that its kind has.
fn special(form: &Form, action: &[u16], name: &str) -> Option<Path> {
    let p = inside(form, action, "Type Specific Action")?;
    inside(form, &[&p[..], &[kind(form, action) as u16]].concat(), name)
}

fn chosen(form: &Form, view: &FormView, list: &'static str, key: &'static str) -> Option<Path> {
    let at = form.list(list)?;
    let i = view.row_of(key);
    (i < form.value.element_count(&at)).then(|| element(form, &at, i))
}

fn action(form: &Form, view: &FormView) -> Option<Path> {
    chosen(form, view, "Actions", ACTION)
}

fn phase(form: &Form, view: &FormView) -> Option<Path> {
    chosen(form, view, "Phases", PHASE)
}

/// What an action does, for its box.
fn about(s: &Session, form: &Form, view: &FormView, a: &[u16]) -> String {
    let what = match kind(form, a) {
        DIALOGUE => match form_at(form, special(form, a, "Topic")) {
            Some(t) => {
                // The topics of scenes have no names: what is said tells them apart; Show all text is of the record.
                let all = form.bytes(b"FNAM").is_some_and(|b| b.first().is_some_and(|x| x >> 2 & 1 == 1));
                let lines = view.lines.iter().flatten().find(|x| x.0 == t).map(|x| &x.1[..]).unwrap_or_default();
                let lines = if all { lines } else { &lines[..lines.len().min(1)] };
                if lines.is_empty() { s.editor_id(t) } else { lines.join("\n") }
            }
            None => tl("Dialogue").to_string(),
        },
        PACKAGE => {
            let v: Vec<String> = packages(form, a).iter().map(|g| s.editor_id(*g)).collect();
            if v.is_empty() { tl("Package").to_string() } else { v.join(", ") }
        }
        _ => format!("{} ({} s)", tl("Timer"), special(form, a, "Duration (Seconds)").and_then(|p| layout::float_at(form, &p, "")).unwrap_or(0.0)),
    };
    let name = text(s, form, a, "Name");
    if name.is_empty() { what } else { format!("{name}\n{what}") }
}

fn form_at(form: &Form, p: Option<Path>) -> Option<GlobalId> {
    let b = form.bytes_at(&p?)?;
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?)).filter(|x| *x != 0).map(GlobalId)
}

fn packages(form: &Form, a: &[u16]) -> Vec<GlobalId> {
    let Some(list) = special(form, a, "Packages") else { return Vec::new() };
    (0..form.value.element_count(&list)).filter_map(|i| form_at(form, Some([&element(form, &list, i)[..], &[0]].concat()).filter(|p| form.bytes_at(p).is_some()).or(Some(element(form, &list, i))))).collect()
}

fn conditions_text(s: &Session, form: &Form, el: &[u16], name: &str) -> String {
    let list = inside(form, el, name).and_then(|p| conditions_in(form, p)).and_then(|p| form.conditions_at(&p)).unwrap_or_default();
    let names = SessionNames::new(s, None);
    list.iter().map(|c| c.to_text(&names)).collect::<Vec<_>>().join("\n")
}

// ---- What a change of the phases takes with it ----

/// The numbers of phases in actions and fragments after phase `at` came in or went away; actions of that phase alone go.
fn phases_moved(form: &mut Form, view: &mut FormView, at: i64, came: bool) {
    let d = if came { 1 } else { -1 };
    for i in (0..rows(form, "Actions").len()).rev() {
        let a = rows(form, "Actions")[i].clone();
        let (Some(from), Some(to)) = (num(form, &a, "Start Phase"), num(form, &a, "End Phase")) else { continue };
        if !came && from == at && to == at {
            drop_action(form, view, i);
            continue;
        }
        let start = if came && from >= at || !came && from > at { from + d } else { from };
        let end = if to >= at { to + d } else { to };
        put(form, &a, "Start Phase", start as u32);
        put(form, &a, "End Phase", end.max(start) as u32);
    }
    let move_to = |x: u32| -> Option<u32> {
        let x = i64::from(x);
        let to = if came && x >= at || !came && x > at { x + d } else { x };
        (came || x != at).then_some(to as u32)
    };
    view.drafts.retain_mut(|f| {
        let Slot::Phase { phase, on_completion } = f.slot else { return true };
        let to = move_to(phase);
        if let Some(phase) = to {
            f.slot = Slot::Phase { phase, on_completion };
        }
        to.is_some()
    });
    let Ok(mut v) = form.vmad() else { return };
    let Some(Fragments::Scene(x)) = &mut v.fragments else { return };
    let was = x.phases.clone();
    x.phases.retain_mut(|f| {
        // The fragment of a timer has the number of its action.
        if f.flags == 0 {
            return true;
        }
        let to = move_to(f.phase);
        f.phase = to.unwrap_or(f.phase);
        to.is_some()
    });
    if x.phases != was {
        view.note(form.set_vmad(&v));
    }
}

fn insert_phase(form: &mut Form, view: &mut FormView, at: usize) {
    let Some(list) = form.list("Phases") else { return };
    let n = form.value.element_count(&list);
    let Ok(el) = form.value.add(&openck_model::Addable::Element(list.clone())) else { return };
    new_phase(form, &el, 0);
    for i in (at..n).rev() {
        form.swap_elements(&list, i);
    }
    if at < n {
        phases_moved(form, view, at as i64, true);
    }
    view.rows.insert(PHASE, at);
}

fn drop_phase(form: &mut Form, view: &mut FormView, at: usize) {
    let Some(list) = form.list("Phases") else { return };
    if form.value.remove_member(&[&list[..], &[at as u16]].concat()).is_ok() {
        phases_moved(form, view, at as i64, false);
    }
}

/// An action goes with the fragment of its timer.
fn drop_action(form: &mut Form, view: &mut FormView, i: usize) {
    if let Some(slot @ Slot::Timer { action }) = timer_at(form, i) {
        view.drafts.retain(|d| d.slot != slot);
        if let Ok(mut v) = form.vmad()
            && let Some(Fragments::Scene(x)) = &mut v.fragments
        {
            let n = x.phases.len();
            x.phases.retain(|f| f.flags != 0 || f.phase != action);
            if x.phases.len() != n {
                view.note(form.set_vmad(&v));
            }
        }
    }
    if let Some(list) = form.list("Actions") {
        let _ = form.value.remove_member(&[&list[..], &[i as u16]].concat());
    }
}

fn timer_at(form: &Form, i: usize) -> Option<Slot> {
    num(form, rows(form, "Actions").get(i)?, "Index").map(|x| Slot::Timer { action: x as u32 })
}

pub fn timer_code(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(slot) = timer_at(form, view.row_of(ACTION)) else { return };
    free(ui, view, |ui, view| fragments::show(ui, s, form, view, slot, "Papyrus Fragment"));
}

fn action_of(form: &Form, id: i64) -> Option<usize> {
    rows(form, "Actions").iter().position(|a| num(form, a, "Actor ID") == Some(id))
}

/// "Yes" to the question about an actor: its first action goes; whether to ask again. The CK asks about every action,
/// "No" keeps the rest with the actor, and the actor goes after the last one.
fn drop_of_actor(form: &mut Form, view: &mut FormView, id: i64) -> bool {
    if let Some(i) = action_of(form, id) {
        drop_action(form, view, i);
    }
    let more = action_of(form, id).is_some();
    if !more {
        drop_actor(form, id);
    }
    more
}

fn drop_actor(form: &mut Form, id: i64) {
    if let (Some(list), Some(i)) = (form.list("Actors"), actors(form).iter().position(|x| *x == id)) {
        let _ = form.value.remove_member(&[&list[..], &[i as u16]].concat());
    }
}

fn actors(form: &Form) -> Vec<i64> {
    rows(form, "Actors").iter().filter_map(|a| num(form, a, "Actor ID")).collect()
}

fn add_actor(form: &mut Form, id: i64) {
    let Some(list) = form.list("Actors") else { return };
    if let Ok(el) = form.value.add(&openck_model::Addable::Element(list)) {
        new_actor(form, &el, 0);
        put(form, &el, "Actor ID", id as u32);
    }
}

fn add_action(form: &mut Form, view: &mut FormView, kind: usize, actor: i64, phase: usize) {
    let Some(list) = form.list("Actions") else { return };
    dialog_begin(form, view, ACTION);
    let Ok(el) = form.value.add(&openck_model::Addable::Element(list)) else { return };
    new_action(form, &el, kind);
    set_place(form, &el, actor, phase);
    view.rows.insert(ACTION, usize::from(*el.last().unwrap()));
}

fn set_place(form: &mut Form, el: &[u16], actor: i64, phase: usize) {
    put(form, el, "Actor ID", actor as u32);
    put(form, el, "Start Phase", phase as u32);
    put(form, el, "End Phase", phase as u32);
}

fn copy_action(form: &Form, el: &[u16]) {
    let own = |it: &Item| match it {
        Item::Sub { path, value } if path.starts_with(el) => Some(Item::Sub { path: path[el.len()..].to_vec(), value: value.clone() }),
        _ => None,
    };
    CLIP.set(form.value.items.iter().filter_map(own).collect());
}

/// The copy of an action of dialogue gets a topic of its own with copies of the infos.
fn paste_action(s: &mut Session, form: &mut Form, view: &mut FormView, actor: i64, phase: usize) {
    let clip = CLIP.with_borrow(Vec::clone);
    let Some(list) = form.list("Actions") else { return };
    let (Some(k), Ok(el)) = (clip_kind(), form.value.add(&openck_model::Addable::Element(list))) else { return };
    new_action(form, &el, k);
    for it in clip {
        let Item::Sub { path, value } = it else { continue };
        let _ = form.value.set_path(&[&el[..], &path].concat(), value);
    }
    let id = form.bytes(b"INAM").and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes);
    put(form, &el, "Index", id);
    set_place(form, &el, actor, phase);
    if let Some(p) = special(form, &el, "Topic")
        && let Some(from) = form_at(form, Some(p.clone()))
    {
        // Pasted into a scene of another quest it still says the same.
        let made = own_topic(s, form, &p, |s, quest| s.scene_topic(quest, Some(from)));
        if let Err(e) = made {
            view.note(form.set_bytes_at(&p, &[0; 4]));
            view.fail(e);
        }
        view.lines = None;
    }
    view.rows.insert(ACTION, usize::from(*el.last().unwrap()));
}

/// Two actions of one kind and one actor in the same phase: the CK does not let them be.
fn overlaps(form: &Form, i: usize) -> bool {
    let all: Vec<_> = rows(form, "Actions")
        .iter()
        .map(|a| (kind(form, a), num(form, a, "Actor ID"), num(form, a, "Start Phase"), num(form, a, "End Phase")))
        .collect();
    let Some(a) = all.get(i) else { return false };
    all.iter().enumerate().any(|(k, b)| k != i && (a.0, a.1) == (b.0, b.1) && a.2 <= b.3 && b.2 <= a.3)
}

// ---- The board ----

fn zoom(view: &FormView) -> f32 {
    view.rows.get(ZOOM).map_or(1.0, |z| *z as f32 / 100.0)
}

fn zoom_by(ui: &mut Ui, view: &mut FormView, text: &str, d: f32) {
    if button(ui, text).clicked() {
        view.rows.insert(ZOOM, ((zoom(view) * 100.0 + d) as usize).clamp(30, 200));
    }
}

pub fn zoom_in(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    zoom_by(ui, view, "+", 10.0);
}

pub fn zoom_out(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    zoom_by(ui, view, "-", -10.0);
}

enum Do {
    /// The choice of actors.
    Actors,
    Phase(usize),
    Action(usize, i64, usize),
    Paste(i64, usize),
    Copy(usize),
    EditAction(usize),
    EditPhase(usize),
    DropAction(usize),
    DropPhase(usize),
    DropActor(i64),
}

/// Actions of an actor in a phase by their kinds: a second one of a kind has no place there.
fn kinds_at(form: &Form, actor: i64, phase: usize) -> [bool; 3] {
    let mut out = [false; 3];
    for a in rows(form, "Actions") {
        let at = |n| num(form, &a, n).unwrap_or(-1);
        if at("Actor ID") == actor && (at("Start Phase")..=at("End Phase")).contains(&(phase as i64))
            && let Some(x) = usize::try_from(kind(form, &a)).ok().and_then(|k| out.get_mut(k))
        {
            *x = true;
        }
    }
    out
}

/// The kind of the action of Copy Action.
fn clip_kind() -> Option<usize> {
    CLIP.with_borrow(|c| {
        c.iter().find_map(|it| match it {
            Item::Sub { path, value: openck_model::Value::Int(x) } if path[..] == [0] => Some(*x as usize),
            _ => None,
        })
    })
}

/// Scene Popup: what is under the pointer decides what is grey, as in the CK.
fn popup(ui: &mut Ui, form: &Form, action: Option<usize>, phase: Option<usize>, actor: Option<i64>) -> Option<Do> {
    let mut out = None;
    // An action, the head of a phase or an actor: not the place where they cross.
    let object = action.is_some() || phase.is_some() != actor.is_some();
    let mut item = |ui: &mut Ui, on: bool, t: &'static str, d: Do| {
        if ui.add_enabled(on, egui::Button::new(tl(t))).clicked() {
            out = Some(d);
            ui.close_menu();
        }
    };
    item(ui, !object, "New Actor", Do::Actors);
    item(ui, !object, "Add Phase at End", Do::Phase(usize::MAX));
    item(ui, phase.is_some() && actor.is_none(), "Insert Phase Before", Do::Phase(phase.unwrap_or(0)));
    ui.separator();
    let place = actor.zip(phase);
    let (a, p) = place.unwrap_or_default();
    let taken = kinds_at(form, a, p);
    ui.add_enabled_ui(place.is_some(), |ui| {
        ui.menu_button(tl("New Action"), |ui| {
            for (k, t) in ["Dialogue", "Package", "Timer"].into_iter().enumerate() {
                item(ui, !taken[k], t, Do::Action(k, a, p));
            }
        });
    });
    ui.separator();
    item(ui, action.is_some(), "Copy Action", Do::Copy(action.unwrap_or(0)));
    item(ui, action.is_none() && place.is_some() && clip_kind().is_some_and(|k| taken.get(k) == Some(&false)), "Paste Action", Do::Paste(a, p));
    ui.separator();
    match (action, actor, phase) {
        (Some(i), ..) => {
            item(ui, true, "Edit", Do::EditAction(i));
            item(ui, true, "Remove", Do::DropAction(i));
        }
        (None, None, Some(p)) => {
            item(ui, true, "Edit", Do::EditPhase(p));
            item(ui, true, "Remove", Do::DropPhase(p));
        }
        (None, Some(a), None) => item(ui, true, "Remove", Do::DropActor(a)),
        _ => {}
    }
    out
}

pub fn board(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let whole = ui.max_rect();
    let v = ui.visuals().clone();
    let edge = v.widgets.inactive.bg_stroke;
    ui.painter().rect(whole, 0.0, v.extreme_bg_color, edge, egui::StrokeKind::Inside);
    let editable = form.editable;
    let open = view.open;
    let mut todo = None;
    let mut inner = ui.new_child(UiBuilder::new().id_salt("board").max_rect(whole.shrink(1.0)).layout(egui::Layout::top_down(Align::Min)));
    egui::ScrollArea::both().auto_shrink([false, false]).show(&mut inner, |ui| todo = draw(ui, s, form, view));
    if let Some(d) = todo.filter(|_| editable) {
        run(s, form, view, d);
    }
    if let Some(a) = action(form, view) {
        let d = match kind(form, &a) {
            DIALOGUE => dialogs::DIALOGUE,
            PACKAGE => dialogs::PACKAGE,
            _ => dialogs::TIMER,
        };
        dialog_now(ui, s, form, view, ACTION, d, open);
    }
    dialog_now(ui, s, form, view, PHASE, dialogs::PHASE, open);
    dialog_now(ui, s, form, view, "Scene Data", dialogs::DATA, open);
    dialog_now(ui, s, form, view, "Actor Behavior", dialogs::BEHAVIOR, open);
    dialog_now(ui, s, form, view, "Actor Flags", dialogs::ACTOR_FLAGS, open);
    ask(ui, form, view);
    if view.rows.contains_key(ACTORS)
        && let Some(new) = crate::scene_list::actors(ui, view, &actors(form))
    {
        view.rows.remove(ACTORS);
        new.into_iter().for_each(|id| add_actor(form, id));
    }
}

const SURE: &str = "scene remove";
const ACTORS: &str = "scene actors";

/// What goes with a phase or an actor is asked about first.
fn run(s: &mut Session, form: &mut Form, view: &mut FormView, d: Do) {
    match d {
        Do::Actors => _ = view.rows.insert(ACTORS, 0),
        Do::Phase(at) => insert_phase(form, view, at.min(rows(form, "Phases").len())),
        Do::Action(k, a, p) => add_action(form, view, k, a, p),
        Do::Paste(a, p) => paste_action(s, form, view, a, p),
        Do::Copy(i) => copy_action(form, &rows(form, "Actions")[i]),
        Do::EditAction(i) => {
            view.rows.insert(ACTION, i);
            view.rows.insert(INFO, 0);
            dialog_begin(form, view, ACTION);
        }
        Do::EditPhase(i) => {
            view.rows.insert(PHASE, i);
            view.rows.insert(TAB, 0);
            dialog_begin(form, view, PHASE);
        }
        Do::DropAction(i) => _ = view.rows.insert(SURE, i * 3),
        Do::DropPhase(i) => {
            let alone = |a: &Path| [num(form, a, "Start Phase"), num(form, a, "End Phase")] == [Some(i as i64); 2];
            if rows(form, "Actions").iter().any(alone) {
                view.rows.insert(SURE, i * 3 + 1);
            } else {
                drop_phase(form, view, i);
            }
        }
        Do::DropActor(id) => {
            if action_of(form, id).is_some() {
                view.rows.insert(SURE, id as usize * 3 + 2);
            } else {
                drop_actor(form, id);
            }
        }
    }
}

fn ask(ui: &mut Ui, form: &mut Form, view: &mut FormView) {
    let Some(&x) = view.rows.get(SURE) else { return };
    let mut end = None;
    let shut = crate::look::dialog_of(ui.ctx(), "scene ask", tl("Please verify"), None, |ui| {
        ui.label(tl(["Remove action?", "This will remove all associated actions. Continue?", "This will cause the deletion of one or more actions. Continue?"][x % 3]));
        ui.add_space(8.0);
        crate::look::buttons(ui, |ui| {
            if crate::look::push(ui, "Yes").clicked() {
                end = Some(true);
            }
            if crate::look::push(ui, "No").clicked() {
                end = Some(false);
            }
        });
    });
    if end == Some(true) {
        match x % 3 {
            0 => drop_action(form, view, x / 3),
            1 => drop_phase(form, view, x / 3),
            _ if drop_of_actor(form, view, (x / 3) as i64) => return,
            _ => {}
        }
    }
    if end.is_some() || shut {
        view.rows.remove(SURE);
    }
}

fn wrapped(ui: &Ui, rect: Rect, text: &str, color: Color32, center: bool) {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), egui::TextStyle::Body.resolve(ui.style()), color, rect.width());
    job.wrap.max_rows = ((rect.height() / 13.0) as usize).max(1);
    job.wrap.break_anywhere = false;
    job.halign = if center { Align::Center } else { Align::Min };
    let g = ui.fonts(|f| f.layout_job(job));
    let x = if center { rect.center().x } else { rect.left() };
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(pos2(x, rect.center().y - g.size().y / 2.0).round(), g, color);
}

/// What of a box is pulled.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    All,
    Left,
    Right,
}

const EDGE: f32 = 6.0;

impl Grip {
    fn of(b: Rect, at: egui::Pos2) -> Grip {
        // In a narrow box there is still something to move it by.
        let edge = EDGE.min(b.width() / 4.0);
        if at.x < b.left() + edge {
            Grip::Left
        } else if at.x > b.right() - edge {
            Grip::Right
        } else {
            Grip::All
        }
    }

    fn pulled(self, b: Rect, d: egui::Vec2) -> Rect {
        match self {
            Grip::All => b.translate(d),
            Grip::Left => b.with_min_x((b.left() + d.x).min(b.right() - EDGE * 2.0)),
            Grip::Right => b.with_max_x((b.right() + d.x).max(b.left() + EDGE * 2.0)),
        }
    }
}

/// Where a box let go of lies: the row and the first and the last phase. The rule of the CK: the last row that begins
/// above the box, the last phase that begins to the left of it, the last one it covers a quarter of.
fn landed(b: Rect, x: &[f32], y: &[f32]) -> (usize, usize, usize) {
    let last = |v: &[f32], f: &dyn Fn(usize) -> bool| (0..v.len().saturating_sub(1)).rev().find(|i| f(*i)).unwrap_or(0);
    let row = last(y, &|i| y[i] < b.top());
    let from = last(x, &|i| x[i] < b.left());
    let to = last(x, &|i| x[i] + (x[i + 1] - x[i]) * 0.25 < b.right());
    (row, from, to.max(from))
}

/// Put an action elsewhere; over another one of its kind it stays where it was, without a word, as in the CK.
fn move_action(form: &mut Form, i: usize, actor: i64, from: usize, to: usize) {
    let Some(a) = rows(form, "Actions").get(i).cloned() else { return };
    let was = form.clone();
    for (name, x) in [("Actor ID", actor as u32), ("Start Phase", from as u32), ("End Phase", to as u32)] {
        put(form, &a, name, x);
    }
    if overlaps(form, i) && !overlaps(&was, i) {
        *form = was;
    }
}

fn draw(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) -> Option<Do> {
    let mut todo = None;
    let z = zoom(view);
    if view.lines.is_none() {
        let topics: Vec<GlobalId> = rows(form, "Actions").iter().filter(|a| kind(form, a) == DIALOGUE).filter_map(|a| form_at(form, special(form, a, "Topic"))).collect();
        view.lines = Some(if topics.is_empty() { Vec::new() } else { s.lines_of(&topics) });
    }
    let phases = rows(form, "Phases");
    let mut ids = actors(form);
    let boxes: Vec<_> = rows(form, "Actions")
        .iter()
        .map(|a| (num(form, a, "Actor ID").unwrap_or(-1), num(form, a, "Start Phase").unwrap_or(0) as usize, num(form, a, "End Phase").unwrap_or(0) as usize, a.clone()))
        .collect();
    // An action of nobody still has a row.
    for b in &boxes {
        if !ids.contains(&b.0) {
            ids.push(b.0);
        }
    }
    // Actions of one actor at the same time lie one under another.
    let mut lanes: Vec<Vec<usize>> = vec![Vec::new(); ids.len()];
    let mut place = vec![(0, 0); boxes.len()];
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by_key(|i| boxes[*i].1);
    for i in order {
        let r = ids.iter().position(|x| *x == boxes[i].0).unwrap();
        let lane = lanes[r].iter().position(|end| *end < boxes[i].1).unwrap_or(lanes[r].len());
        if lane == lanes[r].len() {
            lanes[r].push(0);
        }
        lanes[r][lane] = boxes[i].2;
        place[i] = (r, lane);
    }
    let mut x = vec![NAMES];
    for p in &phases {
        let w = num(form, p, "Editor Width").unwrap_or(200).clamp(40, 2000) as f32;
        x.push(x.last().unwrap() + w * z);
    }
    let mut y = vec![HEAD];
    for l in &lanes {
        y.push(y.last().unwrap() + l.len().max(1) as f32 * LANE * z.max(0.6) + 6.0);
    }
    let size = vec2(*x.last().unwrap() + 40.0, *y.last().unwrap() + 40.0).max(ui.available_size());
    let (all, back) = ui.allocate_exact_size(size, Sense::click());
    let o = all.min;
    let v = ui.visuals().clone();
    let (color, line) = (v.widgets.inactive.fg_stroke.color, v.widgets.inactive.bg_stroke);
    back.context_menu(|ui| todo = popup(ui, form, None, None, None).or(todo.take()));
    let (top, bottom) = crate::look::header(v.dark_mode);
    for (i, p) in phases.iter().enumerate() {
        let head = Rect::from_min_max(o + vec2(x[i], 0.0), o + vec2(x[i + 1], HEAD));
        let r = ui.interact(head, ui.id().with(("phase", i)), Sense::click());
        ui.painter().add(crate::look::shade(head, top, bottom));
        if view.rows.get(PHASE) == Some(&i) {
            ui.painter().rect_filled(head, 0.0, v.selection.bg_fill.gamma_multiply(0.5));
        }
        ui.painter().rect_stroke(head, 0.0, line, egui::StrokeKind::Inside);
        let (name, start, end) = (text(s, form, p, "Name"), conditions_text(s, form, p, "Start Conditions"), conditions_text(s, form, p, "Completion Conditions"));
        let marks = [(&start, " S"), (&end, " C")].iter().filter(|m| !m.0.is_empty()).map(|m| m.1).collect::<String>();
        let title = format!("{} {}{}{marks}", tl("Phase"), i + 1, if name.is_empty() { String::new() } else { format!(": {name}") });
        wrapped(ui, head.shrink2(vec2(6.0, 2.0)), &title, color, true);
        let mut hint = Vec::new();
        for (t, c) in [("Start condition", &start), ("Completion condition", &end)] {
            if !c.is_empty() {
                hint.push(format!("{}:\n{c}", tl(t)));
            }
        }
        let r = if hint.is_empty() { r } else { r.on_hover_text(hint.join("\n")) };
        if r.clicked() {
            view.rows.insert(PHASE, i);
        }
        if r.double_clicked() {
            todo = Some(Do::EditPhase(i));
        }
        r.context_menu(|ui| todo = popup(ui, form, None, Some(i), None).or(todo.take()));
        ui.painter().vline(o.x + x[i + 1], (o.y + HEAD)..=(o.y + y[y.len() - 1]), line);
        // The edge of a phase is pulled: its width is kept in the record.
        let grip = Rect::from_center_size(pos2(o.x + x[i + 1], head.center().y), vec2(6.0, HEAD));
        let g = ui.interact(grip, ui.id().with(("phase edge", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if let (true, Some(at)) = (g.dragged() && form.editable, g.interact_pointer_pos()) {
            put(form, p, "Editor Width", ((at.x - o.x - x[i]) / z).clamp(40.0, 2000.0) as u32);
        }
    }
    for (r, id) in ids.iter().enumerate() {
        let names = Rect::from_min_max(o + vec2(0.0, y[r]), o + vec2(NAMES, y[r + 1]));
        let hit = ui.interact(names, ui.id().with(("actor", r)), Sense::click());
        ui.painter().rect(names, 0.0, v.widgets.inactive.weak_bg_fill, line, egui::StrokeKind::Inside);
        wrapped(ui, names.shrink(5.0), &name_of(view, *id), color, false);
        hit.context_menu(|ui| todo = popup(ui, form, None, None, Some(*id)).or(todo.take()));
        for i in 0..phases.len() {
            let cell = Rect::from_min_max(o + vec2(x[i], y[r]), o + vec2(x[i + 1], y[r + 1]));
            let hit = ui.interact(cell, ui.id().with(("cell", r, i)), Sense::click());
            hit.context_menu(|ui| todo = popup(ui, form, None, Some(i), Some(*id)).or(todo.take()));
        }
        ui.painter().hline((o.x)..=(o.x + x[x.len() - 1]), o.y + y[r + 1], line);
    }
    let (mut ghost, mut moved) = (None, None);
    for (i, (id, from, to, a)) in boxes.iter().enumerate() {
        let (r, lane) = place[i];
        let last = x.len() - 1;
        let h = LANE * z.max(0.6);
        let top = y[r] + 3.0 + lane as f32 * h;
        let b = Rect::from_min_max(o + vec2(x[(*from).min(last)] + 4.0, top + 2.0), o + vec2(x[(to + 1).min(last)] - 4.0, top + h - 2.0));
        if b.width() < 4.0 {
            continue;
        }
        let hit = ui.interact(b, ui.id().with(("action", i)), if form.editable { Sense::click_and_drag() } else { Sense::click() });
        let fill = match (kind(form, a), v.dark_mode) {
            (DIALOGUE, true) => Color32::from_rgb(56, 74, 96),
            (DIALOGUE, false) => Color32::from_rgb(205, 222, 245),
            (PACKAGE, true) => Color32::from_rgb(60, 84, 60),
            (PACKAGE, false) => Color32::from_rgb(210, 236, 206),
            (_, true) => Color32::from_rgb(98, 82, 48),
            (_, false) => Color32::from_rgb(248, 232, 196),
        };
        if form.editable {
            let pulling = ui.id().with("pulled action");
            if hit.drag_started_by(egui::PointerButton::Primary)
                && let Some(at) = ui.input(|i| i.pointer.press_origin())
            {
                ui.data_mut(|d| d.insert_temp(pulling, (Grip::of(b, at), at)));
                view.rows.insert(ACTION, i);
            }
            let held = ui.data(|d| d.get_temp::<(Grip, egui::Pos2)>(pulling)).filter(|_| hit.dragged() || hit.drag_stopped());
            let grip = held.map(|h| h.0).or_else(|| hit.hover_pos().map(|p| Grip::of(b, p)));
            if grip.is_some_and(|g| g != Grip::All) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if let Some(((g, start), now)) = held.zip(hit.interact_pointer_pos()) {
                let to = g.pulled(b, now - start);
                if hit.drag_stopped() {
                    ui.data_mut(|d| d.remove::<(Grip, egui::Pos2)>(pulling));
                    let (row, first, end) = landed(to.translate(-o.to_vec2()), &x, &y);
                    if let Some(actor) = ids.get(row) {
                        moved = Some((i, *actor, first, end));
                    }
                } else {
                    ghost = Some(to);
                }
            }
        }
        let on = view.rows.get(ACTION) == Some(&i);
        let ring = if on { egui::Stroke::new(1.5_f32, v.selection.stroke.color) } else { line };
        ui.painter().rect(b, 0.0, fill, ring, egui::StrokeKind::Inside);
        wrapped(ui, b.shrink2(vec2(5.0, 2.0)), &about(s, form, view, a), color, true);
        if hit.clicked() {
            view.rows.insert(ACTION, i);
        }
        if hit.double_clicked() {
            todo = Some(Do::EditAction(i));
        }
        let hit = hit.on_hover_text(about(s, form, view, a));
        hit.context_menu(|ui| todo = popup(ui, form, Some(i), Some(*from), Some(*id)).or(todo.take()));
    }
    if let Some(r) = ghost {
        let c = v.selection.bg_fill;
        ui.painter().rect(r, 0.0, c.gamma_multiply(0.35), egui::Stroke::new(1.5_f32, c), egui::StrokeKind::Inside);
    }
    if let Some((i, actor, from, to)) = moved {
        move_action(form, i, actor, from, to);
    }
    todo
}

fn opens(ui: &mut Ui, form: &Form, view: &mut FormView, text: &'static str, key: &'static str) {
    if button(ui, tl(text)).clicked() {
        dialog_begin(form, view, key);
    }
}

pub fn edit_data(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    opens(ui, form, view, "Edit Data", "Scene Data");
}

pub fn edit_behavior(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    opens(ui, form, view, "Edit Actor Behavior", "Actor Behavior");
}

pub fn edit_flags(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    opens(ui, form, view, "Edit Actor Flags", "Actor Flags");
}

// ---- The dialogs ----

pub fn begin(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    free(ui, view, |ui, view| fragments::show(ui, s, form, view, Slot::SceneBegin, "Begin Fragment"));
}

pub fn end(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    free(ui, view, |ui, view| fragments::show(ui, s, form, view, Slot::SceneEnd, "End Fragment"));
}

fn tab(view: &FormView) -> usize {
    view.rows.get(TAB).copied().unwrap_or(0)
}

fn phase_conditions(form: &Form, view: &FormView) -> Option<Path> {
    let p = phase(form, view)?;
    conditions_in(form, inside(form, &p, if tab(view) == 0 { "Start Conditions" } else { "Completion Conditions" })?)
}

pub fn phase_name(form: &Form, view: &FormView) -> Place {
    Some((inside(form, &phase(form, view)?, "Name")?, ""))
}

pub fn phase_tabs(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let whole = ui.max_rect();
    let row = Rect::from_min_size(whole.min, vec2(whole.width(), crate::look::TAB));
    let body = Rect::from_min_max(pos2(whole.left(), row.bottom()), whole.max);
    ui.painter().rect_stroke(body, 0.0, ui.visuals().widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
    let mut t = tab(view);
    crate::look::tabs(ui, row, &["Start", "Completion"].map(|t| tl(t).to_string()), &mut t);
    view.rows.insert(TAB, t);
}

/// End on conditions was chosen while there are none yet.
const ON_CONDITIONS: &str = "scene phase on conditions";

pub fn phase_end(ui: &mut Ui, form: &mut Form, view: &mut FormView, on: bool) {
    if tab(view) == 0 {
        return;
    }
    let Some(p) = phase_conditions(form, view) else { return };
    let some = form.conditions_at(&p).is_some_and(|c| !c.is_empty());
    let row = view.row_of(PHASE);
    let cur = some || view.rows.get(ON_CONDITIONS) == Some(&row);
    let label = if on { "End on conditions" } else { "End when all actions are complete" };
    if radio(ui, cur == on, label).clicked() && cur != on {
        if on {
            view.rows.insert(ON_CONDITIONS, row);
        } else {
            view.rows.remove(ON_CONDITIONS);
            view.note(form.set_conditions_at(&p, &[]));
        }
    }
}

pub fn phase_about(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    if tab(view) == 0 {
        let t = "If these conditions are true, the phase will start normally. If these conditions are false, the phase will be skipped.";
        ui.add(egui::Label::new(tl(t)).wrap());
    }
}

pub fn phase_list(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(p) = phase_conditions(form, view) else { return };
    let some = form.conditions_at(&p).is_none_or(|c| !c.is_empty());
    let row = view.row_of(PHASE);
    if tab(view) == 1 && !some && view.rows.get(ON_CONDITIONS) != Some(&row) {
        ui.disable();
    }
    view.conditions(ui, s, form, &p);
}

pub fn phase_code(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let phase = view.row_of(PHASE);
    if phase >= rows(form, "Phases").len() {
        return;
    }
    let phase = phase as u32;
    let on_completion = tab(view) == 1;
    let title = if on_completion { "On Completion" } else { "On Start" };
    free(ui, view, |ui, view| fragments::show(ui, s, form, view, Slot::Phase { phase, on_completion }, title));
}

pub fn action_name(form: &Form, view: &FormView) -> Place {
    Some((inside(form, &action(form, view)?, "Name")?, ""))
}

pub fn action_flags(form: &Form, view: &FormView) -> Place {
    Some((inside(form, &action(form, view)?, "Flags")?, ""))
}

fn of_dialogue(form: &Form, view: &FormView, name: &str) -> Place {
    Some((special(form, &action(form, view)?, name)?, ""))
}

fn flag(form: &Form, view: &FormView, bit: u32) -> bool {
    action(form, view).and_then(|a| num(form, &a, "Flags")).is_some_and(|x| x >> bit & 1 == 1)
}

pub fn looping(form: &Form, view: &FormView) -> bool {
    flag(form, view, 16)
}

pub fn not_player(form: &Form, view: &FormView) -> bool {
    !flag(form, view, 17)
}

pub fn least(form: &Form, view: &FormView) -> Place {
    of_dialogue(form, view, "Looping - Min")
}

pub fn most(form: &Form, view: &FormView) -> Place {
    of_dialogue(form, view, "Looping - Max")
}

pub fn emotion(form: &Form, view: &FormView) -> Place {
    of_dialogue(form, view, "Emotion Type")
}

pub fn emotion_value(form: &Form, view: &FormView) -> Place {
    of_dialogue(form, view, "Emotion Value")
}

pub fn seconds(form: &Form, view: &FormView) -> Place {
    of_dialogue(form, view, "Duration (Seconds)")
}

/// Actors of the scene; `none` for a number that means nobody.
fn actor_box(ui: &mut Ui, form: &mut Form, view: &mut FormView, at: Option<Path>, none: bool, id: &str) {
    let Some(at) = at else { return ui.disable() };
    let cur = crate::quest::number(form, &at).unwrap_or(-1);
    let mut list = actors(form);
    if none {
        list.insert(0, -1);
    }
    let w = ui.available_width();
    let hit = crate::batch::combo_at(ui, id, &name_of(view, cur), list.len(), |i| name_of(view, list[i]), w).0.flatten();
    if let Some(x) = hit.map(|i| list[i]).filter(|x| *x != cur) {
        view.note(form.set_bytes_at(&at, &(x as i32).to_le_bytes()));
    }
}

pub fn actor(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = action(form, view).and_then(|a| inside(form, &a, "Actor ID"));
    actor_box(ui, form, view, at, false, "actor");
}

pub fn target(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = of_dialogue(form, view, "Headtrack Actor ID").map(|p| p.0);
    actor_box(ui, form, view, at, true, "target");
}

/// The first and the last phase of an action; a change that puts it over another one is not taken.
fn border(ui: &mut Ui, s: &Session, form: &mut Form, view: &mut FormView, first: bool) {
    let Some(a) = action(form, view) else { return };
    let (from, to) = (num(form, &a, "Start Phase").unwrap_or(0), num(form, &a, "End Phase").unwrap_or(0));
    let phases = rows(form, "Phases");
    let name = |i: usize| {
        let n = phases.get(i).map(|p| text(s, form, p, "Name")).unwrap_or_default();
        if n.is_empty() { format!("{} {}", tl("Phase"), i + 1) } else { format!("{}: {n}", i + 1) }
    };
    let cur = if first { from } else { to };
    let w = ui.available_width();
    let hit = crate::batch::combo_at(ui, if first { "start" } else { "end" }, &name(cur as usize), phases.len(), name, w).0.flatten();
    let Some(x) = hit.map(|i| i as i64).filter(|x| *x != cur) else { return };
    let was = form.clone();
    let (from, to) = if first { (x, to.max(x)) } else { (from.min(x), x) };
    put(form, &a, "Start Phase", from as u32);
    put(form, &a, "End Phase", to as u32);
    let i = view.row_of(ACTION);
    if overlaps(form, i) && !overlaps(&was, i) {
        *form = was;
        view.fail(tl("Scene has overlapping actions. Changes to start and end phase will not be saved.").to_string());
    }
}

pub fn first_phase(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    border(ui, s, form, view, true);
}

pub fn last_phase(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    border(ui, s, form, view, false);
}

/// Do all before repeating: a flag of the topic, which is a form of its own and is written at once.
pub fn all_before(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const LABEL: &str = "Do all before repeating";
    let topic = form_at(form, of_dialogue(form, view, "Topic").map(|p| p.0));
    let byte = topic.and_then(|t| s.open_form(t).ok()).and_then(|t| Some((t.bytes(b"DATA").filter(|b| !b.is_empty())?, t)));
    let mut on = byte.as_ref().is_some_and(|x| x.0[0] & 1 != 0);
    let can = byte.is_some() && form.editable;
    if ui.add_enabled_ui(can, |ui| crate::layout::tick(ui, &mut on, LABEL)).inner
        && let Some((mut b, mut t)) = byte
    {
        b[0] ^= 1;
        let done = t.set_bytes(b"DATA", Some(&b)).and_then(|_| s.apply(&t));
        view.note(done);
    }
}

/// The infos of the topic of the action. The first one makes the topic too, as in the CK.
pub fn said(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = of_dialogue(form, view, "Topic").map(|p| p.0) else { return };
    let topic = form_at(form, Some(at.clone()));
    if view.said.as_ref().map(|x| x.0) != topic {
        view.said = topic.map(|t| (t, s.infos_of(t).into_iter().map(|g| (g, s.talk_info(g))).collect()));
    }
    let list = view.said.as_ref().map(|x| x.1.clone()).unwrap_or_default();
    const COLS: [Col; 8] = [
        left("Info", 0.31), mid("Flags", 0.08), mid("# Resp", 0.06), left("Speaker NPC", 0.1), left("Target NPC", 0.1), left("Is Voice Type", 0.1), left("In Faction", 0.1), left("Conditions", 0.15),
    ];
    let row = view.row_of(INFO);
    let can = Can { new: &["New"], open: true, ..Can::default() };
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with("said"), size, &COLS, list.len(), row, can, &mut |i, c| {
        let x = &list[i].1;
        match c {
            0 => x.text.replace('\n', " "),
            1 => x.letters.clone(),
            2 => x.responses.to_string(),
            3 => x.speaker.clone(),
            4 => x.target.clone(),
            5 => x.voice.clone(),
            6 => x.faction.clone(),
            _ => x.conditions.replace('\n', " "),
        }
        .into()
    });
    view.rows.insert(INFO, out.row);
    if let Some((g, _)) = out.open.and_then(|i| list.get(i)) {
        view.open = Some(*g);
    }
    if out.new.is_some() && form.editable {
        let made = new_info(s, form, &at, topic, list.get(out.row).map(|x| x.0));
        view.said = None;
        view.lines = None;
        match made {
            Ok(g) => view.open = Some(g),
            Err(e) => view.fail(e),
        }
    }
}

/// The buttons << and >> of the responses: the chosen one goes up or down in its topic.
fn said_shift(ui: &mut Ui, s: &mut Session, form: &Form, view: &mut FormView, up: bool) {
    let list: Vec<GlobalId> = view.said.as_ref().map(|x| x.1.iter().map(|i| i.0).collect()).unwrap_or_default();
    let topic = view.said.as_ref().map(|x| x.0);
    let row = view.row_of(INFO);
    let to = if up { row.checked_sub(1) } else { Some(row + 1).filter(|x| *x < list.len()) };
    ui.add_enabled_ui(form.editable, |ui| {
        if button(ui, if up { "<<" } else { ">>" }).clicked()
            && let (Some(to), Some(topic), Some(info)) = (to, topic, list.get(row))
        {
            let after = if up { to.checked_sub(1) } else { Some(to) }.map(|i| list[i]);
            match s.talk_put_info(*info, topic, after) {
                Ok(()) => _ = view.rows.insert(INFO, to),
                Err(e) => view.fail(e.to_string()),
            }
            view.said = None;
            view.lines = None;
        }
    });
}

pub fn said_up(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    said_shift(ui, s, form, view, true);
}

pub fn said_down(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    said_shift(ui, s, form, view, false);
}

fn new_info(s: &mut Session, form: &mut Form, at: &[u16], topic: Option<GlobalId>, after: Option<GlobalId>) -> Result<GlobalId, String> {
    let topic = match topic {
        Some(t) => t,
        None => own_topic(s, form, at, |s, quest| s.scene_topic(quest, None))?,
    };
    s.talk_new_info(topic, after).map_err(|e| e.to_string())
}

/// Give the action a topic that `make` makes for the quest.
fn own_topic(s: &mut Session, form: &mut Form, at: &[u16], make: impl FnOnce(&mut Session, GlobalId) -> openck_session::Result<GlobalId>) -> Result<GlobalId, String> {
    let quest = form.link(b"PNAM").ok_or_else(|| tl("The scene has no quest").to_string())?;
    let t = make(s, quest).map_err(|e| e.to_string())?;
    form.set_bytes_at(at, &t.0.to_le_bytes()).map_err(|e| e.to_string())?;
    Ok(t)
}

const PACK: &str = "Packages";
pub static PACKAGES: layout::List = layout::List {
    table: &[
        (Col { title: "EditorID", share: 0.5, center: false }, layout::Show::Field(0)),
        (Col { title: "Conditions", share: 0.5, center: false }, layout::Show::With(package_conditions)),
    ],
    ..layout::List::new(PACK, "Packages", &[(0, "", "Package")])
};

fn package_conditions(s: &Session, form: &Form, list: &[u16], i: usize) -> String {
    let g = form_at(form, Some([&element(form, list, i)[..], &[0]].concat()));
    let Some(f) = g.and_then(|g| s.open_form(g).ok()) else { return String::new() };
    let names = SessionNames::new(s, None);
    let list = f.list("Conditions").and_then(|p| f.conditions_at(&p)).unwrap_or_default();
    list.iter().map(|c| c.to_text(&names)).collect::<Vec<_>>().join(" ")
}

pub fn packs(form: &Form, view: &FormView) -> Place {
    of_dialogue(form, view, PACK)
}

fn shift(ui: &mut Ui, form: &mut Form, view: &mut FormView, up: bool) {
    let at = packs(form, view).map(|p| p.0);
    crate::quest::order(ui, form, view, &PACKAGES, at, up);
}

pub fn package_up(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    shift(ui, form, view, true);
}

pub fn package_down(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    shift(ui, form, view, false);
}

// ---- The tables of the actors ----

/// The names of the four causes, whether they can pause, their fields in `VNAM`.
const CAUSES: [(&str, bool, &str); 4] =
    [("DEATH", false, "Death"), ("COMBAT", true, "Combat"), ("DIALOGUE", true, "Dialogue"), ("OBS_COM", true, "Observe Combat")];

fn line(ui: &Ui, r: Rect, head: bool) {
    let v = ui.visuals();
    if head {
        let (a, b) = crate::look::header(v.dark_mode);
        ui.painter().add(crate::look::shade(r, a, b));
    }
    ui.painter().rect_stroke(r, 0.0, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
}

/// A table of checkboxes: a row for an actor, a column for a bit of a member.
fn bits(ui: &mut Ui, form: &mut Form, view: &mut FormView, member: &str, heads: &[(&'static str, usize)], cols: &[(&'static str, u32)], off: &dyn Fn(u32) -> bool) {
    let whole = ui.max_rect();
    ui.painter().rect(whole, 0.0, ui.visuals().extreme_bg_color, ui.visuals().widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    let (w, h) = (whole.width() / (cols.len() + 1) as f32, 20.0);
    let cell = |x: usize, n: usize, y: usize| Rect::from_min_size(whole.min + vec2(x as f32 * w, y as f32 * h), vec2(n as f32 * w, h));
    let mut x = 1;
    line(ui, cell(0, 1, 0), true);
    label_in(ui, cell(0, 1, 0).shrink2(vec2(5.0, 0.0)), tl("ACTOR"), Align::Min);
    for (t, n) in heads {
        line(ui, cell(x, *n, 0), true);
        label_in(ui, cell(x, *n, 0), tl(t), Align::Center);
        x += n;
    }
    let top = usize::from(!heads.is_empty());
    if top > 0 || cols.iter().any(|c| !c.0.is_empty()) {
        for (i, c) in cols.iter().enumerate() {
            line(ui, cell(i + 1, 1, top), true);
            label_in(ui, cell(i + 1, 1, top), tl(c.0), Align::Center);
        }
    }
    let mut inner = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(whole.min + vec2(0.0, (top + 1) as f32 * h), whole.max)).layout(egui::Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut inner, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (k, a) in rows(form, "Actors").iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(whole.width(), h), Sense::hover());
            let at = |x: usize| Rect::from_min_size(r.min + vec2(x as f32 * w, 0.0), vec2(w, h));
            line(ui, at(0), false);
            label_in(ui, at(0).shrink2(vec2(5.0, 0.0)), &name_of(view, num(form, a, "Actor ID").unwrap_or(-1)), Align::Min);
            let Some(p) = inside(form, a, member) else { continue };
            for (i, c) in cols.iter().enumerate() {
                line(ui, at(i + 1), false);
                let x = crate::quest::number(form, &p).unwrap_or(0) as u32;
                let mut on = x >> c.1 & 1 == 1;
                let place = Rect::from_center_size(at(i + 1).center(), vec2(14.0, 14.0));
                let layout = egui::Layout::left_to_right(Align::Center);
                let mut one = ui.new_child(UiBuilder::new().id_salt((k, i)).max_rect(place).layout(layout));
                one.spacing_mut().interact_size = place.size();
                if off(c.1) {
                    one.disable();
                }
                if one.add(egui::Checkbox::without_text(&mut on)).changed() {
                    // Pause and End exclude each other in the behaviour, which has them side by side.
                    let pair = if member == "Behaviour Flags" { 1 << (c.1 ^ 1) } else { 0 };
                    let x = if on { (x | 1 << c.1) & !pair } else { x & !(1 << c.1) };
                    view.note(form.set_bytes_at(&p, &x.to_le_bytes()));
                }
            }
        }
    });
}

/// The value of `VNAM` for all actors; 3 is "each its own".
fn all_of(form: &Form, k: usize) -> i64 {
    let b = form.bytes(b"VNAM").unwrap_or_default();
    b.get(k * 4..k * 4 + 4).map_or(3, |b| i64::from(u32::from_le_bytes(b.try_into().unwrap())))
}

fn set_all(form: &mut Form, view: &mut FormView, k: usize, x: i64) {
    let mut b = form.bytes(b"VNAM").filter(|b| b.len() == 16).unwrap_or_else(|| [3, 0, 0, 0].repeat(4));
    b[k * 4..k * 4 + 4].copy_from_slice(&(x as u32).to_le_bytes());
    view.note(form.set_bytes(b"VNAM", Some(&b)));
    if x > 2 {
        return;
    }
    for a in rows(form, "Actors") {
        let Some(p) = inside(form, &a, "Behaviour Flags") else { continue };
        let was = crate::quest::number(form, &p).unwrap_or(0) as u32;
        let own = [0, 1, 2][x as usize] << (2 * k);
        view.note(form.set_bytes_at(&p, &(was & !(3 << (2 * k)) | own).to_le_bytes()));
    }
}

pub fn set_all_tick(ui: &mut Ui, form: &mut Form, view: &mut FormView, k: usize) {
    let mut on = all_of(form, k) <= 2;
    if tick(ui, &mut on, "Set all") {
        set_all(form, view, k, if on { 0 } else { 3 });
    }
}

pub fn set_all_value(ui: &mut Ui, form: &mut Form, view: &mut FormView, k: usize) {
    let cur = all_of(form, k);
    if cur > 2 {
        ui.disable();
    }
    let mut x = cur.min(2);
    if cur > 2 {
        x = 0;
    }
    let was = x;
    let names = ["Normal", "Pause", "End"];
    egui::ComboBox::from_id_salt(("all", k)).width(ui.available_width()).selected_text(tl(names[x as usize])).show_ui(ui, |ui| {
        for (i, n) in names.iter().enumerate().filter(|n| n.0 != 1 || CAUSES[k].1) {
            ui.selectable_value(&mut x, i as i64, tl(n));
        }
    });
    if x != was {
        set_all(form, view, k, x);
    }
}

pub fn behavior(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    const COLS: [(&str, u32); 7] = [("End", 1), ("Pause", 2), ("End", 3), ("Pause", 4), ("End", 5), ("Pause", 6), ("End", 7)];
    let set: Vec<bool> = (0..4).map(|k| all_of(form, k) <= 2).collect();
    bits(ui, form, view, "Behaviour Flags", &CAUSES.map(|c| (c.0, 1 + usize::from(c.1))), &COLS, &|bit| set[bit as usize / 2]);
}

pub fn flags(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    bits(ui, form, view, "Flags", &[], &[("No Player Activation", 0), ("Optional", 1)], &|_| false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_esp::Sig;
    use openck_session::{Active, OpenOptions};

    fn open() -> Option<Session> {
        let data = openck_testdata::data_dir()?;
        let game = data.parent().unwrap().to_path_buf();
        Some(Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-editor-test.esp".into()) }).unwrap())
    }

    /// A phase put in and taken away again leaves the scene as it was, with the numbers in actions and fragments.
    #[test]
    fn phases_come_and_go() {
        let Some(mut s) = open() else { return };
        let (mut n, mut code) = (0, 0);
        for g in s.forms_of(Sig(*b"SCEN")).into_iter().step_by(7) {
            let was = s.open_form(g).unwrap();
            let k = rows(&was, "Phases").len();
            if k < 2 {
                continue;
            }
            let mut f = was.clone();
            let mut view = FormView::default();
            insert_phase(&mut f, &mut view, 1);
            assert_eq!(rows(&f, "Phases").len(), k + 1);
            let ends = |f: &Form| rows(f, "Actions").iter().filter_map(|a| num(f, a, "End Phase")).max();
            if ends(&was).is_some_and(|e| e >= 1) {
                assert_eq!(ends(&f), ends(&was).map(|e| e + 1), "{}", s.describe(g));
            }
            drop_phase(&mut f, &mut view, 1);
            assert!(view.error.is_none(), "{:?}", view.error);
            assert_eq!(f.value.items, was.value.items, "{}", s.describe(g));
            code += usize::from(matches!(was.vmad().unwrap().fragments, Some(Fragments::Scene(x)) if x.phases.iter().any(|p| p.phase > 0)));
            n += 1;
        }
        assert!(n > 50 && code > 0, "{n} {code}");
    }

    /// New actors, phases and actions of each kind, a copy; the record is read back as it was made.
    #[test]
    fn a_scene_is_made() {
        let Some(mut s) = open() else { return };
        let g = s.forms_of(Sig(*b"SCEN"))[0];
        let mut f = s.open_form(g).unwrap();
        let mut view = FormView::default();
        let (phases, before) = (rows(&f, "Phases").len(), rows(&f, "Actions").len());
        add_actor(&mut f, 77);
        insert_phase(&mut f, &mut view, phases);
        for k in 0..3 {
            add_action(&mut f, &mut view, k, 77, phases);
        }
        let list = rows(&f, "Actions");
        copy_action(&f, &list[before + 2]);
        paste_action(&mut s, &mut f, &mut view, 77, 0);
        let list = rows(&f, "Actions");
        assert_eq!(list.len(), before + 4);
        assert_eq!(kind(&f, &list[before + 3]), 2);
        let ids: std::collections::BTreeSet<_> = list.iter().map(|a| num(&f, a, "Index")).collect();
        assert_eq!(ids.len(), list.len());
        set_all(&mut f, &mut view, 1, 1);
        assert!(view.error.is_none(), "{:?}", view.error);
        assert!(s.apply(&f).unwrap());
        let again = s.open_form(g).unwrap();
        assert_eq!(again.value.items.len(), f.value.items.len());
        assert_eq!(rows(&again, "Actions").len(), before + 4);
        assert!(rows(&again, "Actors").iter().all(|a| num(&again, a, "Behaviour Flags").unwrap() & 0xC == 4));
        for left in (0..4).rev() {
            assert!(actors(&f).contains(&77));
            assert_eq!(drop_of_actor(&mut f, &mut view, 77), left > 0);
            assert_eq!(rows(&f, "Actions").len(), before + left);
        }
        assert!(!actors(&f).contains(&77));
        s.undo().unwrap();
    }

    /// A box is put by the rule of the CK, and not over another one of the same kind.
    #[test]
    fn boxes_are_pulled() {
        let (x, y) = ([110.0, 310.0, 510.0, 710.0], [34.0, 86.0, 138.0]);
        let b = |l, t, r| Rect::from_min_max(pos2(l, t), pos2(r, t + 40.0));
        assert_eq!(landed(b(114.0, 39.0, 306.0), &x, &y), (0, 0, 0));
        assert_eq!(landed(b(114.0, 39.0, 355.0), &x, &y), (0, 0, 0));
        assert_eq!(landed(b(114.0, 39.0, 365.0), &x, &y), (0, 0, 1));
        assert_eq!(landed(b(320.0, 90.0, 900.0), &x, &y), (1, 1, 2));
        assert_eq!(landed(b(-50.0, -50.0, 20.0), &x, &y), (0, 0, 0));
        assert_eq!(landed(b(500.0, 90.0, 512.0), &x, &y), (1, 1, 1));
        let r = b(114.0, 39.0, 306.0);
        assert!(Grip::of(r, pos2(115.0, 50.0)) == Grip::Left && Grip::of(r, pos2(303.0, 50.0)) == Grip::Right && Grip::of(r, pos2(200.0, 50.0)) == Grip::All);
        assert_eq!(Grip::Right.pulled(r, vec2(-900.0, 30.0)).width(), EDGE * 2.0);

        let Some(mut s) = open() else { return };
        let g = s.forms_of(Sig(*b"SCEN"))[0];
        let mut f = s.open_form(g).unwrap();
        let mut view = FormView::default();
        let at = rows(&f, "Actions").len();
        for id in [77, 78] {
            add_actor(&mut f, id);
        }
        while rows(&f, "Phases").len() < 3 {
            insert_phase(&mut f, &mut view, 0);
        }
        add_action(&mut f, &mut view, 2, 77, 0);
        add_action(&mut f, &mut view, 2, 77, 2);
        let place = |f: &Form, i: usize| ["Actor ID", "Start Phase", "End Phase"].map(|n| num(f, &rows(f, "Actions")[i], n).unwrap());
        move_action(&mut f, at, 77, 0, 1);
        assert_eq!(place(&f, at), [77, 0, 1]);
        move_action(&mut f, at, 77, 0, 2);
        assert_eq!(place(&f, at), [77, 0, 1]);
        move_action(&mut f, at, 78, 0, 2);
        assert_eq!(place(&f, at), [78, 0, 2]);
        assert_eq!((kinds_at(&f, 78, 1), kinds_at(&f, 77, 1)), ([false, false, true], [false; 3]));
        assert!(s.apply(&f).unwrap());
    }

    /// The mouse: a box is dragged to the next actor and pulled over two phases.
    #[test]
    fn the_mouse_moves_boxes() {
        let Some(mut s) = open() else { return };
        let old = s.forms_of(Sig(*b"SCEN"))[0];
        let quest = s.open_form(old).unwrap().link(b"PNAM").unwrap();
        let g = s.scene_add(quest, "TestMouse").unwrap();
        let mut f = s.open_form(g).unwrap();
        let mut view = FormView::default();
        for id in [1, 2] {
            add_actor(&mut f, id);
        }
        for i in 0..3 {
            insert_phase(&mut f, &mut view, i);
        }
        add_action(&mut f, &mut view, 2, 1, 0);
        view.element = None;
        let ctx = egui::Context::default();
        let mut drag = |f: &mut Form, view: &mut FormView, from: egui::Pos2, to: egui::Pos2| {
            let press = |pressed, pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let half = from + (to - from) / 2.0;
            for e in [vec![], vec![egui::Event::PointerMoved(from)], vec![press(true, from)], vec![egui::Event::PointerMoved(half)], vec![egui::Event::PointerMoved(to)], vec![press(false, to)], vec![]] {
                let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 400.0)));
                let _ = ctx.run(egui::RawInput { events: e, screen_rect, ..Default::default() }, |ctx| {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| draw(ui, &mut s, f, view));
                });
            }
        };
        let place = |f: &Form| ["Actor ID", "Start Phase", "End Phase"].map(|n| num(f, &rows(f, "Actions")[0], n).unwrap());
        let (middle, row) = (pos2(210.0, HEAD + 25.0), LANE + 6.0);
        drag(&mut f, &mut view, middle, middle + vec2(200.0, row));
        assert_eq!(place(&f), [2, 1, 1]);
        let right = pos2(110.0 + 400.0 - 6.0, HEAD + row + 25.0);
        drag(&mut f, &mut view, right, right + vec2(120.0, 0.0));
        assert_eq!(place(&f), [2, 1, 2]);
        let left = pos2(110.0 + 200.0 + 6.0, right.y);
        drag(&mut f, &mut view, left, left - vec2(150.0, 0.0));
        assert_eq!(place(&f), [2, 0, 2]);
    }

    /// The pasted action of dialogue says the same from a topic of its own.
    #[test]
    fn a_copy_has_its_own_topic() {
        let Some(mut s) = open() else { return };
        for g in s.forms_of(Sig(*b"SCEN")) {
            let mut f = s.open_form(g).unwrap();
            let topic = |f: &Form, a: &Path| form_at(f, special(f, a, "Topic"));
            let list = rows(&f, "Actions");
            let Some((a, t)) = list.iter().find_map(|a| Some((a.clone(), topic(&f, a).filter(|_| kind(&f, a) == DIALOGUE)?))) else { continue };
            let mut view = FormView::default();
            copy_action(&f, &a);
            add_actor(&mut f, 77);
            paste_action(&mut s, &mut f, &mut view, 77, 0);
            assert!(view.error.is_none(), "{:?}", view.error);
            let new = topic(&f, rows(&f, "Actions").last().unwrap()).unwrap();
            assert_ne!(new, t);
            assert_eq!(s.lines_of(&[new])[0].1, s.lines_of(&[t])[0].1);
            return;
        }
        panic!("no scene with dialogue");
    }

    /// The first info of an action of dialogue makes its topic.
    #[test]
    fn an_action_gets_its_topic() {
        let Some(mut s) = open() else { return };
        let g = s.forms_of(Sig(*b"SCEN"))[0];
        let mut f = s.open_form(g).unwrap();
        let mut view = FormView::default();
        add_action(&mut f, &mut view, 0, 0, 0);
        let at = of_dialogue(&f, &view, "Topic").unwrap().0;
        let info = new_info(&mut s, &mut f, &at, None, None).unwrap();
        let topic = form_at(&f, Some(at)).unwrap();
        assert_eq!(s.infos_of(topic), [info]);
    }
}
