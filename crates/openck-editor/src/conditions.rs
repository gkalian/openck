//! The table of conditions of a form and its two dialogs, Condition Item (363) and Select Function Parameters (300)
//! of the CK (docs/ck/form-windows.md#условия).

use eframe::egui::{self, Align, Color32, DragValue, Rect, Sense, Ui, pos2, vec2};
use openck_defs::CONDITION_PARAM_TYPES;
use openck_esp::Sig;
use openck_model::Path;
use openck_plugins::GlobalId;
use openck_session::conditions::{
    Comparison, Condition, Op, ParamKind, enum_name_raw, event_data, flag, reference_types, run_on, run_on_name, vats_param,
};
use openck_session::{EventMember, Form, MemberKind, Session, event_members};

use crate::batch::combo_at;
use crate::forms::{FormView, NONE, choose, typed};
use crate::i18n::tl;
use crate::layout::{Board, UNIT, button, tick};
use crate::list_box::{self, Can, Cell, Col};
use crate::look::dialog_of;
use crate::ref_pick::{self, Kind, Want};

const OPS: [Op; 6] = [Op::Eq, Op::Ne, Op::Gt, Op::Ge, Op::Lt, Op::Le];
/// The dialog of a condition.
pub const ITEM: &str = "Condition Item";
pub const PARAMETERS: &str = "Select Function Parameters";
/// The player reference: Run On has a line for it.
const PLAYER: u32 = 0x14;
/// GetIsID: what New begins with.
const FIRST: u16 = 72;

/// GetEventData: two numbers share its first parameter, the function and the member of the event.
const EVENT: u16 = 576;
const EVENT_FUNCTIONS: [&str; 5] = ["GetIsID", "IsInList", "GetValue", "HasKeyword", "GetItemValue"];
const VATS: u16 = 407;
/// GetVMQuestVariable and GetVMScriptVariable.
const VARIABLES: [u16; 2] = [629, 630];

/// The names of the types of parameters.
#[rustfmt::skip]
const LABELS: [(&str, &str); 38] = [
    ("ptReference", "TESObjectREFR"), ("ptInventoryObject", "ObjectID"), ("ptString", "Variable Name"), ("ptQuestStage", "Stage"),
    ("ptBaseObject", "ObjectID"), ("ptCrimeType", "Crime Type (optional)"), ("ptWeather", "Weather ID"), ("ptAlias", "QuestAlias"),
    ("ptEffectItem", "Magic Item"), ("ptAssociationType", "AssociationType"), ("ptOwner", "Owner(optional)"),
    ("ptWorldspace", "WorldSpace"), ("ptMiscStat", "Miscellaneous Stat"), ("ptPackdata", "PackageData (Location)"),
    ("ptFactionNull", "Faction (Optional)"), ("ptVATSValueFunction", "VATS Value"), ("ptVATSValueParam", "Data (Optional)"),
    ("ptVoiceType", "VoiceType"), ("ptEncounterZone", "EncounterZone"), ("ptEquipType", "EquipType"), ("ptKnowable", "Knowable Form"),
    ("ptCriticalStage", "CriticalStage"), ("ptLocationRefType", "RefType"), ("ptFurnitureAnim", "Furniture Anim Type"),
    ("ptFurnitureEntry", "Furniture Entry Type"), ("ptPlayerAction", "Skill Action"), ("ptInteger", "Integer"), ("ptActorValue", "Actor Value"),
    ("ptActorBase", "Actor Base"), ("ptMagicEffect", "Magic Effect"), ("ptFormType", "Form Type"), ("ptFormList", "Form List"),
    ("ptIdleForm", "Idle Form"), ("ptCastingSource", "Casting Source"), ("ptWardState", "Ward State"), ("ptEvent", "Event Function"),
    ("ptEventData", "Event Member"), ("ptScene", "Scene"),
];

/// Those a function calls its own way: the function, the parameter, the name.
#[rustfmt::skip]
const OWN_LABELS: [(u16, usize, &str); 24] = [
    (1, 0, "ObjectReferenceID"), (27, 0, "ObjectReferenceID"), (32, 0, "ObjectReferenceID"), (53, 0, "ObjectReferenceID"),
    (99, 0, "ObjectReferenceID"), (136, 0, "ObjectReferenceID"), (162, 0, "ObjectReferenceID"), (230, 1, "ObjectReferenceID"),
    (264, 0, "Spell Item"), (381, 0, "Note"), (403, 0, "Actor"), (414, 0, "ObjectReferenceID"), (447, 0, "String"),
    (497, 0, "Faction (Optional)"), (584, 0, "ObjectReferenceID"), (595, 0, "Spell Item"), (611, 0, "PackageData (Possibly Null)"),
    (612, 0, "PackageData (Numeric)"), (629, 1, "VM Variable Name"), (630, 0, "ObjectReferenceID"), (630, 1, "VM Variable Name"),
    (639, 0, "ObjectReferenceID"), (675, 0, "String"), (EVENT, 2, "Data (Optional)"),
];

const COLS: [Col; 6] = [
    Col { title: "Target", share: 0.07, center: false },
    Col { title: "Function Name", share: 0.30, center: false },
    Col { title: "Function Info", share: 0.25, center: false },
    Col { title: "Comp", share: 0.10, center: false },
    Col { title: "Value ", share: 0.15, center: false },
    Col { title: "", share: 0.10, center: false },
];

/// The menu of the table; `true` needs a row.
const MENU: [(&str, bool); 7] = [
    ("New", false),
    ("Duplicate", true),
    ("Delete", true),
    ("", false),
    ("Copy Condition", true),
    ("Copy All Conditions", false),
    ("Paste Conditions", false),
];

/// Functions that say what the subject is: the CK writes them in purple.
const IDENTITY: [u16; 15] = [64, 68, 69, 70, 71, 72, 136, 254, 365, 372, 425, 426, 437, 503, 566];

/// The dialog of one condition.
struct Item {
    /// Its list.
    at: Path,
    /// `None`: a new one.
    row: Option<usize>,
    c: Condition,
    /// The same while Select Function Parameters is open.
    params: Option<Condition>,
}

#[derive(Default)]
pub struct CondView {
    /// The chosen row of every list by its path.
    rows: std::collections::HashMap<Path, usize>,
    item: Option<Item>,
    /// The aliases of the quest of a response.
    aliases: Option<(GlobalId, Vec<(i64, String)>)>,
    /// The event of the quest or of the node a form belongs to.
    event: Option<(GlobalId, Option<[u8; 4]>)>,
    vars: Vars,
    /// The scene conditions of the form begin with; 0 is none.
    scene: Option<(GlobalId, u32)>,
}

/// The conditional variables of the scripts of a form that were read last.
type Vars = Option<(GlobalId, Vec<String>)>;

