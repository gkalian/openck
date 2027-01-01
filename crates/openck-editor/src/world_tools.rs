//! Windows of the menu that work on the world: Search & Replace, Adjust Exterior Cells, Object Palette, Facial Animation
//! and Scene Info (docs/ck/main-window.md).

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{CellMove, Lips, PaletteItem, Result, Scope, Session, Spread, Swap, read_palette, write_palette};

use crate::batch::{Choices, form_combo, forms};
use crate::i18n::tl;
use crate::render_window::SceneInfo;
use crate::{dock, look};

/// What a window asks the application for.
pub enum WorldAct {
    /// The plugin has been changed: what to say in the status line.
    Changed(String),
    Error(String),
    /// Files have been written into Data.
    Files,
}

/// Forms by their types, read again when the session changes.
#[derive(Default)]
struct List(Option<(u64, Rc<Choices>)>);

impl List {
    fn get(&mut self, s: &mut Session, sigs: &[Sig], generation: u64) -> Rc<Choices> {
        match &self.0 {
            Some((g, l)) if *g == generation => l.clone(),
            _ => {
                let l = Rc::new(forms(s, sigs));
                self.0 = Some((generation, l.clone()));
                l
            }
        }
    }
}

/// Search & Replace.
#[derive(Default)]
pub struct SwapWin {
    pub open: bool,
    tab: usize,
    old: Option<GlobalId>,
    new: Option<GlobalId>,
    find: String,
    replace: String,
    /// The world, the cell, the selection.
    only: [bool; 3],
    keep: bool,
    list: List,
    /// To be confirmed.
    found: Option<(Vec<Swap>, Scope)>,
}

impl SwapWin {
    /// `old`: the object of the selected reference.
    pub fn new(old: Option<GlobalId>) -> SwapWin {
        SwapWin { open: true, old, only: [false, true, false], ..Default::default() }
    }

