//! Papyrus scripts of a form: the list in its window and the CK's Script Properties window (dialog 416).

use std::collections::HashSet;

use eframe::egui::{self, DragValue, Rect, RichText, Ui};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::compile::vmad::{AliasScripts, Fragments, Object, Property, QuestFragments, Script, Value, Vmad, property_flag, show as shown};
use openck_session::{QuestAlias, Form, NewProperty, NewScript, PropInfo, PropKind, Session, SessionNames};

use crate::batch::{WIDTH, choices, combo_at};
use crate::forms::{FormView, NONE, choose};
use crate::i18n::tl;
use crate::layout::boxed;
use crate::list_box::{self, Can, Cell, Col};

/// What the list and the window remember.
pub struct ScriptView {
    /// Compiled scripts of the game, read when the list is first drawn.
    names: Option<Vec<String>>,
    row: usize,
    /// The script whose properties are open.
    open: Option<usize>,
    /// Properties of the script by its name.
    props: Option<(String, Vec<PropInfo>, bool)>,
    prop: String,
    item: usize,
    /// The hidden scripts by their lowercase names, read when the choice is first opened.
    hidden: Option<HashSet<String>>,
    show_hidden: bool,
    /// The windows «Add Script Property» and «Add New Script» with what went wrong.
    new_prop: Option<(NewProperty, String)>,
    new_script: Option<(NewScript, String)>,
    /// A new script that is attached when it is compiled.
    awaited: Option<String>,
    compile: Option<String>,
}

impl Default for ScriptView {
    fn default() -> Self {
        ScriptView {
            names: None,
            row: NONE,
            open: None,
            props: None,
            prop: String::new(),
            item: 0,
            hidden: None,
            show_hidden: false,
            new_prop: None,
            new_script: None,
            awaited: None,
            compile: None,
        }
    }
}

impl ScriptView {
    pub fn open_first(&mut self) {
        self.open = Some(0);
    }

    /// Scripts were compiled: what is known about them is read again.
    pub fn compiled(&mut self) {
        (self.names, self.props, self.hidden) = (None, None, None);
    }
}

/// The group "Scripts" of a form window.
pub fn list(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let exact = view.exact;
    // An actor of a leveled list has no scripts of its own.
    if form.sig.0 == *b"NPC_" && s.uses_ready() && s.scripts_barred(form.form) {
        ui.disable();
    }
    let mut draw = |ui: &mut Ui| {
        let mut v = match form.vmad() {
            Ok(v) => v,
            Err(e) => {
                ui.label(RichText::new(e.to_string()).weak());
                return;
            }
        };
        let mut sv = std::mem::take(&mut view.scripts);
        let changed = rows(ui, s, &mut v.scripts, &mut sv, form.sig.0) | window(ui, s, &mut v.scripts, view, &mut sv, (form.form, -1));
        view.compile = sv.compile.take().or(view.compile.take());
        view.scripts = sv;
        if changed {
            view.note(form.set_vmad(&v));
        }
    };
    // In a placed window the frame is the window's.
    if exact { draw(ui) } else { boxed(ui, "Scripts", draw) }
}

/// The script of the fragments among those of the form.
fn fragment_script(v: &Vmad) -> Option<usize> {
    let file = v.fragments.as_ref().map(|f| f.file()).filter(|f| !f.is_empty())?;
    v.scripts.iter().position(|x| x.name.eq_ignore_ascii_case(file))
}

/// Open the properties of the script of the fragments; `false` if there is no such script yet.
pub fn open_fragment(form: &Form, view: &mut FormView) -> bool {
    let i = form.vmad().ok().and_then(|v| fragment_script(&v));
    view.fragment_scripts.open = i;
    i.is_some()
}

/// The window of these properties while it is open.
pub fn fragment_props(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if view.fragment_scripts.open.is_none() {
        return;
    }
    let Ok(mut v) = form.vmad() else { return };
    let mut sv = std::mem::take(&mut view.fragment_scripts);
    sv.open = fragment_script(&v);
    let changed = window(ui, s, &mut v.scripts, view, &mut sv, (form.form, -2));
    view.compile = sv.compile.take().or(view.compile.take());
    view.fragment_scripts = sv;
    if changed {
        view.note(form.set_vmad(&v));
    }
}

