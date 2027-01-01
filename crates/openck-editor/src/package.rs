//! The window of a package (dialogs 243, 3358, 3317, 394 and 461 of the CK): the inputs with their values, the procedure
//! tree and what a procedure changes in the flags (docs/ck/form-windows.md#пакет).

use eframe::egui::{self, Align, Rect, Sense, Ui, pos2, vec2};
use openck_defs::{IntDef, IntFormat, ValueDef};
use openck_esp::Sig;
use openck_model::{Path, Value, sub_def};
use openck_plugins::GlobalId;
use openck_session::logic::package::{Input, Package};
use openck_session::logic::procedures::{
    Body, Branch, COMPOSITE, Carry, PROCEDURES, Param, Tree, UNBOUND, branch_flag, default_data, input_kinds, params,
};
use openck_session::{Form, Session};

use crate::batch::combo_at;
use crate::forms::{FormView, choose};
use crate::i18n::tl;
use crate::layout::{Board, Dialog, Push, W, What, button, button_like, cell, conds_inside, dialog_begin, dialog_now, free, inside, member, open, placed, radio, tick};
use crate::list_box::{self, Can, Col};
use crate::ref_pick::{self, Seats, Want};
use crate::tree_drag::{self, Zone};

const INPUTS: &str = "Package Data";
const TREE: &str = "Procedure Tree";
/// The number of the chosen input in the package, not in the list.
const INPUT: &str = "package input";
const PARAM: &str = "package parameter";
/// The procedure chosen in Choose Procedure while it is open.
const CHOOSE: &str = "package procedure";
const LOCATION: &str = "Package Location";
const TARGET: &str = "Package Target";

thread_local! {
    static INPUT_CLIP: std::cell::RefCell<Option<(Vec<u8>, bool, Input)>> = const { std::cell::RefCell::new(None) };
    static BRANCH_CLIP: std::cell::RefCell<Vec<Branch>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn kinds() -> &'static [&'static str] {
    static ALL: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| input_kinds().collect());
    &ALL
}

/// Where the value of an input of this kind lies in its element.
fn value_path(form: &Form, i: usize, kind: &str) -> Option<Path> {
    let list = inside(form, &member(form, INPUTS)?, "Data Input Values")?;
    let el = [&list[..], &[i as u16]].concat();
    Some(match kind {
        "Location" => inside(form, &el, "Location")?,
        "SingleRef" | "TargetSelector" => inside(form, &el, "Target")?,
        "Topic" => [&inside(form, &el, "Topic")?[..], &[0]].concat(),
        _ => inside(form, &el, "Value")?,
    })
}

/// A value in words: what is empty is left out.
fn words(s: &Session, view: &FormView, def: &'static ValueDef, v: &mut Value, out: &mut Vec<String>) {
    match open(def, v) {
        Some((ValueDef::Struct(d), Value::Struct(f))) => d.fields.iter().zip(f).for_each(|(d, x)| words(s, view, d, x, out)),
        Some((d, x)) => {
            let zero = matches!((&d, &x), (ValueDef::Int(IntDef { format: IntFormat::Plain, .. }), Value::Int(0)));
            let t = cell(s, view, d, x);
            if !(zero && !out.is_empty() || t.is_empty()) {
                out.push(t);
            }
        }
        None => {}
    }
}

fn value_text(s: &Session, form: &Form, view: &FormView, i: usize, kind: &str) -> String {
    let Some(path) = value_path(form, i, kind) else { return String::new() };
    let Some((mut v, d)) = form.value.get_path(&path).cloned().zip(sub_def(form.value.def, &path)) else { return String::new() };
    let mut out = Vec::new();
    words(s, view, &d.value, &mut v, &mut out);
    out.join(", ")
}

fn name_of(s: &Session, t: &Tree, id: Option<u8>) -> String {
    let name = id.and_then(|id| t.def(id)).map(|d| s.encoding.decode(&d.name)).filter(|n| !n.is_empty());
    name.unwrap_or_else(|| format!("#{}", id.map_or("?".into(), |x| x.to_string())))
}

fn label(s: &Session, t: &Tree, b: &Branch) -> String {
    let n = b.conditions.iter().filter(|f| f.sig.0 == *b"CTDA").count();
    let conds = if n > 0 { format!("  [{}: {n}]", tl("Conditions")) } else { String::new() };
    match &b.body {
        Body::Composite { flags, .. } => {
            let repeat = if flags & branch_flag::REPEAT != 0 { " ⟲" } else { "" };
            format!("{}{repeat}{conds}", b.kind)
        }
        Body::Procedure { name, inputs, .. } => {
            let first = inputs.first().filter(|x| **x != UNBOUND).map(|&x| name_of(s, t, Some(x)));
            format!("{}: {name}{}{conds}", tl("Procedure"), first.map_or(String::new(), |x| format!(" ({x})")))
        }
    }
}

// ---- The head of the window ----

pub fn package_type(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    ui.disable();
    let own = form.package().is_ok_and(|p| p.is_template());
    button_like(ui, tl(if own { "Package Template" } else { "Package" }));
}

/// The template: another one brings its inputs, none makes the package a template of its own.
fn template(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, cur: Option<GlobalId>) {
    let list = view.templates.get_or_insert_with(|| {
        let mut v: Vec<_> = s.package_templates().into_iter().map(|g| (g, s.editor_id(g))).collect();
        v.sort_by_cached_key(|x| x.1.to_lowercase());
        v
    });
    let shown = cur.map_or_else(|| tl("NONE").to_string(), |g| s.editor_id(g));
    let w = ui.available_width();
    let hit = combo_at(ui, "template", &shown, list.len(), |i| list[i].1.clone(), w).0.map(|i| i.map(|i| list[i].0));
    if let Some(to) = hit.filter(|to| *to != cur && *to != Some(form.form)) {
        view.note(s.set_template(form, to));
    }
}

// ---- The first page ----

struct Now {
    p: Package,
    t: Tree,
    own: bool,
}

fn public(t: &Tree, id: Option<u8>) -> bool {
    id.and_then(|id| t.def(id)).is_some_and(|d| d.public == Some(true))
}

pub fn data(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let on = form.editable;
    let b = Board::new(ui);
    let p = match form.package() {
        Ok(p) => p,
        Err(e) => {
            ui.colored_label(ui.visuals().error_fg_color, format!("{e}; {}", tl("see All Fields")));
            return;
        }
    };
    let own = p.is_template();
    let cur = Some(GlobalId(p.template.0)).filter(|g| g.0 != 0);
    b.text(ui, (166, 13, 70, 9), &format!("{} {}", tl("Version"), p.version), Align::Min);
    b.text(ui, (280, 4, 77, 9), tl("Package Template"), Align::Max);
    b.at(ui, (361, 3, 112, 12), on, |ui| template(ui, s, form, view, cur));
    // The CK opens the template of an ordinary package here.
    b.at(ui, (480, 2, 17, 15), cur.is_some(), |ui| {
        if button(ui, crate::i18n::short("Edit")).on_hover_text(tl("Open")).clicked() {
            view.open = cur;
        }
    });
    if let Some(Some(t)) = view.template_of(s, &p)
        && p.needs_sync(&t)
        && b.at(ui, (504, 3, 132, 13), on, |ui| button(ui, tl("Sync with the template")).clicked())
    {
        match s.sync_template(form) {
            Ok(lost) if !lost.is_empty() => view.fail(format!("{}: {}", tl("Values that were lost"), lost.len())),
            r => view.note(r),
        }
        return;
    }
    let names = if own { Some(p.clone()) } else { view.template_of(s, &p).flatten() };
    let Some(Ok(tree)) = names.as_ref().map(Package::tree) else {
        b.at(ui, (6, 26, 265, 40), true, |ui| ui.colored_label(ui.visuals().error_fg_color, tl("The template does not parse; see All Fields")));
        return;
    };
    let was = Now { p, t: tree, own };
    let mut now = Now { p: was.p.clone(), t: was.t.clone(), own };
    b.text(ui, (9, 16, 150, 10), tl(if own { INPUTS } else { "Public Package Data" }), Align::Min);
    inputs(ui, b, s, form, view, &was, &mut now);
    b.text(ui, (8, 127, 150, 10), tl(TREE), Align::Min);
    let row = tree_box(ui, b, s, view, &was, &mut now, on);
    branch(ui, b, s, form, view, &mut now, row);
    if now.p.inputs != was.p.inputs || own && now.t != was.t {
        now.p.set_tree(&now.t);
        let r = form.set_package(&now.p);
        view.note(r);
        return;
    }
    b.frame(ui, (7, 261, 484, 132), "Item Conditions");
    if let Some(list) = member(form, TREE).and_then(|m| inside(form, &m, "Branches")).filter(|_| own && row < was.t.branches.len()) {
        let at = [&list[..], &[row as u16]].concat();
        b.at(ui, (12, 268, 474, 122), on, |ui| conds_inside(ui, s, form, view, &at, "Conditions"));
        // The CK keeps the counter of an empty list here.
        if let Some(c) = inside(form, &at, "Condition Count").filter(|c| form.editable && form.value.get_path(c).is_none()) {
            view.note(form.set_bytes_at(&c, &[0; 4]));
        }
    }
    let open = view.open;
    dialog_now(ui, s, form, view, LOCATION, Dialog { title: "Location", size: [152.0, 295.0], at: &W::Own(location) }, open);
    dialog_now(ui, s, form, view, TARGET, Dialog { title: TARGET, size: [186.0, 361.0], at: &W::Own(target) }, open);
}

