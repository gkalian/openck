//! The Unload Event of an object of animations: an event of the behavior of a project. The project is only a way to the
//! event, the record does not have it (docs/ck/form-windows.md#эффекты-и-звук).

use std::collections::HashMap;

use eframe::egui::Ui;
use openck_session::{Form, Session};

use crate::batch::combo_at;
use crate::forms::FormView;
use crate::i18n::tl;

/// The projects of the Idle Manager and the events of those that were looked into.
pub struct Projects {
    files: Vec<String>,
    events: HashMap<usize, Vec<String>>,
    chosen: usize,
}

impl Projects {
    fn events(&mut self, s: &Session, i: usize) -> &[String] {
        let file = &self.files[i];
        self.events.entry(i).or_insert_with(|| s.behavior_events(file).unwrap_or_default())
    }

    /// The first project with the event is shown, else the first one.
    fn open(s: &mut Session, event: &str) -> Projects {
        let mut out = Projects { files: s.idles().files(), events: HashMap::new(), chosen: 0 };
        if !event.is_empty() {
            let has = |p: &mut Projects, i: usize| p.events(s, i).iter().any(|e| e.eq_ignore_ascii_case(event));
            out.chosen = (0..out.files.len()).find(|i| has(&mut out, *i)).unwrap_or(0);
        }
        out
    }
}

fn event_of(s: &Session, form: &Form) -> String {
    form.path(b"BNAM").map(|p| s.form_text(form, &p)).unwrap_or_default()
}

pub fn project(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if view.projects.is_none() {
        view.projects = Some(Projects::open(s, &event_of(s, form)));
    }
    let p = view.projects.as_mut().unwrap();
    let shown = p.files.get(p.chosen).cloned().unwrap_or_default();
    let w = ui.available_width();
    if let (Some(Some(i)), _) = combo_at(ui, "project", &shown, p.files.len(), |i| p.files[i].clone(), w) {
        p.chosen = i;
    }
}

pub fn event(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let now = event_of(s, form);
    let Some(p) = view.projects.as_mut() else { return };
    let events = if p.files.is_empty() { Vec::new() } else { p.events(s, p.chosen).to_vec() };
    let shown = if now.is_empty() { tl("NONE") } else { &now };
    let w = ui.available_width();
    if let (Some(pick), _) = combo_at(ui, "event", shown, events.len(), |i| events[i].clone(), w) {
        let done = match (pick, form.path(b"BNAM")) {
            (Some(i), Some(path)) => form.set_text(&path, events[i].as_bytes().to_vec()),
            (None, Some(path)) => {
                form.value.remove_path(&path);
                Ok(())
            }
            _ => Ok(()),
        };
        view.note(done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game, rec};

    #[test]
    fn projects_of_idles() {
        let file = |f: &str| (b"DNAM", [f.as_bytes(), &[0]].concat());
        let idle = |id, name: &str, f: &str| rec(b"IDLE", id, name, vec![file(f)]);
        let mut s = game("projects", vec![idle(0x801, "A", "Actors\\B\\B.hkx"), idle(0x802, "B", "actors\\b\\b.HKX"), idle(0x803, "C", "Actors\\A\\A.hkx"), rec(b"IDLE", 0x804, "D", vec![])]);
        // No file is there to look for the event in: the first project is shown.
        let p = Projects::open(&mut s, "Unequip");
        assert_eq!((p.files.len(), p.files[0].to_lowercase(), p.chosen), (2, "actors\\a\\a.hkx".to_string(), 0));
        assert_eq!(p.events.len(), 2);
        assert!(Projects::open(&mut s, "").events.is_empty(), "nothing is read without need");
        std::fs::remove_dir_all(folder("projects")).ok();
    }
}
