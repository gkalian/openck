//! Controls of the windows of the outdoors, textures and body parts that are not one field
//! (docs/ck/form-windows.md#наружный-мир-и-тела).

use eframe::egui::{self, DragValue, Ui};
use openck_model::Value;
use openck_plugins::GlobalId;
use openck_esp::Sig;
use openck_session::{Form, Session};

use crate::columns::left;
use crate::forms::{self, FormView};
use crate::i18n::tl;
use crate::layout::{self, List, Show, change, element};
use crate::list_box::{self, Can, Cell};

type S4 = &'static [u8; 4];
type Place = Option<(Vec<u16>, &'static str)>;

/// The time of day by tens of minutes, as the CK writes it.
pub fn time(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView, field: &str) {
    change(form, view, b"TNAM", field, |v| {
        let Value::Int(x) = v else { return false };
        let show = |x: f64| {
            let (h, m) = (x as i64 / 6, x as i64 % 6 * 10);
            format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h % 24 < 12 { "AM" } else { "PM" })
        };
        ui.add(DragValue::new(x).range(0..=143).clamp_existing_to_range(false).custom_formatter(|x, _| show(x)).custom_parser(parse_time)).changed()
    });
}

/// `5:30 AM`, `17:30` or the number of the record.
fn parse_time(t: &str) -> Option<f64> {
    let t = t.trim().to_lowercase();
    let Some((h, m)) = t.split_once(':') else { return t.parse().ok() };
    let (m, half) = match (m.strip_suffix("am"), m.strip_suffix("pm")) {
        (Some(m), _) => (m, Some(0)),
        (_, Some(m)) => (m, Some(12)),
        _ => (m, None),
    };
    let (h, m): (i64, i64) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    let h = half.map_or(h, |x| h % 12 + x);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some((h * 6 + m / 10) as f64)
}

/// The byte of the moons: the two moons in the high bits, the length of a phase in days below them.
const PHASE: i64 = 0x3F;

pub fn moon(ui: &mut Ui, form: &mut Form, view: &mut FormView, bit: u8, label: &'static str) {
    change(form, view, b"TNAM", "Moons / Phase Length", |v| {
        let Value::Int(x) = v else { return false };
        let mut on = *x >> bit & 1 != 0;
        let changed = layout::tick(ui, &mut on, label);
        if changed {
            *x ^= 1 << bit;
        }
        changed
    });
}

pub fn phase(ui: &mut Ui, form: &mut Form, view: &mut FormView, slide: bool) {
    change(form, view, b"TNAM", "Moons / Phase Length", |v| {
        let Value::Int(x) = v else { return false };
        let mut days = *x & PHASE;
        ui.spacing_mut().slider_width = ui.available_width();
        let changed = if slide {
            layout::slider(ui, egui::Slider::new(&mut days, 0..=PHASE)).changed()
        } else {
            ui.add(DragValue::new(&mut days).range(0..=PHASE)).changed()
        };
        if changed {
            *x = *x & !PHASE | days;
        }
        changed
    });
}

/// Eight phases; it is only shown.
pub fn cycle(ui: &mut Ui, _: &mut Session, form: &mut Form, _: &mut FormView) {
    let x = form.bytes(b"TNAM").and_then(|b| b.last().copied()).unwrap_or(0);
    ui.disable();
    layout::button_like(ui, &((i64::from(x) & PHASE) * 8).to_string());
}

/// 0 is at the bottom.
pub fn volatility(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"TNAM", "Volatility", |v| {
        let Value::Int(x) = v else { return false };
        ui.spacing_mut().slider_width = ui.available_height();
        layout::slider(ui, egui::Slider::new(x, 0..=255).vertical()).changed()
    });
}

fn id(v: &Value) -> i64 {
    if let Value::Int(x) = v { *x } else { 0 }
}

