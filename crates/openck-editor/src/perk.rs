//! The entries of a perk: their list and the dialog Perk Entry (docs/ck/form-windows.md#перк). What an entry point
//! gives the conditions to and which functions it takes are the tables of the CK, checked against the perks of the game.

use eframe::egui::{self, Ui};
use openck_esp::Sig;
use openck_model::defs::ValueDef;
use openck_model::{Path, Value, sub_def, zero_value};
use openck_plugins::GlobalId;
use openck_session::{ACTOR_VALUES, Form, Session, Slot};

use crate::columns::mid;
use crate::forms::FormView;
use crate::fragments;
use crate::i18n::tl;
use crate::layout::{self, List, Show, change_at, element, float_at, inside, text_at};
use crate::list_box::Col;
use crate::perk_dialogs as dialogs;

type Place = Option<(Path, &'static str)>;

const LIST: &str = "Effects";

pub static ENTRIES: List = List {
    new: Some(|form, at, _| blank(form, at)),
    dialog: Some(|_| dialogs::ENTRY),
    table: &[
        (col("Rank", 0.07), Show::With(|_, f, at, i| (part(f, &element(f, at, i), PRKE, 1) + 1).to_string())),
        (col("Priority", 0.08), Show::Field(2)),
        (col("Type", 0.13), Show::With(|_, f, at, i| KINDS[kind(f, &element(f, at, i))].into())),
        (col("Data 1", 0.25), Show::With(|s, f, at, i| data(s, f, &element(f, at, i), 0))),
        (col("Data 2", 0.2), Show::With(|s, f, at, i| data(s, f, &element(f, at, i), 1))),
        (col("Data 3", 0.14), Show::With(|s, f, at, i| data(s, f, &element(f, at, i), 2))),
        (col("Data 4", 0.13), Show::With(|s, f, at, i| data(s, f, &element(f, at, i), 3))),
    ],
    ..List::new(LIST, "Perk Entries", &[(0, "Type", "Type"), (0, "Rank", "Rank"), (0, "Priority", "Priority")])
};

const fn col(title: &'static str, share: f32) -> Col {
    mid(title, share)
}

const PRKE: &str = "Header";
const DATA: &str = "Effect Data";
const PARAMS: &str = "Function Parameters";
const CONDS: &str = "Perk Conditions";
const KINDS: [&str; 3] = ["Quest", "Ability", "Entry Point"];
const ENTRY: usize = 2;

const OWNER: &[&str] = &["Perk Owner"];
const WEAPON: &[&str] = &["Perk Owner", "Weapon"];
const WEAPON_SPELL: &[&str] = &["Perk Owner", "Weapon", "Spell"];
const WEAPON_TARGET: &[&str] = &["Perk Owner", "Weapon", "Target"];
const TARGET: &[&str] = &["Perk Owner", "Target"];
const ATTACKER: &[&str] = &["Perk Owner", "Attacker"];
const ATTACKER_WEAPON: &[&str] = &["Perk Owner", "Attacker", "Attacker Weapon"];
const ITEM: &[&str] = &["Perk Owner", "Item"];
const SPELL: &[&str] = &["Perk Owner", "Spell"];
const SPELL_TARGET: &[&str] = &["Perk Owner", "Spell", "Target"];
const ENCHANTMENT_ITEM: &[&str] = &["Perk Owner", "Enchantment", "Item"];
const TARGET_ITEM: &[&str] = &["Perk Owner", "Target", "Item"];
const LOCKED: &[&str] = &["Perk Owner", "Locked Ref"];

/// What the result of an entry point is; a function fits those with the same one.
const NUMBER: u8 = 0;
const LEVELED: u8 = 1;
const ACTIVATE: u8 = 2;
const CAST: u8 = 4;
const GRAPH: u8 = 5;
const LABEL: u8 = 6;

/// The entry points in the order of their numbers: the name, whom the conditions are on and the kind of the result.
#[rustfmt::skip]
const POINTS: [(&str, &[&str], u8); 92] = [
    ("Calculate Weapon Damage", WEAPON_TARGET, NUMBER),
    ("Calculate My Critical Hit Chance", WEAPON_TARGET, NUMBER),
    ("Calculate My Critical Hit Damage", WEAPON_TARGET, NUMBER),
    ("Calculate Mine Explode Chance", ITEM, NUMBER),
    ("Adjust Limb Damage", ATTACKER_WEAPON, NUMBER),
    ("Adjust Book Skill Points", OWNER, NUMBER),
    ("Modify Recovered Health", OWNER, NUMBER),
    ("Get Should Attack", ATTACKER, NUMBER),
    ("Modify Buy Prices", TARGET, NUMBER),
    ("Add Leveled List On Death", TARGET, LEVELED),
    ("Get Max Carry Weight", OWNER, NUMBER),
    ("Modify Addiction Chance", OWNER, NUMBER),
    ("Modify Addiction Duration", OWNER, NUMBER),
    ("Modify Positive Chem Duration", OWNER, NUMBER),
    ("Activate", TARGET, ACTIVATE),
    ("Ignore Running During Detection", OWNER, NUMBER),
    ("Ignore Broken Lock", OWNER, NUMBER),
    ("Modify Enemy Critical Hit Chance", WEAPON_TARGET, NUMBER),
    ("Modify Sneak Attack Mult", WEAPON_TARGET, NUMBER),
    ("Modify Max Placeable Mines", OWNER, NUMBER),
    ("Modify Bow Zoom", WEAPON, NUMBER),
    ("Modify Recover Arrow Chance", OWNER, NUMBER),
    ("Modify Skill Use", OWNER, NUMBER),
    ("Modify Telekinesis Distance", OWNER, NUMBER),
    ("Modify Telekinesis Damage Mult", OWNER, NUMBER),
    ("Modify Telekinesis Damage", TARGET, NUMBER),
    ("Mod Bashing Damage", TARGET, NUMBER),
    ("Mod Power Attack Stamina", WEAPON, NUMBER),
    ("Mod Power Attack Damage", WEAPON_TARGET, NUMBER),
    ("Mod Spell Magnitude", SPELL_TARGET, NUMBER),
    ("Mod Spell Duration", SPELL_TARGET, NUMBER),
    ("Mod Secondary Value Weight", SPELL_TARGET, NUMBER),
    ("Mod Armor Weight", ITEM, NUMBER),
    ("Mod Incoming Stagger", ATTACKER, NUMBER),
    ("Mod Target Stagger", TARGET, NUMBER),
    ("Mod Attack Damage", WEAPON_TARGET, NUMBER),
    ("Mod Incoming Damage", ATTACKER_WEAPON, NUMBER),
    ("Mod Target Damage Resistance", WEAPON_TARGET, NUMBER),
    ("Mod Spell Cost", SPELL, NUMBER),
    ("Mod Percent Blocked", OWNER, NUMBER),
    ("Mod Shield Deflect Arrow Chance", OWNER, NUMBER),
    ("Mod Incoming Spell Magnitude", SPELL, NUMBER),
    ("Mod Incoming Spell Duration", SPELL, NUMBER),
    ("Mod Player Intimidation", TARGET, NUMBER),
    ("Mod Player Reputation", OWNER, NUMBER),
    ("Mod Favor Points", TARGET, NUMBER),
    ("Mod Bribe Amount", TARGET, NUMBER),
    ("Mod Detection Light", TARGET, NUMBER),
    ("Mod Detection Movement", TARGET, NUMBER),
    ("Mod Soul Gem Recharge", ITEM, NUMBER),
    ("Set Sweep Attack", WEAPON, NUMBER),
    ("Apply Combat Hit Spell", WEAPON_TARGET, CAST),
    ("Apply Bashing Spell", TARGET, CAST),
    ("Apply Reanimate Spell", SPELL_TARGET, CAST),
    ("Set Boolean Graph Variable", OWNER, GRAPH),
    ("Mod Spell Casting Sound Event", SPELL, NUMBER),
    ("Modify Pickpocket Chance", TARGET_ITEM, NUMBER),
    ("Modify Detection Sneak Skill", TARGET, NUMBER),
    ("Modify Falling Damage", OWNER, NUMBER),
    ("Modify Lockpick Sweet Spot", LOCKED, NUMBER),
    ("Modify Sell Prices", TARGET, NUMBER),
    ("Can Pickpocket Equipped Item", TARGET_ITEM, NUMBER),
    ("Modify Lockpick level allowed", OWNER, NUMBER),
    ("Set Lockpick Starting Arc", OWNER, NUMBER),
    ("Set Progression Picking", OWNER, NUMBER),
    ("Make lockpicks unbreakable", OWNER, NUMBER),
    ("Modify Alchemy Effectiveness", OWNER, NUMBER),
    ("Apply Weapon Swing Spell", ATTACKER_WEAPON, CAST),
    ("Modify Commanded Actor Limit", SPELL, NUMBER),
    ("Apply Sneaking Spell", OWNER, CAST),
    ("Modify Player Magic Slowdown", SPELL, NUMBER),
    ("Modify Ward Magicka Absorption Pct", SPELL, NUMBER),
    ("Modify Initial Ingredient Effects Learned", SPELL, NUMBER),
    ("Purify Alchemy Ingredients", OWNER, NUMBER),
    ("Filter Activation", TARGET, NUMBER),
    ("Can dual cast spell", SPELL, NUMBER),
    ("Modify Tempering Health", ITEM, NUMBER),
    ("Modify Enchantment Power", ENCHANTMENT_ITEM, NUMBER),
    ("Modify Soul Pct Captured to Weapon", TARGET_ITEM, NUMBER),
    ("Mod Soul Gem Enchanting", ENCHANTMENT_ITEM, NUMBER),
    ("Mod # applied enchantments allowed", OWNER, NUMBER),
    ("Set Activate Label", TARGET, LABEL),
    ("Mod Shout OK", OWNER, NUMBER),
    ("Mod Poison Dose Count", WEAPON_SPELL, NUMBER),
    ("Should Apply Placed Item", TARGET_ITEM, NUMBER),
    ("Modify Armor Rating", ITEM, NUMBER),
    ("Modify lockpicking crime chance", LOCKED, NUMBER),
    ("Modify ingredients harvested", ITEM, NUMBER),
    ("Modify Spell Range (Target Loc.)", SPELL, NUMBER),
    ("Modify Potions Created", SPELL, NUMBER),
    ("Modify lockpicking key reward chance", LOCKED, NUMBER),
    ("Allow Mount Actor", TARGET, NUMBER),
];

/// The functions: the name, the kind of the result and the type of the parameters (`EPFT`).
const FUNCTIONS: [(&str, u8, u8); 16] = [
    ("Null Function", 3, 0),
    ("Set Value", NUMBER, 1),
    ("Add Value", NUMBER, 1),
    ("Multiply Value", NUMBER, 1),
    ("Add Range To Value", NUMBER, 2),
    ("Add Actor Value Mult", NUMBER, 2),
    ("Absolute Value", NUMBER, 0),
    ("Negative Absolute Value", NUMBER, 0),
    ("Add Leveled List", LEVELED, 3),
    ("Add Activate Choice", ACTIVATE, 4),
    ("Select Spell", CAST, 5),
    ("Select Text", GRAPH, 6),
    ("Set to Actor Value Mult", NUMBER, 2),
    ("Multiply Actor Value Mult", NUMBER, 2),
    ("Multiply 1 + Actor Value Mult", NUMBER, 2),
    ("Set Text", LABEL, 7),
];

/// These hold the number of an actor value as a float.
fn of_actor_value(function: usize) -> bool {
    matches!(function, 5 | 12..=14)
}

/// Bytes `at` of a member of the entry.
fn part(form: &Form, el: &[u16], name: &str, at: usize) -> usize {
    inside(form, el, name).and_then(|p| form.bytes_at(&p)).and_then(|b| b.get(at).copied()).unwrap_or(0).into()
}

fn kind(form: &Form, el: &[u16]) -> usize {
    part(form, el, PRKE, 0).min(ENTRY)
}

fn point(form: &Form, el: &[u16]) -> usize {
    part(form, el, DATA, 0).min(POINTS.len() - 1)
}

fn function(form: &Form, el: &[u16]) -> usize {
    part(form, el, DATA, 1).min(FUNCTIONS.len() - 1)
}

fn param(form: &Form, el: &[u16], name: &str) -> Option<Path> {
    inside(form, el, PARAMS).and_then(|p| inside(form, &p, name))
}

/// The columns Data 1 to Data 4.
fn data(s: &Session, form: &Form, el: &[u16], k: usize) -> String {
    let own = |field| inside(form, el, DATA).map(|p| text_at(s, form, &p, field)).unwrap_or_default();
    match (kind(form, el), k) {
        (0, 0) => return own("Quest"),
        (0, 1) => return own("Quest Stage"),
        (1, 0) => return own(""),
        (0 | 1, _) => return String::new(),
        (_, 0) => return POINTS[point(form, el)].0.into(),
        (_, 1) if function(form, el) == 0 => return String::new(),
        (_, 1) => return FUNCTIONS[function(form, el)].0.into(),
        _ => {}
    }
    let f = function(form, el);
    let Some(p) = param(form, el, "Data") else { return String::new() };
    let float = |field| float_at(form, &p, field).map(|x| format!("{x:.2}")).unwrap_or_default();
    match (FUNCTIONS[f].2, k) {
        (1, 2) => float(""),
        (2, 2) if of_actor_value(f) => av_name(av(form, &p)).into(),
        (2, 3) if of_actor_value(f) => float("Float"),
        (2, 2) => float("Float 1"),
        (2, 3) => float("Float 2"),
        (4, 2) => param(form, el, "Button Label").map(|p| s.form_text(form, &p)).unwrap_or_default(),
        (3 | 5, 2) | (4, 3) => link(form, &p).map(|g| s.editor_id(g)).unwrap_or_default(),
        (6 | 7, 2) => s.form_text(form, &p),
        _ => String::new(),
    }
}

fn link(form: &Form, path: &[u16]) -> Option<GlobalId> {
    let b = form.bytes_at(path)?;
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?)).filter(|x| *x != 0).map(GlobalId)
}

