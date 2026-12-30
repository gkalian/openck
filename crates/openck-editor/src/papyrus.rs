//! Papyrus windows of the CK: the script manager, the choice of scripts to compile, the compilation with its results,
//! and who uses a script (docs/ck/papyrus-manager.md).

use std::collections::BTreeSet;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use openck_plugins::GlobalId;
use openck_session::{Builder, Script, ScriptUseIndex, Session, compile};

use crate::dock;
use crate::look;
use crate::i18n::tl;

/// Compilers run at once: each is a process of its own that takes a core.
const AT_ONCE: usize = 3;

/// What a window asks the app to do.
pub enum ScriptAct {
    Open(GlobalId),
    Compile(Vec<String>),
    /// Open the source in the editor of scripts.
    Edit(String),
    /// Compilation is over: the scripts in Data changed.
    Reload,
    Message(String),
}

/// The compilation running or finished.
struct Job {
    names: Vec<String>,
    /// By our own compiler: the game's is not installed.
    own: bool,
    /// The number of the script and the compiler's answer.
    results: Vec<(usize, Result<compile::Run, String>)>,
    rx: Receiver<(usize, Result<compile::Run, String>)>,
    cancel: Arc<AtomicBool>,
    over: bool,
    selected: Option<usize>,
}

impl Job {
    fn start(ctx: &egui::Context, compiler: Builder, names: Vec<String>) -> Job {
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let next = Arc::new(AtomicUsize::new(0));
        let list = Arc::new(names.clone());
        let own = compiler.is_own();
        let compiler = Arc::new(compiler);
        let tx = Arc::new(Mutex::new(tx));
        for _ in 0..AT_ONCE.min(names.len()) {
            let (ctx, tx, cancel, next, list, compiler) = (ctx.clone(), tx.clone(), cancel.clone(), next.clone(), list.clone(), compiler.clone());
            std::thread::spawn(move || {
                while !cancel.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(name) = list.get(i) else { break };
                    let r = compiler.run(name).map_err(|e| e.to_string());
                    if tx.lock().is_ok_and(|t| t.send((i, r)).is_err()) {
                        break;
                    }
                    ctx.request_repaint();
                }
                drop(tx);
                ctx.request_repaint();
            });
        }
        Job { names, own, results: Vec::new(), rx, cancel, over: false, selected: None }
    }

    /// Take the answers that came. `true` once, when there will be no more.
    fn poll(&mut self) -> bool {
        use std::sync::mpsc::TryRecvError;
        while !self.over {
            match self.rx.try_recv() {
                Ok((i, r)) => {
                    let bad = !ok(&r);
                    self.results.push((i, r));
                    // The first error shows itself.
                    if bad && self.selected.is_none() {
                        self.selected = Some(self.results.len() - 1);
                    }
                }
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    self.over = true;
                    return true;
                }
            }
        }
        false
    }

    /// The text for the results box: of the chosen script, else of everything that failed.
    fn text(&self) -> String {
        let one = |(i, r): &(usize, Result<compile::Run, String>)| match r {
            Err(e) => format!("{}: {e}", self.names[*i]),
            Ok(r) => format!("{}\n{}", r.stdout.trim(), r.stderr.trim()).trim().to_string(),
        };
        match self.selected.and_then(|i| self.results.get(i)) {
            Some(r) => one(r),
            None => self.results.iter().filter(|(_, r)| !ok(r)).map(one).collect::<Vec<_>>().join("\n\n"),
        }
    }
}

fn ok(r: &Result<compile::Run, String>) -> bool {
    r.as_ref().is_ok_and(compile::Run::ok)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Compiled,
    Source,
    Uses,
}

/// The windows and what they share.
pub struct Papyrus {
    manager: bool,
    pick: bool,
    scripts: Vec<Script>,
    /// Read when a window needs it, and of which state of the forms.
    uses: Option<(u64, ScriptUseIndex)>,
    filter: String,
    sort: (Sort, bool),
    selected: BTreeSet<String>,
    pick_filter: String,
    checked: BTreeSet<String>,
    job: Option<Job>,
    /// The script whose users are shown.
    use_info: Option<String>,
}

