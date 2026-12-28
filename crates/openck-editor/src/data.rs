//! The Data dialog (CK File → Data…): which plugins to load and which one is active.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use openck_session::{Active, Available, OpenOptions, Session};

use crate::dock;
use crate::look;
use crate::i18n::tl;

pub struct DataDialog {
    pub game: PathBuf,
    list: Result<Vec<Available>, String>,
    checked: Vec<bool>,
    selected: Option<usize>,
    /// An existing plugin made active.
    active: Option<usize>,
    /// The name of a new active plugin (used when `active` is `None`).
    new_name: String,
    error: Option<String>,
    /// The author and the summary of the active plugin while they are typed.
    info: Option<(String, String)>,
    /// The size of the main window the dialog was put in the middle of, and the frames left to do it.
    screen: Option<egui::Rect>,
    settle: u8,
}

pub enum DataResult {
    Keep,
    Cancel,
    Open(OpenOptions),
}

impl DataDialog {
    pub fn new(game: &Path, checked: &[String], active: &str) -> DataDialog {
        let mut d = DataDialog {
            game: game.to_path_buf(),
            list: Ok(Vec::new()),
            checked: Vec::new(),
            selected: None,
            active: None,
            new_name: String::new(),
            error: None,
            info: None,
            screen: None,
            settle: 0,
        };
        d.reload(checked, active);
        d
    }

    fn reload(&mut self, checked: &[String], active: &str) {
        self.list = if self.game.join("Data").is_dir() {
            openck_session::available(&self.game).map_err(|e| e.to_string())
        } else {
            Err(tl("Select the game folder (with SkyrimSE.exe)").to_string())
        };
        let list = self.list.as_deref().unwrap_or(&[]);
        let is = |n: &str, set: &[String]| set.iter().any(|x| x.eq_ignore_ascii_case(n));
        self.checked = list.iter().map(|a| is(&a.name, checked)).collect();
        self.active = list.iter().position(|a| a.name.eq_ignore_ascii_case(active));
        if self.active.is_none() && !active.is_empty() {
            self.new_name = active.to_string();
        }
        self.selected = self.active;
    }

    fn result(&mut self) -> DataResult {
        let list = self.list.as_deref().unwrap_or(&[]);
        let plugins: Vec<String> =
            list.iter().zip(&self.checked).filter(|(_, c)| **c).map(|(a, _)| a.name.clone()).collect();
        if plugins.is_empty() {
            self.error = Some(tl("Pick at least one plugin").to_string());
            return DataResult::Keep;
        }
        let active = match self.active {
            Some(i) => Some(Active::Existing(list[i].name.clone())),
            None => {
                let mut n = self.new_name.trim().to_string();
                if n.is_empty() {
                    None
                } else {
                    let lower = n.to_ascii_lowercase();
                    if ![".esp", ".esm", ".esl"].iter().any(|e| lower.ends_with(e)) {
                        n.push_str(".esp");
                    }
                    Some(Active::New(n))
                }
            }
        };
        let Some(active) = active else {
            // ⚠ The CK opens a set without an active file read-only; here an edit needs somewhere to go.
            self.error = Some(format!("{}: {}", tl("Active File"), tl("no active file")));
            return DataResult::Keep;
        };
        DataResult::Open(OpenOptions { game: self.game.clone(), plugins, active })
    }

