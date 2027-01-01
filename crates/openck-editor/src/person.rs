//! The controls of the actor's tabs that are not fields of the record as they are: skills and statistics, relationships,
//! sounds, the face (docs/ck/form-windows.md#вкладки-актёра).

use eframe::egui::{self, Color32, DragValue, Ui, vec2};
use openck_plugins::GlobalId;
use openck_session::{Form, RaceFace, Session, race_and_sex};

use crate::actor::{HEAD_PARTS, SOUNDS, TINTS};
use crate::forms::FormView;
use crate::i18n::tl;
use crate::items::SKILLS;
use crate::layout::{self, button, button_like, number, set_number};
use crate::list_box::{self, Can, Cell, Col};

const ACBS_AUTO: u32 = 0x10;
/// Offsets in DNAM: values of skills, their offsets, health, magicka, stamina.
const OFFSETS: usize = 18;
const HEALTH: usize = 36;

fn auto(form: &Form) -> bool {
    form.bytes(b"ACBS").is_some_and(|b| b.len() >= 4 && u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & ACBS_AUTO != 0)
}

fn dnam(form: &Form) -> Option<Vec<u8>> {
    form.bytes(b"DNAM").filter(|b| b.len() >= 42)
}

/// With Auto calc stats the CK writes what it counts; here it is done after an edit of what it is counted from.
pub fn keep_stats(s: &Session, form: &mut Form, view: &mut FormView) {
    if !form.editable || !form.is_changed() || !auto(form) {
        return;
    }
    let mut old = form.clone();
    old.value = form.original.clone();
    if [b"ACBS", b"RNAM", b"CNAM"].iter().all(|x| form.bytes(x) == old.bytes(x)) {
        return;
    }
    let settings = view.stats.get_or_insert_with(|| s.stat_settings());
    let Some((x, mut d)) = s.actor_stats(form, settings).zip(dnam(form)) else { return };
    let was = d.clone();
    d[..18].copy_from_slice(&x.skills);
    for (k, v) in [x.health, x.magicka, x.stamina].into_iter().enumerate() {
        d[HEALTH + k * 2..HEALTH + k * 2 + 2].copy_from_slice(&v.to_le_bytes());
    }
    if d != was {
        view.note(form.set_bytes(b"DNAM", Some(&d)));
    }
}

fn shown(ui: &mut Ui, text: &str) {
    ui.disable();
    button_like(ui, text);
}

fn total(ui: &mut Ui, form: &Form, k: usize) {
    let x = dnam(form).map_or(0, |d| u16::from_le_bytes([d[HEALTH + k * 2], d[HEALTH + k * 2 + 1]]));
    shown(ui, &(x as i16).to_string());
}

fn base(ui: &mut Ui, s: &Session, form: &Form, k: usize) {
    let x = form.link(b"RNAM").and_then(|r| s.race_stats(r)).map_or(0.0, |x| x[k]);
    shown(ui, &(x as i32).to_string());
}

pub fn health(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    total(ui, form, 0);
}

pub fn magicka(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    total(ui, form, 1);
}

pub fn stamina(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    total(ui, form, 2);
}

pub fn base_health(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    base(ui, s, form, 0);
}

pub fn base_magicka(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    base(ui, s, form, 1);
}

pub fn base_stamina(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    base(ui, s, form, 2);
}

pub fn aggro(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut b) = form.bytes(b"AIDT").filter(|b| b.len() >= 20) else { return };
    let mut on = b[6] != 0;
    if crate::layout::tick(ui, &mut on, "Aggro Radius Behavior") {
        b[6] = u8::from(on);
        view.note(form.set_bytes(b"AIDT", Some(&b)));
    }
}

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

/// Counted skills are only shown; otherwise the offset is typed in the row.
pub fn skills(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut d) = dnam(form) else { return };
    let counted = auto(form);
    let cols: &[Col] = if counted {
        &[col("Data Value", 0.4), col("Skill Name", 0.6)]
    } else {
        &[col("Offset", 0.25), col("Total", 0.25), col("Skill Name", 0.5)]
    };
    let row = view.row_of("skills");
    let (id, size) = (ui.id().with(("skills", counted)), ui.available_size());
    let out = list_box::show(ui, id, size, cols, 18, row, Can::default(), &mut |i, c| {
        let (value, offset) = (i32::from(d[i]), i32::from(d[OFFSETS + i] as i8));
        match (counted, c) {
            (true, 0) => value.to_string().into(),
            (false, 0) => offset.to_string().into(),
            (false, 1) => (value + offset).to_string().into(),
            _ => tl(SKILLS[i]).to_string().into(),
        }
    });
    view.rows.insert("skills", out.row);
    if counted {
        return;
    }
    // The field over the cell knows its row by a form; here the row is the number of the skill.
    let start = out.again.filter(|x| x.1 == 0).map(|(i, _, at)| (GlobalId(i as u32), (d[OFFSETS + i] as i8).to_string(), at));
    if let Some((i, text)) = list_box::typed(ui, id, start, false) {
        let x = typed_offset(&text);
        let k = OFFSETS + i.0 as usize;
        if d[k] != x {
            d[k] = x;
            view.note(form.set_bytes(b"DNAM", Some(&d)));
        }
    }
}

fn typed_offset(text: &str) -> u8 {
    text.trim().parse::<i64>().unwrap_or(0).clamp(0, 100) as u8
}

/// Only a model for far away has a distance.
pub fn far_skin(form: &Form, _: &FormView) -> bool {
    form.link(b"ANAM").is_some()
}