fn matches(s: &Script, filter: &str) -> bool {
    let f = filter.trim();
    f.is_empty() || s.name.to_lowercase().contains(&f.to_lowercase())
}

impl Papyrus {
    pub fn new(s: &Session) -> Papyrus {
        Papyrus {
            manager: false,
            pick: false,
            scripts: s.scripts(),
            uses: None,
            filter: String::new(),
            sort: (Sort::Name, true),
            selected: BTreeSet::new(),
            pick_filter: String::new(),
            checked: BTreeSet::new(),
            job: None,
            use_info: None,
        }
    }

    pub fn open_manager(&mut self) {
        self.manager = true;
    }

    pub fn open_pick(&mut self) {
        self.pick = true;
    }

    /// Nothing is shown any more and nothing runs.
    pub fn closed(&self) -> bool {
        !self.manager && !self.pick && self.job.is_none() && self.use_info.is_none()
    }

    /// The scripts in Data changed.
    pub fn refresh(&mut self, s: &Session) {
        self.scripts = s.scripts();
    }

    /// Who uses the scripts, for the forms as they are now.
    fn count(&mut self, s: &Session, generation: u64) {
        if !self.manager && self.use_info.is_none() {
            return;
        }
        match &mut self.uses {
            None => self.uses = Some((generation, ScriptUseIndex::new(s))),
            Some((of, u)) if *of != generation => {
                u.refresh(s);
                *of = generation;
            }
            _ => {}
        }
    }

    pub fn compile(&mut self, ctx: &egui::Context, s: &Session, names: Vec<String>) -> Result<(), String> {
        if self.job.as_ref().is_some_and(|j| !j.over) {
            return Err(tl("Scripts are being compiled already").into());
        }
        self.job = Some(Job::start(ctx, s.compiler().map_err(|e| e.to_string())?, names));
        Ok(())
    }

    fn users(&self, name: &str) -> &[GlobalId] {
        self.uses.as_ref().and_then(|u| u.1.uses.get(&name.to_lowercase())).map_or(&[], Vec::as_slice)
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session, generation: u64) -> Vec<ScriptAct> {
        let mut acts = Vec::new();
        self.count(s, generation);
        if self.job.as_mut().is_some_and(Job::poll) {
            acts.push(ScriptAct::Reload);
        }
        if self.manager {
            self.manager_window(ctx, &mut acts);
        }
        if self.pick {
            self.pick_window(ctx, &mut acts);
        }
        self.job_window(ctx);
        self.use_window(ctx, s, &mut acts);
        acts
    }