/// The scripts of an alias of a quest: they lie in the quest's own data.
pub fn of_alias(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, alias: i16) {
    let exact = view.exact;
    let mut draw = |ui: &mut Ui| {
        let mut v = match form.vmad() {
            Ok(v) => v,
            Err(e) => {
                ui.label(RichText::new(e.to_string()).weak());
                return;
            }
        };
        let mine = |a: &AliasScripts| a.object.alias == alias;
        let mut list = match &v.fragments {
            Some(Fragments::Quest(q)) => q.aliases.iter().flatten().find(|a| mine(a)).map_or(Vec::new(), |a| a.scripts.clone()),
            _ => Vec::new(),
        };
        let mut sv = std::mem::take(&mut view.alias_scripts);
        if view.alias != alias {
            view.alias = alias;
            sv = ScriptView { names: sv.names, ..ScriptView::default() };
        }
        let changed = rows(ui, s, &mut list, &mut sv, *b"ALIA") | window(ui, s, &mut list, view, &mut sv, (form.form, i32::from(alias)));
        view.compile = sv.compile.take().or(view.compile.take());
        view.alias_scripts = sv;
        if !changed {
            return;
        }
        set_alias(&mut v, form.form, alias, list);
        view.note(form.set_vmad(&v));
    };
    if exact { draw(ui) } else { boxed(ui, "Scripts", draw) }
}

/// Give an alias these scripts; none leaves nothing of it.
pub fn set_alias(v: &mut Vmad, quest: GlobalId, alias: i16, list: Vec<Script>) {
    let (version, object_format) = (v.version, v.object_format);
    let new = || Fragments::Quest(QuestFragments { version: 2, aliases: Some(Vec::new()), ..QuestFragments::default() });
    if list.is_empty() && v.fragments.is_none() {
        return;
    }
    let Fragments::Quest(q) = v.fragments.get_or_insert_with(new) else { return };
    let all = q.aliases.get_or_insert_with(Vec::new);
    match all.iter().position(|a| a.object.alias == alias) {
        Some(i) if list.is_empty() => {
            all.remove(i);
        }
        Some(i) => all[i].scripts = list,
        None if list.is_empty() => {}
        None => all.push(AliasScripts { object: Object { form: quest.0, alias, unused: 0 }, version, object_format, scripts: list }),
    }
}

