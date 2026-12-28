//! Archive Browser (File → Create Archive): the CK's dialog over `openck_ops::assets::pack`
//! (docs/ck/archive-browser.md).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, RichText};
use openck_session::{Needed, Session, pack};

use crate::dock;
use crate::look;
use crate::i18n::tl;
use crate::tools::WARN;

type Packed = Result<Vec<pack::Written>, String>;

/// What the app does after the window: show a message, or read the new archives.
pub enum ArchiveAsk {
    Message(String),
    Done(Vec<pack::Written>),
}

pub struct ArchiveWin {
    pub open: bool,
    /// Paths inside Data, lowercase.
    files: BTreeSet<String>,
    selected: BTreeSet<String>,
    anchor: usize,
    /// Loose files named by the plugin that replace someone else's archived ones.
    foreign: Vec<String>,
    /// Archives that exist already: replaced only after a second yes.
    replace: Option<(pack::Plan, PathBuf, Vec<String>)>,
    busy: Option<Receiver<Packed>>,
}

/// The path inside Data of a file on disk; the CK takes nothing from other places.
fn inside(data: &Path, file: &Path) -> Option<String> {
    let (d, f) = (data.to_string_lossy().to_lowercase(), file.to_string_lossy().to_lowercase());
    let f = f.replace('/', "\\");
    let d = format!("{}\\", d.replace('/', "\\").trim_end_matches('\\'));
    f.strip_prefix(&d).map(str::to_string)
}

fn why(s: pack::Skip) -> &'static str {
    match s {
        pack::Skip::Root => tl("lies in the root of Data"),
        pack::Skip::Source => tl("a source file, the game does not need it"),
        pack::Skip::LooseOnly => tl("the game does not read this folder from archives"),
        pack::Skip::NonAscii => tl("the name has non-Latin letters"),
    }
}

impl ArchiveWin {
    pub fn new(needed: Needed) -> ArchiveWin {
        let files = needed.files.into_iter().filter(|f| pack::accepts(f).is_ok()).collect();
        ArchiveWin { open: true, files, selected: BTreeSet::new(), anchor: 0, foreign: needed.foreign, replace: None, busy: None }
    }

