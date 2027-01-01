//! Parts of the windows of items (docs/ck/form-windows.md): Weapon, Armor, Ammo, Book, Misc Item, Potion.

use eframe::egui::{Ui, vec2};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::W::*;
use crate::layout::{List, W, number, set_number};
use crate::list_box::{self, Can, Col};

/// The record flag Non-Playable.
pub const NON_PLAYABLE: u32 = 0x4;

pub const SCRIPTS: W = W::Scripts;
pub const KEYWORDS: W = Ids(b"KWDA", "Keywords");

pub static EFFECTS: List = List {
    conds: Some(2),
    table: crate::spell_effects::COLUMNS,
    ..List::new(
        "Effects",
        "Effects",
        &[(0, "", "Effect"), (1, "Magnitude", "Magnitude"), (1, "Area", "Area"), (1, "Duration", "Duration")],
    )
};

pub const SKIN_SLOTS: W = Own(biped);

/// Damage per second, as the CK counts it ⚠: damage times speed.
pub fn dps(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut setting = |name: &'static str, default: f32| *view.settings.entry(name).or_insert_with(|| s.game_setting(name).unwrap_or(default));
    let x = crate::follow::damage_a_second(form, &mut setting);
    ui.disable();
    crate::layout::button_like(ui, &x.to_string());
}

/// How long the name is and how long the CK wants it to be at most.
pub fn name_length(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let n = form.path(b"FULL").map_or(0, |p| s.form_text(form, &p).chars().count());
    crate::layout::label_in(ui, ui.max_rect(), &format!("{n}/{NAME}"), eframe::egui::Align::Min);
}

/// From the CK's window of a weapon.
const NAME: usize = 24;

/// What a book teaches: the flags say how the number after them is read.
fn teach(ui: &mut Ui, form: &mut Form, view: &mut FormView, kind: u8, label: &'static str) {
    let Some(mut b) = form.bytes(b"DATA").filter(|b| b.len() >= 8) else { return };
    let on = b[0] & 5 == kind;
    if ui.radio(on, tl(label)).clicked() && !on {
        b[0] = b[0] & !5 | kind;
        // The first skill of the list.
        let first: i32 = if kind == 1 { 6 } else { 0 };
        b[4..8].copy_from_slice(&first.to_le_bytes());
        view.note(form.set_bytes(b"DATA", Some(&b)));
    }
}

pub fn teaches_skill(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    teach(ui, form, view, 1, "Skill");
}

pub fn teaches_spell(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    teach(ui, form, view, 4, "Spell");
}

/// The skill or the spell; NONE makes a book that teaches nothing.
pub fn taught(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut b) = form.bytes(b"DATA").filter(|b| b.len() >= 8) else { return };
    let cur = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let mut x = cur;
    match b[0] & 5 {
        1 => {
            let name = |k: u32| SKILLS.get((k as usize).wrapping_sub(6)).copied().unwrap_or("?");
            let list = eframe::egui::ComboBox::from_id_salt("skill").selected_text(name(cur)).width(ui.available_width()).truncate();
            list.show_ui(ui, |ui| {
                ui.selectable_value(&mut x, u32::MAX, tl("NONE"));
                for k in 6..24 {
                    ui.selectable_value(&mut x, k, name(k));
                }
            });
        }
        4 => {
            let g = Some(GlobalId(cur)).filter(|g| g.0 != 0);
            if let Some(g) = crate::forms::choose(ui, s, view, "SPEL", &[Sig(*b"SPEL")], g) {
                x = g.map_or(0, |g| g.0);
                if x == 0 {
                    b[0] &= !5;
                }
            }
        }
        _ => {
            ui.disable();
            crate::layout::button_like(ui, "");
        }
    }
    if x != cur {
        if x == u32::MAX {
            b[0] &= !5;
        }
        b[4..8].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes(b"DATA", Some(&b)));
    }
}

pub const SKILLS: [&str; 18] = [
    "One-Handed", "Two-Handed", "Archery", "Block", "Smithing", "Heavy Armor", "Light Armor", "Pickpocket", "Lockpicking", "Sneak",
    "Alchemy", "Speech", "Alteration", "Conjuration", "Destruction", "Illusion", "Restoration", "Enchanting",
];

static ARMATURE: List = List::new("Armature", "Models", &[(0, "", "Armor Addon")]);