/// The table of scripts and the CK's three buttons at its right.
fn rows(ui: &mut Ui, s: &Session, v: &mut Vec<Script>, sv: &mut ScriptView, sig: [u8; 4]) -> bool {
    const SIDE: f32 = 73.0;
    let mut changed = false;
    let area = if ui.style().wrap_mode == Some(egui::TextWrapMode::Truncate) {
        ui.max_rect()
    } else {
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 100.0), egui::Sense::hover()).0
    };
    let side = Rect::from_min_max(egui::pos2(area.right() - SIDE, area.top()), area.max);
    let table = Rect::from_min_max(area.min, egui::pos2(side.left() - 10.0, area.bottom()));
    let mut left = ui.new_child(egui::UiBuilder::new().id_salt("scripts").max_rect(table));
    let cols = [Col { title: "Script Name", share: 1.0, center: false }];
    let can = Can { delete: true, open: true, ..Can::default() };
    let id = left.id().with("table");
    let ink = ui.visuals().weak_text_color();
    let out = list_box::show(&mut left, id, table.size(), &cols, v.len(), sv.row, can, &mut |i, _| Cell {
        text: shown(&v[i].name),
        icon: None,
        color: v[i].is_removed().then_some(ink),
    });
    sv.row = out.row;
    if out.open.is_some() {
        sv.open = out.open;
    }
    let place = |k: f32| Rect::from_min_size(side.min + egui::vec2(0.0, 29.0 * k), egui::vec2(SIDE, 22.0));
    let there = sv.row < v.len();
    let put = |ui: &mut Ui, k: f32, on: bool, t: &'static str| {
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(t).max_rect(place(k)));
        child.spacing_mut().button_padding = egui::vec2(3.0, 0.0);
        child.spacing_mut().interact_size = place(k).size();
        if !on {
            child.disable();
        }
        child.add_sized(place(k).size(), egui::Button::new(tl(t)).truncate())
    };
    let add = put(ui, 0.0, true, "Add");
    if put(ui, 2.0, there, "Properties").clicked() {
        sv.open = Some(sv.row);
    }
    if put(ui, 1.0, there, "Remove").clicked() || out.delete.is_some() {
        v.remove(out.delete.unwrap_or(sv.row));
        if sv.row != NONE {
            sv.row = sv.row.min(v.len().saturating_sub(1));
        }
        sv.open = None;
        changed = true;
    }
    let names = sv.names.get_or_insert_with(|| script_names(s));
    // «Pick a Script» of the CK.
    let popup = ui.id().with("add script");
    if add.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let mut picked = sv.awaited.take_if(|a| names.iter().any(|n| n.eq_ignore_ascii_case(a)));
    let close = egui::PopupCloseBehavior::CloseOnClickOutside;
    egui::popup_below_widget(ui, popup, &add, close, |ui| {
        ui.set_min_width(WIDTH);
        let hidden = sv.hidden.get_or_insert_with(|| s.hidden_scripts(names));
        ui.checkbox(&mut sv.show_hidden, tl("Show Hidden Scripts"));
        if ui.selectable_label(false, format!("[{}]", tl("New Script"))).clicked() {
            sv.new_script = Some((NewScript { name: "NewScript".into(), parent: parent_for(sig).into(), ..NewScript::default() }, String::new()));
            ui.memory_mut(|m| m.close_popup());
        }
        let seen: Vec<&String> = names.iter().filter(|n| sv.show_hidden || !hidden.contains(&n.to_lowercase())).collect();
        if let Some(Some(i)) = choices(ui, popup, seen.len(), |i| seen[i].clone(), false) {
            picked = Some(seen[i].clone());
        }
    });
    if let Some(name) = picked.filter(|n| !v.iter().any(|x| x.name.eq_ignore_ascii_case(n.as_bytes()))) {
        v.push(Script { name: name.into_bytes(), ..Script::default() });
        sv.row = v.len() - 1;
        changed = true;
    }
    ask_script(ui, s, sv);
    changed
}

/// What a new script for a form of this type extends; the CK decides so too.
fn parent_for(sig: [u8; 4]) -> &'static str {
    match &sig {
        b"MGEF" => "ActiveMagicEffect",
        b"INFO" => "TopicInfo",
        b"QUST" => "Quest",
        // An alias of a quest.
        b"ALIA" => "ReferenceAlias",
        b"PERK" => "Perk",
        b"SCEN" => "Scene",
        _ => "ObjectReference",
    }
}

/// A row of a dialog: the name of a field and the field.
fn field(ui: &mut Ui, name: &'static str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([110.0, 20.0], egui::Label::new(tl(name)).halign(egui::Align::Max));
        add(ui);
    });
}

fn doc(ui: &mut Ui, text: &mut String) {
    ui.label(tl("Documentation String"));
    ui.add(egui::TextEdit::multiline(text).desired_rows(4).desired_width(360.0));
}

/// The end of a dialog: what went wrong and the buttons. `Some(true)` is OK.
fn end(ui: &mut Ui, error: &str) -> Option<bool> {
    if !error.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    crate::look::buttons(ui, |ui| {
        let ok = crate::look::push(ui, "OK").clicked();
        let no = crate::look::push(ui, "Cancel").clicked();
        (ok || no).then_some(ok)
    })
}