fn av(form: &Form, path: &[u16]) -> i32 {
    let b = form.bytes_at(path).and_then(|b| b.get(..4)?.try_into().ok()).map_or(0.0, f32::from_le_bytes);
    b as i32
}

fn av_name(i: i32) -> &'static str {
    usize::try_from(i).ok().and_then(|i| ACTOR_VALUES.get(i).copied()).unwrap_or("NONE")
}

fn put(form: &mut Form, view: &mut FormView, path: &[u16], v: Value) {
    let r = form.value.set_path(path, v);
    view.note(r);
}

/// The zero value of variant `k` of the union at `path`.
fn variant(form: &Form, path: &[u16], k: usize) -> Option<Value> {
    let ValueDef::Union(d) = &sub_def(form.value.def, path)?.value else { return None };
    Some(Value::Union(k as u16, Box::new(zero_value(d.variants.get(k)?, &form.value.ctx))))
}

/// A new entry is one of a quest, as the CK makes it.
fn blank(form: &mut Form, el: &[u16]) {
    set_kind(form, &mut FormView::default(), el, 0);
    if let Some(p) = inside(form, el, "End Marker") {
        let _ = form.value.set_path(&p, Value::Empty);
    }
}

fn set_kind(form: &mut Form, view: &mut FormView, el: &[u16], k: usize) {
    let Some(head) = inside(form, el, PRKE) else { return };
    change_at(form, view, &head, "Type", |v| {
        *v = Value::Int(k as i64);
        true
    });
    for name in [DATA, CONDS, PARAMS] {
        if let Some(p) = inside(form, el, name) {
            form.value.remove_path(&p);
        }
    }
    if let Some((p, v)) = inside(form, el, DATA).and_then(|p| Some((p.clone(), variant(form, &p, k)?))) {
        put(form, view, &p, v);
    }
    if k == ENTRY {
        set_point(form, view, el, sorted(POINTS.len(), |i| POINTS[i].0)[0]);
    }
}

