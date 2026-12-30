//! Windows of Quest, Scene, Package and Perk (docs/ck/form-windows.md).

use eframe::egui::{self, Ui};
use openck_model::{Path, Value};
use openck_plugins::GlobalId;
use openck_session::{Form, Session, SessionNames, Slot};

use crate::forms::FormView;
use crate::fragments;
use crate::i18n::tl;
use crate::layout::{List, Show, button, button_like, chosen, free, inside, of_chosen, tick};
use crate::columns::left;
use crate::list_box::Col;
use crate::scripts;

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

const fn mid(title: &'static str, share: f32) -> Col {
    Col { title, share, center: true }
}

pub static LOG: List = List {
    sync: Some(stages_moved),
    table: &[(col("Log Entry", 0.21), Show::With(log_text)), (col("Conditions", 0.79), Show::With(|s, f, at, i| conds_text(s, f, at, i, 1)))],
    ..List::new("Log Entries", "Log Entries", &[(0, "", "Flags"), (2, "", "Log Entry"), (3, "", "Next quest")])
};
pub static STAGES: List = List {
    sync: Some(stages_moved),
    new: Some(|form, at, _| numbered(form, at)),
    table: &[(col("Index", 1.0), Show::Field(0))],
    ..List::new("Stages", "Quest Stages", &[(0, "Stage Index", "Index")])
};
pub static TARGETS: List = List {
    table: &[(col("Target Ref", 0.25), Show::Field(0)), (mid("Conditions", 0.75), Show::With(|s, f, at, i| conds_text(s, f, at, i, 1)))],
    ..List::new("Targets", "Target References", &[(0, "Alias", "Alias")])
};
pub static OBJECTIVES: List = List {
    new: Some(|form, at, _| numbered(form, at)),
    table: &[(col("Objective Index", 0.125), Show::Field(0)), (mid("OR", 0.125), Show::Field(2)), (mid("Display Text", 0.75), Show::Field(1))],
    ..List::new("Objectives", "Quest Objectives", &[(0, "", "Index"), (2, "", "Display Text"), (1, "", "ORed With Previous")])
};
pub static ALIASES: List = List {
    kinds: &["New Reference Alias", "New Location Alias"],
    new: Some(new_alias),
    sync: Some(aliases_moved),
    table: ALIAS_TABLE,
    dialog: Some(alias_dialog),
    ..List::new("Aliases", "Quest Aliases", &[(0, "", "Alias ID"), (1, "", "Alias Name"), (2, "", "Flags")])
};
pub static FACTIONS: List =
    List { table: &[(col("Editor ID", 1.0), Show::Form(0))], ..List::new("Alias Factions", "Alias Factions", &[(0, "", "Faction")]) };
pub static SPELLS: List =
    List { table: &[(col("Editor ID", 1.0), Show::Form(0))], ..List::new("Alias Spells", "Alias Spells", &[(0, "", "Spell")]) };
pub static PACKAGES: List =
    List { table: &[(col("Editor ID", 1.0), Show::Form(0))], ..List::new("Alias Package Data", "Alias Package Data", &[(0, "", "Package")]) };
pub static TEXT_GLOBALS: List = List::new("Text Display Globals", "Text Display Globals", &[(0, "", "Editor ID")]);

pub fn number(form: &Form, path: &[u16]) -> Option<i64> {
    match form.value.get_path(path)? {
        Value::Int(x) => Some(*x),
        Value::Struct(f) => match f.first()? {
            Value::Int(x) => Some(*x),
            _ => None,
        },
        _ => None,
    }
}

/// Add the subrecords the CK always writes, by the names of their members; without names all of them.
pub fn complete(form: &mut Form, at: &[u16], names: &[&str]) {
    use openck_model::defs::MemberDef;
    let Some(MemberDef::Struct(d)) = openck_model::member_at(form.value.def, at) else { return };
    for (i, m) in d.members.iter().enumerate() {
        if matches!(m, MemberDef::Sub(_)) && (names.is_empty() || names.contains(&m.name())) {
            // What is there already is refused.
            let _ = form.value.add(&openck_model::Addable::Member([at, &[i as u16]].concat()));
        }
    }
}

pub fn put(form: &mut Form, at: &[u16], name: &str, x: u32) {
    if let Some(p) = inside(form, at, name) {
        let _ = form.set_bytes_at(&p, &x.to_le_bytes());
    }
}

pub fn new_phase(form: &mut Form, at: &[u16], _: usize) {
    complete(form, at, &[]);
    put(form, at, "Editor Width", 200);
}

/// Death End, Combat End and Dialogue Pause, as nearly all actors of the game have.
pub fn new_actor(form: &mut Form, at: &[u16], _: usize) {
    complete(form, at, &[]);
    put(form, at, "Behaviour Flags", 0x1A);
}

/// A new alias takes the number the quest keeps for it.
fn new_alias(form: &mut Form, at: &[u16], _: usize) {
    complete(form, at, &["Flags", "Voice Types", "Alias End"]);
    let id = form.bytes(b"ANAM").and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes);
    let _ = form.set_bytes_at(&[at, &[0]].concat(), &id.to_le_bytes());
    let _ = form.set_bytes(b"ANAM", Some(&(id + 1).to_le_bytes()));
}