/// The weathers of a climate; the fields of the chosen one are under the table, where the CK edits in the cells.
pub fn weathers(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let down = egui::UiBuilder::new().max_rect(ui.max_rect()).layout(egui::Layout::top_down(egui::Align::Min));
    let ui = &mut ui.new_child(down);
    // A placed control is as high as its place, and this place holds several.
    let line = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
    ui.spacing_mut().interact_size.y = line - 2.0;
    const KEY: &str = "Weather Types";
    let Some(path) = form.path(b"WLST") else { return };
    let mut v = match form.value.get_path(&path) {
        Some(Value::Array(v)) => v.clone(),
        _ => Vec::new(),
    };
    let was = v.clone();
    let mut row = view.row_in(KEY, v.len());
    let int = |v: &Value, k: usize| match v {
        Value::Struct(f) => id(&f[k]),
        _ => 0,
    };
    let name = |x: i64| if x == 0 { String::new() } else { s.editor_id(GlobalId(x as u32)) };
    let size = egui::vec2(ui.available_width(), (ui.available_height() - 3.0 * line).max(line));
    let can = Can { new: if form.editable { &["New"] } else { &[] }, delete: form.editable, ..Can::default() };
    let cols = [left("Weather Type", 0.55), left("Chance", 0.2), left("Global", 0.25)];
    let out = list_box::show(ui, ui.id().with(KEY), size, &cols, v.len(), row, can, &mut |i, c| {
        Cell::from(if c == 1 { int(&v[i], 1).to_string() } else { name(int(&v[i], c)) })
    });
    row = out.row;
    if out.new.is_some() {
        row = v.len();
        v.push(Value::Struct(vec![Value::Int(0), Value::Int(100), Value::Int(0)]));
    }
    if let Some(i) = out.delete.filter(|i| *i < v.len()) {
        v.remove(i);
    }
    view.rows.insert(KEY, row);
    if let Some(Value::Struct(f)) = v.get_mut(row) {
        for (k, key, sig) in [(0, "climate weather", b"WTHR"), (2, "climate global", b"GLOB")] {
            let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), line - 2.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
            let cur = Some(GlobalId(id(&f[k]) as u32)).filter(|g| g.0 != 0);
            if let Some(to) = forms::choose(&mut ui, s, view, key, &[Sig(*sig)], cur) {
                f[k] = Value::Int(to.map_or(0, |g| i64::from(g.0)));
            }
        }
        if let Value::Int(x) = &mut f[1] {
            ui.horizontal(|ui| {
                ui.label(tl("Chance"));
                ui.add(DragValue::new(x).range(0..=100));
            });
        }
    }
    if v != was {
        layout::store(form, view, &path, Value::Array(v));
    }
}

/// What a world takes from its parent is grey, as it is not used from here.
pub fn own(form: &Form, bit: u8) -> bool {
    !has_parent(form) || form.bytes(b"PNAM").and_then(|b| b.first().copied()).unwrap_or(0) >> bit & 1 == 0
}

pub fn has_parent(form: &Form) -> bool {
    form.link(b"WNAM").is_some_and(|g| g.0 != 0)
}

/// `ONAM` whose markers the map does not show: the scale -1 and no offsets.
const HIDDEN: [f32; 4] = [-1.0, 0.0, 0.0, 0.0];

fn map_bytes(x: [f32; 4]) -> Vec<u8> {
    x.into_iter().flat_map(f32::to_le_bytes).collect()
}

pub fn hides_markers(form: &Form) -> bool {
    let read = |b: Vec<u8>| b.as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect::<Vec<_>>();
    form.bytes(b"ONAM").is_some_and(|b| read(b) == HIDDEN)
}

/// Either way the CK forgets the offsets; without the mark the scale is 0.
pub fn hide_markers(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = hides_markers(form);
    if layout::tick(ui, &mut on, "Hide Map Markers") {
        view.note(form.set_bytes(b"ONAM", Some(&map_bytes(if on { HIDDEN } else { [0.0; 4] }))));
    }
}

pub fn map_offset(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str) {
    if hides_markers(form) {
        ui.disable();
    }
    in_cells(ui, form, view, field);
}

/// Units of the game in cells.
pub fn in_cells(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str) {
    const CELL: f32 = 4096.0;
    change(form, view, b"ONAM", field, |v| {
        let Value::Float(x) = v else { return false };
        let mut t = *x / CELL;
        let changed = ui.add(DragValue::new(&mut t).speed(0.1).max_decimals(4)).changed();
        if changed {
            *x = t * CELL;
        }
        changed
    });
}

