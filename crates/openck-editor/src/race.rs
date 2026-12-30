//! The window of a race (docs/ck/form-windows.md#раса): half of its fields are kept twice, for men and for women, and
//! the window shows those of the sex chosen on top.

use eframe::egui::{self, Ui};
use openck_model::defs::{IntDef, IntFormat, MemberDef, ValueDef};
use openck_model::{Path, Value, member_at, sub_def};
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{self, List, Show, button, button_like, chosen, inside, member, number, of_chosen, set_number, tick, under};
use crate::list_box::{self, Can, Cell, Col};

type Found = Option<(Path, &'static str)>;

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

/// Editing Male and Female.
pub fn male(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    sex(ui, view, false, "Male");
}

pub fn female(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    sex(ui, view, true, "Female");
}

fn sex(ui: &mut Ui, view: &mut FormView, female: bool, label: &'static str) {
    if crate::layout::radio(ui, view.female == female, label).clicked() {
        view.female = female;
    }
}

fn data(form: &Form, view: &FormView, male: &'static str, female: &'static str) -> Found {
    Some((form.path(b"DATA")?, if view.female { female } else { male }))
}

pub fn height(form: &Form, view: &FormView) -> Found {
    data(form, view, "Male Height", "Female Height")
}

pub fn weight(form: &Form, view: &FormView) -> Found {
    data(form, view, "Male Weight", "Female Weight")
}

pub fn skeleton(form: &Form, view: &FormView) -> Found {
    Some((member(form, if view.female { "Female Skeletal Model" } else { "Male Skeletal Model" })?, ""))
}

pub fn behavior(form: &Form, view: &FormView) -> Found {
    let group = if view.female { "Female Behavior Graph" } else { "Male Behavior Graph" };
    Some((under(form, &[group, "Model", "Model FileName"])?, ""))
}

/// The first part of the body.
pub fn body_texture(form: &Form, view: &FormView) -> Found {
    let parts = under(form, &["Body Data", if view.female { "Female Body Data" } else { "Male Body Data" }, "Parts"])?;
    let model = inside(form, &[&parts[..], &[0]].concat(), "Model")?;
    Some((inside(form, &model, "Model FileName")?, ""))
}

/// One of the two forms in a subrecord: the man's, then the woman's.
fn pair(form: &Form, view: &FormView, sig: &[u8; 4]) -> Found {
    Some((form.path(sig)?, if view.female { "1" } else { "0" }))
}

pub fn decapitate(form: &Form, view: &FormView) -> Found {
    pair(form, view, b"DNAM")
}

pub fn voice(form: &Form, view: &FormView) -> Found {
    pair(form, view, b"VTCK")
}

pub fn hair_color(form: &Form, view: &FormView) -> Found {
    pair(form, view, b"HCLF")
}

/// Something of the head of the sex; the names of some lists end with it.
fn head(form: &Form, view: &FormView, male: &str, female: &str) -> Option<Path> {
    let (group, name) = if view.female { ("Female Head Data", female) } else { ("Male Head Data", male) };
    under(form, &["Head Data", group, name])
}

/// The list of head parts of the sex.
pub fn parts(form: &Form, view: &FormView) -> Option<Path> {
    head(form, view, "Head Parts", "Head Parts")
}

pub fn hair_colors(form: &Form, view: &FormView) -> Found {
    Some((head(form, view, "Available Hair Colors Male", "Available Hair Colors Female")?, ""))
}

pub fn presets(form: &Form, view: &FormView) -> Found {
    Some((head(form, view, "Race Presets Male", "Race Presets Female")?, ""))
}

pub fn details(form: &Form, view: &FormView) -> Found {
    Some((head(form, view, "Face Details Texture Set List Male", "Face Details Texture Set List Female")?, ""))
}

pub fn face_texture(form: &Form, view: &FormView) -> Found {
    Some((head(form, view, "Default Face Texture Male", "Default Face Texture Female")?, ""))
}

// A list of the window is the same for both sexes: only its place differs.
pub static HAIR_COLORS: List =
    List { table: &[(col("Editor ID", 1.0), Show::Form(0))], ..List::new("Hair Colors", "Available Hair Colors", &[(0, "", "Hair Color")]) };
pub static PRESETS: List =
    List { table: &[(col("Editor ID", 1.0), Show::Form(0))], ..List::new("Preset NPCs", "Preset NPCs", &[(0, "", "NPC")]) };
pub static DETAILS: List =
    List { table: &[(col("Editor ID", 1.0), Show::Form(0))], ..List::new("Face Details", "Face Details Texture Set List", &[(0, "", "Texture Set")]) };
pub static BIPED_NAMES: List =
    List { table: &[(col("", 1.0), Show::With(biped_name))], ..List::new("Biped Object Names", "Biped Object Names", &[(0, "", "Name")]) };
static EQUIP_SLOTS: List = List::new("Equip Slots", "Equip Slots", &[(0, "", "Equip Slot")]);

/// `30 - HEAD`: the numbers of the parts of the body begin with 30.
fn biped_name(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let name = s.form_text(form, &[at, &[i as u16]].concat());
    format!("{} - {}", i + 30, if name.is_empty() { tl("Unnamed") } else { &name })
}

/// The parts of the head for the functions of [`crate::person`].
pub static HEAD_PARTS: List = List { new: Some(new_part), ..List::new("Head Parts", "Head Parts", &[(1, "", "Head Part"), (0, "", "Number")]) };

fn new_part(form: &mut Form, at: &[u16], _: usize) {
    let _ = form.set_bytes_at(&[at, &[0]].concat(), &u32::from(at[at.len() - 1]).to_le_bytes());
}

/// The parts are numbered in a row.
pub fn renumber(form: &mut Form, view: &mut FormView, at: &[u16]) {
    for i in 0..form.value.element_count(at) {
        if number(form, at, i, HEAD_PARTS.cols[1]) != Some(i as i64) {
            set_number(form, view, at, i, HEAD_PARTS.cols[1], i as i64);
        }
    }
}

// General Data.

const IMMOBILE: u32 = 9;
/// Swims, Flies, Walks, Avoids Roads, Not Pushable, No Rotating to Head-track, No Combat in Water, Uses Head Track Anims.
const MOVING: u32 = 1 << 6 | 1 << 7 | 1 << 8 | 1 << 31 | 1 << 10 | 1 << 12 | 1 << 11 | 1 << 15;

fn flags(form: &Form) -> u32 {
    form.bytes(b"DATA").and_then(|b| Some(u32::from_le_bytes(b.get(32..36)?.try_into().ok()?))).unwrap_or(0)
}

/// What moves may swim, fly and the like.
pub fn moves(form: &Form, _: &FormView) -> bool {
    flags(form) >> IMMOBILE & 1 == 0
}

pub fn has_head(form: &Form) -> bool {
    flags(form) & 2 != 0
}

pub fn immobile(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = !moves(form, view);
    if tick(ui, &mut on, "Immobile")
        && let Some(mut b) = form.bytes(b"DATA").filter(|b| b.len() >= 36)
    {
        let x = flags(form);
        let x = if on { (x | 1 << IMMOBILE) & !MOVING } else { x & !(1 << IMMOBILE) };
        b[32..36].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes(b"DATA", Some(&b)));
    }
}

