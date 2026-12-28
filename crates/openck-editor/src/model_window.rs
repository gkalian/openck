//! The CK's Model Data dialog (3266), opened by the button at a model's path in a form window: the path, the textures
//! that replace the model's own, and the picture (docs/ck/form-windows.md). The edits go to the form being edited.

use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Alternate, Form, ModelRef, Session, alternate_for};

use crate::forms::{FormView, choose};
use crate::look;
use crate::i18n::tl;
use crate::layout::model_file;
use crate::preview::{Picture, Screen, state};
use crate::render::{ModelState, Renderer};

type S4 = &'static [u8; 4];

/// The dialog of one model of a form.
pub struct ModelView {
    path: S4,
    info: S4,
    alternates: [u8; 4],
    label: &'static str,
    picture: Picture,
    /// The path the camera was put for.
    seen: String,
    row: usize,
}

/// A row of the table: a shape of the model, an entry of the form, or both.
#[derive(Debug, PartialEq)]
struct Row {
    name: String,
    index: i32,
    /// The entry that is for the shape.
    entry: Option<usize>,
    /// The model has such a shape.
    known: bool,
}

/// The shapes of the model, then the entries for none of them.
fn rows(shapes: &[String], all: &[Alternate]) -> Vec<Row> {
    let names: Vec<(String, i32)> = all.iter().map(|a| (a.name(), a.index)).collect();
    let mut out: Vec<Row> = shapes
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let entry = alternate_for(names.iter().map(|n| (n.0.as_str(), n.1)), name, i as i32);
            Row { name: name.clone(), index: i as i32, entry, known: true }
        })
        .collect();
    for (i, (name, index)) in names.into_iter().enumerate() {
        if !out.iter().any(|r| r.entry == Some(i)) {
            out.push(Row { name, index, entry: Some(i), known: false });
        }
    }
    out
}

/// Give a row a texture set, or take it away.
fn put(all: &mut Vec<Alternate>, row: &Row, set: Option<GlobalId>) {
    // An entry found by its name only may be for other shapes of the name too: this shape gets its own.
    let own = row.entry.filter(|&i| all[i].index == row.index);
    match (own, set) {
        (Some(i), Some(set)) => all[i].set = set,
        (None, Some(set)) => all.push(Alternate { shape: row.name.clone().into_bytes(), set, index: row.index }),
        (_, None) => {
            if let Some(i) = row.entry {
                all.remove(i);
            }
        }
    }
}

impl ModelView {
    /// `path` and `info` are the subrecords of the model (MODL and MODT); the textures are in the third (MODS).
    pub fn new(path: S4, info: S4, label: &'static str) -> ModelView {
        let alternates = [info[0], info[1], info[2], b'S'];
        // The ground would hide the lower half of what is modelled round its centre.
        let mut picture = Picture::default();
        picture.ground = false;
        ModelView { path, info, alternates, label, picture, seen: String::new(), row: 0 }
    }