const INPUT_COLS: [Col; 4] = [
    Col { title: "Name", share: 0.25, center: false },
    Col { title: "Type", share: 0.2, center: false },
    Col { title: "Data Value", share: 0.35, center: false },
    Col { title: "Public", share: 0.2, center: false },
];

fn inputs(ui: &mut Ui, b: Board, s: &mut Session, form: &mut Form, view: &mut FormView, was: &Now, now: &mut Now) {
    let (own, on) = (was.own, form.editable);
    // A package cannot change what its template keeps to itself.
    let shown: Vec<usize> = (0..was.p.inputs.len()).filter(|&i| own || public(&was.t, was.p.inputs[i].id)).collect();
    let mut row = view.row_in(INPUTS, shown.len());
    let texts: Vec<[String; 4]> = shown
        .iter()
        .map(|&i| {
            let x = &was.p.inputs[i];
            [name_of(s, &was.t, x.id), x.kind.clone(), value_text(s, form, view, i, &x.kind), if public(&was.t, x.id) { "Y" } else { "N" }.into()]
        })
        .collect();
    let can = Can { new: if own { kinds() } else { &[] }, delete: own, extra: if own && on { &[("Copy", true), ("Paste", false)] } else { &[("Copy", true)] }, ..Can::default() };
    let place = (6, 26, 265, 97);
    let out = b.at(ui, place, true, |ui| {
        let size = ui.available_size();
        list_box::show(ui, ui.id().with(INPUTS), size, &INPUT_COLS, shown.len(), row, can, &mut |i, c| texts[i][c].clone().into())
    });
    row = out.row;
    let at = shown.get(row).copied();
    if let Some(k) = out.new.filter(|_| on) {
        let kind = kinds()[k];
        let r = now.p.add_input(&mut now.t, kind, kind.as_bytes(), true);
        view.note(r);
        row = now.p.inputs.len() - 1;
    }
    if let Some(id) = out.delete.filter(|_| on).and_then(|i| was.p.inputs[*shown.get(i)?].id) {
        now.p.remove_input(&mut now.t, id);
    }
    // Copy and Paste of the menu, and the keys over the list.
    let over = out.rect.is_some_and(|r| ui.rect_contains_pointer(r));
    let (copy, paste) = ui.input(|i| (i.events.contains(&egui::Event::Copy), i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))));
    if let Some(x) = at.map(|i| &was.p.inputs[i]).filter(|_| over && copy || out.more == Some(0)) {
        let name = x.id.and_then(|id| was.t.def(id)).map(|d| d.name.clone()).unwrap_or_default();
        INPUT_CLIP.set(Some((name, public(&was.t, x.id), x.clone())));
    }
    if (over && paste || out.more == Some(1)) && own && on {
        INPUT_CLIP.with_borrow(|c| {
            let Some((name, open, x)) = c else { return };
            match now.p.add_input(&mut now.t, &x.kind, name, *open) {
                Ok(_) => now.p.inputs.last_mut().unwrap().data = x.data.clone(),
                Err(e) => view.fail(e.to_string()),
            }
        });
    }
    for (place, up) in [((239, 9, 15, 15), true), ((257, 9, 15, 15), false)] {
        let to = if up { row.checked_sub(1) } else { row.checked_add(1).filter(|t| *t < shown.len()) };
        let hit = b.at(ui, place, own && on && to.is_some(), |ui| button(ui, if up { "<<" } else { ">>" }).clicked());
        if let Some(to) = to.filter(|_| hit) {
            now.p.inputs.swap(shown[row], shown[to]);
            row = to;
        }
    }
    view.rows.insert(INPUTS, row);
    b.frame(ui, (281, 17, 192, 112), "Selected Package Data");
    let Some(i) = at.filter(|_| now.p.inputs == was.p.inputs) else {
        view.rows.remove(INPUT);
        return;
    };
    view.rows.insert(INPUT, i);
    let kind = was.p.inputs[i].kind.clone();
    let id = was.p.inputs[i].id;
    b.at(ui, (286, 28, 60, 10), own && on, |ui| {
        let mut x = public(&was.t, id);
        if tick(ui, &mut x, "Public")
            && let Some(d) = now.t.defs.iter_mut().find(|d| Some(d.id) == id)
        {
            d.public = Some(x);
        }
    });
    b.text(ui, (286, 42, 50, 10), tl("Name"), Align::Max);
    b.at(ui, (340, 40, 117, 12), own && on, |ui| {
        let mut name = texts[row.min(texts.len() - 1)][0].clone();
        let edit = egui::TextEdit::singleline(&mut name);
        if ui.add_sized(ui.available_size(), edit).changed()
            && let Ok(x) = s.encoding.encode(&name)
            && let Some(d) = now.t.defs.iter_mut().find(|d| Some(d.id) == id)
        {
            d.name = x;
        }
    });
    b.text(ui, (286, 57, 50, 9), tl("Type"), Align::Max);
    let pick = b.at(ui, (340, 55, 118, 12), own && on, |ui| {
        let w = ui.available_width();
        combo_at(ui, "kind", &kind, kinds().len(), |i| kinds()[i].to_string(), w).0.flatten()
    });
    if let Some(k) = pick.map(|k| kinds()[k]).filter(|k| **k != *kind) {
        another_kind(now, i, k);
        return;
    }
    value(ui, b, s, form, view, i, &kind);
}

fn another_kind(now: &mut Now, i: usize, kind: &str) {
    let (Some(id), Ok(data)) = (now.p.inputs[i].id, default_data(kind)) else { return };
    // Procedures that cannot take the new kind are left open.
    for b in &mut now.t.branches {
        if let Body::Procedure { name, inputs, .. } = &mut b.body {
            for (x, w) in inputs.iter_mut().zip(params(name)) {
                if *x == id && !w.takes(kind) {
                    *x = UNBOUND;
                }
            }
        }
    }
    now.p.inputs[i].kind = kind.into();
    now.p.inputs[i].data = data;
}

/// The path of the value of the chosen input.
fn value_at(form: &Form, view: &FormView) -> Option<(Path, &'static str)> {
    let i = *view.rows.get(INPUT)?;
    Some((value_path(form, i, &form.package().ok()?.inputs.get(i)?.kind)?, ""))
}