/// The path of a log entry is stages, stage, log entries, entry.
fn stage_code(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, at: &[u16]) {
    let Some(stage) = number(form, &[&at[..2], &[0]].concat()) else { return };
    let slot = Slot::Stage { stage: stage as u32, log_entry: u32::from(at[3]) };
    fragments::show(ui, s, form, view, slot, "Papyrus Fragment");
}

/// The numbers of the stages and how many log entries each has.
pub fn stages(form: &Form) -> Vec<(u32, usize)> {
    let Some(at) = form.list("Stages") else { return Vec::new() };
    (0..form.value.element_count(&at) as u16)
        .filter_map(|i| {
            let el = [&at[..], &[i]].concat();
            let logs = inside(form, &el, "Log Entries").map_or(0, |p| form.value.element_count(&p));
            Some((number(form, &[&el[..], &[0]].concat())? as u32, logs))
        })
        .collect()
}

/// Fragments are kept by the number of the stage and of the log entry: they follow both.
fn stages_moved(form: &mut Form, was: &Form, view: &mut FormView) {
    use openck_session::compile::vmad::Fragments;
    let (old, new) = (stages(was), stages(form));
    if old == new {
        return;
    }
    let count = |v: &[(u32, usize)], x: u32| v.iter().filter(|s| s.0 == x).count();
    // The place of a log entry now; `None` if it is gone. A stage met twice cannot be told apart and stays.
    let row = view.row_of("Log Entries") as u32;
    let place = |stage: u32, log: u32| -> Option<(u32, u32)> {
        let Some(i) = old.iter().position(|s| s.0 == stage).filter(|_| count(&old, stage) == 1) else { return Some((stage, log)) };
        if new.len() == old.len() {
            let (now, logs) = new[i];
            if logs >= old[i].1 {
                return Some((if count(&new, now) == 1 { now } else { stage }, log));
            }
            // The chosen entry was deleted: the later ones moved up.
            return (log != row).then_some((stage, if log > row { log - 1 } else { log }));
        }
        (count(&new, stage) > 0).then_some((stage, log))
    };
    view.drafts.retain_mut(|d| {
        let Slot::Stage { stage, log_entry } = d.slot else { return true };
        let to = place(stage, log_entry);
        if let Some((stage, log_entry)) = to {
            d.slot = Slot::Stage { stage, log_entry };
        }
        to.is_some()
    });
    let Ok(mut v) = form.vmad() else { return };
    let Some(Fragments::Quest(q)) = &mut v.fragments else { return };
    q.fragments.retain_mut(|f| {
        let to = place(f.stage, f.log_entry);
        if let Some(x) = to {
            (f.stage, f.log_entry) = x;
        }
        to.is_some()
    });
    view.note(form.set_vmad(&v));
}

/// A deleted alias takes its scripts with it.
fn aliases_moved(form: &mut Form, was: &Form, view: &mut FormView) {
    let ids = |f: &Form| -> Vec<i64> {
        let Some(at) = f.list("Aliases") else { return Vec::new() };
        (0..f.value.element_count(&at) as u16)
            .filter_map(|i| (0..2).find_map(|k| number(f, &[&at[..], &[i, k, 0]].concat())))
            .collect()
    };
    let now = ids(form);
    let gone: Vec<i64> = ids(was).into_iter().filter(|x| !now.contains(x)).collect();
    if gone.is_empty() {
        return;
    }
    let Ok(mut v) = form.vmad() else { return };
    for x in gone {
        scripts::set_alias(&mut v, form.form, x as i16, Vec::new());
    }
    if form.vmad().is_ok_and(|was| was != v) {
        view.note(form.set_vmad(&v));
    }
}

// The tabs of the stages and the objectives (dialogs 3240 and 3245).