    /// `s` is the open set: the author and the summary of its active plugin can be changed here.
    pub fn show(&mut self, ctx: &egui::Context, mut s: Option<&mut Session>) -> DataResult {
        let mut out = DataResult::Keep;
        let mut open = true;
        // In the middle at first and after the main window has changed its size; between that it can be moved.
        let screen = ctx.screen_rect();
        if self.screen != Some(screen) {
            self.screen = Some(screen);
            self.settle = 3;
        }
        let mut window = dock::window(ctx, tl("Data")).pivot(egui::Align2::CENTER_CENTER).default_pos(screen.center());
        if self.settle > 0 {
            // Its size is known only after it has been drawn.
            self.settle -= 1;
            window = window.current_pos(screen.center());
            ctx.request_repaint();
        }
        window
            .id(egui::Id::new("data"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size([780.0, 540.0])
            .show(ctx, |ui| {
                egui::TopBottomPanel::top("data_game").show_inside(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tl("Game folder"));
                        ui.label(RichText::new(self.game.display().to_string()).strong());
                        if ui.button(tl("Browse…")).clicked()
                            && let Some(dir) = rfd::FileDialog::new()
                                .set_title(tl("Select the game folder (with SkyrimSE.exe)"))
                                .pick_folder()
                        {
                            self.game = dir;
                            self.reload(&[], "");
                        }
                    });
                    if let Err(e) = &self.list {
                        ui.colored_label(Color32::RED, e);
                    }
                });
                egui::TopBottomPanel::bottom("data_buttons").show_inside(ui, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let sel = self.selected.filter(|_| self.list.is_ok());
                        if look::push_if(ui, sel.is_some(), "Set as Active File").clicked() {
                            self.active = sel;
                            if let Some(i) = sel {
                                self.checked[i] = true;
                            }
                            self.new_name.clear();
                        }
                        ui.label(tl("New plugin"));
                        if ui.text_edit_singleline(&mut self.new_name).changed() && !self.new_name.is_empty() {
                            self.active = None;
                        }
                    });
                    if let Some(e) = &self.error {
                        ui.colored_label(Color32::RED, e);
                    }
                    look::buttons(ui, |ui| {
                        if look::push(ui, "OK").clicked() {
                            out = self.result();
                        }
                        if look::push(ui, "Cancel").clicked() {
                            out = DataResult::Cancel;
                        }
                    });
                });
                egui::SidePanel::right("data_details").resizable(false).exact_width(260.0).show_inside(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.details(ui, s.take()));
                });
                egui::CentralPanel::default().show_inside(ui, |ui| self.table(ui));
            });
        if !open {
            out = DataResult::Cancel;
        }
        out
    }

    fn table(&mut self, ui: &mut egui::Ui) {
        let Ok(list) = &self.list else { return };
        look::list(ui, 20.0);
        TableBuilder::new(ui)
            .striped(true)
            .sense(egui::Sense::click())
            .column(Column::exact(24.0))
            .column(Column::remainder().at_least(200.0))
            .column(Column::exact(110.0))
            .header(20.0, |mut h| {
                h.col(|_| {});
                h.col(|ui| {
                    ui.strong(tl("Plugins"));
                });
                h.col(|ui| {
                    ui.strong(tl("Status"));
                });
            })
            .body(|body| {
                body.rows(20.0, list.len(), |mut row| {
                    let i = row.index();
                    let a = &list[i];
                    row.set_selected(self.selected == Some(i));
                    row.col(|ui| {
                        ui.checkbox(&mut self.checked[i], "");
                    });
                    row.col(|ui| {
                        let mut t = RichText::new(&a.name);
                        if self.active == Some(i) {
                            t = t.strong();
                        }
                        ui.add(egui::Label::new(t).selectable(false));
                    });
                    row.col(|ui| {
                        let s = if self.active == Some(i) {
                            tl("Active File")
                        } else if a.master {
                            tl("Master File")
                        } else {
                            ""
                        };
                        ui.add(egui::Label::new(s).selectable(false));
                    });
                    let r = row.response();
                    if r.clicked() {
                        self.selected = Some(i);
                    }
                    if r.double_clicked() {
                        self.checked[i] = !self.checked[i];
                    }
                });
            });
    }

    fn details(&mut self, ui: &mut egui::Ui, s: Option<&mut Session>) {
        let Some(a) = self.selected.and_then(|i| self.list.as_ref().ok()?.get(i)) else {
            ui.label(RichText::new(tl("Click a plugin to see its details")).weak());
            return;
        };
        let own = s.filter(|s| s.active_name().eq_ignore_ascii_case(&a.name));
        ui.strong(&a.name);
        if a.light {
            ui.label(tl("Light"));
        }
        ui.add_space(6.0);
        if let Some(s) = own {
            let now = s.plugin_info();
            let (author, summary) = self.info.get_or_insert_with(|| (now.0.clone(), now.1.clone()));
            ui.label(format!("{}:", tl("Created by")));
            let one = ui.add_enabled(now.2, egui::TextEdit::singleline(author).desired_width(f32::INFINITY));
            ui.label(format!("{}:", tl("Summary")));
            let two = ui.add_enabled(now.2, egui::TextEdit::multiline(summary).desired_rows(4).desired_width(f32::INFINITY));
            // As in the CK, on leaving the field.
            if one.lost_focus() || two.lost_focus() {
                self.error = s.set_plugin_info(author, summary).err().map(|e| e.to_string());
            }
            if !one.has_focus() && !two.has_focus() {
                self.info = None;
            }
        } else {
            ui.label(format!("{}: {}", tl("Created by"), a.author));
            ui.label(format!("{}:", tl("Summary")));
            ui.label(RichText::new(&a.description).weak());
        }
        ui.add_space(6.0);
        ui.label(format!("{}:", tl("Masters")));
        for m in &a.masters {
            ui.label(format!("  {m}"));
        }
    }
}