/// «Add New Script» (dialog 439).
fn ask_script(ui: &mut Ui, s: &Session, sv: &mut ScriptView) {
    let Some((mut n, mut error)) = sv.new_script.take() else { return };
    let mut done = None;
    let shut = crate::look::dialog_of(ui.ctx(), "add new script", tl("Add New Script"), None, |ui| {
        field(ui, "Name", |ui| _ = ui.add(egui::TextEdit::singleline(&mut n.name).desired_width(240.0)));
        field(ui, "Extends", |ui| _ = ui.add(egui::TextEdit::singleline(&mut n.parent).desired_width(240.0)));
        field(ui, "", |ui| _ = ui.checkbox(&mut n.hidden, tl("Hide from the editor")));
        field(ui, "", |ui| _ = ui.checkbox(&mut n.conditional, tl("Conditional")));
        doc(ui, &mut n.doc);
        done = end(ui, &error);
    });
    match done {
        Some(true) => match s.new_script(&n) {
            Ok(_) => {
                (sv.awaited, sv.compile) = (Some(n.name.clone()), Some(n.name));
                return;
            }
            Err(e) => error = e.to_string(),
        },
        Some(false) => return,
        None if shut => return,
        None => {}
    }
    sv.new_script = Some((n, error));
}

/// «Add Script Property» (dialog 437).
fn ask_prop(ui: &mut Ui, s: &Session, script: &str, sv: &mut ScriptView) {
    const SIMPLE: [&str; 4] = ["int", "float", "bool", "string"];
    let Some((mut p, mut error)) = sv.new_prop.take() else { return };
    let names = sv.names.get_or_insert_with(|| script_names(s));
    let mut done = None;
    let shut = crate::look::dialog_of(ui.ctx(), "add script property", tl("Add Script Property"), None, |ui| {
        field(ui, "Type", |ui| {
            let name = |i: usize| SIMPLE.get(i).map_or_else(|| names[i - SIMPLE.len()].clone(), |x| x.to_string());
            ui.scope(|ui| {
                if let Some(Some(i)) = combo_at(ui, "property type", &p.ty, SIMPLE.len() + names.len(), name, 180.0).0 {
                    p.ty = name(i);
                }
            });
            ui.checkbox(&mut p.array, tl("Array"));
        });
        field(ui, "Name", |ui| _ = ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(240.0)));
        field(ui, "Initial Value", |ui| _ = ui.add(egui::TextEdit::singleline(&mut p.value).desired_width(240.0)));
        field(ui, "", |ui| _ = ui.checkbox(&mut p.hidden, tl("Hide from the editor")));
        // As in the CK: only a conditional script has such properties.
        let can = s.script_conditional(script);
        field(ui, "", |ui| _ = ui.add_enabled(can, egui::Checkbox::new(&mut p.conditional, tl("Conditional"))));
        doc(ui, &mut p.doc);
        done = end(ui, &error);
    });
    match done {
        Some(true) => match s.add_property(script, &p) {
            Ok(_) => {
                (sv.prop, sv.item, sv.compile) = (p.name, 0, Some(script.into()));
                return;
            }
            Err(e) => error = e.to_string(),
        },
        Some(false) => return,
        None if shut => return,
        None => {}
    }
    sv.new_prop = Some((p, error));
}

fn script_names(s: &Session) -> Vec<String> {
    s.scripts().into_iter().filter(|x| x.compiled.is_some()).map(|x| x.name).collect()
}