fn set_field(form: &mut Form, view: &mut FormView, el: &[u16], field: &str, x: usize) {
    if let Some(p) = inside(form, el, DATA) {
        change_at(form, view, &p, field, |v| {
            *v = Value::Int(x as i64);
            true
        });
    }
}

/// Another entry point has conditions of its own, and its first function.
fn set_point(form: &mut Form, view: &mut FormView, el: &[u16], i: usize) {
    if let Some(p) = inside(form, el, CONDS) {
        form.value.remove_path(&p);
    }
    set_field(form, view, el, "Entry Point", i);
    set_field(form, view, el, "Perk Condition Tab Count", POINTS[i].1.len());
    set_function(form, view, el, fitting(i)[0]);
}

fn set_function(form: &mut Form, view: &mut FormView, el: &[u16], f: usize) {
    set_field(form, view, el, "Function", f);
    if let Some(p) = inside(form, el, PARAMS) {
        form.value.remove_path(&p);
    }
    let t = FUNCTIONS[f].2;
    let Some(p) = param(form, el, "Type").filter(|_| t > 0) else { return };
    put(form, view, &p, Value::Int(t.into()));
    let what = match t {
        1 => 1,
        2 if of_actor_value(f) => 8,
        2 => 2,
        3 => 3,
        5 => 5,
        6 => 6,
        7 => 7,
        _ => 0,
    };
    if t == 4 {
        let free = (0..=u16::MAX).find(|n| !others(form, el).contains(n)).unwrap_or(0);
        if let Some(p) = param(form, el, "Script Flags") {
            view.note(form.set_bytes_at(&p, &[0, 0, free as u8, (free >> 8) as u8]));
        }
    } else if let Some((p, v)) = param(form, el, "Data").and_then(|p| Some((p.clone(), variant(form, &p, what)?))) {
        put(form, view, &p, v);
    }
}

