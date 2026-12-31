//! Controls of the windows of the rules of the game that are not one field (docs/ck/form-windows.md#правила-игры): the
//! words of a shout, the owner of a zone, degrees of a movement type, the lists of a collision layer, what lies in a
//! location, the other forms of the type.

use eframe::egui::{self, DragValue, Ui};
use openck_esp::Sig;
use openck_model::Value;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::columns::{left, mid};
use crate::forms::{FormView, choose};
use crate::i18n::tl;
use crate::layout::{self, change, element};
use crate::list_box::{self, Can, Cell, Col};

type S4 = &'static [u8; 4];
type Place = Option<(Vec<u16>, &'static str)>;

fn chosen(view: &FormView, name: &str) -> usize {
    view.row_of(name)
}

/// Word `k` of a shout. The game knows three; the window has a place for each.
pub fn word(form: &Form, k: usize, field: &'static str) -> Place {
    let at = form.list("Words of Power")?;
    (k < form.value.element_count(&at)).then(|| (element(form, &at, k), field))
}

/// The conditions of the chosen button of a message.
pub fn button_conditions(form: &Form, view: &FormView) -> Place {
    let at = form.list("Menu Buttons")?;
    let of = layout::chosen(form, view, &crate::rule_dialogs::BUTTONS, &at)?;
    Some((layout::inside(form, &of, "Conditions")?, ""))
}

pub fn is_text(form: &Form, _: &FormView) -> bool {
    form.bytes(b"DNAM").and_then(|b| b.first().copied()).unwrap_or(0) & 1 == 0
}

/// How long the text of a message in the corner is; the CK writes 42 as the longest and does not stop at it.
pub fn text_length(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if is_text(form, view) {
        let n = form.path(b"DESC").map_or(0, |p| layout::text_at(s, form, &p, "").chars().count());
        let color = if n > 42 { ui.visuals().error_fg_color } else { ui.visuals().text_color() };
        ui.colored_label(color, format!("{n}/42"));
    }
}

/// The owner in a field for NPCs and factions: a list for each; choosing in one empties the other.
fn owner(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, (sig, field): (S4, &str), of: S4) {
    let now = layout::linked(form, sig, field);
    let cur = now.filter(|g| s.sig_of(*g) == Some(Sig(*of)));
    if now.is_some() && cur.is_none() {
        ui.disable();
    }
    let id = std::str::from_utf8(of).unwrap_or("?");
    if let Some(g) = choose(ui, s, view, id, &[Sig(*of)], cur) {
        change(form, view, sig, field, |v| {
            *v = Value::Int(g.map_or(0, |g| i64::from(g.0)));
            true
        });
    }
}

pub fn zone_npc(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, (b"DATA", "Owner"), b"NPC_");
}

pub fn zone_faction(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, (b"DATA", "Owner"), b"FACT");
}

/// The ranks of the owner, if it is a faction.
fn rank(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, owner: Option<GlobalId>, (sig, field): (S4, &str)) {
    let owner = owner.filter(|g| s.sig_of(*g) == Some(Sig(*b"FACT")));
    let faction = owner.is_some();
    let ranks = owner.map_or(Vec::new(), |g| s.ranks_of(g));
    if ranks.is_empty() {
        ui.disable();
    }
    let name = |r: &(i32, String)| if r.1.is_empty() { r.0.to_string() } else { format!("{} {}", r.0, r.1) };
    change(form, view, sig, field, |v| {
        let Value::Int(x) = v else { return false };
        let mut cur = *x as i32;
        let none = if faction { tl("NONE") } else { "" };
        let shown = ranks.iter().find(|r| r.0 == cur).map_or(none.to_string(), name);
        egui::ComboBox::from_id_salt("rank").width(ui.available_width()).selected_text(shown).truncate().show_ui(ui, |ui| {
            for r in &ranks {
                ui.selectable_value(&mut cur, r.0, name(r));
            }
        });
        let changed = i64::from(cur) != *x;
        if changed {
            *x = i64::from(cur);
        }
        changed && !ranks.is_empty()
    });
}

/// The slider beside the level of Analyze Loot.
pub fn zone_level(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let mut x = view.preview_level.unwrap_or(1);
    ui.spacing_mut().slider_width = ui.available_width();
    if layout::slider(ui, egui::Slider::new(&mut x, 1..=100)).changed() {
        view.preview_level = Some(x);
    }
}

/// A loading screen without a model has no camera.
pub fn has_nif(form: &Form, _: &FormView) -> bool {
    form.link(b"NNAM").is_some()
}

