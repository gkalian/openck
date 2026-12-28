//! What follows from an edit in a window of the CK: one field turns another on or off (docs/ck/form-windows.md). The
//! rules act on a form that was changed here; a record that is only looked at stays as it is.

use eframe::egui::{self, Ui};
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{self, W, button_like, tick};

const PC_LEVEL_MULT: u32 = 1 << 7;
const AUTO_CALC: u32 = 1 << 4;
const UNIQUE: u32 = 1 << 5;
const BLEEDOUT: u32 = 1 << 18;

const AUTOMATIC: u16 = 1 << 1;
const HAS_SCOPE: u16 = 1 << 2;
const CANT_DROP: u16 = 1 << 3;
const EMBEDDED: u16 = 1 << 5;
const NON_PLAYABLE: u16 = 1 << 7;
/// Offsets in DNAM of a weapon.
const SPEED: usize = 4;
const FLAGS: usize = 12;
const ATTACK_MULT: usize = 44;
const SHOTS: usize = 48;

fn u16_at(b: &[u8], i: usize) -> u16 {
    b.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn f32_at(b: &[u8], i: usize) -> f32 {
    f32::from_bits(u32_at(b, i))
}

fn watched(form: &Form) -> &'static [&'static [u8; 4]] {
    match &form.sig.0 {
        b"NPC_" => &[b"ACBS", b"RNAM"],
        b"WEAP" => &[b"DNAM"],
        b"FACT" => &[b"CRVA"],
        b"MUSC" => &[b"FNAM"],
        _ => &[],
    }
}

/// Compare the form with what it was a frame ago and do what follows.
pub fn after_edit(form: &mut Form, view: &mut FormView) {
    let sigs = watched(form);
    if sigs.is_empty() || !form.editable {
        return;
    }
    let read = |form: &Form| sigs.iter().map(|x| form.bytes(x).unwrap_or_default()).collect::<Vec<_>>();
    let now = read(form);
    let was = view.seen.take().filter(|x| x.0 == form.form).map(|x| x.1);
    if let Some(was) = was.filter(|w| *w != now && form.is_changed()) {
        match &form.sig.0 {
            b"NPC_" => actor(form, view, &was),
            b"WEAP" => weapon(form, view, &was[0]),
            b"MUSC" => music(form, view, &was[0]),
            _ => crimes(form, view, &was[0]),
        }
    }
    view.seen = Some((form.form, read(form)));
}

/// Bits that were put on and taken off.
fn turned(was: u32, now: u32) -> (u32, u32) {
    (now & !was, was & !now)
}

fn actor(form: &mut Form, view: &mut FormView, was: &[Vec<u8>]) {
    let Some(mut b) = form.bytes(b"ACBS").filter(|b| b.len() >= 20 && was[0].len() >= 20) else { return };
    let old = b.clone();
    let mut flags = u32_at(&b, 0);
    let (on, _) = turned(u32_at(&was[0], 0), flags);
    // An actor that grows with the player has its numbers counted.
    if on & PC_LEVEL_MULT != 0 {
        flags |= AUTO_CALC;
    }
    b[..4].copy_from_slice(&flags.to_le_bytes());
    let (least, most) = (u16_at(&b, 10), u16_at(&b, 12));
    if most != 0 && most < least {
        b[12..14].copy_from_slice(&least.to_le_bytes());
    }
    if b != old {
        view.note(form.set_bytes(b"ACBS", Some(&b)));
    }
    // The offsets of the skills are of an actor that is not counted.
    if turned(u32_at(&was[0], 0), flags).0 & AUTO_CALC != 0
        && let Some(mut d) = form.bytes(b"DNAM").filter(|d| d.len() >= 36)
    {
        d[18..36].fill(0);
        view.note(form.set_bytes(b"DNAM", Some(&d)));
    }
    // Another race: the hair gets the colour it has by default.
    if form.bytes(b"RNAM").unwrap_or_default() != was[1] && form.link(b"HCLF").is_some() {
        view.note(form.set_link(b"HCLF", None));
    }
}