/// The lists of the CK are sorted by name.
fn sorted(n: usize, name: impl Fn(usize) -> &'static str) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).collect();
    v.sort_by_key(|i| name(*i).to_lowercase());
    v
}

fn fitting(point: usize) -> Vec<usize> {
    let mut v = sorted(FUNCTIONS.len(), |i| FUNCTIONS[i].0);
    v.retain(|i| FUNCTIONS[*i].1 == POINTS[point].2);
    v
}

/// The entry the dialog is of.
fn chosen(form: &Form, view: &FormView) -> Option<Path> {
    layout::chosen(form, view, &ENTRIES, &form.list(LIST)?)
}

fn chosen_of(form: &Form, view: &FormView, k: usize) -> Option<Path> {
    chosen(form, view).filter(|el| kind(form, el) == k)
}

pub fn priority(form: &Form, view: &FormView) -> Place {
    Some((inside(form, &chosen(form, view)?, PRKE)?, "Priority"))
}

pub fn quest(form: &Form, view: &FormView) -> Place {
    Some((inside(form, &chosen_of(form, view, 0)?, DATA)?, "Quest"))
}

pub fn stage(form: &Form, view: &FormView) -> Place {
    Some((inside(form, &chosen_of(form, view, 0)?, DATA)?, "Quest Stage"))
}