/// The skin; without one of its own the actor has that of its race.
pub fn skin(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let types = [openck_esp::Sig(*b"ARMO")];
    let cur = form.link(b"WNAM");
    let of_race = form.link(b"RNAM").and_then(|r| s.race_link(r, b"WNAM", 0)).map_or(String::new(), |g| s.editor_id(g));
    let shown = cur.map_or_else(|| format!("{} ({of_race})", tl("DEFAULT")), |g| s.editor_id(g));
    let list = view.lists.entry("ARMO").or_insert_with(|| crate::batch::forms(s, &types));
    let w = ui.available_width();
    let to = crate::batch::combo_at(ui, "skin", &shown, list.len(), |i| list[i].1.clone(), w).0.map(|i| i.map(|i| list[i].0));
    if let Some(g) = to {
        view.note(form.set_link(b"WNAM", g));
    }
}

/// Relationships are forms of their own: a double click opens one, a new one is made and deleted at once.
pub fn relationships(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let list = view.relations.take().unwrap_or_else(|| s.relations(form.form));
    let cols = [col("Relationship NPC", 0.6), col("Rank", 0.2), col("Type", 0.2)].map(|c| Col { center: true, ..c });
    let row = view.row_of("relations");
    let id = ui.id().with("relations");
    let can = Can { open: true, new: &["New"], delete: true, ..Can::default() };
    let out = list_box::show(ui, id, ui.available_size(), &cols, list.len(), row, can, &mut |i, c| match c {
        0 => list[i].other.clone().into(),
        1 => tl(list[i].rank).to_string().into(),
        _ => list[i].kind.clone().into(),
    });
    view.rows.insert("relations", out.row);
    if let Some(i) = out.open {
        view.open = Some(list[i].form);
    }
    if let Some(i) = out.delete {
        view.drop_relation = Some(list[i].form);
    }
    view.relations = Some(list);
    if out.new.is_some() {
        let r = s.new_relation(form.form);
        if let Ok(g) = r {
            view.open = Some(g);
        }
        view.relations = None;
        view.moved |= r.is_ok();
        view.note(r);
    }
    drop_relation(ui, s, view);
}

fn drop_relation(ui: &mut Ui, s: &mut Session, view: &mut FormView) {
    let Some(g) = view.drop_relation else { return };
    let mut end = None;
    let shut = crate::look::dialog_of(ui.ctx(), "drop relation", tl("Confirm"), None, |ui| {
        ui.label(tl("Are you sure you want to delete the selected relationships?"));
        ui.add_space(8.0);
        crate::look::buttons(ui, |ui| {
            for (text, yes) in [("Yes", true), ("No", false)] {
                if crate::look::push(ui, text).clicked() {
                    end = Some(yes);
                }
            }
        });
    });
    if end == Some(true) {
        let r = s.delete(g).map(|_| ());
        view.relations = None;
        view.moved |= r.is_ok();
        view.note(r);
    }
    if shut || end.is_some() {
        view.drop_relation = None;
    }
}

/// The sounds of the actor, or of the one it inherits them from.
pub fn sounds(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(from) = form.link(b"CSCR") else {
        layout::grid(ui, s, form, view, &SOUNDS);
        return;
    };
    let Some(at) = form.list(SOUNDS.name) else { return };
    let all = s.actor_sounds(from);
    let cols = SOUNDS.table.iter().map(|c| c.0).collect::<Vec<_>>();
    ui.disable();
    let id = ui.id().with("inherited");
    list_box::show(ui, id, ui.available_size(), &cols, all.len(), usize::MAX, Can::default(), &mut |i, c| match c {
        0 => layout::name_in(s, form, view, &at, SOUNDS.cols[0], i64::from(all[i].0)).into(),
        1 => all[i].1.to_string().into(),
        _ => s.editor_id(all[i].2).into(),
    });
}

/// What the race lets the face have; read again when the race or the sex changes.
fn face<'a>(s: &mut Session, form: &Form, view: &'a mut FormView) -> &'a RaceFace {
    let key = if is_race(form) { (Some(form.form), view.female) } else { race_and_sex(form) };
    if view.face.as_ref().is_none_or(|f| f.0 != key) {
        let f = key.0.map(|r| s.race_face(r, key.1)).unwrap_or_default();
        view.face = Some((key, f));
    }
    &view.face.as_ref().unwrap().1
}

/// A choice from the race's forms; none of them is the default.
fn pick(ui: &mut Ui, s: &Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], list: &[(GlobalId, String)]) {
    let cur = form.link(sig);
    let default = tl("DEFAULT");
    let shown = cur.map_or_else(|| default.to_string(), |g| s.editor_id(g));
    let mut to = cur;
    egui::ComboBox::from_id_salt(sig).selected_text(shown).width(ui.available_width()).truncate().show_ui(ui, |ui| {
        ui.selectable_value(&mut to, None, default);
        for (g, n) in list {
            ui.selectable_value(&mut to, Some(*g), n);
        }
    });
    if to != cur {
        view.note(form.set_link(sig, to));
    }
}

pub fn complexion(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let list = face(s, form, view).complexions.clone();
    pick(ui, s, form, view, b"FTST", &list);
}

pub fn hair_color(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let list = face(s, form, view).hair_colors.clone();
    pick(ui, s, form, view, b"HCLF", &list);
}