/// `Set From Ambient`: the ambient colour from all six sides.
pub fn from_ambient(ui: &mut Ui, form: &mut Form, view: &mut FormView, ambient: S4, sides: S4, of: &str) {
    if !layout::button(ui, tl("Set From Ambient")).clicked() {
        return;
    }
    let mut rgb = Vec::new();
    change(form, view, ambient, "Ambient Color", |v| {
        if let Value::Struct(f) = v {
            rgb = f.iter().take(3).cloned().collect();
        }
        false
    });
    for side in ["X+", "X-", "Y+", "Y-", "Z+", "Z-"] {
        change(form, view, sides, &format!("{of}{side}"), |v| {
            let Value::Struct(f) = v else { return false };
            for (f, x) in f.iter_mut().zip(&rgb) {
                *f = x.clone();
            }
            true
        });
    }
}

/// `Clear` beside the path of a file.
pub fn clear(ui: &mut Ui, form: &mut Form, view: &mut FormView, sig: S4) {
    let path = form.path(sig).filter(|p| form.value.get_path(p).is_some());
    let hit = ui.add_enabled_ui(path.is_some(), |ui| layout::button(ui, tl("Clear")).clicked()).inner;
    if let Some(p) = path.filter(|_| hit) {
        view.note(form.value.remove_member(&p));
    }
}

const MAPS: &str = "Maps";
const TEXTURES: [S4; 8] = [b"TX00", b"TX01", b"TX02", b"TX03", b"TX04", b"TX05", b"TX06", b"TX07"];

/// What the maps of the set are, as the CK names them: it depends on Facegen Textures and Has model space normal map.
/// A map a face does not use is not in the list.
fn map_names(form: &Form) -> Vec<(S4, &'static str)> {
    const FACEGEN: u8 = 1 << 1;
    const MODEL_SPACE: u8 = 1 << 2;
    let flags = form.bytes(b"DNAM").and_then(|b| b.first().copied()).unwrap_or(0);
    let last = flags & MODEL_SPACE != 0;
    let names = if flags & FACEGEN == 0 {
        let last = if last { "Specular" } else { "Backlight Mask" };
        ["Diffuse", "Normal/Gloss", "Environment Mask", "Glow", "Height", "Environment", "Multilayer", last]
    } else {
        ["Diffuse", "Normal/Gloss", "", "Subsurface Tint", "Detail map", "", "", if last { "Specular" } else { "" }]
    };
    TEXTURES.into_iter().zip(names).filter(|x| !x.1.is_empty()).collect()
}

pub fn maps(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let text = |sig| form.path(sig).filter(|p| form.value.get_path(p).is_some()).map_or(String::new(), |p| s.form_text(form, &p));
    let rows: Vec<_> = map_names(form).into_iter().map(|(sig, name)| (tl(name), text(sig))).collect();
    let row = view.row_of(MAPS);
    let size = ui.available_size();
    let can = Can::default();
    let out = list_box::show(ui, ui.id().with(MAPS), size, &[left("Map", 0.4), left("Filename", 0.6)], rows.len(), row, can, &mut |i, c| {
        Cell::from(if c == 0 { rows[i].0.to_string() } else { rows[i].1.clone() })
    });
    view.rows.insert(MAPS, out.row);
}

/// The chosen texture of the set.
pub fn map(form: &Form, view: &FormView) -> Place {
    let sig = map_names(form).get(view.row_of(MAPS))?.0;
    Some((form.path(sig)?, ""))
}

/// Single Pass of a material object: it has a colour of its own instead of a model.
pub fn single_pass(form: &Form, _: &FormView) -> bool {
    form.path(b"DATA").and_then(|p| layout::int_at(form, &p, "Single Pass")).is_some_and(|x| x & 1 == 1)
}

pub fn many_passes(form: &Form, view: &FormView) -> bool {
    !single_pass(form, view)
}

