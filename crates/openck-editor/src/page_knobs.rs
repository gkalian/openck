//! Controls of the windows with pages: waters, cells, sounds and tracks of music
//! (docs/ck/form-windows.md#окна-со-вкладками).

use eframe::egui::{self, DragValue, Ui};
use openck_model::Value;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};
use openck_world::CellKind;
use openck_world::lighting::{self, Lighting};

use crate::columns::left;
use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{self, List, W, change};
use crate::list_box::{self, Can, Cell};
use crate::reference::{everywhere, flow, set_velocity, velocity};

type S4 = &'static [u8; 4];
type Place = Option<(Vec<u16>, &'static str)>;

/// One of the choices of a page that is not kept in the record.
pub fn side(ui: &mut Ui, view: &mut FormView, key: &'static str, names: &[&'static str]) {
    let mut row = view.rows.get(key).copied().unwrap_or(0);
    egui::ComboBox::from_id_salt(key).width(ui.available_width()).selected_text(tl(names[row])).show_ui(ui, |ui| {
        for (i, n) in names.iter().enumerate() {
            ui.selectable_value(&mut row, i, tl(n));
        }
    });
    view.rows.insert(key, row);
}

const LAYER: &str = "Noise layer";
const LAYERS: [&str; 3] = ["Layer One", "Layer Two", "Layer Three"];
const NOISE: [S4; 4] = [b"NAM2", b"NAM3", b"NAM4", b"NAM5"];

pub fn layer(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    side(ui, view, LAYER, &["Noise Layer One", "Noise Layer Two", "Noise Layer Three", "Flow Normals"]);
}

/// The texture of the chosen layer.
pub fn noise(form: &Form, view: &FormView) -> Place {
    Some((form.path(NOISE[view.rows.get(LAYER).copied().unwrap_or(0)])?, ""))
}

/// Waters older than the fields of the layers keep all three textures in one place; the CK shows those.
fn old_noise(form: &Form, view: &FormView) -> Option<Vec<u16>> {
    let k = view.rows.get(LAYER).copied().unwrap_or(0);
    if there(form, NOISE[k]) {
        return None;
    }
    let p = layout::under(form, &["Old Noise Textures", LAYERS.get(k)?])?;
    form.value.get_path(&p).is_some().then_some(p)
}

pub fn noise_file(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    static NEW: W = W::In(noise, "", layout::What::File("Textures", "dds"));
    match old_noise(form, view) {
        Some(p) => layout::button_like(ui, &s.form_text(form, &p)),
        None => layout::placed(ui, s, form, view, &NEW),
    }
}

pub fn has_flow(form: &Form, _: &FormView) -> bool {
    form.bytes(b"FNAM").and_then(|b| b.first().copied()).unwrap_or(0) & 8 != 0
}

/// Without the flow map its scale is grey and shows 1.
pub fn flow_scale(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    static SCALE: W = W::F(b"DNAM", "Noise Properties - Flowmap Scale", "");
    if has_flow(form, view) {
        return layout::placed(ui, s, form, view, &SCALE);
    }
    ui.disable();
    layout::button_like(ui, "1.0000");
}

/// A number of the chosen layer: the slider up to `hi`, or without it the number itself. Flow normals have none.
pub fn wave(ui: &mut Ui, form: &mut Form, view: &mut FormView, name: &str, hi: Option<f32>) {
    let Some(l) = LAYERS.get(view.rows.get(LAYER).copied().unwrap_or(0)) else {
        ui.disable();
        return layout::button_like(ui, "");
    };
    ranged(ui, form, view, &format!("Noise Properties - {name}>{l}"), 0.0, hi);
}

const FOG: &str = "Fog side";

pub fn fog_side(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    side(ui, view, FOG, &["Above Water", "Under Water"]);
}

pub fn fog(ui: &mut Ui, form: &mut Form, view: &mut FormView, name: &str, range: Option<(f32, f32)>) {
    let under = view.rows.get(FOG).copied().unwrap_or(0) == 1;
    let field = format!("Fog Properties - {}{name}", if under { "Under Water>" } else { "Above Water - " });
    ranged(ui, form, view, &field, range.map_or(0.0, |r| r.0), range.map(|r| r.1));
}

