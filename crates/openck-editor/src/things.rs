//! Controls of world objects that are not one field: the type and the period of a light, the markers of a piece of
//! furniture (docs/ck/form-windows.md#объекты-мира). What each of them edits is known from the CK's code.

use eframe::egui::{self, DragValue, Ui};
use openck_esp::Sig;
use openck_model::Value;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::{FormView, choose};
use crate::i18n::tl;
use crate::layout::{self, List, element, number, set_number};

/// The bits of `DATA\Flags` the list Type of a light writes.
const LIGHT_TYPES: [(i64, &str); 4] =
    [(0, "Omnidirectional"), (1 << 10, "Shadow Spotlight"), (1 << 11, "Shadow Hemisphere"), (1 << 12, "Shadow Omnidirectional")];

pub fn light_type(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    layout::change(form, view, b"DATA", "Flags", |v| {
        let Value::Int(x) = v else { return false };
        let mask = 0x1C00;
        let shown = LIGHT_TYPES.iter().find(|t| t.0 == *x & mask).map_or("", |t| t.1);
        let was = *x;
        egui::ComboBox::from_id_salt("type").width(ui.available_width()).selected_text(tl(shown)).truncate().show_ui(ui, |ui| {
            for (bits, name) in LIGHT_TYPES {
                if ui.selectable_label(was & mask == bits, tl(name)).clicked() {
                    *x = was & !mask | bits;
                }
            }
        });
        *x != was
    });
}

fn light_bits(form: &Form) -> u32 {
    form.bytes(b"DATA").and_then(|b| Some(u32::from_le_bytes(b.get(12..16)?.try_into().ok()?))).unwrap_or(0)
}

/// The CK opens FOV for a spotlight only.
pub fn is_spot(form: &Form, _: &FormView) -> bool {
    light_bits(form) & 1 << 10 != 0
}

/// Without an ingredient the CK closes the sound and the chances of the harvest.
pub fn has_fruit(form: &Form, _: &FormView) -> bool {
    form.link(b"PFIG").is_some_and(|g| g.0 != 0)
}

/// The value of a global variable: whole for Short and Long.
pub fn global_value(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let whole = form.bytes(b"FNAM").is_none_or(|b| b.first() != Some(&b'f'));
    layout::change(form, view, b"FLTV", "", |v| {
        let Value::Float(x) = v else { return false };
        // A fraction in a whole variable is shown as it is.
        let n = if whole && x.fract() == 0.0 { 0 } else { 4 };
        ui.add(DragValue::new(x).speed(if whole { 1.0 } else { 0.05 }).min_decimals(n).max_decimals(n)).changed()
    });
}

/// None of Flicker and Pulse: the CK closes the numbers of the effect.
pub fn flickers(form: &Form, _: &FormView) -> bool {
    light_bits(form) & (1 << 3 | 1 << 7) != 0
}

/// And the exponent of the falloff for a spotlight and a hemisphere.
pub fn has_falloff(form: &Form, _: &FormView) -> bool {
    light_bits(form) & 3 << 10 != 0
}

/// The window has seconds, the record how many times a second.
pub fn light_period(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    layout::change(form, view, b"DATA", "Flicker Effect>Period", |v| {
        let Value::Float(x) = v else { return false };
        let turn = |x: f32| if x == 0.0 { 0.0 } else { 1.0 / x };
        let mut t = turn(*x);
        let changed = ui.add(DragValue::new(&mut t).speed(0.01).range(0.0..=f32::MAX).min_decimals(4).max_decimals(4)).changed();
        if changed {
            *x = turn(t);
        }
        changed
    });
}

/// The model in its place in the window.
pub fn model(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).layout(egui::Layout::top_down(egui::Align::Min)));
    view.model_beside(&mut child, s, form);
}

static MARKERS: List = List::new("Markers", "Markers", &[(0, "", "Marker"), (1, "Disabled Points", "Disabled Entry Points"), (2, "", "Keyword")]);
const POINTS: &str = "Marker Entry Points";
/// The active markers are the bits below the flags.
const ACTIVE: usize = 25;
/// In the order of the CK's table; a bit is that of the record and of the model.
const ENTRIES: [(u16, &str); 5] = [(1, "Behind"), (0, "Front"), (3, "Left"), (2, "Right"), (4, "Up")];

