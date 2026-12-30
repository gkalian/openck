//! The effects of a magic item: the table of the CK's windows and its dialog Effect Item (267). The numbers of the cost
//! are counted by the session (docs/ck/form-windows.md#эффекты).

use eframe::egui::{self, Align, Ui};
use openck_plugins::GlobalId;
use openck_session::{EffectLook, Form, Session};

use crate::forms::FormView;
use crate::item_dialogs::{EFFECT, EFFECT_SIZE};
use crate::items::EFFECTS;
use crate::layout::{self, Push, UNIT, number};
use crate::list_box::Col;

type Path<'a> = &'a [u16];

/// Effect `i` with what its magic effect says.
fn look(s: &Session, form: &Form, at: Path, i: usize) -> Option<EffectLook> {
    let magic = GlobalId(number(form, at, i, EFFECTS.cols[0])? as u32);
    let path = [at, &[i as u16, 1]].concat();
    let float = |k: usize| match form.value.get_path(&path) {
        Some(openck_model::Value::Struct(v)) => match v.get(k) {
            Some(openck_model::Value::Float(x)) => *x,
            _ => 0.0,
        },
        _ => 0.0,
    };
    let int = |k: usize| number(form, at, i, EFFECTS.cols[k]).unwrap_or(0) as u32;
    s.effect_look(magic, float(0), int(2), int(3))
}

pub fn sum(s: &Session, form: &Form, at: Path) -> i32 {
    (0..form.value.element_count(at)).filter_map(|i| look(s, form, at, i)).map(|e| e.cost as i32).sum()
}

#[cfg(test)]
pub fn cost_of(s: &Session, form: &Form, at: Path, i: usize) -> Option<f32> {
    look(s, form, at, i).map(|e| e.cost)
}

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: true }
}

pub static COLUMNS: layout::Table = &[
    (col("Index", 0.05), layout::Show::With(|_, _, _, i| i.to_string())),
    (col("Effect Name", 0.3), layout::Show::With(name)),
    (col("Magnitude", 0.12), layout::Show::With(|s, f, at, i| look(s, f, at, i).map_or_else(String::new, |e| format!("{:.2}", e.magnitude)))),
    (col("Area", 0.09), layout::Show::Field(2)),
    // With the seconds it takes to fade, to a whole number.
    (col("Duration", 0.12), layout::Show::With(|s, f, at, i| look(s, f, at, i).map_or_else(String::new, |e| (e.duration as f32 + e.taper).round().to_string()))),
    (col("Cost", 0.09), layout::Show::With(|s, f, at, i| look(s, f, at, i).map_or_else(String::new, |e| (e.cost as i32).to_string()))),
    (col("Magic School", 0.23), layout::Show::With(|s, f, at, i| look(s, f, at, i).map_or_else(String::new, |e| school_name(&e).into()))),
];

/// The CK leaves an effect of no school empty.
fn school_name(e: &EffectLook) -> &'static str {
    if e.school == "None" { "" } else { e.school }
}

/// The name of the magic effect, its editor ID if it has none, with the actor value it works on.
fn name(s: &Session, form: &Form, at: Path, i: usize) -> String {
    let id = || number(form, at, i, EFFECTS.cols[0]).filter(|x| *x != 0).map_or_else(String::new, |x| s.editor_id(GlobalId(x as u32)));
    let Some(e) = look(s, form, at, i) else { return id() };
    let name = if e.name.is_empty() { id() } else { e.name };
    if e.value.is_empty() { name } else { format!("{name} : {}", e.value) }
}

/// The table; a new effect and a double click open the dialog.
pub fn table(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = form.list(EFFECTS.name) else { return };
    let was = (form.value.element_count(&at), view.open);
    let before = form.clone();
    layout::list_table(ui, s, form, view, &EFFECTS, &at, ui.available_size());
    let n = form.value.element_count(&at);
    if n > was.0 || view.open != was.1 {
        view.rows.remove(UNIT_ROW);
    }
    if n > was.0 {
        view.effect = Some(Box::new(before));
    } else if view.open != was.1 {
        view.open = was.1;
        view.effect = Some(Box::new(before));
    }
    if view.effect.is_some() {
        dialog(ui.ctx(), s, form, view, &at);
    }
}