fn ranged(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str, lo: f32, hi: Option<f32>) {
    change(form, view, b"DNAM", field, |v| {
        let Value::Float(x) = v else { return false };
        let Some(hi) = hi else { return ui.add(DragValue::new(x).speed(0.01).max_decimals(4)).changed() };
        let mut t = *x;
        ui.spacing_mut().slider_width = ui.available_width();
        let moved = layout::slider(ui, egui::Slider::new(&mut t, lo..=hi).clamping(egui::SliderClamping::Never)).changed();
        if moved {
            *x = t;
        }
        moved
    });
}

/// The priority of a sound: the slider stands upright with 0 at the top.
pub fn urgency(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"BNAM", "Priority", |v| {
        let Value::Int(x) = v else { return false };
        ui.spacing_mut().slider_width = ui.available_height();
        layout::slider(ui, egui::Slider::new(x, std::ops::RangeInclusive::new(255, 0)).vertical()).changed()
    });
}

/// Zeroes for a velocity.
pub fn reset(ui: &mut Ui, form: &mut Form, view: &mut FormView, sig: S4, of: &str) {
    if layout::button(ui, tl("Reset")).clicked() {
        for axis in ["X", "Y", "Z"] {
            change(form, view, sig, &format!("{of}{axis}"), |v| {
                let was = matches!(v, Value::Float(x) if *x != 0.0);
                *v = Value::Float(0.0);
                was
            });
        }
    }
}

/// A velocity of the water of a cell, 0 is linear and 1 is angular: the same data as those of a reference of water.
pub fn current(ui: &mut Ui, form: &mut Form, view: &mut FormView, k: usize, axis: usize) {
    let mut v = velocity(form, k);
    let there = everywhere(&flow(form)).is_some();
    if ui.add_enabled(there, DragValue::new(&mut v[axis]).speed(0.01).fixed_decimals(4)).changed() && v[axis].is_finite() {
        view.note(set_velocity(form, k, v));
    }
}

pub fn stop_current(ui: &mut Ui, form: &mut Form, view: &mut FormView, k: usize) {
    if layout::button(ui, tl("Reset")).clicked() && velocity(form, k) != [0.0; 3] {
        view.note(set_velocity(form, k, [0.0; 3]));
    }
}

/// Out of doors there is water everywhere: the CK does not let Has Water be changed.
pub fn indoors(form: &Form, _: &FormView) -> bool {
    form.bytes(b"DATA").and_then(|b| b.first().copied()).unwrap_or(0) & 1 != 0
}

pub fn has_water(form: &Form, _: &FormView) -> bool {
    form.bytes(b"DATA").and_then(|b| b.first().copied()).unwrap_or(0) & 2 != 0
}

/// The water of a cell without one of its own, by the number the CK has it under.
const DEFAULT_WATER: GlobalId = GlobalId(0x18);

pub fn cell_water(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    static WATER: W = W::V(b"XCWT", "Water");
    if has_water(form, view) {
        return layout::placed(ui, s, form, view, &WATER);
    }
    ui.disable();
    let shown = s.editor_id(form.link(b"XCWT").unwrap_or(DEFAULT_WATER));
    layout::button_like(ui, if shown.is_empty() { tl("NONE") } else { &shown });
}

const INSIDE: u8 = 1;
const TRAVEL: u8 = 4;

/// One cannot travel from an interior: there the bit allows it, and the CK shows the opposite of it.
fn stays(data: u8) -> bool {
    (data & TRAVEL != 0) != (data & INSIDE != 0)
}

pub fn no_travel(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(mut b) = form.bytes(b"DATA").filter(|b| !b.is_empty()) else { return };
    let mut on = stays(b[0]);
    if layout::tick(ui, &mut on, "Can't Travel From Here") {
        b[0] ^= TRAVEL;
        view.note(form.set_bytes(b"DATA", Some(&b)));
    }
}

/// The cell with the light of its template where bit `bit` of Inherits says so; `None` while it has its own.
pub fn lit(s: &Session, form: &Form, view: &mut FormView, bit: u8) -> Option<Form> {
    let own = Lighting::decode(&form.bytes(b"XCLL")?).filter(|l| l.inherits >> bit & 1 != 0)?;
    let g = form.link(b"LTMP")?;
    if let std::collections::hash_map::Entry::Vacant(e) = view.others.entry(g) {
        e.insert(s.open_form(g).ok()?);
    }
    let t = &view.others[&g];
    let all = own.with_template(&lighting::template_of(&t.bytes(b"DATA")?, t.bytes(b"DALC").as_deref())?);
    let mut out = form.clone();
    out.set_bytes(b"XCLL", Some(&all.encode())).ok()?;
    Some(out)
}

