//! The code of a Papyrus fragment in a form window: a stage of a quest, a phase of a scene, an event of a package. It is
//! written into the source of the fragment script and compiled when the window is applied or on Compile.

use eframe::egui::{self, RichText, Ui};
use openck_session::compile::vmad::show as shown;
use openck_session::{Form, Fragment, Session, Slot};

use crate::forms::FormView;
use crate::i18n::tl;

/// The code of a slot being edited.
pub struct Draft {
    pub slot: Slot,
    was: Option<Fragment>,
    code: String,
    cast: String,
}

impl Draft {
    fn new(slot: Slot, was: Option<Fragment>) -> Draft {
        let (code, cast) = was.as_ref().map_or_else(Default::default, |f| (f.code.clone(), f.cast.clone()));
        Draft { slot, was, code, cast }
    }

    fn changed(&self) -> bool {
        let (code, cast) = self.was.as_ref().map_or(("", ""), |f| (&f.code, &f.cast));
        self.code != code || self.cast != cast
    }

    /// Bound, but there is nothing to edit.
    fn lost(&self) -> bool {
        self.was.as_ref().is_some_and(|f| f.source.is_none())
    }
}

impl FormView {
    /// There is code that is not written yet.
    pub fn has_code(&self) -> bool {
        self.drafts.iter().any(Draft::changed) || self.parts.pending()
    }

    /// Write the code edited in the window; its script is to be compiled. `false` if something was not written.
    pub fn write_code(&mut self, s: &mut Session, form: &mut Form) -> bool {
        for i in 0..self.drafts.len() {
            if self.drafts[i].changed() && !self.save_draft(s, form, i) {
                return false;
            }
        }
        self.parts.write(s)
    }

    fn save_draft(&mut self, s: &Session, form: &mut Form, i: usize) -> bool {
        let d = &mut self.drafts[i];
        let r = match d.code.trim().is_empty() && d.was.is_none() {
            true => Ok(None),
            false => s.set_fragment(form, d.slot, &d.code, &d.cast).map(Some),
        };
        match r.and_then(|script| Ok((script, s.fragment(form, d.slot)?))) {
            Ok((script, now)) => {
                *d = Draft::new(d.slot, now);
                self.compile = script.or(self.compile.take());
                true
            }
            Err(e) => {
                self.fail(e.to_string());
                false
            }
        }
    }
}

/// The dialogs of a fragment.
#[derive(Clone)]
enum Ask {
    /// The code in a large window; what it was before.
    Edit(String),
    Rename(String),
    Delete,
    /// There is nothing to show the properties of.
    Nothing,
}

/// The two tabs of the CK's control: the code, and the names with what is done to the fragment itself.
pub fn show(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, slot: Slot, title: &'static str) {
    let i = match view.drafts.iter().position(|d| d.slot == slot) {
        Some(i) => i,
        None => match s.fragment(form, slot) {
            Ok(f) => {
                view.drafts.push(Draft::new(slot, f));
                view.drafts.len() - 1
            }
            Err(e) => {
                ui.label(RichText::new(e.to_string()).weak());
                return;
            }
        },
    };
    let id = ui.id().with(("fragment", title, format!("{slot:?}")));
    let mut asked = ui.data(|d| d.get_temp::<Ask>(id));
    ui.push_id(id, |ui| {
        let tab = id.with("tab");
        let mut at = ui.data(|d| d.get_temp::<usize>(tab)).unwrap_or(0);
        crate::look::tab_row(ui, &[title, "Advanced"].map(|t| tl(t).to_string()), &mut at);
        ui.data_mut(|d| d.insert_temp(tab, at));
        let hit = if at == 0 { code(ui, s, form, view, i) } else { advanced(ui, s, form, view, i) };
        asked = hit.or(asked.take());
    });
    if let Some(a) = asked.take() {
        asked = ask(ui, s, form, view, slot, a);
    }
    ui.data_mut(|d| match asked {
        Some(a) => {
            d.insert_temp(id, a);
        }
        None => d.remove::<Ask>(id),
    });
    crate::scripts::fragment_props(ui, s, form, view);
}