    /// `false` when it was closed. `screen` is none if there is nothing to draw with.
    pub fn show(&mut self, ctx: &egui::Context, s: &mut Session, form: &mut Form, view: &mut FormView, draw: Result<(&mut Renderer, &mut Screen), &str>) -> bool {
        let id = egui::Id::new(("model data", form.form.0));
        let (mut open, mut done) = (true, crate::dock::escape(ctx, id));
        crate::dock::window(ctx, format!("{}: {} — {}", tl("Model Data"), tl(self.label), s.describe(form.form)))
            .id(id)
            .default_size([860.0, 520.0])
            .open(&mut open)
            .show(ctx, |ui| {
                // The whole space is taken at once: a window shrinks to what its content uses.
                let (rect, _) = ui.allocate_exact_size(ui.available_size().max(egui::vec2(560.0, 320.0)), Sense::hover());
                let (left, right) = rect.split_left_right_at_fraction(0.45);
                let part = |r: egui::Rect| egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min));
                match draw {
                    Ok((r, screen)) => {
                        ui.allocate_new_ui(part(left.with_max_x(left.right() - 8.0)), |ui| done |= self.data(ui, s, form, view, Some(&mut *r)));
                        // After the edits: the picture shows them at once.
                        let m = s.form_model(form, self.path, &self.alternates);
                        ui.allocate_new_ui(part(right), |ui| self.picture.show(ui, r, screen, m.as_slice()));
                    }
                    Err(e) => {
                        ui.allocate_new_ui(part(left.with_max_x(left.right() - 8.0)), |ui| done |= self.data(ui, s, form, view, None));
                        ui.allocate_new_ui(part(right), |ui| ui.label(e));
                    }
                }
            });
        open && !done
    }

    /// The left side; `true` when OK was pressed.
    fn data(&mut self, ui: &mut egui::Ui, s: &mut Session, form: &mut Form, view: &mut FormView, mut r: Option<&mut Renderer>) -> bool {
        ui.label(tl("Model File Name"));
        ui.horizontal(|ui| model_file(ui, s, form, view, self.path, self.info));
        let model = s.form_model(form, self.path, &self.alternates);
        let path = model.as_ref().map(|m| m.path.clone()).unwrap_or_default();
        if path != self.seen {
            self.seen = path;
            self.picture.refocus = true;
        }
        ui.separator();
        // Some models have no such subrecord (the clouds of a world).
        if form.path(&self.alternates).is_some() {
            self.textures(ui, s, form, view, model.as_ref(), r.as_deref_mut());
            ui.separator();
        }
        let done = look::buttons(ui, |ui| look::push(ui, "OK").clicked());
        ui.separator();
        self.picture.controls(ui);
        if let (Some(m), Some(r)) = (&model, r) {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| state(ui, r, m));
        }
        done
    }

    fn textures(&mut self, ui: &mut egui::Ui, s: &mut Session, form: &mut Form, view: &mut FormView, model: Option<&ModelRef>, r: Option<&mut Renderer>) {
        ui.label(tl("Alternate Textures"));
        let mut all = form.alternates(&self.alternates);
        // Until the model is read its shapes are not known, and no entry is called a lost one.
        let (rows, ready) = match (model, r) {
            (Some(m), Some(r)) => {
                let id = r.model(m);
                match r.state(id) {
                    ModelState::Ready { shapes, .. } => (rows(shapes, &all), true),
                    _ => (rows(&[], &all), false),
                }
            }
            _ => (rows(&[], &all), false),
        };
        let red = ui.visuals().error_fg_color;
        ui.push_id("shapes", |ui| {
            crate::look::short_list(ui, 20.0, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .sense(Sense::click())
                    .max_scroll_height(170.0)
                    .min_scrolled_height(120.0)
                    .auto_shrink([false, true])
                    .column(Column::initial(150.0).at_least(110.0).resizable(true).clip(true))
                    .column(Column::initial(60.0).at_least(50.0).resizable(true).clip(true))
                    .column(Column::remainder().clip(true))
                    .header(20.0, |mut h| {
                        for t in ["3D Name", "3D Index", "New Texture"] {
                            h.col(|ui| {
                                ui.strong(tl(t));
                            });
                        }
                    })
                    .body(|b| {
                        b.rows(18.0, rows.len(), |mut line| {
                            let i = line.index();
                            let row = &rows[i];
                            line.set_selected(self.row == i);
                            let set = row.entry.map(|e| s.describe(all[e].set)).unwrap_or_default();
                            for t in [row.name.clone(), row.index.to_string(), set] {
                                line.col(|ui| {
                                    let lost = ready && !row.known;
                                    let t = if lost { RichText::new(t).color(red) } else { RichText::new(t) };
                                    let l = ui.add(egui::Label::new(t).selectable(false).truncate());
                                    if lost {
                                        l.on_hover_text(tl("The model has no such shape"));
                                    }
                                });
                            }
                            if line.response().clicked() {
                                self.row = i;
                            }
                        });
                    })
            });
        });
        let Some(row) = rows.get(self.row) else { return };
        ui.horizontal(|ui| {
            ui.label(tl("New Texture"));
            let cur = row.entry.map(|e| all[e].set);
            if let Some(set) = choose(ui, s, view, "alternate", &[Sig(*b"TXST")], cur) {
                put(&mut all, row, set);
                view.note(form.set_alternates(&self.alternates, &all));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, set: u32, index: i32) -> Alternate {
        Alternate { shape: name.into(), set: GlobalId(set), index }
    }

    #[test]
    fn shapes_and_entries() {
        let shapes = ["Blade".to_string(), "Grip".into(), "Blade".into()];
        let mut all = vec![entry("Blade", 1, 0), entry("Guard", 2, 5)];
        let r = rows(&shapes, &all);
        // The third shape takes the first entry by its name; the entry of no shape is last.
        assert_eq!(r.iter().map(|r| (r.entry, r.known)).collect::<Vec<_>>(), [(Some(0), true), (None, true), (Some(0), true), (Some(1), false)]);
        // The shape that shares an entry gets one of its own.
        put(&mut all, &r[2], Some(GlobalId(3)));
        assert_eq!(all[2], entry("Blade", 3, 2));
        assert_eq!(rows(&shapes, &all)[2].entry, Some(2));
        put(&mut all, &r[0], Some(GlobalId(4)));
        assert_eq!((all.len(), all[0].set), (3, GlobalId(4)));
        put(&mut all, &r[3], None);
        assert_eq!(all, [entry("Blade", 4, 0), entry("Blade", 3, 2)]);
        put(&mut all, &r[1], None);
        assert_eq!(all.len(), 2);
    }
}