pub fn causes_damage(form: &Form, _: &FormView) -> bool {
    form.bytes(b"FNAM").and_then(|b| b.first().copied()).unwrap_or(0) & 1 != 0
}

/// The controls of the rumble: 0 to 7 of the small motor in the low half of the byte and of the big one in the high half.
pub fn rumble(ui: &mut Ui, form: &mut Form, view: &mut FormView, shift: u8, slide: bool) {
    change(form, view, b"LNAM", "Rumble Send Value = (Small / 7) + ((Big / 7) * 16)", |v| {
        let Value::Int(x) = v else { return false };
        let mut t = *x >> shift & 0xF;
        if !slide {
            ui.label(t.to_string());
            return false;
        }
        ui.spacing_mut().slider_width = ui.available_width();
        let moved = layout::slider(ui, egui::Slider::new(&mut t, 0..=7)).changed();
        if moved {
            *x = *x & !(0xF << shift) | t << shift;
        }
        moved
    });
}

pub fn attenuation(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"BNAM", "Static Attenuation (db)", |v| {
        if let Value::Int(x) = v {
            ui.label(format!("{} {:.2}", tl("Static Attenuation (dB):"), *x as f64 / 100.0));
        }
        false
    });
}

/// The sound this one stands for.
pub fn alternate(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let of = form.link(b"SNAM").map_or_else(|| tl("None").to_string(), |g| s.editor_id(g));
    ui.label(format!("{} {of}", tl("Alternate:")));
}

/// Three priorities have names (`141a55710`).
fn priority_text(x: i64) -> String {
    match x {
        1 => tl("Highest").into(),
        128 => tl("Default").into(),
        255 => tl("Lowest").into(),
        x => x.to_string(),
    }
}

pub fn urgency_name(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"BNAM", "Priority", |v| {
        if let Value::Int(x) = v {
            ui.label(priority_text(*x));
        }
        false
    });
}

/// Types of a track of music are the hashes of the names of their classes.
const PALETTE: i64 = 603_355_331;
const SILENT: i64 = 2_712_257_749;

/// The page of a track depends on its type.
/// A chosen sound or a piece of music, as the records of the game name it: from Data.
fn chosen_wave(s: &Session, view: &mut FormView, dir: &str) -> Option<Vec<u8>> {
    let b = layout::picked(s, view, dir, &["wav", "xwm"])?;
    Some([b"Data\\", dir.as_bytes(), b"\\", &b[..]].concat())
}

/// The sounds of a descriptor: a new one is a file at once, a double click takes another file.
pub fn sound_files(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List) {
    let Some(at) = form.list(l.name) else { return };
    let n = form.value.element_count(&at);
    let opened = layout::list_opened(ui, s, form, view, l, &at);
    let new = form.value.element_count(&at) > n;
    let row = if new { n } else { view.row_of(l.name) };
    if !new && !(opened && form.editable && row < n) {
        return;
    }
    if !new {
        if let Some(b) = chosen_wave(s, view, "Sound") {
            view.note(form.set_text(&layout::element(form, &at, row), b));
        }
        return;
    }
    // Many files at once: a whole folder is chosen with Ctrl+A.
    let files = layout::picked_all(s, view, "Sound", &["wav", "xwm"]);
    view.note(add_sounds(form, &at, row, &files));
}

/// Put the files in rows from the empty one at `row`; without files the row goes away.
fn add_sounds(form: &mut Form, at: &[u16], row: usize, files: &[Vec<u8>]) -> openck_session::Result<()> {
    if files.is_empty() {
        return Ok(form.value.remove_member(&[at, &[row as u16]].concat())?);
    }
    for (i, f) in files.iter().enumerate() {
        if i > 0 {
            form.value.add(&openck_model::Addable::Element(at.to_vec()))?;
        }
        form.set_text(&layout::element(form, at, row + i), [b"Data\\Sound\\", &f[..]].concat())?;
    }
    Ok(())
}