/// The sum of the seven skill bonuses.
pub fn bonus(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    let b = form.bytes(b"DATA").filter(|b| b.len() >= 14).unwrap_or_else(|| vec![0; 14]);
    let sum: i32 = (0..7).map(|k| i32::from(b[k * 2 + 1] as i8)).sum();
    layout::label_in(ui, ui.max_rect(), &sum.to_string(), egui::Align::Center);
}

// Move Data.

pub static MOVES: List = List {
    table: &[(col("Editor ID", 1.0), Show::Form(0))],
    ..List::new(
        "Movement Types",
        "Movement Data Overrides",
        &[
            (0, "", "Movement Type"),
            (1, "#0", "Left - Walk"),
            (1, "#1", "Left - Run"),
            (1, "#2", "Right - Walk"),
            (1, "#3", "Right - Run"),
            (1, "#4", "Forward - Walk"),
            (1, "#5", "Forward - Run"),
            (1, "#6", "Back - Walk"),
            (1, "#7", "Back - Run"),
            (1, "#8", "Rotate - Walk"),
            (1, "#9", "Rotate - Run"),
        ],
    )
};

const BASE_MOVES: [(&[u8; 4], &str); 6] =
    [(b"WKMV", "Walk"), (b"RNMV", "Run"), (b"SWMV", "Swim"), (b"FLMV", "Fly"), (b"SNMV", "Sneak"), (b"SPMV", "Sprint")];

pub fn base_moves(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let row = view.row_of("base moves");
    let id = ui.id().with("base moves");
    let can = Can { open: true, delete: true, ..Can::default() };
    let link = |i: usize| form.link(BASE_MOVES[i].0);
    let out = list_box::show(ui, id, ui.available_size(), &[col("MoveType", 1.0 / 3.0), col("Editor ID", 2.0 / 3.0)], 6, row, can, &mut |i, c| {
        if c == 0 { tl(BASE_MOVES[i].1).to_string().into() } else { link(i).map(|g| s.editor_id(g)).unwrap_or_default().into() }
    });
    view.rows.insert("base moves", out.row);
    if let Some(i) = out.open {
        view.open = link(i);
    }
    if let Some(i) = out.delete {
        view.note(form.set_link(BASE_MOVES[i].0, None));
    }
}