fn dialog(ctx: &egui::Context, s: &mut Session, form: &mut Form, view: &mut FormView, at: Path) {
    let size = egui::Vec2::from(EFFECT_SIZE) * UNIT;
    let mut end = None;
    let shut = crate::look::dialog_of(ctx, "effect_item", crate::i18n::tl("Effect Item"), Some(size), |ui| {
        layout::placed(ui, s, form, view, &EFFECT);
        // Its own buttons, not those of the window of the form.
        end = view.press.take().map(|p| p == Push::Ok);
    });
    // An effect of nothing cannot be kept.
    let row = view.row_of(EFFECTS.name);
    let empty = number(form, at, row, EFFECTS.cols[0]).unwrap_or(0) == 0;
    match end.or(shut.then_some(false)) {
        Some(true) if !empty => view.effect = None,
        Some(false) => {
            if let Some(was) = view.effect.take() {
                *form = *was;
            }
        }
        _ => {}
    }
}

/// The chosen effect.
fn chosen(s: &Session, form: &Form, view: &FormView) -> Option<EffectLook> {
    look(s, form, &form.list(EFFECTS.name)?, view.row_of(EFFECTS.name))
}

fn label(ui: &mut Ui, text: &str) {
    layout::label_in(ui, ui.max_rect(), text, Align::Min);
}

pub fn casting(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    label(ui, chosen(s, form, view).map_or("", |e| crate::i18n::tl(e.casting)));
}

pub fn delivery(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    label(ui, chosen(s, form, view).map_or("", |e| crate::i18n::tl(e.delivery)));
}

pub fn base(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    label(ui, &chosen(s, form, view).map_or_else(String::new, |e| (e.base as i32).to_string()));
}

pub fn total(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    label(ui, &chosen(s, form, view).map_or_else(String::new, |e| (e.cost as i32).to_string()));
}

pub fn whole(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let x = form.list(EFFECTS.name).map_or(0, |at| sum(s, form, &at));
    label(ui, &x.to_string());
}

pub fn taper(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    label(ui, &format!("{:.1} {}", chosen(s, form, view).map_or(0.0, |e| e.taper), crate::i18n::tl("sec.")));
}

pub fn full(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    label(ui, &format!("{:.1} {}", chosen(s, form, view).map_or(0.0, |e| e.taper + e.duration as f32), crate::i18n::tl("sec.")));
}

pub fn level(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    label(ui, chosen(s, form, view).map_or("", |e| crate::i18n::tl(e.level)));
}

const NO_DURATION: u32 = 0x200;
const NO_MAGNITUDE: u32 = 0x400;
const NO_AREA: u32 = 0x800;

/// A number of the chosen effect: grey and empty where the magic effect has none.
fn amount(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, k: usize, none: u32) {
    if chosen(s, form, view).is_some_and(|e| e.flags & none != 0) {
        ui.disable();
        layout::button_like(ui, "");
    } else {
        layout::one_of(ui, s, form, view, &EFFECTS, k);
    }
}

pub fn magnitude(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    amount(ui, s, form, view, 1, NO_MAGNITUDE);
}

pub fn area(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    amount(ui, s, form, view, 2, NO_AREA);
}

const UNIT_ROW: &str = "effect unit";
/// Seconds in a unit of the duration.
const UNITS: [(&str, u32); 4] = [("s", 1), ("m", 60), ("h", 3600), ("d", 86400)];