    fn manager_window(&mut self, ctx: &egui::Context, acts: &mut Vec<ScriptAct>) {
        let mut open = true;
        let mut rows: Vec<&Script> = self.scripts.iter().filter(|x| matches(x, &self.filter)).collect();
        let users = |x: &Script| self.users(&x.name).len();
        match self.sort.0 {
            Sort::Name => {}
            Sort::Compiled => rows.sort_by_key(|x| x.compiled.clone()),
            Sort::Source => rows.sort_by_key(|x| x.source.is_none()),
            Sort::Uses => rows.sort_by_key(|x| users(x)),
        }
        if !self.sort.1 {
            rows.reverse();
        }
        let (mut filter, mut sort, mut selected) = (self.filter.clone(), self.sort, self.selected.clone());
        let mut info = None;
        dock::window(ctx, tl("Papyrus Manager"))
            .id(egui::Id::new("papyrus"))
            .open(&mut open)
            .default_size([560.0, 520.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tl("Filter"));
                    ui.add(egui::TextEdit::singleline(&mut filter).desired_width(260.0));
                    ui.label(RichText::new(format!("{} / {}", rows.len(), self.scripts.len())).weak());
                });
                let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                look::list(ui, h);
                TableBuilder::new(ui)
                    .id_salt("papyrus_table")
                    .striped(true)
                    .resizable(true)
                    .sense(egui::Sense::click())
                    .max_scroll_height(f32::INFINITY)
                    .column(Column::initial(260.0).at_least(80.0).clip(true))
                    .column(Column::initial(110.0).at_least(50.0).clip(true))
                    .column(Column::initial(90.0).at_least(50.0).clip(true))
                    .column(Column::remainder().at_least(50.0).clip(true))
                    .header(h, |mut head| {
                        for (t, k) in [("Script Name", Sort::Name), ("Compiled", Sort::Compiled), ("Has Source", Sort::Source), ("Use Info", Sort::Uses)] {
                            head.col(|ui| {
                                let mark = if sort.0 != k { "" } else if sort.1 { " ⏶" } else { " ⏷" };
                                let text = RichText::new(format!("{}{mark}", tl(t))).strong();
                                if ui.add(egui::Label::new(text).selectable(false).sense(egui::Sense::click())).clicked() {
                                    sort = (k, sort.0 != k || !sort.1);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(h, rows.len(), |mut row| {
                            let x = rows[row.index()];
                            row.set_selected(selected.contains(&x.name));
                            row.col(|ui| {
                                ui.label(&x.name);
                            });
                            row.col(|ui| {
                                ui.label(if x.compiled.is_some() { tl("yes") } else { tl("no") }).on_hover_text(x.compiled.as_deref().unwrap_or(""));
                            });
                            row.col(|ui| {
                                ui.label(if x.source.is_some() { tl("yes") } else { tl("no") });
                            });
                            row.col(|ui| {
                                ui.label(users(x).to_string());
                            });
                            let r = row.response();
                            if r.clicked() || (r.secondary_clicked() && !selected.contains(&x.name)) {
                                if !r.ctx.input(|i| i.modifiers.command) {
                                    selected.clear();
                                }
                                if !selected.remove(&x.name) {
                                    selected.insert(x.name.clone());
                                }
                            }
                            if r.double_clicked() && x.source.is_some() {
                                acts.push(ScriptAct::Edit(x.name.clone()));
                            }
                            r.context_menu(|ui| {
                                let ready: Vec<String> = self
                                    .scripts
                                    .iter()
                                    .filter(|x| x.source.is_some() && selected.contains(&x.name))
                                    .map(|x| x.name.clone())
                                    .collect();
                                if look::push_if(ui, !ready.is_empty(), "Compile").clicked() {
                                    acts.push(ScriptAct::Compile(ready));
                                    ui.close_menu();
                                }
                                if ui.button(tl("Use Info")).clicked() {
                                    info = Some(x.name.clone());
                                    ui.close_menu();
                                }
                                if ui.add_enabled(x.source.is_some(), egui::Button::new(tl("Edit Source"))).clicked() {
                                    acts.push(ScriptAct::Edit(x.name.clone()));
                                    ui.close_menu();
                                }
                                // Ours: in the program Windows has for such files.
                                if ui.add_enabled(x.source.is_some(), egui::Button::new(tl("Open the source"))).clicked() {
                                    if let Some(p) = &x.source
                                        && let Err(e) = Command::new("explorer").arg(p).spawn()
                                    {
                                        acts.push(ScriptAct::Message(e.to_string()));
                                    }
                                    ui.close_menu();
                                }
                            });
                        });
                    });
            });
        (self.filter, self.sort, self.selected) = (filter, sort, selected);
        self.use_info = info.or(self.use_info.take());
        self.manager = open;
    }

    fn pick_window(&mut self, ctx: &egui::Context, acts: &mut Vec<ScriptAct>) {
        let mut open = true;
        let mut close = false;
        dock::window(ctx, tl("Pick Scripts to Compile"))
            .id(egui::Id::new("papyrus_pick"))
            .open(&mut open)
            .default_size([460.0, 420.0])
            .resizable(true)
            .show(ctx, |ui| {
                let rows: Vec<&Script> = self.scripts.iter().filter(|x| x.source.is_some() && matches(x, &self.pick_filter)).collect();
                ui.horizontal(|ui| {
                    ui.label(tl("Filter"));
                    ui.add(egui::TextEdit::singleline(&mut self.pick_filter).desired_width(240.0));
                    ui.label(RichText::new(format!("{}: {}", tl("Checked"), self.checked.len())).weak());
                });
                egui::TopBottomPanel::bottom("pick_bottom").show_separator_line(false).show_inside(ui, |ui| {
                    ui.horizontal(|ui| {
                        // With a filter these act on what it shows.
                        if look::push(ui, "Check All").clicked() {
                            self.checked.extend(rows.iter().map(|x| x.name.clone()));
                        }
                        if look::push(ui, "Uncheck All").clicked() {
                            rows.iter().for_each(|x| {
                                self.checked.remove(&x.name);
                            });
                        }
                        ui.separator();
                        if look::push_if(ui, !self.checked.is_empty(), "Compile").clicked() {
                            acts.push(ScriptAct::Compile(self.checked.iter().cloned().collect()));
                            close = true;
                        }
                        close |= look::push(ui, "Cancel").clicked();
                    });
                });
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let h = ui.spacing().interact_size.y;
                    look::list(ui, 0.0);
                    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, rows.len(), |ui, range| {
                        for x in &rows[range] {
                            let mut on = self.checked.contains(&x.name);
                            if ui.checkbox(&mut on, &x.name).changed() {
                                if on {
                                    self.checked.insert(x.name.clone());
                                } else {
                                    self.checked.remove(&x.name);
                                }
                            }
                        }
                    });
                });
            });
        self.pick = open && !close;
    }

    fn job_window(&mut self, ctx: &egui::Context) {
        let Some(j) = &mut self.job else { return };
        let mut close = false;
        dock::window(ctx, tl("Papyrus Script Compilation Status"))
            .id(egui::Id::new("papyrus_job"))
            .default_size([560.0, 420.0])
            .resizable(true)
            .show(ctx, |ui| {
                let (done, all) = (j.results.len(), j.names.len());
                let failed = j.results.iter().filter(|(_, r)| !ok(r)).count();
                ui.add(egui::ProgressBar::new(done as f32 / all.max(1) as f32).text(format!("{done} / {all}")));
                ui.label(format!("{}: {}   {}: {failed}", tl("Compiled Scripts"), done - failed, tl("Errors")));
                if j.own {
                    ui.label(RichText::new(tl("By the compiler of OpenCK: PapyrusCompiler is not installed")).weak());
                }
                egui::TopBottomPanel::bottom("job_bottom").show_separator_line(false).show_inside(ui, |ui| {
                    ui.horizontal(|ui| {
                        if look::push(ui, "Copy to Clipboard").clicked() {
                            ui.ctx().copy_text(j.text());
                        }
                        if j.over {
                            close = look::push(ui, "OK").clicked();
                        } else if look::push_if(ui, !j.cancel.load(Ordering::Relaxed), "Stop").clicked() {
                            j.cancel.store(true, Ordering::Relaxed);
                        }
                    });
                });
                egui::TopBottomPanel::bottom("job_text").resizable(true).default_height(150.0).show_inside(ui, |ui| {
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        let text = j.text();
                        ui.add(egui::TextEdit::multiline(&mut text.as_str()).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                    });
                });
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let h = ui.text_style_height(&egui::TextStyle::Body);
                    look::list(ui, 0.0);
                    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, j.results.len(), |ui, range| {
                        for k in range {
                            let (i, r) = &j.results[k];
                            let text = RichText::new(&j.names[*i]);
                            let text = if ok(r) { text } else { text.color(ui.visuals().error_fg_color) };
                            if ui.selectable_label(j.selected == Some(k), text).clicked() {
                                j.selected = if j.selected == Some(k) { None } else { Some(k) };
                            }
                        }
                    });
                });
            });
        if close {
            self.job = None;
        }
    }

    fn use_window(&mut self, ctx: &egui::Context, s: &Session, acts: &mut Vec<ScriptAct>) {
        let Some(name) = &self.use_info else { return };
        let users = self.users(name);
        let mut open = true;
        dock::window(ctx, tl("Papyrus Use Info"))
            .id(egui::Id::new("papyrus_use"))
            .open(&mut open)
            .default_size([420.0, 340.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(format!("{}: {name}", tl("Script")));
                let h = ui.text_style_height(&egui::TextStyle::Body);
                look::list(ui, 0.0);
                egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, users.len(), |ui, range| {
                    for &g in &users[range] {
                        if ui.selectable_label(false, s.describe(g)).double_clicked() {
                            acts.push(ScriptAct::Open(g));
                        }
                    }
                });
            });
        if !open {
            self.use_info = None;
        }
    }
}

