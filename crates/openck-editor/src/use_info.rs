//! The Use Report, as in the CK (Use Info in the Object Window menu): the forms that use a form, each with its own
//! Use Count, and the cells it is placed in (docs/ck/object-window.md, «Use Report»).

use std::collections::BTreeMap;

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use openck_plugins::GlobalId;
use openck_session::{CellPlace, Session, Use, is_placed};

use crate::dock;
use crate::cells::DEFAULT_CELL_NAME;
use crate::i18n::tl;

/// What a double click asks for.
pub enum Pick {
    Form(GlobalId),
    /// To be shown in Cell View.
    Cell(GlobalId),
}

struct User {
    use_: Use,
    edid: String,
    /// The user's own Count: how many times it is placed (the CK's Use Count).
    count: u32,
}

struct CellRow {
    /// `None` if the group did not say.
    cell: Option<GlobalId>,
    place: CellPlace,
    count: usize,
}

pub struct UseInfo {
    pub target: GlobalId,
    pub open: bool,
    /// Forms that use it (not placed references).
    users: Vec<User>,
    /// Cells with its placed references.
    cells: Vec<CellRow>,
}

impl UseInfo {
    pub fn new(s: &Session, target: GlobalId) -> UseInfo {
        let mut w = UseInfo { target, open: true, users: Vec::new(), cells: Vec::new() };
        w.refresh(s);
        w
    }

    /// Read the uses again (after an edit).
    pub fn refresh(&mut self, s: &Session) {
        let all = s.uses(self.target);
        let mut cells: BTreeMap<Option<GlobalId>, usize> = BTreeMap::new();
        for u in all.iter().filter(|u| is_placed(u.sig)) {
            *cells.entry(u.cell).or_default() += 1;
        }
        self.cells = cells
            .into_iter()
            .map(|(cell, count)| CellRow { cell, place: cell.and_then(|c| s.cell_place(c)).unwrap_or_default(), count })
            .collect();
        self.users = all
            .into_iter()
            .filter(|u| !is_placed(u.sig))
            .map(|u| User {
                edid: s.editor_id(u.form),
                count: s.use_count(u.form).map_or(0, |c| c.count),
                use_: u,
            })
            .collect();
    }

    /// Draw the window; a double click returns the form or the cell to open.
    pub fn show(&mut self, ctx: &egui::Context, s: &Session) -> Option<Pick> {
        let mut pick = None;
        let id = egui::Id::new(("use_info", self.target.0));
        let mut open = self.open && !dock::escape(ctx, id);
        dock::window(ctx, format!("{}: {}", tl("Use Report"), s.describe(self.target)))
            .id(id)
            .open(&mut open)
            .default_size([560.0, 460.0])
            .resizable(true)
            .show(ctx, |ui| {
                let half = (ui.available_height() / 2.0 - 30.0).max(80.0);
                ui.label(RichText::new(tl("Used by these objects:")).strong());
                ui.push_id("users", |ui| {
crate::look::short_list(ui, 20.0, |ui| {
                    TableBuilder::new(ui)
                        .id_salt("users")
                        .striped(true)
                        .resizable(true)
                        .sense(egui::Sense::click())
                        .max_scroll_height(half)
                        .min_scrolled_height(half)
                        .column(Column::initial(48.0).at_least(40.0))
                        .column(Column::initial(360.0).at_least(80.0).clip(true))
                        .column(Column::remainder().at_least(60.0))
                        .header(20.0, |mut h| {
                            h.col(|ui| _ = ui.strong(tl("Type")));
                            h.col(|ui| _ = ui.strong(tl("Editor ID")));
                            h.col(|ui| _ = ui.strong(tl("Use Count")));
                        })
                        .body(|body| {
                            body.rows(18.0, self.users.len(), |mut tr| {
                                let u = &self.users[tr.index()];
                                tr.col(|ui| _ = ui.add(egui::Label::new(u.use_.sig.to_string()).selectable(false)));
                                tr.col(|ui| _ = ui.add(egui::Label::new(u.edid.as_str()).selectable(false).truncate()));
                                tr.col(|ui| _ = ui.add(egui::Label::new(u.count.to_string()).selectable(false)));
                                if tr.response().double_clicked() {
                                    pick = Some(Pick::Form(u.use_.form));
                                }
                            });
                        })
                });
                });
                ui.separator();
                ui.label(RichText::new(tl("Used in these Cells:")).strong());
                crate::look::short_list(ui, 20.0, |ui| {
                    TableBuilder::new(ui)
                        .id_salt("cells")
                        .striped(true)
                        .resizable(true)
                        .sense(egui::Sense::click())
                        .column(Column::initial(130.0).at_least(60.0).clip(true))
                        .column(Column::initial(220.0).at_least(80.0).clip(true))
                        .column(Column::initial(80.0).at_least(50.0))
                        .column(Column::remainder().at_least(50.0))
                        .header(20.0, |mut h| {
                            h.col(|ui| _ = ui.strong(tl("World Editor ID")));
                            h.col(|ui| _ = ui.strong(tl("Cell Editor ID")));
                            h.col(|ui| _ = ui.strong(tl("Cell Grid")));
                            h.col(|ui| _ = ui.strong(tl("Use Count")));
                        })
                        .body(|body| {
                            body.rows(18.0, self.cells.len(), |mut tr| {
                                let c = &self.cells[tr.index()];
                                let name = match (c.cell, c.place.edid.as_str()) {
                                    (None, _) => "?",
                                    (Some(_), "") => DEFAULT_CELL_NAME,
                                    (Some(_), n) => n,
                                };
                                let grid = c.place.grid.map_or_else(String::new, |(x, y)| format!("{x}, {y}"));
                                tr.col(|ui| _ = ui.add(egui::Label::new(c.place.world_edid.as_str()).selectable(false).truncate()));
                                tr.col(|ui| _ = ui.add(egui::Label::new(name).selectable(false).truncate()));
                                tr.col(|ui| _ = ui.add(egui::Label::new(grid).selectable(false)));
                                tr.col(|ui| _ = ui.add(egui::Label::new(c.count.to_string()).selectable(false)));
                                if let Some(cell) = c.cell
                                    && tr.response().double_clicked()
                                {
                                    pick = Some(Pick::Cell(cell));
                                }
                            });
                        })
                });
            });
        self.open &= open;
        pick
    }
}