/// The four bytes at `n` of the value of the chosen input.
fn part(form: &Form, view: &FormView, n: usize) -> u32 {
    let b = value_at(form, view).and_then(|p| form.bytes_at(&p.0)).unwrap_or_default();
    b.get(n * 4..n * 4 + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn set_part(form: &mut Form, view: &mut FormView, n: usize, x: u32) {
    let Some((path, _)) = value_at(form, view) else { return };
    let mut b = form.bytes_at(&path).unwrap_or_default();
    b.resize(b.len().max(n * 4 + 4), 0);
    b[n * 4..n * 4 + 4].copy_from_slice(&x.to_le_bytes());
    view.note(form.set_bytes_at(&path, &b));
}

/// Another kind of place or target: the old value means something else there.
fn set_kind(form: &mut Form, view: &mut FormView, kind: u32, value: u32) {
    let Some((path, _)) = value_at(form, view) else { return };
    let mut b = form.bytes_at(&path).unwrap_or_default();
    b.resize(12, 0);
    b[..4].copy_from_slice(&kind.to_le_bytes());
    b[4..8].copy_from_slice(&value.to_le_bytes());
    view.note(form.set_bytes_at(&path, &b));
}

/// A whole number in the third field: the radius, the count or the distance.
fn third(ui: &mut Ui, form: &mut Form, view: &mut FormView) {
    let mut x = part(form, view, 2) as i32;
    let size = ui.available_size();
    if ui.add_sized(size, egui::DragValue::new(&mut x).speed(1.0)).changed() {
        set_part(form, view, 2, x as u32);
    }
}

fn value(ui: &mut Ui, b: Board, s: &mut Session, form: &mut Form, view: &mut FormView, i: usize, kind: &str) {
    let on = form.editable;
    match kind {
        "Location" | "SingleRef" | "TargetSelector" => {
            let shown = value_text(s, form, view, i, kind);
            let shown = if shown.is_empty() { tl("Edit").to_string() } else { shown };
            if b.at(ui, (309, 72, 154, 15), on, |ui| button(ui, &shown).clicked()) {
                dialog_begin(form, view, if kind == "Location" { LOCATION } else { TARGET });
            }
            let title = if kind == "Location" { "Radius" } else { "Count / Distance" };
            b.text(ui, (284, 111, 50, 9), tl(title), Align::Max);
            b.at(ui, (338, 110, 105, 12), on, |ui| third(ui, form, view));
            let of_ref = part(form, view, 0) == 0;
            let g = Some(GlobalId(part(form, view, 1))).filter(|g| of_ref && g.0 != 0);
            if let Some(g) = g.filter(|g| *g != ref_pick::PLAYER) {
                b.text(ui, (284, 95, 43, 10), tl("Ref"), Align::Max);
                b.at(ui, (331, 93, 100, 12), true, |ui| button_like(ui, &s.describe(g)));
                b.at(ui, (437, 93, 25, 12), true, |ui| {
                    if button(ui, tl("View")).clicked() {
                        view.refs.look = Some(g);
                    }
                });
            }
        }
        "Topic" => {
            b.text(ui, (286, 78, 50, 9), tl("Data Value"), Align::Max);
            let path = value_at(form, view).map(|p| p.0);
            b.at(ui, (340, 76, 118, 12), on, |ui| topic(ui, s, form, view, path.clone(), "input topic"));
            b.at(ui, (340, 93, 118, 12), on, |ui| topic_kind(ui, form, view, path));
        }
        "Bool" => {
            let mut x = part_byte(form, view);
            b.text(ui, (286, 79, 40, 9), tl("Data Value"), Align::Max);
            if b.at(ui, (330, 79, 60, 9), on, |ui| tick(ui, &mut x, "True"))
                && let Some((path, _)) = value_at(form, view)
            {
                let mut b = form.bytes_at(&path).filter(|b| !b.is_empty()).unwrap_or_else(|| vec![0]);
                b[0] = u8::from(x);
                view.note(form.set_bytes_at(&path, &b));
            }
        }
        _ => {
            let title = if kind == "ObjectList" { "Radius" } else { "Data Value" };
            b.text(ui, (286, 78, 50, 9), tl(title), Align::Max);
            b.at(ui, (339, 76, 119, 12), on, |ui| placed(ui, s, form, view, &W::In(value_at, "Value", What::Value)));
        }
    }
}

fn part_byte(form: &Form, view: &FormView) -> bool {
    value_at(form, view).and_then(|p| form.bytes_at(&p.0)).is_some_and(|b| b.first().is_some_and(|x| *x != 0))
}

// ---- Topics: a form or one of the subtypes ----

fn topic_kind(ui: &mut Ui, form: &mut Form, view: &mut FormView, path: Option<Path>) {
    let Some(path) = path else { return ui.disable() };
    const NAMES: [&str; 2] = ["Topic Ref", "Topic Subtype"];
    let b = form.bytes_at(&path).unwrap_or_else(|| vec![0; 8]);
    let cur = usize::from(b.first().is_some_and(|x| *x == 1));
    let w = ui.available_width();
    if let Some(k) = combo_at(ui, "topic kind", tl(NAMES[cur]), 2, |i| tl(NAMES[i]).to_string(), w).0.flatten().filter(|k| *k != cur) {
        let first = if k == 1 { *openck_session::SUBTYPES[0].2 } else { [0; 4] };
        view.note(form.set_bytes_at(&path, &[(k as u32).to_le_bytes(), first].concat()));
    }
}

/// The names of the subtypes with their marks in the file.
fn subtype(mark: [u8; 4]) -> String {
    openck_session::SUBTYPES.iter().find(|x| *x.2 == mark).map_or_else(|| String::from_utf8_lossy(&mark).into_owned(), |x| x.0.to_string())
}

fn topic(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, path: Option<Path>, id: &'static str) {
    let Some(path) = path else { return ui.disable() };
    let b = form.bytes_at(&path).filter(|b| b.len() == 8).unwrap_or_else(|| vec![0; 8]);
    let mark: [u8; 4] = b[4..].try_into().unwrap();
    let to = if b[0] == 1 {
        let all = &openck_session::SUBTYPES;
        let w = ui.available_width();
        let hit = combo_at(ui, id, &subtype(mark), all.len(), |i| all[i].0.to_string(), w).0.flatten();
        hit.map(|i| *all[i].2)
    } else {
        let cur = Some(GlobalId(u32::from_le_bytes(mark))).filter(|g| g.0 != 0);
        choose(ui, s, view, "DIAL", &[Sig(*b"DIAL")], cur).filter(|g| *g != cur).map(|g| g.map_or(0, |g| g.0).to_le_bytes())
    };
    if let Some(to) = to {
        view.note(form.set_bytes_at(&path, &[&b[..4], &to].concat()));
    }
}

// ---- The tree ----

/// Put a copied branch with everything under it into `into`.
fn paste(t: &mut Tree, into: Option<usize>, all: &[Branch]) -> Option<usize> {
    fn one(t: &mut Tree, into: Option<usize>, all: &mut std::slice::Iter<Branch>) -> Option<usize> {
        let mut b = all.next()?.clone();
        let mut left = 0;
        if let Body::Composite { children, .. } = &mut b.body {
            left = std::mem::take(children);
        }
        let at = t.add(into, b)?;
        for _ in 0..left {
            one(t, Some(at), all)?;
        }
        Some(at)
    }
    one(t, into, &mut all.iter())
}

fn tree_box(ui: &mut Ui, board: Board, s: &Session, view: &mut FormView, was: &Now, now: &mut Now, on: bool) -> usize {
    let t = &mut now.t;
    let mut row = view.row_in(TREE, was.t.branches.len());
    let places = was.t.parents();
    let composite = |i: usize| matches!(was.t.branches[i].body, Body::Composite { .. });
    let mut menu = |ui: &mut Ui, i: Option<usize>, row: &mut usize, view: &mut FormView| {
        // A new branch goes into the chosen one; a procedure has nothing in it.
        let into = match i {
            None => was.t.branches.is_empty().then_some(None),
            Some(i) => composite(i).then_some(Some(i)),
        };
        let hit = |ui: &mut Ui, on: bool, name: &str| {
            let r = ui.add_enabled(on, egui::Button::new(name)).clicked();
            if r {
                ui.close_menu();
            }
            r
        };
        ui.add_enabled_ui(into.is_some(), |ui| {
            ui.menu_button(tl("New Branch"), |ui| {
                for k in COMPOSITE {
                    if hit(ui, true, k) {
                        *row = t.add(into.flatten(), Branch::composite(k)).unwrap_or(*row);
                    }
                }
            });
        });
        if hit(ui, into.is_some(), tl("New Procedure")) {
            view.rows.insert(CHOOSE, PROCEDURES.iter().position(|p| p.0 == "Travel").unwrap_or(0));
        }
        if hit(ui, i.is_some(), tl("Delete")) {
            t.remove(i.unwrap());
        }
        ui.separator();
        if hit(ui, i.is_some(), tl("Copy")) {
            let i = i.unwrap();
            BRANCH_CLIP.set(was.t.end(i).map(|e| was.t.branches[i..e].to_vec()).unwrap_or_default());
        }
        if hit(ui, into.is_some() && BRANCH_CLIP.with_borrow(|c| !c.is_empty()), tl("Paste")) {
            *row = BRANCH_CLIP.with_borrow(|c| paste(t, into.flatten(), c)).unwrap_or(*row);
        }
        ui.separator();
        for (l, f) in [
            ("Up", (|t, i| t.shift(i, false)) as fn(&mut Tree, usize) -> Option<usize>),
            ("Down", |t, i| t.shift(i, true)),
            ("Move In", |t, i| t.into_previous(i)),
            ("Move Out", |t, i| t.out(i)),
        ] {
            let to = i.and_then(|i| f(&mut was.t.clone(), i));
            if hit(ui, to.is_some(), tl(l)) {
                *row = f(t, i.unwrap()).unwrap_or(*row);
            }
        }
    };
    let whole = board.rect((6, 138, 226, 122));
    let v = ui.visuals().clone();
    ui.painter().rect(whole, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(TREE).max_rect(whole.shrink(2.0)).layout(egui::Layout::top_down(Align::Min)));
    if !was.own {
        inner.disable();
    }
    let (mut picked, mut dropped) = (None, None);
    let drag = ui.id().with("procedure drag");
    egui::ScrollArea::both().auto_shrink([false, false]).show(&mut inner, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, b) in was.t.branches.iter().enumerate() {
            let depth = places[i].1 as f32;
            let ink = v.widgets.inactive.fg_stroke.color;
            let g = ui.painter().layout_no_wrap(label(s, &was.t, b), egui::TextStyle::Body.resolve(ui.style()), if i == row { v.selection.stroke.color } else { ink });
            let (r, hit) = ui.allocate_exact_size(vec2((depth * 14.0 + 22.0 + g.size().x).max(ui.available_width()), 17.0), Sense::click());
            let x = r.left() + depth * 14.0 + 16.0;
            let line = egui::Stroke::new(1.0_f32, ink.gamma_multiply(0.4));
            if depth > 0.0 {
                ui.painter().line_segment([pos2(x - 22.0, r.center().y), pos2(x - 4.0, r.center().y)], line);
                ui.painter().vline(x - 22.0, r.top()..=r.center().y, line);
            }
            if i == row {
                let back = Rect::from_min_size(pos2(x - 2.0, r.top()), vec2(g.size().x + 4.0, r.height()));
                ui.painter().rect_filled(back, 0.0, v.selection.bg_fill);
            }
            ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0).round(), g, ink);
            if hit.clicked() || hit.secondary_clicked() {
                picked = Some(i);
            }
            if was.own && on {
                hit.context_menu(|ui| menu(ui, Some(i), &mut row, view));
                if let Some((from, z)) = tree_drag::line(ui, drag, &hit, &i, was.t.end(i) != Some(i + 1), i > 0) {
                    dropped = Some((from, i, z));
                }
            }
        }
        let rest = ui.available_size().max(vec2(10.0, 0.0));
        if rest.y > 1.0 {
            let (_, hit) = ui.allocate_exact_size(rest, Sense::click());
            if was.own && on {
                hit.context_menu(|ui| menu(ui, None, &mut row, view));
            }
        }
        tree_drag::done::<usize>(ui, drag);
    });
    if let Some((from, to, z)) = dropped {
        let place = match z {
            Zone::Before => Carry::Before,
            Zone::After => Carry::After,
            Zone::Into => Carry::Into,
        };
        row = t.carry(from, to, place).unwrap_or(row);
        view.rows.insert(PARAM, 0);
    }
    if let Some(i) = picked {
        row = i;
        view.rows.insert(PARAM, 0);
    }
    if let Some(name) = choose_procedure(ui, view) {
        let into = if composite_at(t, row) { Some(row) } else { None };
        match now.p.bind(t, name, !view.fresh) {
            Ok(x) => row = t.add(into, Branch::procedure(name, x)).unwrap_or(row),
            Err(e) => view.fail(e.to_string()),
        }
    }
    view.rows.insert(TREE, row);
    row
}

