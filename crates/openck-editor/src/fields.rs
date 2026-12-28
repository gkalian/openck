//! Schema-driven field editor of a form: what widget a value gets comes from its `ValueDef`.
//!
//! FormIDs inside the form are global (`openck_session::Form`). An lstring is shown as text and, once edited,
//! becomes `Value::Str`: `Session::apply` turns it into a string ID for a localized active plugin.

use eframe::egui::{self, Color32, DragValue, RichText, Ui};
use openck_defs::{IntDef, IntFormat, IntType, MemberDef, RecordDef, ValueDef};
use openck_model::{Addable, Item, Path, Value, align, is_element, member_at, sub_def, value_array_resizable};
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::i18n::tl;

/// What a value editor needs to know besides the value.
pub struct Ctx<'a> {
    pub s: &'a Session,
    /// The plugin the form was read from (for lstring lookups).
    pub source: usize,
    pub rec: [u8; 4],
    pub sub: [u8; 4],
    /// The record's parsing context (zero values of new elements).
    pub model: openck_model::Context,
}

fn sig_text(s: [u8; 4]) -> String {
    String::from_utf8_lossy(&s).into_owned()
}

/// A change of the form's subrecord list, made after the rows are drawn.
enum Op {
    Add(Addable),
    Remove(usize),
    RemoveMember(Path),
    /// The array value of a subrecord changed its length: its counter follows.
    Resized(usize),
}

/// Names along a path: the members, `#k` for array elements.
fn path_label(def: &'static RecordDef, path: &[u16]) -> String {
    label_from(def, path, 0)
}

/// The same without the first `from` members: they are clear from where it is shown.
fn label_from(def: &'static RecordDef, path: &[u16], from: usize) -> String {
    let mut parts = Vec::new();
    for n in from + 1..=path.len() {
        if is_element(def, &path[..n]) {
            parts.push(format!("#{}", path[n - 1]));
            continue;
        }
        match member_at(def, &path[..n]) {
            Some(MemberDef::Sub(sd)) => parts.push(format!("{}  {}", sig_text(sd.sig), sd.name)),
            Some(m) if !m.name().is_empty() => parts.push(m.name().to_string()),
            _ => {}
        }
    }
    parts.join(" › ")
}

fn addable_label(def: &'static RecordDef, a: &Addable) -> String {
    match a {
        Addable::Member(p) => path_label(def, p),
        Addable::Element(p) => format!("{} › {}", path_label(def, p), tl("new element")),
    }
}

/// Array elements the path lies in (their paths), the outermost first.
fn element_scopes(def: &'static RecordDef, path: &[u16]) -> Vec<Path> {
    (2..=path.len()).filter(|&n| is_element(def, &path[..n])).map(|n| path[..n].to_vec()).collect()
}

/// The "add" entries of a menu; the chosen one goes to `op`.
fn add_menu(ui: &mut Ui, def: &'static RecordDef, list: Vec<Addable>, op: &mut Option<Op>) {
    if list.is_empty() {
        ui.label(RichText::new(tl("Nothing to add")).weak());
    }
    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        for a in list {
            if ui.button(addable_label(def, &a)).clicked() {
                *op = Some(Op::Add(a));
                ui.close_menu();
            }
        }
    });
}

/// All subrecords of the form, one per row, with adding and removing. Returns `true` if anything changed this frame.
pub fn record(ui: &mut Ui, s: &Session, form: &mut Form) -> bool {
    under(ui, s, form, &[], &[])
}