/// «View Property Data»: what the shaders of the model say.
pub fn property_data(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const NAME: &str = "Property Data";
    if layout::button(ui, tl("View Property Data")).clicked() {
        view.under = Some(NAME);
    }
    if view.under != Some(NAME) {
        return;
    }
    let id = egui::Id::new((NAME, form.form));
    let mut text = ui.data(|d| d.get_temp::<String>(id));
    let text = text.get_or_insert_with(|| {
        let file = s.form_model(form, b"MODL", b"MODS").and_then(|m| s.fs.read(&m.path).ok().flatten());
        file.map_or_else(|| tl("The model is not found").to_string(), |b| shader_text(&b))
    });
    ui.data_mut(|d| d.insert_temp(id, text.clone()));
    let mut open = !crate::dock::escape(ui.ctx(), id);
    crate::dock::window(ui.ctx(), tl(NAME)).id(id).default_pos(crate::dock::middle(ui.ctx())).default_size([460.0, 420.0]).open(&mut open).show(ui.ctx(), |ui| {
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(text.as_str()).monospace()).extend());
        });
    });
    if !open {
        view.under = None;
        ui.data_mut(|d| d.remove::<String>(id));
    }
}

fn shader_text(file: &[u8]) -> String {
    let scene = openck_mesh::nif::Nif::parse(file).and_then(|n| openck_mesh::nif::scene::scene(&n));
    match scene {
        Ok(x) => x.meshes.iter().map(|m| format!("{}\n{:#?}\n{:#?}\n\n", m.name, m.material, m.alpha)).collect(),
        Err(e) => e.to_string(),
    }
}

pub fn has_decal(form: &Form, _: &FormView) -> bool {
    form.path(b"DODT").is_some_and(|p| form.value.get_path(&p).is_some())
}

pub fn decal(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = has_decal(form, view);
    if !layout::tick(ui, &mut on, "Decal Data") {
        return;
    }
    if on {
        change(form, view, b"DODT", "", |_| true);
    } else if let Some(p) = form.path(b"DODT") {
        view.note(form.value.remove_member(&p));
    }
}

/// The diffuse texture of the set of a land texture.
pub fn land_picture(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let file = form.link(b"TNAM").and_then(|g| s.texture_slots(g)).map_or(String::new(), |t| t[0].clone());
    layout::picture_of(ui, s, view, b"TNAM", file.trim_start_matches("textures/").to_string());
}

/// The file of the morphs of a head part of a kind: 0 of races, 1 of expressions, 2 of the character generator.
pub fn morph(form: &Form, kind: i64) -> Place {
    let at = form.list("Parts")?;
    let i = (0..form.value.element_count(&at)).find(|i| layout::number(form, &at, *i, (0, "", "")) == Some(kind))?;
    Some(([&element(form, &at, i)[..], &[1]].concat(), ""))
}

pub fn morph_edit(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, kind: i64) {
    if !layout::button(ui, crate::i18n::short("Edit")).on_hover_text(tl("Choose a file")).clicked() {
        return;
    }
    let before = form.clone();
    if morph(form, kind).is_none()
        && let Some(at) = form.list("Parts")
    {
        let i = form.value.element_count(&at);
        view.note(form.list_add("Parts"));
        layout::set_number(form, view, &at, i, (0, "", ""), kind);
    }
    let Some((p, _)) = morph(form, kind) else { return };
    let was = form.bytes_at(&p);
    layout::browse(s, form, view, &p, "Meshes", &["tri"]);
    // Nothing was chosen: no empty part stays.
    if form.bytes_at(&p) == was {
        *form = before;
    }
}

const PARTS: &str = "Parts";

fn parts(form: &Form) -> Option<(Vec<u16>, usize)> {
    let at = form.list(PARTS)?;
    let n = form.value.element_count(&at);
    Some((at, n))
}

/// The object of a static collection whose places the table shows.
pub fn collected(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some((at, n)) = parts(form) else { return };
    let mut row = view.rows.get(PARTS).copied().unwrap_or(0).min(n.saturating_sub(1));
    let name = |i: usize| layout::number(form, &at, i, (0, "", "")).map_or(String::new(), |x| s.editor_id(GlobalId(x as u32)));
    let shown = if n == 0 { String::new() } else { name(row) };
    egui::ComboBox::from_id_salt(PARTS).width(ui.available_width()).selected_text(shown).truncate().show_ui(ui, |ui| {
        for i in 0..n {
            ui.selectable_value(&mut row, i, name(i));
        }
    });
    view.rows.insert(PARTS, row);
}

