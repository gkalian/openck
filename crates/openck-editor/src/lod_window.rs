//! World LOD (World → World LOD…, docs/ck/world-lod.md). The CK builds LOD itself; here an outside generator does
//! (ADR-0009), and the window has what goes with it: the worlds, their settings, the checks and the run.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, DragValue, RichText};
use openck_plugins::GlobalId;
use openck_session::lod::check::{Kind, Problem, Subject};
use openck_session::lod::files::LodSettings;
use openck_session::lod::state::Part;
use openck_session::lod::tools::{self, Outcome, Tool};
use openck_session::{LodWorld, Session};

use crate::dock;
use crate::look;
use crate::i18n::tl;
use crate::settings::LodPaths;
use crate::tools::WARN;

pub const TOOLS: [(Tool, &str, &str); 4] = [
    (Tool::AnvilLod, "AnvilLOD", "Objects, trees, grass; runs by itself"),
    (Tool::XLodGen, "xLODGen", "Landscape, objects, trees; opens its own window"),
    (Tool::TexGen, "TexGen", "Textures for DynDOLOD; opens its own window"),
    (Tool::DynDolod, "DynDOLOD", "Objects, trees, dynamic LOD; opens its own window"),
];
/// Lines of the log that are kept.
const LINES: usize = 2000;

enum Say {
    Line(String),
    End(Result<Outcome, String>),
}

struct Run {
    tool: Tool,
    exe: PathBuf,
    output: PathBuf,
    rx: Receiver<Say>,
    stop: Arc<AtomicBool>,
}

pub enum LodAsk {
    Open(GlobalId),
    /// The paths have changed.
    Keep(LodPaths),
}

pub struct LodWin {
    pub open: bool,
    read: Option<u64>,
    worlds: Vec<LodWorld>,
    /// The worlds to build; none for all.
    chosen: Vec<bool>,
    current: usize,
    settings: Option<LodSettings>,
    paths: LodPaths,
    run: Option<Run>,
    log: Vec<String>,
    /// What the last check, comparison or run says.
    note: Option<(String, bool)>,
    problems: Vec<Problem>,
}

fn why(k: &Kind) -> String {
    match k {
        Kind::NoLodModels => tl("Has Distant LOD is on, but there are no distant models").into(),
        Kind::NoFlag => tl("There are distant models, but Has Distant LOD is off").into(),
        Kind::MissingModel { level, path } => format!("{} {level}: {path}", tl("No model file, level")),
        Kind::NoSettings => tl("The world has LOD but no lodsettings file").into(),
        Kind::Unreadable(e) => format!("{}: {e}", tl("The file cannot be read")),
        Kind::OffGrid => tl("The block is not on the grid of the world").into(),
        Kind::NoTexture(t) => format!("{}: {t}", tl("No texture")),
        Kind::NoTreeFile(t) => format!("{}: {t}", tl("No tree file")),
        Kind::UnknownTreeType(n) => format!("{} {n}", tl("A tree type that is not in the list:")),
        Kind::GoneTrees(v) => format!("{}: {}", tl("Trees whose references are gone"), v.len()),
    }
}

impl LodWin {
    pub fn new(paths: LodPaths) -> LodWin {
        LodWin {
            open: true,
            read: None,
            worlds: Vec::new(),
            chosen: Vec::new(),
            current: 0,
            settings: None,
            paths,
            run: None,
            log: Vec::new(),
            note: None,
            problems: Vec::new(),
        }
    }

    pub fn busy(&self) -> bool {
        self.run.is_some()
    }

    fn reread(&mut self, s: &mut Session) {
        let names: Vec<String> = self.worlds.iter().zip(&self.chosen).filter(|(_, c)| **c).map(|(w, _)| w.edid.clone()).collect();
        let current = self.worlds.get(self.current).map_or_else(|| "Tamriel".to_string(), |w| w.edid.clone());
        self.worlds = s.lod_worlds();
        self.chosen = self.worlds.iter().map(|w| names.contains(&w.edid)).collect();
        self.pick(self.worlds.iter().position(|w| w.edid == current).unwrap_or(0));
    }