/// Names of the numbers a condition may have, for the form it belongs to.
#[derive(Default)]
struct Numbers {
    quest: bool,
    aliases: Vec<(i64, String)>,
    data: Vec<(i64, String)>,
    event: Option<[u8; 4]>,
    /// The stages of the quest that is being edited.
    stages: Option<(GlobalId, Vec<u16>)>,
    /// The scene a function of scenes begins with; 0 is none.
    scene: u32,
}

impl Numbers {
    fn members(&self) -> &'static [EventMember] {
        self.event.map_or(&[], event_members)
    }
}

/// The parameter as it is read, with the one that depends on another.
fn kind(c: &Condition, k: usize) -> ParamKind {
    if c.function == VATS && k == 1 {
        return vats_param(c.params[0]);
    }
    // Some functions take the number of an alias or of a package data always, without the mark.
    match c.function_def().map(|f| CONDITION_PARAM_TYPES[f.params[k] as usize]) {
        Some("ptAlias") => ParamKind::Alias,
        Some("ptPackdata") => ParamKind::PackData,
        _ => c.param_kind(k),
    }
}

fn takes(c: &Condition, what: ParamKind) -> bool {
    (0..2).any(|k| kind(c, k) == what)
}

/// A member of an event as a number of a condition: two letters.
fn code(m: &EventMember) -> u16 {
    u16::from_le_bytes(*m.2)
}

fn event_parts(c: &Condition) -> (u16, u16) {
    (c.params[0] as u16, (c.params[0] >> 16) as u16)
}

fn set_event_parts(c: &mut Condition, function: u16, member: u16) {
    c.params[0] = u32::from(function) | u32::from(member) << 16;
}

/// The forms the data of GetEventData are chosen from; none if the function has no data.
fn event_forms(c: &Condition, n: &Numbers) -> Option<Vec<Sig>> {
    let (function, member) = event_parts(c);
    let what = n.members().iter().find(|m| code(m) == member).map(|m| m.0);
    match (function, what) {
        (0, Some(MemberKind::Location)) => Some(vec![Sig(*b"LCTN")]),
        (0, Some(MemberKind::Keyword)) | (3, _) => Some(vec![Sig(*b"KYWD")]),
        (0, _) => listed(&[]),
        (1, _) => Some(vec![Sig(*b"FLST")]),
        _ => None,
    }
}

fn member_name(n: &Numbers, member: u16) -> String {
    let own = n.members().iter().find(|m| code(m) == member).map(|m| m.1);
    own.or_else(|| enum_name_raw(event_data(), u32::from(member))).map_or_else(|| member.to_string(), str::to_string)
}

/// The three parameters of GetEventData.
fn event_param(s: &Session, c: &Condition, k: usize, n: &Numbers) -> String {
    let (function, member) = event_parts(c);
    match k {
        0 => EVENT_FUNCTIONS.get(function as usize).map_or_else(|| function.to_string(), |x| x.to_string()),
        1 => member_name(n, member),
        _ if c.params[1] == 0 => "NONE".into(),
        _ => form_name(s, c.params[1]),
    }
}

thread_local! {
    /// Copied conditions; FormIDs are global, so they go from form to form.
    static CLIP: std::cell::RefCell<Vec<Condition>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The lists of forms are kept by a name: one for every set of types.
    static LISTS: std::cell::RefCell<std::collections::HashMap<Vec<Sig>, &'static str>> = Default::default();
}

const OBJECTS: [[u8; 4]; 12] =
    [*b"NPC_", *b"ACTI", *b"TACT", *b"CONT", *b"DOOR", *b"FURN", *b"WEAP", *b"ARMO", *b"AMMO", *b"MISC", *b"BOOK", *b"ALCH"];

/// Types whose forms can be listed: references, infos and engine forms are typed in as FormIDs.
fn listed(types: &[[u8; 4]]) -> Option<Vec<Sig>> {
    // GetIsID and the like take any object.
    let types = if types.is_empty() { &OBJECTS } else { types };
    let named = |t: &&[u8; 4]| !matches!(*t, b"NULL" | b"PLYR" | b"INFO" | b"CELL") && !openck_session::is_placed(Sig(**t));
    let v: Vec<Sig> = types.iter().filter(named).map(|t| Sig(*t)).collect();
    (!v.is_empty()).then_some(v)
}

fn list_name(types: &[Sig]) -> &'static str {
    LISTS.with_borrow_mut(|l| {
        if let Some(x) = l.get(types) {
            return *x;
        }
        let all: Vec<String> = types.iter().map(|t| t.to_string()).collect();
        let name: &'static str = Box::leak(format!("condition {}", all.join(" ")).into_boxed_str());
        l.insert(types.to_vec(), name);
        name
    })
}

/// Another function: its parameters are empty but for the ones the CK gives. A few functions have a comparison of their
/// own, with the others it stays as it was.
fn set_function(c: &mut Condition, function: u16, scene: u32) {
    (c.function, c.params, c.strings) = (function, [0; 2], [None, None]);
    let compare = match function {
        1 => Some((Op::Lt, 100.0)),
        107 => Some((Op::Ne, 0.0)),
        62 | 64 | 67..=72 | 91 | 102 | 103 | 106 | 111 | 112 | 247 | 248 | 263 | 310 | 550 | 613 | 614 => Some((Op::Eq, 1.0)),
        _ => None,
    };
    if let Some((op, value)) = compare {
        c.op = op;
        c.set_comparison(Comparison::Float(value));
    }
    match function {
        247 => c.params[0] = 0x29,
        613 => c.params[0] = 1,
        614 => c.params[0] = 0x10000,
        248 | 550 => c.params[0] = scene,
        _ => {}
    }
}

/// The condition New begins with.
pub fn fresh() -> Condition {
    let mut c = Condition::default();
    set_function(&mut c, FIRST, 0);
    c
}

fn named(list: &[(i64, String)], n: i64) -> Option<&str> {
    list.iter().find(|x| x.0 == n).map(|x| &x.1[..])
}

/// The first column: a letter of what the condition is checked on.
fn target(c: &Condition, n: &Numbers) -> String {
    let p3 = i64::from(c.param3.unwrap_or(-1));
    match c.run_on {
        run_on::QUEST_ALIAS if n.quest => format!("A: {}", named(&n.aliases, p3).unwrap_or("(invalid alias)")),
        run_on::REFERENCE if c.reference == PLAYER => "PL".into(),
        x => "STRCLAPE".chars().nth(x as usize).map_or_else(|| x.to_string(), String::from),
    }
}