fn composite_at(t: &Tree, i: usize) -> bool {
    t.branches.get(i).is_some_and(|b| matches!(b.body, Body::Composite { .. }))
}

/// Choose Procedure (dialog 461); a click on OK gives the name.
fn choose_procedure(ui: &mut Ui, view: &mut FormView) -> Option<&'static str> {
    let mut k = *view.rows.get(CHOOSE)?;
    let mut end = None;
    let size = vec2(235.0, 63.0) * crate::layout::UNIT;
    let shut = crate::look::dialog_of(ui.ctx(), CHOOSE, tl("Choose Procedure"), Some(size), |ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let b = Board { origin: rect.min };
        b.text(ui, (6, 17, 50, 10), tl("Procedure"), Align::Max);
        b.at(ui, (60, 15, 79, 12), true, |ui| {
            let w = ui.available_width();
            k = combo_at(ui, "procedure", PROCEDURES[k].0, PROCEDURES.len(), |i| PROCEDURES[i].0.to_string(), w).0.flatten().unwrap_or(k);
        });
        b.at(ui, (147, 11, 84, 17), true, |ui| {
            let mut reuse = !view.fresh;
            tick(ui, &mut reuse, "Use existing data if available");
            view.fresh = !reuse;
        });
        for (x, name, ok) in [(104, Push::Ok, true), (168, Push::Cancel, false)] {
            if b.at(ui, (x, 42, 50, 14), true, |ui| button(ui, tl(if name == Push::Ok { "OK" } else { "Cancel" })).clicked()) {
                end = Some(ok);
            }
        }
    });
    if end.is_some() || shut {
        view.rows.remove(CHOOSE);
    } else {
        view.rows.insert(CHOOSE, k);
    }
    (end == Some(true)).then(|| PROCEDURES[k].0)
}

// ---- The chosen branch ----

const PARAM_COLS: [Col; 2] = [Col { title: "Name", share: 0.5, center: false }, Col { title: "Input Data", share: 0.5, center: false }];