/// Whether those of the class teach. The record has no mark for it: they do who teach up to some level.
pub fn trains(form: &Form, view: &FormView) -> bool {
    view.trains.unwrap_or_else(|| form.path(b"DATA").and_then(|p| layout::int_at(form, &p, "Maximum training level")).is_some_and(|x| x != 0))
}

/// The mark off takes the skill back to the first one and the level to zero, as in the CK.
pub fn training(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = trains(form, view);
    if !layout::tick(ui, &mut on, "Training") {
        return;
    }
    view.trains = Some(on);
    for field in ["Teaches", "Maximum training level"].into_iter().filter(|_| !on) {
        change(form, view, b"DATA", field, |v| {
            let Value::Int(x) = v else { return false };
            std::mem::replace(x, 0) != 0
        });
    }
}

pub fn zone_rank(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let of = layout::linked(form, b"DATA", "Owner");
    rank(ui, s, form, view, of, (b"DATA", "Rank"));
}

pub fn cell_npc(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, (b"XOWN", ""), b"NPC_");
}

pub fn cell_faction(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, (b"XOWN", ""), b"FACT");
}

pub fn cell_rank(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let of = layout::linked(form, b"XOWN", "");
    rank(ui, s, form, view, of, (b"XRNK", ""));
}

/// The two of a voice type.
pub fn gender(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"DNAM", "", |v| {
        let Value::Int(x) = v else { return false };
        let was = *x & 2;
        let mut now = was;
        let name = |b: i64| tl(if b == 0 { "Male" } else { "Female" });
        egui::ComboBox::from_id_salt("gender").width(ui.available_width()).selected_text(name(was)).show_ui(ui, |ui| {
            for b in [0, 2] {
                ui.selectable_value(&mut now, b, name(b));
            }
        });
        *x = *x & !2 | now;
        was != now
    });
}

/// What stands in `Assoc. Item 1` and `Assoc. Item 2` of a magic effect depends on its archetype, by the table of the CK.
#[derive(Clone, Copy, PartialEq)]
enum Assoc {
    Value,
    Second,
    Item,
    /// The archetype has a value of its own.
    Fixed(i64),
    Unused,
}

/// Archetypes that change an actor value.
const VALUES: [i64; 16] = [0, 4, 5, 6, 7, 8, 11, 14, 21, 24, 31, 32, 34, 38, 39, 42];
const FIXED: [(i64, i64); 11] =
    [(6, 0), (7, 1), (8, 0), (11, 54), (14, 55), (21, 53), (24, 1), (38, 1), (39, 85), (42, 1), (45, 160)];
/// Those with an item: their forms are named by the schema.
const ITEMS: [i64; 13] = [1, 12, 17, 18, 25, 34, 35, 36, 37, 39, 40, 43, 46];

fn assoc(archetype: i64) -> [Assoc; 2] {
    let item = ITEMS.contains(&archetype);
    let fixed = FIXED.iter().find(|x| x.0 == archetype).map(|x| x.1);
    match (fixed, VALUES.contains(&archetype), item) {
        (_, _, true) if fixed.is_some() => [Assoc::Item, Assoc::Unused],
        (Some(v), ..) => [Assoc::Fixed(v), Assoc::Unused],
        (_, true, _) if archetype == 5 => [Assoc::Value, Assoc::Second],
        (_, true, true) => [Assoc::Value, Assoc::Item],
        (_, true, false) => [Assoc::Value, Assoc::Unused],
        (_, false, true) => [Assoc::Item, Assoc::Unused],
        _ => [Assoc::Unused, Assoc::Unused],
    }
}

fn archetype_of(form: &mut Form, view: &mut FormView) -> i64 {
    let mut a = 0;
    change(form, view, b"DATA", "Archetype", |v| {
        a = id(v);
        false
    });
    a
}

/// The actor value goes with the archetype: its own one, or none where it has no use for any.
pub fn archetype(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    use crate::layout::W;
    static LIST: W = W::F(b"DATA", "Archetype", "Effect Archetype");
    let was = archetype_of(form, view);
    layout::placed(ui, s, form, view, &LIST);
    let now = archetype_of(form, view);
    if now != was {
        fit_value(form, view, now);
    }
}

fn fit_value(form: &mut Form, view: &mut FormView, archetype: i64) {
    let to = match FIXED.iter().find(|x| x.0 == archetype) {
        Some(x) => x.1,
        None if VALUES.contains(&archetype) => return,
        None => -1,
    };
    change(form, view, b"DATA", "Actor Value", |v| {
        *v = Value::Int(to);
        true
    });
}

