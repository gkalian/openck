//! Form Tree Popup of the idle animations: Insert, Duplicate, Copy, Paste, Delete, and what they ask
//! (docs/ck/form-windows.md#анимации).

use eframe::egui::{self, Ui};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, IdlePlace, Session};

use crate::forms::{FormView, choose};
use crate::i18n::tl;
use crate::idle::{Key, Tree};
use crate::look::{buttons, dialog_of, push};
use crate::tree_drag::Zone;

thread_local! {
    static CLIP: std::cell::Cell<Option<GlobalId>> = const { std::cell::Cell::new(None) };
}

#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    Duplicate,
    Sibling,
    Child,
    Delete,
    Copy,
    Paste,
    Refresh,
}

/// What is typed for a new idle or a new behavior file.
#[derive(Clone)]
pub enum Ask {
    /// The place; `None`: the root of the action that is chosen.
    New { edid: String, file: String, at: Option<IdlePlace>, action: Option<GlobalId> },
    File(String),
    Delete(GlobalId, usize),
}

fn idle(t: &Tree, key: &Key) -> Option<GlobalId> {
    if let Key::Idle(g) = key { Some(*g).filter(|g| t.node(*g).is_some()) } else { None }
}

/// The place of a new or a moved idle by a line of the tree; the actions have one idle each, the loose ones no order.
fn place(t: &Tree, key: &Key, z: Zone) -> Option<IdlePlace> {
    match key {
        Key::File(_) => None,
        Key::Action(_, a) if a.0 == 0 => Some(IdlePlace::Loose),
        Key::Action(_, a) => Some(IdlePlace::Root(*a)),
        Key::Idle(g) => match (t.node(*g)?.parent, z) {
            (None, _) => Some(IdlePlace::Loose),
            (_, Zone::Into) => Some(IdlePlace::Last(*g)),
            (Some(p), _) if t.node(p).is_none() => None,
            (_, Zone::Before) => Some(IdlePlace::Before(*g)),
            (_, Zone::After) => Some(IdlePlace::After(*g)),
        },
    }
}

fn can(t: &Tree, key: &Key, a: Act) -> bool {
    let g = idle(t, key);
    // Under an action, not loose.
    let hung = g.is_some_and(|g| t.node(g).is_some_and(|n| n.parent.is_some()));
    let inner = g.is_some_and(|g| t.node(g).and_then(|n| n.parent).is_some_and(|p| t.node(p).is_some()));
    match a {
        Act::Duplicate => inner,
        Act::Sibling => matches!(key, Key::File(_)) || inner || g.is_some() && !hung,
        // The actions of the tree have their idles already.
        Act::Child => matches!(key, Key::File(_)) || hung || matches!(key, Key::Action(_, a) if a.0 == 0),
        Act::Delete | Act::Copy => g.is_some(),
        Act::Paste => hung && CLIP.get().is_some(),
        Act::Refresh => true,
    }
}

pub fn menu(ui: &mut Ui, t: &Tree, key: &Key) -> Option<Act> {
    let mut out = None;
    for (a, name) in [
        (Act::Duplicate, "Duplicate"),
        (Act::Sibling, "Insert Sibling"),
        (Act::Child, "Insert Child"),
        (Act::Delete, "Delete"),
        (Act::Copy, "Copy"),
        (Act::Paste, "Paste"),
        (Act::Refresh, "Refresh"),
    ] {
        if ui.add_enabled(can(t, key, a), egui::Button::new(tl(name))).clicked() {
            out = Some(a);
            ui.close_menu();
        }
    }
    out
}

/// Take what an action on the tree gave: it is read again, and a new idle is opened.
fn took(view: &mut FormView, t: &mut Tree, r: openck_session::Result<Option<GlobalId>>) -> bool {
    match r {
        Ok(new) => {
            t.stale();
            view.moved = true;
            if new.is_some() {
                view.open = new;
            }
            true
        }
        Err(e) => {
            view.fail(e.to_string());
            false
        }
    }
}