/// The same for the subrecords under `prefix`, without those under the paths in `skip`.
pub fn under(ui: &mut Ui, s: &Session, form: &mut Form, prefix: &[u16], skip: &[Path]) -> bool {
    let mut changed = false;
    let def = form.value.def;
    let rec = form.sig.0;
    let source = form.source;
    let mut op: Option<Op> = None;
    let ctx_model = form.value.ctx;
    let matched = align(def, &form.original.items, &form.value.items);
    ui.menu_button(format!("➕ {}", tl("Add subrecord")), |ui| {
        let in_element = !prefix.is_empty() && is_element(def, prefix);
        let mut list = form.value.addable(if in_element { prefix } else { &[] });
        list.retain(|a| {
            let (Addable::Member(p) | Addable::Element(p)) = a;
            p.starts_with(prefix) && !skip.iter().any(|x| p.starts_with(x))
        });
        add_menu(ui, def, list, &mut op);
    });
    egui::Grid::new(("fields", form.form.0, prefix))
        .num_columns(2)
        .striped(true)
        .min_col_width(150.0)
        .show(ui, |ui| {
            for (i, m) in matched.iter().enumerate() {
                let item = &form.value.items[i];
                let here = item.path().map_or(prefix.is_empty(), |p| p.starts_with(prefix) && !skip.iter().any(|x| p.starts_with(x)));
                if !here {
                    continue;
                }
                let differs = m.is_none();
                let paint = |t: String| {
                    let t = RichText::new(t);
                    if differs { t.color(Color32::from_rgb(220, 120, 0)) } else { t }
                };
                let path = item.path().cloned();
                let label = match (item, &path) {
                    (Item::Sub { .. } | Item::Raw { .. }, Some(p)) if sub_def(def, p).is_some() => label_from(def, p, prefix.len().min(p.len() - 1)),
                    (Item::Raw { field, .. } | Item::Unknown(field), _) => format!("{}", field.sig),
                    _ => String::new(),
                };
                let value = &form.value;
                ui.horizontal(|ui| {
                    if ui.small_button("✖").on_hover_text(tl("Remove")).clicked() {
                        op = Some(Op::Remove(i));
                    }
                    let r = ui.label(paint(label)).on_hover_text(if differs { tl("Changed") } else { "" });
                    r.context_menu(|ui| {
                        if ui.button(tl("Remove")).clicked() {
                            op = Some(Op::Remove(i));
                            ui.close_menu();
                        }
                        for scope in path.as_deref().map(|p| element_scopes(def, p)).unwrap_or_default() {
                            ui.separator();
                            let name = path_label(def, &scope);
                            ui.menu_button(format!("{} {name}", tl("Add to")), |ui| {
                                add_menu(ui, def, value.addable(&scope), &mut op)
                            });
                            if ui.button(format!("{} {name}", tl("Remove"))).clicked() {
                                op = Some(Op::RemoveMember(scope));
                                ui.close_menu();
                            }
                        }
                    });
                });
                match &mut form.value.items[i] {
                    Item::Sub { path, value } => {
                        let Some(sd) = sub_def(def, path) else {
                            ui.end_row();
                            continue;
                        };
                        let c = Ctx { s, source, rec, sub: sd.sig, model: ctx_model };
                        let id = ui.id().with(("item", i));
                        let len = |v: &Value| if let Value::Array(a) = v { Some(a.len()) } else { None };
                        let before = len(value);
                        ui.vertical(|ui| changed |= edit(ui, &c, &sd.value, value, id, true));
                        if len(value) != before {
                            op = Some(Op::Resized(i));
                        }
                    }
                    Item::Raw { field, reason, .. } => {
                        ui.label(RichText::new(format!("{} B — {} ({reason:?})", field.data.len(), tl("Subrecord stays as bytes"))).weak());
                    }
                    Item::Unknown(field) => {
                        ui.label(RichText::new(format!("{} B — {}", field.data.len(), tl("Not in the schema"))).weak());
                    }
                }
                ui.end_row();
            }
        });
    if let Some(op) = op {
        let r = match op {
            Op::Add(a) => form.value.add(&a).map(|_| ()),
            Op::Remove(i) => form.value.remove_item(i),
            Op::RemoveMember(p) => form.value.remove_member(&p),
            Op::Resized(i) => form.value.sync_value_counter(i),
        };
        let id = ui.id().with(("fields-error", form.form.0, prefix));
        match r {
            Ok(()) => {
                ui.data_mut(|d| d.remove::<String>(id));
                changed = true;
            }
            Err(e) => ui.data_mut(|d| d.insert_temp(id, e.to_string())),
        }
    }
    if let Some(e) = ui.data(|d| d.get_temp::<String>(ui.id().with(("fields-error", form.form.0, prefix)))) {
        ui.colored_label(Color32::RED, e);
    }
    changed
}