/// The button beside the file of a track of music.
pub fn track_file(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4]) {
    if !layout::button(ui, "…").on_hover_text(tl("Choose a file")).clicked() {
        return;
    }
    if let (Some(b), Some(p)) = (chosen_wave(s, view, "Music"), form.path(sig)) {
        view.note(form.set_text(&p, b));
    }
}

pub fn track(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    use crate::page_dialogs::{PALETTE_AT, SILENT_AT, SINGLE_AT};
    let mut kind = 0;
    change(form, view, b"CNAM", "", |v| {
        if let Value::Int(x) = v {
            kind = *x & 0xFFFF_FFFF;
        }
        false
    });
    static PAGES: [W; 3] = [W::Place(&PALETTE_AT), W::Place(&SILENT_AT), W::Place(&SINGLE_AT)];
    let w = &PAGES[match kind {
        PALETTE => 0,
        SILENT => 1,
        _ => 2,
    }];
    layout::placed(ui, s, form, view, w);
}

const TRACK_LAYER: &str = "Track layer";
const TRACKS: &str = "Tracks";

/// The tracks of a palette by layers: at most three of them, with an empty link between two.
fn layers_of(v: &[GlobalId]) -> [Vec<GlobalId>; 3] {
    let mut parts = v.splitn(3, |g| g.0 == 0);
    std::array::from_fn(|_| parts.next().unwrap_or_default().to_vec())
}

/// An empty layer in the middle is closed up, as the CK writes them.
fn joined(layers: &[Vec<GlobalId>; 3]) -> Vec<GlobalId> {
    let full: Vec<&[GlobalId]> = layers.iter().filter(|l| !l.is_empty()).map(Vec::as_slice).collect();
    full.join(&GlobalId(0))
}

/// The number of layers one can go to: the next one opens when the last has tracks.
fn open_layers(layers: &[Vec<GlobalId>; 3]) -> usize {
    (layers.iter().take_while(|l| !l.is_empty()).count() + 1).min(3)
}

/// The layer that is shown and all of them.
fn shown_layer(form: &Form, view: &FormView) -> (usize, [Vec<GlobalId>; 3]) {
    let all = layers_of(&form.path(b"SNAM").map(|p| form.ids_at(&p)).unwrap_or_default());
    (view.rows.get(TRACK_LAYER).copied().unwrap_or(0).min(open_layers(&all) - 1), all)
}

fn set_layers(form: &mut Form, view: &mut FormView, layers: &[Vec<GlobalId>; 3]) {
    if let Some(p) = form.path(b"SNAM") {
        view.note(form.set_ids_at(&p, &joined(layers)));
    }
}

pub fn track_layer(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let (at, all) = shown_layer(form, view);
    let mut n = at + 1;
    if ui.add(DragValue::new(&mut n).range(1..=open_layers(&all)).speed(0.05)).changed() {
        view.rows.insert(TRACK_LAYER, n - 1);
        view.rows.remove(TRACKS);
    }
}

pub fn layer_tracks(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (at, mut all) = shown_layer(form, view);
    let was = all[at].clone();
    layout::ids_of(ui, s, view, (TRACKS, TRACKS), &[openck_esp::Sig(*b"MUST")], &mut all[at], None);
    if all[at] != was {
        set_layers(form, view, &all);
    }
}

fn move_track(ui: &mut Ui, form: &mut Form, view: &mut FormView, up: bool) {
    if !layout::button(ui, if up { "<<" } else { ">>" }).clicked() {
        return;
    }
    let (at, mut all) = shown_layer(form, view);
    let row = view.row_of(TRACKS);
    let to = if up { row.checked_sub(1) } else { row.checked_add(1) };
    if let Some(to) = to.filter(|to| *to.max(&row) < all[at].len()) {
        all[at].swap(row, to);
        view.rows.insert(TRACKS, to);
        set_layers(form, view, &all);
    }
}

pub fn track_up(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    move_track(ui, form, view, true);
}

pub fn track_down(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    move_track(ui, form, view, false);
}

/// Without the tick there are no conditions; put on, it writes nothing until one is added.
const WANTED: &str = "Has Conditions";

/// The table is grey until Conditions is on.
pub fn wants_conditions(form: &Form, view: &FormView) -> bool {
    form.list_len("Conditions") > 0 || view.rows.get(WANTED) == Some(&1)
}

