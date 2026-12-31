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
    look_through(s, form, view, &at);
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
    } else if let Some(i) = view.effects_unfit.then(|| unfit(s, form, &at)).flatten() {
        ask(ui.ctx(), s, form, view, &at, i);
    } else {
        view.effects_unfit = false;
    }
}

/// The casting and the delivery the effects of the item must have: its own; a scroll is always Fire and Forget, a potion
/// and an ingredient are Fire and Forget on Self.
fn way_of_item(form: &Form) -> Option<(u32, u32)> {
    let (sig, casting, delivery): (&[u8; 4], usize, usize) = match &form.sig.0 {
        b"SPEL" | b"SCRL" => (b"SPIT", 16, 20),
        b"ENCH" => (b"ENIT", 8, 16),
        _ => return Some((1, 0)),
    };
    let b = form.bytes(sig)?;
    let at = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    Some((if form.sig.0 == *b"SCRL" { 1 } else { at(casting)? }, at(delivery)?))
}

/// The first effect that does not go with the item.
fn unfit(s: &Session, form: &Form, at: Path) -> Option<usize> {
    let way = way_of_item(form)?;
    (0..form.value.element_count(at)).find(|i| {
        let g = GlobalId(number(form, at, *i, EFFECTS.cols[0]).unwrap_or(0) as u32);
        s.effect_way(g).is_some_and(|w| w != way)
    })
}

/// The effects are asked about when the casting or the delivery changes, not in an item that was opened so.
fn look_through(s: &Session, form: &Form, view: &mut FormView, at: Path) {
    let Some(way) = way_of_item(form) else { return };
    if let Some((g, was)) = view.effect_way.replace((form.form, way))
        && (g, was) != (form.form, way)
    {
        view.lists.remove(FITTING);
        view.effects_unfit = g == form.form && form.editable && unfit(s, form, at).is_some();
    }
}

/// The question of the CK. It deletes on Cancel and then misses the next effect; here each is asked about, and closing the
/// question leaves the effects as they are.
fn ask(ctx: &egui::Context, s: &Session, form: &mut Form, view: &mut FormView, at: Path, i: usize) {
    use crate::i18n::tl;
    use crate::look::{buttons, push};
    let mut end = None;
    let shut = crate::look::dialog_of(ctx, "effect_unfit", tl("Invalid Effect Item"), None, |ui| {
        ui.label(name(s, form, at, i));
        ui.label(tl("Its casting or delivery is not that of the item."));
        buttons(ui, |ui| {
            for (text, edit) in [("Edit", true), ("Delete", false)] {
                if push(ui, text).clicked() {
                    end = Some(edit);
                }
            }
        });
    });
    match end {
        Some(true) => {
            view.rows.insert(EFFECTS.name, i);
            view.rows.remove(UNIT_ROW);
            view.effect = Some(Box::new(form.clone()));
        }
        Some(false) => view.note(form.list_remove(EFFECTS.name, i)),
        None if shut => view.effects_unfit = false,
        None => {}
    }
}

const FITTING: &str = "effects that fit";

/// The magic effect: only those with the casting and the delivery of the item are offered, as in the CK (2026-12-31).
pub fn effect(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = form.list(EFFECTS.name) else { return };
    let row = view.row_of(EFFECTS.name);
    let Some(cur) = number(form, &at, row, EFFECTS.cols[0]) else { return };
    let types = [openck_esp::Sig(*b"MGEF")];
    if !view.lists.contains_key(FITTING) {
        let way = way_of_item(form);
        let mut all = crate::batch::forms(s, &types);
        all.retain(|(g, _)| s.effect_way(*g) == way);
        view.lists.insert(FITTING, all);
    }
    let cur = Some(GlobalId(cur as u32)).filter(|g| g.0 != 0);
    if let Some(Some(g)) = crate::forms::choose(ui, s, view, FITTING, &types, cur) {
        layout::set_number(form, view, &at, row, EFFECTS.cols[0], i64::from(g.0));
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
        Some(true) if !empty => {
            view.effect = None;
            drop_area(s, form, view, at, row);
        }
        Some(false) => {
            if let Some(was) = view.effect.take() {
                *form = *was;
            }
        }
        _ => {}
    }
}