pub fn ability(form: &Form, view: &FormView) -> Place {
    Some((inside(form, &chosen_of(form, view, 1)?, DATA)?, ""))
}

/// The rank from 1 to the number of ranks the perk has.
pub fn rank(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let ranks = form.path(b"DATA").and_then(|p| form.bytes_at(&p)).and_then(|b| b.get(2).copied()).unwrap_or(1).max(1);
    let Some(p) = chosen(form, view).and_then(|el| inside(form, &el, PRKE)) else { return };
    change_at(form, view, &p, "Rank", |v| {
        let Value::Int(x) = v else { return false };
        let was = *x;
        egui::ComboBox::from_id_salt("rank").width(ui.available_width()).selected_text((was + 1).to_string()).show_ui(ui, |ui| {
            for i in 0..i64::from(ranks) {
                ui.selectable_value(x, i, (i + 1).to_string());
            }
        });
        *x != was
    });
}

pub fn kind_of(ui: &mut Ui, form: &mut Form, view: &mut FormView, k: usize) {
    let Some(el) = chosen(form, view) else { return };
    let was = kind(form, &el);
    if layout::radio(ui, was == k, KINDS[k]).clicked() && was != k {
        set_kind(form, view, &el, k);
    }
}

fn pick(ui: &mut Ui, id: &str, cur: Option<&str>, v: &[usize], name: impl Fn(usize) -> &'static str) -> Option<usize> {
    let w = ui.available_width();
    crate::batch::combo_at(ui, id, cur.unwrap_or(""), v.len(), |i| name(v[i]).to_string(), w).0.flatten().map(|i| v[i])
}

pub fn entry_point(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let el = chosen_of(form, view, ENTRY);
    let cur = el.as_ref().map(|el| point(form, el));
    ui.add_enabled_ui(el.is_some(), |ui| {
        let new = pick(ui, "entry point", cur.map(|i| POINTS[i].0), &sorted(POINTS.len(), |i| POINTS[i].0), |i| POINTS[i].0);
        if let Some((i, el)) = new.filter(|i| Some(*i) != cur).zip(el) {
            set_point(form, view, &el, i);
        }
    });
}

