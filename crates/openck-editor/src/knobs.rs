//! Controls of effects and sounds that are not one field: the colour of volumetric light, the sliders of a reverb and of
//! a sound output model, the tables of impacts and footsteps (docs/ck/form-windows.md#эффекты-и-звук). What each of
//! them edits and between which bounds is known from the CK's code.

use eframe::egui::{self, DragValue, Ui};
use openck_defs::ValueDef;
use openck_esp::Sig;
use openck_model::Value;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::columns::left;
use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{self, List, change, element, number, set_number};
use crate::list_box::{self, Can, Cell};

type S4 = &'static [u8; 4];
type Path = Vec<u16>;

/// Red, green and blue of volumetric light are subrecords of their own.
const LIGHT: [S4; 3] = [b"ENAM", b"FNAM", b"GNAM"];

fn light_rgb(form: &Form) -> [u8; 3] {
    LIGHT.map(|s| form.bytes(s).and_then(|b| Some(layout::to_byte(f32::from_le_bytes(b.get(..4)?.try_into().ok()?)))).unwrap_or(0))
}

fn set_light(form: &mut Form, view: &mut FormView, to: [u8; 3]) {
    let was = light_rgb(form);
    for k in (0..3).filter(|k| was[*k] != to[*k]) {
        change(form, view, LIGHT[k], "", |v| {
            *v = Value::Float(f32::from(to[k]) / 255.0);
            true
        });
    }
}

/// The cap of a master particle system. That it is one, the flag says; as in the CK, another model puts the flag on or
/// takes it off together with the cap.
pub fn addon_cap(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let model = form.path(b"MODL").map_or(String::new(), |p| s.form_text(form, &p));
    let mut b = form.bytes(b"DNAM").filter(|b| b.len() == 4).unwrap_or_else(|| vec![0; 4]);
    let put = |form: &mut Form, view: &mut FormView, b: &[u8]| view.note(form.set_bytes(b"DNAM", Some(b)));
    if view.addon_model.as_ref() != Some(&model) {
        let was = view.addon_model.replace(model.clone());
        let master = s.is_master_particles(&model);
        if was.is_some() && form.editable && master != (b[2] & 1 != 0) {
            b[2] ^= 1;
            if !master {
                b[..2].fill(0);
            }
            put(form, view, &b);
        }
    }
    let mut cap = u16::from_le_bytes([b[0], b[1]]);
    if ui.add_enabled(b[2] & 1 != 0, DragValue::new(&mut cap)).on_disabled_hover_text(tl("The model is not a master particle system")).changed() {
        b[..2].copy_from_slice(&cap.to_le_bytes());
        put(form, view, &b);
    }
}

/// What the CK asks when an addon node with another index is closed with OK.
pub fn addon_question(s: &mut Session, form: &Form) -> Option<&'static str> {
    use openck_session::AddonIndex::*;
    let index = |f: &Form| f.bytes(b"DATA").and_then(|b| Some(i32::from_le_bytes(b.get(..4)?.try_into().ok()?)));
    let now = index(form)?;
    if form.sig.0 != *b"ADDN" || !form.editable || s.open_form(form.form).ok().and_then(|f| index(&f)) == Some(now) {
        return None;
    }
    match s.addon_index(form.form, now) {
        Free => None,
        Reserved => Some("This index is reserved.\nDo you want to change it?"),
        Used(_) => Some("This index is already in use.\nDo you want to change it?"),
    }
}

pub fn light_swatch(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut rgb = light_rgb(form);
    if ui.color_edit_button_srgb(&mut rgb).changed() {
        set_light(form, view, rgb);
    }
}

pub fn light_pick(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if let Some(rgb) = layout::pick(ui, light_rgb(form)) {
        set_light(form, view, rgb);
    }
}

