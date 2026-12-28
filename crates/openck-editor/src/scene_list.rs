//! The list of the scenes of a quest beside the board, and the choice of actors for a scene (dialog 189 of the CK).

use std::collections::BTreeSet;

use eframe::egui::{self, Ui, vec2};
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::Board;
use crate::list_box::{self, Can, Col};
use crate::look::{buttons, dialog_of, push};

/// What is being asked: New Scene ID, or whether a scene is to be deleted.
#[derive(Clone)]
enum Ask {
    Name(String),
    Delete(GlobalId),
}

/// The scenes of the quest of this one.
pub fn scenes(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(q) = form.link(b"PNAM") else { return ui.disable() };
    of_quest(ui, s, q, Some(form), view);
}

/// The scenes of a quest; what is chosen goes to `view.open`.
pub fn of_quest(ui: &mut Ui, s: &mut Session, q: GlobalId, form: Option<&mut Form>, view: &mut FormView) {
    let list = view.scenes.get_or_insert_with(|| s.scenes_of(q)).clone();
    let cur = form.as_ref().and_then(|f| list.iter().position(|x| x.0 == f.form)).unwrap_or(usize::MAX);
    let flags = |g: GlobalId| -> String {
        let f = match form.as_ref().filter(|f| f.form == g) {
            Some(f) => f.bytes(b"FNAM"),
            None => s.open_form(g).ok().and_then(|f| f.bytes(b"FNAM")),
        };
        let x = f.and_then(|b| b.first().copied()).unwrap_or(0);
        [(1, "B"), (2, "E")].iter().filter(|f| x & f.0 != 0).map(|f| f.1).collect()
    };
    const COLS: [Col; 3] =
        [Col { title: "EditorID", share: 0.75, center: false }, Col { title: "FormID", share: 0.05, center: false }, Col { title: "Flags", share: 0.2, center: false }];
    // The name of the scene of this window as it is typed there.
    let own = form.as_ref().and_then(|f| Some((f.form, String::from_utf8_lossy(&f.bytes(b"EDID")?).trim_end_matches('\0').to_string())));
    let name = |g: GlobalId, n: &String| own.as_ref().filter(|x| x.0 == g).map_or(n, |x| &x.1).clone();
    let texts: Vec<[String; 3]> = list.iter().map(|(g, n)| [name(*g, n), format!("{:08X}", g.0), flags(*g)]).collect();
    let size = ui.available_size();
    let can = Can { new: &["New"], delete: true, open: true, ..Can::default() };
    let out = list_box::show(ui, ui.id().with("scenes"), size, &COLS, list.len(), cur, can, &mut |i, c| texts[i][c].clone().into());
    let id = ui.id().with("scene asked");
    let start = out.again.filter(|x| x.1 == 0).map(|(i, _, at)| (list[i].0, texts[i][0].clone(), at));
    let typed = list_box::typed(ui, id, start, out.open.is_some());
    let mut asked = ui.data(|d| d.get_temp::<Ask>(id));
    if out.new.is_some() {
        asked = Some(Ask::Name(s.editor_id(q)));
    } else if let Some((g, _)) = out.delete.and_then(|i| list.get(i)) {
        asked = Some(Ask::Delete(*g));
    } else if let Some((g, _)) = out.open.or(Some(out.row)).filter(|i| *i != cur).and_then(|i| list.get(i)) {
        view.open = Some(*g);
    }
    if let Some((g, t)) = typed {
        rename(s, form, view, g, t.trim());
    } else if let Some(a) = asked.take() {
        asked = ask(ui, s, form, view, q, a);
    }
    ui.data_mut(|d| match asked {
        Some(a) => {
            d.insert_temp(id, a);
        }
        None => d.remove::<Ask>(id),
    });
}