    /// Files are being packed: the window must stay until the answer comes.
    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }

    /// Add files; the refused ones come back as lines of a message.
    fn add(&mut self, s: &Session, files: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut bad = Vec::new();
        for f in files {
            match pack::accepts(&f) {
                Err(e) => bad.push(format!("{f}: {}", why(e))),
                Ok(()) if s.fs.loose_path(&f).is_none() => bad.push(format!("{f}: {}", tl("no such file in Data"))),
                Ok(()) => {
                    self.files.insert(f);
                }
            }
        }
        bad
    }

    fn add_disk(&mut self, s: &Session, paths: Vec<PathBuf>) -> Vec<String> {
        let mut bad = Vec::new();
        let mut good = Vec::new();
        for p in paths {
            match inside(&s.game.join("Data"), &p) {
                Some(f) => good.push(f),
                None => bad.push(format!("{}: {}", p.display(), tl("not in Data"))),
            }
        }
        bad.extend(self.add(s, good));
        bad
    }

    fn click(&mut self, i: usize, names: &[String], m: egui::Modifiers) {
        if m.shift {
            let (a, b) = (self.anchor.min(i), self.anchor.max(i));
            self.selected = names[a..=b.min(names.len() - 1)].iter().cloned().collect();
            return;
        }
        self.anchor = i;
        if !m.command {
            self.selected.clear();
        }
        if !self.selected.remove(&names[i]) {
            self.selected.insert(names[i].clone());
        }
    }

    fn start(&mut self, ctx: &egui::Context, plan: pack::Plan, dir: PathBuf) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(pack::write(&plan, &dir, true).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.busy = Some(rx);
    }

    /// Ask for the name and pack, or first ask about the archives that would be replaced.
    fn pack(&mut self, ctx: &egui::Context, s: &Session) -> Option<ArchiveAsk> {
        let stem = s.active_name().rsplit_once('.').map_or(s.active_name(), |(a, _)| a);
        let path = rfd::FileDialog::new()
            .set_title(tl("Save archive as"))
            .set_directory(s.game.join("Data"))
            .set_file_name(format!("{stem}.bsa"))
            .add_filter("BSA", &["bsa"])
            .save_file()?;
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return None };
        match pack::plan_files(&s.fs, &name.to_string_lossy(), self.files.iter().map(String::as_str)) {
            Err(e) => Some(ArchiveAsk::Message(e.to_string())),
            Ok(plan) => {
                let old: Vec<String> = plan.archives.keys().filter(|n| dir.join(n).exists()).cloned().collect();
                if old.is_empty() {
                    self.start(ctx, plan, dir.to_path_buf());
                } else {
                    self.replace = Some((plan, dir.to_path_buf(), old));
                }
                None
            }
        }
    }

    fn buttons(&mut self, ui: &mut egui::Ui, s: &Session) -> Option<ArchiveAsk> {
        let mut bad = Vec::new();
        let size = [130.0, 0.0];
        let button = |ui: &mut egui::Ui, on: bool, t: &'static str| ui.add_enabled(on, egui::Button::new(tl(t)).min_size(size.into())).clicked();
        fn list() -> rfd::FileDialog {
            rfd::FileDialog::new().add_filter("Archive File List", &["achlist"])
        }
        if button(ui, true, "Add…")
            && let Some(p) = rfd::FileDialog::new().set_title(tl("Select Files to Add")).set_directory(s.game.join("Data")).pick_files()
        {
            bad = self.add_disk(s, p);
        }
        if button(ui, !self.selected.is_empty(), "Remove") {
            for f in std::mem::take(&mut self.selected) {
                self.files.remove(&f);
            }
        }
        if button(ui, !self.files.is_empty(), "Export List…")
            && let Some(p) = list().set_title(tl("Save Archive File List As")).save_file()
            && let Err(e) = pack::write_list(&p, self.files.iter().map(String::as_str))
        {
            return Some(ArchiveAsk::Message(e.to_string()));
        }
        if button(ui, true, "Import List…")
            && let Some(p) = list().set_title(tl("Import Archive File List")).pick_file()
        {
            match pack::read_list(&p) {
                Err(e) => return Some(ArchiveAsk::Message(e.to_string())),
                Ok((files, skipped)) => {
                    // As in the CK, the list replaces what was there.
                    self.files.clear();
                    self.selected.clear();
                    bad = self.add(s, files);
                    if skipped > 0 {
                        bad.push(format!("{}: {skipped}", tl("Entries that are not paths in Data")));
                    }
                }
            }
        }
        (!bad.is_empty()).then(|| ArchiveAsk::Message(format!("{}\n\n{}", tl("These files were not added:"), bad.join("\n"))))
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session) -> Option<ArchiveAsk> {
        let mut ask = None;
        if let Some(rx) = &self.busy {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                got => {
                    self.busy = None;
                    match got {
                        Ok(Ok(w)) => {
                            self.open = false;
                            return Some(ArchiveAsk::Done(w));
                        }
                        Ok(Err(e)) => ask = Some(ArchiveAsk::Message(e)),
                        Err(_) => ask = Some(ArchiveAsk::Message(tl("Packing stopped").into())),
                    }
                }
            }
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.busy.is_none() {
            let bad = self.add_disk(s, dropped);
            if !bad.is_empty() {
                ask = Some(ArchiveAsk::Message(format!("{}\n\n{}", tl("These files were not added:"), bad.join("\n"))));
            }
        }
        let mut open = self.open;
        dock::window(ctx, format!("{}: {}", tl("Archive Browser"), s.active_name()))
            .id(egui::Id::new("archive"))
            .open(&mut open)
            .default_size([620.0, 480.0])
            .resizable(true)
            .show(ctx, |ui| {
                let idle = self.busy.is_none() && self.replace.is_none();
                ui.horizontal(|ui| {
                    ui.label(tl("Archive platform"));
                    // The other platforms need Bethesda's console tools.
                    egui::ComboBox::from_id_salt("platform").selected_text("Windows").show_ui(ui, |ui| {
                        let _ = ui.selectable_label(true, "Windows");
                    });
                    ui.label(RichText::new(format!("{}: {}", tl("Files"), self.files.len())).weak());
                });
                egui::TopBottomPanel::bottom("archive_bottom").show_separator_line(false).show_inside(ui, |ui| {
                    if !self.foreign.is_empty() {
                        let text = format!("{}: {}", tl("Named by the plugin, but replace files of other archives; not added"), self.foreign.len());
                        ui.colored_label(WARN, text).on_hover_text(self.foreign.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
                    }
                    if self.files.is_empty() && self.busy.is_none() {
                        ui.label(RichText::new(tl("An archive might not be necessary. Files can be added by hand")).weak());
                    }
                    if let Some((_, _, old)) = &self.replace {
                        ui.colored_label(WARN, format!("{}: {}", tl("These archives exist and will be replaced"), old.join(", ")));
                    }
                    ui.horizontal(|ui| {
                        if self.busy.is_some() {
                            ui.spinner();
                            ui.label(tl("Packing…"));
                        } else if self.replace.is_some() {
                            let yes = look::push(ui, "Replace").clicked();
                            let no = look::push(ui, "Cancel").clicked();
                            if (yes || no)
                                && let Some((plan, dir, _)) = self.replace.take()
                                && yes
                            {
                                self.start(ctx, plan, dir);
                            }
                        } else {
                            if look::push_if(ui, !self.files.is_empty(), "Pack files").clicked() {
                                ask = self.pack(ctx, s);
                            }
                            if look::push(ui, "Cancel").clicked() {
                                self.open = false;
                            }
                        }
                    });
                });
                egui::SidePanel::right("archive_side").resizable(false).show_separator_line(false).show_inside(ui, |ui| {
                    ui.add_enabled_ui(idle, |ui| {
                        if let Some(a) = self.buttons(ui, s) {
                            ask = Some(a);
                        }
                    });
                });
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let names: Vec<String> = self.files.iter().cloned().collect();
                    let h = ui.text_style_height(&egui::TextStyle::Body);
                    let mut clicked = None;
                    look::list(ui, 0.0);
                    egui::ScrollArea::both().auto_shrink(false).show_rows(ui, h, names.len(), |ui, rows| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        for i in rows {
                            if ui.selectable_label(self.selected.contains(&names[i]), &names[i]).clicked() {
                                clicked = Some(i);
                            }
                        }
                    });
                    if let Some(i) = clicked.filter(|_| idle) {
                        self.click(i, &names, ui.input(|i| i.modifiers));
                    }
                });
            });
        // While packing, the title's cross does nothing: the answer would be lost.
        if !open && self.busy.is_none() {
            self.open = false;
        }
        ask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_data() {
        let d = Path::new("D:/Game/Data");
        assert_eq!(inside(d, Path::new("d:\\game\\data\\Meshes\\A.nif")).as_deref(), Some("meshes\\a.nif"));
        assert_eq!(inside(d, Path::new("D:\\Game\\Data2\\Meshes\\A.nif")), None);
    }

    #[test]
    fn selection() {
        let mut w = ArchiveWin::new(Needed { files: ["meshes\\a.nif", "meshes\\b.nif", "meshes\\c.nif", "my.esp"].map(String::from).to_vec(), foreign: Vec::new() });
        let names: Vec<String> = w.files.iter().cloned().collect();
        assert_eq!(names.len(), 3, "a plugin does not go into an archive");
        w.click(0, &names, egui::Modifiers::NONE);
        w.click(2, &names, egui::Modifiers::SHIFT);
        assert_eq!(w.selected.len(), 3);
        w.click(1, &names, egui::Modifiers::COMMAND);
        assert_eq!(w.selected.len(), 2);
        w.click(1, &names, egui::Modifiers::NONE);
        assert_eq!(w.selected.iter().collect::<Vec<_>>(), ["meshes\\b.nif"]);
    }
}
