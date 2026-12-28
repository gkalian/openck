//! The window of a faction (docs/ck/form-windows.md#фракция): what its controls do besides showing a field.

use eframe::egui::Ui;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{Board, List, Seat, Show, button, member, tick};
use crate::list_box::{self, Can, Col};
use crate::ref_pick::{self, Kind, Seats, Want};

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

pub static RANKS: List = List {
    table: &[
        (col("Rank", 0.1), Show::Field(0)),
        (col("Male Title", 0.3), Show::Field(1)),
        (col("Female Title", 0.3), Show::Field(2)),
        (col("Insignia", 0.3), Show::Field(3)),
    ],
    seat: Seat::After,
    sync: Some(number_ranks),
    ..List::new("Ranks", "Ranks", &[(0, "", "Rank"), (1, "", "Male Title"), (2, "", "Female Title"), (3, "", "Insignia")])
};
pub static RELATIONS: List = List {
    table: &[(col("Faction", 0.66), Show::Form(0)), (col("Mod", 0.14), Show::Field(2)), (col("Combat", 0.2), Show::Field(1))],
    ..List::new(
        "Relations",
        "Interfaction Relations",
        &[(0, "Faction", "Faction"), (0, "Group Combat Reaction", "Combat Reaction"), (0, "Modifier", "Modifier")],
    )
};

/// The number of a rank is its place.
fn number_ranks(form: &mut Form, _: &Form, view: &mut FormView) {
    let Some(at) = form.list(RANKS.name) else { return };
    for i in 0..form.value.element_count(&at) {
        let n = (i as u32).to_le_bytes();
        let p = [&at[..], &[i as u16, 0]].concat();
        if form.bytes_at(&p).is_none_or(|b| b != n) {
            view.note(form.set_bytes_at(&p, &n));
        }
    }
}

/// Attack on Sight and Arrest, the first bytes of CRVA. A faction without it has both.
fn guards(ui: &mut Ui, form: &mut Form, view: &mut FormView, k: usize, label: &'static str) {
    let mut b = form.bytes(b"CRVA").filter(|b| b.len() >= 2).unwrap_or_else(|| [&[1, 1][..], &[0; 18]].concat());
    let mut on = b[k] != 0;
    if tick(ui, &mut on, label) {
        b[k] = u8::from(on);
        view.note(form.set_bytes(b"CRVA", Some(&b)));
    }
}

pub fn attacks(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    guards(ui, form, view, 1, "Attack On Sight");
}

pub fn arrests(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    guards(ui, form, view, 0, "Arrest");
}

fn flag(form: &Form, bit: u32) -> bool {
    form.bytes(b"DATA").is_some_and(|b| b.len() >= 4 && u32::from_le_bytes([b[0], b[1], b[2], b[3]]) >> bit & 1 == 1)
}

pub fn tracks(form: &Form, _: &FormView) -> bool {
    flag(form, 6)
}

pub fn own_gold(form: &Form, _: &FormView) -> bool {
    flag(form, 6) && !flag(form, DEFAULTS)
}

pub fn vendor(form: &Form, _: &FormView) -> bool {
    flag(form, 14)
}

const DEFAULTS: u32 = 12;

/// Where the numbers of CRVA lie and the settings of the game they are by default.
const GOLD: [(usize, &str); 6] = [
    (2, "iCrimeGoldMurder"),
    (4, "iCrimeGoldAttack"),
    (6, "iCrimeGoldTrespass"),
    (8, "iCrimeGoldPickpocket"),
    (16, "iCrimeGoldEscape"),
    (18, "iCrimeGoldWerewolf"),
];
const STEAL: (usize, &str) = (12, "fCrimeGoldSteal");

/// Use Defaults: the numbers become those of the game's settings.
pub fn defaults(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = flag(form, DEFAULTS);
    if !tick(ui, &mut on, "Use Defaults") {
        return;
    }
    let mut b = form.bytes(b"DATA").unwrap_or_default();
    b.resize(b.len().max(4), 0);
    b[DEFAULTS as usize / 8] ^= 1 << (DEFAULTS % 8);
    view.note(form.set_bytes(b"DATA", Some(&b)));
    if !on {
        return;
    }
    let mut b = form.bytes(b"CRVA").unwrap_or_else(|| vec![1, 1]);
    // An old record is shorter: the game reads the rest as zeros.
    b.resize(b.len().max(20), 0);
    for (at, name) in GOLD {
        if let Some(x) = s.game_setting(name) {
            b[at..at + 2].copy_from_slice(&(x as u16).to_le_bytes());
        }
    }
    if let Some(x) = s.game_setting(STEAL.1) {
        b[STEAL.0..STEAL.0 + 4].copy_from_slice(&x.to_le_bytes());
    }
    view.note(form.set_bytes(b"CRVA", Some(&b)));
}

