//! The window of a report: a table with a filter, the form of a row on a double click, the whole of it as a text file
//! (docs/ck/reports.md).

use std::path::PathBuf;

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use openck_plugins::GlobalId;
use openck_session::{Report, ReportTable};

use crate::i18n::tl;
use crate::{dock, look};

pub enum ReportAct {
    Open(GlobalId),
    /// Show it in the Render Window.
    View(GlobalId),
    Again,
    Saved(PathBuf),
    Failed(String),
}

pub struct ReportWin {
    pub what: Report,
    pub open: bool,
    title: &'static str,
    table: ReportTable,
    filter: String,
    /// The numbers of the rows that suit the filter, in the order of the chosen column.
    shown: Vec<usize>,
    /// The column and whether it goes down.
    sort: Option<(usize, bool)>,
    built_at: u64,
}

/// By number if both are numbers.
fn order(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(a), Ok(b)) => a.total_cmp(&b),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

impl ReportWin {
    pub fn new(what: Report, title: &'static str, table: ReportTable, generation: u64) -> ReportWin {
        let mut w = ReportWin { what, open: true, title, table, filter: String::new(), shown: Vec::new(), sort: None, built_at: generation };
        w.sift();
        w
    }

    /// The same report made again.
    pub fn refill(&mut self, table: ReportTable, generation: u64) {
        (self.table, self.built_at) = (table, generation);
        self.sift();
    }

    fn sift(&mut self) {
        let want = self.filter.trim().to_lowercase();
        let rows = &self.table.rows;
        self.shown = (0..rows.len()).filter(|i| want.is_empty() || rows[*i].cells.iter().any(|c| c.to_lowercase().contains(&want))).collect();
        if let Some((c, down)) = self.sort {
            self.shown.sort_by(|a, b| {
                let o = order(&rows[*a].cells[c], &rows[*b].cells[c]);
                if down { o.reverse() } else { o }
            });
        }
    }

    fn save(&self) -> Option<ReportAct> {
        // The CK's audit is a file with commas, the rest have tabs.
        let comma = self.what == Report::NavAudit;
        let name = format!("{}.{}", self.title.trim_end_matches('…').replace('/', " "), if comma { "csv" } else { "txt" });
        let path = rfd::FileDialog::new().set_title(tl(self.title)).set_file_name(name).save_file()?;
        Some(match std::fs::write(&path, self.table.text(comma)) {
            Ok(()) => ReportAct::Saved(path),
            Err(e) => ReportAct::Failed(e.to_string()),
        })
    }

    pub fn show(&mut self, ctx: &egui::Context, generation: u64) -> Option<ReportAct> {
        let mut act = None;
        let mut open = self.open;
        dock::window(ctx, tl(self.title))
            .id(egui::Id::new("report"))
            .open(&mut open)
            .default_size([860.0, 500.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tl("Filter")).desired_width(220.0)).changed() {
                        self.sift();
                    }
                    if ui.button(tl("Check again")).clicked() {
                        act = Some(ReportAct::Again);
                    }
                    if ui.button(tl("Save as Text…")).clicked() {
                        act = self.save();
                    }
                    ui.label(format!("{} / {}", self.shown.len(), self.table.rows.len()));
                    if self.built_at != generation {
                        ui.label(RichText::new(tl("The data changed after the check")).weak());
                    }
                });
                if self.table.rows.is_empty() {
                    ui.label(tl("Nothing found"));
                    return;
                }
                let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                look::list(ui, row_h);
                let n = self.table.columns.len();
                let wide = (ui.available_width() / n as f32).max(70.0);
                let mut sort = None;
                // More columns than there is room for go by.
                let many = n > 12;
                egui::ScrollArea::new([many, false]).id_salt(("report wide", self.title)).auto_shrink(false).show(ui, |ui| {
                    let mut t = TableBuilder::new(ui)
                        .id_salt(("report", self.title))
                        .striped(true)
                        .auto_shrink(false)
                        .resizable(true)
                        .sense(egui::Sense::click())
                        .max_scroll_height(f32::INFINITY);
                    for i in 0..n {
                        let c = if i + 1 == n && !many { Column::remainder() } else { Column::initial(wide) };
                        t = t.column(c.at_least(40.0).clip(true));
                    }
                    t.header(row_h, |mut h| {
                        for (i, c) in self.table.columns.iter().enumerate() {
                            h.col(|ui| {
                                let mark = match self.sort {
                                    Some((s, down)) if s == i => if down { " ▼" } else { " ▲" },
                                    _ => "",
                                };
                                let text = RichText::new(format!("{}{mark}", tl(c))).strong();
                                if ui.add(egui::Label::new(text).sense(egui::Sense::click()).selectable(false)).clicked() {
                                    sort = Some(i);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(row_h, self.shown.len(), |mut row| {
                            let r = &self.table.rows[self.shown[row.index()]];
                            for c in &r.cells {
                                row.col(|ui| {
                                    ui.add(egui::Label::new(c).selectable(false)).on_hover_text(c);
                                });
                            }
                            let Some(g) = r.form else { return };
                            let resp = row.response();
                            if resp.double_clicked() {
                                act = Some(ReportAct::Open(g));
                            }
                            resp.context_menu(|ui| {
                                for (label, a) in [("Edit…", ReportAct::Open(g)), ("Show in the Render Window", ReportAct::View(g))] {
                                    if ui.button(tl(label)).clicked() {
                                        act = Some(a);
                                        ui.close_menu();
                                    }
                                }
                            });
                        });
                    });
                });
                if let Some(i) = sort {
                    self.sort = Some((i, self.sort.is_some_and(|(s, down)| s == i && !down)));
                    self.sift();
                }
            });
        self.open = open;
        act
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::ReportRow;

    #[test]
    fn sorting_and_filter() {
        let rows = ["10", "9", "x"].map(|c| ReportRow { form: None, cells: vec![c.into()] }).to_vec();
        let mut w = ReportWin::new(Report::Locks, "", ReportTable { columns: &["A"], rows }, 0);
        w.sort = Some((0, false));
        w.sift();
        assert_eq!(w.shown, [1, 0, 2]);
        w.filter = "X".into();
        w.sift();
        assert_eq!(w.shown, [2]);
    }
}