fn weapon(form: &mut Form, view: &mut FormView, was: &[u8]) {
    let Some(mut b) = form.bytes(b"DNAM").filter(|b| b.len() >= 14 && was.len() >= 14) else { return };
    let old = b.clone();
    let mut flags = u16_at(&b, FLAGS);
    let (on, off) = turned(u16_at(was, FLAGS).into(), flags.into());
    let (on, off) = (on as u16, off as u16);
    if on & NON_PLAYABLE != 0 {
        flags |= CANT_DROP;
    }
    if off & NON_PLAYABLE != 0 {
        flags &= !CANT_DROP;
    }
    b[FLAGS..FLAGS + 2].copy_from_slice(&flags.to_le_bytes());
    if b != old {
        view.note(form.set_bytes(b"DNAM", Some(&b)));
    }
    let mut clear = |sig: &[u8; 4]| {
        if form.bytes(sig).is_some() {
            view.note(form.set_bytes(sig, None));
        }
    };
    if off & HAS_SCOPE != 0 {
        [b"MO3S", b"MO3T", b"MOD3", b"EFSD"].into_iter().for_each(&mut clear);
    }
    if off & EMBEDDED != 0 {
        clear(b"NNAM");
    }
}

/// Without Cycle Tracks there is no order to keep.
fn music(form: &mut Form, view: &mut FormView, was: &[u8]) {
    const CYCLE: u32 = 1 << 2;
    const ORDER: u32 = 1 << 3;
    let Some(b) = form.bytes(b"FNAM").filter(|b| b.len() >= 4) else { return };
    let now = u32_at(&b, 0);
    if turned(u32_at(was, 0), now).1 & CYCLE != 0 && now & ORDER != 0 {
        view.note(form.set_bytes(b"FNAM", Some(&(now & !ORDER).to_le_bytes())));
    }
}

/// A soul gem that holds the soul of an NPC is a grand one.
pub fn npc_soul(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    const GRAND: u8 = 5;
    let mut on = holds_npc(form);
    if tick(ui, &mut on, "Can Hold NPC Soul") {
        form.flags ^= NPC_SOUL;
        if on {
            view.note(form.set_bytes(b"SLCP", Some(&[GRAND])));
        }
    }
}

const NPC_SOUL: u32 = 1 << 17;

fn holds_npc(form: &Form) -> bool {
    form.flags & NPC_SOUL != 0
}

pub fn any_soul(form: &Form, _: &FormView) -> bool {
    !holds_npc(form)
}

pub fn carried(form: &Form, _: &FormView) -> bool {
    form.bytes(b"DATA").is_some_and(|b| u32_at(&b, 12) & 1 << 1 != 0)
}

pub fn own_decal(form: &Form, _: &FormView) -> bool {
    // The bit says the opposite: No Decal Data.
    form.bytes(b"DATA").is_some_and(|b| b.get(20).is_some_and(|x| x & 1 == 0))
}

/// Types of a projectile.
const LOBBER: u16 = 2;
const BEAM: u16 = 4;
const FLAME: u16 = 8;
const CONE: u16 = 16;
const BARRIER: u16 = 32;

fn shot(form: &Form) -> (u16, u16) {
    let b = form.bytes(b"DATA").unwrap_or_default();
    (u16_at(&b, 0), u16_at(&b, 2))
}

pub fn explodes(form: &Form, _: &FormView) -> bool {
    shot(form).0 & 1 << 1 != 0
}

pub fn flashes(form: &Form, _: &FormView) -> bool {
    shot(form).0 & 1 << 3 != 0
}

pub fn not_lobbed(form: &Form, _: &FormView) -> bool {
    shot(form).1 != LOBBER
}

pub fn flies(form: &Form, _: &FormView) -> bool {
    shot(form).1 & (LOBBER | BEAM | FLAME) == 0
}

pub fn has_body(form: &Form, _: &FormView) -> bool {
    shot(form).1 & (BEAM | FLAME) == 0
}

pub fn has_disabling(form: &Form, view: &FormView) -> bool {
    has_body(form, view) && shot(form).0 & 1 << 5 != 0
}

pub fn is_cone(form: &Form, _: &FormView) -> bool {
    shot(form).1 == CONE
}

pub fn has_radius(form: &Form, _: &FormView) -> bool {
    shot(form).1 & (BEAM | FLAME | BARRIER) == 0
}

pub fn lives(form: &Form, _: &FormView) -> bool {
    shot(form).1 & (LOBBER | BEAM | BARRIER) != 0
}