/// The models of an armor; the CK lists those that fit its race unless Show All is on.
pub fn armature(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = form.list(ARMATURE.name) else { return };
    let col = ARMATURE.cols[0];
    let race = form.link(b"RNAM");
    let n = form.value.element_count(&at);
    let all: Vec<(usize, GlobalId)> = (0..n).filter_map(|i| Some((i, GlobalId(number(form, &at, i, col)? as u32)))).collect();
    let v: Vec<_> = all.iter().copied().filter(|(_, g)| view.all_models || race.is_none_or(|r| s.addon_fits(*g, r))).collect();
    let row = view.rows.get("Armature").copied().unwrap_or(usize::MAX);
    let cols = [Col { title: "", share: 1.0, center: false }];
    let can = Can { new: &["Add"], delete: true, open: true, ..Can::default() };
    let id = ui.id().with("armature");
    let out = list_box::show(ui, id, ui.available_size(), &cols, v.len(), row, can, &mut |i, _| s.editor_id(v[i].1).into());
    view.rows.insert("Armature", out.row);
    if let Some(i) = out.open {
        view.open = Some(v[i].1);
    }
    if let Some(i) = out.delete {
        view.note(form.value.remove_member(&[&at[..], &[v[i].0 as u16]].concat()));
        return;
    }
    let addon = [Sig(*b"ARMA")];
    let mut add = out.dropped.filter(|g| s.sig_of(*g) == Some(addon[0]));
    let popup = ui.id().with(("add", "picker"));
    if out.new.is_some() {
        ui.memory_mut(|m| m.open_popup(popup));
    }
    if ui.memory(|m| m.is_popup_open(popup)) {
        let under = ui.interact(out.rect.unwrap_or(ui.max_rect()), id.with("under"), eframe::egui::Sense::hover());
        let list = view.lists.entry("ARMA").or_insert_with(|| crate::batch::forms(s, &addon));
        if let Some(Some(i)) = crate::batch::picker(ui, "add", &under, list.len(), |i| list[i].1.clone(), false) {
            add = Some(list[i].0);
        }
    }
    if let Some(g) = add.filter(|g| all.iter().all(|x| x.1 != *g)) {
        crate::layout::make(s, form, view, &ARMATURE, &at, 0, None);
        set_number(form, view, &at, n, col, i64::from(g.0));
    }
}

pub fn show_all(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    crate::layout::tick(ui, &mut view.all_models, "Show All");
}