    fn pick(&mut self, i: usize) {
        self.current = i;
        self.settings = self.worlds.get(i).and_then(|w| w.settings.or(w.suggested));
    }

    fn start(&mut self, ctx: &egui::Context, s: &Session) -> Result<(), String> {
        let tool = TOOLS[self.paths.tool].0;
        let exe = tool.find(Path::new(&self.paths.exe[self.paths.tool])).ok_or_else(|| tl("The generator is not at this path").to_string())?;
        if self.paths.output.trim().is_empty() {
            return Err(tl("Choose the output folder").into());
        }
        let output = PathBuf::from(self.paths.output.trim());
        let plugins = s.lod_plugins(&std::env::temp_dir().join(format!("openck-lod-{}", std::process::id()))).map_err(|e| e.to_string())?;
        let worlds = self.worlds.iter().zip(&self.chosen).filter(|(_, c)| **c).map(|(w, _)| w.edid.clone()).collect();
        let job = tools::Job { game: s.game.clone(), output: output.clone(), plugins, worlds, extra: Vec::new() };
        tools::check_output(&job.game, &job.output).map_err(|e| e.to_string())?;
        let args = tools::args(tool, &job).map_err(|e| e.to_string())?;
        self.log = vec![tools::command_line(&exe, &args)];
        self.note = None;
        self.problems.clear();
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (ctx, cancel, path) = (ctx.clone(), stop.clone(), exe.clone());
        std::thread::spawn(move || {
            let r = tools::run(tool, &path, &job, &cancel, &mut |l| {
                let _ = tx.send(Say::Line(l.to_string()));
                ctx.request_repaint();
            });
            let _ = tx.send(Say::End(r.map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
        self.run = Some(Run { tool, exe, output, rx, stop });
        Ok(())
    }

    fn poll(&mut self, s: &mut Session) {
        let Some(run) = &self.run else { return };
        let end = loop {
            match run.rx.try_recv() {
                Ok(Say::Line(l)) => self.log.push(l),
                Ok(Say::End(r)) => break r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break Err(tl("The run was interrupted").to_string()),
            }
            let extra = self.log.len().saturating_sub(LINES);
            self.log.drain(..extra);
        };
        let Some(run) = self.run.take() else { return };
        // A tool with a window says how it went only in its log.
        let told = run.tool.log(&run.exe).and_then(|p| std::fs::read(p).ok()).map(|b| tools::log_result(run.tool, &String::from_utf8_lossy(&b)));
        let (text, bad) = match (end, told) {
            (Err(e), _) => (e, true),
            (Ok(Outcome::Cancelled), _) => (tl("Cancelled").to_string(), true),
            (Ok(Outcome::Incomplete), _) => (tl("Done, but some blocks were not written: see the log").to_string(), true),
            (Ok(Outcome::NotRun), _) => (tl("The generator did not start: see the log").to_string(), true),
            (Ok(Outcome::Failed(c)), _) => (format!("{} {}", tl("The generator failed, code"), c.map_or("—".into(), |c| c.to_string())), true),
            (Ok(Outcome::Done), Some(t)) if !t.complete || !t.errors.is_empty() => {
                self.log.extend(t.errors);
                (tl("The generator was closed, its log does not say it has finished without errors").to_string(), true)
            }
            (Ok(Outcome::Done), _) => match s.lod_remember(&run.output) {
                Ok(()) => (tl("Done").to_string(), false),
                Err(e) => (format!("{}. {e}", tl("Done")), true),
            },
        };
        self.note = Some((text, bad));
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &mut Session, generation: u64) -> Option<LodAsk> {
        if self.read != Some(generation) {
            self.read = Some(generation);
            self.reread(s);
        }
        self.poll(s);
        let before = self.paths.clone();
        let mut ask = None;
        let mut open = true;
        dock::window(ctx, tl("World LOD")).id(egui::Id::new("world_lod")).open(&mut open).default_size([920.0, 570.0]).show(ctx, |ui| {
            let whole = ui.available_rect_before_wrap();
            egui::SidePanel::left("lod_worlds").resizable(true).default_width(230.0).show_inside(ui, |ui| self.list(ui));
            egui::CentralPanel::default().show_inside(ui, |ui| {
                self.world(ui, s);
                ui.separator();
                self.generator(ui, s);
                ui.separator();
                self.report(ui, s, &mut ask);
            });
            // The panels do not tell the window how large they are.
            ui.expand_to_include_rect(whole);
        });
        // A run goes on without the window; it is stopped with its button.
        self.open = open || self.busy();
        if ask.is_none() && self.paths != before {
            ask = Some(LodAsk::Keep(self.paths.clone()));
        }
        ask
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(tl("Check the worlds to build; none for all")).weak());
        let mut pick = None;
        let high = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        look::list(ui, 0.0);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, high, self.worlds.len(), |ui, range| {
            for i in range {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.chosen[i], "");
                    let w = &self.worlds[i];
                    let name = RichText::new(&w.edid);
                    let name = if w.settings.is_none() { name.weak() } else { name };
                    if look::row(ui, i == self.current, name).clicked() {
                        pick = Some(i);
                    }
                });
            }
        });
        if let Some(i) = pick {
            self.pick(i);
        }
    }

    fn world(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(w) = self.worlds.get(self.current) else { return };
        ui.label(RichText::new(&w.edid).strong());
        let f = &w.files;
        ui.label(format!("{}: {}   {}: {}   {}: {}", tl("Landscape"), f.terrain.len(), tl("Objects"), f.objects.len(), tl("Trees"), f.trees.len()));
        let mut write = None;
        ui.horizontal(|ui| match &mut self.settings {
            Some(v) => {
                ui.label(tl("South-western cell"));
                ui.add(DragValue::new(&mut v.x));
                ui.add(DragValue::new(&mut v.y));
                ui.label(tl("Side"));
                ui.add(DragValue::new(&mut v.stride).range(16..=4096));
                ui.label(tl("Levels"));
                for l in [&mut v.min_level, &mut v.max_level] {
                    let id = ui.next_auto_id();
                    egui::ComboBox::from_id_salt(id).width(48.0).selected_text(l.to_string()).show_ui(ui, |ui| {
                        for n in [4, 8, 16, 32] {
                            ui.selectable_value(l, n, n.to_string());
                        }
                    });
                }
                let same = w.settings == Some(*v);
                let good = v.min_level <= v.max_level && v.stride % 4 == 0;
                if ui.add_enabled(!same && good, egui::Button::new(tl("Write lodsettings"))).clicked() {
                    write = Some((w.edid.clone(), *v));
                }
            }
            None => _ = ui.label(RichText::new(tl("The world has no bounds to make settings from")).weak()),
        });
        if w.settings.is_none() && w.suggested.is_some() {
            ui.label(RichText::new(tl("There is no lodsettings file: the numbers are a suggestion by the bounds of the world")).color(WARN));
        }
        if let Some((name, v)) = write {
            match s.lod_settings_save(&name, v) {
                Ok(p) => {
                    self.note = Some((format!("{}: {}", tl("Written"), p.display()), false));
                    self.reread(s);
                }
                Err(e) => self.note = Some((e.to_string(), true)),
            }
        }
    }

    fn generator(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let idle = self.run.is_none();
        ui.add_enabled_ui(idle, |ui| {
            egui::Grid::new("lod_paths").num_columns(3).show(ui, |ui| {
                ui.label(tl("Generator"));
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("lod_tool").selected_text(TOOLS[self.paths.tool].1).show_ui(ui, |ui| {
                        for (i, t) in TOOLS.iter().enumerate() {
                            ui.selectable_value(&mut self.paths.tool, i, t.1);
                        }
                    });
                    ui.label(RichText::new(tl(TOOLS[self.paths.tool].2)).weak());
                });
                ui.end_row();
                let exe = &mut self.paths.exe[self.paths.tool];
                for (name, path) in [("Its folder", exe), ("Output folder", &mut self.paths.output)] {
                    ui.label(tl(name));
                    ui.add(egui::TextEdit::singleline(path).desired_width(360.0));
                    if ui.button("…").clicked()
                        && let Some(p) = rfd::FileDialog::new().set_title(tl(name)).pick_folder()
                    {
                        *path = p.display().to_string();
                    }
                    ui.end_row();
                }
            });
        });
        ui.horizontal(|ui| {
            if let Some(run) = &self.run {
                ui.spinner();
                if ui.button(tl("Cancel")).clicked() {
                    run.stop.store(true, Ordering::Relaxed);
                }
            } else if ui.button(tl("Generate")).clicked()
                && let Err(e) = self.start(ui.ctx(), s)
            {
                self.note = Some((e, true));
            }
            ui.separator();
            ui.add_enabled_ui(idle, |ui| {
                if ui.button(tl("Check the LOD of the world")).clicked()
                    && let Some(w) = self.worlds.get(self.current)
                {
                    let r = s.lod_check(w);
                    self.found(r);
                }
                if ui.button(tl("Check distant models")).on_hover_text(tl("Of the active plugin's statics")).clicked() {
                    let r = s.lod_check_statics(true);
                    self.found(r);
                }
                if ui.button(tl("What has changed")).on_hover_text(tl("Since the last generation into the output folder")).clicked() {
                    self.changed(s);
                }
            });
        });
    }

    fn found(&mut self, r: openck_session::Result<Vec<Problem>>) {
        self.log.clear();
        self.problems.clear();
        self.note = Some(match r {
            Ok(v) => {
                self.problems = v;
                (format!("{}: {}", tl("Problems found"), self.problems.len()), !self.problems.is_empty())
            }
            Err(e) => (e.to_string(), true),
        });
    }

    fn changed(&mut self, s: &mut Session) {
        self.log.clear();
        self.problems.clear();
        self.note = Some(match s.lod_changed(Path::new(self.paths.output.trim())) {
            Ok(None) => (tl("The output folder has no record of a generation").to_string(), true),
            Ok(Some(v)) => {
                self.log = v.iter().map(|(w, p, x, y)| format!("{w} ({x}, {y}): {}", tl(if *p == Part::Terrain { "Landscape" } else { "Objects" }))).collect();
                (format!("{}: {}", tl("Blocks to build again"), v.len()), !v.is_empty())
            }
            Err(e) => (e.to_string(), true),
        });
    }

    fn report(&mut self, ui: &mut egui::Ui, s: &Session, ask: &mut Option<LodAsk>) {
        if let Some((t, bad)) = &self.note {
            let t = RichText::new(t);
            ui.label(if *bad { t.color(WARN) } else { t });
        }
        let high = ui.text_style_height(&egui::TextStyle::Body);
        let n = if self.problems.is_empty() { self.log.len() } else { self.problems.len() };
        egui::ScrollArea::both().id_salt("lod_report").auto_shrink(false).stick_to_bottom(self.run.is_some()).show_rows(ui, high, n, |ui, range| {
            for i in range {
                let Some(p) = self.problems.get(i) else {
                    ui.add(egui::Label::new(&self.log[i]).extend());
                    continue;
                };
                let name = match &p.subject {
                    Subject::Form(g) => s.describe(*g),
                    Subject::File(f) | Subject::World(f) => f.clone(),
                };
                let l = ui.add(egui::Label::new(format!("{name}: {}", why(&p.kind))).extend().sense(egui::Sense::click()));
                if let (true, Subject::Form(g)) = (l.double_clicked(), &p.subject) {
                    *ask = Some(LodAsk::Open(*g));
                }
            }
        });
    }
}

impl Drop for LodWin {
    fn drop(&mut self) {
        if let Some(r) = &self.run {
            r.stop.store(true, Ordering::Relaxed);
        }
    }
}