pub fn base_move(form: &Form, view: &FormView) -> Found {
    let row = view.row_of("base moves");
    Some((form.path(BASE_MOVES.get(row)?.0)?, ""))
}

// Combat Data.

/// Marks on the types of equipment the race may use.
pub fn equipment(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(ValueDef::Int(IntDef { format: IntFormat::Flags(d), .. })) = form.path(b"VNAM").and_then(|p| sub_def(form.value.def, &p)).map(|d| &d.value) else { return };
    // Without the field nothing is restricted.
    let was = form.bytes(b"VNAM").and_then(|b| Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?))).unwrap_or(u32::MAX);
    let mut x = was;
    // The CK has the crossbow after the staff and writes the names in one word.
    let mut names: Vec<(u8, &'static str)> = d.names.to_vec();
    if let (Some(k), Some(to)) = (names.iter().position(|n| n.1 == "Crossbow"), names.iter().position(|n| n.1 == "Spell")) {
        let n = names.remove(k);
        names.insert(to.min(names.len()), n);
    }
    let one_word = |n: &'static str| if tl(n) == n { n.replace(' ', "") } else { tl(n).to_string() };
    let rows: Vec<(String, bool)> = names.iter().map(|&(bit, n)| (one_word(n), x >> bit & 1 == 1)).collect();
    if let Some(i) = marks(ui, "Equip Types", &rows) {
        x ^= 1 << names[i].0;
    }
    if x != was {
        view.note(form.set_bytes(b"VNAM", Some(&x.to_le_bytes())));
    }
}

/// The slots of the game that are not made of others, and those of the race, with marks on the race's.
fn slots(s: &mut Session, form: &Form, at: &[u16]) -> Vec<(GlobalId, Option<usize>)> {
    let own: Vec<GlobalId> = (0..form.value.element_count(at)).map(|i| GlobalId(number(form, at, i, EQUIP_SLOTS.cols[0]).unwrap_or(0) as u32)).collect();
    let mut all: Vec<GlobalId> = s.forms_of(openck_esp::Sig(*b"EQUP")).into_iter().filter(|g| s.name_field(*g, b"PNAM").is_none()).collect();
    // The CK shows the last ones first.
    all.sort_by_key(|g| std::cmp::Reverse(g.0));
    all.extend(own.iter().filter(|g| g.0 != 0 && !all.contains(g)).copied().collect::<Vec<_>>());
    all.into_iter().map(|g| (g, own.iter().position(|x| *x == g))).collect()
}

/// Marks on the slots the race has.
pub fn equip_slots(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = form.list(EQUIP_SLOTS.name) else { return };
    let all = slots(s, form, &at);
    let rows: Vec<(String, bool)> = all.iter().map(|(g, i)| (s.editor_id(*g), i.is_some())).collect();
    if let Some(i) = marks(ui, "Equip Slots", &rows) {
        turn_slot(s, form, view, &at, all[i]);
    }
}

fn turn_slot(s: &mut Session, form: &mut Form, view: &mut FormView, at: &[u16], slot: (GlobalId, Option<usize>)) {
    if let Some(i) = slot.1 {
        view.note(form.value.remove_member(&[at, &[i as u16]].concat()));
    } else {
        let n = form.value.element_count(at);
        layout::make(s, form, view, &EQUIP_SLOTS, at, 0, None);
        set_number(form, view, at, n, EQUIP_SLOTS.cols[0], i64::from(slot.0.0));
    }
}

/// A list with a mark at every row; the one that was clicked.
fn marks(ui: &mut Ui, title: &'static str, rows: &[(String, bool)]) -> Option<usize> {
    let mut clicked = None;
    let rect = ui.max_rect();
    let v = ui.visuals().clone();
    ui.painter().rect(rect, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    egui::ScrollArea::vertical().id_salt(title).auto_shrink([false, false]).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().interact_size.y = 17.0;
            ui.label(egui::RichText::new(tl(title)).weak());
            for (i, (name, on)) in rows.iter().enumerate() {
                if ui.checkbox(&mut on.clone(), name).changed() {
                    clicked = Some(i);
                }
            }
        });
    });
    clicked
}

// Phoneme Mapping.

/// The phonemes with their groups in the record.
fn phonemes(form: &Form) -> Option<(Path, Vec<&'static str>)> {
    let at = member(form, "FaceFX Phonemes")?;
    let MemberDef::Struct(d) = member_at(form.value.def, &at)? else { return None };
    Some((at, d.members.iter().map(|m| m.name()).collect()))
}

fn phoneme(at: &[u16], i: usize) -> Path {
    [at, &[i as u16, 0]].concat()
}