pub fn assoc_item(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, k: usize) {
    use crate::layout::W;
    let w: &'static W = match assoc(archetype_of(form, view))[k] {
        Assoc::Value => &W::F(b"DATA", "Actor Value", "Assoc. Item 1"),
        Assoc::Second => &W::F(b"DATA", "Second Actor Value", "Assoc. Item 2"),
        Assoc::Item => &W::F(b"DATA", "Assoc. Item", "Assoc. Item 1"),
        Assoc::Fixed(_) => {
            ui.disable();
            &W::F(b"DATA", "Actor Value", "Assoc. Item 1")
        }
        Assoc::Unused => {
            ui.disable();
            return layout::button_like(ui, "");
        }
    };
    layout::placed(ui, s, form, view, w);
}

/// Only an effect with two actor values has a weight of the second, and only when that is chosen.
fn has_second(form: &mut Form, view: &mut FormView) -> bool {
    let mut second = -1;
    change(form, view, b"DATA", "Second Actor Value", |v| {
        second = id(v);
        false
    });
    assoc(archetype_of(form, view))[1] == Assoc::Second && second >= 0
}

pub fn second_weight(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    use crate::layout::W;
    static WEIGHT: W = W::F(b"DATA", "Second AV Weight", "2nd AV Weight");
    if has_second(form, view) {
        return layout::placed(ui, s, form, view, &WEIGHT);
    }
    ui.disable();
    layout::button_like(ui, "");
}

/// The delivery is Target Location, the only one Snap to Navmesh is for.
pub fn at_a_place(form: &Form, _: &FormView) -> bool {
    form.path(b"DATA").and_then(|p| layout::int_at(form, &p, "Delivery")) == Some(4)
}

/// The button Edit Form: for the archetypes with an item.
pub fn edit_assoc(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut item = 0;
    change(form, view, b"DATA", "Assoc. Item", |v| {
        item = id(v);
        false
    });
    let on = assoc(archetype_of(form, view)).contains(&Assoc::Item) && item > 0;
    if ui.add_enabled_ui(on, |ui| layout::button(ui, tl("Edit Form"))).inner.clicked() {
        view.open = Some(GlobalId(item as u32));
    }
}

const COUNTERED: &str = "Counter Effects";
const COUNTER_CHOICE: &str = "Counter effect";

/// The effects the list below the table offers: all but this one and those that are in the table.
fn counter_left(form: &Form, all: &[(GlobalId, String)]) -> Vec<(GlobalId, String)> {
    let there = countered(form);
    all.iter().filter(|(g, _)| *g != form.form && !there.contains(g)).cloned().collect()
}

fn countered(form: &Form) -> Vec<GlobalId> {
    let Some(at) = form.list(COUNTERED) else { return Vec::new() };
    (0..form.value.element_count(&at)).filter_map(|i| layout::number(form, &at, i, (0, "", ""))).map(|x| GlobalId(x as u32)).collect()
}

/// The name of a counter effect.
pub fn counter_name(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let g = layout::number(form, at, i, (0, "", "")).map(|x| GlobalId(x as u32));
    g.and_then(|g| s.effect_look(g, 0.0, 0, 0)).map_or_else(String::new, |e| e.name)
}

/// The effect that «Add» puts into the table.
fn counter_chosen(form: &Form, view: &FormView) -> Option<GlobalId> {
    view.rows.get(COUNTER_CHOICE).map(|x| GlobalId(*x as u32)).filter(|g| !countered(form).contains(g))
}

pub fn counter_choice(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    view.lists.entry("MGEF").or_insert_with(|| crate::batch::forms(s, &[Sig(*b"MGEF")]));
    let cur = counter_chosen(form, view);
    let shown = cur.map_or(String::new(), |g| s.editor_id(g));
    let width = ui.available_width();
    let left = counter_left(form, &view.lists["MGEF"]);
    let picked = crate::batch::combo_at(ui, COUNTER_CHOICE, &shown, left.len(), |i| left[i].1.clone(), width).0;
    match picked {
        Some(Some(i)) => _ = view.rows.insert(COUNTER_CHOICE, left[i].0.0 as usize),
        Some(None) => _ = view.rows.remove(COUNTER_CHOICE),
        None => {}
    }
}

pub fn counter_add(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let what = counter_chosen(form, view);
    if ui.add_enabled_ui(what.is_some(), |ui| layout::button(ui, tl("Add"))).inner.clicked()
        && let Some(g) = what
    {
        add_counter(form, view, g);
        view.rows.remove(COUNTER_CHOICE);
    }
}