/// The face from a `.npc` file.
pub fn import(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if !button(ui, tl("Import")).clicked() {
        return;
    }
    let dialog = rfd::FileDialog::new().set_title(tl("Select .NPC file")).add_filter(tl("NPC Data"), &["npc"]).set_directory(&s.game);
    let Some(path) = dialog.pick_file() else { return };
    match std::fs::read(&path) {
        Ok(b) => import_text(s, form, view, &String::from_utf8_lossy(&b)),
        Err(e) => view.note(Err::<(), _>(format!("{}: {e}", path.display()))),
    }
}

fn import_text(s: &mut Session, form: &mut Form, view: &mut FormView, text: &str) {
    let mut new = form.clone();
    let r = s.import_face(&mut new, text);
    if r.is_ok() {
        *form = new;
    }
    view.note(r.and_then(|skipped| match skipped.len() {
        0 => Ok(()),
        _ => Err(openck_session::Error::Other(format!("{}: {}", tl("Lines that do not suit"), skipped.join("; ")))),
    }));
}

/// Types of head parts a head has one of; the others are additional.
const KINDS: [(u32, &str); 6] = [(1, "Face"), (2, "Eyes"), (3, "Hair"), (4, "Facial Hair"), (5, "Scar"), (6, "Eyebrows")];

fn is_race(form: &Form) -> bool {
    form.sig.0 == *b"RACE"
}

/// The list of head parts: of the actor, or of the race for the chosen sex.
fn parts_in(form: &Form, view: &FormView) -> Option<(Vec<u16>, &'static layout::List)> {
    if is_race(form) { Some((crate::race::parts(form, view)?, &crate::race::HEAD_PARTS)) } else { Some((form.list(HEAD_PARTS.name)?, &HEAD_PARTS)) }
}

/// The parts in the record: the row, the form and the type.
fn own_parts(s: &Session, form: &Form, view: &FormView) -> Vec<(usize, GlobalId, u32)> {
    let Some((at, l)) = parts_in(form, view) else { return Vec::new() };
    let one = |i| number(form, &at, i, l.cols[0]).filter(|x| *x != 0).map(|x| (i, GlobalId(x as u32), s.head_part(GlobalId(x as u32)).0));
    (0..form.value.element_count(&at)).filter_map(one).collect()
}

/// The parts every head has: the actor's own, or grey ones of the race.
pub fn base_parts(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let own = own_parts(s, form, view);
    // A race has no other to take from.
    let race = if is_race(form) { Vec::new() } else { face(s, form, view).parts.clone() };
    let row = view.row_of("base parts");
    let id = ui.id().with("base");
    let gray = ui.visuals().weak_text_color();
    let cols = [col("Type", 0.25), col("Head Part", 0.75)];
    let can = Can { delete: true, open: true, ..Can::default() };
    let out = list_box::show(ui, id, ui.available_size(), &cols, KINDS.len(), row, can, &mut |i, c| {
        if c == 0 {
            return tl(KINDS[i].1).to_string().into();
        }
        match own.iter().find(|p| p.2 == KINDS[i].0) {
            Some(p) => s.editor_id(p.1).into(),
            None => {
                if is_race(form) {
                    return tl("(none)").to_string().into();
                }
                let text = race.iter().find(|p| p.1 == KINDS[i].0).map_or(String::new(), |p| p.2.clone());
                Cell { text, icon: None, color: Some(gray) }
            }
        }
    });
    view.rows.insert("base parts", out.row);
    let of = |i: usize| own.iter().find(|p| p.2 == KINDS[i].0);
    if let Some(p) = out.open.and_then(of) {
        view.open = Some(p.1);
    }
    if let Some(p) = out.delete.and_then(of) {
        remove(form, view, p.0);
    }
}

fn remove(form: &mut Form, view: &mut FormView, i: usize) {
    if let Some((at, _)) = parts_in(form, view) {
        view.note(form.value.remove_member(&[&at[..], &[i as u16]].concat()));
        if is_race(form) {
            crate::race::renumber(form, view, &at);
        }
    }
}

fn add(s: &mut Session, form: &mut Form, view: &mut FormView, g: GlobalId) {
    if let Some((at, l)) = parts_in(form, view) {
        let n = form.value.element_count(&at);
        layout::make(s, form, view, l, &at, 0, None);
        set_number(form, view, &at, n, l.cols[0], i64::from(g.0));
    }
}

/// The part of the chosen type.
pub fn choose_part(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(&(kind, ..)) = KINDS.get(view.row_of("base parts")) else { return ui.disable() };
    let cur = own_parts(s, form, view).into_iter().find(|p| p.2 == kind);
    let list: Vec<(GlobalId, String)> = face(s, form, view).fitting.iter().filter(|p| p.1 == kind).map(|p| (p.0, p.2.clone())).collect();
    let shown = cur.map_or_else(|| tl("DEFAULT").to_string(), |p| s.editor_id(p.1));
    let w = ui.available_width();
    match crate::batch::combo_at(ui, "part", &shown, list.len(), |i| list[i].1.clone(), w).0 {
        Some(Some(i)) => match (cur, parts_in(form, view)) {
            (Some(p), Some((at, l))) => set_number(form, view, &at, p.0, l.cols[0], i64::from(list[i].0.0)),
            _ => add(s, form, view, list[i].0),
        },
        Some(None) => {
            if let Some(p) = cur {
                remove(form, view, p.0);
            }
        }
        None => {}
    }
}