pub fn placements(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    const KEY: &str = "Placements";
    let row = view.rows.get(PARTS).copied().unwrap_or(0);
    let places = parts(form).filter(|x| row < x.1).map(|(at, _)| [&element(form, &at, row)[..], &[1]].concat());
    let v: &[Value] = match places.as_ref().and_then(|p| form.value.get_path(p)) {
        Some(Value::Array(a)) => a,
        _ => &[],
    };
    let three = |v: &Value, k: f32| match v {
        Value::Struct(f) => f.iter().map(|x| if let Value::Float(x) = x { format!("{:.2}", x * k) } else { String::new() }).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    };
    let cols = [left("Position", 0.4), left("Rotation", 0.4), left("Scale", 0.2)];
    let size = ui.available_size();
    let can = Can::default();
    let cur = view.row_of(KEY);
    let out = list_box::show(ui, ui.id().with(KEY), size, &cols, v.len(), cur, can, &mut |i, c| {
        let Value::Struct(f) = &v[i] else { return Cell::default() };
        Cell::from(match (c, &f[c]) {
            (0, x) => three(x, 1.0),
            (1, x) => three(x, 1.0_f32.to_degrees()),
            (_, Value::Float(x)) => format!("{x:.4}"),
            _ => String::new(),
        })
    });
    view.rows.insert(KEY, out.row);
}

/// The parts of a body; a double click opens the dialog of one.
pub static BODY_PARTS: List = List {
    table: &[
        (left("Part Name", 0.1), Show::Field(0)),
        (left("Part Type", 0.1), Show::Field(1)),
        (left("Node Name", 0.2), Show::Field(2)),
        (left("VATS Target", 0.2), Show::Field(3)),
        (left("Damage Mult", 0.1), Show::Field(4)),
        (left("Health Perc", 0.1), Show::Field(5)),
        (left("Hit Chance", 0.1), Show::Field(6)),
        (left("Actor Value", 0.15), Show::Field(7)),
        (left("Flags", 0.05), Show::Field(8)),
    ],
    dialog: Some(|_| crate::outdoor_dialogs::BODY_PART),
    ..List::new(
        "Body Parts",
        "Body Parts",
        &[
            (0, "", "Name"),
            (5, "Part Type", "Type"),
            (2, "", "Part Node"),
            (3, "", "VATS Target"),
            (5, "Damage Mult", "Damage Mult"),
            (5, "Health Percent", "Health Percent"),
            (5, "To Hit Chance", "To Hit Chance"),
            (5, "Actor Value", "Actor Value"),
            (5, "Flags", "Flags"),
        ],
    )
};

/// A member of the chosen part of a body.
pub fn part(form: &Form, view: &FormView, k: u16, field: &'static str) -> Place {
    let at = form.list(BODY_PARTS.name)?;
    Some((layout::of_chosen(form, view, &BODY_PARTS, &at, k)?, field))
}

// ---- The light of a cell for a template ----

const LIGHT_CELL: &str = "Lighting from cell";
const LIGHT_ASK: &str = "Lighting from cell asked";

/// The interior to take the values from.
pub fn light_cell(ui: &mut Ui, s: &mut Session, _: &mut Form, view: &mut FormView) {
    let cur = view.rows.get(LIGHT_CELL).map(|g| GlobalId(*g as u32));
    let list = view.lists.entry(LIGHT_CELL).or_insert_with(|| crate::page_knobs::cells_of(s, None));
    let shown = cur.map_or_else(|| tl("NONE").to_string(), |g| crate::ref_pick::cell_name(s, g));
    let w = ui.available_width();
    if let (Some(Some(i)), _) = crate::batch::combo_at(ui, LIGHT_CELL, &shown, list.len(), |i| list[i].1.clone(), w) {
        view.rows.insert(LIGHT_CELL, list[i].0.0 as usize);
    }
}

/// `Get values from cell`: what the game sees in it, with what the cell takes from its own template.
pub fn light_of_cell(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let cell = view.rows.get(LIGHT_CELL).map(|g| GlobalId(*g as u32));
    if ui.add_enabled_ui(cell.is_some(), |ui| layout::button(ui, tl("Get values from cell")).clicked()).inner {
        view.rows.insert(LIGHT_ASK, 1);
    }
    let Some(cell) = cell.filter(|_| view.rows.contains_key(LIGHT_ASK)) else { return };
    let mut end = None;
    let shut = crate::look::dialog_of(ui.ctx(), LIGHT_ASK, tl("Warning"), None, |ui| {
        ui.label(tl("This will replace all current values with values from the selected cell. Continue?"));
        ui.add_space(8.0);
        crate::look::buttons(ui, |ui| {
            if crate::look::push(ui, "Yes").clicked() {
                end = Some(true);
            }
            if crate::look::push(ui, "No").clicked() {
                end = Some(false);
            }
        });
    });
    if end.is_some() || shut {
        view.rows.remove(LIGHT_ASK);
    }
    if end == Some(true) {
        view.note(take_light(s, form, cell));
    }
}

