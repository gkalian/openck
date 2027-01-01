//! Form windows as data: what stands where, by subrecord and field name; the widget comes from the schema. The columns
//! and tabs follow the CK's dialogs (docs/ck/form-windows.md).

use eframe::egui::emath::GuiRounding as _;
use eframe::egui::{self, Align, DragValue, Rect, RichText, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use openck_defs::{EnumDef, IntDef, IntFormat, MemberDef, SubRecordDef, ValueDef};
use openck_esp::Sig;
pub use openck_model::Path;
use openck_model::{Value, member_at, sub_def, zero_value};
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::batch::{combo, combo_at, picker};
use crate::forms::{FormView, choose, id_row, text};
use crate::list_box::{self, Can, Cell, Col};
use crate::look::{TAB, tabs};
use crate::i18n::{short, tl};
use crate::model_window::ModelView;

type S4 = &'static [u8; 4];

/// A widget of a form window. Labels are the CK's.
#[derive(Clone, Copy)]
pub enum W {
    /// FormID and editor ID.
    Id,
    /// A text of so many lines.
    T(S4, &'static str, usize),
    /// A subrecord that is one value: a number, a choice, a form.
    V(S4, &'static str),
    /// A field of a structure, by its name in the schema; `A>B` is field B of structure A inside.
    F(S4, &'static str, &'static str),
    /// A colour: a structure of red, green and blue; an empty field is the subrecord itself.
    Color(S4, &'static str, &'static str),
    /// The conditions of the record.
    Conds,
    /// The conditions in a group of the record, by its name in the schema.
    CondsOf(&'static str),
    /// A checkbox for a bit of a field; an empty field is the subrecord itself.
    B(S4, &'static str, u8, &'static str),
    /// The same, but the bit says the opposite (Playable is "not Non-Playable").
    Not(S4, &'static str, u8, &'static str),
    /// A checkbox for a bit of the record header.
    Head(u32, &'static str),
    /// The same with the opposite sense.
    HeadNot(u32, &'static str),
    /// A path of a model and the subrecord with what is counted from it.
    Model(S4, S4, &'static str),
    /// A path of an icon.
    Icon(S4, &'static str),
    /// An array of forms in one subrecord.
    Ids(S4, &'static str),
    /// Controls at the places the CK's dialog has them.
    Place(&'static [At]),
    /// A label at its place.
    Text(&'static str, Align),
    /// The frame of a group at its place; what is in it stands next to it in the list.
    Box(&'static str),
    /// Tabs with what they show.
    Tabs(&'static [Page]),
    /// One of several values of bits of the record header: the bits all of them take, those of this one.
    Radio(u32, u32, &'static str),
    /// A checkbox of a flags subrecord that is grey while any of the bits of a mask is on.
    Unless(S4, u8, u8, &'static str),
    /// The list of scripts.
    Scripts,
    /// A field of the chosen element of a list, by the number of its column.
    El(&'static List, usize),
    /// A button with the sound in it.
    Sound(S4, &'static str),
    /// The button that opens Model Data.
    Edit(S4, S4, &'static str),
    /// The button that chooses the file of an icon.
    Browse(S4),
    /// The same for a sound in a field of a structure.
    Heard(S4, &'static str, &'static str),
    /// The button of the destruction data.
    Destruct,
    /// A button that opens the fields under a member of the record in a window: the name in the schema and the label.
    Under(&'static str, &'static str),
    /// The table of a list alone; the fields of the chosen row stand elsewhere in the window.
    Rows(&'static List),
    /// The buttons << and >>: the chosen row of a list goes up or down.
    Shift(&'static List, bool),
    /// The button New of a list as in [`W::Grid`]: a new element and its dialog.
    New(&'static List),
    /// A button of the window itself.
    Press(Push),
    /// A list as the CK has it: a table alone, a double click opens the element in a dialog.
    Grid(&'static List),
    /// The picture of an icon.
    Picture(S4),
    /// A number from -1 to 1 as a slider.
    Slide(S4, &'static str),
    /// A multiplier from 0 to 10 as a slider with 1 in the middle.
    Mult(S4, &'static str),
    /// The same between two bounds, also for whole numbers.
    Track(S4, &'static str, f32, f32),
    /// The button that chooses a colour; the field is as in [`W::Color`].
    Pick(S4, &'static str),
    /// A fraction of 1 shown from 0 to 255: a part of a colour of fractions.
    Byte(S4, &'static str),
    /// The buttons << and >> of a list of forms in one subrecord; the label is that of [`W::Ids`].
    Move(S4, &'static str, bool),
    /// One of several values of a field: the bits all of them take (-1 for a number that is not of bits), those of this one.
    One(S4, &'static str, i64, i64, &'static str),
    /// A part of the record whose place depends on what is chosen in the window.
    In(Where, &'static str, What),
    /// The same control, but grey until the condition holds.
    When(fn(&Form, &FormView) -> bool, &'static W),
    /// Part of an actor by its Template Flag: what the template gives is grey and shows the template's data.
    From(u32, &'static W),
    /// Part of the light of a cell by its bit of Inherits: what the lighting template gives is grey and shows its data.
    Lit(u8, &'static W),
    /// The same control with another text when nothing is chosen in it: the CK says `DEFAULT` for some forms.
    Blank(&'static str, &'static W),
    /// A control of the chosen attack of an actor: its own or, grey, that of its race.
    Attack(&'static W),
    /// Drawn by code of its own.
    Own(fn(&mut Ui, &mut Session, &mut Form, &mut FormView)),
}

/// Where a control's value lies now: the path and the field in it, as in [`W::F`]. `None`: there is nothing to edit.
pub type Where = fn(&Form, &FormView) -> Option<(Path, &'static str)>;

/// What a control of [`W::In`] is.
#[derive(Clone, Copy)]
pub enum What {
    /// A number, a choice, a form.
    Value,
    /// A text of so many lines.
    Text(usize),
    /// A checkbox for a bit.
    Bit(u8),
    /// One of several values.
    Is(i64),
    /// A table; the fields of the chosen row stand elsewhere in the window.
    List(&'static List),
    /// The same as [`W::Grid`].
    Grid(&'static List),
    Conds,
    /// Forms in one subrecord.
    Forms,
    /// The path of a file from this folder; what is counted from a model lies right after its path and goes with it.
    File(&'static str, &'static str),
    /// The button that chooses it, with its label.
    Browse(&'static str, &'static str, &'static str),
    /// The picture of an icon, by a key of its own.
    Picture(S4),
    /// As [`W::Byte`], [`W::Color`] and [`W::Pick`].
    Byte,
    Swatch,
    Pick,
}

/// A control in dialog units: left, top, width, height.
#[derive(Clone, Copy)]
pub struct At(pub (i16, i16, i16, i16), pub W);

/// The buttons under a form; the window itself acts on them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Push {
    Ok,
    Cancel,
    Apply,
    All,
}

/// Pixels in a dialog unit with the CK's font (MS Sans Serif 8: 6 × 13 for 4 × 8 units).
pub const UNIT: Vec2 = Vec2::new(1.5, 1.625);

/// What a column of a table shows.
#[derive(Clone, Copy)]
pub enum Show {
    /// A column of [`List::cols`] by its number.
    Field(usize),
    /// The same, a form with the icon of its type.
    Form(usize),
    /// Counted: it gets the path of the list and the number of the element.
    With(fn(&Session, &Form, &[u16], usize) -> String),
}

pub type Table = &'static [(Col, Show)];

/// The place of a new element of a list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    End,
    /// In the place of the chosen one, which goes down with the rest; Left and Right move a row.
    Here,
    /// After the chosen one, as its copy.
    After,
}

/// A repeating member: which of its fields are the columns. All of them are edited under the table.
pub struct List {
    /// The name of the member in the schema.
    pub name: &'static str,
    pub label: &'static str,
    /// Member number inside the element, field of its structure (empty for a value) and the label.
    pub cols: &'static [(u16, &'static str, &'static str)],
    /// The number of the member with conditions, if the elements have their own.
    pub conds: Option<u16>,
    /// Lists inside an element.
    pub sub: &'static [List],
    /// Show all fields of the chosen element, with its conditions wherever they are.
    pub rest: bool,
    /// What else a new element needs, by the number of its kind.
    pub new: Option<fn(&mut Form, &[u16], usize)>,
    /// Elements of several kinds: a button for each.
    pub kinds: &'static [&'static str],
    /// More of the chosen element, drawn by code of its own; it gets the path of the element.
    pub extra: Option<Extra>,
    /// Bring what lies elsewhere in step after the list has changed; it gets the form as it was.
    pub sync: Option<fn(&mut Form, &Form, &mut FormView)>,
    /// The columns of the table where the CK has others than `cols`.
    pub table: Table,
    /// A new element is a copy of the chosen one, as the CK makes items.
    pub like: bool,
    /// The column of the table it is sorted by at first, where the order says nothing.
    pub sort: Option<usize>,
    /// Where a new element goes.
    pub seat: Seat,
    /// Which of the forms of its type may be dropped here.
    pub fits: Option<Fits>,
    /// The CK's dialog of the element at a path, instead of its columns one under another.
    pub dialog: Option<fn(&[u16]) -> Dialog>,
}

/// A dialog of an element with controls at their places; its size is in dialog units.
#[derive(Clone, Copy)]
pub struct Dialog {
    pub title: &'static str,
    pub size: [f32; 2],
    pub at: &'static W,
}

pub type Fits = fn(&Session, &Form, &[u16], GlobalId) -> bool;
pub type Extra = fn(&mut Ui, &mut Session, &mut Form, &mut FormView, &[u16]);

impl List {
    pub const fn new(name: &'static str, label: &'static str, cols: &'static [(u16, &'static str, &'static str)]) -> List {
        List { name, label, cols, conds: None, sub: &[], rest: false, new: None, kinds: &[], extra: None, sync: None, table: &[], like: false, sort: None, seat: Seat::End, fits: None, dialog: None }
    }
}

pub struct Page {
    pub name: &'static str,
    pub cols: &'static [&'static [W]],
}

/// A window: columns on top, tabs under them.
pub struct Layout {
    pub sig: S4,
    pub size: [f32; 2],
    pub top: &'static [&'static [W]],
    pub pages: &'static [Page],
}

pub fn show(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static Layout) {
    ready(s, form, view);
    columns(ui, s, form, view, l.top, "top");
    if l.pages.is_empty() {
        return;
    }
    ui.add_space(4.0);
    view.page = view.page.min(l.pages.len() - 1);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAB), Sense::hover());
    tabs(ui, row, &names(l.pages.iter()), &mut view.page);
    ui.add_space(4.0);
    let p = &l.pages[view.page];
    columns(ui, s, form, view, p.cols, p.name);
}

/// Controls of another form in a part of a window.
pub fn part(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, all: &'static [At]) {
    ready(s, form, view);
    let at = ui.max_rect().min;
    place_all(ui, s, form, view, all, at);
}

/// What the controls of some forms need besides the form.
fn ready(s: &mut Session, form: &mut Form, view: &mut FormView) {
    crate::follow::after_edit(form, view);
    match &form.sig.0 {
        b"NPC_" => crate::person::keep_stats(s, form, view),
        b"QUST" => view.aliases = named_aliases(s, form),
        sig if openck_session::is_placed(Sig(*sig)) => crate::reference::ready(s, form, view),
        // The aliases of the quest the package belongs to.
        b"PACK" | b"SCEN" => {
            // They do not change under the window often enough to read the quest every time.
            if view.aliases.is_empty()
                && let Some(Ok(q)) = form.link(if form.sig.0 == *b"PACK" { b"QNAM" } else { b"PNAM" }).map(|q| s.open_form(q))
            {
                view.aliases = named_aliases(s, &q);
                view.places = s.aliases_of(&q).into_iter().filter(|a| a.location).map(|a| i64::from(a.id)).collect();
            }
        }
        _ => {}
    }
}

pub fn note(view: &mut FormView, t: &str) {
    view.parts.out.error = Some(t.into());
}

fn named_aliases(s: &Session, quest: &Form) -> Vec<(i64, String)> {
    s.aliases_of(quest).into_iter().map(|a| (i64::from(a.id), a.name)).collect()
}

/// Whether a number is one of an alias of the quest (of the scene's quest).
fn is_alias(view: &FormView, d: &IntDef) -> bool {
    !view.aliases.is_empty() && matches!(d.name, "Alias" | FORCE_INTO | "Actor ID" | "Headtrack Actor ID")
}

fn alias_name(view: &FormView, x: i64) -> String {
    match view.aliases.iter().find(|a| a.0 == x) {
        Some(a) => a.1.clone(),
        None if x < 0 => String::new(),
        None => x.to_string(),
    }
}

fn columns(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, cols: &[&'static [W]], id: &str) {
    ui.push_id(id, |ui| {
        ui.columns(cols.len().max(1), |c| {
            for (i, (ui, ws)) in c.iter_mut().zip(cols).enumerate() {
                ui.push_id(i, |ui| stack(ui, s, form, view, ws));
            }
        });
    });
}

/// Widgets with labels in two columns; groups, lists and checkboxes take the whole width.
fn stack(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, ws: &'static [W]) {
    let labelled = |w: &W| {
        matches!(w, W::Id | W::T(_, _, 0 | 1) | W::V(..) | W::F(..) | W::Model(..) | W::Icon(..) | W::Color(..))
    };
    for (k, run) in ws.chunk_by(|a, b| labelled(a) == labelled(b)).enumerate() {
        if labelled(&run[0]) {
            egui::Grid::new(k).num_columns(2).min_col_width(70.0).show(ui, |ui| {
                for w in run {
                    ui.push_id(name_of(w), |ui| ui.label(tl(label_of(w))));
                    if matches!(w, W::Id) {
                        id_row(ui, s, form, view);
                    } else {
                        ui.horizontal_top(|ui| widget(ui, s, form, view, w));
                    }
                    ui.end_row();
                }
            });
        } else {
            for w in run {
                widget(ui, s, form, view, w);
            }
        }
    }
}

fn label_of(w: &W) -> &'static str {
    match w {
        W::Id => "ID",
        W::T(_, l, _) | W::V(_, l) | W::F(_, _, l) | W::Color(_, _, l) | W::B(_, _, _, l) | W::Not(_, _, _, l) => l,
        W::Head(_, l) | W::HeadNot(_, l) | W::Model(_, _, l) | W::Icon(_, l) | W::Ids(_, l) => l,
        W::Grid(l) => l.label,
        W::Picture(_) | W::Slide(..) | W::Mult(..) | W::Track(..) | W::Byte(..) | W::Move(..) => "",
        W::New(_) => "New",
        W::Pick(..) => "Select Color",
        W::One(.., l) => l,
        W::In(_, l, _) => l,
        W::When(_, w) | W::From(_, w) | W::Lit(_, w) | W::Blank(_, w) | W::Attack(w) => label_of(w),
        W::Own(_) | W::Conds | W::CondsOf(_) | W::Place(_) | W::Tabs(_) | W::Browse(_) => "",
        W::Text(l, _) | W::Box(l) | W::Radio(_, _, l) | W::Unless(_, _, _, l) | W::Sound(_, l) | W::Edit(_, _, l) => l,
        W::El(l, k) => l.cols[*k].2,
        W::Destruct => "Destructible Object",
        W::Press(p) => push_name(*p),
        W::Under(_, l) | W::Heard(_, _, l) => l,
        W::Rows(l) => l.label,
        W::Scripts => "",
        W::Shift(..) => "",
    }
}

fn name_of(w: &W) -> (&'static [u8], &'static str) {
    match w {
        W::T(s, l, _) | W::V(s, l) | W::F(s, _, l) | W::Color(s, _, l) | W::Model(s, _, l) | W::Icon(s, l) => (&s[..], l),
        _ => (b"", label_of(w)),
    }
}

/// Change a field of a subrecord; `true` from `f` writes it.
pub fn change(form: &mut Form, view: &mut FormView, sig: S4, field: &str, f: impl FnOnce(&mut Value) -> bool) {
    if let Some(path) = form.path(sig) {
        change_at(form, view, &path, field, f);
    }
}

pub fn change_at(form: &mut Form, view: &mut FormView, path: &[u16], field: &str, f: impl FnOnce(&mut Value) -> bool) {
    let Some(def) = sub_def(form.value.def, path).map(|d| &d.value) else { return };
    let mut v = value_at(form, path);
    let changed = v.as_mut().and_then(|v| dig(def, v, field)).and_then(|(d, x)| open(d, x)).is_some_and(|(_, x)| f(x));
    if let Some(v) = v.filter(|_| changed) {
        store(form, view, path, v);
    }
}

/// A field as tables write it.
pub fn text_at(s: &Session, form: &Form, path: &[u16], field: &str) -> String {
    let text = || {
        let mut v = value_at(form, path)?;
        let (def, v) = dig(&sub_def(form.value.def, path)?.value, &mut v, field)?;
        Some(cell(s, &FormView::default(), def, v))
    };
    text().unwrap_or_default()
}

pub fn float_at(form: &Form, path: &[u16], field: &str) -> Option<f32> {
    let mut v = value_at(form, path)?;
    match dig(&sub_def(form.value.def, path)?.value, &mut v, field)? {
        (_, Value::Float(x)) => Some(*x),
        _ => None,
    }
}

pub fn int_at(form: &Form, path: &[u16], field: &str) -> Option<i64> {
    let mut v = value_at(form, path)?;
    match dig(&sub_def(form.value.def, path)?.value, &mut v, field)? {
        (_, Value::Int(x)) => Some(*x),
        _ => None,
    }
}

/// The value at a path, or the zero one if the subrecord is not there.
pub fn value_at(form: &Form, path: &[u16]) -> Option<Value> {
    match form.value.get_path(path) {
        Some(v) => {
            let mut v = v.clone();
            if let Some(d) = sub_def(form.value.def, path) {
                let n = if let Value::Struct(f) = &v { f.len() } else { 0 };
                fill_up(&d.value, &mut v, &form.value.ctx);
                unset(form, d, &mut v, n);
            }
            Some(v)
        }
        // Bytes that do not parse are left alone.
        None if form.value.items.iter().any(|it| it.path().is_some_and(|p| p == path)) => None,
        None => {
            let sub = sub_def(form.value.def, path)?;
            let d = &sub.value;
            // 0 is an alias like the others.
            let none = matches!(d, ValueDef::Int(d) if d.name == FORCE_INTO);
            let mut v = if none { Value::Int(-1) } else { zero_value(d, &form.value.ctx) };
            unset(form, sub, &mut v, 0);
            Some(v)
        }
    }
}

/// An old short structure gets the fields it lacks, as the CK reads it; they are written with the first edit of it.
fn fill_up(def: &'static ValueDef, v: &mut Value, ctx: &openck_model::Context) {
    if let (ValueDef::Struct(d), Value::Struct(f)) = (def, v) {
        let n = f.len();
        f.extend(d.fields.iter().skip(n).map(|d| zero_value(d, ctx)));
    }
}

/// The other way round: what [`fill_up`] added and nobody touched is not written.
fn cut_down(form: &Form, path: &[u16], v: &mut Value) {
    let (Some(Value::Struct(was)), Value::Struct(f)) = (form.value.get_path(path), v) else { return };
    let Some(Value::Struct(full)) = value_at(form, path) else { return };
    if f.len() == full.len() && f[was.len()..] == full[was.len()..] {
        f.truncate(was.len());
    }
}

/// What the CK shows in place of the fields a record does not have, where it is not zero: the record, the subrecord, the
/// field and the value. Seen in the CK (docs/ck/form-windows.md).
#[rustfmt::skip]
const UNSET: &[(S4, S4, &str, f32)] = &[
    (b"SPGD", b"DATA", "Box Size", 4096.0), (b"SPGD", b"DATA", "Particle Density", 1.0),
    (b"MOVT", b"INAM", "Directional", f32::MAX), (b"MOVT", b"INAM", "Movement Speed", f32::MAX), (b"MOVT", b"INAM", "Rotation Speed", f32::MAX),
];
const DECAL: &[(&str, f32)] = &[
    ("Min Width", 8.0), ("Max Width", 32.0), ("Min Height", 8.0), ("Max Height", 32.0), ("Depth", 32.0), ("Shininess", 4.0),
    ("Parallax>Scale", 1.0), ("Parallax>Passes", 4.0), ("Color>Red", 255.0), ("Color>Green", 255.0), ("Color>Blue", 255.0),
];

/// Put these values into the fields from `n` on: those before it are of the record.
fn unset(form: &Form, sub: &'static SubRecordDef, v: &mut Value, n: usize) {
    let ValueDef::Struct(d) = &sub.value else { return };
    let own = UNSET.iter().filter(|u| form.sig.0 == *u.0 && sub.sig == *u.1).map(|u| (u.2, u.3));
    let decal = DECAL.iter().copied().filter(|_| sub.sig == *b"DODT");
    for (field, to) in own.chain(decal) {
        let top = field.split('>').next().unwrap_or(field);
        if d.fields.iter().position(|f| f.name() == top).is_none_or(|i| i < n) {
            continue;
        }
        match dig(&sub.value, v, field) {
            Some((_, Value::Float(x))) => *x = to,
            Some((_, Value::Int(x))) => *x = to as i64,
            _ => {}
        }
    }
}

const FORCE_INTO: &str = "Force Into Alias When Filled";

/// Write a value and read it again: what a union holds depends on the other fields.
pub fn store(form: &mut Form, view: &mut FormView, path: &[u16], mut v: Value) {
    cut_down(form, path, &mut v);
    if form.value.get_path(path).is_none() {
        // Through the group it lies in, so that what must stand next to it is there too.
        let _ = form.value.add(&openck_model::Addable::Member(path.to_vec()));
    }
    let Some(sd) = sub_def(form.value.def, path) else { return };
    let mut b = Vec::new();
    match openck_model::encode_value(&sd.value, &v, &form.value.ctx, &mut b) {
        Ok(()) => view.note(form.set_bytes_at(path, &b)),
        Err(e) => view.note(Err::<(), _>(e)),
    }
}

/// A field inside a value by its name; `A>B` goes into structure A, an empty name is the value itself.
fn dig<'v>(def: &'static ValueDef, v: &'v mut Value, field: &str) -> Option<(&'static ValueDef, &'v mut Value)> {
    if field.is_empty() {
        return Some((def, v));
    }
    let (first, rest) = field.split_once('>').unwrap_or((field, ""));
    match (def, v) {
        (ValueDef::Array(d), Value::Array(v)) => dig(d.element, v.get_mut(first.parse::<usize>().ok()?)?, rest),
        (ValueDef::Struct(d), Value::Struct(f)) => {
            let i = d.fields.iter().position(|f| f.name() == first)?;
            dig(&d.fields[i], f.get_mut(i)?, rest)
        }
        (ValueDef::Union(d), Value::Union(i, x)) => dig(d.variants.get(*i as usize)?, x, field),
        _ => None,
    }
}

fn check(ui: &mut Ui, form: &mut Form, view: &mut FormView, (sig, field, bit): (S4, &str, u8), label: &'static str, not: bool) {
    let mut found = form.path(sig).and_then(|p| Some((p.clone(), &sub_def(form.value.def, &p)?.value, value_at(form, &p)?)));
    let Some((path, x)) = found.as_mut().and_then(|(p, def, v)| match dig(def, v, field) {
        Some((_, Value::Int(x))) => Some((p.clone(), x)),
        _ => None,
    }) else {
        ui.add_enabled(false, egui::Checkbox::new(&mut false, tl(label)));
        return;
    };
    let mut on = (*x >> bit & 1 == 1) != not;
    if tick(ui, &mut on, label) {
        *x ^= 1 << bit;
        if let Some((_, _, v)) = found {
            store(form, view, &path, v);
        }
    }
}

fn head(ui: &mut Ui, form: &mut Form, bit: u32, label: &'static str, not: bool) {
    let mut on = (form.flags & bit != 0) != not;
    if tick(ui, &mut on, label) {
        form.flags ^= bit;
    }
}

/// One number, choice or form. `true` if it changed.
fn value(ui: &mut Ui, s: &mut Session, view: &mut FormView, id: &'static str, def: &'static ValueDef, v: &mut Value) -> bool {
    match (def, v) {
        (ValueDef::Float(_), Value::Float(f)) => {
            let mut t = *f;
            let changed = ui.add(float(ui, &mut t)).changed() && t.to_bits() != f.to_bits();
            if changed {
                *f = t;
            }
            changed
        }
        (ValueDef::Int(d), Value::Int(x)) => int(ui, s, view, id, d, x),
        (ValueDef::String(d), Value::Str(b)) => {
            let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
            let mut t = s.encoding.decode(&b[..end]);
            if !ui.add(egui::TextEdit::singleline(&mut t).desired_width(f32::INFINITY)).changed() {
                return false;
            }
            let Ok(mut n) = s.encoding.encode(&t) else { return false };
            if d.size > 0 {
                // With a zero at the end.
                n.resize(d.size as usize - 1, 0);
                n.push(0);
            }
            *b = n;
            true
        }
        (ValueDef::Union(d), Value::Union(i, inner)) => match d.variants.get(*i as usize) {
            Some(vd) => value(ui, s, view, id, vd, inner),
            None => false,
        },
        _ => {
            ui.label(RichText::new("—").weak());
            false
        }
    }
}

fn int(ui: &mut Ui, s: &mut Session, view: &mut FormView, id: &'static str, d: &'static IntDef, x: &mut i64) -> bool {
    let was = *x;
    match d.format {
        IntFormat::Plain if is_alias(view, d) => {
            let names = &view.aliases;
            let shown = if was < 0 { tl("NONE").to_string() } else { alias_name(view, was) };
            if let Some(i) = ui.scope(|ui| wide(ui, view.exact, id, &shown, names.len(), |i| names[i].1.clone())).inner {
                *x = i.map_or(-1, |i| names[i].0);
            }
        }
        IntFormat::Plain => {
            let (lo, hi) = crate::fields::range(d.ty);
            ui.add(DragValue::new(x).range(lo..=hi));
        }
        IntFormat::Enum(e) => {
            let nothing = e.name_of(0).is_none();
            let shown = view.blank.filter(|_| *x == 0).or(e.name_of(*x)).map_or_else(|| if *x == 0 { tl("NONE").to_string() } else { x.to_string() }, |n| ck_value(e, *x, n).to_string());
            if e.names.len() > 24 {
                if let Some(Some(i)) = ui.scope(|ui| wide(ui, view.exact, id, &shown, e.names.len(), |i| ck_value(e, e.names[i].0, e.names[i].1).to_string())).inner {
                    *x = e.names[i].0;
                }
            } else {
                let mut list = egui::ComboBox::from_id_salt(id).selected_text(shown);
                if view.exact {
                    list = list.width(ui.available_width()).truncate();
                }
                list.show_ui(ui, |ui| {
                    if nothing {
                        ui.selectable_value(x, 0, tl("NONE"));
                    }
                    for &(k, n) in e.names {
                        ui.selectable_value(x, k, ck_value(e, k, n));
                    }
                });
            }
        }
        IntFormat::Flags(f) => {
            let across = ((ui.available_width() / 150.0) as usize).clamp(1, 4);
            egui::Grid::new((id, "bits")).show(ui, |ui| {
                let was = *x;
                // Bits nobody knows are shown only when set.
                let shown = f.names.iter().filter(|(bit, n)| !n.starts_with("Unknown") || was >> bit & 1 == 1);
                for (i, &(bit, n)) in shown.enumerate() {
                    let mut on = *x >> bit & 1 == 1;
                    if ui.checkbox(&mut on, n).changed() {
                        *x ^= 1 << bit;
                    }
                    if i % across == across - 1 {
                        ui.end_row();
                    }
                }
            });
        }
        IntFormat::FormId(types) => {
            // The schema has no types for it; every one in Skyrim.esm is a static.
            let types: &[[u8; 4]] = match d.name {
                "Menu Display Object" => &[*b"STAT"],
                // The CK offers what a reference may stand for.
                "Placed Object" => PLACEABLE,
                _ => types,
            };
            let sigs: Vec<Sig> = types.iter().filter(|t| *t != b"NULL").map(|t| Sig(*t)).collect();
            let cur = Some(GlobalId(*x as u32)).filter(|g| g.0 != 0);
            if let Some(g) = choose(ui, s, view, id, &sigs, cur) {
                *x = g.map_or(0, |g| i64::from(g.0));
            }
        }
    }
    *x != was
}

/// What a reference may be of.
#[rustfmt::skip]
const PLACEABLE: &[[u8; 4]] = &[
    *b"ACTI", *b"ALCH", *b"AMMO", *b"APPA", *b"ARMO", *b"ARTO", *b"BOOK", *b"CONT", *b"DOOR", *b"FLOR", *b"FURN", *b"HAZD", *b"IDLM", *b"INGR",
    *b"KEYM", *b"LIGH", *b"MISC", *b"MSTT", *b"SCRL", *b"SLGM", *b"SOUN", *b"STAT", *b"TACT", *b"TREE", *b"WEAP",
];

/// The list of forms for a field is kept by the types in it: they are the same in many fields.
fn list_id(def: &'static ValueDef, own: &'static str) -> &'static str {
    match def {
        ValueDef::Int(IntDef { format: IntFormat::FormId([t]) | IntFormat::FormId([t, [b'N', b'U', b'L', b'L']]), .. }) => {
            std::str::from_utf8(t).unwrap_or(own)
        }
        _ => own,
    }
}

/// A model or an icon: the path is typed in or chosen among the loose files.
fn file(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: S4, dir: &str, ext: &[&str]) -> bool {
    let Some(path) = form.path(sig) else { return false };
    file_at(ui, s, form, view, &path, dir, ext)
}

fn file_at(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, path: &[u16], dir: &str, ext: &[&str]) -> bool {
    let was = s.form_text(form, path);
    if view.exact {
        text(ui, s, form, view, path, 1);
        return s.form_text(form, path) != was;
    }
    ui.scope(|ui| {
        ui.set_width((ui.available_width() - 34.0).max(80.0));
        text(ui, s, form, view, path, 1);
    });
    if ui.small_button("…").on_hover_text(tl("Choose a file")).clicked() {
        browse(s, form, view, path, dir, ext);
    }
    s.form_text(form, path) != was
}

/// Choose a file for the text at `path`.
pub fn browse(s: &Session, form: &mut Form, view: &mut FormView, path: &[u16], dir: &str, ext: &[&str]) {
    if let Some(b) = picked(s, view, dir, ext) {
        view.note(form.set_text(path, b));
    }
}

/// A chosen file: its path from the folder of its kind.
pub fn picked(s: &Session, view: &mut FormView, dir: &str, ext: &[&str]) -> Option<Vec<u8>> {
    let root = s.game.join("Data").join(dir);
    let start = if root.is_dir() { root.clone() } else { s.game.join("Data") };
    let full = rfd::FileDialog::new().set_directory(start).add_filter(dir, ext).pick_file()?.to_string_lossy().to_string();
    let b = from_folder(s, &full, dir);
    if b.is_none() {
        view.fail(format!("{}: {dir}", tl("The file must lie in the folder")));
    }
    b
}

/// Several chosen files of one folder, as [`picked`] gives one.
pub fn picked_all(s: &Session, view: &mut FormView, dir: &str, ext: &[&str]) -> Vec<Vec<u8>> {
    let root = s.game.join("Data").join(dir);
    let start = if root.is_dir() { root } else { s.game.join("Data") };
    let files = rfd::FileDialog::new().set_directory(start).add_filter(dir, ext).pick_files().unwrap_or_default();
    let all: Vec<_> = files.iter().filter_map(|f| from_folder(s, &f.to_string_lossy(), dir)).collect();
    if all.len() < files.len() {
        view.fail(format!("{}: {dir}", tl("The file must lie in the folder")));
    }
    all
}

/// The path of a file from the folder of its kind.
fn from_folder(s: &Session, full: &str, dir: &str) -> Option<Vec<u8>> {
    let at = full.to_ascii_lowercase().find(&format!("\\{}\\", dir.to_ascii_lowercase()))?;
    s.encoding.encode(&full[at + dir.len() + 2..]).ok()
}

/// Every model among the controls, once.
pub fn models(ws: &'static [W], out: &mut Vec<(S4, S4, &'static str)>) {
    fn one(w: &'static W, out: &mut Vec<(S4, S4, &'static str)>) {
        match *w {
            W::Model(sig, info, label) | W::Edit(sig, info, label) => {
                if out.iter().all(|x| x.0 != sig) {
                    // The name tells them apart.
                    let label = if out.iter().any(|x| x.2 == label) { second(sig, label) } else { label };
                    out.push((sig, info, label));
                }
            }
            W::Place(at) => at.iter().for_each(|a| one(&a.1, out)),
            W::Tabs(pages) => pages.iter().flat_map(|p| p.cols).for_each(|c| models(c, out)),
            W::When(_, w) | W::From(_, w) | W::Lit(_, w) | W::Blank(_, w) | W::Attack(w) => one(w, out),
            _ => {}
        }
    }
    ws.iter().for_each(|w| one(w, out));
}

/// The CK calls both world models of an armor the same.
fn second(sig: S4, label: &'static str) -> &'static str {
    if sig == b"MOD4" { "World Model: female" } else { label }
}

/// The form a field of a subrecord names.
pub fn linked(form: &Form, sig: S4, field: &str) -> Option<GlobalId> {
    let p = form.path(sig)?;
    let mut v = form.value.get_path(&p)?.clone();
    match dig(&sub_def(form.value.def, &p)?.value, &mut v, field)?.1 {
        Value::Int(x) if *x != 0 => Some(GlobalId(*x as u32)),
        _ => None,
    }
}

/// The first model among the columns, in groups too.
pub fn first_model<'a>(mut cols: impl Iterator<Item = &'a &'static [W]>) -> Option<ModelView> {
    fn of(ws: &'static [W]) -> Option<ModelView> {
        ws.iter().find_map(one)
    }
    fn one(w: &'static W) -> Option<ModelView> {
        match *w {
            W::Model(sig, info, label) | W::Edit(sig, info, label) => Some(ModelView::new(sig, info, label)),
            W::Place(at) => at.iter().find_map(|a| one(&a.1)),
            W::Tabs(pages) => first_model(pages.iter().flat_map(|p| p.cols)),
            _ => None,
        }
    }
    cols.find_map(|c| of(c))
}

/// The path of a model.
pub fn model_file(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: S4, info: S4) {
    if file(ui, s, form, view, sig, "Meshes", &["nif"]) {
        new_model(s, form, view, sig, info);
    }
}

/// One widget of a window that is not a layout of its own.
pub fn placed(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, w: &'static W) {
    widget(ui, s, form, view, w);
}

pub fn widget(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, w: &'static W) {
    match *w {
        W::Id => {
            if let Some(p) = form.path(b"EDID").filter(|_| view.exact) {
                text(ui, s, form, view, &p, 1);
            }
        }
        W::Place(at) => {
            let end = at.iter().fold(vec2(0.0, 0.0), |m, a| m.max(vec2(f32::from(a.0.0 + a.0.2), f32::from(a.0.1 + a.0.3))));
            let (rect, _) = ui.allocate_exact_size(end * UNIT, Sense::hover());
            place_all(ui, s, form, view, at, rect.min);
        }
        // They are drawn by `place_all`.
        W::Text(..) | W::Box(_) | W::Tabs(_) => {}
        W::Radio(mask, bits, label) => {
            if radio(ui, form.flags & mask == bits, label).clicked() {
                form.flags = form.flags & !mask | bits;
            }
        }
        W::Unless(sig, bit, mask, label) => {
            let x = form.bytes(sig).and_then(|b| b.first().copied()).unwrap_or(0);
            ui.add_enabled_ui(x & mask == 0 || x >> bit & 1 == 1, |ui| check(ui, form, view, (sig, "", bit), label, false));
        }
        W::El(l, k) => {
            one_of(ui, s, form, view, l, k);
        }
        W::Scripts => crate::scripts::list(ui, s, form, view),
        W::Sound(sig, label) | W::Heard(sig, "", label) => sound(ui, s, form, view, sig, "", label),
        W::Heard(sig, field, label) => sound(ui, s, form, view, sig, field, label),
        W::Under(name, label) => {
            if button(ui, short(label)).clicked() {
                view.under = Some(name);
            }
            if view.under == Some(name) && !fields_window(ui, s, form, name, label) {
                view.under = None;
            }
        }
        W::Rows(l) => {
            if let Some(at) = form.list(l.name) {
                rows_at(ui, s, form, view, l, &at);
            }
        }
        W::Shift(l, up) => shift(ui, form, view, l, up),
        W::New(l) => {
            if let Some(at) = form.list(l.name).filter(|_| button(ui, short("New")).clicked()) {
                let before = form.clone();
                let n = form.value.element_count(&at);
                make(s, form, view, l, &at, 0, None);
                if form.value.element_count(&at) > n {
                    view.rows.insert(l.name, n);
                    view.element = Some((l.name, Box::new(before)));
                }
            }
        }
        W::Edit(sig, info, label) => {
            if button(ui, short("Edit")).on_hover_text(tl("Model Data")).clicked() {
                view.model = Some(ModelView::new(sig, info, label));
            }
        }
        W::Browse(sig) => {
            if button(ui, short("Edit")).on_hover_text(tl("Choose a file")).clicked()
                && let Some(p) = form.path(sig)
            {
                // The only one that is not a picture.
                let (dir, ext) = if sig == b"BMCT" { ("Meshes", "nif") } else { ("Textures", "dds") };
                browse(s, form, view, &p, dir, &[ext]);
            }
        }
        W::Destruct => destruct(ui, s, form, view),
        W::Grid(l) => grid(ui, s, form, view, l),
        W::Picture(sig) => {
            if let Some(p) = form.path(sig) {
                picture(ui, s, form, view, sig, &p);
            }
        }
        W::When(on, w) => {
            if !on(form, view) {
                ui.disable();
            }
            widget(ui, s, form, view, w);
        }
        W::From(k, w) => {
            if crate::actor::own(form, k) {
                return widget(ui, s, form, view, w);
            }
            ui.disable();
            // Taken out while it is drawn: the view is needed too.
            let from = view.taken_from(s, form, k).and_then(|g| Some((g, view.others.remove(&g)?)));
            match from {
                Some((g, mut other)) => {
                    widget(ui, s, &mut other, view, w);
                    view.others.insert(g, other);
                }
                None => widget(ui, s, form, view, w),
            }
        }
        W::Lit(bit, w) => match crate::page_knobs::lit(s, form, view, bit) {
            Some(mut other) => {
                ui.disable();
                widget(ui, s, &mut other, view, w);
            }
            None => widget(ui, s, form, view, w),
        },
        W::Attack(w) => crate::attacks::field(ui, s, form, view, w),
        W::Blank(text, w) => {
            view.blank = Some(text);
            widget(ui, s, form, view, w);
            view.blank = None;
        }
        W::In(at, label, what) => part_of(ui, s, form, view, at, label, what),
        W::Mult(sig, field) => {
            change(form, view, sig, field, |v| {
                let Value::Float(x) = v else { return false };
                // The first half is up to one, the second up to ten.
                let mut t = if *x <= 1.0 { *x / 2.0 } else { 0.5 + (*x - 1.0) / 18.0 };
                ui.spacing_mut().slider_width = ui.available_width();
                let moved = slider(ui, egui::Slider::new(&mut t, 0.0..=1.0).clamping(egui::SliderClamping::Never)).on_hover_text(format!("{x:.2}")).changed();
                if moved {
                    *x = if t <= 0.5 { t * 2.0 } else { 1.0 + (t - 0.5) * 18.0 };
                }
                moved
            });
        }
        W::Track(sig, field, lo, hi) => {
            let Some((path, def)) = form.path(sig).and_then(|p| Some((p.clone(), &sub_def(form.value.def, &p)?.value))) else { return };
            let mut v = value_at(form, &path);
            let Some((_, x)) = v.as_mut().and_then(|v| dig(def, v, field)).and_then(|(d, x)| open(d, x)) else { return };
            ui.spacing_mut().slider_width = ui.available_width();
            // A value past the bounds stays as it is until the slider is moved.
            let changed = match x {
                Value::Float(x) => {
                    let mut t = *x;
                    let moved = slider(ui, egui::Slider::new(&mut t, lo..=hi).clamping(egui::SliderClamping::Never)).on_hover_text(format!("{t:.2}")).changed();
                    if moved {
                        *x = t;
                    }
                    moved
                }
                Value::Int(x) => {
                    let mut t = *x;
                    let range = lo as i64..=hi as i64;
                    let moved = slider(ui, egui::Slider::new(&mut t, range).clamping(egui::SliderClamping::Never)).on_hover_text(t.to_string()).changed();
                    if moved {
                        *x = t;
                    }
                    moved
                }
                _ => false,
            };
            if let Some(v) = v.filter(|_| changed) {
                store(form, view, &path, v);
            }
        }
        W::One(sig, field, mask, bits, label) => {
            let Some((path, def)) = form.path(sig).and_then(|p| Some((p.clone(), &sub_def(form.value.def, &p)?.value))) else { return };
            let mut v = value_at(form, &path);
            let Some((_, Value::Int(x))) = v.as_mut().and_then(|v| dig(def, v, field)).and_then(|(d, x)| open(d, x)) else { return };
            if radio(ui, *x & mask == bits, label).clicked() && *x & mask != bits {
                *x = *x & !mask | bits;
                if let Some(v) = v {
                    store(form, view, &path, v);
                }
            }
        }
        W::Slide(sig, field) => {
            let Some((path, def)) = form.path(sig).and_then(|p| Some((p.clone(), &sub_def(form.value.def, &p)?.value))) else { return };
            let mut v = value_at(form, &path);
            let Some((_, Value::Float(x))) = v.as_mut().and_then(|v| dig(def, v, field)) else { return };
            let mut t = *x;
            ui.spacing_mut().slider_width = ui.available_width();
            if slider(ui, egui::Slider::new(&mut t, -1.0..=1.0)).on_hover_text(format!("{t:.2}")).changed() {
                *x = t;
                if let Some(v) = v {
                    store(form, view, &path, v);
                }
            }
        }
        W::Press(p) => {
            let on = p != Push::Apply || form.editable && (form.is_changed() || view.has_code());
            if ui.add_enabled_ui(on, |ui| button(ui, tl(push_name(p)))).inner.clicked() {
                view.press = Some(p);
            }
        }
        W::T(sig, label, rows) => {
            if rows > 1 && !view.exact {
                ui.label(tl(label));
            }
            if let Some(p) = form.path(sig) {
                text(ui, s, form, view, &p, rows);
            }
        }
        W::V(sig, label) => {
            let Some((path, def)) = form.path(sig).and_then(|p| Some((p.clone(), &sub_def(form.value.def, &p)?.value))) else { return };
            let Some(mut v) = value_at(form, &path) else { return };
            if value(ui, s, view, list_id(def, label), def, &mut v) {
                // A link to nothing is no subrecord, as the CK writes it.
                if matches!((def, &v), (ValueDef::Int(IntDef { format: IntFormat::FormId(_), .. }), Value::Int(0))) {
                    view.note(form.set_bytes(sig, None));
                } else {
                    store(form, view, &path, v);
                }
            }
        }
        W::F(sig, field, label) => {
            let Some((path, def)) = form.path(sig).and_then(|p| Some((p.clone(), &sub_def(form.value.def, &p)?.value))) else { return };
            let mut v = value_at(form, &path);
            // An old short structure may lack the field.
            let Some((d, x)) = v.as_mut().and_then(|v| dig(def, v, field)) else {
                ui.label(RichText::new("—").weak()).on_hover_text(tl("The record does not have this field"));
                return;
            };
            if value(ui, s, view, list_id(d, label), d, x)
                && let Some(v) = v
            {
                store(form, view, &path, v);
            }
        }
        W::Color(sig, field, _) => {
            let Some((path, def)) = form.path(sig).and_then(|p| Some((p.clone(), &sub_def(form.value.def, &p)?.value))) else { return };
            let Some(mut v) = value_at(form, &path) else { return };
            let changed = match dig(def, &mut v, field).and_then(|(d, v)| open(d, v)) {
                Some((_, Value::Struct(c))) if c.len() >= 3 => colour(ui, c, ""),
                _ => false,
            };
            if changed {
                store(form, view, &path, v);
            }
        }
        W::Pick(sig, field) => {
            let mut there = false;
            change(form, view, sig, field, |v| {
                there = true;
                pick_in(ui, v)
            });
            if !there {
                ui.disable();
                button(ui, tl("Select Color"));
            }
        }
        W::Byte(sig, field) => change(form, view, sig, field, |v| byte(ui, v)),
        W::Move(sig, label, up) => {
            if button(ui, if up { "<<" } else { ">>" }).clicked()
                && let Some(path) = form.path(sig)
            {
                let mut v = form.ids_at(&path);
                let row = view.row_of(label);
                let to = if up { row.checked_sub(1) } else { row.checked_add(1) };
                if let Some(to) = to.filter(|to| *to.max(&row) < v.len()) {
                    v.swap(row, to);
                    view.rows.insert(label, to);
                    view.note(form.set_ids_at(&path, &v));
                }
            }
        }
        W::Conds => {
            let Some(list) = form.list("Conditions") else { return };
            view.conditions(ui, s, form, &list);
        }
        W::B(sig, field, bit, label) => check(ui, form, view, (sig, field, bit), label, false),
        W::Not(sig, field, bit, label) => check(ui, form, view, (sig, field, bit), label, true),
        W::Head(bit, label) => head(ui, form, bit, label, false),
        W::HeadNot(bit, label) => head(ui, form, bit, label, true),
        W::Model(sig, info, _) if view.exact => model_file(ui, s, form, view, sig, info),
        W::Model(sig, info, label) => {
            ui.scope(|ui| {
                ui.set_width((ui.available_width() - 84.0).max(110.0));
                model_file(ui, s, form, view, sig, info);
            });
            if ui.small_button(tl("Edit…")).on_hover_text(tl("Model Data")).clicked() {
                view.model = Some(ModelView::new(sig, info, label));
            }
        }
        W::Icon(sig, _) => {
            file(ui, s, form, view, sig, "Textures", &["dds"]);
        }
        W::Ids(sig, label) => {
            if let Some(p) = form.path(sig) {
                ids(ui, s, form, view, &p, label);
            }
        }
        W::CondsOf(name) => {
            if let Some(p) = member(form, name).and_then(|p| conditions_in(form, p)) {
                view.conditions(ui, s, form, &p);
            }
        }
        W::Own(f) => f(ui, s, form, view),
    }
}

fn part_of(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, at: Where, label: &'static str, what: What) {
    let Some((path, field)) = at(form, view) else {
        ui.disable();
        match what {
            What::Bit(_) => _ = tick(ui, &mut false, label),
            What::Is(_) => _ = radio(ui, false, label),
            What::Browse(.., text) => _ = button(ui, short(text)),
            What::Picture(_) | What::Conds => {}
            What::List(_) | What::Grid(_) | What::Forms => _ = ui.painter().rect(ui.max_rect(), 0.0, ui.visuals().extreme_bg_color, frame(ui), egui::StrokeKind::Inside),
            _ => button_like(ui, tl(label)),
        }
        return;
    };
    let number = |form: &Form| -> Option<(Value, i64)> {
        let mut v = value_at(form, &path)?;
        let x = match dig(&sub_def(form.value.def, &path)?.value, &mut v, field)? {
            (_, Value::Int(x)) => *x,
            _ => return None,
        };
        Some((v, x))
    };
    let put = |form: &mut Form, view: &mut FormView, mut v: Value, to: i64| {
        let def = sub_def(form.value.def, &path).map(|d| &d.value);
        if let Some((_, Value::Int(x))) = def.and_then(|d| dig(d, &mut v, field)) {
            *x = to;
            store(form, view, &path, v);
        }
    };
    match what {
        What::Value => {
            let Some(sd) = sub_def(form.value.def, &path) else { return };
            let Some(mut v) = value_at(form, &path) else { return };
            let Some((d, x)) = dig(&sd.value, &mut v, field) else { return };
            if value(ui, s, view, list_id(d, label), d, x) {
                // A link to nothing is no subrecord, as the CK writes it.
                let none = field.is_empty()
                    && match (d, &*x) {
                        (ValueDef::Int(d), Value::Int(x)) => match d.format {
                            IntFormat::FormId(_) => *x == 0,
                            IntFormat::Enum(e) => *x == 0 && e.name_of(0).is_none(),
                            _ => *x < 0 && d.name == FORCE_INTO,
                        },
                        _ => false,
                    };
                if none && !sd.required {
                    form.value.remove_path(&path);
                } else {
                    store(form, view, &path, v);
                }
            }
        }
        What::Text(rows) => text(ui, s, form, view, &path, rows),
        What::Bit(bit) => {
            let Some((v, x)) = number(form) else { return };
            let mut on = x >> bit & 1 == 1;
            if tick(ui, &mut on, label) {
                put(form, view, v, x ^ 1 << bit);
            }
        }
        What::Is(k) => {
            let Some((v, x)) = number(form) else { return };
            if radio(ui, x == k, label).clicked() && x != k {
                put(form, view, v, k);
            }
        }
        What::List(l) => rows_at(ui, s, form, view, l, &path),
        What::Grid(l) => grid_at(ui, s, form, view, l, &path),
        What::Conds => view.conditions(ui, s, form, &path),
        What::Forms => ids(ui, s, form, view, &path, label),
        What::File(dir, ext) => {
            let was = form.bytes_at(&path);
            file_at(ui, s, form, view, &path, dir, &[ext]);
            if form.bytes_at(&path) != was {
                old_model(s, form, &path);
            }
        }
        What::Browse(dir, ext, text) => {
            if button(ui, short(text)).on_hover_text(tl("Choose a file")).clicked() {
                let was = form.bytes_at(&path);
                browse(s, form, view, &path, dir, &[ext]);
                if form.bytes_at(&path) != was {
                    old_model(s, form, &path);
                }
            }
        }
        What::Picture(key) => picture(ui, s, form, view, key, &path),
        What::Byte => change_at(form, view, &path, field, |v| byte(ui, v)),
        What::Swatch => change_at(form, view, &path, field, |v| if let Value::Struct(c) = v { colour(ui, c, "") } else { false }),
        What::Pick => change_at(form, view, &path, field, |v| pick_in(ui, v)),
    }
}

/// Field `k` of the chosen element of a list.
pub fn one_of(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, k: usize) {
    let Some(at) = form.list(l.name) else { return };
    let row = view.row_of(l.name);
    if row < form.value.element_count(&at) {
        element_field(ui, s, form, view, &at, row, l.cols[k]);
    } else {
        ui.disable();
        button_like(ui, "");
    }
}

/// The table of a list; what lies elsewhere follows it.
fn rows_at(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16]) {
    let was = l.sync.map(|f| (f, form.clone()));
    wide_table(ui, s, form, view, l, at, false);
    if let Some((f, was)) = was.filter(|x| x.1.value.items != form.value.items) {
        f(form, &was, view);
    }
}

/// `<<` and `>>` of a list.
pub fn shift(ui: &mut Ui, form: &mut Form, view: &mut FormView, l: &'static List, up: bool) {
    let Some(at) = form.list(l.name) else { return };
    let (n, row) = (form.value.element_count(&at), view.row_of(l.name));
    let to = if up { row.checked_sub(1) } else { row.checked_add(1).filter(|x| *x < n) }.filter(|_| row < n);
    let b = egui::Button::new(if up { "<<" } else { ">>" }).wrap_mode(egui::TextWrapMode::Extend);
    let hit = ui.add_enabled_ui(to.is_some(), |ui| ui.add_sized(ui.available_size(), b).clicked()).inner;
    if let Some(to) = to.filter(|_| hit) {
        form.swap_elements(&at, row.min(to));
        view.rows.insert(l.name, to);
    }
}

/// Controls that are not at places of their own, in the place of one that is.
pub fn free(ui: &mut Ui, view: &mut FormView, add: impl FnOnce(&mut Ui, &mut FormView)) {
    let was = std::mem::replace(&mut view.exact, false);
    ui.set_style(ui.ctx().style());
    let mut inner = ui.new_child(UiBuilder::new().max_rect(ui.max_rect()).layout(egui::Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("free").auto_shrink([false, false]).show(&mut inner, |ui| add(ui, view));
    view.exact = was;
}

/// The textures of the new model are counted, and nothing replaces them, as in the CK. Of a model that is not read
/// there is no count: the game does without it.
fn new_model(s: &Session, form: &mut Form, view: &mut FormView, sig: S4, info: S4) {
    let made = form.bytes(sig).and_then(|m| s.texture_list(&m));
    view.note(form.set_bytes(info, made.as_deref()));
    if form.sig.0 == *b"FURN" {
        let made = crate::things::recount_points(s, form, view);
        view.note(made);
    }
    let swaps = [info[0], info[1], info[2], b'S'];
    if form.path(&swaps).is_some() && !form.alternates(&swaps).is_empty() {
        view.note(form.set_alternates(&swaps, &[]));
    }
}

/// The same for a model in a list; what belongs to it is right after its path.
fn old_model(s: &Session, form: &mut Form, path: &[u16]) {
    let Some((last, group)) = path.split_last() else { return };
    let made = form.bytes_at(path).and_then(|m| s.texture_list(&m));
    for k in 1..4 {
        let next = [group, &[last + k]].concat();
        match sub_def(form.value.def, &next).map(|d| &d.sig) {
            Some(b"MODT") => {
                form.value.remove_path(&next);
                if let Some(m) = &made {
                    let _ = form.set_bytes_at(&next, m);
                }
            }
            Some(b"MODS") => {
                form.value.remove_path(&next);
            }
            _ => {}
        }
    }
}

/// The path of a member by the names of the groups it lies in.
pub fn under(form: &Form, names: &[&str]) -> Option<Path> {
    let (first, rest) = names.split_first()?;
    rest.iter().try_fold(member(form, first)?, |p, n| inside(form, &p, n))
}

/// The chosen element of the list at `at`.
pub fn chosen(form: &Form, view: &FormView, l: &List, at: &[u16]) -> Option<Path> {
    let row = view.row_of(l.name);
    (row < form.value.element_count(at)).then(|| element(form, at, row))
}

/// Member `k` of the chosen element of the list at `at`.
pub fn of_chosen(form: &Form, view: &FormView, l: &List, at: &[u16], k: u16) -> Option<Path> {
    chosen(form, view, l, at).map(|p| [&p[..], &[k]].concat())
}

/// The names of values are xEdit's; where the CK's window is known to write another, it is the CK's.
fn ck_name(n: &'static str) -> &'static str {
    match n {
        "One Handed" => "One-handed",
        "Two Handed" => "Two-handed",
        "No formula behaviour" => "Normal formula behavior",
        "None" => "NONE",
        "Any" => "-Any-",
        n => n,
    }
}

/// The name of a value of an enumeration: actor values and kinds of armor are called otherwise than in xEdit.
fn ck_value(e: &EnumDef, x: i64, n: &'static str) -> &'static str {
    match (e.names, n) {
        ([(0, "Aggression"), ..], _) => i32::try_from(x).ok().and_then(openck_session::actor_value).unwrap_or_else(|| ck_name(n)),
        ([(0, "Light Armor"), _, _], "Light Armor") => "Light",
        ([(0, "Light Armor"), _, _], "Heavy Armor") => "Heavy",
        _ => ck_name(n),
    }
}

/// What a checkbox takes before its text.
const TICK: f32 = 16.0;

fn push_name(p: Push) -> &'static str {
    match p {
        Push::Ok => "OK",
        Push::Cancel => "Cancel",
        Push::Apply => "Apply",
        Push::All => "All Fields",
    }
}

/// The colour of the frames of groups.
fn frame(ui: &Ui) -> egui::Stroke {
    egui::Stroke::new(1.0_f32, egui::Color32::from_gray(if ui.visuals().dark_mode { 76 } else { 200 }))
}

/// The font that lets a text into a width: a translation may be longer than the CK's word.
fn fit(ui: &Ui, text: &str, width: f32) -> egui::FontId {
    let mut font = egui::TextStyle::Body.resolve(ui.style());
    let full = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), egui::Color32::WHITE).size().x);
    // The widths of letters are rounded: a point to spare.
    if full > width - 1.0 {
        font.size = (font.size * (width - 3.0) / full).max(font.size - 1.0);
    }
    font
}

/// A text for the rest of the line after `taken` points; outside of placed windows it is as it was.
fn fitted(ui: &Ui, text: &str, taken: f32) -> RichText {
    let t = RichText::new(text);
    if ui.style().wrap_mode == Some(egui::TextWrapMode::Truncate) { t.font(fit(ui, text, ui.available_width() - taken - 1.0)) } else { t }
}

pub fn radio(ui: &mut Ui, on: bool, label: &'static str) -> egui::Response {
    widen(ui);
    let t = two_lines(ui, label).unwrap_or_else(|| fitted(ui, short(label), TICK));
    ui.radio(on, t)
}

pub fn tick(ui: &mut Ui, on: &mut bool, label: &'static str) -> bool {
    widen(ui);
    let placed = ui.style().wrap_mode == Some(egui::TextWrapMode::Truncate);
    let t = two_lines(ui, label).filter(|_| placed).unwrap_or_else(|| fitted(ui, if placed { short(label) } else { tl(label) }, TICK));
    ui.checkbox(on, t).changed()
}

/// A text that does not fit into a line goes on in the next one where the CK has room for two.
fn two_lines(ui: &mut Ui, label: &'static str) -> Option<RichText> {
    let (text, font) = (tl(label), egui::TextStyle::Body.resolve(ui.style()));
    let full = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), egui::Color32::WHITE).size().x);
    if !(26.0..30.0).contains(&ui.max_rect().height()) || full <= ui.available_width() - TICK - 3.0 || !text.contains(' ') {
        return None;
    }
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    Some(RichText::new(text).size(font.size - 1.0).line_height(Some(12.0)))
}

/// A label in a rectangle: smaller if it is long, cut and with a tooltip if that is not enough.
pub fn label_in(ui: &mut Ui, rect: Rect, text: &str, align: Align) {
    let font = fit(ui, text, rect.width());
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, ui.visuals().text_color(), rect.width());
    let rows = ((rect.height() + 5.0) / 13.0).floor().max(1.0) as usize;
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    job.halign = align;
    let g = ui.fonts(|f| f.layout_job(job));
    let x = match align {
        Align::Min => rect.left(),
        Align::Center => rect.center().x,
        Align::Max => rect.right(),
    };
    let y = if g.rows.len() > 1 { rect.top() - 1.0 } else { rect.center().y - g.size().y / 2.0 };
    if g.elided {
        ui.interact(rect, ui.id().with(("label", text, rect.min.x as i32, rect.min.y as i32)), Sense::hover()).on_hover_text(text);
    }
    ui.painter().galley(pos2(x, y).round(), g, ui.visuals().text_color());
}

/// The frame of a group with the title in its upper line.
fn frame_in(ui: &Ui, rect: Rect, title: &str) {
    let r = Rect::from_min_max(rect.min + vec2(0.0, 6.0), rect.max).round_ui();
    let s = frame(ui);
    let font = fit(ui, title, r.width() - 16.0);
    let g = ui.painter().layout_no_wrap(title.to_string(), font, ui.visuals().text_color());
    let p = ui.painter();
    let gap = if title.is_empty() { r.left()..=r.left() } else { r.left() + 7.0..=r.left() + 11.0 + g.size().x };
    p.hline(r.left()..=*gap.start(), r.top() + 0.5, s);
    p.hline(*gap.end()..=r.right(), r.top() + 0.5, s);
    p.hline(r.x_range(), r.bottom() - 0.5, s);
    p.vline(r.left() + 0.5, r.y_range(), s);
    p.vline(r.right() - 0.5, r.y_range(), s);
    p.galley(pos2(r.left() + 9.0, r.top() - g.size().y / 2.0).round(), g, ui.visuals().text_color());
}

/// A group as the CK draws it: a thin frame with the title in the upper line.
pub fn boxed<R>(ui: &mut Ui, title: &'static str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 8, top: 17, bottom: 8 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    frame_in(ui, r.response.rect, tl(title));
    r.inner
}

/// A button over the whole place in a placed window, an ordinary one elsewhere.
pub fn button(ui: &mut Ui, text: &str) -> egui::Response {
    if ui.style().wrap_mode == Some(egui::TextWrapMode::Truncate) {
        // The arrows of a small button are not to be cut.
        let arrows = text.len() <= 2;
        let t = if arrows { RichText::new(text) } else { fitted(ui, text, 8.0) };
        let b = egui::Button::new(t);
        ui.add_sized(ui.available_size(), if arrows { b.wrap_mode(egui::TextWrapMode::Extend) } else { b })
    } else {
        ui.button(text)
    }
}

/// A slider without its number, over the whole place: the thumb is a bar like that of the CK's.
pub fn slider(ui: &mut Ui, s: egui::Slider<'_>) -> egui::Response {
    const THICK: f32 = 16.0;
    ui.spacing_mut().interact_size.y = THICK;
    ui.add(s.show_value(false).handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.5 }))
}

/// A field that only shows a text.
pub fn button_like(ui: &mut Ui, text: &str) {
    let rect = ui.max_rect();
    let v = ui.visuals().clone();
    ui.painter().rect(rect, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    label_in(ui, rect.shrink2(vec2(4.0, 0.0)), text, Align::Min);
}

/// A drop-down list with a filter; over the whole place in a placed window.
fn wide(ui: &mut Ui, exact: bool, id: &str, shown: &str, n: usize, name: impl Fn(usize) -> String) -> Option<Option<usize>> {
    if exact {
        let w = ui.available_width();
        combo_at(ui, id, shown, n, name, w).0
    } else {
        combo(ui, id, shown, n, name)
    }
}

/// A number as the CK writes it, with four digits after the point in its windows.
pub fn float<'a>(ui: &Ui, x: &'a mut f32) -> DragValue<'a> {
    let d = DragValue::new(x).speed(0.05).max_decimals(4);
    if ui.style().wrap_mode == Some(egui::TextWrapMode::Truncate) { d.min_decimals(4) } else { d }
}

fn names(pages: impl Iterator<Item = &'static Page>) -> Vec<String> {
    pages.map(|p| tl(p.name).to_string()).collect()
}

/// Draw controls at their places from `origin`.
fn plain(n: f64) -> String {
    let t = format!("{n:.4}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A number without zeroes after the point.
pub fn short_float(ui: &mut Ui, form: &mut Form, view: &mut FormView, sig: S4) {
    change(form, view, sig, "", |v| {
        let Value::Float(f) = v else { return false };
        let mut t = *f;
        let changed = ui.add(DragValue::new(&mut t).speed(0.05).max_decimals(4).custom_formatter(|n, _| plain(n))).changed() && t.to_bits() != f.to_bits();
        if changed {
            *f = t;
        }
        changed
    });
}

/// The key of the right edge of the free place after a control.
const ROOM: &str = "room";

/// How far to the left and to the right of a control its text may go: to the next control or to the edge of the group.
/// Russian labels are longer than those the CK's places are for.
fn room(ui: &Ui, all: &[At], i: usize, origin: egui::Pos2) -> (f32, f32) {
    let At((x, y, w, h), _) = all[i];
    let (mut left, mut right) = (0, i16::MAX);
    for (j, At((bx, by, bw, bh), c)) in all.iter().enumerate() {
        let (from, to) = (*bx, bx + bw);
        // Places of neighbours above and below may touch.
        if j == i || (y + h).min(by + bh) - y.max(*by) < 3 {
            continue;
        }
        if matches!(c, W::Box(_)) && from <= x && x < to {
            // The frame it is in; beside the title of its own there is nothing.
            (left, right) = (left.max(from + 3), right.min(to - 1));
        } else {
            if from > x {
                right = right.min(from);
            }
            if to < x + w {
                left = left.max(to);
            }
        }
    }
    let edge = ui.max_rect();
    let at = |x: i16| origin.x + f32::from(x) * UNIT.x;
    (at(left).max(edge.left()) + 2.0, if right == i16::MAX { edge.right() } else { at(right).min(edge.right()) } - 2.0)
}

/// Let a placed control with a text take the free place after it.
fn widen(ui: &mut Ui) {
    if ui.style().wrap_mode == Some(egui::TextWrapMode::Truncate)
        && let Some(right) = ui.data(|d| d.get_temp::<f32>(egui::Id::new(ROOM)))
    {
        ui.set_max_width(right - ui.max_rect().left());
        ui.set_clip_rect(ui.clip_rect().with_max_x(right.max(ui.clip_rect().right())));
    }
}

/// The place of a control; its text may go on to `right`.
fn seat(ui: &mut Ui, salt: impl std::hash::Hash, rect: Rect, right: f32, on: bool) -> Ui {
    let line = egui::Layout::left_to_right(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect).layout(line));
    child.set_clip_rect(rect.expand(2.0).intersect(ui.clip_rect()));
    let sp = child.spacing_mut();
    sp.interact_size = rect.size();
    sp.item_spacing = vec2(0.0, 0.0);
    sp.button_padding = vec2(4.0, 0.0);
    (sp.icon_width, sp.icon_width_inner, sp.icon_spacing) = (11.0, 7.0, 5.0);
    // This is also the mark of a placed control for the helpers above.
    child.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    if !on {
        child.disable();
    }
    ui.data_mut(|d| d.insert_temp(egui::Id::new(ROOM), right));
    child
}

/// A window that draws its controls itself, at places counted in dialog units from `origin`.
#[derive(Clone, Copy)]
pub struct Board {
    pub origin: egui::Pos2,
}

impl Board {
    pub fn new(ui: &Ui) -> Board {
        Board { origin: ui.max_rect().min }
    }

    pub fn rect(self, (x, y, w, h): (i16, i16, i16, i16)) -> Rect {
        Rect::from_min_size(self.origin + vec2(f32::from(x), f32::from(y)) * UNIT, vec2(f32::from(w), f32::from(h)) * UNIT).round_ui()
    }

    pub fn at<R>(self, ui: &mut Ui, place: (i16, i16, i16, i16), on: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
        let rect = self.rect(place);
        add(&mut seat(ui, place, rect, rect.right(), on))
    }

    pub fn text(self, ui: &mut Ui, place: (i16, i16, i16, i16), text: &str, align: Align) {
        label_in(ui, self.rect(place), text, align);
    }

    pub fn frame(self, ui: &Ui, place: (i16, i16, i16, i16), title: &'static str) {
        frame_in(ui, self.rect(place), if title.is_empty() { "" } else { tl(title) });
    }
}

fn place_all(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, all: &'static [At], origin: egui::Pos2) {
    for (i, At((x, y, w, h), c)) in all.iter().enumerate() {
        let rect = Rect::from_min_size(origin + vec2(f32::from(*x), f32::from(*y)) * UNIT, vec2(f32::from(*w), f32::from(*h)) * UNIT).round_ui();
        match c {
            W::Box(t) => frame_in(ui, rect, tl(t)),
            W::Text(t, a) => {
                let (left, right) = room(ui, all, i, origin);
                let rect = match a {
                    Align::Min => rect.with_max_x(rect.right().max(right)),
                    Align::Max => rect.with_min_x(rect.left().min(left)),
                    Align::Center => rect,
                };
                label_in(ui, rect, short(t), *a);
            }
            W::Tabs(pages) => {
                // A race without a FaceGen head has no tabs of the face.
                // A template of packages has only the first three.
                let pages: Vec<&'static Page> = match &form.sig.0 {
                    b"RACE" if !crate::race::has_head(form) => pages[..pages.len() - 3].iter().collect(),
                    b"PACK" if form.package().is_ok_and(|p| p.is_template()) => pages[..3].iter().collect(),
                    sig if openck_session::is_placed(Sig(*sig)) => crate::reference::shown(form, view, pages),
                    _ => pages.iter().collect(),
                };
                view.page = view.page.min(pages.len() - 1);
                let row = Rect::from_min_size(rect.min, vec2(rect.width(), TAB));
                tabs(ui, row, &names(pages.iter().copied()), &mut view.page);
                let body = Rect::from_min_max(pos2(rect.left(), row.bottom()), rect.max);
                ui.painter().rect_stroke(body, 0.0, frame(ui), egui::StrokeKind::Inside);
                let p = pages[view.page];
                crate::quest_tabs::left(s, view, p.name);
                if let [[W::Place(at)]] = p.cols {
                    ui.push_id(p.name, |ui| {
                        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
                        place_all(&mut child, s, form, view, at, body.min + vec2(5.0, 1.0));
                    });
                } else {
                    let mut child = ui.new_child(UiBuilder::new().id_salt(p.name).max_rect(body.shrink(7.0)));
                    if !form.editable {
                        child.disable();
                    }
                    let was = std::mem::replace(&mut view.exact, false);
                    egui::ScrollArea::both().id_salt(p.name).auto_shrink([false, false]).show(&mut child, |ui| columns(ui, s, form, view, p.cols, p.name));
                    view.exact = was;
                }
            }
            w => {
                let right = room(ui, all, i, origin).1.max(rect.right());
                let mut child = seat(ui, i, rect, right, form.editable || matches!(w, W::Press(_)));
                let was = std::mem::replace(&mut view.exact, true);
                match crate::follow::item_template(s, form, view).filter(|_| !crate::follow::own_of_item(w)).and_then(|g| Some((g, view.others.remove(&g)?))) {
                    Some((g, mut other)) => {
                        child.disable();
                        widget(&mut child, s, &mut other, view, w);
                        view.others.insert(g, other);
                    }
                    None => widget(&mut child, s, form, view, w),
                }
                view.exact = was;
            }
        }
    }
}

/// A button with the ID of the sound; a click opens the list, the right button the sound itself.
fn sound(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: S4, field: &'static str, label: &'static str) {
    let cur = if field.is_empty() { form.link(sig) } else { linked(form, sig, field) };
    let shown = cur.map_or_else(|| tl("Select Sound").to_string(), |g| s.editor_id(g));
    let r = button(ui, &shown);
    let types = [Sig(*b"SNDR")];
    let list = view.lists.entry("SNDR").or_insert_with(|| crate::batch::forms(s, &types));
    if let Some(p) = picker(ui, label, &r, list.len(), |i| list[i].1.clone(), true) {
        let g = p.map(|i| list[i].0);
        if field.is_empty() {
            view.note(form.set_link(sig, g));
        } else if let Some(path) = form.path(sig)
            && let Some(def) = sub_def(form.value.def, &path).map(|d| &d.value)
            && let Some(mut v) = value_at(form, &path)
            && let Some((_, Value::Int(x))) = dig(def, &mut v, field).and_then(|(d, x)| open(d, x))
        {
            *x = g.map_or(0, |g| i64::from(g.0));
            store(form, view, &path, v);
        }
    }
    if let Some(g) = cur {
        r.context_menu(|ui| {
            if ui.button(tl("Open")).clicked() {
                view.open = Some(g);
                ui.close_menu();
            }
            if ui.button(tl("Play")).clicked() {
                crate::sound::play(s, view, g);
                ui.close_menu();
            }
            if ui.button(tl("Stop playing")).clicked() {
                crate::sound::stop();
                ui.close_menu();
            }
        });
    }
}

/// Add or Edit Destruction Data and its window: the fields are of the form at once.
fn destruct(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(p) = member(form, "Destructible") else { return };
    let there = form.value.items.iter().any(|i| i.path().is_some_and(|q| q.starts_with(&p)));
    // The actor's window has one name for both.
    let name = if form.sig.0 == *b"NPC_" {
        "Destructible Object"
    } else if there {
        "Edit Destruction Data"
    } else {
        "Add Destruction Data"
    };
    if button(ui, tl(name)).clicked() {
        view.destruct = true;
    }
    if view.destruct {
        view.destruct = fields_window(ui, s, form, "Destructible", "Destructible Object");
    }
}

/// The fields under a member of the record in a window of their own. `false`: it was closed.
fn fields_window(ui: &Ui, s: &mut Session, form: &mut Form, name: &'static str, title: &'static str) -> bool {
    let Some(p) = member(form, name) else { return false };
    let id = egui::Id::new((name, form.form));
    let mut open = !crate::dock::escape(ui.ctx(), id);
    crate::dock::window(ui.ctx(), tl(title)).id(id).default_pos(crate::dock::middle(ui.ctx())).default_size([560.0, 320.0]).open(&mut open).show(ui.ctx(), |ui| {
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_enabled_ui(form.editable, |ui| crate::fields::under(ui, s, form, &p, &[]));
        });
    });
    open
}

/// An array of forms in the subrecord at `path`: a table with the CK's one column.
pub fn ids(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, path: &[u16], label: &'static str) {
    let mut v = form.ids_at(path);
    let was = v.clone();
    let mut sigs: Vec<Sig> = Vec::new();
    let mut key = label;
    if let Some(ValueDef::Array(a)) = sub_def(form.value.def, path).map(|d| &d.value)
        && let ValueDef::Int(IntDef { format: IntFormat::FormId(types), .. }) = a.element
    {
        sigs = types.iter().filter(|t| *t != b"NULL").map(|t| Sig(*t)).collect();
        key = list_id(a.element, label);
    }
    // The schema lets any form be here.
    if sigs.is_empty() && form.sig == Sig(*b"EQUP") {
        (sigs, key) = (vec![form.sig], "EQUP");
    }
    let mut add = None;
    if !view.exact {
        ui.horizontal(|ui| {
            ui.label(tl(label));
            add = (!sigs.is_empty()).then(|| ui.small_button(tl("Add")));
        });
    }
    ids_of(ui, s, view, (key, label), &sigs, &mut v, add);
    if v != was {
        view.note(form.set_ids_at(path, &v));
    }
}

/// The columns of a table of forms of one type; `true`: the editor ID.
fn ids_columns(sigs: &[Sig]) -> &'static [(Col, bool)] {
    use crate::columns::left;
    const TRACKS: &[(Col, bool)] = &[(left("Editor ID", 0.4), true), (left("Type", 0.6), false)];
    const STEPS: &[(Col, bool)] = &[(left("Type", 0.4), false), (left("Editor ID", 0.6), true)];
    const PARENTS: &[(Col, bool)] = &[(left("Parent", 1.0), true)];
    const IDLES: &[(Col, bool)] = &[(left("Idle", 0.5), true), (left("Event Name", 0.5), false)];
    const NAMES: &[(Col, bool)] = &[(left("Editor ID", 1.0), true)];
    match sigs {
        [x] if x.0 == *b"MUST" => TRACKS,
        [x] if x.0 == *b"FSTP" => STEPS,
        [x] if x.0 == *b"EQUP" => PARENTS,
        [x] if x.0 == *b"IDLE" => IDLES,
        _ => NAMES,
    }
}

/// A table of forms: rows are chosen, added, removed, opened and dropped into. The key is that of the forms to choose
/// from, the label that of the chosen row.
pub fn ids_of(ui: &mut Ui, s: &mut Session, view: &mut FormView, (key, label): (&'static str, &'static str), sigs: &[Sig], v: &mut Vec<GlobalId>, add: Option<egui::Response>) {
    let size = if view.exact { ui.available_size() } else { vec2(ui.available_width(), rows_height(v.len())) };
    let row = view.row_of(label);
    let icons = sigs.len() != 1;
    let table = ids_columns(sigs);
    let cols: Vec<Col> = table.iter().map(|c| c.0).collect();
    // The order of keywords says nothing, and the CK sorts them.
    let sort = (sigs == [Sig(*b"KYWD")]).then_some(0);
    let can = Can { new: if sigs.is_empty() { &[] } else { &["Add"] }, delete: true, open: true, sort, ..Can::default() };
    let id = ui.id().with(("ids", label));
    let out = list_box::show(ui, id, size, &cols, v.len(), row, can, &mut |i, c| {
        if !table[c].1 {
            return view.kinds.entry(v[i].0).or_insert_with(|| crate::columns::own_type(s, v[i])).clone().into();
        }
        let name = s.editor_id(v[i]);
        Cell { text: if name.is_empty() { s.describe(v[i]) } else { name }, icon: s.sig_of(v[i]).filter(|_| icons), color: None }
    });
    view.rows.insert(label, out.row);
    if let Some(i) = out.open {
        view.open = Some(v[i]);
    }
    if let Some(i) = out.delete {
        v.remove(i);
    }
    // The game repeats tracks to play them more often.
    let twice = sigs == [Sig(*b"MUST")];
    if let Some(g) = out.dropped.filter(|g| s.sig_of(*g).is_some_and(|x| sigs.contains(&x)) && (twice || !v.contains(g))) {
        v.push(g);
    }
    if !sigs.is_empty() {
        let at = add.unwrap_or_else(|| ui.interact(out.rect.unwrap_or(ui.max_rect()), id.with("under"), Sense::hover()));
        if let Some(g) = choose_new(ui, s, view, key, sigs, &at, out.new.is_some())
            && (twice || !v.contains(&g))
        {
            v.push(g);
        }
    }
}

/// The list of forms to add from: it opens under a button, or under the table from its menu.
pub fn choose_new(ui: &mut Ui, s: &mut Session, view: &mut FormView, key: &'static str, sigs: &[Sig], at: &egui::Response, open: bool) -> Option<GlobalId> {
    let popup = ui.id().with(("add", "picker"));
    if open {
        ui.memory_mut(|m| m.open_popup(popup));
    }
    if !at.clicked() && !ui.memory(|m| m.is_popup_open(popup)) {
        return None;
    }
    let list = view.lists.entry(key).or_insert_with(|| crate::batch::forms(s, sigs));
    picker(ui, "add", at, list.len(), |i| list[i].1.clone(), false).flatten().map(|i| list[i].0)
}

/// The height of a table with so many rows where the window does not say it.
fn rows_height(n: usize) -> f32 {
    26.0 + 17.0 * (n + 1).clamp(4, 9) as f32
}

/// The number in a column of element `i` of a list: a form, a count, a level.
pub fn number(form: &Form, list: &[u16], i: usize, col: (u16, &'static str, &'static str)) -> Option<i64> {
    let (p, _, f) = place(form, list, i, col)?;
    match (f, form.value.get_path(&p)?) {
        (Some(k), Value::Struct(v)) => match v.get(k)? {
            Value::Int(x) => Some(*x),
            _ => None,
        },
        (None, Value::Int(x)) => Some(*x),
        _ => None,
    }
}

/// The same for a field that is not whole.
pub fn real(form: &Form, list: &[u16], i: usize, col: (u16, &'static str, &'static str)) -> Option<f32> {
    let (p, _, f) = place(form, list, i, col)?;
    match (f, form.value.get_path(&p)?) {
        (Some(k), Value::Struct(v)) => match v.get(k)? {
            Value::Float(x) => Some(*x),
            _ => None,
        },
        (None, Value::Float(x)) => Some(*x),
        _ => None,
    }
}

pub fn set_number(form: &mut Form, view: &mut FormView, list: &[u16], i: usize, col: (u16, &'static str, &'static str), x: i64) {
    let Some((p, _, f)) = place(form, list, i, col) else { return };
    let Some(mut v) = value_at(form, &p) else { return };
    match (f, &mut v) {
        (Some(k), Value::Struct(v)) if k < v.len() => v[k] = Value::Int(x),
        (None, v) => *v = Value::Int(x),
        _ => return,
    }
    store(form, view, &p, v);
}

/// The types a column takes, if it is a form.
fn types_of(form: &Form, list: &[u16], col: (u16, &'static str, &'static str)) -> Vec<Sig> {
    match place(form, list, 0, col) {
        Some((_, ValueDef::Int(IntDef { format: IntFormat::FormId(t), .. }), _)) => t.iter().filter(|t| *t != b"NULL").map(|t| Sig(*t)).collect(),
        _ => Vec::new(),
    }
}

/// The text of a column of element `i`.
pub fn text_in(s: &Session, form: &Form, view: &FormView, at: &[u16], i: usize, c: (u16, &'static str, &'static str)) -> String {
    let text = place(form, at, i, c).and_then(|(p, def, f)| {
        let v = form.value.get_path(&p)?;
        match (f, v) {
            (Some(k), Value::Struct(v)) => Some(cell(s, view, def, v.get(k)?)),
            (Some(_), _) => None,
            (None, Value::LStringId(_)) => Some(s.form_text(form, &p)),
            (None, v) => Some(cell(s, view, def, v)),
        }
    });
    text.unwrap_or_default()
}

/// The name of a value of a column.
pub fn name_in(s: &Session, form: &Form, view: &FormView, at: &[u16], c: (u16, &'static str, &'static str), x: i64) -> String {
    place(form, at, 0, c).map_or_else(String::new, |(_, def, _)| cell(s, view, def, &Value::Int(x)))
}

/// The table alone; a new element and a double click open the dialog of the element.
pub fn grid(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List) {
    if let Some(at) = form.list(l.name) {
        grid_at(ui, s, form, view, l, &at);
    }
}

pub fn grid_at(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16]) {
    let (was, before) = ((form.value.element_count(at), view.open), form.clone());
    grid_now(ui, s, form, view, l, at, was, before.clone());
    if let Some(f) = l.sync.filter(|_| before.value.items != form.value.items) {
        f(form, &before, view);
    }
}

#[expect(clippy::too_many_arguments)]
fn grid_now(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16], was: (usize, Option<GlobalId>), before: Form) {
    // What is dropped is only added.
    let carried = egui::DragAndDrop::has_any_payload(ui.ctx());
    let opened = wide_table(ui, s, form, view, l, at, true);
    if !carried && (form.value.element_count(at) > was.0 || opened) {
        view.open = was.1;
        view.element = Some((l.name, Box::new(before)));
    }
    if view.element.as_ref().is_none_or(|e| e.0 != l.name) {
        return;
    }
    let row = view.row_of(l.name);
    if let Some(d) = l.dialog.filter(|_| row < form.value.element_count(at)).map(|d| d(&element(form, at, row))) {
        dialog_now(ui, s, form, view, l.name, d, was.1);
        return;
    }
    let (exact, mut end) = (std::mem::replace(&mut view.exact, false), None);
    let editable = form.editable;
    let shut = crate::look::dialog_of(ui.ctx(), "element", tl(l.label), None, |ui| {
        egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
            ui.add_enabled_ui(editable && row < form.value.element_count(at), |ui| {
                egui::Grid::new("element").num_columns(2).show(ui, |ui| {
                    for c in l.cols {
                        ui.label(tl(c.2));
                        ui.horizontal(|ui| element_field(ui, s, form, view, at, row, *c));
                        ui.end_row();
                    }
                });
                more(ui, s, form, view, l, at, row);
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("OK").clicked() {
                end = Some(true);
            }
            if ui.button(tl("Cancel")).clicked() {
                end = Some(false);
            }
        });
    });
    view.exact = exact;
    // A form opened from the dialog is another window: this one would cover it.
    finish(form, view, end.or(shut.then_some(false)).or((view.open != was.1).then_some(true)));
}

/// Open the dialog `key` of a window: Cancel gives back the form as it is now.
pub fn dialog_begin(form: &Form, view: &mut FormView, key: &'static str) {
    view.element = Some((key, Box::new(form.clone())));
}

/// Draw the dialog `key` while it is open. A form `open` before this frame does not close it.
pub fn dialog_now(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, key: &'static str, d: Dialog, open: Option<GlobalId>) {
    if view.element.as_ref().is_none_or(|e| e.0 != key) {
        return;
    }
    let mut end = None;
    let exact = std::mem::replace(&mut view.exact, true);
    let shut = crate::look::dialog_of(ui.ctx(), "element", tl(d.title), Some(Vec2::from(d.size) * UNIT), |ui| {
        placed(ui, s, form, view, d.at);
        // Its own buttons, not those of the window of the form.
        end = view.press.take().map(|p| p == Push::Ok);
    });
    view.exact = exact;
    finish(form, view, end.or(shut.then_some(false)).or((view.open != open).then_some(true)));
}

/// Close the dialog of an element: with its changes or without them.
fn finish(form: &mut Form, view: &mut FormView, end: Option<bool>) {
    match end {
        Some(true) => view.element = None,
        Some(false) => {
            if let Some((_, was)) = view.element.take() {
                *form = *was;
            }
        }
        None => {}
    }
}

/// The table in the place it has. `dialog`: a double click opens the element, not the form in it; whether there was one.
fn wide_table(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16], dialog: bool) -> bool {
    let size = ui.available_size();
    let sum: f32 = l.table.iter().map(|c| c.0.share).sum();
    if sum > 1.01 {
        // Wider than its place, as in the CK.
        egui::ScrollArea::horizontal().id_salt(l.name).auto_shrink([false, false]).show(ui, |ui| {
            let height = ui.available_height() - ui.spacing().scroll.bar_width - 2.0;
            table_of(ui, s, form, view, l, at, vec2(size.x * sum, height), dialog)
        }).inner
    } else {
        table_of(ui, s, form, view, l, at, size, dialog)
    }
}

/// The picture of an icon, read again when the path changes.
pub fn picture(ui: &mut Ui, s: &Session, form: &Form, view: &mut FormView, sig: S4, path: &[u16]) {
    let file = if form.value.get_path(path).is_some() { s.form_text(form, path) } else { String::new() };
    picture_of(ui, s, view, sig, file);
}

/// The same by the path of the file from Textures; the key tells the pictures of a window apart.
pub fn picture_of(ui: &mut Ui, s: &Session, view: &mut FormView, sig: S4, file: String) {
    let rect = ui.max_rect();
    ui.painter().rect(rect, 0.0, ui.visuals().extreme_bg_color, frame(ui), egui::StrokeKind::Inside);
    if file.is_empty() {
        return;
    }
    if view.pictures.get(sig).is_none_or(|p| p.0 != file) {
        let image = s.fs.read(&format!("textures/{file}")).ok().flatten().and_then(|b| crate::look::dds(&b, 128));
        let t = image.map(|i| ui.ctx().load_texture("icon", i, egui::TextureOptions::LINEAR));
        view.pictures.insert(sig, (file.clone(), t));
    }
    match &view.pictures[sig].1 {
        Some(t) => {
            let size = t.size_vec2();
            let fit = size * ((rect.width() - 2.0) / size.x).min((rect.height() - 2.0) / size.y);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(t.id(), Rect::from_center_size(rect.center(), fit), uv, egui::Color32::WHITE);
        }
        None => label_in(ui, rect, "?", Align::Center),
    }
    ui.interact(rect, ui.id().with("picture"), Sense::hover()).on_hover_text(file);
}

/// A control drawn by the code of another one.
pub fn draw(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, w: &'static W) {
    widget(ui, s, form, view, w);
}

/// The table of a list: rows are chosen, added, removed, opened and dropped into.
pub fn list_table(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16], size: Vec2) {
    table_of(ui, s, form, view, l, at, size, false);
}

/// The same; whether a row was double-clicked, which then does not open the form in it.
pub fn list_opened(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16]) -> bool {
    wide_table(ui, s, form, view, l, at, true)
}

#[expect(clippy::too_many_arguments)]
fn table_of(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16], size: Vec2, dialog: bool) -> bool {
    let n = form.value.element_count(at);
    let row = view.row_in(l.name, n);
    let plain: Vec<(Col, Show)>;
    let table: &[(Col, Show)] = if l.table.is_empty() {
        // A form's name is longer than a number.
        let wide = |c: &(u16, &'static str, &'static str)| if types_of(form, at, *c).is_empty() { 1.0 } else { 2.0 };
        let sum: f32 = l.cols.iter().map(wide).sum();
        plain = l.cols.iter().enumerate().map(|(k, c)| (Col { title: c.2, share: wide(c) / sum, center: false }, if wide(c) > 1.0 { Show::Form(k) } else { Show::Field(k) })).collect();
        &plain
    } else {
        l.table
    };
    // A wide table has got its whole width already.
    let whole = table.iter().map(|t| t.0.share).sum::<f32>().max(1.0);
    let cols: Vec<Col> = table.iter().map(|t| Col { share: t.0.share / whole, ..t.0 }).collect();
    let kinds: &'static [&'static str] = if l.kinds.is_empty() { &["New"] } else { l.kinds };
    let key = l.cols.iter().copied().find(|c| !types_of(form, at, *c).is_empty());
    let can = Can { new: kinds, delete: true, open: dialog || key.is_some(), sort: l.sort.map(|c| if form.sig == Sig(*b"COBJ") { 0 } else { c }), shift: l.seat == Seat::Here, ..Can::default() };
    let id = ui.id().with(("table", l.name));
    let out = {
        let (s, form, view) = (&*s, &*form, &*view);
        list_box::show(ui, id, size, &cols, n, row, can, &mut |i, c| match table[c].1 {
            Show::Field(k) => text_in(s, form, view, at, i, l.cols[k]).into(),
            Show::Form(k) => {
                let icon = number(form, at, i, l.cols[k]).filter(|x| *x != 0).and_then(|x| s.sig_of(GlobalId(x as u32)));
                Cell { text: text_in(s, form, view, at, i, l.cols[k]), icon, color: None }
            }
            Show::With(f) => f(s, form, at, i).into(),
        })
    };
    let mut next = out.row;
    if let (Some(i), Some(c), false) = (out.open, key, dialog) {
        view.open = number(form, at, i, c).filter(|x| *x != 0).map(|x| GlobalId(x as u32));
    }
    if let Some(i) = out.delete {
        view.note(form.value.remove_member(&[at, &[i as u16]].concat()));
        next = i.min(n.saturating_sub(2));
    }
    let fits = |g: GlobalId, form: &Form| {
        key.filter(|c| s.sig_of(g).is_some_and(|x| types_of(form, at, *c).contains(&x))).filter(|_| l.fits.is_none_or(|f| f(s, form, at, g)))
    };
    let dropped = out.dropped.and_then(|g| Some((g, fits(g, form)?)));
    if let Some(k) = out.new.or(dropped.map(|_| 0)) {
        let i = make(s, form, view, l, at, k, (row < n).then_some(row));
        if let Some((g, c)) = dropped {
            set_number(form, view, at, i, c, i64::from(g.0));
            if l.like
                && let Some(c) = l.cols.iter().find(|c| c.1 == "Count")
            {
                set_number(form, view, at, i, *c, 1);
            }
        }
        next = i;
    }
    if let Some(down) = out.shift.filter(|_| next < n) {
        let to = if down { Some(next + 1).filter(|x| *x < n) } else { next.checked_sub(1) };
        if let Some(to) = to {
            form.swap_elements(at, next.min(to));
            next = to;
        }
    }
    view.rows.insert(l.name, next);
    dialog && out.open.is_some()
}

/// A new element; in a list of items it is the chosen one again, or the first form there is, as the CK does. Its place.
pub fn make(s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16], kind: usize, from: Option<usize>) -> usize {
    let n = form.value.element_count(at);
    let r = grow(form, l, at, kind);
    let made = r.is_ok();
    view.note(r);
    if !made {
        return n;
    }
    if let Some(i) = from.filter(|_| l.seat != Seat::End) {
        if l.seat == Seat::After {
            form.copy_element(at, i, n);
        }
        let to = if l.seat == Seat::After { i + 1 } else { i };
        for k in (to..n).rev() {
            form.swap_elements(at, k);
        }
        return to;
    }
    if !l.like {
        return n;
    }
    for &c in l.cols {
        let x = match from {
            Some(i) => number(form, at, i, c),
            None => match types_of(form, at, c) {
                t if t.is_empty() => Some(1),
                t => {
                    let key = place(form, at, 0, c).map_or(c.2, |p| list_id(p.1, c.2));
                    view.lists.entry(key).or_insert_with(|| crate::batch::forms(s, &t)).first().map(|f| i64::from(f.0.0))
                }
            },
        };
        if let Some(x) = x {
            set_number(form, view, at, n, c, x);
        }
    }
    n
}

/// What a cell of a list shows.
pub fn cell(s: &Session, view: &FormView, def: &ValueDef, v: &Value) -> String {
    match (def, v) {
        (_, Value::Float(f)) => f.to_string(),
        (ValueDef::Int(d), Value::Int(x)) => match d.format {
            IntFormat::Enum(e) => e.name_of(*x).map_or_else(|| x.to_string(), |n| ck_value(e, *x, n).to_string()),
            IntFormat::Flags(f) => f.names.iter().filter(|(b, _)| *x >> b & 1 == 1).map(|(_, n)| *n).collect::<Vec<_>>().join(", "),
            IntFormat::FormId(_) if *x == 0 => String::new(),
            IntFormat::FormId(_) => {
                let g = GlobalId(*x as u32);
                let name = s.editor_id(g);
                if name.is_empty() { s.describe(g) } else { name }
            }
            _ if is_alias(view, d) => alias_name(view, *x),
            _ => x.to_string(),
        },
        (_, Value::Str(b)) => s.encoding.decode(b),
        _ => String::new(),
    }
}

/// The path of a member of the record by its name.
pub fn member(form: &Form, name: &str) -> Option<Path> {
    form.value.def.members.iter().position(|m| m.name() == name).map(|i| vec![i as u16])
}

/// The list of conditions in the group at `path`, not looking into other lists.
pub fn conditions_in(form: &Form, path: Path) -> Option<Path> {
    let members = match member_at(form.value.def, &path)? {
        MemberDef::Array(a) => {
            return matches!(a.element, MemberDef::Struct(d) if d.name == "Condition").then_some(path);
        }
        MemberDef::Struct(d) => d.members,
        MemberDef::Union(d) => d.members,
        MemberDef::Sub(_) => return None,
    };
    (0..members.len() as u16).find_map(|i| conditions_in(form, [&path[..], &[i]].concat()))
}

/// The path of a member by its name inside the group at `path`.
pub fn inside(form: &Form, path: &[u16], name: &str) -> Option<Path> {
    let Some(MemberDef::Struct(d)) = member_at(form.value.def, path) else { return None };
    d.members.iter().position(|m| m.name() == name).map(|i| [path, &[i as u16]].concat())
}

/// The conditions of a member of the group at `path`, by its name.
pub fn conds_inside(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, path: &[u16], name: &str) {
    if let Some(p) = inside(form, path, name).and_then(|p| conditions_in(form, p)) {
        view.conditions(ui, s, form, &p);
    }
}

/// What a union holds, the value itself otherwise.
pub fn open<'v>(def: &'static ValueDef, v: &'v mut Value) -> Option<(&'static ValueDef, &'v mut Value)> {
    match (def, v) {
        (ValueDef::Union(d), Value::Union(i, x)) => open(d.variants.get(*i as usize)?, x),
        (d, v) => Some((d, v)),
    }
}

/// The parts of a colour, whole numbers or fractions of 1.
pub fn rgb_of(c: &[Value]) -> [u8; 3] {
    let part = |k: usize| match c.get(k) {
        Some(Value::Int(x)) => *x as u8,
        Some(Value::Float(x)) => to_byte(*x),
        _ => 0,
    };
    [part(0), part(1), part(2)]
}

/// Only the parts that differ are written: a fraction is not rounded because another one has changed.
pub fn set_rgb(c: &mut [Value], to: [u8; 3]) {
    let was = rgb_of(c);
    for (k, v) in c.iter_mut().take(3).enumerate().filter(|(k, _)| was[*k] != to[*k]) {
        match v {
            Value::Float(x) => *x = f32::from(to[k]) / 255.0,
            v => *v = Value::Int(i64::from(to[k])),
        }
    }
}

pub fn to_byte(x: f32) -> u8 {
    (x * 255.0).round().clamp(0.0, 255.0) as u8
}

pub fn colour(ui: &mut Ui, c: &mut [Value], hint: &'static str) -> bool {
    let mut rgb = rgb_of(c);
    let r = ui.color_edit_button_srgb(&mut rgb).on_hover_text(hint).changed();
    if r {
        set_rgb(c, rgb);
    }
    r
}

/// The button that chooses a colour; the new one.
pub fn pick(ui: &mut Ui, rgb: [u8; 3]) -> Option<[u8; 3]> {
    // The narrow buttons of the CK say only `Select`.
    let r = button(ui, tl(if ui.available_width() < 50.0 * UNIT.x { "Select" } else { "Select Color" }));
    let id = r.id.with("colour");
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let to = egui::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        let mut c = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        ui.spacing_mut().slider_width = 200.0;
        egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque).then_some([c.r(), c.g(), c.b()])
    });
    to.flatten()
}

pub fn pick_in(ui: &mut Ui, v: &mut Value) -> bool {
    let Value::Struct(c) = v else { return false };
    let to = pick(ui, rgb_of(c));
    if let Some(to) = to {
        set_rgb(c, to);
    }
    to.is_some()
}

/// A fraction of 1 as the CK shows the parts of such a colour: from 0 to 255.
fn byte(ui: &mut Ui, v: &mut Value) -> bool {
    let Value::Float(x) = v else { return false };
    let mut b = to_byte(*x);
    let changed = ui.add(DragValue::new(&mut b)).changed();
    if changed {
        *x = f32::from(b) / 255.0;
    }
    changed
}

/// Element `i` of a list; of an element of several kinds (aliases), the kind it is.
pub fn element(form: &Form, list: &[u16], i: usize) -> Path {
    let mut p = [list, &[i as u16]].concat();
    if matches!(member_at(form.value.def, &p), Some(MemberDef::Union(_))) {
        let mut here = form.value.items.iter().filter_map(|it| it.path().filter(|q| q.len() > p.len() && q.starts_with(&p)));
        let kind = here.next().map_or(0, |q| q[p.len()]);
        p.push(kind);
    }
    p
}

/// The path, the definition and the number of the field of a column in element `i`.
fn place(form: &Form, list: &[u16], i: usize, (k, field, _): (u16, &'static str, &'static str)) -> Option<(Path, &'static ValueDef, Option<usize>)> {
    // An element is one subrecord or a group of them.
    let mut path = element(form, list, i);
    if matches!(member_at(form.value.def, &path), Some(MemberDef::Struct(_))) {
        path.push(k);
    }
    // The key of an element may be a group itself (CNTO with COED beside it).
    if matches!(member_at(form.value.def, &path), Some(MemberDef::Struct(_))) {
        path.push(0);
    }
    if field.is_empty() {
        let def = &sub_def(form.value.def, &path)?.value;
        return Some((path, def, None));
    }
    let def = &sub_def(form.value.def, &path)?.value;
    let ValueDef::Struct(d) = def else { return None };
    // Two fields may have one name in the schema: `#` and the number.
    let n = match field.strip_prefix('#') {
        Some(n) => n.parse().ok().filter(|n| *n < d.fields.len())?,
        None => d.fields.iter().position(|f| f.name() == field)?,
    };
    Some((path, &d.fields[n], Some(n)))
}

pub fn list(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16]) {
    let was = l.sync.map(|f| (f, form.clone()));
    list_now(ui, s, form, view, l, at);
    if let Some((f, was)) = was
        && was.value.items != form.value.items
    {
        f(form, &was, view);
    }
}

/// A new element at the end of a list, of kind `k` if there are several.
fn grow(form: &mut Form, l: &List, at: &[u16], k: usize) -> openck_model::Result<Path> {
    let n = form.value.element_count(at) as u16;
    let several = matches!(member_at(form.value.def, &[at, &[n]].concat()), Some(MemberDef::Union(_)));
    form.value.add(&match several {
        true => openck_model::Addable::Member([at, &[n, k as u16]].concat()),
        false => openck_model::Addable::Element(at.to_vec()),
    })?;
    let el = element(form, at, n as usize);
    if let Some(f) = l.new {
        f(form, &el, k);
    }
    Ok(el)
}

/// The editor of a column of element `row`.
fn element_field(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, at: &[u16], row: usize, c: (u16, &'static str, &'static str)) {
    let Some((p, def, f)) = place(form, at, row, c) else { return };
    if f.is_none() && matches!(def, ValueDef::String(_) | ValueDef::LString(_)) {
        let long = matches!(def, ValueDef::LString(_));
        if view.exact {
            return text(ui, s, form, view, &p, if ui.available_height() > 30.0 { 2 } else { 1 });
        }
        ui.scope(|ui| {
            ui.set_width(if long { 420.0 } else { 240.0 });
            text(ui, s, form, view, &p, if long { 2 } else { 1 });
        });
        return;
    }
    let Some(mut v) = value_at(form, &p) else { return };
    let changed = match (f, &mut v) {
        (Some(k), Value::Struct(x)) => x.get_mut(k).is_some_and(|x| value(ui, s, view, list_id(def, c.2), def, x)),
        (None, x) => value(ui, s, view, list_id(def, c.2), def, x),
        _ => false,
    };
    if changed {
        store(form, view, &p, v);
    }
}

/// What an element has besides its columns.
fn more(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16], next: usize) {
    if let Some(k) = l.conds {
        ui.label(tl("Conditions"));
        let p = [&element(form, at, next)[..], &[k]].concat();
        view.conditions(ui, s, form, &p);
    }
    let el = element(form, at, next);
    if let Some(f) = l.extra {
        f(ui, s, form, view, &el);
    }
    let mut shown: Vec<Path> = Vec::new();
    for x in l.sub {
        let members = match member_at(form.value.def, &el) {
            Some(MemberDef::Struct(d)) => d.members,
            _ => &[],
        };
        if let Some(k) = members.iter().position(|m| m.name() == x.name) {
            let p = [&el[..], &[k as u16]].concat();
            list(ui, s, form, view, x, &p);
            shown.push(p);
        }
    }
    if l.rest {
        let conds = conditions_in(form, el.clone());
        if let Some(p) = &conds {
            ui.label(tl("Conditions"));
            view.conditions(ui, s, form, p);
        }
        shown.extend(conds);
        // The kind of the element is part of it: what may be added is asked of the element.
        let whole = [at, &[next as u16]].concat();
        crate::fields::under(ui, s, form, &whole, &shown);
    }
}

fn list_now(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List, at: &[u16]) {
    ui.push_id(l.name, |ui| {
        ui.horizontal(|ui| {
            ui.label(tl(l.label));
            let n = form.value.element_count(at);
            let row = view.row_in(l.name, n);
            let kinds = if l.kinds.is_empty() { &["New"] } else { l.kinds };
            for (k, t) in kinds.iter().enumerate() {
                if ui.small_button(tl(t)).clicked() {
                    let i = make(s, form, view, l, at, k, (row < n).then_some(row));
                    view.rows.insert(l.name, i);
                }
            }
            if ui.add_enabled(row < n, egui::Button::new(tl("Delete")).small()).clicked() {
                view.note(form.value.remove_member(&[at, &[row as u16]].concat()));
                view.rows.insert(l.name, row.min(n.saturating_sub(2)));
            }
        });
        let size = vec2(ui.available_width(), rows_height(form.value.element_count(at)));
        list_table(ui, s, form, view, l, at, size);
        let n = form.value.element_count(at);
        let next = view.row_of(l.name);
        if next < n {
            ui.push_id(("element", next), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for c in l.cols {
                        ui.label(tl(c.2));
                        element_field(ui, s, form, view, at, next, *c);
                    }
                });
                more(ui, s, form, view, l, at, next);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forms::LAYOUTS;
    use openck_session::{Active, OpenOptions};

    #[test]
    fn plain_numbers() {
        assert_eq!([0.0, -250.0, 100.0, 1.25].map(plain), ["0", "-250", "100", "1.25"]);
    }

    fn walk(ws: &'static [W], f: &mut dyn FnMut(&'static W)) {
        for w in ws {
            f(w);
            match w {
                W::When(_, x) | W::From(_, x) | W::Lit(_, x) | W::Blank(_, x) | W::Attack(x) => walk(std::slice::from_ref(*x), f),
                W::Place(x) => x.iter().for_each(|a| walk(std::slice::from_ref(&a.1), f)),
                W::Tabs(x) => x.iter().flat_map(|p| p.cols).for_each(|c| walk(c, f)),
                _ => {}
            }
        }
    }

    /// The tabs, wherever they stand.
    fn pages(l: &'static Layout) -> &'static [Page] {
        all(l).into_iter().find_map(|w| if let W::Tabs(p) = w { Some(*p) } else { None }).unwrap_or(l.pages)
    }

    fn all(l: &'static Layout) -> Vec<&'static W> {
        let mut v = Vec::new();
        for ws in l.top.iter().chain(l.pages.iter().flat_map(|p| p.cols)) {
            walk(ws, &mut |w| v.push(w));
        }
        v
    }

    /// Another model: its own textures are counted and nothing replaces them, on a field and in a list alike.
    #[test]
    fn a_new_model_is_counted() {
        use crate::made_game::{folder, game, rec};
        let set = rec(b"TXST", 0x801, "Set", vec![]);
        let swaps = [&1u32.to_le_bytes()[..], &4u32.to_le_bytes(), b"Leaf", &0x801u32.to_le_bytes(), &0u32.to_le_bytes()].concat();
        let model = |f: &[u8; 4]| (*f, b"old.nif\0".to_vec());
        let (path, old, new) = (model(b"MODL"), vec![0u8; 12], swaps);
        let stat = rec(b"STAT", 0x802, "Thing", vec![(&path.0, path.1.clone()), (b"MODT", old.clone()), (b"MODS", new)]);
        // The files of the folder are listed when the game is opened.
        let meshes = folder("new-model").join("Data").join("meshes");
        std::fs::create_dir_all(&meshes).unwrap();
        std::fs::write(meshes.join("door.nif"), openck_testdata::door()).unwrap();
        let s = game("new-model", vec![set, stat]);
        let g = GlobalId(0x802);
        let mut view = FormView::default();
        let made = s.texture_list(b"Door.nif\0").expect("the model is read");
        assert_eq!((s.texture_list(b"none.nif\0"), s.texture_list(b"door.txt\0")), (None, None));

        let mut form = s.open_form(g).unwrap();
        assert_eq!(form.alternates(b"MODS").len(), 1);
        form.set_bytes(b"MODL", Some(b"door.nif\0")).unwrap();
        new_model(&s, &mut form, &mut view, b"MODL", b"MODT");
        assert_eq!((form.bytes(b"MODT"), form.alternates(b"MODS").len()), (Some(made.clone()), 0));

        let mut form = s.open_form(g).unwrap();
        let at = form.path(b"MODL").unwrap();
        form.set_bytes_at(&at, b"door.nif\0").unwrap();
        old_model(&s, &mut form, &at);
        assert_eq!((form.bytes(b"MODT"), form.alternates(b"MODS").len()), (Some(made), 0));
        // Of a model that is not there nothing is said.
        form.set_bytes_at(&at, b"none.nif\0").unwrap();
        old_model(&s, &mut form, &at);
        assert_eq!(form.bytes(b"MODT"), None);
        std::fs::remove_dir_all(folder("new-model")).ok();
    }

    /// The columns, the conditions and the inner lists of a list are in the schema.
    fn whole(form: &Form, l: &List, at: &[u16]) -> bool {
        let el = element(form, at, 0);
        let conds = |k| conditions_in(form, [&el[..], &[k]].concat()).is_some();
        l.cols.iter().all(|c| place(form, at, 0, *c).is_some())
            && l.conds.is_none_or(conds)
            && l.sub.iter().all(|x| {
                let Some(MemberDef::Struct(d)) = member_at(form.value.def, &el) else { return false };
                d.members.iter().position(|m| m.name() == x.name).is_some_and(|k| whole(form, x, &[&el[..], &[k as u16]].concat()))
            })
    }

    /// The place a control of [`W::In`] was given has what it edits.
    fn suits(form: &Form, p: &[u16], field: &str, what: What) -> bool {
        let sub = sub_def(form.value.def, p);
        match what {
            What::List(l) | What::Grid(l) => matches!(member_at(form.value.def, p), Some(MemberDef::Array(_))) && whole(form, l, p),
            What::Conds => matches!(member_at(form.value.def, p), Some(MemberDef::Array(a)) if matches!(a.element, MemberDef::Struct(d) if d.name == "Condition")),
            What::Text(_) | What::File(..) | What::Browse(..) | What::Picture(_) => sub.is_some_and(|d| matches!(d.value, ValueDef::String(_) | ValueDef::LString(_))),
            What::Forms => sub.is_some_and(|d| matches!(d.value, ValueDef::Array(_))),
            What::Value => value_at(form, p).zip(sub).is_some_and(|(mut v, d)| dig(&d.value, &mut v, field).is_some()),
            What::Byte => value_at(form, p).zip(sub).is_some_and(|(mut v, d)| matches!(dig(&d.value, &mut v, field), Some((_, Value::Float(_))))),
            What::Swatch | What::Pick => value_at(form, p).zip(sub).is_some_and(|(mut v, d)| matches!(dig(&d.value, &mut v, field), Some((_, Value::Struct(_))))),
            What::Bit(_) | What::Is(_) => value_at(form, p).zip(sub).is_some_and(|(mut v, d)| matches!(dig(&d.value, &mut v, field), Some((_, Value::Int(_))))),
        }
    }

    /// A widget whose subrecord or field the schema does not have would silently draw nothing.
    #[test]
    fn every_widget_has_its_field() {
        let mut bad = Vec::new();
        for l in LAYOUTS {
            let def = openck_defs::record(*l.sig).unwrap();
            // An empty record of the type.
            let form = Form {
                form: GlobalId(0x800),
                sig: Sig(*l.sig),
                source: 0,
                value: openck_model::RecordValue { def, ctx: openck_model::Context { localized: false, form_version: 44 }, items: Vec::new() },
                original: openck_model::RecordValue { def, ctx: openck_model::Context { localized: false, form_version: 44 }, items: Vec::new() },
                editable: true,
                flags: 0,
                flags_was: 0,
            };
            for w in all(l) {
                let name = String::from_utf8_lossy(l.sig).into_owned();
                let field = |sig: S4, field: &str| {
                    let def = form.path(sig).and_then(|p| sub_def(form.value.def, &p)).map(|d| &d.value);
                    def.is_some_and(|d| match d {
                        // An old layout of the structure may be the first one.
                        ValueDef::Union(u) => u.variants.iter().any(|d| dig(d, &mut zero_value(d, &form.value.ctx), field).is_some()),
                        d => dig(d, &mut zero_value(d, &form.value.ctx), field).is_some(),
                    })
                };
                let ok = match *w {
                    W::T(s, ..) | W::V(s, _) | W::Icon(s, _) | W::Ids(s, _) => form.path(s).is_some(),
                    W::Model(s, i, _) => form.path(s).is_some() && form.path(i).is_some(),
                    W::F(s, f, _) | W::B(s, f, ..) | W::Not(s, f, ..) | W::Color(s, f, _) => field(s, f),
                    W::Sound(s, _) | W::Browse(s) => form.path(s).is_some(),
                    W::Edit(s, i, _) => form.path(s).is_some() && form.path(i).is_some(),
                    W::Unless(s, ..) => field(s, ""),
                    W::El(x, _) | W::Grid(x) | W::Rows(x) | W::Shift(x, _) | W::New(x) => form.list(x.name).is_some_and(|p| whole(&form, x, &p)),
                    W::Slide(s, f) | W::Mult(s, f) | W::Track(s, f, ..) | W::Pick(s, f) | W::Byte(s, f) | W::Heard(s, f, _) | W::One(s, f, ..) => field(s, f),
                    W::Picture(s) | W::Move(s, ..) => form.path(s).is_some(),
                    W::In(at, _, what) => at(&form, &FormView::default()).is_none_or(|(p, f)| suits(&form, &p, f, what)),
                    W::Destruct => member(&form, "Destructible").is_some(),
                    W::Conds => form.list("Conditions").is_some(),
                    W::CondsOf(x) => member(&form, x).and_then(|p| conditions_in(&form, p)).is_some(),
                    W::Under(x, _) => member(&form, x).is_some(),
                    _ => true,
                };
                if !ok {
                    bad.push(format!("{name}: {} {:?}", label_of(w), name_of(w).0.escape_ascii().to_string()));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// A short `DATA` of an old impact: its missing fields are shown as zeros and written with the first edit of them.
    #[test]
    fn short_structures_grow_when_edited() {
        use crate::made_game::{folder, game, rec};
        let s = game("short", vec![rec(b"IPCT", 0x801, "I", vec![(b"DATA", vec![1; 16])])]);
        let mut form = s.open_form(GlobalId(0x801)).unwrap();
        let mut view = FormView::default();
        assert_eq!(int_at(&form, &form.path(b"DATA").unwrap(), "Impact Result"), Some(0));
        let set = |form: &mut Form, view: &mut FormView, name, to| {
            change(form, view, b"DATA", name, |v| {
                *v = Value::Int(to);
                true
            });
        };
        set(&mut form, &mut view, "Effect - Orientation", 2);
        assert_eq!(form.bytes(b"DATA").unwrap().len(), 16);
        set(&mut form, &mut view, "Impact Result", 3);
        assert_eq!(form.bytes(b"DATA").unwrap().len(), 24);
        assert_eq!(int_at(&form, &form.path(b"DATA").unwrap(), "Impact Result"), Some(3));
        std::fs::remove_dir_all(folder("short")).ok();
    }

    /// What a record lacks is shown as in the CK, and is not written until it is changed.
    #[test]
    fn missing_fields_are_shown_as_in_the_ck() {
        use crate::made_game::{folder, game, rec};
        let s = game("unset", vec![rec(b"SPGD", 0x801, "P", vec![(b"DATA", vec![0; 40])]), rec(b"IPCT", 0x802, "I", vec![(b"DATA", vec![0; 24])])]);
        let mut view = FormView::default();
        let mut form = s.open_form(GlobalId(0x801)).unwrap();
        let at = form.path(b"DATA").unwrap();
        assert_eq!((int_at(&form, &at, "Box Size"), float_at(&form, &at, "Particle Density"), float_at(&form, &at, "Gravity Velocity")), (Some(4096), Some(1.0), Some(0.0)));
        let set = |form: &mut Form, view: &mut FormView, name, to| {
            change(form, view, b"DATA", name, |v| {
                *v = to;
                true
            });
        };
        set(&mut form, &mut view, "Gravity Velocity", Value::Float(2.0));
        assert_eq!(form.bytes(b"DATA").unwrap().len(), 40);
        set(&mut form, &mut view, "Box Size", Value::Int(0));
        assert_eq!(form.bytes(b"DATA").unwrap()[40..], [&[0; 4][..], &1.0f32.to_le_bytes()].concat());
        let form = s.open_form(GlobalId(0x802)).unwrap();
        let at = form.path(b"DODT").unwrap();
        assert_eq!((float_at(&form, &at, "Max Width"), int_at(&form, &at, "Color>Red"), int_at(&form, &at, "Flags")), (Some(32.0), Some(255), Some(0)));
        std::fs::remove_dir_all(folder("unset")).ok();
    }

    /// [`W::V`] is for a subrecord of one value: of a structure it shows nothing to edit.
    #[test]
    fn single_values_are_not_structures() {
        for l in LAYOUTS {
            // What lies in a cell or a topic cannot be made alone.
            if crate::categories::place(Sig(*l.sig)).is_none() {
                continue;
            }
            let s = crate::made_game::game("single", vec![crate::made_game::rec(l.sig, 0x801, "X", vec![])]);
            let form = s.open_form(GlobalId(0x801)).unwrap();
            for w in all(l) {
                if let W::V(sig, label) = w
                    && let Some(d) = form.path(sig).and_then(|p| sub_def(form.value.def, &p))
                {
                    assert!(!matches!(d.value, ValueDef::Struct(_)), "{} {label}", Sig(*l.sig));
                }
            }
        }
        std::fs::remove_dir_all(crate::made_game::folder("single")).ok();
    }

    #[test]
    fn every_label_is_translated() {
        let mut bad = std::collections::BTreeSet::new();
        for l in LAYOUTS {
            let mut ws = all(l);
            if l.sig == b"QUST" {
                for d in ALIAS_DIALOGS {
                    walk(std::slice::from_ref(d.at), &mut |w| ws.push(w));
                }
            }
            for w in ws {
                let mut names = vec![label_of(w)];
                if let W::Grid(x) | W::Rows(x) | W::In(_, _, What::List(x) | What::Grid(x)) = w {
                    for x in std::iter::once(*x).chain(x.sub) {
                        names.push(x.label);
                        names.extend(x.kinds);
                        names.extend(x.cols.iter().map(|c| c.2));
                        names.extend(x.table.iter().map(|c| c.0.title));
                    }
                }
                bad.extend(names.into_iter().filter(|t| !matches!(*t, "" | "ID") && !crate::i18n::has(t)));
            }
            bad.extend(pages(l).iter().map(|p| p.name).filter(|t| !crate::i18n::has(t)));
        }
        assert!(bad.is_empty(), "{}", bad.into_iter().collect::<Vec<_>>().join("|"));
    }

    const ALIAS_DIALOGS: [Dialog; 2] = [crate::quest_dialogs::REFERENCE_ALIAS, crate::quest_dialogs::LOCATION_ALIAS];

    /// The dialogs of the aliases of the game: every control has its place, drawing changes nothing, a value is written
    /// back as it was.
    #[test]
    fn dialogs_of_aliases_0() {
        dialogs_of_aliases(None);
    }

    #[test]
    fn dialogs_of_aliases_1() {
        dialogs_of_aliases(Some(0));
    }

    #[test]
    fn dialogs_of_aliases_2() {
        dialogs_of_aliases(Some(9));
    }

    /// `None`: where the controls lie, for all quests; `Some`: the pictures and the values, for a part of them.
    fn dialogs_of_aliases(part: Option<usize>) {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-editor-test.esp".into()),
        })
        .unwrap();
        let ctx = egui::Context::default();
        let list = &crate::quest::ALIASES;
        let (mut n, mut seen) = (0, std::collections::HashMap::new());
        for (q, g) in s.forms_of(Sig(*b"QUST")).into_iter().enumerate() {
            if part.is_some_and(|p| q % 18 != p) {
                continue;
            }
            let mut f = s.open_form(g).unwrap();
            let at = f.list(list.name).unwrap();
            for row in 0..f.value.element_count(&at) {
                let mut view = FormView::default();
                view.page = 3;
                view.rows.insert(list.name, row);
                view.rows.insert(crate::item_list::ITEMS.name, 0);
                let drawn = part.is_some();
                if drawn && row % 3 != 0 {
                    continue;
                }
                let location = element(&f, &at, row)[at.len() + 1] == 1;
                // Some kinds are rare: the places are asked of all, the pictures of a part.
                if drawn {
                    view.element = Some((list.name, std::boxed::Box::new(f.clone())));
                    // The tables of the dialog with nothing chosen, then with the first rows.
                    for _ in 0..2 {
                        let _ = ctx.run(egui::RawInput::default(), |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| show(ui, &mut s, &mut f, &mut view, &crate::quest_dialogs::QUEST));
                        });
                        if !view.choose_first() {
                            break;
                        }
                    }
                    assert!(!f.is_changed() && view.element.is_some(), "{} {row}", s.describe(g));
                    n += 1;
                }
                let mut ws = Vec::new();
                walk(std::slice::from_ref(ALIAS_DIALOGS[usize::from(location)].at), &mut |w| ws.push(w));
                for (i, w) in ws.into_iter().enumerate() {
                    let W::In(at, name, what) = *w else { continue };
                    if !drawn && seen.get(&(location, i, name)) == Some(&true) {
                        continue;
                    }
                    let there = at(&f, &view);
                    *seen.entry((location, i, name)).or_insert(false) |= there.is_some();
                    assert!(there.as_ref().is_none_or(|(p, x)| suits(&f, p, x, what)), "{} {row}: {i} {name}", s.describe(g));
                    if let (Some((p, _)), What::Value | What::Bit(_) | What::Is(_)) = (there, what)
                        && f.value.get_path(&p).is_some()
                        && let Some(v) = value_at(&f, &p)
                    {
                        store(&mut f, &mut view, &p, v);
                        assert!(!f.is_changed(), "{} {row}: {i} {name}", s.describe(g));
                    }
                }
            }
        }
        eprintln!("диалогов алиасов отрисовано {n}");
        if part.is_some() {
            assert!(n > 100);
            return;
        }
        let never: Vec<_> = seen.iter().filter(|x| !x.1).map(|x| x.0).collect();
        assert!(never.is_empty(), "{never:?}");
    }

    /// The button New of every list, the lists inside elements too: what it makes is written, read back and undone.
    #[test]
    fn new_elements_are_written() {
        fn add(form: &mut Form, l: &List, at: &[u16], kind: usize) {
            let el = grow(form, l, at, kind).unwrap();
            for x in l.sub {
                let Some(MemberDef::Struct(d)) = member_at(form.value.def, &el) else { panic!("{}", l.name) };
                let k = d.members.iter().position(|m| m.name() == x.name).unwrap() as u16;
                add(form, x, &[&el[..], &[k]].concat(), 0);
            }
        }
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-editor-test.esp".into()),
        })
        .unwrap();
        let mut done = 0;
        for l in LAYOUTS {
            for w in all(l) {
                let (x, place): (&List, Option<Where>) = match w {
                    W::Grid(x) | W::El(x, 0) => (x, None),
                    W::In(at, _, What::List(x) | What::Grid(x)) => (x, Some(*at)),
                    _ => continue,
                };
                let kinds = x.kinds.len().max(1);
                for (g, kind) in s.forms_of(Sig(*l.sig)).into_iter().step_by(61).take(4).flat_map(|g| (0..kinds).map(move |k| (g, k))) {
                    let mut f = s.open_form(g).unwrap();
                    let before = f.value.clone();
                    // The list may lie in the first row of another one, which not every form has.
                    let Some(at) = place.map_or_else(|| f.list(x.name), |w| Some(w(&f, &FormView::default())?.0)) else { continue };
                    let n = f.value.element_count(&at);
                    add(&mut f, x, &at, kind);
                    assert!(s.apply(&f).unwrap(), "{} {}", s.describe(g), x.name);
                    let again = s.open_form(g).unwrap();
                    assert_eq!(again.value.element_count(&at), n + 1, "{} {}", s.describe(g), x.name);
                    // Read back as it was made: nothing taken for another element.
                    // The entries of a perk are put in the CK's order when written, so only their parts are compared.
                    let paths = |f: &Form| {
                        let mut all: Vec<_> = f.value.items.iter().map(|i| i.path().cloned()).collect();
                        if l.sig == b"PERK" && x.name == "Effects" {
                            all.iter_mut().flatten().filter(|p| p.len() > 1 && p[0] == at[0]).for_each(|p| p[1] = 0);
                            all.sort();
                        }
                        all
                    };
                    assert_eq!(paths(&again), paths(&f), "{} {}", s.describe(g), x.name);
                    let raw = |v: &openck_model::RecordValue| v.items.iter().filter(|i| !matches!(i, openck_model::Item::Sub { .. })).map(|i| format!("{i:?}")).collect::<Vec<_>>();
                    assert_eq!(raw(&again.value), raw(&before), "{} {}", s.describe(g), x.name);
                    s.undo().unwrap();
                    assert_eq!(s.open_form(g).unwrap().value.items, before.items);
                    done += 1;
                }
            }
        }
        eprintln!("списков проверено {done}");
        assert!(done > 80);
    }

    /// Every tab of every laid out window on forms of the game: drawing changes nothing.
    #[test]
    fn draws_real_forms_laid_out_0() {
        draws(0);
    }

    #[test]
    fn draws_real_forms_laid_out_1() {
        draws(1);
    }

    #[test]
    fn draws_real_forms_laid_out_2() {
        draws(2);
    }

    /// Every third layout: the parts run at the same time.
    fn draws(part: usize) {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-editor-test.esp".into()),
        })
        .unwrap();
        let ctx = egui::Context::default();
        let (mut n, mut other) = (0, std::collections::BTreeSet::new());
        let mut seen = std::collections::HashMap::new();
        for l in LAYOUTS.into_iter().skip(part).step_by(3) {
            // The window of a template of packages is another one.
            let more = if l.sig == b"PACK" { s.package_templates() } else { Vec::new() };
            for g in s.forms_of(Sig(*l.sig)).into_iter().step_by(37).take(12).chain(more.into_iter().step_by(9)) {
                let mut f = s.open_form(g).unwrap();
                let mut view = FormView::default();
                // A quest of a node is chosen in the tree of its window.
                if l.sig == b"SMQN" {
                    view.rows.insert(crate::node::QUESTS.name, 0);
                }
                // Chosen on the board of a scene.
                if l.sig == b"SCEN" {
                    view.rows.extend([(crate::scene::PHASE, 0), (crate::scene::ACTION, 0)]);
                }
                // Every branch of the procedures of a package on the first tab.
                let rows = f.package().map_or(0, |p| p.tree().map_or(0, |t| t.branches.len()));
                for page in (0..pages(l).len().max(1)).chain((0..rows).map(|_| 0)).enumerate() {
                    view.page = page.1;
                    view.rows.insert("Procedure Tree", page.0.saturating_sub(pages(l).len()));
                    // Nothing is chosen at first; then the first rows, and the first ones in the lists inside them.
                    for _ in 0..3 {
                        let _ = ctx.run(egui::RawInput::default(), |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| show(ui, &mut s, &mut f, &mut view, l));
                        });
                        if !view.choose_first() {
                            break;
                        }
                    }
                }
                assert!(!f.is_changed(), "{}: drawing changed the form", s.describe(g));
                for (i, w) in all(l).into_iter().enumerate() {
                    if let W::In(at, name, what) = *w {
                        // The attacks of an actor are drawn from a copy that has those of the race too.
                        let f = view.attacks.as_ref().map_or(&f, |m| m.form());
                        let there = at(f, &view);
                        *seen.entry((l.sig, i, name)).or_insert(false) |= there.is_some();
                        assert!(there.is_none_or(|(p, x)| suits(f, &p, x, what)), "{} {i} {name}", s.describe(g));
                    }
                }
                // Writing back what was read gives the same bytes.
                for w in all(l) {
                    let sig = match *w {
                        W::V(x, _) | W::F(x, ..) | W::B(x, ..) | W::Not(x, ..) | W::Color(x, ..) => x,
                        W::Unless(x, ..) => x,
                        _ => continue,
                    };
                    let p = f.path(sig).unwrap();
                    if f.value.get_path(&p).is_some()
                        && let Some(v) = value_at(&f, &p)
                    {
                        store(&mut f, &mut view, &p, v);
                        if f.is_changed() {
                            other.insert(format!("{} {}", String::from_utf8_lossy(l.sig), String::from_utf8_lossy(sig)));
                            f = s.open_form(g).unwrap();
                        }
                    }
                }
                if n % 12 == 0 {
                    eprintln!("{}", s.describe(g));
                }
                n += 1;
            }
        }
        eprintln!("{n} окон отрисовано");
        assert!(n > 80);
        assert!(other.is_empty(), "{other:?}");
        // A place none of the forms has is a mistake in the function.
        let never: Vec<_> = seen.iter().filter(|x| !x.1).map(|x| (x.0.0.escape_ascii().to_string(), x.0.1, x.0.2)).collect();
        assert!(never.is_empty(), "{never:?}");
    }
}