fn add_counter(form: &mut Form, view: &mut FormView, g: GlobalId) {
    let Some(at) = form.list(COUNTERED) else { return };
    let n = form.value.element_count(&at);
    match form.list_add(COUNTERED) {
        Ok(_) => {
            layout::set_number(form, view, &at, n, (0, "", ""), i64::from(g.0));
            view.rows.insert(COUNTERED, n);
        }
        Err(e) => view.error = Some(e.to_string()),
    }
}

/// The sound of a magic effect of a kind, if it has one.
fn sound_at(form: &Form, kind: i64) -> Option<usize> {
    rows_of(form, [b"SNDD", b"SNDD"]).iter().position(|f| id(&f[0]) == kind)
}

pub fn effect_sound(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, kind: i64) {
    let at = sound_at(form, kind);
    let cur = at.map(|i| id(&rows_of(form, [b"SNDD", b"SNDD"])[i][1])).filter(|x| *x != 0).map(|x| GlobalId(x as u32));
    let Some(to) = choose(ui, s, view, "SNDR", &[Sig(*b"SNDR")], cur) else { return };
    change(form, view, b"SNDD", "", |v| {
        let Value::Array(a) = v else { return false };
        match (at, to) {
            (Some(i), None) => {
                a.remove(i);
            }
            (Some(i), Some(g)) => a[i] = Value::Struct(vec![Value::Int(kind), Value::Int(i64::from(g.0))]),
            (None, Some(g)) => a.push(Value::Struct(vec![Value::Int(kind), Value::Int(i64::from(g.0))])),
            (None, None) => return false,
        }
        true
    });
}

/// Radians of the record in degrees.
fn angle(ui: &mut Ui, x: &mut f32, digits: usize) -> bool {
    let mut t = x.to_degrees();
    let changed = ui.add(DragValue::new(&mut t).range(0.0..=f32::MAX).max_decimals(digits)).changed();
    if changed {
        *x = t.to_radians();
    }
    changed
}

pub fn degrees(ui: &mut Ui, form: &mut Form, view: &mut FormView, sig: S4, field: &str) {
    change(form, view, sig, field, |v| if let Value::Float(x) = v { angle(ui, x, 2) } else { false });
}

/// A threshold that is off is the largest number there is.
const OFF: f32 = f32::MAX;

pub fn threshold_on(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str, label: &'static str) {
    change(form, view, b"INAM", field, |v| {
        let Value::Float(x) = v else { return false };
        let mut on = *x != OFF;
        let changed = layout::tick(ui, &mut on, label);
        if changed {
            *x = if on { 0.0 } else { OFF };
        }
        changed
    });
}

pub fn threshold(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str, turns: bool) {
    change(form, view, b"INAM", field, |v| {
        let Value::Float(x) = v else { return false };
        if *x == OFF {
            ui.disable();
            ui.add(DragValue::new(&mut 0.0));
            return false;
        }
        if turns { angle(ui, x, 4) } else { ui.add(DragValue::new(x).range(0.0..=f32::MAX).max_decimals(4)).changed() }
    });
}

const LAYERS: &str = "Collision layers";
const COLLIDES: &str = "Collides with";
const AVAILABLE: &str = "Available Layers";

/// The layers this one collides with and the rest, by the names of the layers.
#[expect(clippy::type_complexity)]
fn layers(s: &mut Session, form: &Form, view: &mut FormView) -> (Vec<(GlobalId, String)>, Vec<(GlobalId, String)>) {
    let all = view.lists.entry(LAYERS).or_insert_with(|| {
        let ids = s.forms_of(Sig(*b"COLL"));
        let mut v: Vec<_> = ids.into_iter().map(|g| (g, layer_name(s, g))).collect();
        v.sort_by_cached_key(|x| x.1.to_lowercase());
        v
    });
    let of = links(form);
    all.iter().cloned().partition(|x| of.contains(&x.0))
}

fn layer_name(s: &Session, g: GlobalId) -> String {
    let name = s.open_form(g).ok().and_then(|f| Some(layout::text_at(s, &f, &f.path(b"MNAM")?, "")));
    name.filter(|t| !t.is_empty()).unwrap_or_else(|| s.editor_id(g))
}

fn links(form: &Form) -> Vec<GlobalId> {
    match form.path(b"CNAM").and_then(|p| form.value.get_path(&p)) {
        Some(Value::Array(a)) => a.iter().filter_map(|x| if let Value::Int(x) = x { Some(GlobalId(*x as u32)) } else { None }).collect(),
        _ => Vec::new(),
    }
}