/// OK of the CK's dialog leaves no area to an effect whose magic effect has none (`GrandHealingScroll`, 2026-12-31).
fn drop_area(s: &Session, form: &mut Form, view: &mut FormView, at: Path, row: usize) {
    if look(s, form, at, row).is_some_and(|e| e.flags & NO_AREA != 0) && number(form, at, row, EFFECTS.cols[2]) != Some(0) {
        layout::set_number(form, view, at, row, EFFECTS.cols[2], 0);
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

/// As the CK does at OK: a magic item with Auto-Calc that was edited in any way, be it only the name, gets the counted
/// cost, which its window shows all along (`FortifyHealRate04`: 3136 in the game, 522 after OK, 2026-12-31); with an
/// enchantment goes its amount. After an edit of the effects a spell and a scroll also get the charge time: the longest
/// casting time of the effects. Without such an edit the CK clears the charge time, which is its mistake.
pub fn settle_cost(s: &Session, form: &mut Form) -> openck_session::Result<()> {
    let (sig, least): (&[u8; 4], usize) = match &form.sig.0 {
        b"ENCH" => (b"ENIT", 16),
        b"ALCH" => (b"ENIT", 8),
        b"SPEL" | b"SCRL" => (b"SPIT", 16),
        _ => return Ok(()),
    };
    let Some(mut b) = form.bytes(sig).filter(|b| b.len() >= least && b[4] & 1 == 0) else { return Ok(()) };
    let was = b.clone();
    let at = form.list(EFFECTS.name).unwrap_or_default();
    let x = sum(s, form, &at).to_le_bytes();
    b[..4].copy_from_slice(&x);
    match &form.sig.0 {
        b"ENCH" => b[12..16].copy_from_slice(&x),
        b"SPEL" | b"SCRL" if recount(form, sig) => {
            let all = (0..form.value.element_count(&at)).filter_map(|i| look(s, form, &at, i));
            b[12..16].copy_from_slice(&all.fold(0.0f32, |t, e| t.max(e.charge)).to_le_bytes());
        }
        _ => {}
    }
    if b == was { Ok(()) } else { form.set_bytes(sig, Some(&b)) }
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

/// SPIT: the casting and the delivery.
fn way(form: &Form) -> (u32, u32) {
    let b = form.bytes(b"SPIT").unwrap_or_default();
    let at = |i: usize| b.get(i..i + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    (at(16), at(20))
}

/// Every pair of casting and delivery was tried in the CK (2026-12-31): the duration is for concentration, and never of a
/// scroll; the range is for a target actor or place.
fn has_duration(form: &Form) -> bool {
    form.sig.0 == *b"SPEL" && way(form).0 == 2
}

fn has_range(form: &Form) -> bool {
    matches!(way(form).1, 3 | 4)
}

/// The field, or what the CK shows in it while it is grey; the record keeps its number.
fn or_grey(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, on: bool, grey: &str, w: &'static layout::W) {
    if on {
        return layout::placed(ui, s, form, view, w);
    }
    ui.disable();
    layout::button_like(ui, grey);
}

pub fn charge_time(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    // The CK shows 0.0 while it is grey, whatever the record has; the number says more.
    if form.bytes(b"SPIT").is_some_and(|b| b.get(4).is_some_and(|x| x & 1 == 0)) {
        ui.disable();
    }
    layout::placed(ui, s, form, view, &layout::W::F(b"SPIT", "Charge Time", "Charge Time"));
}

pub fn cast_duration(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let on = has_duration(form);
    or_grey(ui, s, form, view, on, "", &layout::W::F(b"SPIT", "Cast Duration", "Cast Duration"));
}

pub fn range(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let on = has_range(form);
    or_grey(ui, s, form, view, on, "", &layout::W::F(b"SPIT", "Range", "Range"));
}

/// Always the same in the window of a scroll, whatever the record says (3 in the game).
pub fn scroll_casting(ui: &mut Ui, _: &mut Session, _: &mut Form, _: &mut FormView) {
    ui.disable();
    layout::button_like(ui, crate::i18n::tl("Fire and Forget"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_and_range_go_with_casting_and_delivery() {
        use crate::made_game::{folder, game, rec};
        let spit = |cast: u32, delivery: u32| {
            let mut b = vec![0u8; 36];
            b[16..20].copy_from_slice(&cast.to_le_bytes());
            b[20..24].copy_from_slice(&delivery.to_le_bytes());
            vec![(b"SPIT", b)]
        };
        let ways: Vec<(u32, u32)> = (0..3).flat_map(|c| (0..5).map(move |d| (c, d))).collect();
        let mut all: Vec<_> = ways.iter().zip(0x801..).map(|(w, i)| rec(b"SPEL", i, &format!("S{i:X}"), spit(w.0, w.1))).collect();
        all.push(rec(b"SCRL", 0x900, "Paper", spit(2, 3)));
        let s = game("spell_fields", all);
        for (w, i) in ways.iter().zip(0x801..) {
            let f = s.open_form(GlobalId(i)).unwrap();
            // Concentration; Target Actor and Target Location.
            assert_eq!((has_duration(&f), has_range(&f)), (w.0 == 2, w.1 >= 3), "{w:?}");
        }
        let f = s.open_form(GlobalId(0x900)).unwrap();
        assert_eq!((has_duration(&f), has_range(&f)), (false, true));
        std::fs::remove_dir_all(folder("spell_fields")).ok();
    }

    #[test]
    fn effects_go_with_the_item() {
        use crate::made_game::{folder, game, rec};
        let effect = |c: u32, d: u32| {
            let mut b = vec![0u8; 152];
            b[0x50..0x54].copy_from_slice(&c.to_le_bytes());
            b[0x54..0x58].copy_from_slice(&d.to_le_bytes());
            vec![(b"DATA", b)]
        };
        let with = |sig: &'static [u8; 4], mut b: Vec<u8>, at: [usize; 2], way: [u32; 2]| {
            at.iter().zip(way).for_each(|(i, x)| b[*i..i + 4].copy_from_slice(&x.to_le_bytes()));
            let one = |g: u32| [(b"EFID", g.to_le_bytes().to_vec()), (b"EFIT", vec![0; 12])];
            [vec![(sig, b)], [one(0x801), one(0x802), one(0x801)].concat()].concat()
        };
        let all = vec![
            rec(b"MGEF", 0x801, "Self", effect(1, 0)),
            rec(b"MGEF", 0x802, "Aimed", effect(1, 2)),
            rec(b"SPEL", 0x803, "Spell", with(b"SPIT", vec![0; 36], [16, 20], [1, 2])),
            rec(b"SCRL", 0x804, "Scroll", with(b"SPIT", vec![0; 36], [16, 20], [3, 2])),
            rec(b"ENCH", 0x805, "Ench", with(b"ENIT", vec![0; 36], [8, 16], [1, 2])),
            rec(b"ALCH", 0x806, "Potion", with(b"ENIT", vec![0; 20], [8, 16], [0, 0])),
        ];
        let s = game("effects_fit", all);
        for (g, way, bad) in [(0x803, (1, 2), 0), (0x804, (1, 2), 0), (0x805, (1, 2), 0), (0x806, (1, 0), 1)] {
            let f = s.open_form(GlobalId(g)).unwrap();
            let at = f.list(EFFECTS.name).unwrap();
            assert_eq!((way_of_item(&f), unfit(&s, &f, &at)), (Some(way), Some(bad)), "{g:X}");
        }
        // Nothing is asked at first; a changed delivery is asked about until nothing is left that does not fit.
        let mut f = s.open_form(GlobalId(0x803)).unwrap();
        let (mut view, at) = (FormView::default(), f.list(EFFECTS.name).unwrap());
        look_through(&s, &f, &mut view, &at);
        assert!(!view.effects_unfit);
        let mut b = f.bytes(b"SPIT").unwrap();
        b[20] = 0;
        f.set_bytes(b"SPIT", Some(&b)).unwrap();
        look_through(&s, &f, &mut view, &at);
        assert!(view.effects_unfit);
        assert_eq!(unfit(&s, &f, &at), Some(1));
        f.list_remove(EFFECTS.name, 1).unwrap();
        assert_eq!((unfit(&s, &f, &at), f.value.element_count(&at)), (None, 2));
        std::fs::remove_dir_all(folder("effects_fit")).ok();
    }

    #[test]
    fn ok_counts_the_cost_and_the_charge() {
        use crate::made_game::{folder, game, rec};
        let effect = |flags: u32, charge: f32| {
            let mut d = vec![0u8; 152];
            d[..4].copy_from_slice(&flags.to_le_bytes());
            d[4..8].copy_from_slice(&10f32.to_le_bytes());
            d[0x30..0x34].copy_from_slice(&charge.to_le_bytes());
            vec![(b"DATA", d)]
        };
        let effects = || {
            let one = |g: u32| [(b"EFID", g.to_le_bytes().to_vec()), (b"EFIT", [&2f32.to_le_bytes()[..], &15u32.to_le_bytes(), &0u32.to_le_bytes()].concat())];
            [one(0x801), one(0x802)].concat()
        };
        let spell = |flag: u8| {
            let mut b = vec![0u8; 36];
            (b[0], b[4]) = (99, flag);
            b[12..16].copy_from_slice(&3f32.to_le_bytes());
            [vec![(b"SPIT", b)], effects()].concat()
        };
        let all = vec![rec(b"MGEF", 0x801, "Wide", effect(NO_AREA, 0.5)), rec(b"MGEF", 0x802, "Slow", effect(0, 1.5)), rec(b"SPEL", 0x803, "Auto", spell(0)), rec(b"SPEL", 0x804, "Hand", spell(1))];
        let s = game("spell_ok", all);
        let read = |f: &Form| {
            let b = f.bytes(b"SPIT").unwrap();
            (i32::from_le_bytes(b[..4].try_into().unwrap()), f32::from_le_bytes(b[12..16].try_into().unwrap()))
        };
        let mut f = s.open_form(GlobalId(0x803)).unwrap();
        let (mut view, at) = (FormView::default(), f.list(EFFECTS.name).unwrap());
        // Other edits leave the charge time.
        settle_cost(&s, &mut f).unwrap();
        assert_eq!(read(&f), (sum(&s, &f, &at), 3.0));
        assert_ne!(read(&f).0, 99);
        // The first effect loses the area, the second keeps it; the effects have changed.
        (0..2).for_each(|i| drop_area(&s, &mut f, &mut view, &at, i));
        assert_eq!([0, 1].map(|i| number(&f, &at, i, EFFECTS.cols[2])), [Some(0), Some(15)]);
        settle_cost(&s, &mut f).unwrap();
        assert_eq!(read(&f), (sum(&s, &f, &at), 1.5));
        // By hand everything stays.
        let mut f = s.open_form(GlobalId(0x804)).unwrap();
        settle_cost(&s, &mut f).unwrap();
        assert_eq!(read(&f), (99, 3.0));
        std::fs::remove_dir_all(folder("spell_ok")).ok();
    }
}