fn branch(ui: &mut Ui, board: Board, s: &Session, form: &Form, view: &mut FormView, now: &mut Now, i: usize) {
    let on = now.own && form.editable;
    board.frame(ui, (249, 128, 226, 133), "");
    let Some(mut b) = now.t.branches.get(i).cloned() else {
        overrides(ui, board, form, None, false);
        return;
    };
    board.text(ui, (252, 147, 36, 9), tl("Type"), Align::Max);
    let mut swap = None;
    match &mut b.body {
        Body::Composite { flags, .. } => {
            let cur = COMPOSITE.iter().position(|k| *k == b.kind);
            let pick = board.at(ui, (293, 146, 162, 12), on, |ui| {
                let w = ui.available_width();
                combo_at(ui, "branch", &b.kind, COMPOSITE.len(), |i| COMPOSITE[i].to_string(), w).0.flatten()
            });
            if let Some(k) = pick.filter(|k| Some(*k) != cur) {
                b.kind = COMPOSITE[k].into();
                *flags &= !branch_flag::RUN_ALL;
            }
            board.at(ui, (260, 228, 200, 9), on, |ui| bit(ui, flags, branch_flag::REPEAT, "Repeat When Complete"));
            if b.kind == "Simultaneous" {
                board.at(ui, (260, 242, 200, 9), on, |ui| bit(ui, flags, branch_flag::RUN_ALL, "Run Until All Children Complete"));
            }
            overrides(ui, board, form, None, false);
        }
        Body::Procedure { name, completes, inputs, overrides: over } => {
            board.at(ui, (294, 146, 162, 12), on, |ui| {
                let w = ui.available_width();
                let hit = combo_at(ui, "procedure", name, PROCEDURES.len(), |i| PROCEDURES[i].0.to_string(), w).0.flatten();
                swap = hit.map(|k| PROCEDURES[k].0).filter(|k| k != name);
            });
            parameters(ui, board, s, view, now, name, inputs, on);
            board.at(ui, (255, 246, 92, 10), on, |ui| {
                let mut x = completes.unwrap_or(0);
                bit(ui, &mut x, 1, "Success Completes Package");
                if x != completes.unwrap_or(0) {
                    *completes = Some(x);
                }
            });
            overrides(ui, board, form, Some(over), on);
        }
    }
    if let Some(name) = swap {
        match now.p.bind(&mut now.t, name, !view.fresh) {
            Ok(x) => {
                if let Body::Procedure { name: n, inputs, .. } = &mut b.body {
                    (*n, *inputs) = (name.to_string(), x);
                }
            }
            Err(e) => view.fail(e.to_string()),
        }
    }
    now.t.branches[i] = b;
}

#[allow(clippy::too_many_arguments)]
fn parameters(ui: &mut Ui, board: Board, s: &Session, view: &mut FormView, now: &Now, name: &str, inputs: &mut Vec<u8>, on: bool) {
    let want: &[Param] = params(name);
    // Older templates have fewer.
    let bound = |inputs: &[u8], k: usize| inputs.get(k).copied().unwrap_or(UNBOUND);
    let shown = |x: u8| if x == UNBOUND { format!("({})", tl("none")) } else { name_of(s, &now.t, Some(x)) };
    let row = view.row_in(PARAM, want.len());
    let texts: Vec<[String; 2]> = want
        .iter()
        .enumerate()
        .map(|(k, w)| {
            let x = bound(inputs, k);
            // What the procedure cannot do without.
            let mark = if x == UNBOUND && !w.optional { " *" } else { "" };
            [format!("{}{mark}", w.name), shown(x)]
        })
        .collect();
    let out = board.at(ui, (257, 162, 212, 78), true, |ui| {
        let size = ui.available_size();
        list_box::show(ui, ui.id().with(PARAM), size, &PARAM_COLS, want.len(), row, Can::default(), &mut |i, c| texts[i][c].clone().into())
    });
    view.rows.insert(PARAM, out.row);
    let Some(w) = want.get(out.row) else { return };
    board.text(ui, (347, 247, 39, 9), tl("Input Data"), Align::Max);
    let list: Vec<u8> = now.p.inputs.iter().filter(|x| w.takes(&x.kind)).filter_map(|x| x.id).collect();
    let cur = bound(inputs, out.row);
    let to = board.at(ui, (389, 244, 82, 12), on, |ui| {
        let width = ui.available_width();
        combo_at(ui, "input", &shown(cur), list.len() + 1, |i| shown(if i == 0 { UNBOUND } else { list[i - 1] }), width).0
    });
    if let Some(x) = to.map(|i| i.and_then(|i| i.checked_sub(1)).map_or(UNBOUND, |i| list[i])).filter(|x| *x != cur) {
        if inputs.len() <= out.row {
            inputs.resize(out.row + 1, UNBOUND);
        }
        inputs[out.row] = x;
    }
}

fn bit(ui: &mut Ui, x: &mut u32, bit: u32, label: &'static str) {
    let mut on = *x & bit != 0;
    if tick(ui, &mut on, label) {
        *x ^= bit;
    }
}

// ---- Flag Overrides ----

const SPEEDS: [&str; 4] = ["Walk", "Jog", "Run", "Fast Walk"];
/// The general flag that says the preferred speed counts.
const PREFERRED_SPEED: u8 = 13;

/// The flags in the order of the CK: the top of the button, whether it is an interrupt flag, the bit, the name.
const FLAGS: [(i16, bool, u8, &str); 21] = [
    (106, false, 2, "Must Complete"),
    (118, false, 9, "Continue if PC near"),
    (130, false, 10, "Once Per Day"),
    (142, false, PREFERRED_SPEED, "Prefer Speed"),
    (154, false, 17, "Always Sneak"),
    (166, false, 18, "Allow Swimming"),
    (178, false, 0, "Offers Services"),
    (190, false, 20, "Ignore Combat"),
    (202, false, 27, "No Combat Alert"),
    (214, false, 23, "Weapon Drawn"),
    (226, false, 21, "Weapons Unequipped"),
    (238, false, 29, "Wear Sleep Outfit"),
    (250, false, 3, "Maintain Speed At Goal"),
    (263, true, 0, "Hellos to player"),
    (275, true, 1, "Random conversations"),
    (286, true, 2, "Observe combat behavior"),
    (297, true, 4, "Reaction to player actions"),
    (308, true, 5, "Friendly fire comments"),
    (320, true, 6, "Aggro Radius Behavior"),
    (332, true, 7, "Allow Idle Chatter"),
    (344, true, 9, "World Interactions"),
];

fn has(b: &[u8], at: usize, bit: u8) -> bool {
    b.get(at + bit as usize / 8).is_some_and(|x| x >> (bit % 8) & 1 == 1)
}

fn put_bit(b: &mut [u8], at: usize, bit: u8, on: bool) {
    let (byte, mask) = (at + bit as usize / 8, 1u8 << (bit % 8));
    b[byte] = if on { b[byte] | mask } else { b[byte] & !mask };
}

/// While the procedure runs, flags of the package are set or cleared: `PFO2` is the general flags to set and to clear,
/// the interrupt flags to set and to clear, the speed. The small button takes a flag over from the package and back.
fn overrides(ui: &mut Ui, board: Board, form: &Form, all: Option<&mut Vec<openck_esp::Field>>, on: bool) {
    board.frame(ui, (503, 85, 135, 308), "Flag Overrides");
    let own = form.bytes(b"PKDT").unwrap_or_default();
    let at = all.as_ref().and_then(|a| a.iter().position(|f| f.sig.0 == *b"PFO2" && f.data.len() == 16));
    if all.as_ref().is_some_and(|a| at.is_none() && !a.is_empty()) {
        board.at(ui, (510, 100, 124, 40), true, |ui| {
            ui.add(egui::Label::new(tl("Flag overrides of the old kind (PFOR) are kept as they are")).wrap());
        });
        return;
    }
    let was: Vec<u8> = at.zip(all.as_ref()).map_or_else(|| vec![0; 16], |(i, a)| a[i].data.to_vec());
    let mut b = was.clone();
    for (y, interrupt, bit, name) in FLAGS {
        let (set, clear, whole) = if interrupt { (8, 10, 8) } else { (0, 4, 0) };
        let mut taken = has(&b, set, bit) || has(&b, clear, bit);
        let mut x = if taken { has(&b, set, bit) } else { has(&own, whole, bit) };
        let hit = board.at(ui, (510, y, 8, 8), on, |ui| button(ui, if taken { "×" } else { "" }).on_hover_text(tl("Override the flag of the package")).clicked());
        if hit {
            taken = !taken;
            put_bit(&mut b, set, bit, taken && x);
            put_bit(&mut b, clear, bit, taken && !x);
        }
        if bit == PREFERRED_SPEED && !interrupt {
            board.text(ui, (521, y - 1, 45, 9), tl(name), Align::Min);
            let speed = if taken { b[12] } else { own.get(6).copied().unwrap_or(0) };
            let cur = usize::from(speed).min(3);
            let pick = board.at(ui, (568, y - 3, 60, 12), on && taken, |ui| {
                let w = ui.available_width();
                combo_at(ui, "speed", tl(SPEEDS[cur]), 4, |i| tl(SPEEDS[i]).to_string(), w).0.flatten()
            });
            if let Some(k) = pick {
                b[12] = k as u8;
                put_bit(&mut b, set, bit, true);
                put_bit(&mut b, clear, bit, false);
            }
        } else if board.at(ui, (521, y - 1, 114, 10), on && taken, |ui| tick(ui, &mut x, name)) {
            put_bit(&mut b, set, bit, x);
            put_bit(&mut b, clear, bit, !x);
        }
    }
    if board.at(ui, (547, 375, 44, 15), on && was.iter().any(|x| *x != 0), |ui| button(ui, tl("Reset")).clicked()) {
        b.fill(0);
    }
    let Some(all) = all.filter(|_| b != was) else { return };
    match at {
        Some(i) if b.iter().all(|x| *x == 0) => drop(all.remove(i)),
        Some(i) => all[i].data = b.into(),
        None => all.push(openck_esp::Field::new(Sig(*b"PFO2"), b)),
    }
}