    /// The narrowest of the chosen ones.
    fn scope(&self, s: &Session, cell: Option<GlobalId>, chosen: &[GlobalId]) -> std::result::Result<Scope, &'static str> {
        let world = || s.world()?.cells.get(&cell?)?.kind.world();
        match self.only {
            [_, _, true] if chosen.is_empty() => Err("Nothing is selected in the Render Window"),
            [_, _, true] => Ok(Scope::Refs(chosen.to_vec())),
            [_, true, _] => cell.map(Scope::Cell).ok_or("Open a cell in the Render Window"),
            [true, ..] => world().map(Scope::World).ok_or("Open an exterior cell in the Render Window"),
            _ => Ok(Scope::All),
        }
    }

    fn search(&mut self, s: &mut Session, scope: Scope) -> Result<()> {
        let found = match (self.tab, self.old, self.new) {
            (0, Some(old), Some(new)) => vec![Swap { old, new: Some(new), wanted: String::new(), refs: s.refs_with(old, &scope)? }],
            (0, ..) => return Err(openck_session::Error::Other(tl("Select two different objects").into())),
            _ => s.find_swaps(&self.find, &self.replace, &scope)?,
        };
        self.found = Some((found, scope));
        Ok(())
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &mut Session, cell: Option<GlobalId>, chosen: &[GlobalId], generation: u64) -> Option<WorldAct> {
        let list = self.list.get(s, &Session::placed_types(), generation);
        let mut act = None;
        let mut open = self.open;
        dock::window(ctx, tl("Search & Replace")).id(egui::Id::new("swap")).open(&mut open).default_width(440.0).resizable(false).show(ctx, |ui| {
            if let Some((found, scope)) = &self.found {
                let ready: Vec<(GlobalId, GlobalId)> = found.iter().filter(|f| f.refs > 0).filter_map(|f| Some((f.old, f.new?))).collect();
                let n: usize = found.iter().filter(|f| f.new.is_some()).map(|f| f.refs).sum();
                ui.label(format!("{}: {n}", tl("References to be replaced")));
                if *scope == Scope::All {
                    ui.label(RichText::new(tl("In all the worlds and cells of the loaded files")).color(ui.visuals().error_fg_color));
                }
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    egui::Grid::new("swap_found").num_columns(3).striped(true).show(ui, |ui| {
                        for f in found {
                            ui.label(f.refs.to_string());
                            ui.label(s.describe(f.old));
                            match f.new {
                                Some(g) => ui.label(s.describe(g)),
                                None => ui.label(RichText::new(format!("{} — {}", f.wanted, tl("no such object"))).weak()),
                            };
                            ui.end_row();
                        }
                    });
                });
                let mut end = None;
                look::buttons(ui, |ui| {
                    if look::push_if(ui, n > 0, "Replace").clicked() {
                        end = Some(true);
                    }
                    if look::push(ui, "Cancel").clicked() {
                        end = Some(false);
                    }
                });
                if end == Some(true) {
                    act = Some(match s.replace_bases(&ready, scope) {
                        Ok(n) => WorldAct::Changed(format!("{}: {n}", tl("References changed"))),
                        Err(e) => WorldAct::Error(e.to_string()),
                    });
                }
                if end.is_some() {
                    self.found = None;
                    self.open = self.keep || end == Some(false);
                }
                return;
            }
            let names = [tl("Object").to_string(), "Editor ID".to_string()];
            look::tab_row(ui, &names, &mut self.tab);
            egui::Grid::new("swap_fields").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                if self.tab == 0 {
                    for (label, id, at) in [("Search for", "swap_old", &mut self.old), ("Replace with", "swap_new", &mut self.new)] {
                        ui.label(tl(label));
                        if let Some(g) = form_combo(ui, id, s, *at, &list) {
                            *at = g;
                        }
                        ui.end_row();
                    }
                } else {
                    for (label, at) in [("Search for", &mut self.find), ("Replace with", &mut self.replace)] {
                        ui.label(tl(label));
                        ui.add(egui::TextEdit::singleline(at).desired_width(300.0));
                        ui.end_row();
                    }
                }
            });
            if self.tab == 1 {
                ui.label(RichText::new(tl("An asterisk stands for any text: Rock*01 → RockSnow*01")).weak());
            }
            ui.horizontal_wrapped(|ui| {
                for (i, label) in ["Current World Only", "Current Cell Only", "Selection Only"].into_iter().enumerate() {
                    ui.checkbox(&mut self.only[i], tl(label));
                }
                ui.checkbox(&mut self.keep, tl("Keep Dialog Open"));
            });
            look::buttons(ui, |ui| {
                if look::push(ui, "OK").clicked() {
                    let done = match s.build_world() {
                        Ok(_) => self.scope(s, cell, chosen).map_err(|e| tl(e).to_string()),
                        Err(e) => Err(e.to_string()),
                    };
                    if let Err(e) = done.and_then(|scope| self.search(s, scope).map_err(|e| e.to_string())) {
                        act = Some(WorldAct::Error(e));
                    }
                }
                if look::push(ui, "Cancel").clicked() {
                    self.open = false;
                }
            });
        });
        self.open &= open;
        act
    }
}

/// Adjust Exterior Cells.
pub struct CellsWin {
    pub open: bool,
    at: CellMove,
    list: List,
    /// To be confirmed: whether it is moving, and how much there is.
    ask: Option<(bool, usize, usize)>,
}