/// One value. Returns `true` if it changed.
pub fn edit(ui: &mut Ui, c: &Ctx, def: &'static ValueDef, v: &mut Value, id: egui::Id, top: bool) -> bool {
    match (def, v) {
        (ValueDef::Int(d), Value::Int(x)) => int(ui, c, d, x),
        (ValueDef::Float(_), Value::Float(f)) => {
            let mut t = *f;
            let r = ui.add(DragValue::new(&mut t).speed(0.1).max_decimals(6));
            // Only a real edit writes back: an untouched NaN keeps its bits.
            if r.changed() && t.to_bits() != f.to_bits() {
                *f = t;
                return true;
            }
            false
        }
        (ValueDef::String(_), v @ Value::Str(_)) | (ValueDef::LString(_), v) => text(ui, c, v, id),
        (ValueDef::Bytes(d), Value::Bytes(b)) => {
            let hex: String = b.iter().take(32).map(|x| format!("{x:02X} ")).collect();
            let more = if b.len() > 32 { "…" } else { "" };
            ui.label(RichText::new(format!("{hex}{more}")).monospace().weak())
                .on_hover_text(format!("{}: {} B", d.name, b.len()));
            false
        }
        (ValueDef::Struct(d), Value::Struct(fields)) => {
            let mut changed = false;
            egui::Grid::new(id.with("struct")).num_columns(2).show(ui, |ui| {
                for (i, (fd, fv)) in d.fields.iter().zip(fields.iter_mut()).enumerate() {
                    ui.label(RichText::new(fd.name()).small());
                    ui.vertical(|ui| changed |= edit(ui, c, fd, fv, id.with(i), false));
                    ui.end_row();
                }
            });
            changed
        }
        (ValueDef::Array(d), Value::Array(items)) => {
            let mut changed = false;
            let resizable = value_array_resizable(d, top);
            let head = format!("{} [{}]", d.name, items.len());
            let mut remove = None;
            egui::CollapsingHeader::new(head).id_salt(id).default_open(items.len() <= 8).show(ui, |ui| {
                for (i, e) in items.iter_mut().enumerate() {
                    ui.horizontal_top(|ui| {
                        if resizable && ui.small_button("✖").on_hover_text(tl("Remove element")).clicked() {
                            remove = Some(i);
                        }
                        ui.label(RichText::new(format!("{i}")).weak().monospace());
                        ui.vertical(|ui| changed |= edit(ui, c, d.element, e, id.with(i), false));
                    });
                }
                if resizable && ui.small_button(format!("➕ {}", tl("Add element"))).clicked() {
                    items.push(openck_model::zero_value(d.element, &c.model));
                    changed = true;
                }
            });
            if let Some(i) = remove {
                items.remove(i);
                changed = true;
            }
            changed
        }
        (ValueDef::Union(d), Value::Union(i, inner)) => match d.variants.get(*i as usize) {
            Some(vd) => edit(ui, c, vd, inner, id.with("u"), false),
            None => {
                ui.label(format!("{inner:?}"));
                false
            }
        },
        (ValueDef::Empty(_), _) => {
            ui.label(RichText::new(format!("({})", tl("marker"))).weak());
            false
        }
        (_, v) => {
            ui.label(RichText::new(format!("{v:?}")).weak().monospace());
            false
        }
    }
}

pub fn range(ty: IntType) -> (i64, i64) {
    match ty {
        IntType::U8 => (0, u8::MAX as i64),
        IntType::S8 => (i8::MIN as i64, i8::MAX as i64),
        IntType::U16 => (0, u16::MAX as i64),
        IntType::S16 => (i16::MIN as i64, i16::MAX as i64),
        IntType::U32 => (0, u32::MAX as i64),
        IntType::S32 => (i32::MIN as i64, i32::MAX as i64),
        IntType::U64 | IntType::S64 => (i64::MIN, i64::MAX),
    }
}