fn param(s: &Session, c: &Condition, k: usize, n: &Numbers) -> String {
    // It has three of them, two in one number.
    if c.function == EVENT {
        return event_param(s, c, k, n);
    }
    let x = c.params[k];
    let i = i64::from(x as i32);
    match kind(c, k) {
        ParamKind::None => String::new(),
        ParamKind::Raw => x.to_string(),
        ParamKind::Int { signed } => if signed { i.to_string() } else { x.to_string() },
        ParamKind::Float => format!("{:.2}", f32::from_bits(x)),
        ParamKind::String => c.string(k).map(|b| s.encoding.decode(b)).unwrap_or_default(),
        ParamKind::Enum(e) => choice(e, i64::from(x as i32), enum_name_raw(e, x)),
        ParamKind::Alias => named(&n.aliases, i).map_or("INVALID ALIAS".into(), |a| format!("Alias: {a}")),
        ParamKind::PackData => named(&n.data, i).unwrap_or("INVALID").to_string(),
        ParamKind::Form(types) if x == 0 => match types {
            [] => "NONE",
            t if t.contains(b"REFR") || t.contains(b"ACHR") => "[ TARGET ]",
            t if t.contains(b"NULL") => "NONE",
            _ => "INVALID",
        }
        .to_string(),
        ParamKind::Form(_) if x == PLAYER => "Reference: 'PlayerRef'".into(),
        ParamKind::Form(_) => form_name(s, x),
    }
}

/// The name of a value; the CK writes actor values here by the names it has for them itself, not by those of the game.
fn choice(e: &openck_defs::EnumDef, x: i64, name: Option<&str>) -> String {
    let values = e.name_of(6) == Some("One-Handed");
    let own = usize::try_from(x).ok().filter(|_| values).and_then(|i| openck_session::ACTOR_VALUE_KEYS.get(i).copied());
    own.or(name).map_or_else(|| x.to_string(), str::to_string)
}

fn form_name(s: &Session, x: u32) -> String {
    let g = GlobalId(x);
    let kind = match s.sig_of(g) {
        Some(t) if openck_session::is_placed(t) => "Reference".to_string(),
        Some(t) => crate::categories::place(t).map_or_else(|| t.to_string(), |p| p.1.to_string()),
        None => "?".into(),
    };
    let name = s.editor_id(g);
    if s.sig_of(g).is_some_and(openck_session::is_placed) {
        let of = s.stands(g).map_or(String::new(), |(base, cell)| format!(" ({base} — {cell})"));
        return if name.is_empty() { format!("{kind}: ({x:08X}){of}") } else { format!("{kind}: '{name}'{of}") };
    }
    if name.is_empty() { format!("{kind}: ({x:08X})") } else { format!("{kind}: '{name}'") }
}

fn count(c: &Condition) -> usize {
    if c.function == EVENT {
        return 3;
    }
    (0..2).rev().find(|k| kind(c, *k) != ParamKind::None).map_or(0, |k| k + 1)
}

fn params(s: &Session, c: &Condition, n: &Numbers) -> String {
    match count(c) {
        0 => "NONE".into(),
        x => (0..x).map(|k| param(s, c, k, n)).collect::<Vec<_>>().join(", "),
    }
}

fn value(s: &Session, c: &Condition) -> String {
    match c.comparison() {
        Comparison::Float(x) => format!("{x:.2}"),
        Comparison::Global(0) => "Global: NONE".into(),
        Comparison::Global(g) => format!("Global: '{}' ({g:08X})", s.editor_id(GlobalId(g))),
    }
}

/// The line of Run On; the kinds with something to choose say what is chosen.
fn runs_on(s: &Session, c: &Condition, k: u32, n: &Numbers) -> String {
    let p3 = i64::from(c.param3.unwrap_or(-1));
    let plain = || if k == 8 { "Player" } else { run_on_name(k).unwrap_or("?") }.to_string();
    match k {
        run_on::REFERENCE if c.reference != 0 && c.reference != PLAYER => {
            let g = GlobalId(c.reference);
            let of = s.stands(g).map_or(String::new(), |(base, cell)| format!(" ({base} — {cell})"));
            format!("Ref {}{of}", s.describe(g))
        }
        run_on::QUEST_ALIAS => named(&n.aliases, p3).map_or_else(plain, |a| format!("Quest Alias: {a}")),
        run_on::PACKAGE_DATA => named(&n.data, p3).map_or_else(plain, |a| format!("Package Data: {a}")),
        run_on::EVENT_DATA if p3 != -1 => format!("Event Data: {}", member_name(n, p3 as u16)),
        _ => plain(),
    }
}

/// What a parameter is, as the CK calls it; the types without a name of their own: `ptMagicEffect` is Magic Effect.
fn kind_name(c: &Condition, k: usize) -> String {
    if let Some(x) = OWN_LABELS.iter().find(|x| (x.0, x.1) == (c.function, k)) {
        return x.2.into();
    }
    // The first parameter of GetEventData is two in the dialog.
    let t = c.function_def().map_or("", |f| CONDITION_PARAM_TYPES[f.params[k] as usize]);
    if let Some(x) = LABELS.iter().find(|x| x.0 == t) {
        return x.1.into();
    }
    let mut out = String::new();
    for x in t.trim_start_matches("pt").chars() {
        if x.is_uppercase() && out.chars().last().is_some_and(|p| p.is_lowercase()) {
            out.push(' ');
        }
        out.push(x);
    }
    out
}

/// A list of numbers with names.
fn numbers(ui: &mut Ui, id: &str, cur: i64, list: &[(i64, String)]) -> Option<i64> {
    let shown = named(list, cur).map_or_else(|| if cur < 0 { tl("NONE").to_string() } else { cur.to_string() }, str::to_string);
    let w = ui.available_width();
    ui.add_enabled_ui(!list.is_empty(), |ui| combo_at(ui, id, &shown, list.len(), |i| list[i].1.clone(), w).0.flatten()).inner.map(|i| list[i].0)
}

impl CondView {
    /// The session has changed.
    pub fn stale(&mut self) {
        self.aliases = None;
        self.event = None;
        self.scene = None;
        self.vars = None;
    }

