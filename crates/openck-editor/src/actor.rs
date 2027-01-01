//! Windows of characters (docs/ck/form-windows.md): Actor, Race, Class, Faction.

use eframe::egui::Ui;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::layout::{List, Seat, Show, Table, number, real};
use crate::list_box::Col;

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

const fn mid(title: &'static str, share: f32) -> Col {
    Col { title, share, center: true }
}

/// Whether the actor has part `k` of its data itself: the template gives the marked ones, and they are grey.
pub fn own(form: &Form, k: u32) -> bool {
    let from = form.link(b"TPLT").is_some_and(|g| g.0 != 0);
    // Template Flags of ACBS.
    let flags = form.bytes(b"ACBS").filter(|b| b.len() >= 20).map_or(0, |b| u16::from_le_bytes([b[18], b[19]]));
    !from || flags >> k & 1 == 0
}

pub static FACTIONS: List = List {
    table: &[(col("Rank", 0.2), Show::Field(1)), (col("Faction", 0.8), Show::Form(0))],
    ..List::new("Factions", "Factions", &[(0, "Faction", "Faction"), (0, "Rank", "Rank")])
};
pub static PERKS: List = List {
    table: &[(col("Editor ID", 0.65), Show::Form(0)), (mid("Rank", 0.35), Show::Field(1))],
    ..List::new("Perks", "Perks", &[(0, "Perk", "Perk"), (0, "Rank", "Rank")])
};
pub static SPELLS: List = List {
    table: &[(col("Spell", 0.71), Show::Form(0)), (mid("Cost", 0.24), Show::With(spell_cost))],
    sort: Some(0),
    ..List::new("Actor Effects", "Spells and abilities", &[(0, "", "Spell")])
};
pub static PACKAGES: List =
    List { table: PACKAGE_TABLE, seat: Seat::Here, fits: Some(fits), ..List::new("Packages", "AI Package List", &[(0, "", "Package")]) };
/// Neither a template, nor one of a quest, nor one that is there already.
fn fits(s: &Session, form: &Form, at: &[u16], g: GlobalId) -> bool {
    let there = |i| number(form, at, i, PACKAGES.cols[0]) == Some(i64::from(g.0));
    s.is_plain_package(g) && !(0..form.value.element_count(at)).any(there)
}

/// What the Object Window says of a package.
fn package(s: &Session, form: &Form, at: &[u16], i: usize, title: &str) -> String {
    let g = number(form, at, i, (0, "", "Package")).filter(|x| *x != 0);
    let text = g.map_or_else(String::new, |x| s.column_of(GlobalId(x as u32), title));
    match title {
        // Here it is in hours.
        "Duration" => text.parse::<f32>().map_or(text, |m| format!("{:.6}", m / 60.0)),
        _ => text,
    }
}

/// Target Data and Location Data are of the packages of the older games: with a procedure tree they are inside of it.
fn not_there(_: &Session, _: &Form, _: &[u16], _: usize) -> String {
    "N/A".into()
}

const PACKAGE_TABLE: Table = &[
    (col("EditorID", 0.29), Show::Form(0)),
    (mid("Type", 0.14), Show::With(|s, f, at, i| package(s, f, at, i, "Type"))),
    (mid("Day of Week", 0.21), Show::With(|s, f, at, i| package(s, f, at, i, "Day of Week"))),
    (mid("Month", 0.18), Show::With(|s, f, at, i| package(s, f, at, i, "Month"))),
    (mid("Date", 0.12), Show::With(|s, f, at, i| package(s, f, at, i, "Date"))),
    (mid("Time", 0.12), Show::With(|s, f, at, i| package(s, f, at, i, "Time"))),
    (mid("Duration", 0.14), Show::With(|s, f, at, i| package(s, f, at, i, "Duration"))),
    (mid("Target Data", 0.58), Show::With(not_there)),
    (mid("Location Data", 0.58), Show::With(not_there)),
    (mid("Condition Data", 0.58), Show::With(|s, f, at, i| package(s, f, at, i, "Condition Data"))),
];
pub static HEAD_PARTS: List = List::new("Head Parts", "Head Parts", &[(0, "", "Head Part")]);