impl CellsWin {
    /// Begin with the cell of the Render Window.
    pub fn new(world: Option<GlobalId>, cell: Option<(i32, i32)>) -> CellsWin {
        let c = cell.unwrap_or_default();
        let at = CellMove { world: world.unwrap_or(GlobalId(0x3C)), from: [c, c], to: c, up: 0.0, refs: true, land: false };
        CellsWin { open: true, at, list: List::default(), ask: None }
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &mut Session, generation: u64) -> Option<WorldAct> {
        let worlds = self.list.get(s, &[Sig(*b"WRLD")], generation);
        let mut act = None;
        let mut open = self.open;
        dock::window(ctx, tl("Adjust Exterior Cells")).id(egui::Id::new("cell_move")).open(&mut open).resizable(false).show(ctx, |ui| {
            if let Some((moving, refs, lands)) = self.ask {
                ui.label(tl(if moving { "Will be moved:" } else { "Will be deleted:" }));
                if !moving || self.at.refs {
                    ui.label(format!("{}: {refs}", tl("References")));
                }
                if moving && self.at.land {
                    ui.label(format!("{}: {lands}", tl("Landscapes")));
                    ui.label(tl("The old landscape stays where it is"));
                }
                ui.label(tl("Navmeshes are not moved: generate them again"));
                let mut end = None;
                look::buttons(ui, |ui| {
                    if look::push(ui, "OK").clicked() {
                        end = Some(true);
                    }
                    if look::push(ui, "Cancel").clicked() {
                        end = Some(false);
                    }
                });
                if end == Some(true) {
                    let done = if moving { s.move_cells(&self.at).map(|(r, l)| format!("{}: {r}, {}: {l}", tl("References"), tl("Landscapes"))) } else { s.clear_cells(&self.at).map(|n| format!("{}: {n}", tl("References deleted"))) };
                    act = Some(done.map_or_else(|e| WorldAct::Error(e.to_string()), WorldAct::Changed));
                }
                if end.is_some() {
                    self.ask = None;
                }
                return;
            }
            let pair = |ui: &mut egui::Ui, label: &'static str, c: &mut (i32, i32)| {
                ui.label(tl(label));
                for (name, v) in [("X", &mut c.0), ("Y", &mut c.1)] {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        ui.add(egui::DragValue::new(v).speed(0.05));
                    });
                }
                ui.end_row();
            };
            ui.horizontal(|ui| {
                ui.label(tl("World Space"));
                if let Some(Some(g)) = form_combo(ui, "cell_move_world", s, Some(self.at.world), &worlds) {
                    self.at.world = g;
                }
            });
            egui::Grid::new("cell_move_fields").num_columns(3).spacing([14.0, 6.0]).show(ui, |ui| {
                ui.strong(tl("Move From"));
                ui.end_row();
                let [a, b] = &mut self.at.from;
                pair(ui, "NW Cell", a);
                pair(ui, "SE Cell", b);
                ui.strong(tl("Move To"));
                ui.end_row();
                pair(ui, "NW Cell", &mut self.at.to);
                let [a, b] = self.at.from;
                ui.label(tl("SE Cell"));
                ui.label(format!("X  {}", self.at.to.0 + b.0 - a.0));
                ui.label(format!("Y  {}", self.at.to.1 + b.1 - a.1));
                ui.end_row();
                ui.label(tl("Z Delta"));
                ui.add(egui::DragValue::new(&mut self.at.up).speed(8.0));
                ui.end_row();
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.at.refs, tl("References"));
                ui.checkbox(&mut self.at.land, tl("Landscape"));
            });
            let some = self.at.refs || self.at.land;
            for (moving, on, label) in [(true, some, "Move Exterior Cells"), (false, true, "Delete the References of the Cells")] {
                if ui.add_enabled(on, egui::Button::new(tl(label)).min_size(egui::vec2(280.0, 0.0))).clicked() {
                    match s.count_cells(&self.at) {
                        Ok((r, l)) => self.ask = Some((moving, r, l)),
                        Err(e) => act = Some(WorldAct::Error(e.to_string())),
                    }
                }
            }
        });
        self.open = open;
        act
    }
}

/// Object Palette Editing.
#[derive(Default)]
pub struct PaletteWin {
    pub open: bool,
    items: Vec<PaletteItem>,
    cur: usize,
    path: Option<PathBuf>,
    /// A click in the Render Window puts the chosen object.
    pub placing: bool,
    list: List,
}

impl PaletteWin {
    pub fn new() -> PaletteWin {
        PaletteWin { open: true, ..Default::default() }
    }