/// A number the window shows in other units than the record has it: the subrecord, the field, the bounds in the record
/// and what one of its units is in the window.
pub struct Scaled(pub S4, pub &'static str, pub i64, pub i64, pub f64);

pub const REVERB: [Scaled; 11] = [
    Scaled(b"DATA", "Reverb Amp", -100, 20, 1.0),
    Scaled(b"DATA", "Decay Time (ms)", 100, 20000, 1.0),
    Scaled(b"DATA", "Reverb Delay (ms)", 0, 100, 1.0),
    Scaled(b"DATA", "Room Filter", -100, 0, 1.0),
    Scaled(b"DATA", "Room HF Filter", -100, 0, 1.0),
    Scaled(b"DATA", "HF Reference (Hz)", 20, 20000, 1.0),
    Scaled(b"DATA", "Decay HF Ratio", 10, 200, 0.01),
    Scaled(b"DATA", "Reflections", -100, 10, 1.0),
    Scaled(b"DATA", "Reflect Delay (ms), scaled", 0, 250, 1.2),
    Scaled(b"DATA", "Diffusion %", 0, 100, 1.0),
    Scaled(b"DATA", "Density %", 0, 100, 1.0),
];
/// Hundredths of a decibel.
pub const DUCKING: Scaled = Scaled(b"PNAM", "Ducking (dB)", 0, 10000, 0.01);
pub const REVERB_SEND: Scaled = Scaled(b"NAM1", "Reverb Send %", 0, 100, 1.0);

impl Scaled {
    /// A value past the bounds is shown as the nearest one, like in the CK, and stays as it is until it is changed.
    pub fn slide(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView) {
        change(form, view, self.0, self.1, |v| {
            let Value::Int(x) = v else { return false };
            ui.spacing_mut().slider_width = ui.available_width();
            let mut t = (*x).clamp(self.2, self.3);
            let moved = layout::slider(ui, egui::Slider::new(&mut t, self.2..=self.3)).changed();
            if moved {
                *x = t;
            }
            moved
        });
    }

    pub fn number(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView) {
        change(form, view, self.0, self.1, |v| {
            let Value::Int(x) = v else { return false };
            let mut t = (*x).clamp(self.2, self.3) as f64 * self.4;
            let bounds = self.2 as f64 * self.4..=self.3 as f64 * self.4;
            let digits = if self.4 < 1.0 { 2 } else { usize::from(self.4 > 1.0) };
            let drag = DragValue::new(&mut t).speed(self.4).range(bounds).max_decimals(digits);
            let changed = ui.add(drag).changed();
            if changed {
                *x = (t / self.4).round() as i64;
            }
            changed
        });
    }
}

/// `Choose Template` of the Reverb Settings window: the names and the numbers of the CK in the order of `DATA`.
const PRESETS: [(&str, [i32; 11]); 24] = [
    ("Default", [1000, 5000, -100, 0, -100, -100, 50, 2, 3, 100, 100]),
    ("Generic", [1500, 5000, -10, -1, -26, 2, 83, 1, 3, 100, 100]),
    ("Padded Cell", [170, 5000, -10, -60, -12, 2, 10, 0, 0, 100, 100]),
    ("Room", [400, 5000, -10, -45, -16, 0, 83, 0, 0, 100, 100]),
    ("Bathroom", [1500, 5000, -10, -12, -3, 10, 54, 0, 1, 100, 60]),
    ("Livingroom", [500, 5000, -10, -60, -14, -11, 10, 1, 1, 100, 100]),
    ("Stoneroom", [2310, 5000, -10, -3, -7, 1, 64, 12, 15, 100, 100]),
    ("Auditorium", [4320, 5000, -10, -5, -8, -3, 59, 20, 25, 100, 100]),
    ("Concert Hall", [3920, 5000, -10, -5, -12, 0, 70, 20, 25, 100, 100]),
    ("Cave", [2910, 5000, -10, 0, -6, -3, 130, 15, 18, 100, 100]),
    ("Arena", [7240, 5000, -10, -7, -12, 0, 33, 20, 25, 100, 100]),
    ("Hangar", [1005, 5000, -10, -10, -6, 2, 23, 20, 25, 100, 100]),
    ("Carpeted Hallway", [30, 5000, -10, -40, -18, -16, 10, 0, 25, 100, 100]),
    ("Hallway", [1490, 5000, -10, -3, -12, 4, 59, 7, 10, 100, 100]),
    ("Stone Corridor", [2700, 5000, -10, -2, -12, 4, 79, 13, 18, 100, 100]),
    ("Alley", [1490, 5000, -10, -3, -12, 0, 86, 7, 10, 100, 100]),
    ("Forest", [1490, 5000, -10, -33, -25, -6, 54, 162, 80, 79, 100]),
    ("City", [1490, 5000, -10, -8, -23, -22, 67, 7, 10, 50, 100]),
    ("Mountains", [1490, 5000, -10, -25, -27, -20, 21, 250, 250, 27, 100]),
    ("Quarry", [1490, 5000, -10, -10, -100, 5, 83, 61, 25, 100, 100]),
    ("Plain", [1490, 5000, -10, -20, -25, -25, 50, 179, 250, 21, 100]),
    ("Parking Lot", [1650, 5000, -10, 0, -14, -11, 150, 8, 10, 100, 100]),
    ("Sewer Pipe", [2810, 5000, -10, -10, 4, 6, 14, 14, 20, 80, 60]),
    ("Underwater", [1490, 5000, -10, -40, -4, 17, 10, 7, 10, 100, 100]),
];

pub fn presets(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut to = None;
    let shown = tl("Choose Template");
    egui::ComboBox::from_id_salt("presets").width(ui.available_width()).selected_text(shown).truncate().show_ui(ui, |ui| {
        for (name, v) in &PRESETS {
            if ui.selectable_label(false, tl(name)).clicked() {
                to = Some(v);
            }
        }
    });
    if let Some(v) = to {
        change(form, view, b"DATA", "", |x| {
            let Value::Struct(f) = x else { return false };
            for (f, x) in f.iter_mut().zip(v) {
                *f = Value::Int(i64::from(*x));
            }
            true
        });
    }
}

pub fn attenuates(form: &Form, _: &FormView) -> bool {
    form.bytes(b"NAM1").and_then(|b| b.first().copied()).unwrap_or(0) & 1 != 0
}

pub fn has_speakers(form: &Form, _: &FormView) -> bool {
    form.bytes(b"MNAM").and_then(|b| b.first().copied()) == Some(1)
}

const SOURCES: &str = "Source Input Channels";
const INPUT: &str = "Input Channel";
/// The loudness of one input channel in the speakers of the window: mono, then the two channels of stereo.
const OUTPUTS: [[&str; 8]; 3] = [
    ["Channels>0>L", "Channels>0>R", "Channels>0>C", "Channels>0>LFE", "Channels>0>RL", "Channels>0>RR", "Channels>0>BL", "Channels>0>BR"],
    ["Channels>1>L", "Channels>1>R", "Channels>1>C", "Channels>1>LFE", "Channels>1>RL", "Channels>1>RR", "Channels>1>BL", "Channels>1>BR"],
    ["Channels>2>L", "Channels>2>R", "Channels>2>C", "Channels>2>LFE", "Channels>2>RL", "Channels>2>RR", "Channels>2>BL", "Channels>2>BR"],
];

fn picked(view: &FormView, name: &str) -> usize {
    view.rows.get(name).copied().unwrap_or(0)
}

pub fn output(form: &Form, view: &FormView, k: usize) -> Option<(Path, &'static str)> {
    let row = if picked(view, SOURCES) == 0 { 0 } else { 1 + picked(view, INPUT).min(1) };
    Some((form.path(b"ONAM")?, OUTPUTS[row][k]))
}

pub fn sources(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let mut n = picked(view, SOURCES) + 1;
    if ui.add(DragValue::new(&mut n).range(1..=2)).changed() {
        view.rows.insert(SOURCES, n - 1);
        view.rows.insert(INPUT, picked(view, INPUT).min(n - 1));
    }
}

pub fn input(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let mut k = picked(view, INPUT);
    if ui.add(DragValue::new(&mut k).range(0..=picked(view, SOURCES))).changed() {
        view.rows.insert(INPUT, k);
    }
}

/// A share of one kept in two bytes, as the CK shows it.
pub fn share(ui: &mut Ui, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4]) {
    change(form, view, sig, "", |v| {
        let Value::Int(x) = v else { return false };
        let full = f64::from(u16::MAX);
        let mut t = *x as f64 / full;
        let changed = ui.add(DragValue::new(&mut t).range(0.0..=1.0).speed(0.01).max_decimals(4)).changed();
        if changed {
            *x = (t * full).round() as i64;
        }
        changed
    });
}