    fn numbers(&mut self, s: &mut Session, form: &Form, view: &mut FormView, list: &[Condition]) -> Numbers {
        let all = || list.iter().chain(self.item.iter().flat_map(|i| std::iter::once(&i.c).chain(&i.params)));
        let packs = all().any(|c| c.run_on == run_on::PACKAGE_DATA || takes(c, ParamKind::PackData));
        let mut aliases = view.aliases.clone();
        if form.sig == Sig(*b"INFO") {
            let known = self.aliases.as_ref().filter(|a| a.0 == form.form).map(|a| a.1.clone());
            aliases = known.unwrap_or_else(|| {
                let quest = s.quest_of_info(form.form).and_then(|q| s.open_form(q).ok());
                let list: Vec<_> = quest.map(|q| s.aliases_of(&q)).unwrap_or_default().into_iter().map(|a| (i64::from(a.id), a.name)).collect();
                self.aliases = Some((form.form, list.clone()));
                list
            });
        }
        let quest = form.sig == Sig(*b"QUST");
        // The quest that is being edited is asked itself, the others once.
        let event = if quest {
            s.event_for(form)
        } else if all().any(|c| c.function == EVENT || c.run_on == run_on::EVENT_DATA) || self.item.is_some() {
            if self.event.is_none_or(|e| e.0 != form.form) {
                self.event = Some((form.form, s.event_for(form)));
            }
            self.event.unwrap().1
        } else {
            None
        };
        let scene = if self.item.is_none() {
            0
        } else if self.scene.is_some_and(|x| x.0 == form.form) {
            self.scene.unwrap().1
        } else {
            let g = s.scene_for(form.sig, form.form).map_or(0, |g| g.0);
            self.scene = Some((form.form, g));
            g
        };
        let stages = quest.then(|| (form.form, crate::quest::stages(form).into_iter().map(|x| x.0 as u16).collect()));
        Numbers { quest, aliases, data: if packs { crate::package::data_names(s, form, view) } else { Vec::new() }, event, stages, scene }
    }

    /// Returns an error of writing.
    pub fn show(&mut self, ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, at: &[u16]) -> Option<String> {
        let Some(mut list) = form.conditions_at(at) else {
            ui.colored_label(ui.visuals().error_fg_color, tl("The conditions do not parse; see All Fields"));
            return None;
        };
        let was = list.clone();
        let whole = if view.exact { ui.max_rect() } else { ui.allocate_exact_size(vec2(ui.available_width().max(300.0), 170.0), Sense::hover()).0 };
        let mut row = match self.rows.get(at) {
            Some(&i) if i != NONE => i.min(list.len().saturating_sub(1)),
            _ => NONE,
        };
        let names = self.numbers(s, form, view, &list);
        // The buttons are under the table, 15 units with 4 before them.
        let foot = 19.0 * UNIT.y;
        let table = Rect::from_min_max(whole.min, pos2(whole.right(), whole.bottom() - foot));
        let id = ui.id().with(("conditions", at));
        let can = Can { delete: true, menu: Some(&MENU), shift: true, fixed: true, ..Can::default() };
        let purple = if ui.visuals().dark_mode { Color32::from_rgb(205, 120, 205) } else { Color32::from_rgb(128, 0, 128) };
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(table));
        let out = list_box::show(&mut inner, id, table.size(), &COLS, list.len(), row, can, &mut |i, k| {
            let c = &list[i];
            let text = match k {
                0 => target(c, &names),
                1 => c.function_name(),
                2 => params(s, c, &names),
                3 => c.op.as_str().to_string(),
                4 => value(s, c),
                _ => if c.is_or() { "OR" } else { "AND" }.to_string(),
            };
            Cell { text, color: IDENTITY.contains(&c.function).then_some(purple), ..Cell::default() }
        });
        row = out.row;
        let b = Board { origin: pos2(whole.left(), table.bottom()) };
        let mut shift = out.shift;
        for (x, name, down) in [(0, "<<", false), (18, ">>", true)] {
            if b.at(ui, (x, 4, 15, 15), true, |ui| button(ui, name).clicked()) {
                shift = Some(down);
            }
        }
        let right = Board { origin: pos2(whole.right() - 33.0 * UNIT.x, table.bottom()) };
        let mut new = right.at(ui, (0, 4, 33, 15), true, |ui| button(ui, tl("New ")).clicked());
        match shift {
            Some(false) if row > 0 && row < list.len() => {
                list.swap(row, row - 1);
                row -= 1;
            }
            Some(true) if row.checked_add(1).is_some_and(|i| i < list.len()) => {
                list.swap(row, row + 1);
                row += 1;
            }
            _ => {}
        }
        let mut delete = out.delete;
        match out.more.map(|k| MENU[k].0).filter(|m| row < list.len() || matches!(*m, "New" | "Copy All Conditions" | "Paste Conditions")) {
            Some("New") => new = true,
            Some("Duplicate") => {
                list.insert(row + 1, list[row].clone());
                row += 1;
            }
            Some("Delete") => delete = Some(row),
            Some("Copy Condition") => CLIP.set(vec![list[row].clone()]),
            Some("Copy All Conditions") => CLIP.set(list.clone()),
            Some("Paste Conditions") => row = paste(&mut list, row, CLIP.with_borrow(Vec::clone)),
            _ => {}
        }
        if let Some(i) = delete.filter(|i| *i < list.len()) {
            list.remove(i);
            row = i.saturating_sub(1);
        }
        // The dialog may be asked for by its name, like the others.
        let deep = view.rows.contains_key(PARAMETERS);
        let asked = view.rows.remove(PARAMETERS).or_else(|| view.rows.remove(ITEM)).filter(|i| *i < list.len());
        if new {
            self.item = Some(Item { at: at.to_vec(), row: None, c: fresh(), params: None });
        } else if let Some(i) = out.open.or(asked) {
            self.item = Some(Item { at: at.to_vec(), row: Some(i), c: list[i].clone(), params: deep.then(|| list[i].clone()) });
        }
        if ui.is_enabled()
            && let Some(mut item) = self.item.take_if(|i| i.at == at)
        {
            let exact = std::mem::replace(&mut view.exact, true);
            match self.dialog(ui.ctx(), s, view, &mut item, &names) {
                None => self.item = Some(item),
                Some(false) => {}
                Some(true) => match item.row.filter(|r| *r < list.len()) {
                    Some(r) => list[r] = item.c,
                    None => row = paste(&mut list, row, vec![item.c]),
                },
            }
            view.exact = exact;
        }
        self.rows.insert(at.to_vec(), row);
        if list == was {
            return None;
        }
        form.set_conditions_at(at, &list).err().map(|e| e.to_string())
    }

    /// Condition Item: `Some(true)` is OK, `Some(false)` is Cancel.
    fn dialog(&mut self, ctx: &egui::Context, s: &mut Session, view: &mut FormView, item: &mut Item, n: &Numbers) -> Option<bool> {
        let mut end = None;
        let shut = dialog_of(ctx, "condition item", tl(ITEM), Some(vec2(519.0, 55.0) * UNIT), |ui| {
            let b = Board { origin: ui.max_rect().min };
            let c = &mut item.c;
            b.text(ui, (4, 6, 108, 8), tl("Condition Function"), Align::Min);
            b.text(ui, (123, 6, 39, 8), tl("Parameters"), Align::Min);
            b.text(ui, (305, 6, 37, 8), tl("Comparison"), Align::Min);
            b.text(ui, (359, 6, 63, 8), tl("Value "), Align::Min);
            b.text(ui, (430, 24, 10, 8), "OR", Align::Min);
            b.text(ui, (14, 38, 29, 11), tl("Run on"), Align::Min);
            // One or the other.
            for (place, own, other, label) in [
                ((166, 6, 54, 8), flag::ALIASES, flag::PACKDATA, "(Use Aliases)"),
                ((222, 6, 74, 8), flag::PACKDATA, flag::ALIASES, "(Use Pack data)"),
            ] {
                let was = c.clone();
                let mut on = c.has(own);
                if b.at(ui, place, true, |ui| tick(ui, &mut on, label)) {
                    c.set(own, on);
                    c.set(other, false);
                    // A number of an alias is not a form.
                    for k in 0..2 {
                        if c.param_kind(k) != was.param_kind(k) {
                            c.params[k] = 0;
                        }
                    }
                }
            }
            let all = openck_defs::CONDITION_FUNCTIONS;
            let pick = b.at(ui, (12, 17, 108, 13), true, |ui| {
                let w = ui.available_width();
                combo_at(ui, "function", &c.function_name(), all.len(), |i| all[i].name.to_string(), w).0.flatten()
            });
            if let Some(i) = pick.filter(|i| all[*i].index != c.function) {
                set_function(c, all[i].index, n.scene);
                // As in the CK, the first member of the list is chosen.
                if c.function == EVENT {
                    set_event_parts(c, 0, n.members().iter().find(|m| m.0 != MemberKind::Ref).map_or(0, code));
                }
            }
            let text = params(s, c, n);
            if b.at(ui, (123, 17, 166, 13), count(c) > 0, |ui| button(ui, &text).clicked()) {
                item.params = Some(c.clone());
            }
            let pick = b.at(ui, (300, 17, 47, 13), true, |ui| {
                let w = ui.available_width();
                combo_at(ui, "comparison", c.op.as_str(), OPS.len(), |i| OPS[i].as_str().to_string(), w).0.flatten()
            });
            if let Some(i) = pick {
                c.op = OPS[i];
            }
            match c.comparison() {
                Comparison::Float(mut x) => {
                    if b.at(ui, (359, 17, 63, 12), true, |ui| ui.add_sized(ui.available_size(), DragValue::new(&mut x).speed(0.1).max_decimals(4)).changed()) {
                        c.set_comparison(Comparison::Float(x));
                    }
                }
                Comparison::Global(x) => {
                    let cur = Some(GlobalId(x)).filter(|g| g.0 != 0);
                    if let Some(g) = b.at(ui, (359, 17, 95, 13), true, |ui| choose(ui, s, view, "GLOB", &[Sig(*b"GLOB")], cur)) {
                        c.set_comparison(Comparison::Global(g.map_or(0, |g| g.0)));
                    }
                }
            }
            let mut on = c.is_or();
            if b.at(ui, (442, 23, 11, 11), true, |ui| tick(ui, &mut on, "")) {
                c.set(flag::OR, on);
            }
            let mut on = c.has(flag::SWAP);
            if b.at(ui, (295, 33, 70, 17), true, |ui| tick(ui, &mut on, "Swap Subject and Target")) {
                c.set(flag::SWAP, on);
            }
            let mut on = c.has(flag::GLOBAL);
            if b.at(ui, (367, 33, 80, 11), true, |ui| tick(ui, &mut on, "Use Global")) {
                c.set_comparison(if on { Comparison::Global(0) } else { Comparison::Float(0.0) });
            }
            run(ui, b, s, view, c, n);
            for (y, name, ok) in [(7, "OK", true), (31, "Cancel", false)] {
                if b.at(ui, (460, y, 50, 14), true, |ui| button(ui, tl(name)).clicked()) {
                    end = Some(ok);
                }
            }
        });
        if let Some(mut p) = item.params.take() {
            match parameters(ctx, s, view, &mut p, n, &mut self.vars) {
                None => item.params = Some(p),
                Some(true) => item.c = p,
                Some(false) => {}
            }
            return None;
        }
        end.or(shut.then_some(false))
    }
}