    /// What a click puts.
    pub fn chosen(&self) -> Option<PaletteItem> {
        self.items.get(self.cur).filter(|i| self.placing && self.open && i.object.is_some()).cloned()
    }

    /// The CK opens palettes only from `OPAL` in the game folder ("Invalid directory." for any other).
    fn dialog(game: &std::path::Path) -> rfd::FileDialog {
        let opal = game.join("OPAL");
        let from = if opal.is_dir() { opal } else { game.to_path_buf() };
        rfd::FileDialog::new().set_title(tl("Object Palette")).add_filter("Object Palette", &["opl"]).set_directory(from)
    }

    fn load(&mut self, game: &std::path::Path, merge: bool) -> Option<WorldAct> {
        let path = Self::dialog(game).pick_file()?;
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| read_palette(&b).map_err(|e| e.to_string())) {
            Ok(new) if merge => self.items.extend(new),
            Ok(new) => (self.items, self.cur, self.path) = (new, 0, Some(path)),
            Err(e) => return Some(WorldAct::Error(e)),
        }
        None
    }

    fn save(&mut self, game: &std::path::Path, other: bool) -> Option<WorldAct> {
        let path = match self.path.clone().filter(|_| !other) {
            Some(p) => p,
            None => Self::dialog(game).set_file_name("Palette.opl").save_file()?,
        };
        if let Err(e) = std::fs::write(&path, write_palette(&self.items)) {
            return Some(WorldAct::Error(e.to_string()));
        }
        self.path = Some(path);
        None
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &mut Session, generation: u64) -> Option<WorldAct> {
        let mut act = None;
        let mut open = self.open;
        let sigs: Vec<Sig> = Session::placed_types().into_iter().filter(|x| x.0 != *b"NPC_").collect();
        let list = self.list.get(s, &sigs, generation);
        dock::window(ctx, tl("Object Palette")).id(egui::Id::new("palette")).open(&mut open).default_width(420.0).resizable(true).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(tl("New")).clicked() {
                    self.items.push(PaletteItem::default());
                    self.cur = self.items.len() - 1;
                }
                if ui.add_enabled(self.cur < self.items.len(), egui::Button::new(tl("Delete"))).clicked() {
                    self.items.remove(self.cur);
                    self.cur = self.cur.saturating_sub(1);
                }
                ui.separator();
                if ui.button(tl("Load…")).clicked() {
                    act = self.load(&s.game, false);
                }
                if ui.button(tl("Merge…")).clicked() {
                    act = self.load(&s.game, true);
                }
                for (label, other) in [("Save", false), ("Save As…", true)] {
                    if ui.add_enabled(!self.items.is_empty(), egui::Button::new(tl(label))).clicked() {
                        act = self.save(&s.game, other);
                    }
                }
            });
            if let Some(p) = &self.path {
                ui.label(RichText::new(p.display().to_string()).weak());
            }
            let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
            look::list_of(ui, 0.0, 140.0, |ui| egui::ScrollArea::vertical().id_salt("palette_items").auto_shrink(false).show_rows(ui, h, self.items.len(), |ui, rows| {
                for i in rows {
                    let it = &self.items[i];
                    let object = it.object.map_or_else(String::new, |g| s.describe(g));
                    let name = if it.name.is_empty() { object } else { format!("{} — {object}", it.name) };
                    if look::row(ui, i == self.cur, if name.is_empty() { "—".into() } else { name }).clicked() {
                        self.cur = i;
                    }
                }
            }).inner);
            let Some(it) = self.items.get_mut(self.cur) else { return };
            ui.separator();
            egui::Grid::new("palette_fields").num_columns(4).spacing([10.0, 5.0]).show(ui, |ui| {
                ui.label(tl("Name"));
                ui.add(egui::TextEdit::singleline(&mut it.name).desired_width(240.0));
                ui.end_row();
                ui.label(tl("Object"));
                if let Some(g) = form_combo(ui, "palette_object", s, it.object, &list) {
                    it.object = g;
                }
                ui.end_row();
            });
            egui::Grid::new("palette_numbers").num_columns(4).spacing([10.0, 5.0]).show(ui, |ui| {
                let [x, y, z] = &mut it.turn;
                for (label, v, degrees) in [("Angle X", x, true), ("Angle Y", y, true), ("Angle Z", z, true), ("Sink", &mut it.sink, false), ("Scale", &mut it.scale, false)] {
                    ui.label(tl(label));
                    let k = if degrees { 180.0 / std::f32::consts::PI } else { 1.0 };
                    let mut shown = Spread { value: v.value * k, around: v.around * k };
                    let speed = if degrees { 1.0 } else { 0.05 };
                    let a = ui.add(egui::DragValue::new(&mut shown.value).speed(speed).max_decimals(2));
                    ui.label("±");
                    let b = ui.add(egui::DragValue::new(&mut shown.around).speed(speed).max_decimals(2).range(0.0..=f32::MAX));
                    if a.changed() || b.changed() {
                        *v = Spread { value: shown.value / k, around: shown.around / k };
                    }
                    ui.end_row();
                }
            });
            ui.checkbox(&mut it.conform, tl("Conform to slope"));
            ui.checkbox(&mut self.placing, tl("Put with a click in the Render Window"));
        });
        self.open = open;
        act
    }
}