fn weights(form: &Form, path: &[u16]) -> Vec<f32> {
    match form.value.get_path(path) {
        Some(Value::Struct(v)) => v.iter().filter_map(|v| if let Value::Float(x) = v { Some(*x) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// The names of the targets: the race's own, or those the game knows.
fn targets(s: &Session, form: &Form) -> Vec<String> {
    let own = form.list("Phoneme Target Names").unwrap_or_default();
    let n = form.value.element_count(&own);
    if n > 0 {
        return (0..n).map(|i| s.form_text(form, &[&own[..], &[i as u16]].concat())).collect();
    }
    game_targets(form)
}

/// Targets by default: those of the faces of the game. Each phoneme has a weight for each of them.
const TARGETS: usize = 16;

type Weights = Vec<Vec<f32>>;

fn all_weights(form: &Form) -> Weights {
    let Some((at, names)) = phonemes(form) else { return Vec::new() };
    (0..names.len()).map(|i| weights(form, &phoneme(&at, i))).collect()
}

/// The weights the CK gives a race with the faces of the game. They are in its program, but the races of the game that
/// name no targets have been saved with them: most say the same.
fn game_weights(s: &mut Session) -> Weights {
    let mut found: Vec<(usize, Weights)> = Vec::new();
    for g in s.forms_of(openck_esp::Sig(*b"RACE")) {
        let Ok(f) = s.open_form(g) else { continue };
        let w = all_weights(&f);
        if !own_targets(&f).is_empty() || w.iter().any(|x| x.len() != TARGETS) {
            continue;
        }
        match found.iter_mut().find(|x| x.1 == w) {
            Some(x) => x.0 += 1,
            None => found.push((1, w)),
        }
    }
    found.into_iter().max_by_key(|x| x.0).map(|x| x.1).unwrap_or_default()
}

fn game_weights_of<'a>(s: &mut Session, view: &'a mut FormView) -> &'a Weights {
    view.phonemes.get_or_insert_with(|| game_weights(s))
}

/// The weights of a phoneme; a race that has none is shown with the game's, as in the CK.
fn shown_weights(form: &Form, view: &FormView, at: &[u16], i: usize) -> Vec<f32> {
    let own = weights(form, &phoneme(at, i));
    match view.phonemes.as_ref().and_then(|g| g.get(i)) {
        Some(g) if own.is_empty() && game_face(form) => g.clone(),
        _ => own,
    }
}

fn own_targets(form: &Form) -> Vec<Vec<u8>> {
    let Some(own) = form.list("Phoneme Target Names") else { return Vec::new() };
    (0..form.value.element_count(&own)).filter_map(|i| form.bytes_at(&[&own[..], &[i as u16]].concat())).collect()
}

/// The names the schema gives the weights are those of both kinds of heads: `Aah / LipBigAah`.
fn game_targets(form: &Form) -> Vec<String> {
    let Some((at, _)) = phonemes(form) else { return Vec::new() };
    match sub_def(form.value.def, &phoneme(&at, 0)).map(|d| &d.value) {
        Some(ValueDef::Struct(d)) => d.fields.iter().map(|f| f.name().split(" / ").next().unwrap_or("").to_string()).collect(),
        _ => Vec::new(),
    }
}

/// Whether the race has the faces of the game: the mark FaceGen Head and no targets but theirs.
fn game_face(form: &Form) -> bool {
    const FACEGEN_HEAD: u8 = 2;
    let own = own_targets(form);
    let game = || own.iter().map(|b| b.strip_suffix(b"\0").unwrap_or(b)).eq(game_targets(form).iter().map(|n| n.as_bytes()));
    form.bytes(b"DATA").is_some_and(|d| d.get(32).is_some_and(|x| x & FACEGEN_HEAD != 0)) && (own.is_empty() || game())
}

/// The mark Default: the targets and the weights are the game's.
fn by_default(form: &Form, game: &Weights) -> bool {
    let own = all_weights(form);
    game_face(form) && (own.iter().all(Vec::is_empty) || own == *game)
}

fn write_weights(form: &mut Form, view: &mut FormView, all: &Weights) {
    let Some((at, _)) = phonemes(form) else { return };
    for (i, w) in all.iter().enumerate() {
        let b: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        if form.bytes_at(&phoneme(&at, i)).as_ref() != Some(&b) {
            view.note(form.set_bytes_at(&phoneme(&at, i), &b));
        }
    }
}

/// Restore all defaults: the weights of the game for its targets, zeros for any others.
fn restore(form: &mut Form, view: &mut FormView, game: &Weights) {
    if game_face(form) {
        write_weights(form, view, game);
    } else {
        let n = own_targets(form).len();
        let count = phonemes(form).map_or(0, |x| x.1.len());
        if n > 0 {
            write_weights(form, view, &vec![vec![0.0; n]; count]);
        }
    }
}

pub fn restore_phonemes(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl("Restore all defaults")).clicked() {
        let game = game_weights_of(s, view).clone();
        restore(form, view, &game);
    }
}

/// The weights of the chosen target in every phoneme.
pub fn phoneme_list(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some((at, names)) = phonemes(form) else { return };
    // The CK opens with the first phoneme chosen and no target, and then has no weights here.
    view.rows.entry("phonemes").or_insert(0);
    let target = view.row_of("targets");
    let rows: Vec<Option<f32>> = (0..names.len()).map(|i| shown_weights(form, view, &at, i).get(target).copied()).collect();
    weight_table(ui, view, "phonemes", "Phoneme", names.iter().map(|n| n.to_string()).collect(), &rows);
}

/// The weights of every target in the chosen phoneme.
pub fn target_list(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some((at, names)) = phonemes(form) else { return };
    let row = view.row_of("phonemes");
    let rows: Vec<Option<f32>> = if row < names.len() { shown_weights(form, view, &at, row).into_iter().map(Some).collect() } else { Vec::new() };
    let names = targets(s, form);
    weight_table(ui, view, "targets", "Target", names, &rows);
}

fn weight_table(ui: &mut Ui, view: &mut FormView, key: &'static str, title: &'static str, names: Vec<String>, x: &[Option<f32>]) {
    let gray = ui.visuals().weak_text_color();
    let id = ui.id().with(key);
    let row = view.row_of(key);
    let out = list_box::show(ui, id, ui.available_size(), &[col(title, 0.5), col("Weight", 0.5)], names.len(), row, Can::default(), &mut |i, c| {
        let w = x.get(i).copied().flatten();
        Cell { text: if c == 0 { names[i].clone() } else { w.map_or_else(String::new, |w| format!("{w:.6}")) }, icon: None, color: (c == 1 && w == Some(0.0)).then_some(gray) }
    });
    view.rows.insert(key, out.row);
}

/// The weight where the chosen phoneme and the chosen target meet.
pub fn phoneme_weight(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let row = |k: &str| view.row_of(k);
    let (i, k) = (row("phonemes"), row("targets"));
    // The weights of the game are shown, but not edited while the mark Default is on.
    let own = view.own_phonemes || view.phonemes.as_ref().is_some_and(|g| !by_default(form, g));
    let path = phonemes(form).filter(|x| own && i < x.1.len() && k != crate::forms::NONE).map(|(at, _)| phoneme(&at, i));
    let Some((path, mut b)) = path.and_then(|p| Some((p.clone(), form.bytes_at(&p)?))).filter(|(_, b)| b.len() >= k * 4 + 4) else {
        ui.disable();
        button_like(ui, "");
        return;
    };
    let mut x = f32::from_le_bytes([b[k * 4], b[k * 4 + 1], b[k * 4 + 2], b[k * 4 + 3]]);
    if ui.add(egui::DragValue::new(&mut x).speed(0.01).range(0.0..=1.0)).changed() {
        b[k * 4..k * 4 + 4].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes_at(&path, &b));
    }
}