/// Script Properties; what is set there is in the form at once, OK and Cancel are the form's.
fn window(ui: &mut Ui, s: &mut Session, v: &mut [Script], view: &mut FormView, sv: &mut ScriptView, id: (GlobalId, i32)) -> bool {
    let Some(script) = sv.open.and_then(|i| v.get_mut(i)) else { return false };
    let name = shown(&script.name);
    if sv.props.as_ref().is_none_or(|p| p.0 != name) {
        let (props, whole) = s.script_props(&name);
        if !props.iter().any(|p| p.name.eq_ignore_ascii_case(&sv.prop)) {
            sv.prop = props.first().map_or(String::new(), |p| p.name.clone());
        }
        sv.props = Some((name.clone(), props, whole));
    }
    let Some((_, props, whole)) = sv.props.take() else { return false };
    let window = egui::Id::new(("script properties", id));
    let mut open = true;
    let mut changed = false;
    let title = format!("{}: {name}", tl("Script Properties"));
    let mut body = |ui: &mut Ui| {
        if !whole {
            ui.label(RichText::new(tl("No compiled script: not all properties are known")).weak());
        }
        if props.is_empty() && script.properties.is_empty() {
            ui.label(tl("The script has no properties"));
            ui.horizontal(|ui| {
                add_property(ui, s, &name, sv);
                if ui.add_enabled(s.script_desk().has(&name), egui::Button::new(tl("Edit Source"))).clicked() {
                    crate::script_editor::ask_open(ui.ctx(), &name);
                }
            });
            return;
        }
        ui.columns(2, |c| {
            changed |= names(&mut c[0], s, script, &props, sv, id.0);
            changed |= value(&mut c[1], s, script, &props, view, sv, id.0);
        });
    };
    let escaped = if ui.layer_id().order == egui::Order::Foreground {
        // Over a dialog: a window would lie under it, out of reach.
        let shut = crate::look::dialog_of(ui.ctx(), "script properties", &title, None, |ui| {
            body(ui);
            ui.add_space(8.0);
            crate::look::buttons(ui, |ui| open = !crate::look::push(ui, "OK").clicked());
        });
        shut || !open
    } else {
        let escaped = crate::dock::escape(ui.ctx(), window);
        crate::dock::window(ui.ctx(), title)
            .id(window)
            .default_size([620.0, 340.0])
            .default_pos(ui.max_rect().left_bottom() + egui::vec2(20.0, 20.0))
            .open(&mut open)
            .show(ui.ctx(), body);
        escaped
    };
    ask_prop(ui, s, &name, sv);
    // After a compilation they are read again.
    sv.props = Some((name, props, whole));
    if !open || escaped {
        sv.open = None;
    }
    changed
}

fn names(ui: &mut Ui, s: &mut Session, script: &mut Script, props: &[PropInfo], sv: &mut ScriptView, owner: GlobalId) -> bool {
    let mut changed = false;
    // Values whose property the script no longer has are kept, and shown to be removed.
    let lost: Vec<String> =
        script.properties.iter().map(|p| shown(&p.name)).filter(|n| !props.iter().any(|p| p.name.eq_ignore_ascii_case(n))).collect();
    let all: Vec<(&str, bool)> = props.iter().map(|p| (&p.name[..], true)).chain(lost.iter().map(|n| (&n[..], false))).collect();
    let cols = [("Property Name", 0.4), ("Type", 0.25), ("Data Value", 0.35)].map(|(title, share)| Col { title, share, center: false });
    let (red, ink) = (ui.visuals().error_fg_color, ui.visuals().weak_text_color());
    let id = ui.id().with("properties");
    let row = all.iter().position(|x| x.0 == sv.prop).unwrap_or(NONE);
    let who = SessionNames::new(s, None);
    let size = egui::vec2(ui.available_width(), 260.0);
    let out = list_box::show(ui, id, size, &cols, all.len(), row, Can::default(), &mut |i, k| {
        let (name, known) = all[i];
        let set = script.property(name);
        let text = match k {
            0 => name.to_string(),
            1 => props.get(i).map_or_else(|| set.map(|p| p.value.type_name()).unwrap_or_default(), |p| p.ty.clone()),
            _ => set.map_or_else(|| "<<Default>>".into(), |p| p.value.to_text(&who)),
        };
        // A property the script no longer has is red, one that is not set is pale.
        Cell { text, icon: None, color: if known { set.is_none().then_some(ink) } else { Some(red) } }
    });
    if let Some(x) = all.get(out.row).filter(|_| out.row != row) {
        sv.prop = x.0.to_string();
        sv.item = 0;
    }
    ui.horizontal(|ui| {
        let name = shown(&script.name);
        add_property(ui, s, &name, sv);
        if ui.add_enabled(s.script_desk().has(&name), egui::Button::new(tl("Edit Source"))).clicked() {
            crate::script_editor::ask_open(ui.ctx(), &name);
        }
        if ui.button(tl("Auto-Fill All")).on_hover_text(tl("Forms whose ID is the name of the property")).clicked() {
            for p in props {
                if script.property(&p.name).is_none() {
                    changed |= fill(s, script, p, owner);
                }
            }
        }
    });
    changed
}

fn add_property(ui: &mut Ui, s: &Session, script: &str, sv: &mut ScriptView) {
    let there = s.script_source(script).is_some();
    let why = tl("Script source file is missing or cannot be edited");
    if ui.add_enabled(there, egui::Button::new(tl("Add Property"))).on_disabled_hover_text(why).clicked() {
        sv.new_prop = Some(Default::default());
    }
}