fn spell_cost(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let Some(g) = number(form, at, i, SPELLS.cols[0]).filter(|x| *x != 0).map(|x| GlobalId(x as u32)) else { return String::new() };
    if s.sig_of(g) == Some(openck_esp::Sig(*b"SHOU")) { "n/a".into() } else { s.magic_total(g) }
}

/// The numbers of an attack have two digits, as in the CK.
fn attack_number(form: &Form, at: &[u16], i: usize, col: usize) -> String {
    real(form, at, i, ATTACKS.cols[col]).map_or_else(String::new, |x| format!("{x:.2}"))
}

fn attack_flag(form: &Form, at: &[u16], i: usize, bit: u32) -> String {
    let on = number(form, at, i, ATTACKS.cols[11]).is_some_and(|x| x >> bit & 1 == 1);
    if on { "*".into() } else { String::new() }
}

/// The spell or the type of an attack.
fn attack_link(s: &Session, form: &Form, at: &[u16], i: usize, col: usize) -> String {
    match number(form, at, i, ATTACKS.cols[col]) {
        None | Some(0) => "None".into(),
        Some(x) => s.editor_id(GlobalId(x as u32)),
    }
}

const ATTACK_TABLE: Table = &[
    (col("Overridden", 0.05), Show::With(|_, f, at, i| attack_flag(f, at, i, 31))),
    (col("Event", 0.4), Show::Field(0)),
    (col("Dmg Mult", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 1))),
    (col("Attack %", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 2))),
    (col("Stagger", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 6))),
    (col("Knockdown", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 7))),
    (col("Recovery Time", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 8))),
    (col("Stamina Mult", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 9))),
    (col("Spell", 0.2), Show::With(|s, f, at, i| attack_link(s, f, at, i, 3))),
    (col("Type", 0.2), Show::With(|s, f, at, i| attack_link(s, f, at, i, 10))),
    (col("Bash Attack", 0.05), Show::With(|_, f, at, i| attack_flag(f, at, i, 1))),
    (col("Power Attack", 0.05), Show::With(|_, f, at, i| attack_flag(f, at, i, 2))),
    (col("Left Attack", 0.05), Show::With(|_, f, at, i| attack_flag(f, at, i, 3))),
    (col("Rotating Attack", 0.05), Show::With(|_, f, at, i| attack_flag(f, at, i, 4))),
    (col("Ignore Weapon", 0.05), Show::With(|_, f, at, i| attack_flag(f, at, i, 0))),
    (col("Attack Angle", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 4))),
    (col("Strike Angle", 0.1), Show::With(|_, f, at, i| attack_number(f, at, i, 5))),
];

// The CK sorts the attacks by their events and the spells by their names.
pub static ATTACKS: List = List { table: ATTACK_TABLE, sort: Some(1), ..List::new(
    "Attacks",
    "Attack Data",
    &[
        (1, "", "Attack Event"),
        (0, "Damage Mult", "Damage Mult"),
        (0, "Attack Chance", "Attack Chance"),
        (0, "Attack Spell", "Spell"),
        (0, "Attack Angle", "Attack Angle"),
        (0, "Strike Angle", "Strike Angle"),
        (0, "Stagger", "Stagger"),
        (0, "Knockdown", "Knockdown"),
        (0, "Recovery Time", "Recovery"),
        (0, "Stamina Mult", "Stamina Mult"),
        (0, "Attack Type", "Attack Type"),
        (0, "Attack Flags", "Flags"),
    ],
) };
/// The sounds of element `i`: their chances and forms.
fn sounds_of(s: &Session, form: &Form, at: &[u16], i: usize) -> Vec<(i64, String)> {
    let el = [at, &[i as u16]].concat();
    let Some(list) = crate::layout::inside(form, &el, "Sounds") else { return Vec::new() };
    let get = |k: usize, c: (u16, &'static str, &'static str)| number(form, &list, k, c).unwrap_or(0);
    (0..form.value.element_count(&list)).map(|k| (get(k, (1, "", "")), s.editor_id(GlobalId(get(k, (0, "", "")) as u32)))).collect()
}