fn ask(ui: &mut Ui, s: &mut Session, form: Option<&mut Form>, view: &mut FormView, quest: GlobalId, mut a: Ask) -> Option<Ask> {
    let mut end = None;
    let (title, yes, no) = match a {
        Ask::Name(_) => ("New Scene ID", "OK", "Cancel"),
        Ask::Delete(_) => ("Confirm", "Yes", "No"),
    };
    let shut = dialog_of(ui.ctx(), "scene list ask", tl(title), None, |ui| {
        match &mut a {
            Ask::Name(t) => {
                let r = ui.add(egui::TextEdit::singleline(t).desired_width(300.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    end = Some(true);
                } else {
                    r.request_focus();
                }
            }
            Ask::Delete(g) => _ = ui.label(format!("{}\n{}", tl("Delete scene?"), s.editor_id(*g))),
        }
        ui.add_space(8.0);
        buttons(ui, |ui| {
            for (t, x) in [(yes, true), (no, false)] {
                if push(ui, t).clicked() {
                    end = Some(x);
                }
            }
        });
    });
    match (end, a) {
        (Some(true), Ask::Name(t)) => new(s, view, quest, t.trim()),
        (Some(true), Ask::Delete(g)) => delete(s, form, view, g),
        (None, a) if !shut => return Some(a),
        _ => {}
    }
    None
}

fn new(s: &mut Session, view: &mut FormView, quest: GlobalId, edid: &str) {
    match s.scene_add(quest, edid) {
        Ok(g) => (view.open, view.moved, view.scenes) = (Some(g), true, None),
        Err(e) => view.fail(e.to_string()),
    }
}

/// Another ID for a scene. That of the window is changed in it and goes with its other edits; any other is written at once.
fn rename(s: &mut Session, form: Option<&mut Form>, view: &mut FormView, g: GlobalId, name: &str) {
    if let Some(form) = form.filter(|f| f.form == g) {
        if form.editable {
            view.note(form.set_bytes(b"EDID", Some(&[name.as_bytes(), &[0]].concat())));
        }
    } else if name != s.editor_id(g) {
        match s.rename(g, name) {
            Ok(()) => (view.moved, view.scenes) = (true, None),
            Err(e) => view.fail(e.to_string()),
        }
    }
}

fn delete(s: &mut Session, form: Option<&mut Form>, view: &mut FormView, g: GlobalId) {
    match s.scene_delete(g) {
        Ok(()) => {
            (view.moved, view.scenes) = (true, None);
            if let Some(form) = form.filter(|f| f.form == g) {
                // Its window closes when the forms are read again; what was edited in it goes too.
                form.value = form.original.clone();
                form.flags = form.flags_was;
            }
        }
        Err(e) => view.fail(e.to_string()),
    }
}

// ---- Select Form ----

#[derive(Clone, Default)]
struct Pick {
    filter: String,
    on: BTreeSet<i64>,
    last: usize,
}

/// Ask for actors: the aliases of the quest that the scene has not. `Some` closes the dialog, with none of them for Cancel.
pub fn actors(ui: &mut Ui, view: &FormView, has: &[i64]) -> Option<Vec<i64>> {
    let list: Vec<(i64, String)> = view.aliases.iter().filter(|a| a.0 >= 0 && !view.places.contains(&a.0) && !has.contains(&a.0)).cloned().collect();
    several(ui, "scene actors", &list)
}

/// Choose several of `all` in the CK's dialog Select Form.
pub fn several(ui: &mut Ui, key: &str, all: &[(i64, String)]) -> Option<Vec<i64>> {
    let id = ui.id().with(key);
    let mut p = ui.data(|d| d.get_temp::<Pick>(id)).unwrap_or_default();
    let want = p.filter.trim().to_lowercase();
    let mut list: Vec<&(i64, String)> = all.iter().filter(|a| a.1.to_lowercase().contains(&want)).collect();
    list.sort_by_cached_key(|a| a.1.to_lowercase());
    let mut end = None;
    let shut = dialog_of(ui.ctx(), key, tl("Select Form"), Some(vec2(200.0, 257.0) * crate::layout::UNIT), |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(200.0, 257.0) * crate::layout::UNIT, egui::Sense::hover());
        let b = Board { origin: rect.min };
        b.at(ui, (28, 5, 166, 14), true, |ui| ui.add_sized(ui.available_size(), egui::TextEdit::singleline(&mut p.filter)));
        b.text(ui, (8, 7, 18, 8), tl("Filter"), egui::Align::Min);
        b.at(ui, (5, 23, 189, 213), true, |ui| {
            let (area, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
            let v = ui.visuals().clone();
            ui.painter().rect(area, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(1.0)).layout(egui::Layout::top_down(egui::Align::Min)));
            crate::look::list(&mut inner, 0.0);
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(&mut inner, 17.0, list.len(), |ui, rows| {
                for i in rows {
                    let (n, name) = list[i];
                    let r = crate::look::row(ui, p.on.contains(n), name.clone());
                    if r.double_clicked() {
                        end = Some(vec![*n]);
                    } else if r.clicked() {
                        let m = ui.input(|i| i.modifiers);
                        if m.shift {
                            let (a, z) = (p.last.min(i), p.last.max(i).min(list.len() - 1));
                            p.on.extend(list[a..=z].iter().map(|x| x.0));
                        } else if !m.command {
                            p.on = [*n].into();
                        } else if !p.on.remove(n) {
                            p.on.insert(*n);
                        }
                        if !m.shift {
                            p.last = i;
                        }
                    }
                }
            });
        });
        if b.at(ui, (60, 239, 70, 16), true, |ui| crate::layout::button(ui, tl("OK")).clicked()) {
            end = Some(p.on.iter().copied().collect());
        }
    });
    let end = end.or(shut.then(Vec::new));
    ui.data_mut(|d| if end.is_some() { d.remove::<Pick>(id) } else { d.insert_temp(id, p) });
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    /// Without the game: a scene of the list gets its name at once, that of the window waits for its other edits.
    #[test]
    fn a_scene_gets_a_name() {
        use crate::made_game::{game, rec};
        let id = |v: u32| v.to_le_bytes().to_vec();
        let scene = |i, n| rec(b"SCEN", i, n, vec![(b"FNAM", id(0)), (b"PNAM", id(0x810)), (b"INAM", id(0))]);
        let mut s = game("scene-names", vec![rec(b"QUST", 0x810, "Quest", vec![]), scene(0x811, "One"), scene(0x812, "Two")]);
        let (one, two) = (GlobalId(0x811), GlobalId(0x812));
        let mut form = s.open_form(one).unwrap();
        let mut view = FormView::default();
        rename(&mut s, Some(&mut form), &mut view, two, "Two");
        assert!(!view.moved && s.set.chain(two).len() == 1);
        rename(&mut s, Some(&mut form), &mut view, two, "Second");
        assert!(std::mem::take(&mut view.moved) && s.editor_id(two) == "Second");
        rename(&mut s, Some(&mut form), &mut view, two, "One");
        assert!(view.error.take().is_some() && !view.moved && s.editor_id(two) == "Second");
        rename(&mut s, Some(&mut form), &mut view, one, "First");
        assert!(view.error.is_none() && s.editor_id(one) == "One" && form.is_changed());
        s.apply(&form).unwrap();
        assert_eq!(s.editor_id(one), "First");
        let _ = std::fs::remove_dir_all(&s.game);
    }

    /// A new scene is opened; deleting the one of the window drops what was edited in it.
    #[test]
    fn a_scene_of_the_list() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-list-test.esp".into()) }).unwrap();
        let old = s.forms_of(openck_esp::Sig(*b"SCEN"))[0];
        let mut view = FormView::default();
        let quest = s.open_form(old).unwrap().link(b"PNAM").unwrap();
        new(&mut s, &mut view, quest, "1bad");
        assert!(view.error.take().is_some() && view.open.is_none());
        new(&mut s, &mut view, quest, "TestScene");
        let g = view.open.take().unwrap();
        assert!(std::mem::take(&mut view.moved));
        let mut f = s.open_form(g).unwrap();
        assert!(f.list("Phases").is_some() && f.list("Actors").is_some() && f.list("Actions").is_some());
        f.set_bytes(b"FNAM", Some(&[1, 0, 0, 0])).unwrap();
        let mut other = s.open_form(old).unwrap();
        delete(&mut s, Some(&mut other), &mut view, old);
        assert!(view.error.take().is_some() && !view.moved);
        delete(&mut s, Some(&mut f), &mut view, g);
        assert!(view.moved && !f.is_changed() && s.open_form(g).is_err());
    }
}