/// The volume of a category in the menu is asked for only of those that are there.
pub fn in_menu(form: &Form, _: &FormView) -> bool {
    form.bytes(b"FNAM").and_then(|b| b.first().copied()).unwrap_or(0) & 2 != 0
}

/// The priority of music from 1, the lowest, to 100; the slider of the CK stands upright with 1 on top.
pub fn priority(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"PNAM", "Priority", |v| {
        let Value::Int(x) = v else { return false };
        ui.spacing_mut().slider_width = ui.available_height();
        let mut t = *x;
        let slider = egui::Slider::new(&mut t, std::ops::RangeInclusive::new(100, 1)).vertical().clamping(egui::SliderClamping::Never);
        let moved = layout::slider(ui, slider).changed();
        if moved {
            *x = t;
        }
        moved
    });
}

static IMPACTS: List = List::new("Data", "Impacts", &[(0, "Material", "Material"), (0, "Impact", "Impact")]);
const MATERIALS: &str = "Materials";

/// Where the impact of a material lies in the list, and which it is.
fn impact_of(form: &Form, at: &[u16], material: GlobalId) -> Option<(usize, GlobalId)> {
    let i = (0..form.value.element_count(at)).find(|i| number(form, at, *i, IMPACTS.cols[0]) == Some(i64::from(material.0)))?;
    Some((i, GlobalId(number(form, at, i, IMPACTS.cols[1])? as u32)))
}