/// A faction that gets its crime values here begins with Attack on Sight and Arrest.
fn crimes(form: &mut Form, view: &mut FormView, was: &[u8]) {
    if let Some(mut b) = form.bytes(b"CRVA").filter(|b| was.is_empty() && b.len() >= 2 && b[..2] == [0, 0]) {
        b[..2].fill(1);
        view.note(form.set_bytes(b"CRVA", Some(&b)));
    }
}

fn acbs(form: &Form) -> u32 {
    form.bytes(b"ACBS").map_or(0, |b| u32_at(&b, 0))
}

pub fn may_auto(form: &Form, _: &FormView) -> bool {
    acbs(form) & PC_LEVEL_MULT == 0
}

pub fn bleeds_out(form: &Form, _: &FormView) -> bool {
    acbs(form) & BLEEDOUT != 0
}

pub fn has_template(form: &Form, _: &FormView) -> bool {
    form.link(b"TPLT").is_some()
}

/// Unique: not for one that comes from a leveled list.
pub fn unique(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut b) = form.bytes(b"ACBS").filter(|b| b.len() >= 4) else { return };
    let barred = form.link(b"TPLT").is_some_and(|g| s.from_leveled(g));
    if barred {
        ui.disable();
    }
    let mut on = !barred && u32_at(&b, 0) & UNIQUE != 0;
    if tick(ui, &mut on, "Unique") {
        b[0] ^= UNIQUE as u8;
        view.note(form.set_bytes(b"ACBS", Some(&b)));
    }
}

/// The level, or with PC Level Mult the part of the player's: thousandths in the record.
pub fn level(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut b) = form.bytes(b"ACBS").filter(|b| b.len() >= 10) else { return };
    let was = u16_at(&b, 8);
    let mut x = was;
    if acbs(form) & PC_LEVEL_MULT != 0 {
        let mut part = f32::from(was) / 1000.0;
        if ui.add(eframe::egui::DragValue::new(&mut part).range(0.0..=65.535).speed(0.01).fixed_decimals(2)).changed() {
            x = (part * 1000.0).round() as u16;
        }
    } else {
        ui.add(eframe::egui::DragValue::new(&mut x));
    }
    if x != was {
        b[8..10].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes(b"ACBS", Some(&b)));
    }
}

fn weapon_flag(form: &Form, bit: u16) -> bool {
    form.bytes(b"DNAM").is_some_and(|b| u16_at(&b, FLAGS) & bit != 0)
}

pub fn playable(form: &Form, _: &FormView) -> bool {
    !weapon_flag(form, NON_PLAYABLE)
}

pub fn single(form: &Form, _: &FormView) -> bool {
    !weapon_flag(form, AUTOMATIC)
}

pub fn scoped(form: &Form, _: &FormView) -> bool {
    weapon_flag(form, HAS_SCOPE)
}

pub fn embedded(form: &Form, _: &FormView) -> bool {
    weapon_flag(form, EMBEDDED)
}

/// The actor values the CK offers for a weapon: what resists it, and the condition of the limb that holds an embedded one.
const RESISTS: std::ops::Range<i32> = 39..45;
const EMBEDDED_VALUES: std::ops::Range<i32> = 46..53;

/// What the box shows for a value: one that is not in its list is NONE, as in the CK; the record keeps it.
fn value_name(x: i64, all: &std::ops::Range<i32>) -> &'static str {
    let x = i32::try_from(x).ok().filter(|x| all.contains(x));
    x.and_then(openck_session::actor_value).unwrap_or("NONE")
}

fn value_of(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str, all: std::ops::Range<i32>) {
    let was = form.path(b"DNAM").and_then(|p| layout::int_at(form, &p, field)).unwrap_or(-1);
    let mut now = None;
    egui::ComboBox::from_id_salt(field).width(ui.available_width()).selected_text(tl(value_name(was, &all))).truncate().show_ui(ui, |ui| {
        for x in std::iter::once(-1).chain(all.clone()) {
            if ui.selectable_label(i64::from(x) == was, tl(value_name(x.into(), &all))).clicked() {
                now = Some(i64::from(x));
            }
        }
    });
    if let Some(x) = now.filter(|x| *x != was) {
        layout::change(form, view, b"DNAM", field, |v| {
            *v = openck_model::Value::Int(x);
            true
        });
    }
}

pub fn resist(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    value_of(ui, form, view, "Resist", RESISTS);
}