/// The rating is kept as hundredths.
pub fn rating(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let raw = form.bytes(b"DNAM").filter(|b| b.len() >= 4).map_or(0, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut x = f64::from(raw) / 100.0;
    if ui.add(eframe::egui::DragValue::new(&mut x).speed(0.1).fixed_decimals(2).range(0.0..=655.35)).changed() {
        view.note(form.set_bytes(b"DNAM", Some(&((x * 100.0).round() as i32).to_le_bytes())));
    }
}

/// The slots as the list of the CK: the names are those of the race, a click turns a slot on and off.
fn slot_list(ui: &mut Ui, s: &mut Session, form: &Form, view: &mut FormView, x: &mut u32) {
    let race = if form.sig.0 == *b"RACE" { Some(form.form) } else { form.link(b"RNAM") };
    if view.slots.as_ref().is_none_or(|v| v.0 != race) {
        view.slots = Some((race, s.slot_names(race)));
    }
    let names = view.slots.as_ref().map_or(&[][..], |v| &v.1);
    let rect = ui.max_rect();
    let v = ui.visuals().clone();
    ui.painter().rect(rect, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, eframe::egui::StrokeKind::Inside);
    let mut inner = ui.new_child(eframe::egui::UiBuilder::new().max_rect(rect.shrink(1.0)));
    // All of them where they fit, a list to scroll where they do not.
    let h = (inner.available_height() / 32.0).max(13.0);
    eframe::egui::ScrollArea::vertical().id_salt("slots").auto_shrink([false, false]).show(&mut inner, |ui| slot_rows(ui, h, names, x));
}

fn slot_rows(ui: &mut Ui, h: f32, names: &[String], x: &mut u32) {
    let v = ui.visuals().clone();
    let inner = ui.allocate_exact_size(vec2(ui.available_width(), h * 32.0), eframe::egui::Sense::hover()).0;
    for i in 0..32 {
        let r = eframe::egui::Rect::from_min_size(inner.min + vec2(0.0, h * i as f32), vec2(inner.width(), h));
        let on = *x >> i & 1 == 1;
        if ui.interact(r, ui.id().with(("slot", i)), eframe::egui::Sense::click()).clicked() {
            *x ^= 1 << i;
        }
        if on {
            ui.painter().rect_filled(r, 0.0, v.selection.bg_fill);
        }
        let text = format!("{} - {}", 30 + i, names.get(i).filter(|n| !n.is_empty()).map_or(tl("Unnamed"), |n| n));
        let color = if on { v.selection.stroke.color } else { v.widgets.inactive.fg_stroke.color };
        let font = eframe::egui::TextStyle::Body.resolve(ui.style());
        ui.painter().with_clip_rect(r).text(r.left_center() + vec2(4.0, 0.0), eframe::egui::Align2::LEFT_CENTER, text, font, color);
    }
}

/// Slot 39 of a body template and the record flag Shield.
const SHIELD_SLOT: u32 = 1 << 9;
const SHIELD: u32 = 0x40;

/// The slots of a body template in four columns; the names of the first half are the CK's.
pub fn biped(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const NAMES: [(usize, &str); 16] = [
        (0, "Head"), (1, "Hair"), (2, "Body"), (3, "Hands"), (4, "Forearms"), (5, "Amulet"), (6, "Ring"), (7, "Feet"), (8, "Calves"),
        (9, "Shield"), (10, "Tail"), (11, "LongHair"), (12, "Circlet"), (13, "Ears"), (20, "DecapitateHead"), (21, "Decapitate"),
    ];
    let sig = if form.bytes(b"BOD2").is_none() && form.bytes(b"BODT").is_some() { b"BODT" } else { b"BOD2" };
    let mut b = form.bytes(sig).unwrap_or_else(|| vec![0; 8]);
    let was = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let mut x = was;
    if view.exact {
        slot_list(ui, s, form, view, &mut x);
    } else {
        ui.columns(4, |c| {
            for i in 0..32 {
                let name = NAMES.iter().find(|(k, _)| *k == i).map_or(if i == 31 { "FX01" } else { "" }, |(_, n)| n);
                let mut on = x >> i & 1 == 1;
                if c[i / 8].checkbox(&mut on, format!("{} {name}", 30 + i)).changed() {
                    x ^= 1 << i;
                }
            }
        });
    }
    if x != was {
        // The flag Shield goes with the slot in the game's records.
        if form.sig.0 == *b"ARMO" && (x ^ was) & SHIELD_SLOT != 0 {
            form.flags = form.flags & !SHIELD | if x & SHIELD_SLOT != 0 { SHIELD } else { 0 };
        }
        b[..4].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes(sig, Some(&b)));
    }
}

#[cfg(test)]
mod tests {
    use openck_session::{Active, OpenOptions};

    use super::*;
    use crate::layout::make;