fn put(script: &mut Script, name: &str, value: Value) {
    match script.properties.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name.as_bytes())) {
        Some(p) => p.value = value,
        None => script.properties.push(Property { name: name.as_bytes().to_vec(), flags: property_flag::EDITED, value }),
    }
}

fn fill(s: &mut Session, script: &mut Script, p: &PropInfo, owner: GlobalId) -> bool {
    let Some((g, alias)) = s.auto_fill(p, owner) else { return false };
    put(script, &p.name, Value::Object(Object { alias, ..Object::form(g.0) }));
    true
}

fn value(ui: &mut Ui, s: &mut Session, script: &mut Script, props: &[PropInfo], view: &mut FormView, sv: &mut ScriptView, owner: GlobalId) -> bool {
    let name = sv.prop.clone();
    let info = props.iter().find(|p| p.name == name);
    let Some(ty) = info.map(|p| p.ty.clone()).or_else(|| script.property(&name).map(|p| p.value.type_name())) else { return false };
    ui.label(format!("{}: {ty}", tl("Property type")));
    if let Some(p) = info.filter(|p| !p.doc.is_empty()) {
        ui.label(RichText::new(&p.doc).weak());
    }
    let mut changed = false;
    let cur = script.property(&name).map(|p| p.value.clone());
    ui.horizontal(|ui| {
        if let Some(p) = info {
            if cur.is_none() && ui.button(tl("Edit Value")).clicked() {
                put(script, &p.name, p.empty());
                changed = true;
            }
            let form = matches!(&p.kind, PropKind::Form(_) | PropKind::Alias) && !p.array;
            if form && ui.button(tl("Auto-Fill")).clicked() {
                match fill(s, script, p, owner) {
                    true => changed = true,
                    false => view.fail(format!("{} {}", tl("No form with the ID"), p.name)),
                }
            }
        }
        if cur.is_some() && ui.button(tl("Clear Value")).clicked() {
            script.properties.retain(|p| !p.name.eq_ignore_ascii_case(name.as_bytes()));
            changed = true;
        }
    });
    let Some(mut x) = cur.filter(|_| !changed) else {
        if !changed {
            ui.label(RichText::new(tl("The script's default value is used")).weak());
        }
        return changed;
    };
    if let Some(p) = info.filter(|p| p.fits(&x)) {
        if edit(ui, s, view, sv, &p.kind, &mut x) {
            put(script, &name, x);
            changed = true;
        }
    } else {
        // Of another type than declared: only shown.
        ui.label(x.to_text(&SessionNames::new(s, None)));
    }
    changed
}