/// Put them after the row; the row of the last one.
fn paste(list: &mut Vec<Condition>, row: usize, new: Vec<Condition>) -> usize {
    if new.is_empty() {
        return row;
    }
    let (at, n) = (row.saturating_add(1).min(list.len()), new.len());
    list.splice(at..at, new);
    at + n - 1
}

/// Run On and what is chosen for it.
fn run(ui: &mut Ui, b: Board, s: &mut Session, view: &mut FormView, c: &mut Condition, n: &Numbers) {
    let cur = if c.run_on == run_on::REFERENCE && c.reference == PLAYER { 8 } else { c.run_on };
    let pick = b.at(ui, (45, 36, 191, 13), true, |ui| {
        let w = ui.available_width();
        combo_at(ui, "run on", &runs_on(s, c, cur, n), 9, |k| runs_on(s, c, k as u32, n), w).0.flatten()
    });
    match pick.map(|k| k as u32).filter(|k| *k != cur) {
        Some(8) => (c.run_on, c.reference) = (run_on::REFERENCE, PLAYER),
        Some(k) => (c.run_on, c.reference, c.param3) = (k, 0, Some(-1)),
        None => {}
    }
    let place = (241, 36, 50, 13);
    let p3 = i64::from(c.param3.unwrap_or(-1));
    let mut number = |ui: &mut Ui, list: &[(i64, String)]| {
        if let Some(x) = b.at(ui, place, true, |ui| numbers(ui, "run on number", p3, list)) {
            c.param3 = Some(x as i32);
        }
    };
    match c.run_on {
        run_on::QUEST_ALIAS => number(ui, &n.aliases),
        run_on::PACKAGE_DATA => number(ui, &n.data),
        run_on::EVENT_DATA => number(ui, &events(n)),
        run_on::REFERENCE if c.reference != PLAYER => {
            let types: Vec<Sig> = reference_types().iter().map(|t| Sig(*t)).collect();
            let cur = Some(GlobalId(c.reference)).filter(|g| g.0 != 0);
            if let Some(g) = b.at(ui, place, true, |ui| ref_pick::button(ui, s, view, "condition reference", &Want::new(Kind::Any, &types), cur, Some("Select"))) {
                c.reference = g.map_or(0, |g| g.0);
            }
        }
        _ => _ = b.at(ui, (241, 36, 47, 13), false, |ui| button(ui, tl("Select"))),
    }
}

/// What a condition can be checked on: the references of the event; of an unknown event, all there are.
fn events(n: &Numbers) -> Vec<(i64, String)> {
    if n.event.is_some() {
        let refs = n.members().iter().filter(|m| m.0 == MemberKind::Ref);
        return std::iter::once((-1, tl("NONE").to_string())).chain(refs.map(|m| (i64::from(code(m)), m.1.to_string()))).collect();
    }
    event_data().names.iter().map(|x| (i64::from(x.0 as i32), x.1.to_string())).collect()
}