/// The mark on gives the race the targets and the weights of the game, off lets one edit them.
pub fn default_mapping(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let game = game_weights_of(s, view).clone();
    let mut on = !view.own_phonemes && by_default(form, &game);
    if !tick(ui, &mut on, "Default Facegen Targets and Weights") {
        return;
    }
    view.own_phonemes = !on;
    if on {
        // A race without targets of its own has the game's.
        if let Some(p) = form.list("Phoneme Target Names") {
            form.value.remove_path(&p);
        }
    }
    if on || all_weights(form).iter().all(Vec::is_empty) {
        restore(form, view, &game);
    }
}

// Face Data.

/// The shapes of the nose, the brows, the eyes and the mouth the menu of the game offers.
pub fn morphs(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = head(form, view, "Available Morphs", "Available Morphs") else { return };
    let rect = ui.max_rect();
    let v = ui.visuals().clone();
    ui.painter().rect(rect, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    egui::ScrollArea::vertical().id_salt(("morphs", view.female)).auto_shrink([false, false]).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().interact_size.y = 17.0;
            // The number and the flags of every feature, one after another.
            for k in 0..4 {
                let p = [&at[..], &[k * 2 + 1]].concat();
                let Some(ValueDef::Struct(d)) = sub_def(form.value.def, &p).map(|d| &d.value) else { return };
                let Some(mut b) = form.bytes_at(&p) else { continue };
                let was = b.clone();
                for (i, f) in d.fields.iter().enumerate() {
                    let ValueDef::Int(IntDef { format: IntFormat::Flags(f), .. }) = f else { continue };
                    for &(bit, name) in f.names {
                        let Some(x) = b.get_mut(i * 4 + usize::from(bit) / 8) else { continue };
                        let mut on = *x >> (bit % 8) & 1 == 1;
                        if ui.checkbox(&mut on, name).changed() {
                            *x ^= 1 << (bit % 8);
                        }
                    }
                }
                if b != was {
                    view.note(form.set_bytes_at(&p, &b));
                }
            }
        });
    });
}