pub fn has_conditions(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView, label: &'static str) {
    let there = form.list("Conditions").is_some_and(|p| form.value.element_count(&p) > 0);
    let mut on = wants_conditions(form, view);
    if layout::tick(ui, &mut on, label) {
        view.rows.insert(WANTED, usize::from(on));
        if there && !on {
            view.note(form.set_conditions(&[]));
        }
    }
}

fn there(form: &Form, sig: S4) -> bool {
    form.path(sig).is_some_and(|p| form.value.get_path(&p).is_some())
}

pub fn loops(form: &Form, _: &FormView) -> bool {
    there(form, b"LNAM")
}

pub fn contains_loop(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = there(form, b"LNAM");
    if !layout::tick(ui, &mut on, "Contains Loop") {
        return;
    }
    if on {
        change(form, view, b"LNAM", "", |_| true);
    } else if let Some(p) = form.path(b"LNAM") {
        view.note(form.value.remove_member(&p));
    }
}

const CUES: &str = "Cue Points";
const NEW_CUE: &str = "new cue";

fn cues_of(form: &Form) -> Vec<f32> {
    let v = form.path(b"FNAM").and_then(|p| form.value.get_path(&p));
    let Some(Value::Array(v)) = v else { return Vec::new() };
    v.iter().filter_map(|x| if let Value::Float(x) = x { Some(*x) } else { None }).collect()
}

fn set_cues(form: &mut Form, view: &mut FormView, v: &[f32]) {
    let Some(p) = form.path(b"FNAM") else { return };
    if v.is_empty() {
        view.note(form.value.remove_member(&p));
    } else {
        layout::store(form, view, &p, Value::Array(v.iter().map(|x| Value::Float(*x)).collect()));
    }
}

pub fn cues(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let v = cues_of(form);
    let row = view.row_of(CUES);
    let can = Can::default();
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with(CUES), size, &[left("", 1.0)], v.len(), row, can, &mut |i, _| Cell::from(v[i].to_string()));
    view.rows.insert(CUES, out.row);
}

/// The time to add, in hundredths of a second between the frames.
pub fn cue(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let at = view.rows.entry(NEW_CUE).or_insert(0);
    let mut t = *at as f64 / 100.0;
    if ui.add(DragValue::new(&mut t).range(0.0..=36_000.0).speed(0.01).max_decimals(2)).changed() {
        *at = (t * 100.0).round() as usize;
    }
}

pub fn add_cue(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if layout::button(ui, tl("Add")).clicked() {
        let t = view.rows.get(NEW_CUE).copied().unwrap_or(0) as f32 / 100.0;
        let mut v = cues_of(form);
        let i = v.partition_point(|x| *x < t);
        v.insert(i, t);
        view.rows.insert(CUES, i);
        set_cues(form, view, &v);
    }
}

pub fn remove_cue(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut v = cues_of(form);
    let row = view.row_of(CUES);
    let hit = ui.add_enabled_ui(row < v.len(), |ui| layout::button(ui, tl("Remove")).clicked()).inner;
    if hit {
        v.remove(row);
        set_cues(form, view, &v);
    }
}

// ---- The list of cells ----

const WORLD: &str = "Cell world";
const CELLS: &str = "Cells of the world";
const WORLDS: &str = "Worlds with cells";

/// The world of a cell; `None` is the interiors.
fn world_of(s: &Session, cell: GlobalId) -> Option<GlobalId> {
    match s.world()?.cells.get(&cell)?.kind {
        CellKind::Exterior { world, .. } | CellKind::Persistent { world } => Some(world),
        CellKind::Interior => None,
    }
}

/// The cells of a world or the interiors, by name.
pub fn cells_of(s: &mut Session, world: Option<GlobalId>) -> Vec<(GlobalId, String)> {
    let Ok(w) = s.build_world() else { return Vec::new() };
    // The persistent cell of a world is in none of the lists.
    let of = |k: &CellKind| match (k, world) {
        (CellKind::Interior, None) => true,
        (CellKind::Exterior { world: w, .. }, Some(world)) => *w == world,
        _ => false,
    };
    let ids: Vec<GlobalId> = w.cells.values().filter(|c| !c.deleted && of(&c.kind)).map(|c| c.id).collect();
    let mut v: Vec<_> = ids.into_iter().map(|g| (g, crate::ref_pick::cell_name(s, g))).collect();
    v.sort_by_cached_key(|x| x.1.to_lowercase());
    v
}