/// Select Function Parameters; only GetEventData has three.
fn parameters(ctx: &egui::Context, s: &mut Session, view: &mut FormView, c: &mut Condition, n: &Numbers, vars: &mut Vars) -> Option<bool> {
    let mut end = None;
    let shut = dialog_of(ctx, "condition parameters", tl(PARAMETERS), Some(vec2(256.0, 202.0) * UNIT), |ui| {
        let b = Board { origin: ui.max_rect().min };
        for (k, y, name) in [(0, 7, "Parameter 1"), (1, 67, "Parameter 2"), (2, 125, "Parameter 3")] {
            b.frame(ui, (7, y, 242, 54), name);
            if k >= count(c) || c.function != EVENT && kind(c, k) == ParamKind::None {
                b.at(ui, (68, y + 34, 172, 13), false, |ui| crate::layout::button_like(ui, ""));
                continue;
            }
            b.text(ui, (14, y + 15, 53, 8), &kind_name(c, k), Align::Min);
            b.text(ui, (68, y + 14, 172, 11), &param(s, c, k, n), Align::Min);
            b.at(ui, (68, y + 34, 172, 13), true, |ui| edit(ui, s, view, c, k, n, vars));
        }
        for (x, name, ok) in [(55, "OK", true), (146, "Cancel", false)] {
            if b.at(ui, (x, 183, 50, 14), true, |ui| button(ui, tl(name)).clicked()) {
                end = Some(ok);
            }
        }
    });
    end.or(shut.then_some(false))
}

fn edit_event(ui: &mut Ui, s: &mut Session, view: &mut FormView, c: &mut Condition, k: usize, n: &Numbers) {
    let w = ui.available_width();
    let (function, member) = event_parts(c);
    let shown = event_param(s, c, k, n);
    match k {
        0 => {
            if let Some(i) = combo_at(ui, "event function", &shown, EVENT_FUNCTIONS.len(), |i| EVENT_FUNCTIONS[i].to_string(), w).0.flatten() {
                set_event_parts(c, i as u16, member);
                c.params[1] = 0;
            }
        }
        1 => {
            // The references of the event are for Run On.
            let list: Vec<_> = n.members().iter().filter(|m| m.0 != MemberKind::Ref).collect();
            let pick = ui.add_enabled_ui(!list.is_empty(), |ui| combo_at(ui, "event member", &shown, list.len(), |i| list[i].1.to_string(), w).0.flatten());
            if let Some(i) = pick.inner {
                set_event_parts(c, function, code(list[i]));
                c.params[1] = 0;
            }
        }
        _ => match event_forms(c, n) {
            Some(t) => {
                let cur = Some(GlobalId(c.params[1])).filter(|g| g.0 != 0);
                if let Some(g) = choose(ui, s, view, list_name(&t), &t, cur) {
                    c.params[1] = g.map_or(0, |g| g.0);
                }
            }
            None => _ = ui.add_enabled_ui(false, |ui| crate::layout::button_like(ui, "")),
        },
    }
}

/// The stages of the quest in the first parameter.
fn stages(s: &Session, c: &Condition, n: &Numbers) -> Vec<(i64, String)> {
    let quest = GlobalId(c.params[0]);
    let own = n.stages.as_ref().filter(|x| x.0 == quest).map(|x| x.1.clone());
    own.unwrap_or_else(|| s.stages_of(quest)).into_iter().map(|x| (i64::from(x), x.to_string())).collect()
}