pub fn take_light(s: &Session, form: &mut Form, cell: GlobalId) -> openck_session::Result<()> {
    let light = openck_world::lighting::of_cell(&s.set, cell).and_then(|(own, template, _)| match (own, template) {
        (Some(o), Some(t)) => Some(o.with_template(&t)),
        (o, t) => o.or(t),
    });
    // A cell without light has nothing to give.
    let Some(b) = light.map(|l| l.encode()) else { return Ok(()) };
    let mut data = form.bytes(b"DATA").unwrap_or_default();
    data.resize(data.len().max(b.len()), 0);
    // The sides lie in DALC, and what a cell inherits is not of a template.
    data[..40].copy_from_slice(&b[..40]);
    data[72..88].copy_from_slice(&b[72..88]);
    form.set_bytes(b"DATA", Some(&data))?;
    form.set_bytes(b"DALC", Some(&b[40..72]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The maps of a texture set by its flags: a face has its own names and fewer maps.
    #[test]
    fn maps_of_a_texture_set() {
        use crate::made_game::{game, rec};
        let of = |g: u32, flags: u16| rec(b"TXST", g, &format!("Set{g:x}"), vec![(b"TX00", b"a.dds\0".to_vec()), (b"DNAM", flags.to_le_bytes().to_vec())]);
        let s = game("texture-maps", vec![of(0x800, 0), of(0x801, 4), of(0x802, 2), of(0x803, 6)]);
        let names = |g| map_names(&s.open_form(openck_plugins::GlobalId(g)).unwrap()).iter().map(|x| (x.0[3], x.1)).collect::<Vec<_>>();
        assert_eq!((names(0x800).len(), names(0x800)[7], names(0x801)[7]), (8, (b'7', "Backlight Mask"), (b'7', "Specular")));
        assert_eq!(names(0x802), [(b'0', "Diffuse"), (b'1', "Normal/Gloss"), (b'3', "Subsurface Tint"), (b'4', "Detail map")]);
        assert_eq!(names(0x803).last(), Some(&(b'7', "Specular")));
    }

    /// The light a template takes from a cell is the light the cell has, and the bytes a template does not use stay.
    #[test]
    fn light_from_a_cell() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&openck_session::OpenOptions { game, plugins: vec!["Update.esm".into()], active: openck_session::Active::New("OpenCK-light-test.esp".into()) }).unwrap();
        let g = s.forms_of(Sig(*b"LGTM"))[0];
        let mut form = s.open_form(g).unwrap();
        let old = form.bytes(b"DATA").unwrap();
        let mut n = 0;
        for (cell, _) in crate::page_knobs::cells_of(&mut s, None).into_iter().step_by(40) {
            let Some((own, template, _)) = openck_world::lighting::of_cell(&s.set, cell) else { continue };
            let Some(want) = own.map(|o| template.as_ref().map_or(o, |t| o.with_template(t))).or(template) else { continue };
            take_light(&s, &mut form, cell).unwrap();
            let (data, dalc) = (form.bytes(b"DATA").unwrap(), form.bytes(b"DALC").unwrap());
            assert_eq!((data.len(), dalc.len(), &data[40..72]), (92, 32, &old[40..72]));
            let mut b = data.clone();
            b[40..72].copy_from_slice(&dalc);
            let got = openck_world::lighting::Lighting::decode(&b).unwrap();
            assert_eq!((got.ambient, got.directional, got.fog_near, got.fog_far, got.fade, got.power), (want.ambient, want.directional, want.fog_near, want.fog_far, want.fade, want.power));
            n += 1;
        }
        assert!(n > 10 && form.is_changed());
        s.apply(&form).unwrap();
    }
}