type Found = Option<(Path, &'static str)>;

/// An entry without a text says so.
fn log_text(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let p = [&crate::layout::element(form, at, i)[..], &[2]].concat();
    let text = form.value.get_path(&p).map(|_| s.form_text(form, &p)).unwrap_or_default();
    if text.is_empty() { "EMPTY".into() } else { text }
}

fn conds_text(s: &Session, form: &Form, at: &[u16], i: usize, k: u16) -> String {
    let names = SessionNames::new(s, None);
    let list = form.conditions_at(&[at, &[i as u16, k]].concat()).unwrap_or_default();
    list.iter().map(|c| c.to_text(&names)).collect::<Vec<_>>().join("; ")
}

/// A new stage or objective: the next ten, as quests are numbered.
fn numbered(form: &mut Form, at: &[u16]) {
    let list = &at[..at.len() - 1];
    let get = |i: usize| number(form, &[list, &[i as u16, 0]].concat());
    let last = (0..form.value.element_count(list)).filter(|i| *i as u16 != at[at.len() - 1]).filter_map(get).max();
    let next = last.map_or(0, |x| (x / 10 + 1) * 10) as u16;
    let p = [at, &[0]].concat();
    if let Some(mut b) = form.bytes_at(&p) {
        b[..2].copy_from_slice(&next.to_le_bytes());
        let _ = form.set_bytes_at(&p, &b);
    }
}

pub fn stage(form: &Form, view: &FormView, field: &'static str) -> Found {
    Some((of_chosen(form, view, &STAGES, &form.list("Stages")?, 0)?, field))
}

pub fn stages_at(form: &Form, _: &FormView) -> Found {
    Some((form.list("Stages")?, ""))
}

pub fn logs(form: &Form, view: &FormView) -> Found {
    Some((of_chosen(form, view, &STAGES, &form.list("Stages")?, 1)?, ""))
}

/// Member `k` of the chosen log entry.
pub fn log(form: &Form, view: &FormView, k: u16) -> Found {
    Some((of_chosen(form, view, &LOG, &logs(form, view)?.0, k)?, ""))
}

pub fn log_code(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if let Some(at) = logs(form, view).and_then(|l| chosen(form, view, &LOG, &l.0)) {
        free(ui, view, |ui, view| stage_code(ui, s, form, view, &at));
    }
}

pub fn objectives(form: &Form, _: &FormView) -> Found {
    Some((form.list("Objectives")?, ""))
}

pub fn objective(form: &Form, view: &FormView, k: u16) -> Found {
    Some((of_chosen(form, view, &OBJECTIVES, &form.list("Objectives")?, k)?, ""))
}

pub fn target(form: &Form, view: &FormView, k: u16, field: &'static str) -> Found {
    Some((of_chosen(form, view, &TARGETS, &objective(form, view, 3)?.0, k)?, field))
}

// The table of aliases and the dialogs of one (3352, 3363 and 3364).

const FLAGS: u16 = 2;
/// The bits that allow something, in both kinds, in the CK's order.
const ALLOW: [(u8, &str); 5] = [(3, "Reuse"), (4, "Dead"), (7, "Disabled"), (9, "Reserved"), (12, "Destroyed")];
/// The CK writes the other bits as letters in a row.
const LETTERS: [(u8, char); 7] = [(0, 'R'), (1, 'O'), (6, 'E'), (2, 'Q'), (8, 'D'), (11, 'F'), (14, 'U')];

fn alias_flags(form: &Form, at: &[u16], i: usize) -> i64 {
    number(form, &[&crate::layout::element(form, at, i)[..], &[FLAGS]].concat()).unwrap_or(0)
}

fn bits(x: i64, names: &[(u8, &'static str)]) -> String {
    names.iter().filter(|(b, _)| x >> b & 1 == 1).map(|(_, n)| tl(n)).collect::<Vec<_>>().join(", ")
}

fn is_location(at: &[u16]) -> bool {
    at.last() == Some(&1)
}

const FILL: [&[&str]; 2] = [
    &["Specific Reference", "Unique Actor", "Location Alias Reference", "External Alias Reference", "Create Reference to Object", "Find Matching Reference"],
    &["Specific Location", "Reference Alias Location", "External Alias Location", "Find Matching Location"],
];

/// How the alias at `at` is filled: the number of the kind. Without a word about it, it looks for a match.
fn fill_of(form: &Form, at: &[u16]) -> u16 {
    let find = FILL[usize::from(is_location(at))].len() as u16 - 1;
    let Some(fill) = inside(form, at, "Fill Type") else { return find };
    form.value.items.iter().filter_map(|it| it.path()).find(|p| p.starts_with(&fill)).map_or(find, |p| p[fill.len()])
}

/// An alias nothing is said of but its conditions; without them too the CK writes it as a reference that was not chosen.
fn unfilled(form: &Form, el: &[u16]) -> String {
    let list = inside(form, el, "Match Conditions").and_then(|p| inside(form, &p, "Conditions"));
    let n = list.map_or(0, |c| form.value.element_count(&c));
    if n == 0 && !is_location(el) { "Forced: NONE".into() } else { tl("Conditions").into() }
}

/// How the alias is filled and with what, in the words of the CK.
pub fn fill_name(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    use crate::layout::text_at;
    let el = crate::layout::element(form, at, i);
    let k = fill_of(form, &el);
    let Some(fill) = inside(form, &el, "Fill Type") else { return unfilled(form, &el) };
    let path = |rest: &[u16]| [&fill[..], &[k], rest].concat();
    let id = |rest: &[u16]| number(form, &path(rest)).filter(|x| *x != 0).map(|x| GlobalId(x as u32));
    let own = |rest: &[u16]| number(form, &path(rest)).and_then(|x| alias_named(form, x & 0xFFFF));
    let name = |g: GlobalId| Some(s.editor_id(g)).filter(|t| !t.is_empty()).unwrap_or_else(|| s.describe(g));
    match (is_location(&el), k) {
        (_, 0) => id(&[0]).map_or("Forced: NONE".into(), |g| {
            // The player is not in the files.
            let edid = if g == crate::ref_pick::PLAYER { "PlayerRef".into() } else { s.editor_id(g) };
            // One without a name goes by that of its base object.
            let edid = if edid.is_empty() { s.base_object(g).map(|b| s.editor_id(b)).unwrap_or_default() } else { edid };
            format!("Forced: {edid} ({:08X})", g.0)
        }),
        (false, 1) => id(&[0]).map_or("UniqueActor: NONE".into(), |g| format!("UniqueActor '{}'", name(g))),
        (false, 2) => match (own(&[0]), id(&[1])) {
            (Some(a), Some(g)) => format!("{a}'s RefType: {}", name(g)),
            _ => "Loc Alias: NONE".into(),
        },
        (true, 1) => match (own(&[0]), id(&[1])) {
            (Some(a), Some(g)) => format!("{a}'s {} Loc", name(g)),
            (Some(a), None) => format!("{a}'s current Loc"),
            _ => "Ref Alias Loc: NONE".into(),
        },
        (false, 3) | (true, 2) => {
            let alias = id(&[0]).zip(number(form, &path(&[1]))).and_then(|(q, x)| Some((q, alias_named(&s.open_form(q).ok()?, x)?)));
            alias.map_or("External Alias: NONE".into(), |(q, a)| format!("Match {a} in {}", name(q)))
        }
        (false, 4) => match (id(&[0]), own(&[1])) {
            (Some(g), Some(a)) => {
                let within = matches!(form.value.get_path(&path(&[1])), Some(Value::Struct(f)) if matches!(f[..], [_, Value::Int(0x8000), ..]));
                format!("Created '{}' {} {a}", name(g), if within { "in" } else { "at" })
            }
            _ => "Created: NONE".into(),
        },
        (location, _) => {
            let (event, near): (&[u16], &[u16]) = if location { (&[], &[]) } else { (&[0, 1], &[0, 0]) };
            if has(form, &path(event)) {
                let part = |n: u16| text_at(s, form, &path(&[event, &[n]].concat()), "");
                format!("Event: {} Data: {}", part(0), part(1))
            } else if !location && has(form, &path(near)) {
                own(&[0, 0, 0]).map_or("Near: NONE".into(), |a| format!("Near: {a} Type: Linked Child"))
            } else {
                unfilled(form, &el)
            }
        }
    }
}

/// The name of an alias of the quest by its number.
fn alias_named(quest: &Form, id: i64) -> Option<String> {
    let list = quest.list("Aliases")?;
    (0..quest.value.element_count(&list)).map(|i| crate::layout::element(quest, &list, i)).find(|el| number(quest, &[&el[..], &[0]].concat()) == Some(id)).map(|el| {
        match quest.value.get_path(&[&el[..], &[1]].concat()) {
            Some(Value::Str(b)) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        }
    })
}

/// A column a location alias has no use for.
fn of_reference(form: &Form, at: &[u16], i: usize, text: impl FnOnce() -> String) -> String {
    if is_location(&crate::layout::element(form, at, i)) { "N/A".into() } else { text() }
}

/// The things of the alias with their counts.
fn inventory(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let el = crate::layout::element(form, at, i);
    let list = inside(form, &el, "Items");
    let n = list.as_ref().map_or(0, |l| form.value.element_count(l) as u16);
    let one = |k: u16| {
        let Some(Value::Struct(f)) = form.value.get_path(&[&list.as_ref()?[..], &[k, 0]].concat()) else { return None };
        let [Value::Int(g), Value::Int(count), ..] = f[..] else { return None };
        Some(format!("{count} {}", s.editor_id(GlobalId(g as u32))))
    };
    let all: Vec<String> = (0..n).filter_map(one).collect();
    if all.is_empty() { "-NONE-".into() } else { all.join(", ") }
}

/// The names of the forms in a list of the alias.
fn forms_in(s: &Session, form: &Form, at: &[u16], i: usize, name: &str) -> String {
    let el = crate::layout::element(form, at, i);
    let Some(list) = inside(form, &el, name) else { return String::new() };
    let ids: Vec<GlobalId> = if name == "Keywords" {
        inside(form, &list, "Keywords").map_or(Vec::new(), |p| form.ids_at(&p))
    } else {
        (0..form.value.element_count(&list) as u16).filter_map(|k| number(form, &[&list[..], &[k]].concat())).map(|x| GlobalId(x as u32)).collect()
    };
    ids.into_iter().map(|g| s.editor_id(g)).collect::<Vec<_>>().join(", ")
}

fn alias_script_names(_: &Session, form: &Form, at: &[u16], i: usize) -> String {
    use openck_session::compile::vmad::Fragments;
    let id = number(form, &[&crate::layout::element(form, at, i)[..], &[0]].concat()).unwrap_or(-1) as i16;
    match form.vmad().ok().and_then(|v| v.fragments) {
        Some(Fragments::Quest(q)) => {
            let own = q.aliases.into_iter().flatten().find(|a| a.object.alias == id);
            own.map_or(Vec::new(), |a| a.scripts).iter().map(|x| String::from_utf8_lossy(&x.name).into_owned()).collect::<Vec<_>>().join(", ")
        }
        _ => String::new(),
    }
}

const ALIAS_TABLE: crate::layout::Table = &[
    (left("Alias Name", 0.08), Show::Field(1)),
    (mid("Optional", 0.05), Show::With(|_, f, at, i| if alias_flags(f, at, i) & 2 != 0 { "Y" } else { "N" }.into())),
    (mid("Type", 0.05), Show::With(|_, f, at, i| if is_location(&crate::layout::element(f, at, i)) { "Loc" } else { "Ref" }.into())),
    (mid("Fill Type", 0.16), Show::With(fill_name)),
    (mid("Flags", 0.06), Show::With(|_, f, at, i| LETTERS.iter().filter(|(b, _)| alias_flags(f, at, i) >> b & 1 == 1).map(|x| x.1).collect())),
    (mid("Allow", 0.06), Show::With(|_, f, at, i| bits(alias_flags(f, at, i), &ALLOW))),
    (mid("Papyrus", 0.09), Show::With(|s, f, at, i| of_reference(f, at, i, || alias_script_names(s, f, at, i)))),
    (mid("Packages", 0.08), Show::With(|s, f, at, i| of_reference(f, at, i, || forms_in(s, f, at, i, "Alias Package Data")))),
    (mid("Inventory", 0.08), Show::With(|s, f, at, i| of_reference(f, at, i, || inventory(s, f, at, i)))),
    (mid("Factions", 0.08), Show::With(|s, f, at, i| of_reference(f, at, i, || forms_in(s, f, at, i, "Alias Factions")))),
    (mid("Spells", 0.08), Show::With(|s, f, at, i| of_reference(f, at, i, || forms_in(s, f, at, i, "Alias Spells")))),
    (mid("Keywords", 0.08), Show::With(|s, f, at, i| {
        // Only here and in Inventory the CK has a word for nothing.
        of_reference(f, at, i, || Some(forms_in(s, f, at, i, "Keywords")).filter(|t| !t.is_empty()).unwrap_or_else(|| "-NONE-".into()))
    })),
];

fn alias_dialog(at: &[u16]) -> crate::layout::Dialog {
    if is_location(at) { crate::quest_dialogs::LOCATION_ALIAS } else { crate::quest_dialogs::REFERENCE_ALIAS }
}

/// The chosen alias.
pub fn alias_at(form: &Form, view: &FormView) -> Option<Path> {
    chosen(form, view, &ALIASES, &form.list("Aliases")?)
}

/// A member of the chosen alias by its name.
pub fn of_alias(form: &Form, view: &FormView, name: &str) -> Found {
    Some((inside(form, &alias_at(form, view)?, name)?, ""))
}

pub fn alias_conditions(form: &Form, view: &FormView) -> Found {
    let p = of_alias(form, view, "Match Conditions")?.0;
    Some((inside(form, &p, "Conditions")?, ""))
}

pub fn alias_keywords(form: &Form, view: &FormView) -> Found {
    let p = of_alias(form, view, "Keywords")?.0;
    Some((inside(form, &p, "Keywords")?, ""))
}

/// A part of the chosen way to fill the alias: `None` while it is filled in another way.
pub fn fill_at(form: &Form, view: &FormView, k: u16, rest: &[u16], field: &'static str) -> Found {
    let at = alias_at(form, view)?;
    let there = fill_of(form, &at) == k;
    let p = [&inside(form, &at, "Fill Type")?[..], &[k], rest].concat();
    // From Event and Near Alias stand under marks of their own.
    let find = k as usize + 1 == FILL[usize::from(is_location(&at))].len();
    (there && (!find || has(form, &p[..p.len() - 1]))).then_some((p, field))
}

/// Whether the record has something under the path.
fn has(form: &Form, p: &[u16]) -> bool {
    form.value.items.iter().any(|it| it.path().is_some_and(|x| x.starts_with(p)))
}

pub fn fill<const K: u16>(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = alias_at(form, view) else { return };
    let names = FILL[usize::from(is_location(&at))];
    let on = fill_of(form, &at) == K;
    if !crate::layout::radio(ui, on, names[K as usize]).clicked() || on {
        return;
    }
    // Finding a match writes nothing until it is told by what.
    refill(form, view, &at, (K as usize + 1 != names.len()).then_some(&[K]));
}

/// Fill the alias another way, by its path among those of Fill Type; nothing of the old one stays.
fn refill(form: &mut Form, view: &mut FormView, at: &[u16], way: Option<&[u16]>) {
    let Some(p) = inside(form, at, "Fill Type") else { return };
    form.value.items.retain(|it| !it.path().is_some_and(|x| x.starts_with(&p)));
    if let Some(way) = way {
        let p = [&p[..], way].concat();
        view.note(form.value.add(&openck_model::Addable::Member(p.clone())));
        // No alias yet; 0 is the first one.
        if let Some(a) = inside(form, &p, "Alias")
            && let Some(mut b) = form.bytes_at(&a)
        {
            let n = b.len().min(if way == [4] { 2 } else { 4 });
            b[..n].fill(0xFF);
            view.note(form.set_bytes_at(&a, &b));
        }
    }
}

/// The CK writes a way to fill an alias only when all of it is chosen; without it the alias looks for a match.
pub fn settle_fills(form: &mut Form) {
    let Some(list) = form.list("Aliases") else { return };
    for i in 0..form.value.element_count(&list) {
        let el = crate::layout::element(form, &list, i);
        let Some(fill) = inside(form, &el, "Fill Type") else { continue };
        if !has(form, &fill) {
            continue;
        }
        let k = fill_of(form, &el);
        let at = |rest: &[u16]| [&fill[..], &[k], rest].concat();
        let link = |rest: &[u16]| number(form, &at(rest)).is_some_and(|x| x != 0);
        let alias = |rest: &[u16]| number(form, &at(rest)).is_some_and(|x| x != -1 && x != 0xFFFF_FFFF);
        let location = is_location(&el);
        let whole = match (location, k) {
            (_, 0) | (false, 1) => link(&[0]),
            (true, 1) => alias(&[0]),
            (false, 2) => alias(&[0]) && link(&[1]),
            (false, 3) | (true, 2) => link(&[0]) && alias(&[1]),
            (false, 4) => link(&[0]) && alias(&[1]),
            (true, _) => [[0], [1]].iter().all(|x| link(x) && alias(x)),
            (false, _) if has(form, &at(&[0, 0])) => alias(&[0, 0, 0]),
            (false, _) => [[0, 1, 0], [0, 1, 1]].iter().all(|x| link(x) && alias(x)),
        };
        // The keyword of the location of an alias may be none.
        let bare = (location && k == 1 && !link(&[1])).then(|| at(&[1]));
        form.value.items.retain(|it| {
            it.path().is_none_or(|p| if whole { bare.as_ref().is_none_or(|b| !p.starts_with(b)) } else { !p.starts_with(&fill) })
        });
    }
}

const NEARBY: u8 = 5;
const ESSENTIAL: u8 = 6;
const PROTECTED: u8 = 10;
const STORED: u8 = 14;

fn flags_of(form: &Form, at: &[u16]) -> u32 {
    number(form, &[at, &[FLAGS]].concat()).unwrap_or(0) as u32
}

fn set_flags(form: &mut Form, view: &mut FormView, at: &[u16], on: u32, off: u32) {
    let x = (flags_of(form, at) | on) & !off;
    view.note(form.set_bytes_at(&[at, &[FLAGS]].concat(), &x.to_le_bytes()));
}

/// Essential and Protected: one of the two at most.
fn guarded(ui: &mut Ui, form: &mut Form, view: &mut FormView, bit: u8, other: u8, label: &'static str) {
    let Some(at) = alias_at(form, view) else { return };
    let mut on = flags_of(form, &at) >> bit & 1 == 1;
    if tick(ui, &mut on, label) {
        let bit = 1 << bit;
        if on { set_flags(form, view, &at, bit, 1 << other) } else { set_flags(form, view, &at, 0, bit) }
    }
}

pub fn essential(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    guarded(ui, form, view, ESSENTIAL, PROTECTED, "Essential");
}

pub fn protected(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    guarded(ui, form, view, PROTECTED, ESSENTIAL, "Protected");
}

fn message_of(form: &Form, view: &FormView) -> i64 {
    of_alias(form, view, "Display Name").and_then(|p| number(form, &p.0)).unwrap_or(0)
}

pub fn display_name(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    use crate::layout::{W, What};
    static FIELD: W = W::In(|f, v| of_alias(f, v, "Display Name"), "", What::Value);
    let was = message_of(form, view);
    crate::layout::draw(ui, s, form, view, &FIELD);
    renamed(form, view, was);
}

/// An alias given a Display Name uses the stored text.
fn renamed(form: &mut Form, view: &mut FormView, was: i64) {
    let now = message_of(form, view);
    if now != was
        && now != 0
        && let Some(at) = alias_at(form, view)
    {
        set_flags(form, view, &at, 1 << STORED, 0);
    }
}

pub fn unnamed(form: &Form, view: &FormView) -> bool {
    message_of(form, view) == 0
}

/// Looks for a match with neither From Event nor Near Alias.
pub fn plain_match(form: &Form, view: &FormView) -> bool {
    alias_at(form, view).is_some_and(|at| inside(form, &at, "Fill Type").is_none_or(|p| !has(form, &p)))
}

/// Closest is only about the loaded area.
pub fn in_loaded_area(form: &Form, view: &FormView) -> bool {
    plain_match(form, view) && alias_at(form, view).is_some_and(|at| flags_of(form, &at) >> NEARBY & 1 == 1)
}

pub fn is_created(form: &Form, view: &FormView) -> bool {
    alias_at(form, view).is_some_and(|at| !is_location(&at) && fill_of(form, &at) == 4)
}

/// From Event and, for a reference, Near Alias: one of them at most.
fn matching(ui: &mut Ui, form: &mut Form, view: &mut FormView, near: bool, label: &'static str) {
    let Some(at) = alias_at(form, view) else { return };
    let find = FILL[usize::from(is_location(&at))].len() as u16 - 1;
    let Some(p) = inside(form, &at, "Fill Type").filter(|_| fill_of(form, &at) == find) else {
        ui.disable();
        tick(ui, &mut false, label);
        return;
    };
    let kind: &[u16] = if is_location(&at) { &[] } else { &[0, if near { 0 } else { 1 }] };
    let way = [&[find], kind].concat();
    let mut on = has(form, &[&p[..], &way].concat());
    // The other one goes first, and neither is for the loaded area.
    if !on && (!plain_match(form, view) || in_loaded_area(form, view)) {
        ui.disable();
    }
    if tick(ui, &mut on, label) {
        refill(form, view, &at, on.then_some(&way));
    }
}

pub fn from_event(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    matching(ui, form, view, false, "From Event");
}

pub fn near_alias(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    matching(ui, form, view, true, "Near Alias");
}

/// The alias of another quest, by the names that quest gives them.
pub fn external(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let location = alias_at(form, view).is_some_and(|p| is_location(&p));
    let k = if location { 2 } else { 3 };
    let link = |i| fill_at(form, view, k, &[i], "").and_then(|p| number(form, &p.0));
    let (Some(quest), Some((path, _))) = (link(0).filter(|x| *x != 0), fill_at(form, view, k, &[1], "")) else {
        ui.disable();
        button_like(ui, tl("NONE"));
        return;
    };
    let quest = GlobalId(quest as u32);
    if view.other_aliases.as_ref().is_none_or(|x| x.0 != quest) {
        let list = s.open_form(quest).map(|q| s.aliases_of(&q)).unwrap_or_default();
        view.other_aliases = Some((quest, list.into_iter().map(|a| (a.id as i64, a.name)).collect()));
    }
    let list = view.other_aliases.as_ref().map(|x| x.1.clone()).unwrap_or_default();
    let cur = number(form, &path).unwrap_or(-1);
    let shown = list.iter().find(|a| a.0 == cur).map_or_else(|| cur.to_string(), |a| a.1.clone());
    let w = ui.available_width();
    if let Some(i) = crate::batch::combo_at(ui, "external", &shown, list.len(), |i| list[i].1.clone(), w).0 {
        let x = i.map_or(-1, |i| list[i].0 as i32);
        view.note(form.set_bytes_at(&path, &x.to_le_bytes()));
    }
}

pub fn alias_scripts(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if let Some(id) = alias_at(form, view).and_then(|p| number(form, &[&p[..], &[0]].concat())) {
        scripts::of_alias(ui, s, form, view, id as i16);
    }
}

pub fn order(ui: &mut Ui, form: &mut Form, view: &mut FormView, l: &'static List, at: Option<Path>, up: bool) {
    let n = at.as_ref().map_or(0, |p| form.value.element_count(p));
    let row = view.row_of(l.name);
    let to = if up { row.checked_sub(1) } else { row.checked_add(1) }.filter(|t| row < n && *t < n);
    if to.is_none() {
        ui.disable();
    }
    if button(ui, if up { "<<" } else { ">>" }).clicked()
        && let Some((to, at)) = to.zip(at)
    {
        form.swap_elements(&at, row.min(to));
        view.rows.insert(l.name, to);
    }
}

pub fn alias_up(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = form.list("Aliases");
    order(ui, form, view, &ALIASES, at, true);
}

pub fn alias_down(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = form.list("Aliases");
    order(ui, form, view, &ALIASES, at, false);
}

pub fn package_up(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = of_alias(form, view, "Alias Package Data").map(|p| p.0);
    order(ui, form, view, &PACKAGES, at, true);
}

pub fn package_down(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = of_alias(form, view, "Alias Package Data").map(|p| p.0);
    order(ui, form, view, &PACKAGES, at, false);
}

/// The event of the story the quest starts by.
pub fn scope(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    use openck_model::defs::{IntFormat, ValueDef};
    let p = form.path(b"ENAM");
    let name = p.and_then(|p| match (&openck_model::sub_def(form.value.def, &p)?.value, form.value.get_path(&p)?) {
        (ValueDef::Int(d), Value::Int(x)) => match d.format {
            IntFormat::Enum(e) => e.name_of(*x).map(str::to_string),
            _ => Some(x.to_string()),
        },
        (_, Value::Str(b)) => Some(String::from_utf8_lossy(b).into_owned()),
        _ => None,
    });
    let text = format!("{}: {}", tl("Scope Event"), name.unwrap_or_else(|| tl("NONE").to_string()));
    crate::layout::label_in(ui, ui.max_rect(), &text, egui::Align::Min);
}

/// The number after the last one given; the kind of the action and what goes with it.
pub fn new_action(form: &mut Form, at: &[u16], kind: usize) {
    let id = form.bytes(b"INAM").and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes) + 1;
    // Without the marker at the end the next reading would take it for two actions.
    complete(form, at, &["Name", "Actor ID", "Index", "Start Phase", "End Phase", "Marker"]);
    let _ = form.set_bytes_at(&[at, &[0]].concat(), &(kind as u16).to_le_bytes());
    put(form, at, "Index", id);
    let _ = form.set_bytes(b"INAM", Some(&id.to_le_bytes()));
    if let Some(p) = inside(form, at, "Type Specific Action") {
        form.value.items.retain(|it| !it.path().is_some_and(|x| x.starts_with(&p)));
        if kind != 1 {
            let el = [&p[..], &[kind as u16]].concat();
            let _ = form.value.add(&openck_model::Addable::Member(el.clone()));
            complete(form, &el, &[]);
            put(form, &el, "Headtrack Actor ID", u32::MAX);
            put(form, &el, "Looping - Max", 10f32.to_bits());
            put(form, &el, "Looping - Min", 1f32.to_bits());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{game, rec};

    #[test]
    fn marks_of_an_alias_depend_on_each_other() {
        let id = |v: u32| v.to_le_bytes().to_vec();
        let f: Vec<(&[u8; 4], Vec<u8>)> =
            vec![(b"DNAM", vec![0; 12]), (b"NEXT", vec![]), (b"ANAM", id(1)), (b"ALST", id(0)), (b"ALID", b"Man\0".to_vec()), (b"FNAM", id(0)), (b"ALDN", id(0x811)), (b"ALED", vec![])];
        let s = game("alias-marks", vec![rec(b"QUST", 0x810, "Quest", f), rec(b"MESG", 0x811, "Name", vec![])]);
        let mut form = s.open_form(GlobalId(0x810)).unwrap();
        let mut view = FormView::default();
        view.rows.insert(ALIASES.name, 0);
        let at = alias_at(&form, &view).unwrap();
        let on = |f: &Form, v: &FormView| [plain_match, in_loaded_area, is_created, unnamed].map(|x| x(f, v));
        assert_eq!(on(&form, &view), [true, false, false, false]);
        renamed(&mut form, &mut view, 0x811);
        assert_eq!(flags_of(&form, &at), 0);
        renamed(&mut form, &mut view, 0);
        assert_eq!(flags_of(&form, &at), 1 << STORED);
        set_flags(&mut form, &mut view, &at, 1 << NEARBY, 1 << STORED);
        assert_eq!((flags_of(&form, &at), on(&form, &view)), (1 << NEARBY, [true, true, false, false]));
        refill(&mut form, &mut view, &at, Some(&[4]));
        assert_eq!(on(&form, &view), [false, false, true, false]);
        refill(&mut form, &mut view, &at, Some(&[5, 0, 1]));
        assert_eq!(on(&form, &view), [false; 4]);
        assert!(view.error.is_none());
        let _ = std::fs::remove_dir_all(&s.game);
    }

    /// Every way to fill an alias takes the place of the one before, is written and read back; the rest of the alias and
    /// the alias beside it stay.
    #[test]
    fn ways_to_fill() {
        let id = |v: u32| v.to_le_bytes().to_vec();
        let alias = |kind: &'static [u8; 4], n: u32, name: &str| vec![(kind, id(n)), (b"ALID", [name.as_bytes(), &[0]].concat()), (b"FNAM", id(2)), (b"ALED", vec![])];
        let mut f: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"DNAM", vec![0; 12]), (b"NEXT", vec![]), (b"ANAM", id(2))];
        f.extend(alias(b"ALST", 0, "Man"));
        f.extend(alias(b"ALLS", 1, "Place"));
        let mut s = game("fills", vec![rec(b"QUST", 0x810, "Quest", f)]);
        for (row, names) in FILL.iter().enumerate() {
            let mut view = FormView::default();
            view.rows.insert(ALIASES.name, row);
            let find = names.len() as u16 - 1;
            // From Event and Near Alias are inside of finding a match.
            let marks: &[&[u16]] = if row == 1 { &[&[]] } else { &[&[0, 0], &[0, 1]] };
            let ways = (0..find).map(|k| vec![k]).chain(marks.iter().map(|m| [&[find], *m].concat())).chain([vec![]]);
            for way in ways {
                let mut form = s.open_form(GlobalId(0x810)).unwrap();
                let at = alias_at(&form, &view).unwrap();
                assert_eq!(usize::from(is_location(&at)), row);
                refill(&mut form, &mut view, &at, Some(&way[..]).filter(|w| !w.is_empty()));
                assert!(view.error.is_none(), "{row} {way:?}: {:?}", view.error);
                s.apply(&form).unwrap();
                let form = s.open_form(GlobalId(0x810)).unwrap();
                let at = alias_at(&form, &view).unwrap();
                assert_eq!(fill_of(&form, &at), way.first().copied().unwrap_or(find), "{row} {way:?}");
                let fill = inside(&form, &at, "Fill Type").unwrap();
                assert_eq!(has(&form, &fill), !way.is_empty());
                assert!(way.is_empty() || has(&form, &[&fill[..], &way].concat()), "{row} {way:?}");
                let kinds: std::collections::BTreeSet<u16> = form.value.items.iter().filter_map(|it| it.path()).filter(|p| p.starts_with(&fill)).map(|p| p[fill.len()]).collect();
                assert_eq!(kinds.len(), usize::from(!way.is_empty()));
                assert_eq!(form.bytes_at(&inside(&form, &at, "Flags").unwrap()), Some(id(2)));
                assert_eq!(form.value.element_count(&form.list("Aliases").unwrap()), 2);

                // Nothing is chosen yet, so the CK would write nothing.
                let mut bare = form.clone();
                settle_fills(&mut bare);
                assert!(!has(&bare, &fill), "{row} {way:?}");
                // Alias 0 is an alias, form 0 is none.
                let mut form = form;
                // The window writes the second part when it is chosen; not every way has one.
                let second = [&fill[..], &way, &[1]].concat();
                if !way.is_empty() && !has(&form, &second) {
                    let _ = form.value.add(&openck_model::Addable::Member(second));
                }
                let subs: Vec<Path> = form.value.items.iter().filter_map(|it| it.path()).filter(|p| p.starts_with(&fill)).map(|p| p.to_vec()).collect();
                for p in &subs {
                    let mut b = form.bytes_at(p).unwrap();
                    let x = if b[..2] == [0xFF; 2] { 0 } else { 1 };
                    b[..2].copy_from_slice(&[x, 0]);
                    form.set_bytes_at(p, &b).unwrap();
                }
                let whole = form.value.items.clone();
                settle_fills(&mut form);
                assert_eq!(form.value.items, whole, "{row} {way:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&s.game);
    }
}