fn typed_rank(text: &str) -> i8 {
    text.trim().parse::<i64>().unwrap_or(0).clamp(-1, 100) as i8
}

/// The actors of the faction. As in the CK, a rank is typed in the row, Delete takes the actor out, one from the Object
/// Window can be dropped here, and the actors are written at once.
pub fn members(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let list = view.members.take().unwrap_or_else(|| s.faction_members(form.form));
    let row = view.row_of("Members");
    let id = ui.id().with("members");
    let can = Can { open: true, delete: true, ..Can::default() };
    let out = list_box::show(ui, id, ui.available_size(), &[col("Rank", 0.4), col("Name", 0.6)], list.len(), row, can, &mut |i, c| {
        if c == 0 { list[i].1.to_string().into() } else { s.editor_id(list[i].0).into() }
    });
    view.rows.insert("Members", out.row);
    if let Some(i) = out.open {
        view.open = Some(list[i].0);
    }
    let start = out.again.filter(|x| x.1 == 0).map(|(i, _, at)| (list[i].0, list[i].1.to_string(), at));
    let mut write: Vec<(GlobalId, Option<i8>)> = Vec::new();
    write.extend(list_box::typed(ui, id, start, out.open.is_some()).map(|(who, t)| (who, Some(typed_rank(&t)))));
    if let Some(i) = out.delete {
        write.push((list[i].0, None));
    }
    if let Some(g) = out.dropped.filter(|g| s.sig_of(*g) == Some(openck_esp::Sig(*b"NPC_")) && list.iter().all(|x| x.0 != *g)) {
        write.push((g, Some(0)));
    }
    write.retain(|w| !list.contains(&(w.0, w.1.unwrap_or(i8::MIN))));
    if write.is_empty() {
        view.members = Some(list);
    } else {
        let r = s.set_faction_ranks(form.form, &write);
        view.moved |= r.is_ok();
        view.note(r);
    }
}

/// The merchant container and its cell; the places are counted from the first control.
pub fn merchant(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const AT: Seats =
        Seats { tick: (0, 0, 144, 14), label: "Select Reference in Render Window", filter: None, cell: (0, 19, 144, 12), reference: (0, 37, 144, 12) };
    let (on, b, cur) = (ui.is_enabled(), Board::new(ui), form.link(b"VENC"));
    if let Some(g) = ref_pick::inside(ui, b, AT, on, s, view, "VENC", &Want::new(Kind::Container, &[]), cur) {
        view.note(form.set_link(b"VENC", g));
    }
}

fn marker(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], kind: Kind) {
    if let Some(g) = ref_pick::button(ui, s, view, "marker", &Want::new(kind, &[]), form.link(sig), None) {
        view.note(form.set_link(sig, g));
    }
}

pub fn jail(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    marker(ui, s, form, view, b"JAIL", Kind::Prison);
}

pub fn wait(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    marker(ui, s, form, view, b"WAIT", Kind::Any);
}

pub fn stolen_goods(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    marker(ui, s, form, view, b"STOL", Kind::Container);
}

pub fn inventory(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    marker(ui, s, form, view, b"PLCN", Kind::Container);
}

/// The button with the place of the vendor, and its window.
pub fn location(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(p) = member(form, "Location") else { return };
    if button(ui, tl("Edit")).clicked() {
        view.location = true;
        // The window has something to show: the place is there from now on.
        if form.bytes(b"PLVD").is_none() {
            view.note(form.value.add(&openck_model::Addable::Member(p.clone())));
        }
    }
    if !view.location {
        return;
    }
    let shut = crate::look::dialog_of(ui.ctx(), "location", tl("Location"), None, |ui| {
        ui.add_enabled_ui(form.editable, |ui| crate::fields::under(ui, s, form, &p, &[]));
        ui.add_space(6.0);
        if ui.button("OK").clicked() {
            view.location = false;
        }
    });
    view.location &= !shut;
}

/// The form the place is given by.
pub fn view_location(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let g = form.bytes(b"PLVD").and_then(|b| Some(GlobalId(u32::from_le_bytes(b.get(4..8)?.try_into().ok()?)))).filter(|g| s.sig_of(*g).is_some());
    if g.is_none() {
        ui.disable();
    }
    if button(ui, tl("View")).clicked() {
        view.open = g;
    }
}

/// Vendor Conditions: without the mark there are none.
pub fn has_conditions(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = form.list_len("Conditions") > 0;
    if !tick(ui, &mut on, "Vendor Conditions") {
        return;
    }
    if on {
        view.note(form.set_conditions(&[crate::conditions::fresh()]));
    } else {
        view.note(form.set_conditions(&[]));
    }
}

pub fn conditions(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if let Some(at) = form.list("Conditions") {
        // The CK keeps the table in its place, grey, until Has Conditions is on.
        let on = form.value.element_count(&at) > 0;
        ui.add_enabled_ui(on, |ui| view.conditions(ui, s, form, &at));
    }
}
