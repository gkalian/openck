//! The windows of the rarer menu items and the list of the open windows (docs/ck/main-window.md).

use eframe::egui;
use openck_session::Report;

use super::{App, Ask};
use crate::commands::{self, Cmd};
use crate::i18n::tl;
use crate::report_window::ReportWin;
use crate::world_tools::{CellsWin, InfoWin, LipsWin, PaletteWin, SwapWin, WorldAct};
use crate::{dock, look};

/// The wiki on the Creation Kit; the address the CK itself opens now leads to the one on Starfield.
const HELP: &str = "https://ck.uesp.net/wiki/Main_Page";

#[derive(Default)]
pub(super) struct Extra {
    swap: Option<SwapWin>,
    cells: Option<CellsWin>,
    palette: Option<PaletteWin>,
    lips: Option<LipsWin>,
    info: Option<InfoWin>,
    show_hide: bool,
    picking: bool,
    /// The window «Open Windows» and what is chosen in it.
    list: bool,
    chosen: Option<Win>,
    /// The menu item asked for by a key of the command line.
    pub run: Option<Cmd>,
}

/// An open window.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Win {
    /// One that can be docked, by its name.
    Dock(&'static str),
    Form((u32, u32)),
    Uses(u32),
    /// By its egui id.
    Tool(&'static str),
}

impl App {
    /// The commands of this module.
    pub(super) fn extra_command(&mut self, ctx: &egui::Context, c: Cmd) {
        let error = |e: String| Some(Ask::Message(tl("Error").into(), e));
        match c {
            Cmd::Help => ctx.open_url(egui::OpenUrl::new_tab(HELP)),
            Cmd::ShowHide => self.extra.show_hide ^= true,
            Cmd::PickPrefs => self.extra.picking ^= true,
            Cmd::OpenWindows => self.extra.list ^= true,
            Cmd::Swap => {
                let old = self.render.selected().first().and_then(|g| self.s.as_ref()?.world()?.refs.get(g)?.base);
                self.extra.swap = Some(SwapWin::new(old));
            }
            Cmd::MoveCells => {
                let cell = self.render.nav_cell().and_then(|c| match self.s.as_ref()?.world()?.cells.get(&c)?.kind {
                    openck_world::CellKind::Exterior { x, y, .. } => Some((x, y)),
                    _ => None,
                });
                self.extra.cells = Some(CellsWin::new(self.shown_world(), cell));
            }
            // Closed, it keeps the palette.
            Cmd::Palette => self.extra.palette.get_or_insert_with(PaletteWin::new).open = true,
            Cmd::Lips => {
                let Some(s) = &self.s else { return };
                match LipsWin::new(s, false, false) {
                    Ok(w) => self.extra.lips = Some(w),
                    Err(e) => self.ask = error(e.to_string()),
                }
            }
            Cmd::SceneInfo => self.count_scene(),
            _ => {}
        }
    }

    fn count_scene(&mut self) {
        if let (Some(s), Some(Ok(r))) = (&self.s, &mut self.renderer) {
            let info = self.render.scene_info(s, r);
            match &mut self.extra.info {
                Some(w) => w.set(info),
                w => *w = Some(InfoWin::new(info)),
            }
        }
    }

    /// A report read from a file the user points at.
    pub(super) fn file_report(&mut self, what: Report) {
        let Some(s) = &self.s else { return };
        let title = commands::label(Cmd::Report(what));
        let Some(path) = rfd::FileDialog::new().set_title(tl(title)).set_directory(&s.game).pick_file() else { return };
        let read = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| s.read_report(what, &s.encoding.decode(&b)).map_err(|e| e.to_string()));
        match read {
            Ok(t) => self.report = Some(ReportWin::new(what, title, t, self.generation)),
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), format!("{}: {e}", path.display()))),
        }
    }

    pub(super) fn extra_windows(&mut self, ctx: &egui::Context) {
        // The scene and its models are to be there first.
        if self.extra.run.is_some() && !self.render.busy() {
            self.extra.run.take().into_iter().for_each(|c| self.command(ctx, c));
        }
        let mut acts = Vec::new();
        let x = &mut self.extra;
        self.render.show_hide(ctx, &mut x.show_hide);
        self.render.pick_window(ctx, &mut x.picking);
        if let Some(s) = &mut self.s {
            let (cell, chosen) = (self.render.nav_cell(), self.render.selected());
            if let Some(w) = &mut x.swap {
                acts.extend(w.show(ctx, s, cell, &chosen, self.generation));
            }
            if let Some(w) = &mut x.cells {
                acts.extend(w.show(ctx, s, self.generation));
            }
            if let Some(w) = x.palette.as_mut().filter(|w| w.open) {
                acts.extend(w.show(ctx, s, self.generation));
            }
            if let Some(w) = &mut x.lips {
                acts.extend(w.show(ctx, s));
            }
        }
        // Escape in the scene ends the placing.
        if let Some(w) = &mut x.palette {
            w.placing &= !std::mem::take(&mut self.render.palette_end);
            self.render.palette = w.chosen();
        }
        let again = x.info.as_mut().is_some_and(|w| w.show(ctx) || w.late());
        x.swap.take_if(|w| !w.open);
        x.cells.take_if(|w| !w.open);
        x.lips.take_if(|w| !w.open);
        x.info.take_if(|w| !w.open);
        if again {
            self.count_scene();
        }
        for a in acts {
            match a {
                WorldAct::Changed(t) => {
                    self.status = t;
                    self.changed();
                    self.reload_forms();
                }
                WorldAct::Error(e) => self.ask = Some(Ask::Message(tl("Error").into(), e)),
                WorldAct::Files => {
                    if let Some(Err(e)) = self.s.as_mut().map(|s| s.reload_files()) {
                        self.ask = Some(Ask::Message(tl("Error").into(), e.to_string()));
                    }
                }
            }
        }
        self.list_window(ctx);
    }

    fn open_wins(&self) -> Vec<(Win, String)> {
        let on = |w: Option<bool>| w == Some(true);
        let docks = [
            ("objects", "Object Window", self.st.objects),
            ("cells", "Cell View", self.st.cell_view),
            ("render", "Render Window", self.st.render),
            ("preview", "Preview Window", self.st.preview),
            ("height", "Heightmap Editing", on(self.height.as_ref().map(|w| w.open))),
            ("regions", "Region Editor", on(self.regions.as_ref().map(|w| w.open))),
            ("dialogue", "Dialogue", on(self.talk.as_ref().map(|w| w.open))),
            ("story", "Story Manager", on(self.story.as_ref().map(|w| w.open))),
        ];
        let x = &self.extra;
        let tools = [
            ("clean", "Clean Plugin…", self.clean.is_some()),
            ("esl", "Convert Active File to Light Master", self.esl.is_some()),
            ("finder", "Find Text", self.finder.is_some()),
            ("check", "Validate Loaded Data", self.check.is_some()),
            ("archive", "Archive Browser", self.archive.is_some()),
            ("batch", "Reference Batch Action", self.batch.is_some()),
            ("world_lod", "World LOD", on(self.lod.as_ref().map(|w| w.open))),
            ("report", "Report", self.report.is_some()),
            ("nav_job", "Cell by Cell", self.job.is_some()),
            ("preferences", "Preferences", self.preferences),
            ("hotkeys", "Render Window Hotkeys", self.hotkeys),
            ("swap", "Search & Replace", x.swap.is_some()),
            ("cell_move", "Adjust Exterior Cells", x.cells.is_some()),
            ("palette", "Object Palette", on(x.palette.as_ref().map(|w| w.open))),
            ("lips", "Facial Animation", x.lips.is_some()),
            ("scene_info", "Scene Info", x.info.is_some()),
            ("show_hide", "Show/Hide", x.show_hide),
            ("pick_prefs", "Picking Preferences", x.picking),
        ];
        let mut out: Vec<(Win, String)> = docks.iter().filter(|d| d.2).map(|d| (Win::Dock(d.0), tl(d.1).to_string())).collect();
        if let Some(s) = &self.s {
            out.extend(self.forms.iter().map(|w| (Win::Form(w.key), s.describe(w.form.form))));
            out.extend(self.uses.iter().map(|w| (Win::Uses(w.target.0), format!("{}: {}", tl("Use Info"), s.describe(w.target)))));
        }
        out.extend(tools.iter().filter(|d| d.2).map(|d| (Win::Tool(d.0), tl(d.1).trim_end_matches('…').to_string())));
        out
    }

    fn close_win(&mut self, w: Win) {
        match w {
            Win::Dock(n) => match n {
                "objects" => self.st.objects = false,
                "cells" => self.st.cell_view = false,
                "render" => self.st.render = false,
                "preview" => self.st.preview = false,
                "height" => self.height.iter_mut().for_each(|w| w.open = false),
                "regions" => self.regions.iter_mut().for_each(|w| w.open = false),
                "dialogue" => self.talk.iter_mut().for_each(|w| w.open = false),
                _ => self.story.iter_mut().for_each(|w| w.open = false),
            },
            // As the cross of the window: what is not saved is asked about.
            Win::Form(k) => {
                if let Some(w) = self.forms.iter_mut().find(|w| w.key == k) {
                    if w.form.editable && w.form.is_changed() {
                        self.ask = Some(Ask::CloseForm(w.form.form));
                    } else {
                        w.open = false;
                    }
                }
            }
            Win::Uses(g) => self.uses.retain(|w| w.target.0 != g),
            Win::Tool(n) => match n {
                "clean" => self.clean = None,
                "esl" => self.esl = None,
                "finder" => self.finder = None,
                "check" => self.check = None,
                "archive" => self.archive = None,
                "batch" => self.batch = None,
                "world_lod" => self.lod.iter_mut().for_each(|w| w.open = false),
                "report" => self.report = None,
                "nav_job" => self.job = None,
                "preferences" => self.preferences = false,
                "hotkeys" => self.hotkeys = false,
                "swap" => self.extra.swap = None,
                "cell_move" => self.extra.cells = None,
                "palette" => self.extra.palette.iter_mut().for_each(|w| w.open = false),
                "lips" => self.extra.lips = None,
                "scene_info" => self.extra.info = None,
                "show_hide" => self.extra.show_hide = false,
                _ => self.extra.picking = false,
            },
        }
    }

    fn list_window(&mut self, ctx: &egui::Context) {
        if !self.extra.list {
            return;
        }
        let wins = self.open_wins();
        let (mut open, mut front, mut close) = (true, None, Vec::new());
        dock::window(ctx, tl("Open Windows")).id(egui::Id::new("open_windows")).open(&mut open).default_size([420.0, 320.0]).show(ctx, |ui| {
            let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
            let height = ui.available_height() - 40.0;
            look::list_of(ui, 0.0, height, |ui| egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, wins.len(), |ui, rows| {
                for (w, name) in &wins[rows] {
                    let r = look::row(ui, self.extra.chosen == Some(*w), name.as_str());
                    if r.clicked() {
                        self.extra.chosen = Some(*w);
                    }
                    if r.double_clicked() {
                        front = Some(*w);
                    }
                }
            }).inner);
            let chosen = self.extra.chosen.filter(|c| wins.iter().any(|w| w.0 == *c));
            ui.horizontal(|ui| {
                if look::push_if(ui, chosen.is_some(), "To Front").clicked() {
                    front = chosen;
                }
                if look::push_if(ui, chosen.is_some(), "Close Selection").clicked() {
                    close.extend(chosen);
                }
                if look::push(ui, "Close All").clicked() {
                    // The four main ones stay, as in the CK.
                    close.extend(wins.iter().map(|w| w.0).filter(|w| !matches!(w, Win::Dock("objects" | "cells" | "render" | "preview"))));
                }
            });
        });
        self.extra.list = open;
        if let Some(w) = front {
            let id = match w {
                Win::Dock(n) => {
                    self.dock.raise(ctx, &mut self.st.layout, n);
                    return;
                }
                Win::Form(k) => self.forms.iter().find(|w| w.key == k).map(|w| w.id()),
                Win::Uses(g) => Some(egui::Id::new(("use_info", g))),
                Win::Tool(n) => Some(egui::Id::new(n)),
            };
            if let Some(id) = id {
                ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, id));
            }
        }
        close.into_iter().for_each(|w| self.close_win(w));
    }
}