fn set_impact(form: &mut Form, view: &mut FormView, at: &[u16], material: GlobalId, to: Option<GlobalId>) {
    match (impact_of(form, at, material), to) {
        (Some((i, _)), Some(g)) => set_number(form, view, at, i, IMPACTS.cols[1], i64::from(g.0)),
        (Some((i, _)), None) => view.note(form.value.remove_member(&element(form, at, i))),
        (None, Some(g)) => {
            let i = form.value.element_count(at);
            view.note(form.list_add(IMPACTS.name));
            set_number(form, view, at, i, IMPACTS.cols[0], i64::from(material.0));
            set_number(form, view, at, i, IMPACTS.cols[1], i64::from(g.0));
        }
        (None, None) => {}
    }
}

fn materials(s: &mut Session, view: &mut FormView) -> Vec<(GlobalId, String)> {
    view.lists.entry(MATERIALS).or_insert_with(|| crate::batch::forms(s, &[Sig(*b"MATT")])).clone()
}

/// Every material there is and what it does when it is hit: Add and a drop choose the impact, Delete takes it away.
pub fn impacts(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = form.list(IMPACTS.name) else { return };
    let all = materials(s, view);
    let of: Vec<Option<GlobalId>> = all.iter().map(|m| impact_of(form, &at, m.0).map(|x| x.1).filter(|g| g.0 != 0)).collect();
    let cols = [left("Type", 0.4), left("ImpactData", 0.6)];
    let row = view.row_of(MATERIALS);
    let can = Can { new: &["Add"], delete: true, open: true, sort: None, ..Can::default() };
    let id = ui.id().with("impacts");
    let size = ui.available_size();
    let out = list_box::show(ui, id, size, &cols, all.len(), row, can, &mut |i, c| match c {
        0 => Cell::from(all[i].1.clone()),
        _ => Cell::from(of[i].map_or("-".into(), |g| s.editor_id(g))),
    });
    view.rows.insert(MATERIALS, out.row);
    if let Some(g) = out.open.and_then(|i| of[i]) {
        view.open = Some(g);
    }
    let types = [Sig(*b"IPCT")];
    let under = ui.interact(out.rect.unwrap_or(ui.max_rect()), id.with("under"), egui::Sense::hover());
    let new = layout::choose_new(ui, s, view, "IPCT", &types, &under, out.new.is_some());
    let to = new.or(out.dropped.filter(|g| s.sig_of(*g) == Some(types[0])));
    if let Some((m, _)) = all.get(out.row).filter(|_| form.editable && (to.is_some() || out.delete.is_some())) {
        set_impact(form, view, &at, *m, to);
    }
}