// Tinting.

fn enum_name(form: &Form, path: &[u16]) -> String {
    let (Some(ValueDef::Int(IntDef { format: IntFormat::Enum(e), .. })), Some(Value::Int(x))) =
        (sub_def(form.value.def, path).map(|d| &d.value), form.value.get_path(path))
    else {
        return String::new();
    };
    e.name_of(*x).map_or_else(|| x.to_string(), |n| tl(n).to_string())
}

/// The type of a layer; one without it is None, as in the CK.
fn mask_kind(_: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let name = enum_name(form, &[at, &[i as u16, 0, 2]].concat());
    if name.is_empty() { tl("None").to_string() } else { name }
}

fn mask_name(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let p = [at, &[i as u16, 0, 1]].concat();
    if form.value.get_path(&p).is_none() {
        return String::new();
    }
    s.form_text(form, &p).rsplit(['\\', '/']).next().unwrap_or("").to_string()
}

pub static LAYERS: List = List {
    table: &[
        (col("Texture", 0.5), Show::With(mask_name)),
        (col("Num defaults", 0.2), Show::With(|_, f, at, i| f.value.element_count(&[at, &[i as u16, 1]].concat()).to_string())),
        (col("Type", 0.3), Show::With(mask_kind)),
    ],
    new: Some(new_layer),
    ..List::new("Tint Masks", "Tint Layers", &[(0, "", "Index")])
};
pub static COLORS: List = List {
    table: &[(col("Color", 0.75), Show::Form(0)), (col("Data Value", 0.25), Show::Field(1))],
    new: Some(new_color),
    ..List::new("Presets", "Presets", &[(0, "", "Color"), (1, "", "Default Value"), (2, "", "Index")])
};

/// The largest of the numbers at `[list, i, tail]`, and one more; actors name layers and colours by them.
fn next_index(form: &Form, list: &[u16], tail: &[u16]) -> u16 {
    let get = |i: usize| match form.value.get_path(&[list, &[i as u16], tail].concat()) {
        Some(Value::Int(x)) => Some(*x as u16 + 1),
        _ => None,
    };
    (0..form.value.element_count(list)).filter_map(get).max().unwrap_or(0)
}

fn new_layer(form: &mut Form, at: &[u16], _: usize) {
    let list = &at[..at.len() - 1];
    // The new one has the number too: zero does not count.
    let next = next_index(form, list, &[0, 0]);
    let _ = form.set_bytes_at(&[at, &[0, 0]].concat(), &next.to_le_bytes());
    let _ = form.set_bytes_at(&[at, &[0, 2]].concat(), &0u16.to_le_bytes());
}

fn new_color(form: &mut Form, at: &[u16], _: usize) {
    let next = next_index(form, &at[..at.len() - 1], &[2]);
    let _ = form.set_bytes_at(&[at, &[0]].concat(), &0u32.to_le_bytes());
    let _ = form.set_bytes_at(&[at, &[1]].concat(), &0f32.to_le_bytes());
    let _ = form.set_bytes_at(&[at, &[2]].concat(), &next.to_le_bytes());
}

pub fn layers(form: &Form, view: &FormView) -> Found {
    Some((head(form, view, "Tint Masks", "Tint Masks")?, ""))
}

fn layer(form: &Form, view: &FormView) -> Option<Path> {
    chosen(form, view, &LAYERS, &layers(form, view)?.0)
}

pub fn mask(form: &Form, view: &FormView) -> Found {
    Some(([&layer(form, view)?[..], &[0, 1]].concat(), ""))
}

pub fn mask_type(form: &Form, view: &FormView) -> Found {
    Some(([&layer(form, view)?[..], &[0, 2]].concat(), ""))
}

pub fn colors(form: &Form, view: &FormView) -> Found {
    Some(([&layer(form, view)?[..], &[1]].concat(), ""))
}

pub fn color_value(form: &Form, view: &FormView) -> Found {
    Some((of_chosen(form, view, &COLORS, &colors(form, view)?.0, 1)?, ""))
}

/// The slider of the strength of the chosen colour.
pub fn color_slide(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let found = color_value(form, view).and_then(|(p, _)| Some((form.bytes_at(&p)?, p)));
    let mut x = found.as_ref().and_then(|f| Some(f32::from_le_bytes(f.0.get(..4)?.try_into().ok()?))).unwrap_or(0.0);
    if found.is_none() {
        ui.disable();
    }
    ui.spacing_mut().slider_width = ui.available_width();
    if crate::layout::slider(ui, egui::Slider::new(&mut x, 0.0..=1.0)).changed()
        && let Some((_, p)) = found
    {
        view.note(form.set_bytes_at(&p, &x.to_le_bytes()));
    }
}