fn names(ui: &mut Ui, view: &mut FormView, key: &'static str, v: &[(GlobalId, String)]) {
    let cols = [left("", 1.0)];
    let can = Can { open: true, ..Can::default() };
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with(key), size, &cols, v.len(), chosen(view, key), can, &mut |i, _| Cell::from(v[i].1.clone()));
    view.rows.insert(key, out.row);
    if let Some(i) = out.open {
        view.open = Some(v[i].0);
    }
}

pub fn collides(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let v = layers(s, form, view).0;
    names(ui, view, COLLIDES, &v);
}

pub fn available(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let v = layers(s, form, view).1;
    names(ui, view, AVAILABLE, &v);
}

/// `<-- Add` and `Remove -->`; the other layer has a list of its own and is not touched.
pub fn move_layer(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, add: bool) {
    let (on, off) = layers(s, form, view);
    let (from, key) = if add { (off, AVAILABLE) } else { (on, COLLIDES) };
    let of = from.get(chosen(view, key)).map(|x| x.0);
    let label = tl(if add { "<-- Add" } else { "Remove -->" });
    let hit = ui.add_enabled_ui(of.is_some(), |ui| layout::button(ui, label).clicked()).inner;
    let Some(g) = of.filter(|_| hit) else { return };
    let mut v = links(form);
    v.retain(|x| *x != g);
    if add {
        v.push(g);
    }
    let n = v.len() as i64;
    change(form, view, b"CNAM", "", |x| {
        *x = Value::Array(v.iter().map(|g| Value::Int(i64::from(g.0))).collect());
        true
    });
    change(form, view, b"INTV", "", |x| {
        *x = Value::Int(n);
        true
    });
}

/// Icon of a message: the game does not use it, and no record of the game has one.
pub fn message_icon(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let icon = form.link(b"INAM").map_or_else(|| tl("NONE").to_string(), |g| s.editor_id(g));
    ui.disable();
    layout::button_like(ui, &icon);
}

/// All forms of such a type are edited in one window: another row of their list brings its form into it.
pub fn siblings(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const KEY: &str = "Siblings";
    view.listed = true;
    let sig = form.sig;
    let v = std::mem::take(view.lists.entry(KEY).or_insert_with(|| crate::batch::forms(s, &[sig])));
    let row = v.iter().position(|x| x.0 == form.form).unwrap_or(0);
    let cols = [left("Editor ID", 1.0)];
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with(KEY), size, &cols, v.len(), row, Can::default(), &mut |i, _| Cell::from(v[i].1.clone()));
    if let Some(x) = v.get(out.row).filter(|x| x.0 != form.form) {
        view.switch = Some(x.0);
    }
    view.lists.insert(KEY, v);
}

/// The paths of the camera as the tree of the CK: a path under its parent, neighbours by `Previous`.
pub fn camera_tree(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const KEY: &str = CAMERAS;
    view.listed = true;
    let v = std::mem::take(view.lists.entry(KEY).or_insert_with(|| tree(s)));
    let row = v.iter().position(|x| x.0 == form.form).unwrap_or(0);
    let cols = [left("Camera Path", 1.0)];
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with(KEY), size, &cols, v.len(), row, Can::default(), &mut |i, _| Cell::from(v[i].1.clone()));
    if let Some(x) = v.get(out.row).filter(|x| x.0 != form.form) {
        view.switch = Some(x.0);
    }
    view.lists.insert(KEY, v);
}

const CAMERAS: &str = "Camera tree";

/// Move Up and Move Down among the paths of one parent. The order is of the plugin: what is typed here is written first.
pub fn camera_shift<const UP: bool>(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let can = !form.is_changed() && {
        let near = view.cameras.get_or_insert_with(|| s.camera_paths());
        let near = near.siblings(form.form);
        (if UP { near.first() } else { near.last() }).is_some_and(|e| *e != form.form)
    };
    if ui.add_enabled_ui(can, |ui| layout::button(ui, tl(if UP { "Move Up" } else { "Move Down" })).clicked()).inner {
        let r = s.idle_shift(form.form, UP);
        if r.is_ok() {
            (view.cameras, view.moved) = (None, true);
            view.lists.remove(CAMERAS);
        }
        view.note(r);
    }
}