// ---- Location and Package Target ----

fn ends(ui: &mut Ui, b: Board, view: &mut FormView, y: i16, ok: i16, cancel: i16) {
    for (x, p, name) in [(ok, Push::Ok, "OK"), (cancel, Push::Cancel, "Cancel")] {
        if b.at(ui, (x, y, 50, 14), true, |ui| button(ui, tl(name)).clicked()) {
            view.press = Some(p);
        }
    }
}

/// A form as the value of the kind that is chosen.
#[allow(clippy::too_many_arguments)]
fn form_box(ui: &mut Ui, b: Board, place: (i16, i16, i16, i16), on: bool, s: &mut Session, form: &mut Form, view: &mut FormView, id: &'static str, types: &[Sig]) {
    let cur = Some(GlobalId(part(form, view, 1))).filter(|g| on && g.0 != 0);
    let hit = b.at(ui, place, on, |ui| if on { choose(ui, s, view, id, types, cur) } else { button_like(ui, ""); None });
    if let Some(g) = hit.filter(|g| *g != cur) {
        set_part(form, view, 1, g.map_or(0, |g| g.0));
    }
}

const NEAR: Seats = Seats { tick: (27, 138, 119, 14), label: "Select Reference", filter: None, cell: (27, 154, 119, 12), reference: (27, 170, 119, 12) };
const SPECIFIC: Seats = Seats {
    tick: (31, 82, 127, 14),
    label: "Select Reference in Render Window",
    filter: Some((50, 107, 110, 12)),
    cell: (47, 126, 113, 12),
    reference: (47, 148, 114, 12),
};

/// A cell and a reference of it.
fn ref_box(ui: &mut Ui, b: Board, at: Seats, on: bool, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let cur = Some(GlobalId(part(form, view, 1))).filter(|g| on && g.0 != 0);
    if let Some(g) = ref_pick::inside(ui, b, at, on, s, view, "package reference", &Want::default(), cur) {
        set_part(form, view, 1, g.map_or(0, |g| g.0));
    }
}

/// Numbers with names: aliases, inputs.
fn number_box(ui: &mut Ui, b: Board, place: (i16, i16, i16, i16), on: bool, form: &mut Form, view: &mut FormView, list: &[(i64, String)]) {
    let cur = i64::from(part(form, view, 1) as i32);
    let shown = list.iter().find(|x| x.0 == cur).map_or_else(|| if cur < 0 { tl("NONE").to_string() } else { cur.to_string() }, |x| x.1.clone());
    let hit = b.at(ui, place, on, |ui| {
        let w = ui.available_width();
        combo_at(ui, "number", if on { &shown } else { "" }, list.len(), |i| list[i].1.clone(), w).0.flatten()
    });
    if let Some(i) = hit {
        set_part(form, view, 1, list[i].0 as u32);
    }
}

/// Interrupt Data: what a package of each Interrupt Override is given, by the number of the override.
const INTERRUPT: [(u8, &str); 5] = [
    (1, "Spectator: Threat Ref"),
    (2, "ObserveDead: Dead Ref"),
    (3, "Guard Warn: Guarded Ref"),
    (3, "Guard Warn: Trespasser Ref"),
    (4, "Combat: Target Ref"),
];

/// Interrupt Override at the sixth byte.
fn interrupt(form: &Form) -> u8 {
    form.bytes(b"PKDT").and_then(|b| b.get(5).copied()).unwrap_or(0)
}

fn interrupt_data(form: &Form) -> Vec<(i64, String)> {
    let own = interrupt(form);
    INTERRUPT.iter().enumerate().filter(|x| x.1.0 == own).map(|(i, x)| (i as i64, x.1.to_string())).collect()
}

/// The first of them for a value that is just made of this kind.
fn first(list: &[(i64, String)]) -> u32 {
    list.first().map_or(0, |x| x.0 as u32)
}

/// The aliases of the owner quest that are places, or those that are references.
fn aliases(view: &FormView, places: bool) -> Vec<(i64, String)> {
    view.aliases.iter().filter(|a| view.places.contains(&a.0) == places).cloned().collect()
}

/// The inputs that name a target, for a place near it.
fn targets(s: &Session, form: &Form, view: &mut FormView) -> Vec<(i64, String)> {
    let Ok(p) = form.package() else { return Vec::new() };
    let of = if p.is_template() { Some(p.clone()) } else { view.template_of(s, &p).flatten() };
    let Some(Ok(t)) = of.map(|p| p.tree()) else { return Vec::new() };
    p.inputs.iter().filter(|x| matches!(&x.kind[..], "SingleRef" | "TargetSelector")).filter_map(|x| Some((i64::from(x.id?), name_of(s, &t, x.id)))).collect()
}

/// The inputs a condition can be checked on or take.
pub fn data_names(s: &Session, form: &Form, view: &mut FormView) -> Vec<(i64, String)> {
    let Ok(p) = form.package() else { return Vec::new() };
    let of = if p.is_template() { Some(p.clone()) } else { view.template_of(s, &p).flatten() };
    let Some(Ok(t)) = of.map(|p| p.tree()) else { return Vec::new() };
    p.inputs.iter().filter_map(|x| Some((i64::from(x.id?), name_of(s, &t, x.id)))).collect()
}

/// Location (dialog 3317): the numbers of the kinds are the CK's.
fn location(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (rect, _) = ui.allocate_exact_size(vec2(152.0, 295.0) * crate::layout::UNIT, Sense::hover());
    let b = Board { origin: rect.min };
    let on = form.editable;
    let kind = part(form, view, 0);
    let quest = form.link(b"QNAM").is_some();
    for (y, w, k, name) in [
        (4, 140, 7, "At Package Location (second/search locations only)"),
        (25, 140, 6, "Linked Reference"),
        (59, 140, 3, "Near Editor Location"),
        (74, 140, 12, "Near Self"),
        (89, 140, 2, "Near Package Start Location"),
        (105, 42, 1, "In Cell"),
        (121, 140, 0, "Near Reference"),
        (194, 43, 9, "Loc Alias"),
        (216, 43, 8, "Ref Alias"),
        (238, 64, 10, "Interrupt Data"),
        (257, 64, 11, "Packdata Target"),
    ] {
        let h = if k == 7 { 19 } else { 10 };
        // Aliases are those of the owner quest.
        let can = on && (kind == k || match k {
            8 | 9 => quest,
            10 => interrupt(form) != 0,
            _ => true,
        });
        if b.at(ui, (7, y, w, h), can, |ui| radio(ui, kind == k, name).clicked()) && kind != k {
            // The first of the list, as in the CK.
            let value = match k {
                8 | 9 => first(&aliases(view, k == 9)),
                10 => first(&interrupt_data(form)),
                11 => first(&targets(s, form, view)),
                _ => 0,
            };
            set_kind(form, view, k, value);
        }
    }
    let kind = part(form, view, 0);
    b.text(ui, (3, 40, 57, 8), tl("Keyword"), Align::Max);
    form_box(ui, b, (63, 38, 79, 12), on && kind == 6, s, form, view, "KYWD", &[Sig(*b"KYWD")]);
    form_box(ui, b, (51, 104, 92, 12), on && kind == 1, s, form, view, "CELL", &[Sig(*b"CELL")]);
    b.text(ui, (0, 155, 26, 9), tl("Cell"), Align::Max);
    b.text(ui, (0, 171, 26, 10), tl("Ref"), Align::Max);
    ref_box(ui, b, NEAR, on && kind == 0, s, form, view);
    number_box(ui, b, (51, 193, 92, 12), on && kind == 9, form, view, &aliases(view, true));
    number_box(ui, b, (51, 215, 92, 12), on && kind == 8, form, view, &aliases(view, false));
    number_box(ui, b, (72, 237, 71, 12), on && kind == 10, form, view, &interrupt_data(form));
    let list = if kind == 11 { targets(s, form, view) } else { Vec::new() };
    number_box(ui, b, (72, 256, 71, 12), on && kind == 11, form, view, &list);
    ends(ui, b, view, 276, 10, 93);
}