fn world_shown(s: &mut Session, form: &Form, view: &FormView) -> Option<GlobalId> {
    match view.rows.get(WORLD) {
        Some(g) => Some(GlobalId(*g as u32)).filter(|g| g.0 != 0),
        None => {
            let _ = s.build_world();
            world_of(s, form.form)
        }
    }
}

/// Whose cells the list on the left has: the interiors or a world.
pub fn cell_world(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let cur = world_shown(s, form, view);
    let list = view.lists.entry(WORLDS).or_insert_with(|| crate::batch::forms(s, &[openck_esp::Sig(*b"WRLD")]));
    let shown = cur.map_or_else(|| tl("Interior").to_string(), |g| s.editor_id(g));
    let w = ui.available_width();
    let name = |i: usize| if i == 0 { tl("Interior").to_string() } else { list[i - 1].1.clone() };
    if let (Some(Some(i)), _) = crate::batch::combo_at(ui, WORLD, &shown, list.len() + 1, name, w) {
        let g = i.checked_sub(1).map_or(0, |i| list[i].0.0);
        view.rows.insert(WORLD, g as usize);
        view.lists.remove(CELLS);
    }
}

pub fn cells(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    view.listed = true;
    let world = world_shown(s, form, view);
    let v = view.lists.remove(CELLS).unwrap_or_else(|| cells_of(s, world));
    let row = v.iter().position(|x| x.0 == form.form).unwrap_or(usize::MAX);
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with(CELLS), size, &[left("Editor ID", 1.0)], v.len(), row, Can::default(), &mut |i, _| v[i].1.clone().into());
    if let Some(x) = v.get(out.row).filter(|x| x.0 != form.form) {
        view.switch = Some(x.0);
    }
    view.lists.insert(CELLS, v);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The old number of currents is not that of the CK: the currents after it are not read, and the first change takes it away.
    #[test]
    fn three_priorities_have_names() {
        assert_eq!([1, 128, 255, 64].map(priority_text), [tl("Highest"), tl("Default"), tl("Lowest"), "64"]);
    }

    #[test]
    fn currents_of_a_cell() {
        use crate::made_game::{folder, game, rec};
        let old = [&7.0_f32.to_le_bytes()[..], &[0; 44]].concat();
        let s = game("cell-currents", vec![rec(b"CELL", 0x801, "Pool", vec![(b"DATA", vec![3, 0]), (b"XWCS", vec![3, 0, 0, 0]), (b"XWCU", old)])]);
        let mut f = s.open_form(GlobalId(0x801)).unwrap();
        assert_eq!((flow(&f).len(), velocity(&f, 0)), (0, [0.0; 3]));
        set_velocity(&mut f, 1, [0.0, 2.5, 0.0]).unwrap();
        assert_eq!((velocity(&f, 0), velocity(&f, 1)), ([0.0; 3], [0.0, 2.5, 0.0]));
        assert_eq!((f.bytes(b"XWCN").unwrap()[0], f.bytes(b"XWCU").unwrap().len(), f.bytes(b"XWCS")), (3, 48, None));
        set_velocity(&mut f, 1, [0.0; 3]).unwrap();
        assert!(f.bytes(b"XWCN").is_none() && f.bytes(b"XWCU").is_none());
        std::fs::remove_dir_all(folder("cell-currents")).ok();
    }

    /// The numbers are those of WhiterunBanneredMare: what is inherited is shown from the template, the record stays.
    #[test]
    fn light_of_a_template() {
        use crate::made_game::{folder, game, rec};
        let own = Lighting { ambient: [14, 13, 12, 0], fog_near: 512.0, power: 1.0, inherits: 0x9F, ..Lighting::default() };
        let t = Lighting { ambient: [57, 53, 49, 0], fog_near: 128.0, power: 3.0, ..Lighting::default() };
        let sides = [&[62, 53, 51, 0][..], &[0; 24], &1.0_f32.to_le_bytes()].concat();
        let s = game("cell-light", vec![
            rec(b"CELL", 0x801, "Inn", vec![(b"DATA", vec![0xA1, 0]), (b"XCLL", own.encode()), (b"LTMP", 0x802u32.to_le_bytes().to_vec())]),
            rec(b"LGTM", 0x802, "Light", vec![(b"DATA", t.encode()), (b"DALC", sides)]),
        ]);
        let mut f = s.open_form(GlobalId(0x801)).unwrap();
        let mut view = FormView::default();
        let l = Lighting::decode(&lit(&s, &f, &mut view, 0).unwrap().bytes(b"XCLL").unwrap()).unwrap();
        assert_eq!((l.ambient, l.sides[0], l.fog_near, l.power), ([57, 53, 49, 0], [62, 53, 51, 0], 128.0, 1.0));
        assert!(lit(&s, &f, &mut view, 8).is_none());
        assert_eq!(f.bytes(b"XCLL").unwrap(), own.encode());
        // Nothing to inherit from.
        f.set_bytes(b"LTMP", Some(&[0; 4])).unwrap();
        assert!(lit(&s, &f, &mut view, 0).is_none());
        std::fs::remove_dir_all(folder("cell-light")).ok();
    }

    #[test]
    fn travel_from_a_cell() {
        assert_eq!([0xA1, 0xA5, 0x00, 0x04].map(stays), [true, false, false, true]);
    }

    /// The lists of the interiors and of a world have no cell in common, a cell opens the list it is in.
    #[test]
    fn sounds_are_added_at_once() {
        use crate::made_game::{folder, game, rec};
        let s = game("many-sounds", vec![rec(b"SNDR", 0x801, "S", vec![])]);
        let mut form = s.open_form(GlobalId(0x801)).unwrap();
        let at = form.list("Sounds").unwrap();
        form.list_add("Sounds").unwrap();
        add_sounds(&mut form, &at, 0, &[b"a.wav".to_vec(), b"fx\\b.wav".to_vec(), b"c.xwm".to_vec()]).unwrap();
        assert_eq!(s.sound_paths(&form), ["Data\\Sound\\a.wav", "Data\\Sound\\fx\\b.wav", "Data\\Sound\\c.xwm"]);
        // Nothing is chosen: no new row.
        form.list_add("Sounds").unwrap();
        add_sounds(&mut form, &at, 3, &[]).unwrap();
        assert_eq!(form.value.element_count(&at), 3);
        std::fs::remove_dir_all(folder("many-sounds")).ok();
    }

    #[test]
    fn layers_of_a_palette() {
        let ids = |v: &[u32]| v.iter().map(|x| GlobalId(*x)).collect::<Vec<_>>();
        // Tracks repeat; an empty link parts the layers.
        let v = ids(&[1, 9, 2, 9, 0, 3, 0, 4, 5]);
        let mut all = layers_of(&v);
        assert_eq!(all, [ids(&[1, 9, 2, 9]), ids(&[3]), ids(&[4, 5])]);
        assert_eq!((joined(&all), open_layers(&all)), (v, 3));
        all[1].clear();
        assert_eq!((joined(&all), open_layers(&all)), (ids(&[1, 9, 2, 9, 0, 4, 5]), 2));
        assert_eq!((joined(&layers_of(&[])), open_layers(&layers_of(&[]))), (vec![], 1));
        assert_eq!(joined(&layers_of(&ids(&[1, 2]))), ids(&[1, 2]));
    }

    #[test]
    fn lists_of_cells() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&openck_session::OpenOptions { game, plugins: vec!["Update.esm".into()], active: openck_session::Active::New("OpenCK-cells-test.esp".into()) }).unwrap();
        let inside = cells_of(&mut s, None);
        let world = s.forms_of(openck_esp::Sig(*b"WRLD")).into_iter().find(|g| s.editor_id(*g) == "Tamriel").unwrap();
        let outside = cells_of(&mut s, Some(world));
        assert!(inside.len() > 500 && outside.len() > 5000);
        assert!(inside.iter().any(|c| c.1 == "WhiterunBanneredMare") && inside.iter().all(|c| world_of(&s, c.0).is_none()));
        assert!(outside.iter().all(|c| world_of(&s, c.0) == Some(world)));
        let form = s.open_form(outside[0].0).unwrap();
        assert_eq!(world_shown(&mut s, &form, &FormView::default()), Some(world));
        let mut view = FormView::default();
        view.rows.insert(WORLD, 0);
        assert_eq!(world_shown(&mut s, &form, &view), None);
    }
}