fn edit(ui: &mut Ui, s: &mut Session, view: &mut FormView, sv: &mut ScriptView, kind: &PropKind, x: &mut Value) -> bool {
    /// The elements of an array and the buttons for them.
    fn array<T: Clone>(ui: &mut Ui, item: &mut usize, v: &mut Vec<T>, new: T, text: impl Fn(&T) -> String, mut one: impl FnMut(&mut Ui, &mut T) -> bool) -> bool {
        let mut changed = false;
        egui::ScrollArea::vertical().id_salt("elements").max_height(130.0).show(ui, |ui| {
            for (i, x) in v.iter().enumerate() {
                if ui.selectable_label(*item == i, format!("[{i}] {}", text(x))).clicked() {
                    *item = i;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let n = v.len();
            let there = *item < n;
            if ui.button(tl("Add")).clicked() {
                v.push(new);
                *item = n;
                changed = true;
            }
            if ui.add_enabled(there, egui::Button::new(tl("Remove"))).clicked() {
                v.remove(*item);
                *item = (*item).min(v.len().saturating_sub(1));
                changed = true;
            }
            if ui.add_enabled(there && *item > 0, egui::Button::new(tl("Move Up"))).clicked() {
                v.swap(*item, *item - 1);
                *item -= 1;
                changed = true;
            }
            if ui.add_enabled(*item + 1 < n, egui::Button::new(tl("Move Down"))).clicked() {
                v.swap(*item, *item + 1);
                *item += 1;
                changed = true;
            }
        });
        if let Some(x) = v.get_mut(*item) {
            changed |= one(ui, x);
        }
        changed
    }
    fn number(ui: &mut Ui, x: &mut i32) -> bool {
        ui.add(DragValue::new(x)).changed()
    }
    fn float(ui: &mut Ui, x: &mut f32) -> bool {
        ui.add(DragValue::new(x).speed(0.05).max_decimals(4)).changed()
    }
    fn flag(ui: &mut Ui, x: &mut u8) -> bool {
        let mut on = *x != 0;
        let r = ui.checkbox(&mut on, tl("True")).changed();
        if r {
            *x = u8::from(on);
        }
        r
    }
    fn string(ui: &mut Ui, s: &Session, x: &mut Vec<u8>) -> bool {
        let mut t = s.encoding.decode(x);
        if ui.add(egui::TextEdit::singleline(&mut t).desired_width(f32::INFINITY)).changed()
            && let Ok(b) = s.encoding.encode(&t)
        {
            *x = b;
            return true;
        }
        false
    }
    let mut item = sv.item;
    let new = Object { form: 0, alias: if *kind == PropKind::Alias { 0 } else { -1 }, unused: 0 };
    let r = match x {
        Value::None(_) => false,
        Value::Int(x) => number(ui, x),
        Value::Float(x) => float(ui, x),
        Value::Bool(x) => flag(ui, x),
        Value::String(x) => string(ui, s, x),
        Value::Object(o) => object(ui, s, view, kind, o),
        Value::Ints(v) => array(ui, &mut item, v, 0, |x| x.to_string(), number),
        Value::Floats(v) => array(ui, &mut item, v, 0.0, |x| x.to_string(), float),
        Value::Bools(v) => array(ui, &mut item, v, 0, |x| (*x != 0).to_string(), flag),
        Value::Strings(v) => {
            let e = s.encoding;
            array(ui, &mut item, v, Vec::new(), |x| e.decode(x), |ui, x| string(ui, s, x))
        }
        Value::Objects(v) => {
            let names: Vec<String> = v.iter().map(|o| Value::Object(*o).to_text(&SessionNames::new(s, None))).collect();
            let at: Vec<Object> = v.clone();
            let text = |o: &Object| at.iter().position(|x| x == o).map_or(String::new(), |i| names[i].clone());
            array(ui, &mut item, v, new, text, |ui, o| object(ui, s, view, kind, o))
        }
    };
    sv.item = item;
    r
}

/// A form, chosen in a list or typed, or an alias: its quest and number.
fn object(ui: &mut Ui, s: &mut Session, view: &mut FormView, kind: &PropKind, o: &mut Object) -> bool {
    let was = *o;
    let quest = [Sig(*b"QUST")];
    let sigs: &[Sig] = match kind {
        PropKind::Form(sigs) => sigs,
        _ => &quest,
    };
    let cur = Some(GlobalId(o.form)).filter(|g| g.0 != 0);
    let id = match sigs {
        [] => "any",
        [one] => openck_defs::record(one.0).and_then(|d| std::str::from_utf8(&d.sig).ok()).unwrap_or("?"),
        some => openck_defs::record(some[0].0).map_or("?", |d| d.name),
    };
    ui.horizontal(|ui| {
        if let Some(g) = choose(ui, s, view, id, sigs, cur) {
            o.form = g.map_or(0, |g| g.0);
        }
    });
    if *kind == PropKind::Alias {
        ui.horizontal(|ui| {
            let all = cur.map_or_else(Vec::new, |g| s.quest_aliases(g));
            let name = |a: &QuestAlias| format!("{} ({}){}", a.name, a.id, if a.location { " · Location" } else { "" });
            let now = all.iter().find(|a| a.id == i32::from(o.alias)).map_or_else(|| o.alias.to_string(), name);
            ui.label(tl("Alias"));
            egui::ComboBox::from_id_salt("alias of a property").selected_text(now).width(220.0).show_ui(ui, |ui| {
                for a in &all {
                    ui.selectable_value(&mut o.alias, a.id as i16, name(a));
                }
            });
        });
    }
    *o != was
}