/// Parts of other types.
pub fn more_parts(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let other = |k: u32| KINDS.iter().all(|x| x.0 != k);
    let own: Vec<_> = own_parts(s, form, view).into_iter().filter(|p| other(p.2)).collect();
    let row = view.row_of("more parts");
    let id = ui.id().with("more");
    let can = Can { new: &["Add"], delete: true, open: true, ..Can::default() };
    let cols = [col("Type", 0.25), col("Head Part", 0.75)];
    let out = list_box::show(ui, id, ui.available_size(), &cols, own.len(), row, can, &mut |i, c| {
        if c == 0 { tl("Misc").to_string().into() } else { s.editor_id(own[i].1).into() }
    });
    view.rows.insert("more parts", out.row);
    if let Some(i) = out.open {
        view.open = Some(own[i].1);
    }
    if let Some(i) = out.delete {
        remove(form, view, own[i].0);
        return;
    }
    let popup = ui.id().with(("add", "picker"));
    if out.new.is_some() {
        ui.memory_mut(|m| m.open_popup(popup));
    }
    let mut new = out.dropped.filter(|g| s.sig_of(*g).is_some_and(|x| x.0 == *b"HDPT") && other(s.head_part(*g).0));
    if ui.memory(|m| m.is_popup_open(popup)) {
        let under = ui.interact(out.rect.unwrap_or(ui.max_rect()), id.with("under"), egui::Sense::hover());
        let list: Vec<_> = face(s, form, view).fitting.iter().filter(|p| other(p.1)).cloned().collect();
        if let Some(Some(i)) = crate::batch::picker(ui, "add", &under, list.len(), |i| list[i].2.clone(), false) {
            new = Some(list[i].0);
        }
    }
    if let Some(g) = new.filter(|g| own.iter().all(|p| p.1 != *g)) {
        add(s, form, view, g);
    }
}

/// The element of the record with the chosen layer of the race, and that layer's number.
fn tint(s: &mut Session, form: &Form, view: &mut FormView) -> Option<(usize, u16, Option<usize>)> {
    let row = view.row_of("tints");
    let index = face(s, form, view).tints.get(row)?.index;
    let at = form.list(TINTS.name)?;
    Some((row, index, (0..form.value.element_count(&at)).find(|&i| number(form, &at, i, TINTS.cols[0]) == Some(i64::from(index)))))
}

pub fn tints(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let layers = face(s, form, view).tints.clone();
    let mine: Vec<i64> = form.list(TINTS.name).map_or(Vec::new(), |at| {
        (0..form.value.element_count(&at)).filter_map(|i| number(form, &at, i, TINTS.cols[0])).collect()
    });
    let row = view.row_of("tints");
    let gray = ui.visuals().weak_text_color();
    let id = ui.id().with("tints");
    let out = list_box::show(ui, id, ui.available_size(), &[col("Texture", 1.0)], layers.len(), row, Can::default(), &mut |i, _| {
        let name = layers[i].mask.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        // Grey: the actor has nothing of its own there.
        Cell { text: name, icon: None, color: (!mine.contains(&i64::from(layers[i].index))).then_some(gray) }
    });
    view.rows.insert("tints", out.row);
}

const RGB: [(u16, &str, &str); 3] = [(1, "Red", ""), (1, "Green", ""), (1, "Blue", "")];

/// The colour, the strength from 0 to 1 and the number of the preset of the chosen layer.
#[derive(Clone, Copy, PartialEq)]
struct Tint {
    rgb: [u8; 3],
    value: f32,
    preset: i16,
}

fn tint_now(s: &mut Session, form: &Form, view: &mut FormView) -> Option<Tint> {
    let (row, _, own) = tint(s, form, view)?;
    if let Some((i, at)) = own.zip(form.list(TINTS.name)) {
        let get = |c| number(form, &at, i, c).unwrap_or(0);
        return Some(Tint { rgb: RGB.map(|c| get(c) as u8), value: get(TINTS.cols[1]) as f32 / 100.0, preset: get(TINTS.cols[2]) as i16 });
    }
    let l = &face(s, form, view).tints[row];
    let k = l.presets.iter().position(|p| Some(p.color) == l.default);
    Some(k.map_or(Tint { rgb: [0; 3], value: 0.0, preset: -1 }, |k| Tint { rgb: l.presets[k].rgb, value: l.presets[k].value, preset: k as i16 }))
}

fn set_tint(s: &mut Session, form: &mut Form, view: &mut FormView, x: Tint) {
    let Some(((_, index, own), at)) = tint(s, form, view).zip(form.list(TINTS.name)) else { return };
    let i = own.unwrap_or_else(|| {
        let n = form.value.element_count(&at);
        layout::make(s, form, view, &TINTS, &at, 0, None);
        set_number(form, view, &at, n, TINTS.cols[0], i64::from(index));
        n
    });
    for (c, v) in RGB.into_iter().zip(x.rgb) {
        set_number(form, view, &at, i, c, i64::from(v));
    }
    set_number(form, view, &at, i, TINTS.cols[1], (x.value * 100.0).round() as i64);
    set_number(form, view, &at, i, TINTS.cols[2], i64::from(x.preset));
}

fn edit_tint(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, f: impl FnOnce(&mut Ui, &mut Tint)) {
    let Some(was) = tint_now(s, form, view) else {
        ui.disable();
        button_like(ui, "");
        return;
    };
    let mut x = was;
    f(ui, &mut x);
    if x != was {
        set_tint(s, form, view, x);
    }
}

fn part(ui: &mut Ui, x: &mut Tint, k: usize) {
    if ui.add(DragValue::new(&mut x.rgb[k])).changed() {
        x.preset = -1;
    }
}

pub fn tint_red(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    edit_tint(ui, s, form, view, |ui, x| part(ui, x, 0));
}