fn tree(s: &mut Session) -> Vec<(GlobalId, String)> {
    struct Node(GlobalId, String, Option<GlobalId>, Option<GlobalId>);
    let mut all: Vec<Node> = Vec::new();
    for (g, name) in crate::batch::forms(s, &[Sig(*b"CPTH")]) {
        let f = s.open_form(g).ok();
        let to = |field| f.as_ref().and_then(|f| layout::linked(f, b"ANAM", field));
        all.push(Node(g, name, to("Parent"), to("Previous")));
    }
    fn walk(all: &[Node], left: &mut Vec<bool>, parent: Option<GlobalId>, depth: usize, out: &mut Vec<(GlobalId, String)>) {
        let mut before = None;
        while let Some(i) = (0..all.len()).find(|i| left[*i] && all[*i].2 == parent && all[*i].3 == before) {
            left[i] = false;
            before = Some(all[i].0);
            out.push((all[i].0, format!("{}{}", "    ".repeat(depth), all[i].1)));
            walk(all, left, before, depth + 1, out);
        }
    }
    let mut left = vec![true; all.len()];
    let mut out = Vec::new();
    walk(&all, &mut left, None, 0, &mut out);
    // A chain broken by a plugin: what is left goes last.
    out.extend(all.iter().zip(&left).filter(|x| *x.1).map(|(n, _)| (n.0, n.1.clone())));
    out
}

/// What a shot of a camera path is; the table gets it from the form of the shot.
pub fn shot(s: &Session, form: &Form, at: &[u16], i: usize, field: &str) -> String {
    let Some(g) = layout::number(form, at, i, (0, "", "")).filter(|x| *x != 0) else { return String::new() };
    let Some((f, p)) = s.open_form(GlobalId(g as u32)).ok().and_then(|f| f.path(b"DATA").map(|p| (f, p))) else { return String::new() };
    layout::text_at(s, &f, &p, field)
}

/// A cell of a location; an exterior one with its world and place.
pub type LocationCell = (Option<GlobalId>, Option<(GlobalId, i32, i32)>);

/// What a location holds, counted by the CK from the references of the plugins; it is only shown.
fn rows_of(form: &Form, sigs: [S4; 2]) -> Vec<&Vec<Value>> {
    let array = |sig| form.path(sig).and_then(|p| form.value.get_path(&p));
    let mut out = Vec::new();
    for v in sigs.into_iter().filter_map(array) {
        if let Value::Array(a) = v {
            out.extend(a.iter().filter_map(|x| if let Value::Struct(f) = x { Some(f) } else { None }));
        }
    }
    out
}

fn removed(form: &Form, sig: S4) -> Vec<i64> {
    match form.path(sig).and_then(|p| form.value.get_path(&p)) {
        Some(Value::Array(a)) => a.iter().map(id).collect(),
        _ => Vec::new(),
    }
}

fn id(v: &Value) -> i64 {
    if let Value::Int(x) = v { *x } else { 0 }
}

fn shown(ui: &mut Ui, view: &mut FormView, key: &'static str, cols: &[Col], rows: &[i64], cell: &mut dyn FnMut(usize, usize) -> String) {
    let can = Can { open: true, ..Can::default() };
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with(key), size, cols, rows.len(), chosen(view, key), can, &mut |i, c| Cell::from(cell(i, c)));
    view.rows.insert(key, out.row);
    if let Some(i) = out.open {
        view.open = Some(GlobalId(rows[i] as u32));
    }
}

fn name(s: &Session, x: i64) -> String {
    if x == 0 { String::new() } else { s.editor_id(GlobalId(x as u32)) }
}

/// A reference without a name of its own is shown by that of its base.
fn ref_name(s: &Session, x: i64) -> String {
    let own = name(s, x);
    if own.is_empty() { s.stands(GlobalId(x as u32)).map_or(own, |b| b.0) } else { own }
}

fn hex(x: i64) -> String {
    format!("({:08X})", x as u32)
}

pub fn location_refs(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let gone = removed(form, b"RCSR");
    let v: Vec<(i64, i64)> = rows_of(form, [b"LCSR", b"ACSR"]).iter().map(|f| (id(&f[0]), id(&f[1]))).filter(|x| !gone.contains(&x.1)).collect();
    let cols = [left("Loc Ref Type", 0.34), left("Editor ID", 0.33), mid("ID", 0.33)];
    let rows: Vec<i64> = v.iter().map(|x| x.1).collect();
    shown(ui, view, "Location Ref Types", &cols, &rows, &mut |i, c| match c {
        0 => name(s, v[i].0),
        1 => ref_name(s, v[i].1),
        _ => hex(v[i].1),
    });
}