fn int(ui: &mut Ui, c: &Ctx, d: &IntDef, x: &mut i64) -> bool {
    let (lo, hi) = range(d.ty);
    let before = *x;
    match d.format {
        IntFormat::Plain => {
            ui.add(DragValue::new(x).range(lo..=hi));
        }
        IntFormat::Enum(e) => {
            let shown = e.name_of(*x).map_or_else(|| format!("{x}"), |n| format!("{n} ({x})"));
            egui::ComboBox::from_id_salt(ui.id().with(d.name)).selected_text(shown).show_ui(ui, |ui| {
                for &(k, n) in e.names {
                    ui.selectable_value(x, k, format!("{n} ({k})"));
                }
            });
        }
        IntFormat::Flags(f) => {
            ui.horizontal(|ui| {
                ui.add(DragValue::new(x).range(lo..=hi).hexadecimal(d.ty.size() * 2, false, true));
                let set: Vec<&str> = f.names.iter().filter(|(b, _)| (*x as u64 >> b) & 1 == 1).map(|(_, n)| *n).collect();
                ui.menu_button("▾", |ui| {
                    for &(bit, name) in f.names {
                        if (bit as usize) >= d.ty.size() * 8 {
                            continue;
                        }
                        let mut on = (*x as u64 >> bit) & 1 == 1;
                        if ui.checkbox(&mut on, format!("{bit:2}  {name}")).changed() {
                            *x = (*x as u64 ^ (1 << bit)) as i64;
                        }
                    }
                });
                ui.label(RichText::new(set.join(", ")).small());
            });
        }
        IntFormat::FormId(_) => {
            ui.horizontal(|ui| {
                ui.add(DragValue::new(x).range(0..=u32::MAX as i64).hexadecimal(8, false, true).speed(0.0));
                let g = GlobalId(*x as u32);
                ui.label(RichText::new(if g.0 == 0 { "NULL".into() } else { c.s.describe(g) }).weak());
            });
        }
    }
    *x != before
}

/// A string or an lstring as text in the session encoding.
fn text(ui: &mut Ui, c: &Ctx, v: &mut Value, id: egui::Id) -> bool {
    let mut t = match v {
        Value::Str(b) => c.s.encoding.decode(b),
        Value::LStringId(0) => String::new(),
        Value::LStringId(sid) => c
            .s
            .lstring(c.source, openck_esp::Sig(c.rec), openck_esp::Sig(c.sub), *sid)
            .unwrap_or_else(|| format!("<{sid:08X}>")),
        other => {
            ui.label(format!("{other:?}"));
            return false;
        }
    };
    let multiline = t.len() > 80 || t.contains('\n');
    let r = if multiline {
        ui.add(egui::TextEdit::multiline(&mut t).desired_width(f32::INFINITY).desired_rows(3))
    } else {
        ui.add(egui::TextEdit::singleline(&mut t).desired_width(320.0))
    };
    let mut changed = false;
    if r.changed() {
        match c.s.encoding.encode(&t) {
            Ok(b) => {
                *v = Value::Str(b);
                ui.data_mut(|d| d.remove::<char>(id));
                changed = true;
            }
            Err(ch) => ui.data_mut(|d| d.insert_temp(id, ch)),
        }
    }
    if let Some(ch) = ui.data(|d| d.get_temp::<char>(id)) {
        ui.colored_label(Color32::RED, format!("{} «{ch}» ({})", tl("The code page has no character"), c.s.encoding.name()));
    }
    changed
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use openck_session::{Active, OpenOptions, Session};

    /// Every form type of the real game goes through the field editor without a window (three forms each).
    #[test]
    fn draws_real_forms() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-editor-test.esp".into()),
        })
        .unwrap();
        let ctx = egui::Context::default();
        let mut forms = 0;
        for t in s.types() {
            for g in s.forms_of(t.sig).into_iter().take(3) {
                let Ok(mut f) = s.open_form(g) else { continue };
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| super::record(ui, &s, &mut f));
                });
                assert!(!f.is_changed(), "{}: drawing changed the form", s.describe(g));
                forms += 1;
            }
        }
        eprintln!("{forms} форм отрисовано");
        assert!(forms > 250);
    }
}