pub fn tint_green(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    edit_tint(ui, s, form, view, |ui, x| part(ui, x, 1));
}

pub fn tint_blue(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    edit_tint(ui, s, form, view, |ui, x| part(ui, x, 2));
}

/// The colour; a click opens the palette, as Select Color of the CK.
pub fn tint_color(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    edit_tint(ui, s, form, view, |ui, x| {
        if ui.color_edit_button_srgb(&mut x.rgb).on_hover_text(tl("Select Color")).changed() {
            x.preset = -1;
        }
    });
}

pub fn tint_value(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    edit_tint(ui, s, form, view, |ui, x| {
        ui.add(DragValue::new(&mut x.value).speed(0.01).range(0.0..=1.0).max_decimals(2));
    });
}

pub fn tint_slide(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    edit_tint(ui, s, form, view, |ui, x| {
        ui.spacing_mut().slider_width = ui.available_width();
        layout::slider(ui, egui::Slider::new(&mut x.value, 0.0..=1.0).step_by(0.01));
    });
}

pub fn tint_preset(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let row = view.row_of("tints");
    let list = face(s, form, view).tints.get(row).map(|l| l.presets.clone()).unwrap_or_default();
    edit_tint(ui, s, form, view, |ui, x| {
        let cur = usize::try_from(x.preset).ok().and_then(|i| list.get(i)).map_or("", |p| &p.name);
        let combo = egui::ComboBox::from_id_salt("preset").selected_text(cur).width(ui.available_width()).truncate();
        combo.show_ui(ui, |ui| {
            for (i, p) in list.iter().enumerate() {
                let ink = Color32::from_rgb(p.rgb[0], p.rgb[1], p.rgb[2]);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 0.0, ink);
                    if ui.selectable_label(i as i16 == x.preset, &p.name).clicked() {
                        *x = Tint { rgb: p.rgb, value: p.value, preset: i as i16 };
                    }
                });
            }
        });
    });
}

/// Back to what the race gives.
pub fn tint_reset(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let own = tint(s, form, view).and_then(|t| t.2);
    if own.is_none() {
        ui.disable();
    }
    if button(ui, crate::i18n::short("Reset")).clicked()
        && let Some((i, at)) = own.zip(form.list(TINTS.name))
    {
        view.note(form.value.remove_member(&[&at[..], &[i as u16]].concat()));
    }
}

/// Types of features: NAMA is four numbers, all ones for none.
fn feature(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, k: usize, name: &str) {
    let list = face(s, form, view).types[k].clone();
    let mut b = form.bytes(b"NAMA").filter(|b| b.len() >= 16).unwrap_or_else(|| vec![0xFF; 16]);
    let cur = u32::from_le_bytes([b[k * 4], b[k * 4 + 1], b[k * 4 + 2], b[k * 4 + 3]]);
    let mut x = cur;
    let text = |x: u32| if x == u32::MAX { tl("NONE").to_string() } else { format!("{name}{x}") };
    egui::ComboBox::from_id_salt(name).selected_text(text(cur)).width(ui.available_width()).truncate().show_ui(ui, |ui| {
        for t in list {
            ui.selectable_value(&mut x, t, text(t));
        }
    });
    if x != cur {
        b[k * 4..k * 4 + 4].copy_from_slice(&x.to_le_bytes());
        view.note(form.set_bytes(b"NAMA", Some(&b)));
    }
}

pub fn nose(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    feature(ui, s, form, view, 0, "NoseType");
}

pub fn eyes(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    feature(ui, s, form, view, 2, "EyesType");
}

pub fn mouth(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    feature(ui, s, form, view, 3, "LipType");
}

