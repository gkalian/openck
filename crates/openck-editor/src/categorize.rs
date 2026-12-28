//! The buttons Categorize Sounds and Categorize Categories of a sound category: many forms go into it at once
//! (docs/ck/form-windows.md#эффекты-и-звук).

use std::collections::BTreeSet;

use eframe::egui::{self, Ui};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::button;

/// The window Select Form is open.
pub struct Choice {
    sounds: bool,
    list: Vec<(GlobalId, String)>,
    chosen: BTreeSet<GlobalId>,
    filter: String,
}

pub fn sounds(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    press(ui, s, form, view, true);
}

pub fn categories(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    press(ui, s, form, view, false);
}

fn press(ui: &mut Ui, s: &mut Session, form: &Form, view: &mut FormView, sounds: bool) {
    if button(ui, tl(if sounds { "Categorize Sounds" } else { "Categorize Categories" })).clicked() {
        let mut list = crate::batch::forms(s, &[Sig(if sounds { *b"SNDR" } else { *b"SNCT" })]);
        list.retain(|(g, _)| s.fits_category(*g, form.form));
        view.categorize = Some(Choice { sounds, list, chosen: BTreeSet::new(), filter: String::new() });
    }
    let Some(c) = view.categorize.as_mut().filter(|c| c.sounds == sounds) else { return };
    let mut done = false;
    let shut = crate::look::dialog_of(ui.ctx(), "categorize", tl("Select Form"), None, |ui| {
        ui.horizontal(|ui| {
            ui.label(tl("Filter"));
            ui.text_edit_singleline(&mut c.filter);
        });
        let want = c.filter.trim().to_lowercase();
        let found: Vec<&(GlobalId, String)> = c.list.iter().filter(|x| want.is_empty() || x.1.to_lowercase().contains(&want)).collect();
        egui::ScrollArea::vertical().max_height(340.0).auto_shrink([false, true]).show_rows(ui, 18.0, found.len(), |ui, rows| {
            for (g, name) in &found[rows] {
                if ui.selectable_label(c.chosen.contains(g), name).clicked() && !c.chosen.remove(g) {
                    c.chosen.insert(*g);
                }
            }
        });
        ui.add_space(6.0);
        done = ui.button(format!("OK ({})", c.chosen.len())).clicked();
    });
    if done {
        let all: Vec<GlobalId> = c.chosen.iter().copied().collect();
        view.note(s.categorize(form.form, &all).map(|_| ()));
    }
    if done || shut {
        view.categorize = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game, rec};

    /// Categories 0x801 > 0x802 > 0x803: what lies in one does not hold it.
    #[test]
    fn into_a_category() {
        let link = |sig, g: u32| vec![(sig, g.to_le_bytes().to_vec())];
        let all = vec![
            rec(b"SNCT", 0x801, "Top", vec![]),
            rec(b"SNCT", 0x802, "Middle", link(b"PNAM", 0x801)),
            rec(b"SNCT", 0x803, "Low", link(b"PNAM", 0x802)),
            rec(b"SNCT", 0x804, "Other", vec![]),
            rec(b"SNDR", 0x805, "A", link(b"GNAM", 0x801)),
            rec(b"SNDR", 0x806, "B", vec![]),
        ];
        let mut s = game("categorize", all);
        let g = GlobalId;
        let fits: Vec<u32> = (0x801..0x807).filter(|x| s.fits_category(g(*x), g(0x802))).collect();
        assert_eq!(fits, [0x803, 0x804, 0x805, 0x806]);
        assert!(s.categorize(g(0x900), &[g(0x805)]).is_err(), "there is no such category yet");
        assert_eq!(s.categorize(g(0x802), &[g(0x801), g(0x803), g(0x804), g(0x805), g(0x806)]).unwrap(), 3);
        let of = |s: &Session, x: u32, sig| s.open_form(g(x)).unwrap().link(sig);
        assert_eq!([of(&s, 0x804, b"PNAM"), of(&s, 0x805, b"GNAM"), of(&s, 0x806, b"GNAM")], [Some(g(0x802)); 3]);
        assert_eq!(of(&s, 0x801, b"PNAM"), None);
        s.undo().unwrap();
        assert_eq!((of(&s, 0x804, b"PNAM"), of(&s, 0x805, b"GNAM")), (None, Some(g(0x801))), "one step");
        std::fs::remove_dir_all(folder("categorize")).ok();
    }
}