/// The number of a sound and whether its file was made.
type Made = (usize, std::result::Result<(), String>);

/// Facial Animation: LIP files for the sounds of dialogue.
pub struct LipsWin {
    pub open: bool,
    again: bool,
    /// Make FUZ files with the sound in them.
    pack: bool,
    lips: Arc<Lips>,
    /// The results as they come, and the way to stop.
    work: Option<(Receiver<Made>, Arc<AtomicBool>)>,
    done: usize,
    errors: Vec<(usize, String)>,
}

impl Drop for LipsWin {
    fn drop(&mut self) {
        self.stop();
    }
}

impl LipsWin {
    pub fn new(s: &Session, again: bool, pack: bool) -> Result<LipsWin> {
        Ok(LipsWin { open: true, again, pack, lips: Arc::new(s.lip_jobs(again, pack)?), work: None, done: 0, errors: Vec::new() })
    }

    fn stop(&self) {
        if let Some((_, stop)) = &self.work {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (next, stop) = (Arc::new(AtomicUsize::new(self.done)), Arc::new(AtomicBool::new(false)));
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 4);
        for _ in 0..threads {
            let (tx, next, stop, lips, ctx) = (tx.clone(), next.clone(), stop.clone(), self.lips.clone(), ctx.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = lips.jobs.get(i) else { return };
                    if tx.send((i, lips.make(job))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        self.work = Some((rx, stop));
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session) -> Option<WorldAct> {
        let mut act = None;
        let all = self.lips.jobs.len();
        if let Some((rx, _)) = &self.work {
            loop {
                match rx.try_recv() {
                    Ok((i, r)) => {
                        self.done += 1;
                        self.errors.extend(r.err().map(|e| (i, e)));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    // All the threads have ended.
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.work = None;
                        act = Some(WorldAct::Files);
                        break;
                    }
                }
            }
        }
        let mut open = self.open;
        dock::window(ctx, tl("Facial Animation")).id(egui::Id::new("lips")).open(&mut open).default_size([560.0, 340.0]).resizable(true).show(ctx, |ui| {
            ui.label(tl("LIP files are made beside the WAV files of Data\\Sound\\Voice by Bethesda's LipGenerator"));
            let busy = self.work.is_some();
            let (mut again, mut pack) = (self.again, self.pack);
            let mut other = ui.add_enabled(!busy, egui::Checkbox::new(&mut again, tl("Make anew those that are there"))).changed();
            other |= ui.add_enabled(!busy, egui::Checkbox::new(&mut pack, tl("Pack the sound and the lips into FUZ"))).changed();
            if other {
                match LipsWin::new(s, again, pack) {
                    Ok(w) => *self = w,
                    Err(e) => act = Some(WorldAct::Error(e.to_string())),
                }
                return;
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(busy || self.done < all, egui::Button::new(tl(if busy { "Stop" } else { "Start" }))).clicked() {
                    if busy { self.stop() } else { self.start(ctx) }
                }
                ui.add(egui::ProgressBar::new(self.done as f32 / all.max(1) as f32).text(format!("{} / {all}", self.done)));
            });
            if !self.lips.strange.is_empty() {
                ui.label(format!("{}: {}", tl("Sounds without a response in the loaded plugins"), self.lips.strange.len()));
            }
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (i, e) in &self.errors {
                    ui.label(RichText::new(format!("{}: {e}", self.lips.jobs[*i].wav.display())).color(ui.visuals().error_fg_color));
                }
            });
        });
        self.open = open;
        act
    }
}