pub fn act(s: &mut Session, view: &mut FormView, t: &mut Tree, key: &Key, a: Act) {
    if !can(t, key, a) {
        return;
    }
    let g = idle(t, key);
    match (a, g) {
        (Act::Duplicate, Some(g)) => _ = took(view, t, s.idle_duplicate(g).map(Some)),
        (Act::Copy, Some(g)) => CLIP.set(Some(g)),
        (Act::Paste, Some(g)) => {
            if let Some(from) = CLIP.get() {
                took(view, t, s.idle_paste(from, g).map(Some));
            }
        }
        (Act::Delete, Some(g)) => t.ask = Some(Ask::Delete(g, s.idle_branch(g).len() - 1)),
        (Act::Refresh, _) => t.stale(),
        (Act::Sibling, None) => t.ask = Some(Ask::File("Actors\\".into())),
        (Act::Sibling | Act::Child, _) => {
            let at = match (g, a) {
                (Some(g), Act::Child) => Some(IdlePlace::First(g)),
                _ => place(t, key, Zone::After),
            };
            t.ask = Some(Ask::New { edid: String::new(), file: t.file(key), at, action: None });
        }
        _ => {}
    }
}

/// An idle was let go of over a line.
pub fn drop(s: &mut Session, view: &mut FormView, t: &mut Tree, from: &Key, to: &Key, z: Zone) {
    let (Some(g), Some(at)) = (idle(t, from), place(t, to, z)) else { return };
    if t.file(from) != t.file(to) {
        return view.fail(tl("Cannot drag an idle to another root.").to_string());
    }
    took(view, t, s.idle_move(g, at).map(|_| None));
}