    /// On the game's data: the slots have the names of the race, the flag Shield goes with its slot, the models fit the
    /// race, a new one is written and a potion costs what the game's record says.
    #[test]
    fn armor_and_potions_of_the_game() {
        let Some(game) = std::env::var_os("OPENCK_SKYRIM_DIR") else { return };
        let o = OpenOptions { game: game.into(), plugins: vec!["Skyrim.esm".into()], active: Active::New("T.esp".into()) };
        let mut s = Session::open(&o).unwrap();
        let mut view = FormView::default();

        let mut form = s.open_form(GlobalId(0x12E49)).unwrap();
        let names = s.slot_names(form.link(b"RNAM"));
        assert_eq!((names.len(), names[2].as_str()), (32, "BODY"));
        let at = form.list(ARMATURE.name).unwrap();
        let first = GlobalId(number(&form, &at, 0, ARMATURE.cols[0]).unwrap() as u32);
        assert!(s.addon_fits(first, form.link(b"RNAM").unwrap()));
        let n = form.value.element_count(&at);
        make(&mut s, &mut form, &mut view, &ARMATURE, &at, 0, None);
        set_number(&mut form, &mut view, &at, n, ARMATURE.cols[0], i64::from(first.0));
        assert!(s.apply(&form).unwrap());
        assert_eq!(s.open_form(form.form).unwrap().value.element_count(&at), n + 1);
        s.undo().unwrap();

        let (mut shields, mut other, mut hidden, mut shown) = (0, 0, 0, 0);
        for g in s.forms_of(Sig(*b"ARMO")) {
            let f = s.open_form(g).unwrap();
            let slot = f.bytes(b"BOD2").or_else(|| f.bytes(b"BODT")).is_some_and(|b| b[1] & 2 != 0);
            if slot && f.flags & 0x40 != 0 { shields += 1 } else if slot || f.flags & 0x40 != 0 { other += 1 }
            let Some(race) = f.link(b"RNAM") else { continue };
            for i in 0..f.value.element_count(&at) {
                let a = GlobalId(number(&f, &at, i, ARMATURE.cols[0]).unwrap() as u32);
                if s.addon_fits(a, race) { shown += 1 } else { hidden += 1 }
            }
        }
        eprintln!("щиты: флаг и слот {shields}, только одно {other}; модели: {shown} для расы, {hidden} для других");

        // The dialog of an effect: looking changes nothing.
        let mut form = s.open_form(GlobalId(0x3EADD)).unwrap();
        view.effect = Some(std::boxed::Box::new(form.clone()));
        let l = &crate::item_dialogs::POTION;
        let ctx = eframe::egui::Context::default();
        for _ in 0..2 {
            let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
                eframe::egui::CentralPanel::default().show(ctx, |ui| crate::layout::show(ui, &mut s, &mut form, &mut view, l));
            });
        }
        assert!(view.effect.is_some() && !form.is_changed());

        // What the CK wrote on OK (ck-experiments/2026-12-30-forms/EnchArmorResistShockBase.esp): 373 became 196 twice.
        let mut form = s.open_form(GlobalId(0x0010_FB8F)).unwrap();
        crate::spell_effects::settle_cost(&s, &mut form).unwrap();
        let b = form.bytes(b"ENIT").unwrap();
        assert_eq!((&b[..4], &b[12..16]), (&196u32.to_le_bytes()[..], &196u32.to_le_bytes()[..]));
        // The same with its price and cost (2026-12-31-edits).
        for (g, sig, cost) in [(0x000F_F9FF, b"ENIT", 668u32), (0x0003_EB0C, b"ENIT", 522), (0x000A_44C4, b"SPIT", 59)] {
            let mut f = s.open_form(GlobalId(g)).unwrap();
            crate::spell_effects::settle_cost(&s, &mut f).unwrap();
            assert_eq!(f.bytes(sig).unwrap()[..4], cost.to_le_bytes(), "{g:X}");
        }
        // By hand they stay as they were typed.
        let mut b = b.to_vec();
        (b[0], b[4]) = (7, b[4] | 1);
        form.set_bytes(b"ENIT", Some(&b)).unwrap();
        crate::spell_effects::settle_cost(&s, &mut form).unwrap();
        assert_eq!(form.bytes(b"ENIT").unwrap()[0], 7);

        // The aliases of DA05 as the CK lists them (da05-aliases.jpg there).
        let quest = s.open_form(GlobalId(0x0002_A49A)).unwrap();
        let at = quest.list("Aliases").unwrap();
        let fills: Vec<String> = (0..quest.value.element_count(&at)).map(|i| crate::quest::fill_name(&s, &quest, &at, i)).collect();
        assert_eq!(fills.iter().filter(|f| *f == "Forced: NONE").count(), 9, "{fills:?}");
        assert!(fills[13].starts_with("Forced: DA05Skin") && fills[17].starts_with("Forced: DA05Hirc"), "{fills:?}");
        // Those of Favor001 that only have conditions (favor001-aliases.jpg there).
        let quest = s.open_form(GlobalId(0x0004_03B0)).unwrap();
        let at = quest.list("Aliases").unwrap();
        assert_eq!([1, 2, 3].map(|i| crate::quest::fill_name(&s, &quest, &at, i)), ["Conditions"; 3]);

        let (mut same, mut differ) = (0, Vec::new());
        for g in s.forms_of(Sig(*b"ALCH")) {
            let f = s.open_form(g).unwrap();
            let b = f.bytes(b"ENIT").unwrap();
            if b[4] & 1 != 0 {
                continue;
            }
            let (kept, x) = (i32::from_le_bytes([b[0], b[1], b[2], b[3]]), crate::spell_effects::sum(&s, &f, &f.list(EFFECTS.name).unwrap()));
            if kept == x { same += 1 } else { differ.push(format!("{} {kept} {x}", s.describe(g))) }
        }
        eprintln!("цена зелий: {same} совпало, иначе {differ:?}");
        assert!(same > 100);
    }
}