fn code(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, i: usize) -> Option<Ask> {
    let casts: Vec<String> = match view.drafts[i].slot {
        Slot::Stage { .. } => form.vmad().map_or(Vec::new(), |v| {
            let own = v.fragments.as_ref().map(|f| f.file().to_vec()).unwrap_or_default();
            v.scripts.iter().filter(|x| !x.name.eq_ignore_ascii_case(&own)).map(|x| shown(&x.name)).collect()
        }),
        _ => Vec::new(),
    };
    let (mut save, mut props, mut out) = (false, false, None);
    let d = &mut view.drafts[i];
    if !casts.is_empty() || !d.cast.is_empty() {
        ui.horizontal(|ui| {
            ui.label("kmyQuest");
            let text = if d.cast.is_empty() { format!("({})", tl("none")) } else { d.cast.clone() };
            egui::ComboBox::from_id_salt("cast").width(200.0).selected_text(text).show_ui(ui, |ui| {
                ui.selectable_value(&mut d.cast, String::new(), format!("({})", tl("none")));
                for c in &casts {
                    ui.selectable_value(&mut d.cast, c.clone(), c);
                }
            });
        });
    }
    if d.lost() {
        ui.label(RichText::new(tl("There is no source of the script: the code cannot be shown")).weak());
    } else {
        let edit = egui::TextEdit::multiline(&mut d.code).code_editor().desired_rows(4).desired_width(f32::INFINITY);
        egui::ScrollArea::vertical().id_salt("code").max_height(150.0).show(ui, |ui| ui.add(edit));
    }
    ui.horizontal(|ui| {
        save = ui.add_enabled(d.changed(), egui::Button::new(tl("Compile"))).on_hover_text(tl("Writes the source and compiles it; OK does it too")).clicked();
        props = ui.button(tl("Properties")).clicked();
        if ui.add_enabled(!d.lost(), egui::Button::new(tl("Edit"))).clicked() {
            out = Some(Ask::Edit(d.code.clone()));
        }
    });
    if save {
        view.save_draft(s, form, i);
    }
    if props && !crate::scripts::open_fragment(form, view) {
        out = Some(Ask::Nothing);
    }
    out
}

fn advanced(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, i: usize) -> Option<Ask> {
    let d = &view.drafts[i];
    let none = || tl("<no fragment>").to_string();
    let (script, function) = d.was.as_ref().map_or_else(|| (none(), none()), |f| (f.script.clone(), f.function.clone()));
    egui::Grid::new("names").num_columns(2).show(ui, |ui| {
        ui.label(tl("Script Name:"));
        let r = ui.label(&script);
        if let Some(p) = d.was.as_ref().and_then(|f| f.source.as_ref()) {
            r.on_hover_text(p.display().to_string());
        }
        ui.end_row();
        ui.label(tl("Function Name:"));
        ui.label(&function);
        ui.end_row();
    });
    let (some, whole) = (d.was.is_some(), d.was.is_some() && !d.lost());
    let mut out = None;
    if ui.add_enabled(whole, egui::Button::new(tl("Rename Script"))).clicked() {
        out = Some(Ask::Rename(script));
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(some, egui::Button::new(tl("Delete"))).clicked() {
            out = Some(Ask::Delete);
        }
        let tip = tl("The code goes to a new function");
        if ui.add_enabled(whole, egui::Button::new(tl("Regenerate"))).on_hover_text(tip).clicked() {
            view.renew(s, form, i);
        }
    });
    out
}