/// The default colour of the layer: one of its presets.
pub fn default_color(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some((at, list)) = layer(form, view).zip(colors(form, view)) else {
        ui.disable();
        button_like(ui, "");
        return;
    };
    let path = [&at[..], &[0, 3]].concat();
    let cur = match form.value.get_path(&path) {
        Some(Value::Int(x)) if *x != 0 => Some(GlobalId(*x as u32)),
        _ => None,
    };
    let all: Vec<GlobalId> = (0..form.value.element_count(&list.0))
        .filter_map(|i| number(form, &list.0, i, COLORS.cols[0]))
        .filter(|x| *x != 0)
        .map(|x| GlobalId(x as u32))
        .collect();
    let shown = cur.map_or_else(|| tl("NONE").to_string(), |g| s.editor_id(g));
    let w = ui.available_width();
    match crate::batch::combo_at(ui, "default color", &shown, all.len(), |i| s.editor_id(all[i]), w).0 {
        Some(Some(i)) => view.note(form.set_bytes_at(&path, &all[i].0.to_le_bytes())),
        Some(None) => _ = form.value.remove_path(&path),
        None => {}
    }
}

fn order(ui: &mut Ui, form: &mut Form, view: &mut FormView, l: &'static List, at: Found, up: bool) {
    let at = at.map(|a| a.0).unwrap_or_default();
    let row = view.row_of(l.name);
    let n = if at.is_empty() { 0 } else { form.value.element_count(&at) };
    let to = if up { row.checked_sub(1) } else { row.checked_add(1) }.filter(|t| row < n && *t < n);
    if to.is_none() {
        ui.disable();
    }
    if button(ui, if up { "<<" } else { ">>" }).clicked()
        && let Some(to) = to
    {
        form.swap_elements(&at, row.min(to));
        view.rows.insert(l.name, to);
    }
}

pub fn layer_up(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = layers(form, view);
    order(ui, form, view, &LAYERS, at, true);
}

pub fn layer_down(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = layers(form, view);
    order(ui, form, view, &LAYERS, at, false);
}

pub fn color_up(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = colors(form, view);
    order(ui, form, view, &COLORS, at, true);
}

pub fn color_down(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let at = colors(form, view);
    order(ui, form, view, &COLORS, at, false);
}

fn copied() -> egui::Id {
    egui::Id::new("tint layers of a race")
}

/// The layers of this sex, for the other one or for another race.
pub fn copy_tints(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl("Copy Data")).clicked()
        && let Some((at, _)) = layers(form, view)
    {
        let data = form.elements_at(&at);
        ui.data_mut(|d| d.insert_temp(copied(), data));
    }
}

pub fn paste_tints(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let data = ui.data(|d| d.get_temp::<openck_session::Elements>(copied()));
    if data.is_none() {
        ui.disable();
    }
    if button(ui, tl("Paste Data")).clicked()
        && let Some((data, (at, _))) = data.zip(layers(form, view))
    {
        view.note(form.set_elements_at(&at, &data));
    }
}

#[cfg(test)]
mod tests {
    use openck_esp::Sig;
    use openck_session::{Active, OpenOptions};

    use super::*;