/// The cells of a location: the interiors that name it and the exterior ones it lists. They are found once: all the
/// cells are looked at.
fn cells_of(s: &mut Session, form: &Form, view: &mut FormView) -> Vec<LocationCell> {
    if let Some(v) = &view.location_cells {
        return v.clone();
    }
    let _ = s.build_world();
    let mut v: Vec<LocationCell> = s.interiors_of(form.form).into_iter().map(|g| (Some(g), None)).collect();
    for list in ["Master Worldspace Cells", "Added Worldspace Cells"] {
        let Some(at) = form.list(list) else { continue };
        for i in 0..form.value.element_count(&at) {
            let Some(Value::Struct(f)) = form.value.get_path(&element(form, &at, i)) else { continue };
            let (w, Some(Value::Array(cells))) = (GlobalId(id(&f[0]) as u32), f.get(1)) else { continue };
            for c in cells {
                if let Value::Struct(c) = c {
                    // The Y goes first in the record.
                    let (x, y) = (id(&c[1]) as i32, id(&c[0]) as i32);
                    v.push((s.world().and_then(|m| m.cell_at(w, x, y)), Some((w, x, y))));
                }
            }
        }
    }
    view.location_cells = Some(v.clone());
    v
}

pub fn location_cells(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let v = cells_of(s, form, view);
    let rows: Vec<i64> = v.iter().map(|x| x.0.or(x.1.map(|w| w.0)).map_or(0, |g| i64::from(g.0))).collect();
    // The CK has only the first column, where all cells without a name are the same.
    shown(ui, view, "Cells", &[left("Editor ID", 0.65), left("World Space", 0.35)], &rows, &mut |i, k| {
        let edid = v[i].0.map_or(String::new(), |g| s.editor_id(g));
        match (k, v[i].1) {
            (0, None) => edid,
            (0, Some((_, x, y))) => format!("{} ({x:02}, {y:02})", if edid.is_empty() { crate::cells::DEFAULT_CELL_NAME } else { &edid }),
            (_, w) => w.map_or(String::new(), |w| s.editor_id(w.0)),
        }
    });
}

/// The actors that stand in the cells of the location: the CK does not take them from the record either.
pub fn location_actors(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let cells = cells_of(s, form, view);
    let rows: Vec<i64> = cells.iter().filter_map(|c| c.0).flat_map(|c| s.actors_in(c)).map(|g| i64::from(g.0)).collect();
    let cols = [left("Editor ID", 0.25), mid("ID", 0.25), mid("Location ref type", 0.25), mid("In location", 0.25), mid("Persists in location", 0.25)];
    let of = |g: Option<GlobalId>| g.map_or(String::new(), |g| s.editor_id(g));
    shown(ui, view, "Actors", &cols, &rows, &mut |i, c| {
        let g = GlobalId(rows[i] as u32);
        match c {
            0 => ref_name(s, rows[i]),
            1 => hex(rows[i]),
            2 => of(s.ref_type(g)),
            3 => of(Some(form.form)),
            _ => of(s.persists_in(g)),
        }
    });
}