impl Drop for Papyrus {
    fn drop(&mut self) {
        // The set was closed: what is not started is not compiled.
        if let Some(j) = &self.job {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game};

    /// The game's compiler through the window's job: a good script and one that does not exist.
    #[test]
    fn compiles_in_the_background() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let dir = std::env::temp_dir().join(format!("openck-job-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("OpenCKJobTest.psc"), "Scriptname OpenCKJobTest\nint Function F()\n\treturn 1\nEndFunction\n").unwrap();
        let Ok(mut c) = compile::Compiler::for_game(data.parent().unwrap(), std::slice::from_ref(&dir)) else { return };
        c.output = dir.clone();
        let mut j = Job::start(&egui::Context::default(), Builder::Game(c), vec!["OpenCKJobTest".into(), "OpenCKNoSuchScript".into()]);
        while !j.poll() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(j.results.len(), 2);
        assert!(j.results.iter().all(|(i, r)| ok(r) == (*i == 0)), "{:?}", j.results);
        assert!(dir.join("OpenCKJobTest.pex").is_file());
        assert!(j.selected.is_some() && j.text().contains("OpenCKNoSuchScript"), "{}", j.text());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The same without the game's compiler, and who uses a script after an edit of a form.
    #[test]
    fn compiles_by_our_own() {
        let s = game("job", vec![]);
        let at = folder("job").join("Data").join("Source").join("Scripts");
        std::fs::create_dir_all(&at).unwrap();
        for i in 0..20 {
            std::fs::write(at.join(format!("Own{i}.psc")), format!("Scriptname Own{i}\nint Function F()\n\treturn {i}\nEndFunction\n")).unwrap();
        }
        std::fs::write(at.join("Wrong.psc"), "Scriptname Wrong\nint x = nobody\n").unwrap();
        let mut names: Vec<String> = (0..20).map(|i| format!("Own{i}")).collect();
        names.push("Wrong".into());
        let mut w = Papyrus::new(&s);
        let ctx = egui::Context::default();
        w.compile(&ctx, &s, names).unwrap();
        let j = w.job.as_mut().unwrap();
        assert!(j.own);
        while !j.poll() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!((j.results.len(), j.results.iter().filter(|(_, r)| ok(r)).count()), (21, 20));
        assert!(j.text().contains("Wrong.psc(2,"), "{}", j.text());
        assert!(folder("job").join("Data").join("Scripts").join("Own19.pex").is_file());
        // Nobody asks who uses the scripts: they are not looked for.
        let _ = ctx.run(Default::default(), |ctx| drop(w.show(ctx, &s, 1)));
        assert!(w.uses.is_none());
        w.open_manager();
        for g in [1, 2] {
            let _ = ctx.run(Default::default(), |ctx| drop(w.show(ctx, &s, g)));
            assert_eq!(w.uses.as_ref().unwrap().0, g);
        }
        std::fs::remove_dir_all(folder("job")).ok();
    }
}