/// The CK asks before it; Cancel of the window takes it back here.
pub fn fill_impacts(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(at) = form.list(IMPACTS.name) else { return };
    let all = materials(s, view);
    let first = all.first().and_then(|m| impact_of(form, &at, m.0)).map(|x| x.1);
    let r = ui.add_enabled_ui(first.is_some(), |ui| layout::button(ui, tl("Fill from default"))).inner;
    if r.on_hover_text(tl("The impact of the first material for all of them")).clicked() {
        for (m, _) in &all {
            set_impact(form, view, &at, *m, first);
        }
    }
}

/// The footsteps of a set by the way one moves, in the order of the CK's list (the counters of the record go so too).
const STATES: [(&str, &str, &str); 5] = [
    ("Walking", "Walking Footsteps", "Walking Count"),
    ("Running", "Running Footsteps", "Running Count"),
    ("Sprinting", "Sprinting Footsteps", "Sprinting Count"),
    ("Sneaking", "Sneaking Footsteps", "Sneaking Count"),
    ("Swimming", "Swimming Footsteps", "Swimming Count"),
];
const STATE: &str = "Movement States";

pub fn movement_state(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let mut k = picked(view, STATE).min(STATES.len() - 1);
    egui::ComboBox::from_id_salt("state").width(ui.available_width()).selected_text(tl(STATES[k].0)).show_ui(ui, |ui| {
        for (i, t) in STATES.iter().enumerate() {
            ui.selectable_value(&mut k, i, tl(t.0));
        }
    });
    view.rows.insert(STATE, k);
}

pub fn footsteps(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (_, field, count) = STATES[picked(view, STATE).min(STATES.len() - 1)];
    let ids = |v: &Value| if let Value::Array(a) = v { a.iter().map(|x| GlobalId(if let Value::Int(x) = x { *x as u32 } else { 0 })).collect() } else { Vec::new() };
    let mut v: Vec<GlobalId> = Vec::new();
    change(form, view, b"DATA", field, |x| {
        v = ids(x);
        false
    });
    let was = v.clone();
    // The CK shows them from the last to the first.
    v.reverse();
    layout::ids_of(ui, s, view, ("FSTP", "Footsteps"), &[Sig(*b"FSTP")], &mut v, None);
    v.reverse();
    if v == was || !form.editable {
        return;
    }
    // The counter is in another subrecord and says how the bytes of this one are read, so both change at once.
    let (Some(c), Some(d)) = (form.path(b"XCNT"), form.path(b"DATA")) else { return };
    let (Some(mut counts), Some(mut data)) = (layout::value_at(form, &c), layout::value_at(form, &d)) else { return };
    let set = |path: &[u16], v: &mut Value, name: &str, to: Value| {
        if let (Some(ValueDef::Struct(d)), Value::Struct(f)) = (openck_model::sub_def(form.value.def, path).map(|d| &d.value), v)
            && let Some(i) = d.fields.iter().position(|f| f.name() == name)
        {
            f[i] = to;
        }
    };
    set(&c, &mut counts, count, Value::Int(v.len() as i64));
    set(&d, &mut data, field, Value::Array(v.iter().map(|g| Value::Int(i64::from(g.0))).collect()));
    let r = form.value.set_path(&c, counts).and_then(|()| form.value.set_path(&d, data));
    view.note(r);
}