/// The actor value of an embedded weapon; of any other there is none, whatever the record has.
pub fn embedded_value(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if embedded(form, view) {
        value_of(ui, form, view, "Embedded Weapon Actor Value", EMBEDDED_VALUES);
    } else {
        ui.disable();
        button_like(ui, tl("NONE"));
    }
}

/// Shots a second of an automatic weapon: with its speed and the multiplier of its animation. Only shown.
pub fn shots(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    let b = form.bytes(b"DNAM").unwrap_or_default();
    let x = if u16_at(&b, FLAGS) & AUTOMATIC != 0 { f32_at(&b, SHOTS) * f32_at(&b, SPEED) * f32_at(&b, ATTACK_MULT) } else { 0.0 };
    ui.disable();
    button_like(ui, &format!("{x:.2}"));
}

/// Bows and crossbows.
const FAR: [u8; 2] = [7, 9];

/// The damage a second, a whole number: with settings of the game for near and far weapons.
pub fn damage_a_second(form: &Form, setting: &mut dyn FnMut(&'static str, f32) -> f32) -> i32 {
    let damage = form.bytes(b"DATA").map_or(0, |b| u16_at(&b, 8));
    let b = form.bytes(b"DNAM").unwrap_or_default();
    let far = b.first().is_some_and(|k| FAR.contains(k));
    let kind = if far { setting("fCombatDPSBowSpeedMult", 0.2) } else { setting("fCombatDPSMeleeSpeedMult", 1.0) };
    (f32::from(damage) * setting("fDamageWeaponMult", 1.0) * f32_at(&b, SPEED) * kind) as i32
}

/// The template of an armor or a weapon: the first in the chain that has none itself.
pub fn item_template(s: &Session, form: &Form, view: &mut FormView) -> Option<GlobalId> {
    let sig = match &form.sig.0 {
        b"ARMO" => b"TNAM",
        b"WEAP" => b"CNAM",
        _ => return None,
    };
    let (mut g, mut seen) = (form.link(sig)?, vec![form.form]);
    loop {
        if seen.contains(&g) || s.sig_of(g) != Some(form.sig) {
            return None;
        }
        seen.push(g);
        if let std::collections::hash_map::Entry::Vacant(e) = view.others.entry(g) {
            e.insert(s.open_form(g).ok()?);
        }
        match view.others[&g].link(sig) {
            Some(next) => g = next,
            None => return Some(g),
        }
    }
}

/// What an item made of a template has of its own; the rest is the template's, and grey.
pub fn own_of_item(w: &W) -> bool {
    match w {
        W::Id | W::Press(_) | W::Scripts => true,
        W::T(sig, ..) => *sig == b"FULL",
        W::V(sig, _) => matches!(*sig, b"EITM" | b"EAMT" | b"TNAM" | b"CNAM"),
        W::F(b"DATA", field, _) => *field == "Value",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game, rec};
    use openck_esp::{Record, Sig};

    fn acbs_of(flags: u32, level: u16, template: u16) -> Vec<u8> {
        [&flags.to_le_bytes()[..], &[0; 4], &level.to_le_bytes(), &[0; 8], &template.to_le_bytes(), &[0; 4]].concat()
    }

    fn npc(id: u32, edid: &str, template: Option<(u32, u16)>) -> Record {
        let mut f = vec![(b"ACBS", acbs_of(0, 5, template.map_or(0, |t| t.1)))];
        f.extend(template.map(|t| (b"TPLT", t.0.to_le_bytes().to_vec())));
        f.push((b"RNAM", 0x810u32.to_le_bytes().to_vec()));
        f.push((b"DNAM", [&[20; 18][..], &[3; 18], &[0; 16]].concat()));
        f.push((b"HCLF", 0x811u32.to_le_bytes().to_vec()));
        rec(b"NPC_", id, edid, f)
    }

    #[test]
    fn values_a_weapon_is_offered() {
        let names = |all: &std::ops::Range<i32>| all.clone().map(|x| value_name(x.into(), all)).collect::<Vec<_>>();
        assert!(names(&RESISTS).iter().chain(&names(&EMBEDDED_VALUES)).all(|n| *n != "NONE"));
        // Health is not among them.
        assert_eq!((value_name(24, &RESISTS), value_name(-1, &EMBEDDED_VALUES)), ("NONE", "NONE"));
        println!("{:?} {:?}", names(&RESISTS), names(&EMBEDDED_VALUES));
    }

    #[test]
    fn flags_of_an_actor() {
        let mut s = game("follow-actor", vec![npc(0x800, "Man", None), rec(b"RACE", 0x810, "Race", vec![]), rec(b"RACE", 0x812, "Other", vec![])]);
        let mut form = s.open_form(GlobalId(0x800)).unwrap();
        let mut view = FormView::default();
        after_edit(&mut form, &mut view);
        assert!(!form.is_changed());

        // PC Level Mult: counted from now on, without offsets of its own.
        form.set_bytes(b"ACBS", Some(&acbs_of(PC_LEVEL_MULT, 1000, 0))).unwrap();
        after_edit(&mut form, &mut view);
        assert_eq!(acbs(&form), PC_LEVEL_MULT | AUTO_CALC);
        assert!(!may_auto(&form, &view));
        assert_eq!(form.bytes(b"DNAM").unwrap()[..36], [[20; 18], [0; 18]].concat());

        // The upper bound does not go under the lower; none is none.
        let mut b = form.bytes(b"ACBS").unwrap();
        b[10] = 30;
        form.set_bytes(b"ACBS", Some(&b)).unwrap();
        after_edit(&mut form, &mut view);
        assert_eq!(form.bytes(b"ACBS").unwrap()[12], 0);
        b[12] = 20;
        form.set_bytes(b"ACBS", Some(&b)).unwrap();
        after_edit(&mut form, &mut view);
        assert_eq!(form.bytes(b"ACBS").unwrap()[12], 30);

        assert!(form.link(b"HCLF").is_some());
        form.set_link(b"RNAM", Some(GlobalId(0x812))).unwrap();
        after_edit(&mut form, &mut view);
        assert_eq!(form.link(b"HCLF"), None);
        assert!(s.apply(&form).unwrap());
        let _ = std::fs::remove_dir_all(folder("follow-actor"));
    }

    #[test]
    fn templates_and_leveled_lists() {
        let lvln = rec(b"LVLN", 0x820, "Levels", vec![(b"LVLD", vec![0]), (b"LVLF", vec![0]), (b"LLCT", vec![1]), (b"LVLO", [1u32, 0x801, 1].map(u32::to_le_bytes).concat())]);
        let all = vec![
            npc(0x800, "Script", None),
            npc(0x801, "Middle", Some((0x800, 1 << 9))),
            npc(0x802, "Free", None),
            npc(0x803, "Other", Some((0x802, 1))),
            npc(0x804, "Leveled", Some((0x805, 0))),
            npc(0x805, "Link", Some((0x820, 0))),
            lvln,
            rec(b"RACE", 0x810, "Race", vec![]),
        ];
        let mut s = game("follow-templates", all);
        s.index_uses();
        let barred = [0x800, 0x801, 0x802, 0x803].map(|g| s.scripts_barred(GlobalId(g)));
        assert_eq!(barred, [true, true, false, false]);
        let leveled = [0x800, 0x803, 0x804, 0x805].map(|g| s.from_leveled(GlobalId(g)));
        assert_eq!(leveled, [false, false, true, true]);
        let _ = std::fs::remove_dir_all(folder("follow-templates"));
    }

    fn weapon_of(kind: u8, flags: u16, speed: f32) -> Vec<u8> {
        let mut d = vec![0; 100];
        d[0] = kind;
        d[SPEED..SPEED + 4].copy_from_slice(&speed.to_le_bytes());
        d[FLAGS..FLAGS + 2].copy_from_slice(&flags.to_le_bytes());
        d
    }

    #[test]
    fn flags_and_template_of_a_weapon() {
        let data = [&10u32.to_le_bytes()[..], &1f32.to_le_bytes(), &15u16.to_le_bytes()].concat();
        let sword = rec(b"WEAP", 0x800, "Sword", vec![
            (b"MOD3", b"a.nif\0".to_vec()),
            (b"NNAM", b"Node\0".to_vec()),
            (b"DATA", data.clone()),
            (b"DNAM", weapon_of(1, HAS_SCOPE | EMBEDDED, 1.5)),
        ]);
        let made = rec(b"WEAP", 0x801, "Made", vec![(b"DATA", data.clone()), (b"DNAM", weapon_of(7, 0, 1.0)), (b"CNAM", 0x800u32.to_le_bytes().to_vec())]);
        let s = game("follow-weapon", vec![sword, made]);
        let mut form = s.open_form(GlobalId(0x800)).unwrap();
        let mut view = FormView::default();
        after_edit(&mut form, &mut view);
        assert!(!form.is_changed());
        form.set_bytes(b"DNAM", Some(&weapon_of(1, NON_PLAYABLE, 1.5))).unwrap();
        after_edit(&mut form, &mut view);
        assert_eq!(u16_at(&form.bytes(b"DNAM").unwrap(), FLAGS), NON_PLAYABLE | CANT_DROP);
        assert!(form.bytes(b"MOD3").is_none() && form.bytes(b"NNAM").is_none());
        form.set_bytes(b"DNAM", Some(&weapon_of(1, CANT_DROP, 1.5))).unwrap();
        after_edit(&mut form, &mut view);
        assert_eq!(u16_at(&form.bytes(b"DNAM").unwrap(), FLAGS), 0);

        let mut by_default = |_: &'static str, x: f32| x;
        assert_eq!(damage_a_second(&form, &mut by_default), 22);
        let made = s.open_form(GlobalId(0x801)).unwrap();
        assert_eq!(damage_a_second(&made, &mut by_default), 3);
        assert_eq!((item_template(&s, &made, &mut view), item_template(&s, &form, &mut view)), (Some(GlobalId(0x800)), None));
        let _ = std::fs::remove_dir_all(folder("follow-weapon"));
    }

    #[test]
    fn what_a_projectile_and_music_have() {
        let mut data = vec![0; 92];
        data[2] = BEAM as u8;
        data[0] = 1 << 5 | 1 << 1;
        let list = vec![rec(b"PROJ", 0x800, "Beam", vec![(b"DATA", data.clone())]), rec(b"MUSC", 0x801, "Music", vec![(b"FNAM", vec![12, 0, 0, 0])])];
        let s = game("follow-shot", list);
        let mut form = s.open_form(GlobalId(0x800)).unwrap();
        let v = FormView::default();
        let on = |f: &Form| [explodes, flashes, not_lobbed, flies, has_body, has_disabling, is_cone, has_radius, lives].map(|x| x(f, &v));
        assert_eq!(on(&form), [true, false, true, false, false, false, false, false, true]);
        data[2] = 1;
        form.set_bytes(b"DATA", Some(&data)).unwrap();
        assert_eq!(on(&form), [true, false, true, true, true, true, false, true, false]);

        let mut form = s.open_form(GlobalId(0x801)).unwrap();
        let mut view = FormView::default();
        after_edit(&mut form, &mut view);
        form.set_bytes(b"FNAM", Some(&[8, 0, 0, 0])).unwrap();
        after_edit(&mut form, &mut view);
        assert_eq!(form.bytes(b"FNAM").unwrap(), [0; 4]);
        let _ = std::fs::remove_dir_all(folder("follow-shot"));
    }

    #[test]
    fn a_new_relationship_and_packages() {
        let pack = |id, kind: u8, quest: u32| {
            let mut f = vec![(b"PKDT", [&[0; 4][..], &[kind], &[0; 7]].concat())];
            f.extend((quest != 0).then(|| (b"QNAM", quest.to_le_bytes().to_vec())));
            rec(b"PACK", id, &format!("P{id:X}"), f)
        };
        let all = vec![npc(0x800, "Man", None), pack(0x830, 18, 0), pack(0x831, 19, 0), pack(0x832, 18, 0x840), rec(b"QUST", 0x840, "Quest", vec![])];
        let mut s = game("follow-lists", all);
        assert_eq!([0x830, 0x831, 0x832, 0x800].map(|g| s.is_plain_package(GlobalId(g))), [true, false, false, false]);
        let (a, b) = (s.new_relation(GlobalId(0x800)).unwrap(), s.new_relation(GlobalId(0x800)).unwrap());
        assert_eq!(s.sig_of(a), Some(Sig(*b"RELA")));
        let list: Vec<GlobalId> = s.relations(GlobalId(0x800)).into_iter().map(|r| r.form).collect();
        assert!(a != b && (list == [a, b] || list == [b, a]), "{list:?}");
        let _ = std::fs::remove_dir_all(folder("follow-lists"));
    }
}