/// A number the CK writes without zeroes after the point.
pub fn radius(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    layout::short_float(ui, form, view, b"RNAM");
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    pub fn open(name: &str) -> Option<Session> {
        let game = openck_testdata::data_dir()?.parent()?.to_path_buf();
        Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New(name.into()) }).ok()
    }

    #[test]
    fn camera_paths_move() {
        let Some(mut s) = open("OpenCK-camera-test.esp") else { return };
        let all = s.camera_paths();
        let was = all.children.values().max_by_key(|c| c.len()).unwrap().clone();
        assert!(was.len() > 2);
        s.idle_shift(was[1], false).unwrap();
        let now = s.camera_paths().siblings(was[1]).to_vec();
        assert_eq!((now[0], now[1], now[2], now.len()), (was[0], was[2], was[1], was.len()));
        assert_eq!(now[3..], was[3..]);
        // The tree of the window has the same order.
        let place = |t: &[(GlobalId, String)], g| t.iter().position(|x| x.0 == g).unwrap();
        let t = tree(&mut s);
        assert!(place(&t, was[2]) < place(&t, was[1]));
        s.undo().unwrap();
        assert_eq!(s.camera_paths().siblings(was[1]), was);
    }

    #[test]
    fn the_second_weight_waits_for_the_second_value() {
        use crate::made_game::{folder, game, rec};
        let mut data = vec![0u8; 152];
        data[0x40..0x44].copy_from_slice(&5u32.to_le_bytes());
        data[0x54..0x58].copy_from_slice(&4u32.to_le_bytes());
        let s = game("second_weight", vec![rec(b"MGEF", 0x801, "Two", vec![(b"DATA", data)])]);
        let (mut f, mut view) = (s.open_form(GlobalId(0x801)).unwrap(), FormView::default());
        assert_eq!((archetype_of(&mut f, &mut view), at_a_place(&f, &view)), (5, true));
        for (archetype, second, want) in [(5, 24, true), (5, -1, false), (0, 24, false), (34, 24, false)] {
            for (field, x) in [("Archetype", archetype), ("Second Actor Value", second)] {
                change(&mut f, &mut view, b"DATA", field, |v| {
                    *v = Value::Int(x);
                    true
                });
            }
            assert_eq!(has_second(&mut f, &mut view), want, "{archetype} {second}");
        }
        std::fs::remove_dir_all(folder("second_weight")).ok();
    }

    #[test]
    fn counter_effects_are_offered_once() {
        use crate::made_game::{folder, game, rec};
        let s = game("counters", (0x801..0x804).map(|i| rec(b"MGEF", i, &format!("E{i:X}"), vec![])).collect());
        let (mut f, mut view) = (s.open_form(GlobalId(0x801)).unwrap(), FormView::default());
        let all: Vec<_> = (0x801..0x804).map(|i| (GlobalId(i), String::new())).collect();
        let left = |f: &Form| counter_left(f, &all).iter().map(|x| x.0.0).collect::<Vec<_>>();
        assert_eq!(left(&f), [0x802, 0x803]);
        add_counter(&mut f, &mut view, GlobalId(0x803));
        assert!(view.error.is_none());
        assert_eq!((left(&f), countered(&f)), (vec![0x802], vec![GlobalId(0x803)]));
        std::fs::remove_dir_all(folder("counters")).ok();
    }

    /// The numbers are those of the CK: the record of the house names neither its cell nor the actors.
    #[test]
    fn a_house_has_its_cell_and_actors() {
        let Some(mut s) = open("OpenCK-location-test.esp") else { return };
        let f = s.open_form(GlobalId(0x1706E)).unwrap();
        let cells = cells_of(&mut s, &f, &mut FormView::default());
        assert_eq!(cells, [(Some(GlobalId(0x37CC6)), None)]);
        let mut actors: Vec<u32> = s.actors_in(GlobalId(0x37CC6)).iter().map(|g| g.0).collect();
        actors.sort();
        assert_eq!(actors, [0x27EDE, 0x27EE9, 0x54E57]);
        assert_eq!((ref_name(&s, 0x54E57), ref_name(&s, 0x37CD9)), ("LvlBanditWizard".into(), "XMarker".into()));
    }

    #[test]
    fn an_archetype_brings_its_actor_value() {
        let Some(mut s) = open("OpenCK-archetype-test.esp") else { return };
        let g = s.create(Sig(*b"MGEF"), "OpenCKArchetype").unwrap();
        let (mut f, mut view) = (s.open_form(g).unwrap(), FormView::default());
        let value = |f: &Form| i32::from_le_bytes(f.bytes(b"DATA").unwrap()[68..72].try_into().unwrap());
        // Paralysis, Script, Light and back to a value of one's own.
        for (archetype, want) in [(21, 53), (1, -1), (11, 54), (0, 54)] {
            fit_value(&mut f, &mut view, archetype);
            assert_eq!(value(&f), want, "{archetype}");
        }
    }

    #[test]
    fn hidden_markers_are_those_of_sovngarde() {
        let Some(mut s) = open("OpenCK-markers-test.esp") else { return };
        let worlds = s.forms_of(Sig(*b"WRLD"));
        let hidden: Vec<String> = worlds.into_iter().filter(|g| crate::outdoor_knobs::hides_markers(&s.open_form(*g).unwrap())).map(|g| s.editor_id(g)).collect();
        assert!(hidden.iter().any(|n| n == "Sovngarde") && !hidden.iter().any(|n| n == "Tamriel"), "{hidden:?}");
    }

    #[test]
    fn a_cell_gets_currents() {
        let Some(mut s) = open("OpenCK-current-test.esp") else { return };
        s.build_world().unwrap();
        let ids: Vec<GlobalId> = s.world().unwrap().cells.keys().copied().take(200).collect();
        let g = ids.into_iter().find(|g| s.open_form(*g).is_ok_and(|f| f.bytes(b"XWCU").is_none())).unwrap();
        let mut f = s.open_form(g).unwrap();
        crate::reference::set_velocity(&mut f, 1, [0.0, 2.5, 0.0]).unwrap();
        s.apply(&f).unwrap();
        let f = s.open_form(g).unwrap();
        assert_eq!(f.bytes(b"XWCN").unwrap(), 3_u32.to_le_bytes());
        let b = f.bytes(b"XWCU").unwrap();
        assert_eq!((b.len(), &b[20..24]), (48, &2.5_f32.to_le_bytes()[..]));
        assert!(f.bytes(b"XWCS").is_none());
    }
}