/// The unit the duration is shown in: the largest that divides it, until another is chosen.
fn unit(view: &mut FormView, duration: u32) -> usize {
    let best = if duration == 0 { 0 } else { UNITS.iter().rposition(|u| duration.is_multiple_of(u.1)).unwrap_or(0) };
    *view.rows.entry(UNIT_ROW).or_insert(best)
}

fn set_duration(form: &mut Form, view: &mut FormView, x: u32) {
    if let Some(at) = form.list(EFFECTS.name) {
        let row = view.row_of(EFFECTS.name);
        layout::set_number(form, view, &at, row, EFFECTS.cols[3], i64::from(x));
    }
}

pub fn duration(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(e) = chosen(s, form, view).filter(|e| e.flags & NO_DURATION == 0) else {
        ui.disable();
        return layout::button_like(ui, "");
    };
    let k = UNITS[unit(view, e.duration)].1;
    let mut x = e.duration / k;
    if ui.add(egui::DragValue::new(&mut x).range(0..=u32::MAX / k)).changed() {
        set_duration(form, view, x * k);
    }
}

/// Another unit: the number stays, the duration changes.
pub fn duration_unit(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let now = chosen(s, form, view).map_or(0, |e| e.duration);
    let was = unit(view, now);
    let mut to = was;
    egui::ComboBox::from_id_salt(UNIT_ROW).selected_text(UNITS[was].0).width(ui.available_width()).show_ui(ui, |ui| {
        for (i, u) in UNITS.iter().enumerate() {
            ui.selectable_value(&mut to, i, u.0);
        }
    });
    if to != was {
        view.rows.insert(UNIT_ROW, to);
        set_duration(form, view, (now / UNITS[was].1).saturating_mul(UNITS[to].1));
    }
}

pub fn conditions(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = form.list(EFFECTS.name) else { return };
    let row = view.row_of(EFFECTS.name);
    if row >= form.value.element_count(&at) {
        return;
    }
    let el = layout::element(form, &at, row);
    let was = std::mem::replace(&mut view.exact, false);
    // The controls here are not at places of their own.
    ui.set_style(ui.ctx().style());
    let rect = ui.max_rect();
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("effect_conditions").auto_shrink([false, false]).show(&mut inner, |ui| {
        layout::conds_inside(ui, s, form, view, &el, "Conditions");
    });
    view.exact = was;
}

/// The effects or Auto-Calculate are not those the form was opened with.
fn recount(form: &Form, sig: &[u8; 4]) -> bool {
    let Some(at) = form.list(EFFECTS.name) else { return false };
    let effects = |v: &openck_model::RecordValue| v.items.iter().filter(|i| i.path().is_some_and(|p| p.starts_with(&at))).cloned().collect::<Vec<_>>();
    let mut old = form.clone();
    old.value = form.original.clone();
    let auto = |f: &Form| f.bytes(sig).is_some_and(|b| b.get(4).is_some_and(|x| x & 1 == 0));
    effects(&form.value) != effects(&form.original) || auto(form) != auto(&old)
}

/// As the CK does at OK: an enchantment with Auto-Calc that was edited gets the counted cost and amount, which its window
/// shows all along (`EnchArmorResistShockBase`: 373 in the game, 196 after OK, 2026-12-30).
pub fn settle_cost(s: &Session, form: &mut Form) -> openck_session::Result<()> {
    let Some(mut b) = form.bytes(b"ENIT").filter(|b| form.sig.0 == *b"ENCH" && b.len() >= 16 && b[4] & 1 == 0) else { return Ok(()) };
    let x = form.list(EFFECTS.name).map_or(0, |at| sum(s, form, &at)).to_le_bytes();
    if b[..4] == x && b[12..16] == x {
        return Ok(());
    }
    b[..4].copy_from_slice(&x);
    b[12..16].copy_from_slice(&x);
    form.set_bytes(b"ENIT", Some(&b))
}