/// The markers are in the model, the record says only which of them work.
fn read_markers(s: &Session, form: &Form, view: &mut FormView) {
    let path = form.path(b"MODL").filter(|p| form.value.get_path(p).is_some()).map_or(String::new(), |p| s.form_text(form, &p));
    if view.markers.as_ref().is_none_or(|m| m.0 != path) {
        let file = if path.is_empty() { None } else { s.fs.read(&format!("meshes/{path}")).ok().flatten() };
        let nif = file.and_then(|b| openck_mesh::nif::Nif::parse(&b).ok());
        let all = nif.map_or(Vec::new(), |n| openck_world::bounds::furniture_markers(&n));
        view.markers = Some((path, all.into_iter().map(|m| (m.2, m.3)).collect()));
    }
}

/// The kinds and the entry points of the markers of the model, as `FNPR` keeps them.
fn points(all: &[(u16, u16)]) -> Vec<[u8; 4]> {
    all.iter().map(|(kind, entries)| (u32::from(*entries) << 16 | u32::from(*kind)).to_le_bytes()).collect()
}

/// Write `FNPR` anew from the model.
pub fn recount_points(s: &Session, form: &mut Form, view: &mut FormView) -> openck_session::Result<()> {
    read_markers(s, form, view);
    let Some(at) = form.list(POINTS) else { return Ok(()) };
    form.value.remove_path(&at);
    for (i, p) in points(&view.markers.as_ref().map_or(Vec::new(), |m| m.1.clone())).iter().enumerate() {
        form.set_bytes_at(&element(form, &at, i), p)?;
    }
    Ok(())
}