    /// On the game's races: men and women have their own parts of the record, tints are copied, moved and numbered.
    #[test]
    fn sexes_and_tints() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-editor-test.esp".into()),
        })
        .unwrap();
        let nord = s.form_typed(&[Sig(*b"RACE")], "NordRace").unwrap();
        let mut f = s.open_form(nord).unwrap();
        let start = f.clone();
        let (mut man, mut woman) = (FormView::default(), FormView::default());
        woman.female = true;
        for at in [height, weight, skeleton, behavior, voice, hair_color, presets, details, layers] {
            let (a, b) = (at(&f, &man).unwrap(), at(&f, &woman).unwrap());
            assert_ne!(a, b);
        }
        assert_ne!(parts(&f, &man), parts(&f, &woman));

        // Written over itself a list stays as it was.
        let (men, women) = (layers(&f, &man).unwrap().0, layers(&f, &woman).unwrap().0);
        let copy = f.elements_at(&women);
        f.set_elements_at(&women, &copy).unwrap();
        assert!(f.value.items == start.value.items);
        // The men get the women's and give their own back.
        let own = f.elements_at(&men);
        assert!(own != copy && own.len() > 10 && copy.len() > 10);
        f.set_elements_at(&men, &copy).unwrap();
        assert!(f.elements_at(&men) == copy && f.elements_at(&women) == copy);
        f.set_elements_at(&men, &own).unwrap();
        assert!(f.value.items == start.value.items);
        // Two moves of a layer are none.
        f.swap_elements(&men, 2);
        assert!(f.value.items != start.value.items && f.elements_at(&men)[3] == own[2]);
        f.swap_elements(&men, 2);
        assert!(f.value.items == start.value.items);

        // Head parts are numbered in their order.
        let at = parts(&f, &man).unwrap();
        let count = |f: &Form| (0..f.value.element_count(&at)).map(|i| number(f, &at, i, HEAD_PARTS.cols[1]).unwrap()).collect::<Vec<_>>();
        f.swap_elements(&at, 0);
        assert_eq!(count(&f)[..2], [1, 0]);
        renumber(&mut f, &mut man, &at);
        assert!(count(&f).into_iter().eq(0..f.value.element_count(&at) as i64));

        // A race that does not walk.
        assert!(moves(&start, &man) && has_head(&start));
        // The phonemes of the race have a weight for every target.
        let (list, names) = phonemes(&start).unwrap();
        assert!(names.len() > 30);
        let n = targets(&s, &start).len();
        assert!((0..names.len()).all(|i| weights(&start, &phoneme(&list, i)).len() == n), "{n}");
    }

    /// Equip Slots: the game's four with marks on the race's; a mark taken off and put back leaves the same slots.
    #[test]
    fn slots_and_names() {
        let Some(mut s) = crate::rule_knobs::tests::open("OpenCK-slots-test.esp") else { return };
        let nord = s.form_typed(&[Sig(*b"RACE")], "NordRace").unwrap();
        let (mut f, mut view) = (s.open_form(nord).unwrap(), FormView::default());
        let at = f.list(EQUIP_SLOTS.name).unwrap();
        let all = slots(&mut s, &f, &at);
        let names: Vec<String> = all.iter().map(|x| s.editor_id(x.0)).collect();
        assert_eq!(names, ["Potion", "Voice", "LeftHand", "RightHand"]);
        assert!(all.iter().all(|x| x.1.is_some()));
        turn_slot(&mut s, &mut f, &mut view, &at, all[1]);
        let less = slots(&mut s, &f, &at);
        assert_eq!(less.iter().map(|x| x.1.is_some()).collect::<Vec<_>>(), [true, false, true, true]);
        turn_slot(&mut s, &mut f, &mut view, &at, less[1]);
        assert!(slots(&mut s, &f, &at).iter().all(|x| x.1.is_some()));
        assert_eq!(f.value.element_count(&at), 4);

        let at = f.list(BIPED_NAMES.name).unwrap();
        assert_eq!([0, 10, 11].map(|i| biped_name(&s, &f, &at, i)), ["30 - HEAD", "40 - Unnamed", "41 - LongHair"]);
    }

    /// Races with the faces of the game have its weights; what is changed comes back; a dragon has targets of its own.
    #[test]
    fn default_phonemes() {
        let Some(mut s) = crate::rule_knobs::tests::open("OpenCK-phoneme-test.esp") else { return };
        let mut view = FormView::default();
        let game = game_weights(&mut s);
        assert_eq!((game.len(), game[0].len()), (43, TARGETS));
        // IY is Eee; silence moves nothing.
        assert!(game[0][5] == 1.0 && game[40].iter().all(|x| *x == 0.0));
        let named = |s: &mut Session, edid: &str| {
            let g = s.rows(openck_esp::Sig(*b"RACE")).iter().find(|r| r.edid == edid).unwrap().form;
            s.open_form(g).unwrap()
        };
        // A race with a face of the game and no weights is shown with those of the game.
        view.phonemes = Some(game.clone());
        let (mut without, mut with) = (0, 0);
        for g in s.forms_of(openck_esp::Sig(*b"RACE")) {
            let f = s.open_form(g).unwrap();
            let Some((at, _)) = phonemes(&f).filter(|_| game_face(&f)) else { continue };
            let own = weights(&f, &phoneme(&at, 0));
            assert_eq!(shown_weights(&f, &view, &at, 0), if own.is_empty() { game[0].clone() } else { own.clone() });
            if own.is_empty() { without += 1 } else { with += 1 }
        }
        eprintln!("рас с лицом игры: с весами {with}, без них {without}");
        assert!(with > 10);
        for edid in ["NordRace", "BretonRaceVampire", "ArgonianRace"] {
            assert!(by_default(&named(&mut s, edid), &game), "{edid}");
        }
        let start = named(&mut s, "BretonRaceVampire");
        let mut f = start.clone();
        let (at, _) = phonemes(&f).unwrap();
        f.set_bytes_at(&phoneme(&at, 3), &[0; TARGETS * 4]).unwrap();
        assert!(!by_default(&f, &game));
        restore(&mut f, &mut view, &game);
        assert!(f.value.items == start.value.items);

        let mut dragon = named(&mut s, "AlduinRace");
        assert!(!by_default(&dragon, &game) && own_targets(&dragon).len() == 8);
        restore(&mut dragon, &mut view, &game);
        assert!(all_weights(&dragon).iter().all(|w| w.len() == 8 && w.iter().all(|x| *x == 0.0)));
    }
}