pub fn reset_morphs(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(b) = form.bytes(b"NAM9") else {
        ui.disable();
        button(ui, tl("Reset All"));
        return;
    };
    if button(ui, tl("Reset All")).clicked() {
        // The last number is not one of the sliders.
        let mut to = vec![0; b.len()];
        if b.len() >= 76 {
            to[72..].copy_from_slice(&b[72..]);
        }
        view.note(form.set_bytes(b"NAM9", Some(&to)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::PACKAGES;
    use crate::layout::Layout;
    use eframe::egui::{Event, PointerButton, Pos2, RawInput, Shape};
    use openck_esp::Sig;
    use openck_session::{Active, OpenOptions};

    fn open() -> Option<Session> {
        let game = std::env::var_os("OPENCK_SKYRIM_DIR")?;
        Some(Session::open(&OpenOptions { game: game.into(), plugins: vec!["Skyrim.esm".into()], active: Active::New("T.esp".into()) }).unwrap())
    }

    fn texts(s: &Shape, out: &mut Vec<(String, Pos2)>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            _ => {}
        }
    }

    fn frame(ctx: &egui::Context, events: Vec<Event>, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static Layout) -> Vec<(String, Pos2)> {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0))), events, ..RawInput::default() };
        let out = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| layout::show(ui, s, form, view, l));
        });
        let mut v = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut v));
        v
    }

    /// Press what has this text, the last drawn of them.
    fn press(ctx: &egui::Context, text: &str, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static Layout) {
        for _ in 0..3 {
            frame(ctx, vec![], s, form, view, l);
        }
        let all = frame(ctx, vec![], s, form, view, l);
        let pos = all.iter().rfind(|t| t.0 == text).unwrap_or_else(|| panic!("no {text} in {all:?}")).1;
        let b = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(ctx, vec![Event::PointerMoved(pos)], s, form, view, l);
        frame(ctx, vec![b(true)], s, form, view, l);
        frame(ctx, vec![b(false)], s, form, view, l);
        frame(ctx, vec![], s, form, view, l);
    }

    #[test]
    fn an_offset_is_from_0_to_100() {
        assert_eq!(["7", " 100 ", "250", "-3", "x"].map(typed_offset), [7, 100, 100, 0, 0]);
    }

    #[test]
    fn dialogs_of_elements() {
        let Some(mut s) = open() else { return };
        let l = &crate::dialogs::ACTOR;
        let mut form = s.open_form(GlobalId(0x13BBD)).unwrap();
        let at = form.list(crate::actor::FACTIONS.name).unwrap();
        let rank = crate::actor::FACTIONS.cols[1];
        for (key, kept) in [("Cancel", false), ("OK", true)] {
            let ctx = egui::Context::default();
            let mut view = FormView::default();
            view.page = 2;
            view.element = Some((crate::actor::FACTIONS.name, Box::new(form.clone())));
            view.rows.insert(crate::actor::FACTIONS.name, 0);
            set_number(&mut form, &mut view, &at, 0, rank, 5);
            press(&ctx, key, &mut s, &mut form, &mut view, l);
            assert!(view.element.is_none(), "{key}");
            assert_eq!((form.is_changed(), number(&form, &at, 0, rank) == Some(5)), (kept, kept), "{key}");
        }

        let mut form = s.open_form(GlobalId(0x3EADD)).unwrap();
        let l = &crate::item_dialogs::POTION;
        let at = form.list("Effects").unwrap();
        for (key, kept) in [("Cancel", false), ("OK", true)] {
            let ctx = egui::Context::default();
            let mut view = FormView::default();
            view.effect = Some(Box::new(form.clone()));
            view.rows.insert("Effects", 0);
            let p = [&at[..], &[0, 1]].concat();
            let mut b = form.bytes_at(&p).unwrap();
            b[..4].copy_from_slice(&500f32.to_le_bytes());
            form.set_bytes_at(&p, &b).unwrap();
            let old = i32::from_le_bytes(form.bytes(b"ENIT").unwrap()[..4].try_into().unwrap());
            press(&ctx, key, &mut s, &mut form, &mut view, l);
            assert!(view.effect.is_none(), "{key}");
            assert_eq!(form.is_changed(), kept, "{key}");
            // The price follows the effects.
            let new = i32::from_le_bytes(form.bytes(b"ENIT").unwrap()[..4].try_into().unwrap());
            assert!(!kept || new > 100, "{old} {new}");
        }
    }

    #[test]
    fn stats_follow_the_level() {
        let Some(mut s) = open() else { return };
        let settings = s.stat_settings();
        let (mut same, mut differ) = (0, 0);
        for g in s.forms_of(Sig(*b"NPC_")) {
            let f = s.open_form(g).unwrap();
            let Some((x, d)) = s.actor_stats(&f, &settings).zip(dnam(&f)) else { continue };
            let u = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
            if d[..18] == x.skills && (u(36), u(38), u(40)) == (x.health, x.magicka, x.stamina) { same += 1 } else { differ += 1 }
        }
        eprintln!("характеристики: совпали {same}, разошлись {differ}");
        assert!(same > 3000 && differ == 0);

        let mut form = s.open_form(GlobalId(0x13BBD)).unwrap();
        let mut view = FormView::default();
        keep_stats(&s, &mut form, &mut view);
        assert!(!form.is_changed());
        let was = dnam(&form).unwrap();
        let mut a = form.bytes(b"ACBS").unwrap();
        a[20..22].copy_from_slice(&70i16.to_le_bytes());
        form.set_bytes(b"ACBS", Some(&a)).unwrap();
        keep_stats(&s, &mut form, &mut view);
        let now = dnam(&form).unwrap();
        let health = |d: &[u8]| u16::from_le_bytes([d[36], d[37]]);
        assert_eq!(health(&now), health(&was) + 70);

        let f = s.race_face(GlobalId(0x13746), false);
        assert!(f.tints.len() > 20 && f.complexions.len() > 3 && f.hair_colors.len() > 5 && f.types[0].len() > 10, "{f:?}");
        assert!(!s.relations(GlobalId(0x13BBD)).is_empty());
    }

    /// Grey fields show what the template gives, and the record stays as it is.
    #[test]
    fn data_of_the_template() {
        let Some(mut s) = open() else { return };
        // What the template gives is kept in the record as it was once: actors where the two differ.
        let (mut seen, mut lists) = (0, 0);
        for g in s.forms_of(Sig(*b"NPC_")) {
            let mut form = s.open_form(g).unwrap();
            if crate::actor::own(&form, 1) {
                continue;
            }
            let mut view = FormView::default();
            let Some(from) = view.taken_from(&s, &form, 1) else {
                lists += 1;
                continue;
            };
            let level = |f: &Form| f.bytes(b"ACBS").map(|b| u16::from_le_bytes([b[20], b[21]]) as i16).unwrap();
            let (mine, given) = (level(&form), level(&view.others[&from]));
            if mine == given || mine.unsigned_abs() < 10 || given.unsigned_abs() < 10 || seen > 3 {
                continue;
            }
            seen += 1;
            view.page = 1;
            let ctx = egui::Context::default();
            let l = &crate::dialogs::ACTOR;
            frame(&ctx, vec![], &mut s, &mut form, &mut view, l);
            let all = frame(&ctx, vec![], &mut s, &mut form, &mut view, l);
            assert!(all.iter().any(|t| t.0 == given.to_string()), "{g:?}: {mine} {given} {all:?}");
            assert!(!form.is_changed() && !view.others[&from].is_changed());
        }
        eprintln!("отличаются {seen}, шаблон — список уровней у {lists}");
        assert!(seen > 0 && lists > 100);
    }

    #[test]
    fn costs_and_addiction_of_the_game() {
        let Some(mut s) = open() else { return };
        for (kind, sig) in [(b"SPEL", b"SPIT"), (b"SCRL", b"SPIT"), (b"ENCH", b"ENIT"), (b"INGR", b"ENIT"), (b"ALCH", b"ENIT")] {
            let (mut n, mut float, mut whole, mut addict) = (0, 0, 0, 0);
            for g in s.forms_of(Sig(*kind)) {
                let f = s.open_form(g).unwrap();
                let Some(b) = f.bytes(sig) else { continue };
                addict += usize::from(kind == b"ALCH" && b.len() >= 12 && b[8..12] != [0; 4]);
                if b[4] & 1 != 0 {
                    continue;
                }
                let stored = i32::from_le_bytes(b[..4].try_into().unwrap());
                let at = f.list("Effects").unwrap();
                let c: Vec<f32> = (0..f.value.element_count(&at)).filter_map(|i| crate::spell_effects::cost_of(&s, &f, &at, i)).collect();
                n += 1;
                float += usize::from(c.iter().sum::<f32>() as i32 == stored);
                whole += usize::from(c.iter().map(|x| *x as i32).sum::<i32>() == stored);
            }
            eprintln!("{}: авторасчёт у {n}, сумма дробных {float}, сумма целых {whole}, с зависимостью {addict}", std::str::from_utf8(kind).unwrap());
            assert!(whole >= float && addict == 0);
            assert!(kind != b"INGR" || whole * 10 > n * 9);
        }
    }

    /// Gold is the only item of the game with an icon.
    #[test]
    fn icon_of_gold() {
        let Some(mut s) = open() else { return };
        let f = s.open_form(GlobalId(0xF)).unwrap();
        let file = s.form_text(&f, &f.path(b"ICON").unwrap());
        let b = s.fs.read(&format!("textures/{file}")).unwrap().unwrap();
        let i = crate::look::dds(&b, 128).unwrap();
        assert!(i.size[0] <= 128 && i.size[0] > 16, "{:?}", i.size);

        let mut form = s.open_form(GlobalId(0x3EADD)).unwrap();
        let path = form.path(b"ICON").unwrap();
        form.set_text(&path, file.into_bytes()).unwrap();
        let mut view = FormView::default();
        frame(&egui::Context::default(), vec![], &mut s, &mut form, &mut view, &crate::item_dialogs::POTION);
        assert!(view.pictures[b"ICON"].1.is_some());
    }

    /// A made-up file: there are none in the game.
    #[test]
    fn a_face_is_imported() {
        let Some(mut s) = open() else { return };
        let mut form = s.open_form(GlobalId(0x13BBD)).unwrap();
        let mut view = FormView::default();
        let race = race_and_sex(&form).0.unwrap();
        let man = s.race_face(race, false);
        let f = s.race_face(race, true);
        let eyes = f.fitting.iter().find(|p| p.1 == 2 && f.parts.iter().all(|x| x.0 != p.0) && man.fitting.iter().all(|m| m.0 != p.0)).unwrap().0;
        // Not those the race has by default.
        let r = s.open_form(race).unwrap();
        let hair = f.hair_colors.iter().find(|h| Some(&h.0) != r.ids(b"HCLF").get(1)).unwrap().0;
        let skin = f.complexions.iter().find(|c| Some(c.0) != r.link(b"DFTF")).unwrap().0;
        let text = format!(
            "Sex:F\r\nRace:{:08X}\r\nSlider2:-0.25\r\nSlider99:1\r\nPreset1:7\r\nWeight:35.5\r\nHairColor:{:X}\r\nComplexion:{:X}\r\nHeadPart:{:X}\r\nHeadPart:{:X}\r\nTintMask4:00302010:0.45\r\n",
            race.0, hair.0, skin.0, eyes.0, race.0
        );
        import_text(&mut s, &mut form, &mut view, &text);
        assert_eq!(race_and_sex(&form), (Some(race), true));
        let real = |sig, i: usize| f32::from_le_bytes(form.bytes(sig).unwrap()[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!((real(b"NAM9", 2), real(b"NAM7", 0)), (-0.25, 35.5));
        assert_eq!(form.bytes(b"NAMA").unwrap()[4], 7);
        assert_eq!((form.link(b"HCLF"), form.link(b"FTST")), (Some(hair), Some(skin)));
        assert_eq!(own_parts(&s, &form, &view), [(0, eyes, 2)]);
        view.rows.insert("tints", 4);
        assert!(tint_now(&mut s, &form, &mut view) == Some(Tint { rgb: [0x10, 0x20, 0x30], value: 0.45, preset: -1 }));
        assert_eq!(form.list_len(TINTS.name), 1);
        let note = view.error.clone().unwrap();
        assert!(note.contains("Slider99") && note.contains(&format!("HeadPart:{:X}", race.0)) && !note.contains("Slider2"), "{note}");

        // Another file changes nothing.
        let was = form.clone();
        import_text(&mut s, &mut form, &mut view, "a: b\nc");
        assert_eq!(own_parts(&s, &form, &view), own_parts(&s, &was, &view));
        assert!(s.apply(&form).unwrap());
    }

    /// The colours, the parts and the sliders of a face: what is set is in the record, and the race's comes back.
    #[test]
    fn faces_are_edited() {
        let Some(mut s) = open() else { return };
        let l = &crate::dialogs::ACTOR;
        let mut form = s.open_form(GlobalId(0x13BBD)).unwrap();
        let mut view = FormView::default();
        view.page = 12;
        let at = form.list(TINTS.name).unwrap();
        let n = form.value.element_count(&at);

        // A layer the actor has none of: the first change adds it, Reset takes it away.
        let layers = face(&mut s, &form, &mut view).tints.clone();
        let mine: Vec<i64> = (0..n).filter_map(|i| number(&form, &at, i, TINTS.cols[0])).collect();
        let row = layers.iter().position(|x| !mine.contains(&i64::from(x.index))).unwrap();
        view.rows.insert("tints", row);
        let x = Tint { rgb: [10, 20, 30], value: 0.4, preset: -1 };
        set_tint(&mut s, &mut form, &mut view, x);
        assert_eq!(form.value.element_count(&at), n + 1);
        assert!(tint_now(&mut s, &form, &mut view) == Some(x));
        let added = tint(&mut s, &form, &mut view).unwrap();
        assert_eq!((added.0, added.1, added.2.is_some()), (row, layers[row].index, true));
        let ctx = egui::Context::default();
        press(&ctx, crate::i18n::short("Reset"), &mut s, &mut form, &mut view, l);
        assert!(!form.is_changed());

        // One of its own is changed in place.
        view.rows.insert("tints", layers.iter().position(|x| mine.contains(&i64::from(x.index))).unwrap());
        set_tint(&mut s, &mut form, &mut view, x);
        assert_eq!(form.value.element_count(&at), n);
        assert!(tint_now(&mut s, &form, &mut view) == Some(x));

        // Eyes: the part of the race, then one of the actor's own, then of the race again.
        let mut form = s.open_form(GlobalId(0x13BBD)).unwrap();
        let eyes = face(&mut s, &form, &mut view).fitting.iter().find(|p| p.1 == 2).unwrap().0;
        let was = own_parts(&s, &form, &view);
        assert!(was.iter().all(|p| p.2 != 2));
        add(&mut s, &mut form, &mut view, eyes);
        let now = own_parts(&s, &form, &view);
        assert_eq!((now.len(), now.iter().find(|p| p.2 == 2).map(|p| p.1)), (was.len() + 1, Some(eyes)));
        assert!(s.apply(&form).unwrap());
        assert_eq!(own_parts(&s, &s.open_form(form.form).unwrap(), &view), now);
        s.undo().unwrap();
        remove(&mut form, &mut view, now.iter().find(|p| p.2 == 2).unwrap().0);
        assert_eq!(own_parts(&s, &form, &view), was);

        // The first slider is dragged to the right end; Reset All leaves the last number.
        let mut form = s.open_form(GlobalId(0x13BBD)).unwrap();
        view.page = 13;
        let ctx = egui::Context::default();
        let old = form.bytes(b"NAM9").unwrap();
        let all = (0..4).map(|_| frame(&ctx, vec![], &mut s, &mut form, &mut view, l)).last().unwrap();
        let width = all.iter().find(|t| t.0 == "Width").unwrap().1;
        let b = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let (from, to) = (width + vec2(120.0, 0.0), width + vec2(900.0, 0.0));
        for e in [vec![Event::PointerMoved(from)], vec![b(from, true)], vec![Event::PointerMoved(to)], vec![b(to, false)], vec![]] {
            frame(&ctx, e, &mut s, &mut form, &mut view, l);
        }
        let new = form.bytes(b"NAM9").unwrap();
        let moved: Vec<usize> = (0..19).filter(|i| new[i * 4..i * 4 + 4] != old[i * 4..i * 4 + 4]).collect();
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!(f32::from_le_bytes(new[moved[0] * 4..moved[0] * 4 + 4].try_into().unwrap()), 1.0);
        press(&ctx, tl("Reset All"), &mut s, &mut form, &mut view, l);
        let reset = form.bytes(b"NAM9").unwrap();
        assert!(reset[..72].iter().all(|b| *b == 0) && reset[72..] == old[72..]);
    }

    #[test]
    fn packages_change_places() {
        let Some(mut s) = open() else { return };
        let l = &crate::dialogs::ACTOR;
        let list = |f: &Form| -> Vec<i64> {
            let at = f.list(PACKAGES.name).unwrap();
            (0..f.value.element_count(&at)).filter_map(|i| number(f, &at, i, PACKAGES.cols[0])).collect()
        };
        let all = s.forms_of(Sig(*b"NPC_"));
        let mut form = all.into_iter().map(|g| s.open_form(g).unwrap()).find(|f| list(f).len() > 2).unwrap();
        let was = list(&form);
        let mut view = FormView::default();
        view.page = 6;
        let ctx = egui::Context::default();
        // Nothing is chosen in a window just opened: there is nothing to move.
        press(&ctx, ">>", &mut s, &mut form, &mut view, l);
        assert!(!form.is_changed() && view.row_of(PACKAGES.name) == crate::forms::NONE);
        view.rows.insert(PACKAGES.name, 0);
        press(&ctx, ">>", &mut s, &mut form, &mut view, l);
        let mut want = was.clone();
        want.swap(0, 1);
        assert_eq!((list(&form), view.rows[PACKAGES.name]), (want, 1));
        press(&ctx, "<<", &mut s, &mut form, &mut view, l);
        assert_eq!((list(&form), view.rows[PACKAGES.name]), (was, 0));
        assert!(!form.is_changed());
    }
}