/// Scene Info: what the scene is made of.
pub struct InfoWin {
    pub open: bool,
    info: SceneInfo,
    at: Instant,
    /// How many more times to count while something is being read: with little memory it never ends.
    left: u8,
}

fn table(ui: &mut egui::Ui, id: &str, heads: &[&'static str], rows: &[Vec<String>], height: f32) {
    let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
    look::list_of(ui, h, height + h, |ui| {
        let mut t = TableBuilder::new(ui).id_salt(id).striped(true).auto_shrink([false, true]).min_scrolled_height(height).max_scroll_height(height);
        t = t.column(Column::remainder().at_least(160.0).clip(true));
        for _ in 1..heads.len() {
            t = t.column(Column::initial(90.0).at_least(50.0).clip(true));
        }
        t.header(h, |mut r| {
            for t in heads {
                r.col(|ui| {
                    ui.strong(tl(t));
                });
            }
        })
        .body(|b| {
            b.rows(h, rows.len(), |mut r| {
                for c in &rows[r.index()] {
                    r.col(|ui| {
                        ui.add(egui::Label::new(c).truncate());
                    });
                }
            });
        });
    });
}

impl InfoWin {
    pub fn new(info: SceneInfo) -> InfoWin {
        InfoWin { open: true, info, at: Instant::now(), left: 30 }
    }

    pub fn set(&mut self, info: SceneInfo) {
        (self.info, self.at, self.left) = (info, Instant::now(), self.left.saturating_sub(1));
    }

    /// Something was still being read a second ago: to be counted again.
    pub fn late(&self) -> bool {
        self.open && self.info.partial && self.left > 0 && self.at.elapsed().as_secs() >= 1
    }

    /// `true`: count again.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let mut again = false;
        dock::window(ctx, tl("Scene Info")).id(egui::Id::new("scene_info")).open(&mut self.open).default_size([700.0, 560.0]).resizable(true).show(ctx, |ui| {
            ui.horizontal(|ui| {
                again = ui.button(tl("Refresh Data From Current Scene")).clicked();
                if again {
                    self.left = 30;
                }
                let kb: usize = self.info.textures.iter().filter_map(|t| t[1].parse::<usize>().ok()).sum();
                ui.label(format!("{}: {:.1} MB", tl("Textures"), kb as f64 / 1024.0));
                if self.info.partial {
                    ui.label(RichText::new(tl("Not everything is loaded yet")).weak());
                }
            });
            let height = (ui.available_height() / 3.0 - 58.0).max(80.0);
            ui.strong(tl("Data for Loaded Cells"));
            table(ui, "info_cells", &["Cell", "References", "Triangles", "Lights"], &self.info.cells, height);
            ui.strong(tl("Geometry"));
            table(ui, "info_models", &["Model", "References", "Triangles", "All Triangles"], &self.info.models, height);
            ui.strong(tl("Textures"));
            table(ui, "info_textures", &["Texture", "KB"], &self.info.textures, height);
        });
        again
    }
}