pub static SOUNDS: List = List {
    rest: true,
    table: &[
        (col("Type", 0.2), Show::Field(0)),
        (mid("Chance", 0.1), Show::With(|s, f, at, i| sounds_of(s, f, at, i).iter().map(|x| x.0.to_string()).collect::<Vec<_>>().join(", "))),
        (mid("Sound", 0.7), Show::With(|s, f, at, i| sounds_of(s, f, at, i).into_iter().map(|x| x.1).collect::<Vec<_>>().join(", "))),
    ],
    ..List::new("Sound Types", "Sounds", &[(0, "", "Type")])
};
pub static TINTS: List = List::new(
    "Tint Layers",
    "Tint Layers",
    &[(0, "", "Index"), (2, "", "Data Value"), (3, "", "Preset")],
);

/// Dialogue: the window of dialogue with what this actor can say.
pub fn dialogue(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if crate::layout::button(ui, crate::i18n::tl("Dialogue")).clicked() {
        view.talk = Some(form.form);
    }
}

/// The button Edit next to ActorBase: the template itself.
pub fn open_template(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let g = form.link(b"TPLT");
    if g.is_none() {
        ui.disable();
    }
    if crate::layout::button(ui, crate::i18n::short("Edit")).clicked() {
        view.open = g;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{game, rec};

    /// The columns of the packages of an actor, as the CK writes them.
    #[test]
    fn packages_of_an_actor() {
        // Month, day of week, date, hour, minute, then the minutes it lasts.
        let when = |head: [i8; 5], minutes: i32| [&head.map(|x| x as u8)[..], &[0; 3], &minutes.to_le_bytes()].concat();
        let pack = |g, head, minutes| rec(b"PACK", g, &format!("Pack{g:x}"), vec![(b"PKDT", vec![0; 12]), (b"PSDT", when(head, minutes))]);
        let man = rec(b"NPC_", 0x810, "Man", vec![(b"PKID", 0x800u32.to_le_bytes().to_vec()), (b"PKID", 0x801u32.to_le_bytes().to_vec())]);
        let s = game("actor-packages", vec![pack(0x800, [5, 7, 3, 8, 0], 90), pack(0x801, [-1, -1, 0, -1, -1], 0), man]);
        let form = s.open_form(GlobalId(0x810)).unwrap();
        let at = form.list("Packages").unwrap();
        let row = |i| ["Month", "Day of Week", "Date", "Duration", "Condition Data"].map(|t| package(&s, &form, &at, i, t));
        assert_eq!(row(0), ["June", "Weekdays (MTWTF)", "3", "1.500000", "None"]);
        assert_eq!(row(1), ["Any", "Any", "Any", "None", "None"]);
    }

    /// The location a reference persists in.
    #[test]
    fn where_a_reference_persists() {
        let refr = |g, more: Vec<(&'static [u8; 4], Vec<u8>)>| rec(b"REFR", g, "", more);
        let all = vec![
            rec(b"LCTN", 0x800, "Inn", vec![]),
            rec(b"CELL", 0x801, "Room", vec![(b"DATA", vec![1, 0])]),
            refr(0x802, vec![(b"XLCN", 0x800u32.to_le_bytes().to_vec())]),
            refr(0x803, vec![]),
        ];
        let s = game("persists-in", all);
        assert_eq!((s.persists_in(GlobalId(0x802)), s.persists_in(GlobalId(0x803))), (Some(GlobalId(0x800)), None));
    }
}