/// The tables say these of a sprite; the form of the numbers is not checked against the CK.
pub fn tint(_: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let [r, g, b] = ["Tint>Red", "Tint>Green", "Tint>Blue"].map(|f| sprite_number(form, at, i, f));
    format!("({r:.2}, {g:.2}, {b:.2})")
}

pub fn sprite_size(_: &Session, form: &Form, at: &[u16], i: usize) -> String {
    sizes(sprite_number(form, at, i, "Width"), sprite_number(form, at, i, "Height"))
}

/// One number for a square, as in the CK.
fn sizes(w: f32, h: f32) -> String {
    if w == h { format!("{w:.2}") } else { format!("{w:.2} x {h:.2}") }
}

pub fn sprite_position(_: &Session, form: &Form, at: &[u16], i: usize) -> String {
    format!("{:.2}", sprite_number(form, at, i, "Position"))
}

pub fn sprite_opacity(_: &Session, form: &Form, at: &[u16], i: usize) -> String {
    format!("{:.2}", sprite_number(form, at, i, "Opacity"))
}

fn sprite_number(form: &Form, at: &[u16], i: usize, field: &str) -> f32 {
    let path = [&element(form, at, i)[..], &[2]].concat();
    layout::float_at(form, &path, field).unwrap_or(0.0)
}

pub fn cycles(form: &Form, _: &FormView) -> bool {
    music_flag(form, 2)
}

pub fn ducks(form: &Form, _: &FormView) -> bool {
    music_flag(form, 5)
}

fn music_flag(form: &Form, bit: u8) -> bool {
    form.bytes(b"FNAM").and_then(|b| b.first().copied()).unwrap_or(0) >> bit & 1 != 0
}

/// The chosen sprite of a lens flare: a member of it and the field.
pub fn sprite(form: &Form, view: &FormView, k: u16, field: &'static str) -> Option<(Path, &'static str)> {
    let at = form.list("Lens Flare Sprites")?;
    Some((layout::of_chosen(form, view, &crate::effect_dialogs::FLARES, &at, k)?, field))
}
/// A field of the chosen row of debris.
pub fn debris(form: &Form, view: &FormView, field: &'static str) -> Option<(openck_model::Path, &'static str)> {
    let l = &crate::effect_dialogs::DEBRIS_MODELS;
    layout::of_chosen(form, view, l, &form.list(l.name)?, 0).map(|p| (p, field))
}

/// The model of a row of debris: the button shows the file once there is one, as the CK's.
pub fn debris_file(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const FILE: &str = "Model FileName";
    let Some((p, _)) = debris(form, view, FILE) else { return };
    let mut now = String::new();
    layout::change_at(form, view, &p, FILE, |v| {
        if let Value::Str(b) = v {
            now = s.encoding.decode(b);
        }
        false
    });
    let shown = if now.is_empty() { tl("Select NIF File") } else { &now };
    if layout::button(ui, shown).on_hover_text(shown).clicked()
        && let Some(b) = layout::picked(s, view, "Meshes", &["nif"])
    {
        layout::change_at(form, view, &p, FILE, |v| {
            *v = Value::Str(b);
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_of_sprites() {
        assert_eq!((sizes(0.5, 0.5), sizes(1.0, 0.25)), ("0.50".into(), "1.00 x 0.25".into()));
    }
}