/// The kinds of forms the CK lets be the object of a target.
fn object_sigs(form: &Form, view: &FormView) -> Vec<Sig> {
    let path = || {
        let p = value_at(form, view)?.0;
        let ValueDef::Struct(d) = &sub_def(form.value.def, &p)?.value else { return None };
        let ValueDef::Union(u) = d.fields.get(1)? else { return None };
        u.variants.iter().find(|v| v.name() == "Object ID")
    };
    match path() {
        Some(ValueDef::Int(IntDef { format: IntFormat::FormId(t), .. })) => t.iter().map(|t| Sig(*t)).collect(),
        _ => vec![Sig(*b"FLST")],
    }
}

/// Package Target (dialog 394).
fn target(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (rect, _) = ui.allocate_exact_size(vec2(186.0, 361.0) * crate::layout::UNIT, Sense::hover());
    let b = Board { origin: rect.min };
    let on = form.editable;
    let kind = part(form, view, 0);
    let quest = form.link(b"QNAM").is_some();
    for place in [(17, 24, 150, 38), (17, 65, 150, 107), (18, 178, 151, 60), (18, 242, 150, 38), (18, 290, 150, 38)] {
        b.frame(ui, place, "");
    }
    let names = [(6, 6, "Self"), (24, 3, "Linked Reference"), (66, 0, "Specific Reference"), (177, 1, "Any Object"), (242, 4, "Ref Alias"), (290, 5, "Interrupt Data")];
    for (y, k, name) in names {
        let now = kind == k || k == 1 && kind == 2;
        let can = on && (now || match k {
            4 => quest,
            5 => interrupt(form) != 0,
            _ => true,
        });
        let w = 20 + 6 * name.len() as i16;
        ui.painter().rect_filled(b.rect((24, y, w, 10)), 0.0, ui.visuals().panel_fill);
        if b.at(ui, (24, y, w, 10), can, |ui| radio(ui, now, name).clicked()) && !now {
            let value = match k {
                4 => first(&aliases(view, false)),
                5 => first(&interrupt_data(form)),
                _ => 0,
            };
            set_kind(form, view, k, value);
        }
    }
    let kind = part(form, view, 0);
    b.text(ui, (20, 43, 49, 8), tl("Keyword"), Align::Max);
    form_box(ui, b, (73, 40, 89, 12), on && kind == 3, s, form, view, "KYWD", &[Sig(*b"KYWD")]);
    b.text(ui, (20, 128, 24, 9), tl("Cell"), Align::Max);
    b.text(ui, (20, 151, 24, 10), tl("Ref"), Align::Max);
    b.text(ui, (20, 109, 27, 10), tl("Filter"), Align::Max);
    ref_box(ui, b, SPECIFIC, on && kind == 0, s, form, view);
    b.text(ui, (20, 206, 49, 8), tl("Object ID"), Align::Max);
    let types = if kind == 1 { object_sigs(form, view) } else { Vec::new() };
    form_box(ui, b, (72, 202, 89, 12), on && kind == 1, s, form, view, "package object", &types);
    b.text(ui, (20, 223, 49, 8), tl("Object Type"), Align::Max);
    object_type(ui, b, on && matches!(kind, 1 | 2), form, view);
    b.text(ui, (20, 262, 49, 8), tl("Ref Alias"), Align::Max);
    number_box(ui, b, (72, 258, 89, 12), on && kind == 4, form, view, &aliases(view, false));
    b.text(ui, (20, 310, 49, 8), tl("Interrupt Data"), Align::Max);
    number_box(ui, b, (73, 306, 89, 12), on && kind == 5, form, view, &interrupt_data(form));
    ends(ui, b, view, 339, 30, 102);
}

/// The type of the object: choosing one makes the target of that kind, None gives the object back.
fn object_type(ui: &mut Ui, b: Board, on: bool, form: &mut Form, view: &mut FormView) {
    let list = object_types(form, view);
    let cur = if part(form, view, 0) == 2 { i64::from(part(form, view, 1)) } else { 0 };
    let shown = list.iter().find(|x| x.0 == cur).map_or("", |x| x.1);
    let hit = b.at(ui, (72, 220, 89, 12), on, |ui| {
        let w = ui.available_width();
        combo_at(ui, "object type", if on { shown } else { "" }, list.len(), |i| list[i].1.to_string(), w).0.flatten()
    });
    match hit.map(|i| list[i].0) {
        Some(0) => set_kind(form, view, 1, 0),
        Some(x) => set_kind(form, view, 2, x as u32),
        None => {}
    }
}

fn object_types(form: &Form, view: &FormView) -> Vec<(i64, &'static str)> {
    let find = || {
        let p = value_at(form, view)?.0;
        let ValueDef::Struct(d) = &sub_def(form.value.def, &p)?.value else { return None };
        let ValueDef::Union(u) = d.fields.get(1)? else { return None };
        match u.variants.iter().find(|v| v.name() == "Object Type")? {
            ValueDef::Int(IntDef { format: IntFormat::Enum(e), .. }) => Some(e.names.iter().map(|x| (x.0, x.1)).collect()),
            _ => None,
        }
    };
    find().unwrap_or_default()
}

// ---- The other pages ----

/// Set all or Clear all interrupt flags: the nine the CK has.
pub fn interrupts<const ON: bool>(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl(if ON { "Set all interrupt flags" } else { "Clear all interrupt flags" })).clicked() {
        let Some(mut b) = form.bytes(b"PKDT").filter(|b| b.len() >= 10) else { return };
        for (_, _, bit, _) in FLAGS.iter().filter(|f| f.1) {
            put_bit(&mut b, 8, *bit, ON);
        }
        // Greet corpse behavior is not among the overrides.
        put_bit(&mut b, 8, 3, ON);
        view.note(form.set_bytes(b"PKDT", Some(&b)));
    }
}

const MONTHS: [&str; 17] = [
    "-Any-", "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    "Spring (MAM)", "Summer (JJA)", "Autumn (SON)", "Winter (DJF)",
];

pub fn month(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut b) = form.bytes(b"PSDT").filter(|b| !b.is_empty()) else { return ui.disable() };
    let cur = (b[0] as i8 + 1).max(0) as usize;
    let w = ui.available_width();
    let shown = MONTHS.get(cur).map_or_else(|| b[0].to_string(), |n| tl(n).to_string());
    if let Some(k) = combo_at(ui, "month", &shown, MONTHS.len(), |i| tl(MONTHS[i]).to_string(), w).0.flatten() {
        b[0] = (k as i8 - 1) as u8;
        view.note(form.set_bytes(b"PSDT", Some(&b)));
    }
}

fn event(form: &Form, name: &str, field: &str) -> Option<Path> {
    inside(form, &member(form, name)?, field)
}

/// The idle of one of the three events: `N` is On Begin, On End, On Change.
pub fn idle<const N: usize>(form: &Form, _: &FormView) -> Option<(Path, &'static str)> {
    Some((event(form, EVENTS[N], "Idle")?, ""))
}

