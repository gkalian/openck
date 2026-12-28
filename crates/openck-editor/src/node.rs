//! The properties of a node of the Story Manager (the lower part of dialog 397 of the CK): what is shown depends on the type
//! of the node and on whether one of its quests is chosen in the tree.

use eframe::egui::{Align, Ui};
use openck_model::Path;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{List, button_like, conditions_in, label_in, member, of_chosen, tick};

pub static QUESTS: List = List::new("Quests", "Quests", &[(0, "", "Quest"), (1, "", "24 Hours Till Reset"), (2, "", "Hours until reset")]);

/// A quest of the node is chosen: the tree says which.
pub fn quest(_: &Form, view: &FormView) -> bool {
    view.rows.contains_key(QUESTS.name)
}

pub fn node(form: &Form, view: &FormView) -> bool {
    !quest(form, view)
}

fn word(form: &Form, sig: &[u8; 4]) -> u32 {
    form.bytes(sig).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes)
}

/// The chosen quest, or the ID of the node.
pub fn id(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if quest(form, view) {
        ui.disable();
        button_like(ui, &view.effect.as_ref().map(|q| s.editor_id(q.form)).unwrap_or_default());
    } else {
        crate::layout::placed(ui, s, form, view, &crate::layout::W::Id);
    }
}

pub fn hours(form: &Form, view: &FormView) -> Option<(Path, &'static str)> {
    if !quest(form, view) {
        return None;
    }
    of_chosen(form, view, &QUESTS, &form.list(QUESTS.name)?, 2).map(|p| (p, ""))
}

pub fn hours_label(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if quest(form, view) {
        label_in(ui, ui.max_rect(), tl("Hours until reset"), Align::Max);
    }
}

/// Max concurrent quests: none is no limit.
pub fn limited(form: &Form, view: &FormView) -> bool {
    node(form, view) && word(form, b"XNAM") != 0
}

pub fn limit(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = word(form, b"XNAM") != 0;
    if tick(ui, &mut on, "Max concurrent quests") {
        view.note(form.set_bytes(b"XNAM", Some(&u32::from(on).to_le_bytes())));
    }
}

/// The flag Num quests to run; without it the number is one.
const COUNTED: u32 = 1 << 18;

pub fn counted(form: &Form, view: &FormView) -> bool {
    node(form, view) && word(form, b"DNAM") & COUNTED != 0
}

pub fn count(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let flags = word(form, b"DNAM");
    let mut on = flags & COUNTED != 0;
    if tick(ui, &mut on, "Num quests to run") {
        view.note(form.set_bytes(b"DNAM", Some(&(flags ^ COUNTED).to_le_bytes())));
        if !on || word(form, b"MNAM") == 0 {
            view.note(form.set_bytes(b"MNAM", Some(&1u32.to_le_bytes())));
        }
    }
}

/// Those of the node; of a chosen quest its own ones, only to look at.
pub fn conditions(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if !quest(form, view) {
        return crate::layout::placed(ui, s, form, view, &crate::layout::W::Conds);
    }
    let Some(mut q) = view.effect.take() else { return };
    if let Some(p) = member(&q, "Story Manager Conditions").and_then(|p| conditions_in(&q, p)) {
        ui.disable();
        view.conditions(ui, s, &mut q, &p);
    }
    view.effect = Some(q);
}