pub fn functions(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let el = chosen_of(form, view, ENTRY);
    let cur = el.as_ref().map(|el| function(form, el));
    ui.add_enabled_ui(el.is_some(), |ui| {
        let v = el.as_ref().map_or(Vec::new(), |el| fitting(point(form, el)));
        let new = pick(ui, "function", cur.map(|i| FUNCTIONS[i].0), &v, |i| FUNCTIONS[i].0);
        if let Some((i, el)) = new.filter(|i| Some(*i) != cur).zip(el) {
            set_function(form, view, &el, i);
        }
    });
}

/// The controls of the chosen function.
pub fn parameters(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if let Some(el) = chosen_of(form, view, ENTRY) {
        let f = function(form, &el);
        ui.push_id(f, |ui| layout::placed(ui, s, form, view, &dialogs::PARAMETERS[f]));
    }
}

fn epfd(form: &Form, view: &FormView) -> Option<Path> {
    param(form, &chosen_of(form, view, ENTRY)?, "Data")
}

pub fn value(form: &Form, view: &FormView) -> Place {
    Some((epfd(form, view)?, ""))
}

pub fn first(form: &Form, view: &FormView) -> Place {
    Some((epfd(form, view)?, "Float 1"))
}

pub fn second(form: &Form, view: &FormView) -> Place {
    Some((epfd(form, view)?, "Float 2"))
}

pub fn mult(form: &Form, view: &FormView) -> Place {
    Some((epfd(form, view)?, "Float"))
}

pub fn script(form: &Form, view: &FormView) -> Place {
    Some((param(form, &chosen_of(form, view, ENTRY)?, "Script Flags")?, "Script Flags"))
}

pub fn button_label(form: &Form, view: &FormView) -> Place {
    Some((param(form, &chosen_of(form, view, ENTRY)?, "Button Label")?, ""))
}

pub fn actor_value(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(p) = epfd(form, view) else { return };
    let known = |i: &usize| !ACTOR_VALUES[*i].starts_with("Unknown");
    let v: Vec<usize> = sorted(ACTOR_VALUES.len(), |i| ACTOR_VALUES[i]).into_iter().filter(known).collect();
    if let Some(i) = pick(ui, "actor value", Some(av_name(av(form, &p))), &v, |i| ACTOR_VALUES[i]) {
        change_at(form, view, &p, "Actor Value", |v| {
            *v = Value::Int((i as f32).to_bits().into());
            true
        });
    }
}

/// The spell cast besides the script; there is no `EPFD` without it.
pub fn spell(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(p) = epfd(form, view) else { return };
    let cur = link(form, &p);
    match crate::forms::choose(ui, s, view, "SPEL", &[Sig(*b"SPEL")], cur) {
        Some(Some(g)) => {
            if let Some(Value::Union(k, _)) = variant(form, &p, 4) {
                put(form, view, &p, Value::Union(k, Box::new(Value::Int(g.0.into()))));
            }
        }
        Some(None) => _ = form.value.remove_path(&p),
        None => {}
    }
}

/// The numbers of the fragments of the other entries.
fn others(form: &Form, el: &[u16]) -> Vec<u16> {
    let Some((own, list)) = el.split_last() else { return Vec::new() };
    let of = |k: u16| {
        let p = param(form, &element(form, list, k.into()), "Script Flags")?;
        Some(u16::from_le_bytes(form.bytes_at(&p)?.get(2..4)?.try_into().ok()?))
    };
    (0..form.value.element_count(list) as u16).filter(|k| k != own).filter_map(of).collect()
}

/// Add Activate Choice runs a fragment: the parameters of the entry hold its number.
pub fn code(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(el) = chosen_of(form, view, ENTRY) else { return };
    let Some(p) = param(form, &el, "Script Flags") else { return };
    let Some(b) = form.bytes_at(&p).filter(|b| b.len() == 4) else { return };
    let i = u16::from_le_bytes([b[2], b[3]]);
    let others = others(form, &el);
    layout::free(ui, view, |ui, view| {
        if !others.contains(&i) {
            return fragments::show(ui, s, form, view, Slot::PerkEntry { index: u32::from(i) }, "Papyrus Fragment");
        }
        ui.label(tl("Another entry has the same fragment number"));
        if ui.button(tl("Give a new one")).clicked() {
            let new = (others.iter().max().unwrap_or(&0) + 1).to_le_bytes();
            view.note(form.set_bytes_at(&p, &[b[0], b[1], new[0], new[1]]));
        }
    });
}