/// The minutes are asked for only with an hour.
pub fn at_hour(form: &Form, _: &FormView) -> bool {
    form.bytes(b"PSDT").and_then(|b| b.get(3).copied()).is_some_and(|h| h as i8 >= 0)
}

/// Whole hours in the record, a fraction in the window of the CK.
pub fn duration(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    crate::layout::change(form, view, b"PSDT", "Duration (Hours)", |v| {
        let openck_model::Value::Int(x) = v else { return false };
        ui.add(egui::DragValue::new(x).range(i32::MIN..=i32::MAX).custom_formatter(|n, _| format!("{n:.4}"))).changed()
    });
}

const EVENTS: [&str; 3] = ["OnBegin", "OnEnd", "OnChange"];

pub fn event_topic<const N: usize>(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let path = event(form, EVENTS[N], "Topic Data");
    topic(ui, s, form, view, path, "event topic");
}

pub fn event_code<const N: usize>(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let f = [crate::fragments::package_begin, crate::fragments::package_end, crate::fragments::package_change][N];
    free(ui, view, |ui, view| f(ui, s, form, view));
}

pub fn has_idles(form: &Form, _: &FormView) -> bool {
    form.bytes(b"IDLF").is_some()
}

/// Use Specific Idles: the subrecords of the idles are there or not.
pub fn use_idles(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = has_idles(form, view);
    if tick(ui, &mut on, "Use Specific Idles") {
        if on {
            view.note(form.set_bytes(b"IDLF", Some(&[0])));
            view.note(form.set_bytes(b"IDLC", Some(&[0])));
            view.note(form.set_bytes(b"IDLT", Some(&0f32.to_le_bytes())));
        } else {
            for sig in [b"IDLF", b"IDLC", b"IDLT", b"IDLA", b"IDLB"] {
                view.note(form.set_bytes(sig, None));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    fn open() -> Option<Session> {
        let data = openck_testdata::data_dir()?;
        let game = data.parent().unwrap().to_path_buf();
        Some(Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-editor-test.esp".into()) }).unwrap())
    }

    /// A branch copied with everything under it is the same branch, and the tree is whole.
    #[test]
    fn branches_are_copied() {
        let Some(mut s) = open() else { return };
        let mut n = 0;
        for g in s.package_templates() {
            let p = s.open_form(g).unwrap().package().unwrap();
            let Ok(mut t) = p.tree() else { continue };
            let Some(k) = (1..t.branches.len()).find(|&k| composite_at(&t, k)) else { continue };
            let copy = t.branches[k..t.end(k).unwrap()].to_vec();
            let len = t.branches.len();
            let at = paste(&mut t, Some(0), &copy).unwrap();
            assert_eq!(t.branches[at..], copy[..], "{}", s.describe(g));
            assert_eq!((t.end(0), t.branches.len()), (Some(len + copy.len()), len + copy.len()));
            n += 1;
        }
        assert!(n > 5, "{n}");
    }

    /// The flags of the window are those of the schema, and the kinds of places and targets of the game are all shown.
    #[test]
    fn values_of_the_game_have_a_place() {
        let Some(mut s) = open() else { return };
        let (mut places, mut targets) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        for g in s.forms_of(Sig(*b"PACK")).into_iter().step_by(5) {
            let Ok(p) = s.open_form(g).unwrap().package() else { continue };
            for x in &p.inputs {
                match x.value() {
                    openck_session::logic::package::Value::Location(l) => _ = places.insert(l.kind),
                    openck_session::logic::package::Value::Target(t) => _ = targets.insert(t.kind),
                    _ => {}
                }
            }
        }
        assert!(places.iter().all(|k| (0..=12).contains(k) && !matches!(k, 4 | 5)), "{places:?}");
        assert!(targets.iter().all(|k| (0..=6).contains(k)), "{targets:?}");
        assert!(places.len() > 5 && targets.len() > 3, "{places:?} {targets:?}");
    }

    /// The lists of Interrupt Data and of the aliases hold what the packages of the game have.
    #[test]
    fn numbers_of_the_game_have_names() {
        use openck_session::logic::package::Value as V;
        let Some(mut s) = open() else { return };
        let (mut interrupts, mut named) = (0, [0; 2]);
        let mut quests = std::collections::HashMap::new();
        for g in s.forms_of(Sig(*b"PACK")) {
            let form = s.open_form(g).unwrap();
            let Ok(p) = form.package() else { continue };
            for x in &p.inputs {
                let (kind, value, place) = match x.value() {
                    V::Location(l) => (l.kind, i64::from(l.value as i32), true),
                    V::Target(t) => (t.kind + 4, i64::from(t.value as i32), false),
                    _ => continue,
                };
                if !place && kind == 9 || place && kind == 10 {
                    assert!(interrupt_data(&form).iter().any(|x| x.0 == value), "{} {value}", s.describe(g));
                    interrupts += 1;
                }
                let Some(q) = form.link(b"QNAM").filter(|_| matches!(kind, 8 | 9) && (place || kind == 8)) else { continue };
                let all = quests.entry(q).or_insert_with(|| s.aliases_of(&s.open_form(q).unwrap()));
                if let Some(a) = all.iter().find(|a| i64::from(a.id) == value) {
                    assert_eq!(a.location, place && kind == 9, "{}", s.describe(g));
                    named[usize::from(a.location)] += 1;
                }
            }
        }
        // No package of the game has Interrupt Data: its numbers are only those of the code of the CK.
        assert!(interrupts == 0 && named.iter().all(|n| *n > 0), "{interrupts} {named:?}");
    }

    /// Another kind of place clears its value and keeps the radius; Use Specific Idles comes and goes.
    #[test]
    fn a_place_is_changed() {
        let Some(mut s) = open() else { return };
        let mut done = false;
        for g in s.forms_of(Sig(*b"PACK")) {
            let mut form = s.open_form(g).unwrap();
            let Ok(p) = form.package() else { continue };
            let Some(i) = p.inputs.iter().position(|x| x.kind == "Location") else { continue };
            let mut view = FormView::default();
            view.rows.insert(INPUT, i);
            let radius = part(&form, &view, 2);
            if radius == 0 || part(&form, &view, 1) == 0 {
                continue;
            }
            set_kind(&mut form, &mut view, 12, 0);
            assert!(view.error.is_none(), "{:?}", view.error);
            assert_eq!([0, 1, 2].map(|n| part(&form, &view, n)), [12, 0, radius]);
            done = true;
            break;
        }
        assert!(done);
        // The names of the target come from the schema.
        let target = |x: &Input| matches!(&x.kind[..], "SingleRef" | "TargetSelector");
        let found = s.forms_of(Sig(*b"PACK")).into_iter().find_map(|g| {
            let f = s.open_form(g).ok()?;
            let i = f.package().ok()?.inputs.iter().position(target)?;
            Some((f, i))
        });
        let (form, i) = found.unwrap();
        let mut view = FormView::default();
        view.rows.insert(INPUT, i);
        assert!(object_types(&form, &view).len() > 20 && object_sigs(&form, &view).len() > 20);
    }

    #[test]
    fn idles_come_and_go() {
        let Some(mut s) = open() else { return };
        let ids = s.forms_of(Sig(*b"PACK"));
        let g = ids.into_iter().find(|g| s.open_form(*g).unwrap().bytes(b"IDLF").is_none()).unwrap();
        let mut form = s.open_form(g).unwrap();
        let was = form.value.items.clone();
        for sig in [b"IDLF", b"IDLC"] {
            form.set_bytes(sig, Some(&[0])).unwrap();
        }
        form.set_bytes(b"IDLT", Some(&[0; 4])).unwrap();
        assert!(s.apply(&form).unwrap());
        let mut form = s.open_form(g).unwrap();
        for sig in [b"IDLF", b"IDLC", b"IDLT", b"IDLA", b"IDLB"] {
            form.set_bytes(sig, None).unwrap();
        }
        assert_eq!(form.value.items, was);
        s.undo().unwrap();
    }
}
