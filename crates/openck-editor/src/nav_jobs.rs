//! What the menus do with many cells or forms: a window with the list, the progress and what each cell has come to
//! (docs/ck/navmesh-edit.md). A cell is one step of the undo history.

use std::time::{Duration, Instant};

use eframe::egui;
use openck_plugins::GlobalId;
use openck_session::{NavHow, Result, Session};

use crate::commands::Job;
use crate::i18n::tl;
use crate::{dock, look};

/// How long the window may hold the frame; one cell is always done.
const SLICE: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Generate,
    Check,
    Finalize,
    Islands,
    RemoveAuto,
    Remove,
    Heights,
    Tints,
    Bounds,
    Textures,
    Normals,
}

impl Step {
    /// Over forms, not over cells.
    fn forms(self) -> bool {
        matches!(self, Step::Tints | Step::Bounds | Step::Textures)
    }
}

/// The buttons of the Region Editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RegionJob {
    Generate,
    RemoveAuto,
    Remove,
    Finalize,
}

struct Line {
    cell: GlobalId,
    text: String,
    wrong: bool,
}

pub enum JobAct {
    /// The plugin has been changed and nothing more is being done.
    Changed,
    View(GlobalId),
}

pub struct JobWin {
    pub open: bool,
    title: &'static str,
    step: Step,
    how: NavHow,
    cells: Vec<GlobalId>,
    done: usize,
    running: bool,
    /// Something has been changed since the last [`JobAct::Changed`].
    dirty: bool,
    lines: Vec<Line>,
}

/// The editor ID of a cell, or its place in the world.
fn name(s: &Session, g: GlobalId) -> String {
    let Some(c) = s.world().and_then(|w| w.cells.get(&g)) else {
        let edid = s.editor_id(g);
        return if edid.is_empty() { g.to_string() } else { format!("{edid} ({g})") };
    };
    let place = match c.kind {
        openck_world::CellKind::Exterior { world, x, y } => format!("{} ({x}, {y})", s.editor_id(world)),
        _ => g.to_string(),
    };
    if c.edid.is_empty() { place } else { format!("{} — {place}", c.edid) }
}

impl JobWin {
    /// `world` and `cell`: those the Render Window shows.
    pub fn new(s: &mut Session, job: Job, world: Option<GlobalId>, cell: Option<GlobalId>) -> Result<JobWin> {
        let of_world = |s: &mut Session, own: bool| match world {
            Some(w) => s.nav_cells(Some(w), own),
            None => Ok(Vec::new()),
        };
        let everywhere = |s: &mut Session, own: bool| -> Result<Vec<GlobalId>> {
            s.build_world()?;
            let worlds: Vec<GlobalId> = s.world().map(|w| w.worlds.keys().copied().collect()).unwrap_or_default();
            let mut all = s.nav_cells(None, own)?;
            for w in worlds {
                all.extend(s.nav_cells(Some(w), own)?);
            }
            Ok(all)
        };
        let (step, cells) = match job {
            Job::GenerateWorld => (Step::Generate, world.map_or(Ok(Vec::new()), |w| s.nav_bare_cells(w))?),
            Job::CheckWorld => (Step::Check, of_world(s, false)?),
            Job::FinalizeWorld => (Step::Finalize, of_world(s, true)?),
            Job::ForceWorld => (Step::Finalize, of_world(s, false)?),
            Job::FinalizeInteriors => (Step::Finalize, s.nav_cells(None, true)?),
            Job::ForceAll => (Step::Finalize, everywhere(s, false)?),
            Job::Islands => (Step::Islands, everywhere(s, true)?),
            Job::HeightsCell => (Step::Heights, cell.into_iter().collect()),
            Job::HeightsWorld => (Step::Heights, world.map_or(Ok(Vec::new()), |w| s.max_height_cells(w))?),
            Job::Tints => (Step::Tints, s.tint_targets()),
            Job::Bounds => (Step::Bounds, s.bound_targets()),
            Job::Textures => (Step::Textures, s.texture_targets()),
            Job::Normals => (Step::Normals, s.land_targets()?),
            Job::HeightsAll => {
                s.build_world()?;
                let mut worlds: Vec<GlobalId> = s.world().map(|w| w.worlds.keys().copied().collect()).unwrap_or_default();
                worlds.sort_unstable();
                let mut all = Vec::new();
                for w in worlds {
                    all.extend(s.max_height_cells(w)?);
                }
                (Step::Heights, all)
            }
        };
        Ok(JobWin::of(s, crate::commands::label(crate::commands::Cmd::Job(job)), step, cells))
    }

    /// For the cells of a region.
    pub fn region(s: &mut Session, title: &'static str, job: RegionJob, region: GlobalId) -> Result<JobWin> {
        let mut cells = s.region_cells(region)?;
        cells.retain(|c| {
            let have = s.scene_navmeshes(*c);
            match job {
                RegionJob::Generate => have.is_empty(),
                RegionJob::RemoveAuto => have.iter().any(|m| s.is_auto(m.form)),
                RegionJob::Remove | RegionJob::Finalize => !have.is_empty(),
            }
        });
        let step = match job {
            RegionJob::Generate => Step::Generate,
            RegionJob::RemoveAuto => Step::RemoveAuto,
            RegionJob::Remove => Step::Remove,
            RegionJob::Finalize => Step::Finalize,
        };
        Ok(JobWin::of(s, title, step, cells))
    }