const TAB: &str = "Perk condition tab";

/// Conditions on the owner of the perk, on the target and so on: a list for each, kept only while it is not empty.
pub fn conditions(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let names: Vec<String> = chosen_of(form, view, ENTRY).map_or(Vec::new(), |el| POINTS[point(form, &el)].1.iter().map(|t| tl(t).to_string()).collect());
    let whole = ui.max_rect();
    let row = egui::Rect::from_min_size(whole.min, egui::vec2(whole.width(), crate::look::TAB));
    let body = egui::Rect::from_min_max(egui::pos2(whole.left(), row.bottom()), whole.max);
    let edge = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter().rect_stroke(body, 0.0, edge, egui::StrokeKind::Inside);
    let Some(el) = chosen_of(form, view, ENTRY) else { return };
    let mut tab = view.rows.get(TAB).copied().unwrap_or(0).min(names.len() - 1);
    crate::look::tabs(ui, row, &names, &mut tab);
    view.rows.insert(TAB, tab);
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("tab", tab)).max_rect(body.shrink(5.0)));
    let Some(list) = inside(form, &el, CONDS) else { return };
    let was = form.value.items.clone();
    let Some(at) = tab_list(form, &list, tab) else { return };
    view.conditions(&mut child, s, form, &at);
    if form.conditions_at(&at).is_some_and(|c| c.is_empty()) {
        drop_empty(form, &list, &at);
        if form.value.items.len() == was.len() {
            form.value.items = was;
        }
    }
}

fn drop_empty(form: &mut Form, list: &[u16], at: &[u16]) {
    let _ = form.value.remove_member(&at[..=list.len()]);
}