fn boxes(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    let rect = ui.max_rect();
    let v = ui.visuals();
    ui.painter().rect(rect, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(4.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().interact_size.y = 18.0;
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(&mut child, add);
}

/// Active Markers: a mark is a bit of `MNAM`, a click on a name shows its entry points.
pub fn markers(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    read_markers(s, form, view);
    let all = view.markers.clone().unwrap_or_default().1;
    let row = view.rows.get(MARKERS.name).copied();
    let mut chosen = row;
    layout::change(form, view, b"MNAM", "", |v| {
        let Value::Int(x) = v else { return false };
        let was = *x;
        boxes(ui, "markers", |ui| {
            for (i, (kind, _)) in all.iter().enumerate().take(ACTIVE) {
                ui.horizontal(|ui| {
                    let mut on = *x >> i & 1 == 1;
                    if ui.checkbox(&mut on, "").changed() {
                        *x ^= 1 << i;
                    }
                    let name = match kind {
                        1 => format!("{} {i}", tl("Sit")),
                        2 => format!("{} {i}", tl("Sleep")),
                        // The CK writes UNKNOWN for these.
                        4 => format!("{} {i}", tl("Lean")),
                        _ => format!("{} {i}", tl("Unknown")),
                    };
                    if ui.selectable_label(row == Some(i), name).clicked() {
                        chosen = Some(i);
                    }
                });
            }
        });
        *x != was
    });
    if let Some(i) = chosen {
        view.rows.insert(MARKERS.name, i);
    }
}

/// The chosen marker of the model, and the element of the record about it if there is one.
fn chosen(form: &Form, view: &FormView) -> Option<(usize, u16, Option<usize>)> {
    let i = view.rows.get(MARKERS.name).copied()?;
    let entries = view.markers.as_ref()?.1.get(i)?.1;
    let at = form.list(MARKERS.name)?;
    let k = (0..form.value.element_count(&at)).find(|k| number(form, &at, *k, MARKERS.cols[0]) == Some(i as i64));
    Some((i, entries, k))
}

/// Write the disabled entry points and the keyword of marker `i`; an element that says nothing is taken away, as in the CK.
fn write(form: &mut Form, view: &mut FormView, i: usize, k: Option<usize>, off: i64, keyword: i64) {
    let Some(at) = form.list(MARKERS.name) else { return };
    if off == 0 && keyword == 0 {
        if let Some(k) = k {
            view.note(form.value.remove_member(&element(form, &at, k)));
        }
        return;
    }
    let k = k.unwrap_or_else(|| {
        let n = form.value.element_count(&at);
        view.note(form.value.add(&openck_model::Addable::Element(at.clone())));
        n
    });
    for (c, x) in MARKERS.cols.iter().zip([i as i64, off, keyword]) {
        if number(form, &at, k, *c) != Some(x) {
            set_number(form, view, &at, k, *c, x);
        }
    }
}

fn about(form: &Form, k: Option<usize>, c: usize) -> i64 {
    k.zip(form.list(MARKERS.name)).and_then(|(k, at)| number(form, &at, k, MARKERS.cols[c])).unwrap_or(0)
}

/// Marker Entry Points: those the model has; a mark is taken off by a bit of the record. The last one stays on.
pub fn entry_points(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    read_markers(s, form, view);
    let Some((i, there, k)) = chosen(form, view) else {
        ui.disable();
        return boxes(ui, "points", |_| {});
    };
    let was = about(form, k, 1);
    let mut off = was;
    boxes(ui, "points", |ui| {
        for (bit, name) in ENTRIES.into_iter().filter(|(b, _)| there >> b & 1 == 1) {
            let mut on = off >> bit & 1 == 0;
            let last = on && i64::from(there) & !off & !(1 << bit) == 0;
            if ui.add_enabled(!last, egui::Checkbox::new(&mut on, tl(name))).changed() {
                off ^= 1 << bit;
            }
        }
    });
    if off != was {
        write(form, view, i, k, off, about(form, k, 2));
    }
}

pub fn marker_keyword(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some((i, _, k)) = chosen(form, view) else {
        ui.disable();
        return layout::button_like(ui, "");
    };
    let cur = Some(GlobalId(about(form, k, 2) as u32)).filter(|g| g.0 != 0);
    if let Some(g) = choose(ui, s, view, "KYWD", &[Sig(*b"KYWD")], cur) {
        write(form, view, i, k, about(form, k, 1), g.map_or(0, |g| i64::from(g.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another model of a piece of furniture has other markers.
    #[test]
    fn points_are_counted_again() {
        use crate::made_game::{folder, game, rec};
        let meshes = folder("furniture").join("Data").join("meshes");
        std::fs::create_dir_all(&meshes).unwrap();
        std::fs::write(meshes.join("bench.nif"), openck_testdata::bench()).unwrap();
        let old = vec![(b"MODL", b"old.nif\0".to_vec()), (b"MNAM", vec![1, 0, 0, 0]), (b"FNPR", vec![2, 0, 31, 0])];
        let s = game("furniture", vec![rec(b"FURN", 0x801, "Bench", old)]);
        let mut form = s.open_form(GlobalId(0x801)).unwrap();
        let mut view = FormView::default();
        let of = |form: &Form| {
            let at = form.list(POINTS).unwrap();
            (0..form.value.element_count(&at)).map(|i| form.bytes_at(&element(form, &at, i)).unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(of(&form), [[2, 0, 31, 0]]);
        form.set_bytes(b"MODL", Some(b"bench.nif\0")).unwrap();
        recount_points(&s, &mut form, &mut view).unwrap();
        assert_eq!(of(&form), [[1, 0, 1, 0], [4, 0, 2, 0]]);
        form.set_bytes(b"MODL", Some(b"none.nif\0")).unwrap();
        recount_points(&s, &mut form, &mut view).unwrap();
        assert!(of(&form).is_empty());
        std::fs::remove_dir_all(folder("furniture")).ok();
    }

    /// The furniture of the game says of its models the same as we do.
    #[test]
    fn points_of_the_game() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let options = openck_session::OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Skyrim.esm".into()],
            active: openck_session::Active::New("OpenCK-editor-test.esp".into()),
        };
        let mut s = Session::open(&options).unwrap();
        let (mut same, mut all) = (0, 0);
        for g in s.forms_of(Sig(*b"FURN")) {
            let mut form = s.open_form(g).unwrap();
            let at = form.list(POINTS).unwrap();
            let of = |form: &Form| (0..form.value.element_count(&at)).map(|i| form.bytes_at(&element(form, &at, i)).unwrap()).collect::<Vec<_>>();
            let was = of(&form);
            recount_points(&s, &mut form, &mut FormView::default()).unwrap();
            all += 1;
            same += usize::from(of(&form) == was);
            if of(&form) != was && all - same < 12 {
                eprintln!("{}: {was:?} {:?}", s.describe(g), of(&form));
            }
        }
        eprintln!("FNPR: {same} из {all}");
        assert!(same * 10 >= all * 9, "{same} {all}");
    }
}