fn edit(ui: &mut Ui, s: &mut Session, view: &mut FormView, c: &mut Condition, k: usize, n: &Numbers, vars: &mut Vars) {
    if c.function == EVENT {
        return edit_event(ui, s, view, c, k, n);
    }
    let size = ui.available_size();
    let typ = c.function_def().map_or("", |f| CONDITION_PARAM_TYPES[f.params[k] as usize]);
    if typ == "ptQuestStage" {
        let list = stages(s, c, n);
        if let Some(v) = numbers(ui, "stage", i64::from(c.params[k]), &list) {
            c.params[k] = v as u32;
        }
        return;
    }
    if k == 1 && VARIABLES.contains(&c.function) && !c.has(flag::ALIASES) {
        let of = GlobalId(c.params[0]);
        if vars.as_ref().is_none_or(|v| v.0 != of) {
            *vars = Some((of, s.conditional_variables(of)));
        }
        let list = &vars.as_ref().unwrap().1;
        // Without compiled scripts there is no list, and the name is typed.
        if !list.is_empty() {
            let shown = c.string(k).map(|b| s.encoding.decode(b)).filter(|x| !x.is_empty()).unwrap_or_else(|| tl("NONE").into());
            if let Some(i) = combo_at(ui, "variable", &shown, list.len(), |i| list[i].clone(), size.x).0.flatten()
                && let Ok(mut b) = s.encoding.encode(&list[i])
            {
                b.push(0);
                c.strings[k] = Some(b);
            }
            return;
        }
    }
    let was = c.params[0];
    let kind = kind(c, k);
    let x = &mut c.params[k];
    match kind {
        ParamKind::None => {}
        ParamKind::Float => {
            let mut v = f32::from_bits(*x);
            if ui.add_sized(size, DragValue::new(&mut v).speed(0.1)).changed() {
                *x = v.to_bits();
            }
        }
        ParamKind::Raw | ParamKind::Int { signed: false } => _ = ui.add_sized(size, DragValue::new(x)),
        ParamKind::Int { signed: true } => {
            let mut v = *x as i32;
            if ui.add_sized(size, DragValue::new(&mut v)).changed() {
                *x = v as u32;
            }
        }
        ParamKind::Alias | ParamKind::PackData => {
            let list = if kind == ParamKind::Alias { &n.aliases } else { &n.data };
            if let Some(v) = numbers(ui, "number", i64::from(*x as i32), list) {
                *x = v as u32;
            }
        }
        ParamKind::Enum(e) => {
            let shown = choice(e, i64::from(*x as i32), enum_name_raw(e, *x));
            if let Some(i) = combo_at(ui, "enum", &shown, e.names.len(), |i| choice(e, e.names[i].0, Some(e.names[i].1)), size.x).0.flatten() {
                *x = e.names[i].0 as i32 as u32;
            }
        }
        ParamKind::Form(types) => {
            let cur = Some(GlobalId(*x)).filter(|g| g.0 != 0);
            let pick = match listed(types) {
                Some(t) => choose(ui, s, view, list_name(&t), &t, cur),
                None => {
                    let t: Vec<Sig> = types.iter().map(|t| Sig(*t)).collect();
                    let id = if k == 0 { "condition parameter 1" } else { "condition parameter 2" };
                    if ref_pick::only_refs(&t) {
                        ref_pick::button(ui, s, view, id, &Want::new(Kind::Parameter, &t), cur, None)
                    } else {
                        typed(ui, s, view, id, &t, cur)
                    }
                }
            };
            if let Some(g) = pick {
                *x = g.map_or(0, |g| g.0);
            }
        }
        ParamKind::String => {
            let mut t = c.string(k).map(|b| s.encoding.decode(b)).unwrap_or_default();
            if ui.add_sized(size, egui::TextEdit::singleline(&mut t)).changed()
                && let Ok(mut b) = s.encoding.encode(&t)
            {
                b.push(0);
                c.strings[k] = Some(b);
            }
        }
    }
    // The second parameter was chosen for the first one.
    if k == 0 && c.params[0] != was {
        if c.function_def().is_some_and(|f| CONDITION_PARAM_TYPES[f.params[1] as usize] == "ptQuestStage") {
            c.params[1] = stages(s, c, n).first().map_or(0, |x| x.0 as u32);
        } else if c.function == VATS {
            c.params[1] = 0;
        } else if VARIABLES.contains(&c.function) {
            c.strings[1] = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    fn open() -> Option<Session> {
        let game = openck_testdata::data_dir()?.parent().unwrap().to_path_buf();
        Some(Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-conditions-test.esp".into()) }).unwrap())
    }

    /// The conditions of the game have their names in the table.
    #[test]
    fn texts_of_the_game() {
        let Some(mut s) = open() else { return };
        let (mut n, mut aliases, mut lost) = (0, 0, 0);
        for (sig, step) in [(b"QUST", 9), (b"PACK", 25), (b"INFO", 41), (b"IDLE", 40)] {
            // Responses are not in the lists of forms.
            let mut all = s.forms_of(Sig(*sig));
            if sig == b"INFO" {
                s.set.plugins[0].plugin.visit(|_, r| {
                    if r.sig() == Sig(*b"INFO") {
                        all.push(s.set.to_global(0, r.form_id()));
                    }
                });
            }
            for g in all.into_iter().step_by(step) {
                let form = s.open_form(g).unwrap();
                let mut view = FormView::default();
                if sig == b"QUST" {
                    view.aliases = s.aliases_of(&form).into_iter().map(|a| (i64::from(a.id), a.name)).collect();
                }
                let mut own = CondView::default();
                let Some(at) = form.list("Conditions").or_else(|| crate::layout::member(&form, "Quest Dialogue Conditions")) else { continue };
                let Some(list) = form.conditions_at(&at) else { continue };
                // The quest of a response is looked for in the whole file.
                let by_alias = |c: &Condition| takes(c, ParamKind::Alias) || c.run_on == run_on::QUEST_ALIAS;
                let need = sig != b"INFO" || list.iter().any(by_alias);
                if need && sig == b"INFO" && aliases >= 40 {
                    continue;
                }
                let names = if need { own.numbers(&mut s, &form, &mut view, &list) } else { Numbers::default() };
                for c in &list {
                    let row = format!("{} | {} | {}", target(c, &names), params(&s, c, &names), value(&s, c));
                    assert!(!row.contains('?') && !row.is_empty(), "{} {row}", s.describe(g));
                    n += 1;
                    if sig == b"INFO" && by_alias(c) {
                        aliases += usize::from(!names.aliases.is_empty());
                    }
                    if row.contains("INVALID") {
                        lost += 1;
                        if lost < 40 { println!("{} {} {row}", s.describe(g), c.function_name()); }
                    }
                }
            }
        }
        println!("{n} conditions, {aliases} with aliases, {lost} invalid");
        assert!(n > 300 && aliases > 0 && lost * 20 < n, "{n} {aliases} {lost}");
    }

    /// What the conditions of the game have is in the lists the parameters are chosen from.
    #[test]
    fn parameters_are_in_their_lists() {
        let Some(mut s) = open() else { return };
        let mut seen = std::collections::HashMap::<GlobalId, Vec<String>>::new();
        // Stages, variables, members of events: all and those not found.
        let mut n = [[0; 2]; 3];
        let mut lost = Vec::new();
        let mut all: Vec<GlobalId> = [b"QUST", b"SMQN", b"SMBN", b"PACK", b"SCEN"].iter().flat_map(|t| s.forms_of(Sig(**t))).collect();
        s.set.plugins[0].plugin.visit(|_, r| {
            if r.sig() == Sig(*b"INFO") && r.form_id().0 % 7 == 0 {
                all.push(s.set.to_global(0, r.form_id()));
            }
        });
        for g in all {
            let Some((p, r)) = s.set.winner(g) else { continue };
            let Ok(fields) = r.fields() else { continue };
            for f in fields.iter().filter(|f| f.sig == Sig(*b"CTDA") && f.data.len() >= 20) {
                let function = u16::from_le_bytes([f.data[8], f.data[9]]);
                let at = |i: usize| u32::from_le_bytes(f.data[i..i + 4].try_into().unwrap());
                if function == 59 {
                    let q = s.set.to_global(p, openck_esp::FormId(at(12)));
                    n[0][0] += 1;
                    n[0][1] += usize::from(!s.stages_of(q).contains(&(at(16) as u16)));
                } else if function == EVENT {
                    let form = s.open_form(g).unwrap();
                    let known = s.event_for(&form).map_or(&[][..], event_members);
                    n[2][0] += 1;
                    let code = (at(12) >> 16) as u16;
                    if !known.iter().any(|m| super::code(m) == code) {
                        n[2][1] += 1;
                        lost.push(format!("{} member {code:04X}", s.describe(g)));
                    }
                }
            }
            for (i, f) in fields.iter().enumerate().filter(|(_, f)| f.sig == Sig(*b"CIS2")) {
                let Some(c) = fields[..i].iter().rev().find(|x| x.sig == Sig(*b"CTDA")) else { continue };
                let q = s.set.to_global(p, openck_esp::FormId(u32::from_le_bytes(c.data[12..16].try_into().unwrap())));
                if u16::from_le_bytes([c.data[8], c.data[9]]) != 629 {
                    continue;
                }
                let name = s.encoding.decode(f.data.strip_suffix(&[0]).unwrap_or(&f.data));
                let list = seen.entry(q).or_insert_with(|| s.conditional_variables(q));
                n[1][0] += 1;
                if !list.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                    n[1][1] += 1;
                    lost.push(format!("{} {name} of {}", s.describe(g), s.describe(q)));
                }
            }
        }
        lost.truncate(12);
        println!("{n:?} {lost:#?}");
        assert!(n[0][0] > 100 && n[1][0] > 100 && n[2][0] > 5, "{n:?}");
        assert!(n.iter().all(|x| x[1] * 20 <= x[0]), "{n:?}");
    }

    #[test]
    fn a_row_as_in_the_ck() {
        let Some(s) = open() else { return };
        let n = Numbers { quest: true, aliases: vec![(3, "Guard".into())], ..Numbers::default() };
        let mut c = fresh();
        assert_eq!((c.function_name(), c.op, value(&s, &c)), ("GetIsID".into(), Op::Eq, "1.00".into()));
        c.params[0] = 7;
        assert_eq!(params(&s, &c, &n), "Actor: 'Player'");
        assert_eq!(target(&c, &n), "S");
        (c.run_on, c.param3) = (run_on::QUEST_ALIAS, Some(3));
        assert_eq!((target(&c, &n), runs_on(&s, &c, 5, &n)), ("A: Guard".into(), "Quest Alias: Guard".into()));
        assert_eq!(target(&c, &Numbers::default()), "A");
        (c.run_on, c.reference) = (run_on::REFERENCE, PLAYER);
        assert_eq!(target(&c, &n), "PL");
        set_function(&mut c, 1, 0);
        assert_eq!((c.function_name(), c.op, value(&s, &c), params(&s, &c, &n)), ("GetDistance".into(), Op::Lt, "100.00".into(), "[ TARGET ]".into()));
        c.set(flag::ALIASES, true);
        c.params[0] = 3;
        assert_eq!(params(&s, &c, &n), "Alias: Guard");
        assert_eq!(kind_name(&c, 0), "ObjectReferenceID");
        // GetInCurrentLocAlias takes an alias without the mark.
        let mut named = fresh();
        set_function(&mut named, 360, 0);
        named.params[0] = 3;
        assert_eq!((named.function_name(), params(&s, &named, &n)), ("GetInCurrentLocAlias".into(), "Alias: Guard".into()));
        let mut list = vec![fresh(), c.clone()];
        assert_eq!((paste(&mut list, 0, vec![c.clone(), c.clone()]), list.len()), (2, 4));
        assert_eq!((paste(&mut Vec::new(), 0, vec![c]), paste(&mut list, 1, vec![])), (0, 1));
    }

    #[test]
    fn the_scene_of_an_owner() {
        use crate::made_game::{folder, game, rec};
        let id = |x: u32| x.to_le_bytes().to_vec();
        let records = vec![
            rec(b"QUST", 0x801, "Q", vec![]),
            rec(b"QUST", 0x802, "Lonely", vec![]),
            rec(b"DIAL", 0x803, "T", vec![(b"QNAM", id(0x801))]),
            rec(b"SCEN", 0x804, "Second", vec![(b"PNAM", id(0x801))]),
            rec(b"SCEN", 0x805, "First", vec![(b"PNAM", id(0x801))]),
        ];
        let mut s = game("scene-owner", records);
        let mut of = |g: u32| {
            let g = GlobalId(g);
            let sig = s.open_form(g).unwrap().sig;
            s.scene_for(sig, g).map(|g| s.editor_id(g))
        };
        assert_eq!([of(0x805), of(0x801), of(0x803), of(0x802)], [Some("First".into()), Some("Second".into()), Some("Second".into()), None]);
        std::fs::remove_dir_all(folder("scene-owner")).ok();
    }

    #[test]
    fn what_a_function_begins_with() {
        let mut c = Condition::default();
        let mut of = |f: u16| {
            c.params = [9; 2];
            set_function(&mut c, f, 0x800);
            (c.op, c.comparison(), c.params)
        };
        let one = Comparison::Float(1.0);
        assert_eq!(of(72), (Op::Eq, one, [0; 2]));
        assert_eq!(of(107), (Op::Ne, Comparison::Float(0.0), [0; 2]));
        // GetActorValue has none of its own: what was there stays.
        assert_eq!(of(14), (Op::Ne, Comparison::Float(0.0), [0; 2]));
        assert_eq!(of(1), (Op::Lt, Comparison::Float(100.0), [0; 2]));
        assert_eq!(of(14), (Op::Lt, Comparison::Float(100.0), [0; 2]));
        // IsScenePlaying and IsSceneActionComplete begin with the scene of the owner.
        assert_eq!([of(248), of(550)], [(Op::Eq, one, [0x800, 0]); 2]);
        assert_eq!([of(263).2, of(310).2, of(247).2, of(614).2], [[0; 2], [0; 2], [0x29, 0], [0x10000, 0]]);
    }

    /// New, a function, OK with the mouse and the keys: the condition is in the form.
    #[test]
    fn a_condition_is_made() {
        let Some(mut s) = open() else { return };
        let g = s.forms_of(Sig(*b"IDLE"))[0];
        let mut form = s.open_form(g).unwrap();
        form.editable = true;
        form.set_conditions(&[]).unwrap();
        let at = form.list("Conditions").unwrap();
        let mut view = FormView::default();
        let ctx = egui::Context::default();
        let frame = |form: &mut Form, view: &mut FormView, s: &mut Session, events: Vec<egui::Event>| {
            let input = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    view.exact = true;
                    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 200.0))));
                    view.conditions(&mut inner, s, form, &at);
                });
            });
        };
        let click = |p: egui::Pos2, pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&mut form, &mut view, &mut s, vec![]);
        // New stands at the right end under the table.
        let new = pos2(580.0, 188.0);
        frame(&mut form, &mut view, &mut s, vec![egui::Event::PointerMoved(new)]);
        frame(&mut form, &mut view, &mut s, vec![click(new, true)]);
        frame(&mut form, &mut view, &mut s, vec![click(new, false)]);
        let item = view.conds_mut().item.as_mut().expect("the dialog is open");
        set_function(&mut item.c, 1, 0);
        assert_eq!(form.conditions_at(&at).unwrap().len(), 0);
        // The dialog is in the middle of the screen: OK is 460 units from its left side.
        frame(&mut form, &mut view, &mut s, vec![]);
        frame(&mut form, &mut view, &mut s, vec![]);
        let corner = pos2(500.0 - 519.0 * UNIT.x / 2.0, 350.0 - (55.0 * UNIT.y + 24.0) / 2.0 + 24.0);
        let ok = corner + vec2(485.0, 14.0) * UNIT;
        frame(&mut form, &mut view, &mut s, vec![egui::Event::PointerMoved(ok)]);
        frame(&mut form, &mut view, &mut s, vec![click(ok, true)]);
        frame(&mut form, &mut view, &mut s, vec![click(ok, false)]);
        assert!(view.conds_mut().item.is_none());
        let list = form.conditions_at(&at).unwrap();
        assert_eq!((list.len(), list[0].function), (1, 1));
    }
}