pub fn ask(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, t: &mut Tree) {
    let Some(mut a) = t.ask.take() else { return };
    let mut end = None;
    let (title, yes, no) = match a {
        Ask::New { .. } => ("New Animation", "OK", "Cancel"),
        Ask::File(_) => ("Select Behavior Graph File", "OK", "Cancel"),
        Ask::Delete(..) => ("Confirm", "Yes", "No"),
    };
    let shut = dialog_of(ui.ctx(), "idle ask", tl(title), None, |ui| {
        let line = |ui: &mut Ui, x: &mut String| ui.add(egui::TextEdit::singleline(x).desired_width(320.0));
        match &mut a {
            Ask::New { edid, file, at, action } => {
                ui.label(format!("{}: {file}", tl("Behavior File")));
                if at.is_none() {
                    ui.horizontal(|ui| {
                        ui.label(tl("Action"));
                        if let Some(g) = choose(ui, s, view, "idle action", &[Sig(*b"AACT")], *action) {
                            *action = g;
                        }
                    });
                }
                ui.label("ID");
                line(ui, edid);
            }
            Ask::File(x) => {
                ui.horizontal(|ui| {
                    line(ui, x);
                    // The behaviors of the game are in its archives: their names are typed, as before.
                    if ui.button("…").on_hover_text(tl("Choose a file")).clicked()
                        && let Some(b) = crate::layout::picked(s, view, "Meshes", &["hkx"])
                    {
                        *x = s.encoding.decode(&b);
                    }
                });
            }
            Ask::Delete(g, n) => {
                ui.label(format!("{}\n{}", tl("Delete the animation?"), s.editor_id(*g)));
                if *n > 0 {
                    ui.label(format!("{}: {n}", tl("Animations under it that will go too")));
                }
            }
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
    match end {
        Some(true) => t.ask = finish(s, form, view, t, a),
        None if !shut => t.ask = Some(a),
        _ => {}
    }
}

/// Do what was asked; what was typed stays if it could not be done.
fn finish(s: &mut Session, form: &mut Form, view: &mut FormView, t: &mut Tree, a: Ask) -> Option<Ask> {
    let done = match &a {
        Ask::New { edid, file, at, action } => match at.or(action.map(IdlePlace::Root)) {
            Some(at) => took(view, t, s.idle_add(edid.trim(), file, at).map(Some)),
            None => {
                view.fail(tl("Choose an action").to_string());
                false
            }
        },
        Ask::File(x) => {
            let ok = x.trim().to_lowercase().ends_with(".hkx");
            if ok {
                t.add_file(x.trim());
            } else {
                view.fail(tl("A behavior file ends with .hkx").to_string());
            }
            ok
        }
        Ask::Delete(g, _) => {
            // The window of a deleted one closes when the forms are read again; what was edited in it goes too.
            let own = s.idle_branch(*g).contains(&form.form);
            let ok = took(view, t, s.idle_delete(*g).map(|_| None));
            if ok && own {
                form.value = form.original.clone();
                form.flags = form.flags_was;
            }
            return None;
        }
    };
    (!done).then_some(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    #[test]
    fn idles_by_the_menu() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-menu-test.esp".into()) }).unwrap();
        let mut t = Tree::read(&mut s);
        let mut view = FormView::default();
        let all = s.idles();
        let a = all.nodes.keys().copied().filter(|g| all.under(*g).len() > 2).min().unwrap();
        let kids = all.under(a).to_vec();
        let mut f = s.open_form(kids[0]).unwrap();
        let root = Key::File(all.file(a).to_lowercase());
        for (key, want) in [(Key::Idle(kids[0]), [true, true, true, true, true, false]), (root.clone(), [false, true, true, false, false, false])] {
            assert_eq!([Act::Duplicate, Act::Sibling, Act::Child, Act::Delete, Act::Copy, Act::Paste].map(|x| can(&t, &key, x)), want);
        }
        // Insert Child is the first, Insert Sibling the next.
        for (k, kind) in [(a, Act::Child), (kids[0], Act::Sibling)] {
            act(&mut s, &mut view, &mut t, &Key::Idle(k), kind);
            let Some(Ask::New { file, at, .. }) = t.ask.take() else { panic!() };
            let q = Ask::New { edid: format!("Test{}", k.0), file, at, action: None };
            assert!(finish(&mut s, &mut f, &mut view, &mut t, q).is_none(), "{:?}", view.error);
            t = Tree::read(&mut s);
        }
        let now = s.idles().under(a).to_vec();
        assert_eq!((now.len(), now[1], now[3]), (kids.len() + 2, kids[0], kids[1]));
        // Dropped before the first, and into another one.
        drop(&mut s, &mut view, &mut t, &Key::Idle(now[2]), &Key::Idle(now[0]), Zone::Before);
        t = Tree::read(&mut s);
        assert_eq!(s.idles().under(a)[0], now[2]);
        drop(&mut s, &mut view, &mut t, &Key::Idle(now[2]), &Key::Idle(now[0]), Zone::Into);
        t = Tree::read(&mut s);
        assert_eq!(s.idles().under(now[0]), [now[2]]);
        // An action of a new file.
        t.add_file("Actors\\Test\\Test.hkx");
        let key = Key::File("actors\\test\\test.hkx".into());
        assert!(t.lines(&s).iter().any(|l| l.1 == key));
        act(&mut s, &mut view, &mut t, &key, Act::Child);
        let Some(Ask::New { edid, file, at: None, .. }) = t.ask.take() else { panic!() };
        let q = Ask::New { edid, file: file.clone(), at: None, action: None };
        assert!(finish(&mut s, &mut f, &mut view, &mut t, q).is_some() && view.error.take().is_some());
        let action = s.forms_of(Sig(*b"AACT"))[0];
        let q = Ask::New { edid: "TestRoot".into(), file, at: None, action: Some(action) };
        assert!(finish(&mut s, &mut f, &mut view, &mut t, q).is_none(), "{:?}", view.error);
        let top = view.open.unwrap();
        assert_eq!((s.idles().nodes[&top].parent, s.idles().file(top)), (Some(action), "Actors\\Test\\Test.hkx"));
        // The form of a deleted one is as it was opened.
        t = Tree::read(&mut s);
        let mut f = s.open_form(now[2]).unwrap();
        f.set_bytes(b"DATA", Some(&[1; 6])).unwrap();
        act(&mut s, &mut view, &mut t, &Key::Idle(now[0]), Act::Delete);
        let q = t.ask.take().unwrap();
        assert!(matches!(q, Ask::Delete(_, 1)));
        finish(&mut s, &mut f, &mut view, &mut t, q);
        assert!(view.error.is_none() && !f.is_changed() && s.open_form(now[2]).is_err());
    }
}