/// The cost in SPIT or ENIT: counted from the effects while Auto-Calculate is on, and then kept in the record as well.
/// The amount of an enchantment goes with it.
fn cost(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4]) {
    let Some(mut b) = form.bytes(sig).filter(|b| b.len() >= 16 || form.sig.0 != *b"ENCH" && b.len() >= 8) else { return };
    let was = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let mut x = was;
    if b[4] & 1 == 0 {
        x = form.list(EFFECTS.name).map_or(0, |at| sum(s, form, &at));
        ui.disable();
        layout::button_like(ui, &x.to_string());
        // Only after an edit of what it is counted from: many records of the game keep an old price.
        if !form.editable || !recount(form, sig) {
            return;
        }
    } else {
        ui.add(egui::DragValue::new(&mut x).range(0..=i32::MAX));
    }
    if x != was {
        if form.sig.0 == *b"ENCH" && (b[4] & 1 == 0 || b[12..16] == b[..4]) {
            b[12..16].copy_from_slice(&x.to_le_bytes());
        }
        b[..4].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes(sig, Some(&b)));
    }
}

pub fn potion_value(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    cost(ui, s, form, view, b"ENIT");
}

/// Left from Fallout: the list of the CK is unused actor values without names, and no potion of the game has one. Only
/// shown; it is edited in All Fields.
pub fn addiction(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    let x = form.bytes(b"ENIT").and_then(|b| Some(u32::from_le_bytes(b.get(8..12)?.try_into().ok()?))).unwrap_or(0);
    ui.disable();
    layout::button_like(ui, &if x == 0 { crate::i18n::tl("NONE").to_string() } else { format!("{x:08X}") });
}

pub fn ingredient_value(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    cost(ui, s, form, view, b"ENIT");
}

pub fn enchantment_cost(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    cost(ui, s, form, view, b"ENIT");
}

/// Ench Amount: while Auto-Calc is on the CK shows the counted cost here too, whatever the record keeps.
pub fn enchantment_amount(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut b) = form.bytes(b"ENIT").filter(|b| b.len() >= 16) else { return };
    if !manual(form, view) {
        let x = form.list(EFFECTS.name).map_or(0, |at| sum(s, form, &at));
        ui.disable();
        layout::button_like(ui, &x.to_string());
        return;
    }
    let mut x = i32::from_le_bytes([b[12], b[13], b[14], b[15]]);
    if ui.add(egui::DragValue::new(&mut x).range(0..=i32::MAX)).changed() {
        b[12..16].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes(b"ENIT", Some(&b)));
    }
}

/// Auto-Calc of an enchantment is off: its numbers are edited.
pub fn manual(form: &Form, _: &FormView) -> bool {
    form.bytes(b"ENIT").is_some_and(|b| b.get(4).is_some_and(|x| x & 1 == 1))
}

pub fn spell_cost(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    cost(ui, s, form, view, b"SPIT");
}

/// The school of a spell: that of its dearest effect, the first of equal ones; the costs are whole.
pub fn school(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let at = form.list(EFFECTS.name).unwrap_or_default();
    let all = (0..form.value.element_count(&at)).filter_map(|i| look(s, form, &at, i));
    let top = all.reduce(|a, b| if b.cost as i32 > a.cost as i32 { b } else { a });
    label(ui, crate::i18n::tl(top.map_or("(No Effects)", |e| school_name(&e))));
}

/// Test concatenated effect descriptions: what the game will show, with the numbers in it.
pub fn describe(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let r = layout::button(ui, crate::i18n::tl("Test concatenated effect descriptions"));
    let id = r.id.with("text");
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let at = form.list(EFFECTS.name).unwrap_or_default();
    egui::popup_above_or_below_widget(ui, id, &r, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_min_width(320.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let all: Vec<String> = (0..form.value.element_count(&at)).filter_map(|i| look(s, form, &at, i)).map(|e| e.description).filter(|t| !t.is_empty()).collect();
        ui.label(if all.is_empty() { crate::i18n::tl("No description").to_string() } else { all.join(" ") });
    });
}