/// The conditions of a tab; the group for them is made at its place by the number of the tab.
fn tab_list(form: &mut Form, list: &[u16], tab: usize) -> Option<Path> {
    let of = |form: &Form, i: usize| part(form, &[list, &[i as u16]].concat(), "Run On (Tab Index)", 0);
    let n = form.value.element_count(list);
    let i = match (0..n).find(|i| of(form, *i) == tab) {
        Some(i) => i,
        None => {
            let el = form.value.add(&openck_model::Addable::Element(list.to_vec())).ok()?;
            let p = inside(form, &el, "Run On (Tab Index)")?;
            form.set_bytes_at(&p, &[tab as u8]).ok()?;
            let mut i = n;
            while i > 0 && of(form, i - 1) > tab {
                form.swap_elements(list, i - 1);
                i -= 1;
            }
            i
        }
    };
    inside(form, &[list, &[i as u16]].concat(), "Conditions")
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::conditions::Condition;
    use openck_session::{Active, OpenOptions};

    fn open() -> Option<Session> {
        let data = openck_testdata::data_dir()?;
        let game = data.parent().unwrap().to_path_buf();
        Some(Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-editor-test.esp".into()) }).unwrap())
    }

    /// The tables of the CK against the perks of the game; two old entries have a tab less.
    #[test]
    fn tables_fit_the_game() {
        let Some(mut s) = open() else { return };
        let (mut n, mut other) = (0, 0);
        for g in s.forms_of(Sig(*b"PERK")) {
            let f = s.open_form(g).unwrap();
            let Some(list) = f.list(LIST) else { continue };
            for i in 0..f.value.element_count(&list) {
                let el = element(&f, &list, i);
                if kind(&f, &el) != ENTRY {
                    continue;
                }
                let (p, k) = (POINTS[point(&f, &el)], function(&f, &el));
                assert!(fitting(point(&f, &el)).contains(&k), "{} {i}", s.describe(g));
                if of_actor_value(k) {
                    let v = param(&f, &el, "Data").and_then(|p| f.value.get_path(&p).cloned());
                    assert!(matches!(v, Some(Value::Union(8, _))), "{} {i} {v:?}", s.describe(g));
                }
                let t = param(&f, &el, "Type").and_then(|p| f.bytes_at(&p)).map_or(0, |b| b[0]);
                assert_eq!(t, FUNCTIONS[k].2, "{} {i}", s.describe(g));
                other += usize::from(part(&f, &el, DATA, 2) != p.1.len());
                n += 1;
            }
        }
        assert!(n > 400 && other <= 2, "{n} {other}");
    }

    /// Every entry point with every function it takes: written, read back as it was made.
    #[test]
    fn every_entry_is_written() {
        let Some(mut s) = open() else { return };
        let g = s.forms_of(Sig(*b"PERK"))[0];
        let mut f = s.open_form(g).unwrap();
        let mut view = FormView::default();
        let list = f.list(LIST).unwrap();
        let add = |f: &mut Form, view: &mut FormView| {
            let el = f.value.add(&openck_model::Addable::Element(list.clone())).unwrap();
            blank(f, &el);
            // The entries are written in the order of rank and priority: these are in it already.
            let (head, n) = (inside(f, &el, PRKE).unwrap(), *el.last().unwrap());
            f.set_bytes_at(&head, &[0, 100 + (n / 256) as u8, 255 - (n % 256) as u8]).unwrap();
            view.rows.insert(LIST, usize::from(n));
            el
        };
        add(&mut f, &mut view);
        let el = add(&mut f, &mut view);
        set_kind(&mut f, &mut view, &el, 1);
        for (i, point) in POINTS.iter().enumerate() {
            for k in fitting(i) {
                let el = add(&mut f, &mut view);
                set_kind(&mut f, &mut view, &el, ENTRY);
                set_point(&mut f, &mut view, &el, i);
                set_function(&mut f, &mut view, &el, k);
                // The last tab first: the groups come in the order of the tabs.
                for tab in (0..point.1.len()).rev() {
                    let conds = inside(&f, &el, CONDS).unwrap();
                    let at = tab_list(&mut f, &conds, tab).unwrap();
                    f.set_conditions_at(&at, &[Condition { function: 72, ..Condition::default() }]).unwrap();
                    assert_eq!(at[conds.len()], 0);
                }
            }
        }
        assert!(view.error.is_none(), "{:?}", view.error);
        assert!(s.apply(&f).unwrap());
        let again = s.open_form(g).unwrap();
        for (a, b) in again.value.items.iter().zip(&f.value.items) {
            // The texts are strings of their own in a plugin without tables.
            let text = |x: &openck_model::Item| {
                let openck_model::Item::Sub { value: v, .. } = x else { return false };
                matches!(v, Value::LStringId(_)) || matches!(v, Value::Union(_, x) if matches!(**x, Value::LStringId(_)))
            };
            assert!(a == b || a.path() == b.path() && text(b), "{a:?} {b:?}");
        }
        assert_eq!(again.value.items.len(), f.value.items.len());
        s.undo().unwrap();
    }

    /// The text of Set Text is a localized string inside a union: a copy in a plugin without tables keeps it.
    #[test]
    fn text_of_a_union_is_kept() {
        let Some(mut s) = open() else { return };
        let mut n = 0;
        for g in s.forms_of(Sig(*b"PERK")) {
            let mut f = s.open_form(g).unwrap();
            let Some(list) = f.list(LIST) else { continue };
            for i in 0..f.value.element_count(&list) {
                let el = element(&f, &list, i);
                if kind(&f, &el) != ENTRY || function(&f, &el) != 15 {
                    continue;
                }
                let p = param(&f, &el, "Data").unwrap();
                let was = s.form_text(&f, &p);
                assert!(!was.is_empty(), "{}", s.describe(g));
                let head = inside(&f, &el, PRKE).unwrap();
                change_at(&mut f, &mut FormView::default(), &head, "Priority", |v| {
                    *v = Value::Int(77);
                    true
                });
                assert!(s.apply(&f).unwrap());
                let mut again = s.open_form(g).unwrap();
                // The entry goes to its place by the new priority, and the text goes with it.
                let mut all = (0..again.value.element_count(&list)).map(|i| element(&again, &list, i));
                let el = all.find(|el| part(&again, el, PRKE, 2) == 77).unwrap();
                let p = param(&again, &el, "Data").unwrap();
                assert_eq!(s.form_text(&again, &p), was);
                again.set_text(&p, b"Pull".to_vec()).unwrap();
                assert!(s.apply(&again).unwrap());
                let last = s.open_form(g).unwrap();
                assert_eq!(s.form_text(&last, &p), "Pull");
                s.undo().unwrap();
                s.undo().unwrap();
                n += 1;
                break;
            }
        }
        assert!(n > 0);
    }
}