    fn of(s: &Session, title: &'static str, step: Step, cells: Vec<GlobalId>) -> JobWin {
        JobWin { open: true, title, step, how: s.nav_settings(), cells, done: 0, running: false, dirty: false, lines: Vec::new() }
    }

    fn one(&mut self, s: &mut Session, cell: GlobalId) {
        let before = s.history.can_undo();
        let say = |parts: &[(&'static str, usize)]| -> Option<String> {
            let some: Vec<String> = parts.iter().filter(|p| p.1 > 0).map(|(t, n)| format!("{}: {n}", tl(t))).collect();
            (!some.is_empty()).then(|| some.join(", "))
        };
        let made = match self.step {
            Step::Generate => s.nav_generate(cell, &self.how, true).map(|d| say(&[("Triangles made", d.value.triangles), ("Portals made", d.value.portals), ("doors joined", d.value.doors), ("Not reached in plugins after this one", d.unreached)])),
            Step::Check => s.nav_unfinished(cell).map(|(a, b)| say(&[("Portals to make", a), ("Portals to remove", b)])),
            Step::Finalize => s.nav_finalize(cell).map(|d| {
                let f = d.value;
                say(&[("Portals made", f.linked), ("removed", f.unlinked), ("doors without a triangle", f.lost_doors), ("Not reached in plugins after this one", d.unreached)])
            }),
            Step::Islands => s.nav_islands(cell).map(|d| say(&[("Triangles of islands removed", d.value)])),
            Step::Heights => s.max_heights(cell).and_then(|(up, down)| {
                // The last cell of a world: its own rough numbers. One cell alone leaves them be.
                let of = |s: &Session, c: GlobalId| match s.world()?.cells.get(&c)?.kind {
                    openck_world::CellKind::Exterior { world, .. } => Some(world),
                    _ => None,
                };
                let world = of(s, cell);
                let next = self.cells.get(self.done + 1).and_then(|c| of(s, *c));
                if let Some(w) = world.filter(|w| self.cells.len() > 1 && next != Some(*w)) {
                    s.max_heights_world(w)?;
                }
                Ok(say(&[("Squares higher", up), ("Squares lower", down)]))
            }),
            Step::Tints => s.update_tint(cell).map(|done| done.then(|| tl("Colour changed").to_string())),
            Step::Bounds => s.update_bounds(cell).map(|done| done.then(|| tl("Bounds computed").to_string())),
            Step::Textures => s.update_textures(cell).map(|done| done.then(|| tl("Texture list updated").to_string())),
            Step::Normals => s.update_normals(cell).map(|n| say(&[("Landscapes changed", n)])),
            Step::RemoveAuto | Step::Remove => s.nav_remove(cell, self.step == Step::RemoveAuto).map(|_| Some(tl("Navmesh removed").to_string())),
        };
        self.dirty |= self.step != Step::Check && (made.is_ok() || before != s.history.can_undo());
        match made {
            Ok(None) => {}
            Ok(Some(text)) => self.lines.push(Line { cell, text, wrong: false }),
            Err(e) => self.lines.push(Line { cell, text: e.to_string(), wrong: true }),
        }
    }

    /// Do what fits into a frame.
    fn go_on(&mut self, s: &mut Session) {
        let at = Instant::now();
        while self.running {
            match self.cells.get(self.done).copied() {
                Some(c) => {
                    self.one(s, c);
                    self.done += 1;
                }
                None => self.running = false,
            }
            if at.elapsed() > SLICE {
                break;
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &mut Session) -> Option<JobAct> {
        if self.running {
            self.go_on(s);
            ctx.request_repaint();
        }
        let mut act = None;
        let mut open = self.open;
        dock::window(ctx, tl(self.title)).id(egui::Id::new("nav_job")).open(&mut open).default_size([620.0, 420.0]).resizable(true).show(ctx, |ui| {
            let all = self.cells.len();
            ui.label(format!("{}: {all}", tl(if self.step.forms() { "Forms" } else { "Cells" })));
            if self.step != Step::Check {
                ui.label(tl(if self.step.forms() { "Every form is a step of its own in the undo history" } else { "Every cell is a step of its own in the undo history" }));
            }
            if self.step == Step::Generate && self.done == 0 && !self.running {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.how.own, false, tl("Recast-Based Generation"));
                    ui.radio_value(&mut self.how.own, true, tl("Havok-Based Generation"));
                });
                crate::render_window::generation_fields(ui, &mut self.how);
                ui.separator();
            }
            ui.horizontal(|ui| {
                let label = if self.running { "Stop" } else { "Start" };
                if ui.add_enabled(self.done < all, egui::Button::new(tl(label))).clicked() {
                    self.running = !self.running;
                }
                ui.add(egui::ProgressBar::new(self.done as f32 / all.max(1) as f32).text(format!("{} / {all}", self.done)));
            });
            ui.separator();
            if self.done == all && self.lines.is_empty() {
                ui.label(tl("Nothing found"));
            }
            let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
            look::list(ui, h);
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, self.lines.len(), |ui, rows| {
                for l in &self.lines[rows] {
                    let text = egui::RichText::new(format!("{}: {}", name(s, l.cell), l.text));
                    let text = if l.wrong { text.color(ui.visuals().error_fg_color) } else { text };
                    if ui.add(egui::Label::new(text).truncate().selectable(false).sense(egui::Sense::click())).double_clicked() && !self.step.forms() {
                        act = Some(JobAct::View(l.cell));
                    }
                }
            });
        });
        self.open = open;
        if self.dirty && (!self.running || !self.open) {
            self.dirty = false;
            return Some(JobAct::Changed);
        }
        act
    }
}