impl FormView {
    fn renew(&mut self, s: &mut Session, form: &mut Form, i: usize) {
        if self.drafts[i].changed() && !self.save_draft(s, form, i) {
            return;
        }
        let slot = self.drafts[i].slot;
        match s.renew_fragment(form, slot).and_then(|script| Ok((script, s.fragment(form, slot)?))) {
            Ok((script, now)) => (self.drafts[i], self.compile) = (Draft::new(slot, now), Some(script)),
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// The other fragments lie in the same script: what is edited in them goes to the source first.
    fn rename(&mut self, s: &mut Session, form: &mut Form, name: &str) {
        for i in 0..self.drafts.len() {
            if self.drafts[i].changed() && !self.save_draft(s, form, i) {
                return;
            }
        }
        match s.rename_fragments(form, name) {
            Ok(script) => {
                self.drafts.clear();
                self.compile = Some(script);
            }
            Err(e) => self.fail(e.to_string()),
        }
    }
}

fn ask(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, slot: Slot, mut a: Ask) -> Option<Ask> {
    use crate::look::{buttons, dialog_of, push};
    let mut end = None;
    let title = match &a {
        Ask::Edit(_) => format!("{} {}", tl("Editing fragment attached to"), s.describe(form.form)),
        Ask::Rename(_) => tl("Rename Script").to_string(),
        Ask::Delete => tl("Fragment delete").to_string(),
        Ask::Nothing => tl("Papyrus Fragments").to_string(),
    };
    let size = matches!(a, Ask::Edit(_)).then(|| egui::vec2(780.0, 520.0));
    let shut = dialog_of(ui.ctx(), "fragment ask", &title, size, |ui| {
        let keys: &[(&'static str, bool)] = match &mut a {
            Ask::Edit(_) => {
                if let Some(d) = view.drafts.iter_mut().find(|d| d.slot == slot) {
                    let edit = egui::TextEdit::multiline(&mut d.code).code_editor().desired_rows(28).desired_width(f32::INFINITY);
                    egui::ScrollArea::vertical().id_salt("whole code").max_height(470.0).show(ui, |ui| ui.add(edit));
                }
                &[("OK", true), ("Cancel", false)]
            }
            Ask::Rename(t) => {
                ui.label(tl("Script name:"));
                let r = ui.add(egui::TextEdit::singleline(t).desired_width(300.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    end = Some(true);
                } else {
                    r.request_focus();
                }
                &[("OK", true), ("Cancel", false)]
            }
            Ask::Delete => {
                ui.label(tl("This will delete the fragment entirely, continue?"));
                &[("Yes", true), ("No", false)]
            }
            Ask::Nothing => {
                ui.label(tl("No fragments have actually been made yet. Please save at least one fragment before viewing properties."));
                &[("OK", true)]
            }
        };
        ui.add_space(8.0);
        buttons(ui, |ui| {
            for (t, x) in keys {
                if push(ui, t).clicked() {
                    end = Some(*x);
                }
            }
        });
    });
    let end = end.or(shut.then_some(false));
    match (end, a) {
        (None, a) => return Some(a),
        (Some(false), Ask::Edit(was)) => {
            if let Some(d) = view.drafts.iter_mut().find(|d| d.slot == slot) {
                d.code = was;
            }
        }
        (Some(true), Ask::Rename(t)) => view.rename(s, form, t.trim()),
        (Some(true), Ask::Delete) => {
            view.note(s.drop_fragment(form, slot));
            if let Some(d) = view.drafts.iter_mut().find(|d| d.slot == slot) {
                *d = Draft::new(slot, None);
            }
        }
        _ => {}
    }
    None
}

/// OnBegin, OnEnd and OnChange of a package.
pub fn package_begin(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    show(ui, s, form, view, Slot::PackageBegin, "Papyrus Fragment");
}

pub fn package_end(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    show(ui, s, form, view, Slot::PackageEnd, "Papyrus Fragment");
}

pub fn package_change(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    show(ui, s, form, view, Slot::PackageChange, "Papyrus Fragment");
}
