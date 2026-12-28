//! The window of the game settings (dialog 170 of the CK, docs/ck/form-windows.md#настройки-игры): all of them on the left,
//! the value of the chosen one on the right. The type is the first letter of the name.

use eframe::egui::{self, Align, DragValue, Ui};
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::columns::left;
use crate::forms::{self, FormView};
use crate::layout::W::{Own, Place, Press, Text};
use crate::layout::{At, Layout, Push, button_like, float};
use crate::list_box::{self, Can, Cell};
use crate::ref_pick::passes;

const KEY: &str = "Game Settings";

fn kind(s: &Session, form: &Form) -> u8 {
    let id = form.path(b"EDID").map(|p| s.form_text(form, &p)).unwrap_or_default();
    id.bytes().next().unwrap_or(0)
}

/// The filter outlives the form: choosing another setting changes the whole view.
fn filter(ui: &mut Ui, _: &mut Session, _: &mut Form, _: &mut FormView) {
    let id = egui::Id::new(KEY);
    let mut t: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    if ui.add_sized(ui.available_size(), egui::TextEdit::singleline(&mut t)).changed() {
        ui.data_mut(|d| d.insert_temp(id, t));
    }
}

fn list(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    view.listed = true;
    let by: String = ui.data(|d| d.get_temp(egui::Id::new(KEY))).unwrap_or_default();
    let all = std::mem::take(view.lists.entry(KEY).or_insert_with(|| crate::batch::forms(s, &[form.sig])));
    let v: Vec<&(GlobalId, String)> = all.iter().filter(|x| passes(&x.1, &by)).collect();
    // The chosen one may be filtered out: then no row is the current one.
    let row = v.iter().position(|x| x.0 == form.form).unwrap_or(usize::MAX);
    let size = ui.available_size();
    let out = list_box::show(ui, ui.id().with(KEY), size, &[left("Editor ID", 0.75), left("Data Value", 1.25)], v.len(), row, Can::default(), &mut |i, c| {
        Cell::from(if c == 0 { v[i].1.clone() } else { s.setting_text(v[i].0) })
    });
    if let Some(x) = v.get(out.row).filter(|x| out.row != row && x.0 != form.form) {
        view.switch = Some(x.0);
    }
    view.lists.insert(KEY, all);
}

fn number(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut b: [u8; 4] = form.bytes(b"DATA").and_then(|d| d.get(..4)?.try_into().ok()).unwrap_or_default();
    let changed = match kind(s, form) {
        b'f' => {
            let mut x = f32::from_le_bytes(b);
            let c = ui.add(float(ui, &mut x)).changed() && x.is_finite();
            b = x.to_le_bytes();
            c
        }
        k @ (b'i' | b'b') => {
            let mut x = i32::from_le_bytes(b);
            let c = ui.add(DragValue::new(&mut x).range(if k == b'b' { 0..=1 } else { i32::MIN..=i32::MAX })).changed();
            b = x.to_le_bytes();
            c
        }
        _ => {
            ui.disable();
            return button_like(ui, "");
        }
    };
    if changed {
        view.note(form.set_bytes(b"DATA", Some(&b)));
    }
}

fn string(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    match form.path(b"DATA").filter(|_| kind(s, form) == b's') {
        Some(p) => forms::text(ui, s, form, view, &p, 8),
        None => {
            ui.disable();
            button_like(ui, "");
        }
    }
}

#[rustfmt::skip]
static SETTINGS_AT: [At; 11] = [
    At((23, 3, 206, 12), Own(filter)),
    At((0, 4, 22, 10), Text("Filter", Align::Max)),
    At((2, 18, 227, 198), Own(list)),
    At((308, 31, 153, 12), Own(number)),
    At((240, 33, 62, 8), Text("Numeric value", Align::Max)),
    At((253, 53, 80, 8), Text("String value", Align::Min)),
    At((253, 64, 208, 128), Own(string)),
    At((289, 202, 50, 14), Press(Push::Ok)),
    At((384, 202, 50, 14), Press(Push::Cancel)),
    At((284, 222, 60, 11), Press(Push::All)),
    At((384, 220, 50, 14), Press(Push::Apply)),
];

pub static SETTINGS: Layout = Layout { sig: b"GMST", size: [472.0, 238.0], top: &[&[Place(&SETTINGS_AT)]], pages: &[] };

#[cfg(test)]
mod tests {
    use super::*;
    use openck_esp::Sig;

    #[test]
    fn values_in_the_list() {
        use crate::made_game::{folder, game, rec};
        let all = [("bOn", vec![1, 0, 0, 0], "1"), ("iMany", (-3_i32).to_le_bytes().to_vec(), "-3"), ("fHalf", 0.5_f32.to_le_bytes().to_vec(), "0.500000"), ("sText", b"Hello\0".to_vec(), "Hello")];
        let s = game("setting-values", (0x801..).zip(&all).map(|(i, (name, data, _))| rec(b"GMST", i, name, vec![(b"DATA", data.clone())])).collect());
        for (i, (name, _, want)) in (0x801..).zip(all) {
            assert_eq!(s.setting_text(GlobalId(i)), want, "{name}");
        }
        std::fs::remove_dir_all(folder("setting-values")).ok();
    }

    /// Every setting of the game has the four bytes or the text the window shows.
    #[test]
    fn every_setting_has_a_value() {
        let Some(mut s) = crate::rule_knobs::tests::open("OpenCK-settings-test.esp") else { return };
        let mut seen = std::collections::BTreeMap::new();
        for g in s.forms_of(Sig(*b"GMST")) {
            let f = s.open_form(g).unwrap();
            let k = kind(&s, &f);
            let b = f.bytes(b"DATA").unwrap();
            assert!(k == b's' || b.len() == 4 && (k != b'b' || b[0] < 2 && b[1..] == [0; 3]), "{}: {b:?}", s.editor_id(g));
            *seen.entry(char::from(k)).or_insert(0) += 1;
        }
        assert!(seen.keys().all(|k| "bifs".contains(*k)) && seen.len() >= 3, "{seen:?}");
    }
}
