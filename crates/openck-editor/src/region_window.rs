//! The Region Editor (World → Regions…, docs/ck/region-editor.md): the CK's dialog 250 — the regions of a world, the tabs
//! of the chosen one, and the map its areas are drawn on. A region is edited apart from the plugin and written with
//! "Apply" or when another one is chosen, as one undo step.

use std::collections::HashMap;

use eframe::egui::{self, Color32, DragValue, Key, PointerButton, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::region::objects::{NO_PARENT, Object, flag};
use openck_session::region::{Area, Grass, Sound, Weather, data_kind};
use openck_session::{RegionData, RegionForm, RegionPart, RegionRow, RowState, Session};

use crate::batch::{Choices, form_combo, forms};
use crate::look;
use crate::i18n::tl;
use crate::nav_jobs::RegionJob;
use crate::tools::WARN;

const CELL: f32 = 4096.0;
/// How near the pointer must be to a point or a border, in screen points.
const NEAR: f32 = 7.0;
/// The falloff of a new area.
const FALLOFF: u32 = 1024;
/// How many edits undo keeps.
const KEEP: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    General,
    Objects,
    ObjectsMore,
    Weather,
    Map,
    Land,
    Grass,
    Sound,
}

const TABS: [(Tab, &str, u32); 8] = [
    (Tab::General, "General", 0),
    (Tab::Objects, "Objects", data_kind::OBJECTS),
    (Tab::ObjectsMore, "Objects (more)", data_kind::OBJECTS),
    (Tab::Weather, "Weather", data_kind::WEATHER),
    (Tab::Map, "Map", data_kind::MAP),
    (Tab::Land, "Landscape", data_kind::LAND),
    (Tab::Grass, "Grass", data_kind::GRASS),
    (Tab::Sound, "Sound", data_kind::SOUND),
];

/// Data View: the regions with the data are drawn. 0 is for those without any.
const VIEW: [(u32, &str); 7] = [
    (data_kind::OBJECTS, "Objects"),
    (data_kind::WEATHER, "Weather"),
    (data_kind::MAP, "Map"),
    (data_kind::LAND, "Landscape"),
    (data_kind::GRASS, "Grass"),
    (data_kind::SOUND, "Sound"),
    (0, "No Data"),
];

/// Weathers a sound plays in, by the bits of its flags.
const WHEN: [&str; 4] = ["Pleasant", "Cloudy", "Rainy", "Snowy"];

/// What the pointer does on the map.
#[derive(Clone, Debug, PartialEq)]
enum Hand {
    Free,
    /// A new area, point by point.
    Draw(Vec<[f32; 2]>),
    /// A point follows the pointer. `from` is where the button went down on the screen, `old` is for the right button.
    Point { area: usize, point: usize, from: Pos2, old: Vec<Area> },
    /// An area follows the pointer.
    Area { area: usize, last: [f32; 2], old: Vec<Area> },
}

/// What the menu of the map was opened over.
#[derive(Default)]
struct Under {
    regions: Vec<GlobalId>,
    areas: Vec<usize>,
    at: [f32; 2],
}

#[derive(Default)]
pub struct RegionOut {
    /// The plugin was changed.
    pub changed: bool,
    pub status: Option<String>,
    /// Do this with the navmesh of a region's cells.
    pub navmesh: Option<(&'static str, RegionJob, GlobalId)>,
    pub error: Option<String>,
    /// Show the record of a region as a list of fields.
    pub fields: Option<GlobalId>,
}

pub struct RegionWin {
    pub open: bool,
    /// The region to go to: one that was opened elsewhere.
    pub go: Option<GlobalId>,
    /// The pointer is over the map: undo is for it.
    pub hot: bool,
    /// What to begin with: the editor ID of the world, then after `/` of a region and the number of its tab.
    wanted: String,
    /// The generation of the session the lists were read at.
    read: Option<u64>,
    worlds: Choices,
    world: Option<GlobalId>,
    cells: Vec<[i32; 2]>,
    rows: Vec<RegionRow>,
    form: Option<RegionForm>,
    /// The form as it is in the plugin; `None` for a new one.
    saved: Option<RegionForm>,
    /// The form at the end of the last edit.
    kept: Option<RegionForm>,
    undo: Vec<RegionForm>,
    redo: Vec<RegionForm>,
    /// Data switched off since the region was opened: it comes back as it was.
    off: HashMap<u32, RegionData>,
    tab: Tab,
    view: [bool; 7],
    object: usize,
    add: HashMap<u8, GlobalId>,
    source: Option<GlobalId>,
    lists: HashMap<&'static str, Choices>,
    hand: Hand,
    under: Under,
    /// Screen points in a unit of the world; 0 to fit.
    zoom: f32,
    middle: Vec2,
    /// A question before something that cannot be taken back in the window.
    sure: Option<Sure>,
}

#[derive(Clone, Copy, PartialEq)]
enum Sure {
    /// Whether the region has placed objects.
    Delete(bool),
    Generate,
    Obliterate,
    /// The areas were changed, and there are objects placed by the old ones.
    Changing,
}

/// The CK takes the time as well.
fn seed() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs() as u32)
}

/// The distance from `p` to the segment `ab`.
fn away(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let len = d[0] * d[0] + d[1] * d[1];
    let t = if len > 0.0 { ((q[0] * d[0] + q[1] * d[1]) / len).clamp(0.0, 1.0) } else { 0.0 };
    (q[0] - t * d[0]).hypot(q[1] - t * d[1])
}

/// The nearest point of the areas within `reach`.
fn point_at(areas: &[Area], p: [f32; 2], reach: f32) -> Option<(usize, usize)> {
    let all = areas.iter().enumerate().flat_map(|(i, a)| a.points().iter().enumerate().map(move |(k, q)| (i, k, (q[0] - p[0]).hypot(q[1] - p[1]))));
    all.filter(|x| x.2 <= reach).min_by(|a, b| a.2.total_cmp(&b.2)).map(|(i, k, _)| (i, k))
}

/// The nearest border within `reach`: the area and the place in it for a new point.
fn border_at(areas: &[Area], p: [f32; 2], reach: f32) -> Option<(usize, usize)> {
    let all = areas.iter().enumerate().flat_map(|(i, a)| {
        let q = a.points();
        (0..q.len()).map(move |k| (i, k + 1, away(p, q[k], q[(k + 1) % q.len()])))
    });
    all.filter(|x| x.2 <= reach).min_by(|a, b| a.2.total_cmp(&b.2)).map(|(i, k, _)| (i, k))
}

fn shift(a: &mut Area, by: [f32; 2]) {
    a.points.iter_mut().flatten().for_each(|p| *p = [p[0] + by[0], p[1] + by[1]]);
}

fn paint(c: Option<[u8; 3]>) -> Color32 {
    c.map_or(Color32::from_gray(150), |[r, g, b]| Color32::from_rgb(r, g, b))
}

/// The switch, the priority and Override over every tab but General. Returns whether the data is on.
fn head(ui: &mut egui::Ui, form: &mut RegionForm, off: &mut HashMap<u32, RegionData>, kind: u32) -> bool {
    let mut on = form.part(kind).is_some();
    ui.horizontal(|ui| {
        if ui.checkbox(&mut on, tl("Enable this type of data")).changed() {
            if on {
                form.enable(off.remove(&kind).unwrap_or_else(|| RegionData::new(kind)));
            } else if let Some(d) = form.disable(kind) {
                off.insert(kind, d);
            }
        }
        if let Some(d) = form.part_mut(kind) {
            ui.add_space(24.0);
            ui.label(tl("Priority"));
            ui.add(DragValue::new(&mut d.priority).range(0..=100));
            ui.checkbox(&mut d.overrides, tl("Override"));
        }
    });
    ui.add_space(2.0);
    on
}

impl RegionWin {
    pub fn new(world: &str) -> RegionWin {
        RegionWin {
            open: true,
            go: None,
            hot: false,
            wanted: if world.is_empty() { "Tamriel".into() } else { world.into() },
            read: None,
            worlds: Vec::new(),
            world: None,
            cells: Vec::new(),
            rows: Vec::new(),
            form: None,
            saved: None,
            kept: None,
            undo: Vec::new(),
            redo: Vec::new(),
            off: HashMap::new(),
            tab: Tab::General,
            view: [true; 7],
            object: 0,
            add: HashMap::new(),
            source: None,
            lists: HashMap::new(),
            hand: Hand::Free,
            under: Under::default(),
            zoom: 0.0,
            middle: Vec2::ZERO,
            sure: None,
        }
    }

    pub fn edited(&self) -> bool {
        self.form != self.saved
    }

    pub fn title(&self) -> String {
        let name = self.form.as_ref().map(|f| f.edid.as_str()).unwrap_or_default();
        format!("{}{}{name}{}", tl("Region Editor"), if name.is_empty() { "" } else { " — " }, if self.edited() { " *" } else { "" })
    }

    /// Undo and redo of what is not in the plugin yet; `false` if there is nothing of the kind.
    pub fn turn(&mut self, redo: bool) -> bool {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(f) = from.pop() else { return false };
        if let Some(now) = self.form.replace(f) {
            to.push(now);
        }
        self.kept = self.form.clone();
        self.hand = Hand::Free;
        true
    }

    /// Remember an edit that is over: nothing is held or typed in.
    fn keep(&mut self, busy: bool) {
        if busy || self.hand != Hand::Free || self.form == self.kept {
            return;
        }
        if let Some(old) = std::mem::replace(&mut self.kept, self.form.clone()) {
            self.undo.push(old);
            let extra = self.undo.len().saturating_sub(KEEP);
            self.undo.drain(..extra);
        }
        self.redo.clear();
    }

    fn put(&mut self, form: Option<RegionForm>, saved: bool) {
        self.saved = if saved { form.clone() } else { None };
        self.kept = form.clone();
        self.form = form;
        self.undo.clear();
        self.redo.clear();
        self.off.clear();
        self.object = 0;
        self.hand = Hand::Free;
        self.sure = None;
    }

    fn choose(&mut self, s: &Session, g: Option<GlobalId>, out: &mut RegionOut) {
        match g.map(|g| s.region_form(g)).transpose() {
            Ok(f) => self.put(f, true),
            Err(e) => out.error = Some(e.to_string()),
        }
    }

    /// Read the lists again after the session has changed; an edited region stays as it is in the window.
    fn reread(&mut self, s: &mut Session, generation: u64, out: &mut RegionOut) {
        if self.read == Some(generation) {
            return;
        }
        let first = self.read.is_none();
        self.read = Some(generation);
        self.lists.clear();
        self.worlds = forms(s, &[Sig(*b"WRLD")]);
        if first {
            let world = self.wanted.split('/').next().unwrap_or_default();
            self.world = self.worlds.iter().find(|w| w.1.eq_ignore_ascii_case(world)).or(self.worlds.first()).map(|w| w.0);
        }
        self.rows = s.region_rows();
        if first {
            let wanted = self.wanted.clone();
            let mut rest = wanted.split('/').skip(1);
            let g = rest.next().and_then(|n| self.rows.iter().find(|r| r.edid.eq_ignore_ascii_case(n))).map(|r| r.form);
            if g.is_some() {
                self.choose(s, g, out);
            }
            if let Some(t) = rest.next().and_then(|n| TABS.get(n.parse::<usize>().ok()?)) {
                self.tab = t.0;
            }
        }
        if let Err(e) = s.build_world() {
            out.error = Some(e.to_string());
        }
        self.read_cells(s);
        if !self.edited()
            && let Some(g) = self.form.as_ref().and_then(|f| f.form)
        {
            let there = self.rows.iter().any(|r| r.form == g);
            self.choose(s, there.then_some(g), out);
        }
    }

    fn read_cells(&mut self, s: &Session) {
        self.cells = s.cell_rows(self.world).iter().filter_map(|c| c.grid()).map(|(x, y)| [x, y]).collect();
    }

    /// [`RegionWin::save`], but first the CK's question if the region has placed objects and its cells change: `false`
    /// until there is an answer.
    pub fn save_asking(&mut self, s: &mut Session, out: &mut RegionOut) -> bool {
        if let (Some(f), Some(old)) = (&self.form, &self.saved)
            && let Some(g) = f.form
            && old.part(data_kind::OBJECTS).is_some()
            && (f.areas != old.areas || f.world != old.world || f.part(data_kind::OBJECTS).is_none())
            && s.region_generated(g).is_ok_and(|v| !v.is_empty())
        {
            self.sure = Some(Sure::Changing);
            return false;
        }
        self.save(s, out)
    }

    /// Write the region if it was edited; `false` if it could not be written.
    pub fn save(&mut self, s: &mut Session, out: &mut RegionOut) -> bool {
        self.write(s, out, false)
    }

    fn write(&mut self, s: &mut Session, out: &mut RegionOut, clear: bool) -> bool {
        if matches!(self.hand, Hand::Draw(_)) {
            self.hand = Hand::Free;
        }
        let Some(f) = self.form.as_ref().filter(|_| self.edited()) else { return true };
        match if clear { s.region_save_clearing(f, seed()) } else { s.region_save(f) } {
            Ok(done) => {
                out.changed = true;
                out.status = Some(format!(
                    "{}: {}, {}: +{} −{}, {}: {}",
                    tl("Region"),
                    f.edid,
                    tl("cells"),
                    done.added,
                    done.removed,
                    tl("new cells"),
                    done.created
                ));
                self.choose(s, Some(done.form), out);
                true
            }
            Err(e) => {
                out.error = Some(e.to_string());
                false
            }
        }
    }

    fn open_region(&mut self, s: &mut Session, g: GlobalId, out: &mut RegionOut) {
        if self.form.as_ref().and_then(|f| f.form) != Some(g) && self.save_asking(s, out) {
            self.choose(s, Some(g), out);
        }
    }

    fn go_to(&mut self, s: &mut Session, g: GlobalId, out: &mut RegionOut) {
        self.open_region(s, g, out);
        // A region that could not be written stays, and its world too.
        let there = self.form.as_ref().and_then(|f| f.form) == Some(g);
        if let Some(world) = self.rows.iter().find(|r| r.form == g).filter(|_| there).map(|r| r.world)
            && world != self.world
        {
            self.world = world;
            self.zoom = 0.0;
            self.read_cells(s);
        }
    }

    fn new_region(&mut self, s: &mut Session, out: &mut RegionOut) {
        if !self.save_asking(s, out) {
            return;
        }
        let edid = (1..).map(|i| format!("NewRegion{i:02}")).find(|n| !self.rows.iter().any(|r| r.edid.eq_ignore_ascii_case(n))).unwrap_or_default();
        // A colour that is seen on the map and differs from the last one.
        let n = self.rows.len() as u32;
        let color = [n.wrapping_mul(97), n.wrapping_mul(57) + 80, n.wrapping_mul(193) + 160].map(|v| 64 + (v % 176) as u8);
        self.put(Some(RegionForm::new(self.world, edid, color)), false);
        self.tab = Tab::General;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &mut Session, generation: u64) -> RegionOut {
        let mut out = RegionOut::default();
        self.reread(s, generation, &mut out);
        if let Some(g) = self.go.take() {
            self.go_to(s, g, &mut out);
        }
        let whole = ui.available_rect_before_wrap();
        egui::SidePanel::left("region_list").resizable(true).default_width(236.0).width_range(180.0..=420.0).show_inside(ui, |ui| self.list(ui, s, &mut out));
        egui::TopBottomPanel::top("region_tabs").resizable(true).default_height(262.0).height_range(120.0..=520.0).show_inside(ui, |ui| {
            self.tabs(ui, s, &mut out);
            ui.expand_to_include_rect(ui.max_rect());
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| self.canvas(ui, s, &mut out));
        ui.expand_to_include_rect(whole);
        let busy = ui.input(|i| i.pointer.any_down()) || ui.ctx().wants_keyboard_input();
        self.keep(busy);
        out
    }

    fn list(&mut self, ui: &mut egui::Ui, s: &mut Session, out: &mut RegionOut) {
        let mut world = self.world;
        if let Some(w) = form_combo(ui, "region_world", s, self.world, &self.worlds) {
            world = w;
        }
        if world != self.world && self.save_asking(s, out) {
            self.world = world;
            self.zoom = 0.0;
            self.put(None, true);
            self.read_cells(s);
        }
        ui.horizontal(|ui| {
            if ui.button(tl("New")).clicked() {
                self.new_region(s, out);
            }
            let there = self.form.as_ref().is_some_and(|f| f.form.is_none() || f.form.is_some_and(|g| s.state_of(g) != RowState::Untouched));
            let b = ui.add_enabled(there, egui::Button::new(tl("Delete")));
            if b.on_disabled_hover_text(tl("The region is not in the active plugin")).clicked() {
                let placed = self.form.as_ref().and_then(|f| f.form).is_some_and(|g| s.region_generated(g).is_ok_and(|v| !v.is_empty()));
                self.sure = Some(Sure::Delete(placed));
            }
            let record = self.form.as_ref().and_then(|f| f.form);
            if ui.add_enabled(record.is_some(), egui::Button::new(tl("All Fields"))).clicked() && self.save_asking(s, out) {
                out.fields = record;
            }
        });
        let current = self.form.as_ref().and_then(|f| f.form);
        let rows: Vec<usize> = (0..self.rows.len()).filter(|&i| self.rows[i].world == self.world).collect();
        let mut pick = None;
        let bottom = 232.0;
        let high = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        look::short_list(ui, 0.0, |ui| egui::ScrollArea::vertical().max_height((ui.available_height() - bottom).max(80.0)).auto_shrink(false).show_rows(ui, high, rows.len(), |ui, range| {
            for &i in &rows[range] {
                let r = &self.rows[i];
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, paint(r.color));
                    let mark = match (r.deleted, r.state) {
                        (true, _) => "D - ",
                        (_, RowState::Untouched) => "",
                        _ => "* ",
                    };
                    if look::row(ui, current == Some(r.form), format!("{mark}{}", r.edid)).clicked() {
                        pick = Some(r.form);
                    }
                });
            }
        }));
        if let Some(g) = pick {
            self.open_region(s, g, out);
        }
        ui.separator();
        ui.label(RichText::new(tl("Data View")).strong());
        for (on, (_, name)) in self.view.iter_mut().zip(VIEW) {
            ui.checkbox(on, tl(name));
        }
        ui.horizontal(|ui| {
            if ui.button(tl("View All")).clicked() {
                self.view = [true; 7];
            }
            if ui.button(tl("View None")).clicked() {
                self.view = [false; 7];
            }
        });
    }

    fn tabs(&mut self, ui: &mut egui::Ui, s: &mut Session, out: &mut RegionOut) {
        let Some(form) = &self.form else {
            ui.centered_and_justified(|ui| ui.label(RichText::new(tl("Choose a region in the list or make a new one")).weak()));
            return;
        };
        // A dot: the region has this data.
        let names = TABS.map(|(_, name, kind)| format!("{}{}", tl(name), if form.part(kind).is_some() { " •" } else { "" }));
        let mut at = TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0);
        look::tab_row(ui, &names, &mut at);
        self.tab = TABS[at].0;
        ui.horizontal(|ui| {
            let edited = self.edited();
            if ui.add_enabled(edited, egui::Button::new(tl("Apply"))).clicked() {
                self.save_asking(s, out);
            }
            if ui.add_enabled(edited, egui::Button::new(tl("Revert"))).clicked() {
                let old = self.saved.clone();
                self.put(old, true);
            }
            match self.sure {
                Some(Sure::Delete(placed)) => {
                    ui.label(RichText::new(tl("Delete the region from the plugin?")).color(WARN));
                    if ui.button(tl("Yes")).clicked() {
                        self.delete(s, out, false);
                    }
                    if placed && ui.button(tl("Yes, with the objects it placed")).clicked() {
                        self.delete(s, out, true);
                    }
                    if ui.button(tl("No")).clicked() {
                        self.sure = None;
                    }
                }
                Some(Sure::Generate) => {
                    ui.label(RichText::new(tl("Generation takes time on a large area. Continue?")).color(WARN));
                    if ui.button(tl("Yes")).clicked() {
                        self.generate(s, out);
                    }
                    if ui.button(tl("No")).clicked() {
                        self.sure = None;
                    }
                }
                Some(Sure::Obliterate) => {
                    ui.label(RichText::new(tl("Remove the objects placed by regions in the cells of this one?")).color(WARN));
                    if ui.button(tl("Yes")).clicked() {
                        self.obliterate(s, out);
                    }
                    if ui.button(tl("No")).clicked() {
                        self.sure = None;
                    }
                }
                Some(Sure::Changing) => {
                    let label = ui.label(RichText::new(tl("Would you like to clear out the objects that were generated by this region?")).color(WARN));
                    label.on_hover_text(tl("The other regions of these cells place theirs anew"));
                    for (name, clear) in [("Yes", true), ("No", false)] {
                        if ui.button(tl(name)).clicked() {
                            self.sure = None;
                            self.write(s, out, clear);
                        }
                    }
                    if ui.button(tl("Cancel")).clicked() {
                        self.sure = None;
                    }
                }
                None => {}
            }
        });
        ui.add_space(2.0);
        let tab = self.tab;
        egui::ScrollArea::both().id_salt(("region_tab", tab as u8)).auto_shrink(false).show(ui, |ui| match tab {
            Tab::General => self.general(ui, s, out),
            Tab::Objects | Tab::ObjectsMore => self.objects(ui, s),
            Tab::Weather => self.weather(ui, s),
            Tab::Sound => self.sound(ui, s),
            Tab::Map | Tab::Land => self.simple(ui),
            Tab::Grass => self.grass(ui, s),
        });
    }

    /// The region and its mark in the XCLR of the cells.
    fn delete(&mut self, s: &mut Session, out: &mut RegionOut, clear: bool) {
        self.sure = None;
        let Some(g) = self.form.as_ref().and_then(|f| f.form) else {
            self.put(None, true);
            return;
        };
        match if clear { s.region_delete_clearing(g, seed()) } else { s.region_delete(g) } {
            Ok(()) => {
                out.changed = true;
                self.put(None, true);
                // An override goes back to the master's version.
                if s.region_form(g).is_ok() {
                    self.choose(s, Some(g), out);
                }
            }
            Err(e) => out.error = Some(e.to_string()),
        }
    }

    fn obliterate(&mut self, s: &mut Session, out: &mut RegionOut) {
        self.sure = None;
        let Some(g) = self.form.as_ref().and_then(|f| f.form) else { return };
        match s.region_obliterate(g) {
            Ok(n) => {
                out.changed = n > 0;
                out.status = Some(format!("{}: {n}", tl("Objects removed")));
            }
            Err(e) => out.error = Some(e.to_string()),
        }
    }

    fn generate(&mut self, s: &mut Session, out: &mut RegionOut) {
        self.sure = None;
        if !self.save_asking(s, out) {
            return;
        }
        let Some(g) = self.form.as_ref().and_then(|f| f.form) else { return };
        match s.region_generate(g, seed()) {
            Ok(v) => {
                out.changed = true;
                out.status = Some(format!("{}: {}", tl("Objects placed"), v.len()));
            }
            Err(e) => out.error = Some(e.to_string()),
        }
    }

    fn general(&mut self, ui: &mut egui::Ui, s: &mut Session, out: &mut RegionOut) {
        let Some(f) = &mut self.form else { return };
        egui::Grid::new("region_general").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(tl("Region Name"));
            ui.add(egui::TextEdit::singleline(&mut f.edid).desired_width(260.0));
            ui.end_row();

            ui.label(tl("Map Color"));
            ui.horizontal(|ui| {
                let mut c = f.color.unwrap_or_default();
                if ui.color_edit_button_srgb(&mut c).changed() {
                    f.color = (c != [0; 3]).then_some(c);
                }
                let mut none = f.color.is_none();
                if ui.checkbox(&mut none, tl("No Color")).changed() {
                    f.color = if none { None } else { Some([255; 3]) };
                }
            });
            ui.end_row();

            ui.label(tl("Edge Fall-off (World Units)"));
            let first = f.areas.first().map(|a| a.falloff);
            let mixed = f.areas.iter().any(|a| Some(a.falloff) != first);
            ui.horizontal(|ui| {
                let mut v = first.unwrap_or(FALLOFF);
                if ui.add_enabled(first.is_some(), DragValue::new(&mut v).speed(16.0).range(0..=1_000_000)).changed() {
                    f.areas.iter_mut().for_each(|a| a.falloff = v);
                }
                if mixed {
                    ui.label(RichText::new(tl("the areas differ; a change sets them all")).weak());
                }
            });
            ui.end_row();

            ui.label("");
            ui.checkbox(&mut f.border, tl("Border Region"));
            ui.end_row();

            ui.label(tl("Areas"));
            let points: usize = f.areas.iter().map(|a| a.points().len()).sum();
            ui.label(format!("{} ({}: {points})", f.areas.len(), tl("points")));
            ui.end_row();
        });
        ui.add_space(4.0);
        let mut asked = None;
        ui.horizontal_wrapped(|ui| {
            for (b, job) in [
                ("Auto Generate Navmesh for this Region", RegionJob::Generate),
                ("Remove Auto Navmesh for this Region", RegionJob::RemoveAuto),
                ("Remove ALL Navmesh for this Region", RegionJob::Remove),
                ("Finalize Navmesh for this Region", RegionJob::Finalize),
            ] {
                if ui.button(tl(b)).clicked() {
                    asked = Some((b, job));
                }
            }
        });
        // By the areas as they are now, so the region goes into the plugin first.
        if let Some((title, job)) = asked
            && self.save_asking(s, out)
            && let Some(g) = self.form.as_ref().and_then(|f| f.form)
        {
            out.navmesh = Some((title, job, g));
        }
    }

    /// Map and Landscape.
    fn simple(&mut self, ui: &mut egui::Ui) {
        let Some(kind) = TABS.iter().find(|t| t.0 == self.tab).map(|t| t.2) else { return };
        let Some(f) = &mut self.form else { return };
        if !head(ui, f, &mut self.off, kind) {
            return;
        }
        match f.part_mut(kind).map(|d| &mut d.part) {
            Some(RegionPart::Map(t)) => _ = ui.horizontal(|ui| {
                ui.label(tl("Map Name"));
                ui.add(egui::TextEdit::singleline(t).desired_width(320.0));
            }),
            Some(RegionPart::Land(t)) => _ = ui.horizontal(|ui| {
                ui.label(tl("Icon"));
                ui.add(egui::TextEdit::singleline(t).desired_width(320.0));
            }),
            _ => _ = ui.label(RichText::new(tl("The game's files have no such data: it is kept as it is and not edited")).weak()),
        }
    }

    fn choices<'a>(lists: &'a mut HashMap<&'static str, Choices>, s: &mut Session, name: &'static str, sigs: &[Sig]) -> &'a Choices {
        lists.entry(name).or_insert_with(|| forms(s, sigs))
    }

    fn weather(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(f) = &mut self.form else { return };
        if !head(ui, f, &mut self.off, data_kind::WEATHER) {
            return;
        }
        let Some(RegionPart::Weather(rows)) = f.part_mut(data_kind::WEATHER).map(|d| &mut d.part) else { return };
        let Some(rows) = rows else {
            ui.label(tl("The rows did not parse and are kept as they are"));
            return;
        };
        ui.horizontal(|ui| {
            ui.label(tl("Weather Type"));
            let list = Self::choices(&mut self.lists, s, "weather", &[Sig(*b"WTHR")]);
            let cur = self.add.get(&0).copied();
            if let Some(g) = form_combo(ui, "region_weather_add", s, cur, list) {
                g.map(|g| self.add.insert(0, g));
            }
            let cur = self.add.get(&0).copied().filter(|g| !rows.iter().any(|r| r.weather == g.0));
            if ui.add_enabled(cur.is_some(), egui::Button::new(tl("Add"))).clicked()
                && let Some(g) = cur
            {
                rows.push(Weather { weather: g.0, chance: 0, global: 0 });
            }
        });
        let total: u32 = rows.iter().map(|r| r.chance).fold(0, u32::saturating_add);
        let mut gone = None;
        egui::Grid::new("region_weathers").num_columns(4).striped(true).show(ui, |ui| {
            for h in ["Weather", "Chance", "Global"] {
                ui.label(RichText::new(tl(h)).strong());
            }
            ui.end_row();
            for (i, r) in rows.iter_mut().enumerate() {
                ui.label(s.editor_id(GlobalId(r.weather)));
                ui.add(DragValue::new(&mut r.chance).range(0..=100));
                let list = Self::choices(&mut self.lists, s, "global", &[Sig(*b"GLOB")]);
                let cur = (r.global != 0).then_some(GlobalId(r.global));
                if let Some(g) = form_combo(ui, &format!("region_global{i}"), s, cur, list) {
                    r.global = g.map_or(0, |g| g.0);
                }
                if ui.button("✖").on_hover_text(tl("Remove")).clicked() {
                    gone = Some(i);
                }
                ui.end_row();
            }
        });
        gone.map(|i| rows.remove(i));
        // The game chooses by the shares; the sum of 100 is how Bethesda writes them.
        ui.label(RichText::new(format!("{}: {total}", tl("Sum of chances"))).weak());
    }

    /// Grass by the landscape's textures. One without a texture grows on any.
    fn grass(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(f) = &mut self.form else { return };
        if !head(ui, f, &mut self.off, data_kind::GRASS) {
            return;
        }
        let Some(RegionPart::Grass(rows)) = f.part_mut(data_kind::GRASS).map(|d| &mut d.part) else { return };
        let Some(rows) = rows else {
            ui.label(tl("The rows did not parse and are kept as they are"));
            return;
        };
        ui.horizontal(|ui| {
            ui.label(tl("Landscape Texture"));
            let list = Self::choices(&mut self.lists, s, "texture", &[Sig(*b"LTEX")]);
            if let Some(g) = form_combo(ui, "region_grass_texture", s, self.add.get(&3).copied(), list) {
                match g {
                    Some(g) => self.add.insert(3, g),
                    None => self.add.remove(&3),
                };
            }
            ui.label(tl("Grass"));
            let list = Self::choices(&mut self.lists, s, "grass", &[Sig(*b"GRAS")]);
            if let Some(Some(g)) = form_combo(ui, "region_grass_add", s, self.add.get(&4).copied(), list) {
                self.add.insert(4, g);
            }
            // One grass is once under a texture.
            let new = self.add.get(&4).map(|g| Grass { grass: g.0, texture: self.add.get(&3).map_or(0, |t| t.0) });
            let new = new.filter(|n| !rows.contains(n));
            if ui.add_enabled(new.is_some(), egui::Button::new(tl("Add"))).clicked()
                && let Some(n) = new
            {
                rows.push(n);
            }
        });
        let mut gone = None;
        egui::Grid::new("region_grasses").num_columns(8).striped(true).show(ui, |ui| {
            for h in ["Landscape Texture", "Grass", "Density", "Slope", "From the water", "Position Range", "Height Range", "Color Range"] {
                ui.label(RichText::new(tl(h)).strong());
            }
            ui.end_row();
            for (i, r) in rows.iter().enumerate() {
                ui.label(if r.texture == 0 { tl("any").to_string() } else { s.editor_id(GlobalId(r.texture)) });
                ui.label(s.editor_id(GlobalId(r.grass)));
                if let Some(d) = s.grass_data(GlobalId(r.grass)) {
                    ui.label(format!("{} %", d.density));
                    ui.label(format!("{}–{}°", d.min_slope, d.max_slope));
                    ui.label(d.from_water.to_string());
                    for v in [d.position_range, d.height_range, d.color_range] {
                        ui.label(format!("{v:.2}"));
                    }
                } else {
                    (0..6).for_each(|_| _ = ui.label("—"));
                }
                if ui.button("✖").on_hover_text(tl("Remove")).clicked() {
                    gone = Some(i);
                }
                ui.end_row();
            }
        });
        gone.map(|i| rows.remove(i));
        // The CK lists the grass of a texture under its row of the Objects tab, and nowhere else.
        let used: Vec<u32> = rows.iter().map(|r| r.texture).filter(|t| *t != 0).collect();
        let known: Vec<u32> = match f.part(data_kind::OBJECTS).map(|d| &d.part) {
            Some(RegionPart::Objects(Some(v))) => v.iter().map(|o| o.object).collect(),
            _ => Vec::new(),
        };
        if used.iter().any(|t| !known.contains(t)) {
            ui.label(RichText::new(tl("The CK shows the grass of a texture only if the texture is in the Objects list of the region")).weak());
        }
    }

    fn sound(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(f) = &mut self.form else { return };
        if !head(ui, f, &mut self.off, data_kind::SOUND) {
            return;
        }
        let Some(RegionPart::Sound { music, sounds }) = f.part_mut(data_kind::SOUND).map(|d| &mut d.part) else { return };
        ui.horizontal(|ui| {
            ui.label(tl("Music Type"));
            let list = Self::choices(&mut self.lists, s, "music", &[Sig(*b"MUSC")]);
            if let Some(g) = form_combo(ui, "region_music", s, *music, list) {
                *music = g;
            }
        });
        let Some(rows) = sounds else {
            ui.label(tl("The rows did not parse and are kept as they are"));
            return;
        };
        ui.horizontal(|ui| {
            ui.label(tl("Sound"));
            let list = Self::choices(&mut self.lists, s, "sound", &[Sig(*b"SNDR"), Sig(*b"SOUN")]);
            let cur = self.add.get(&1).copied();
            if let Some(g) = form_combo(ui, "region_sound_add", s, cur, list) {
                g.map(|g| self.add.insert(1, g));
            }
            let cur = self.add.get(&1).copied();
            if ui.add_enabled(cur.is_some(), egui::Button::new(tl("Add"))).clicked()
                && let Some(g) = cur
            {
                rows.push(Sound { sound: g.0, flags: 15, chance: 0.05 });
            }
        });
        let mut gone = None;
        egui::Grid::new("region_sounds").num_columns(7).striped(true).show(ui, |ui| {
            for h in ["Sound", "Chance"].iter().chain(&WHEN) {
                ui.label(RichText::new(tl(h)).strong());
            }
            ui.end_row();
            for (i, r) in rows.iter_mut().enumerate() {
                ui.label(s.editor_id(GlobalId(r.sound)));
                ui.add(DragValue::new(&mut r.chance).speed(0.005).range(0.0..=1.0).max_decimals(4));
                for bit in 0..WHEN.len() {
                    let mut on = r.flags >> bit & 1 != 0;
                    if ui.checkbox(&mut on, "").changed() {
                        r.flags ^= 1 << bit;
                    }
                }
                if ui.button("✖").on_hover_text(tl("Remove")).clicked() {
                    gone = Some(i);
                }
                ui.end_row();
            }
        });
        gone.map(|i| rows.remove(i));
    }

    fn objects(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let regions: Choices = self.rows.iter().filter(|r| r.kinds.contains(&data_kind::OBJECTS)).map(|r| (r.form, r.edid.clone())).collect();
        let Some(f) = &mut self.form else { return };
        if !head(ui, f, &mut self.off, data_kind::OBJECTS) {
            return;
        }
        let record = f.form.is_some();
        let Some(RegionPart::Objects(rows)) = f.part_mut(data_kind::OBJECTS).map(|d| &mut d.part) else { return };
        let Some(rows) = rows else {
            ui.label(tl("The rows did not parse and are kept as they are"));
            return;
        };
        self.object = self.object.min(rows.len().saturating_sub(1));
        ui.horizontal(|ui| {
            const KINDS: [Sig; 9] = [Sig(*b"STAT"), Sig(*b"TREE"), Sig(*b"FLOR"), Sig(*b"ACTI"), Sig(*b"MSTT"), Sig(*b"FURN"), Sig(*b"CONT"), Sig(*b"LIGH"), Sig(*b"LTEX")];
            let list = Self::choices(&mut self.lists, s, "objects", &KINDS);
            let cur = self.add.get(&2).copied();
            if let Some(g) = form_combo(ui, "region_object_add", s, cur, list) {
                g.map(|g| self.add.insert(2, g));
            }
            let cur = self.add.get(&2).copied();
            if ui.add_enabled(cur.is_some(), egui::Button::new(tl("Add"))).clicked()
                && let Some(g) = cur
            {
                rows.push(s.region_object(g));
                self.object = rows.len() - 1;
            }
            let child = ui.add_enabled(cur.is_some() && !rows.is_empty(), egui::Button::new(tl("Add as child")));
            if child.on_hover_text(tl("It is placed around the chosen object")).clicked()
                && let Some(g) = cur
            {
                rows.push(Object { parent: self.object as u16, ..s.region_object(g) });
                self.object = rows.len() - 1;
            }
        });
        let more = self.tab == Tab::ObjectsMore;
        let mut act = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(320.0);
                match rows.get_mut(self.object) {
                    Some(o) => object_fields(ui, s, o, more),
                    None => _ = ui.label(RichText::new(tl("No objects")).weak()),
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.label(RichText::new(tl("Generated Objects")).strong());
                ui.push_id("region_objects", |ui| {
                    TableBuilder::new(ui).striped(true).sense(Sense::click()).max_scroll_height(120.0).auto_shrink([true, true]).column(Column::exact(280.0)).body(|body| {
                        body.rows(18.0, rows.len(), |mut row| {
                            let i = row.index();
                            row.set_selected(i == self.object);
                            row.col(|ui| {
                                let deep = depth(rows, i);
                                ui.add_space(deep as f32 * 14.0);
                                ui.add(egui::Label::new(s.editor_id(GlobalId(rows[i].object))).selectable(false).truncate());
                            });
                            if row.response().clicked() {
                                act = Some(ObjectAct::Pick(i));
                            }
                        });
                    });
                });
                ui.horizontal(|ui| {
                    let some = !rows.is_empty();
                    for (name, a) in [("Up", ObjectAct::Up), ("Down", ObjectAct::Down), ("Remove", ObjectAct::Remove)] {
                        if ui.add_enabled(some, egui::Button::new(tl(name))).clicked() {
                            act = Some(a);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let can = !rows.is_empty() && self.sure.is_none();
                    if ui.add_enabled(can, egui::Button::new(tl("Generate Now"))).clicked() {
                        self.sure = Some(Sure::Generate);
                    }
                    if ui.add_enabled(record && self.sure.is_none(), egui::Button::new(tl("Obliterate Now"))).on_hover_text(tl("By the areas as they are in the plugin")).clicked() {
                        self.sure = Some(Sure::Obliterate);
                    }
                });
                ui.horizontal(|ui| {
                    if let Some(g) = form_combo(ui, "region_objects_from", s, self.source, &regions) {
                        self.source = g;
                    }
                    if ui.add_enabled(self.source.is_some(), egui::Button::new(tl("Copy Objects From Other Region"))).clicked()
                        && let Some(g) = self.source
                        && let Ok(other) = s.region_form(g)
                        && let Some(RegionPart::Objects(Some(v))) = other.part(data_kind::OBJECTS).map(|d| d.part.clone())
                    {
                        *rows = v;
                    }
                });
            });
        });
        match act {
            Some(ObjectAct::Pick(i)) => self.object = i,
            Some(ObjectAct::Up) => self.object = swap_rows(rows, self.object, false),
            Some(ObjectAct::Down) => self.object = swap_rows(rows, self.object, true),
            Some(ObjectAct::Remove) => remove_row(rows, self.object),
            None => {}
        }
    }

    /// The map: the grid of the cells, the regions, and the chosen one with its points.
    fn canvas(&mut self, ui: &mut egui::Ui, s: &mut Session, out: &mut RegionOut) {
        let (rect, resp) = ui.allocate_exact_size((ui.available_size() - Vec2::new(0.0, 20.0)).max(Vec2::splat(32.0)), Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 0.0, Color32::from_gray(24));
        if self.zoom <= 0.0 {
            self.fit(rect.size());
        }
        let hover = resp.hover_pos();
        self.hot = resp.contains_pointer() || self.hand != Hand::Free;
        let (wheel, delta) = ui.input(|i| (i.smooth_scroll_delta.y, i.pointer.delta()));
        if let Some(p) = hover
            && wheel != 0.0
        {
            let old = self.zoom;
            self.zoom = (old * (wheel / 240.0).exp()).clamp(1e-4, 0.5);
            let off = (p - rect.center()) * Vec2::new(1.0, -1.0);
            self.middle += off / old - off / self.zoom;
        }
        if resp.dragged_by(PointerButton::Middle) {
            self.middle -= delta * Vec2::new(1.0, -1.0) / self.zoom;
        }
        let (zoom, middle) = (self.zoom, self.middle);
        let to_screen = |p: [f32; 2]| rect.center() + (Vec2::from(p) - middle) * Vec2::new(zoom, -zoom);
        let to_map = |p: Pos2| <[f32; 2]>::from((p - rect.center()) * Vec2::new(1.0, -1.0) / zoom + middle);
        let at = ui.input(|i| i.pointer.latest_pos()).map(to_map);

        let mut mesh = egui::Mesh::default();
        for c in &self.cells {
            let r = Rect::from_two_pos(to_screen(c.map(|v| v as f32 * CELL)), to_screen(c.map(|v| (v + 1) as f32 * CELL)));
            if r.intersects(rect) {
                mesh.add_colored_rect(r, Color32::from_gray(38));
            }
        }
        painter.add(mesh);
        let every = [1, 2, 4, 8, 16, 32, 64].into_iter().find(|n| *n as f32 * CELL * zoom >= 14.0).unwrap_or(128);
        let (low, high) = (to_map(rect.left_bottom()), to_map(rect.right_top()));
        for axis in 0..2 {
            let [a, b] = [low[axis], high[axis]].map(|v| (v / (CELL * every as f32)).floor() as i32);
            for i in a..=b {
                let p = to_screen([(i * every) as f32 * CELL; 2]);
                let line = Stroke::new(1.0_f32, Color32::from_gray(if i == 0 { 110 } else { 52 }));
                if axis == 0 {
                    painter.vline(p.x, rect.y_range(), line);
                } else {
                    painter.hline(rect.x_range(), p.y, line);
                }
            }
        }

        let current = self.form.as_ref().and_then(|f| f.form);
        let ring = |points: &[[f32; 2]], width: f32, color: Color32| {
            painter.add(egui::Shape::closed_line(points.iter().map(|p| to_screen(*p)).collect(), Stroke::new(width, color)));
        };
        for r in self.rows.iter().filter(|r| self.drawn(r) && current != Some(r.form)) {
            r.areas.iter().for_each(|a| ring(a, 1.0, paint(r.color)));
        }

        let reach = NEAR / zoom;
        self.act(ui, &resp, at, reach);
        if let Some(f) = &self.form {
            for a in &f.areas {
                ring(a.points(), 2.5, paint(f.color));
                for p in a.points() {
                    painter.rect_filled(Rect::from_center_size(to_screen(*p), Vec2::splat(5.0)), 0.0, Color32::WHITE);
                }
            }
            if let (None, Some(at), Some((i, k))) = (resp.dragged().then_some(()), hover.and(at), hover.and(at).and_then(|p| point_at(&f.areas, p, reach))) {
                let _ = at;
                painter.rect_stroke(Rect::from_center_size(to_screen(f.areas[i].points()[k]), Vec2::splat(10.0)), 0.0, Stroke::new(1.5_f32, Color32::YELLOW), egui::StrokeKind::Middle);
            }
        }
        if let Hand::Draw(points) = &self.hand {
            let mut line: Vec<Pos2> = points.iter().map(|p| to_screen(*p)).collect();
            line.extend(at.map(to_screen));
            painter.add(egui::Shape::line(line, Stroke::new(2.0_f32, Color32::YELLOW)));
            for p in points {
                painter.rect_filled(Rect::from_center_size(to_screen(*p), Vec2::splat(5.0)), 0.0, Color32::YELLOW);
            }
        }
        self.menu(&resp, at, s, out);

        let text = match (&self.hand, hover.and(at)) {
            (Hand::Draw(_), _) => tl("Click: next point. The first point or Enter closes the area, Esc drops it").to_string(),
            (Hand::Point { .. } | Hand::Area { .. }, _) => tl("Click: put here. Right button or Esc: put back").to_string(),
            (_, Some(p)) => {
                let cell = p.map(|v| (v / CELL).floor() as i32);
                let name = self.rows.iter().filter(|r| self.drawn(r) && r.areas.iter().any(|a| Area::new(a.clone()).contains(p))).map(|r| r.edid.as_str());
                let names = name.take(4).collect::<Vec<_>>().join(", ");
                format!("{}: {}, {}   {:.0}, {:.0}   {names}", tl("Cell"), cell[0], cell[1], p[0], p[1])
            }
            _ => tl("Click: new area. Point: move, with Shift: remove. Border with Ctrl: add a point. Right button: menu").to_string(),
        };
        ui.add_space(2.0);
        ui.add(egui::Label::new(RichText::new(text).weak()).truncate());
    }

    /// Whether Data View lets a region of this world be seen.
    fn drawn(&self, r: &RegionRow) -> bool {
        r.world == self.world
            && !r.deleted
            && VIEW.iter().zip(self.view).any(|((kind, _), on)| on && if *kind == 0 { r.kinds.is_empty() } else { r.kinds.contains(kind) })
    }

    fn fit(&mut self, size: Vec2) {
        let points = self.rows.iter().filter(|r| r.world == self.world).flat_map(|r| r.areas.iter().flatten().copied());
        let all = points.chain(self.cells.iter().map(|c| c.map(|v| (v as f32 + 0.5) * CELL)));
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in all.filter(|p| p.iter().all(|v| v.is_finite())) {
            for a in 0..2 {
                low[a] = low[a].min(p[a]);
                high[a] = high[a].max(p[a]);
            }
        }
        if low[0] > high[0] {
            (low, high) = ([-8.0 * CELL; 2], [8.0 * CELL; 2]);
        }
        let span = [0, 1].map(|a| (high[a] - low[a]).max(CELL) * 1.05);
        self.zoom = (size.x / span[0]).min(size.y / span[1]).clamp(1e-4, 0.5);
        self.middle = Vec2::new((low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5);
    }

    /// The buttons over the map, as in the CK: a point is picked up and put down with a click or carried with the button
    /// held; Shift removes a point, Ctrl puts a new one on a border; elsewhere a new area begins.
    fn act(&mut self, ui: &egui::Ui, resp: &egui::Response, at: Option<[f32; 2]>, reach: f32) {
        let Some(at) = at else { return };
        let Some(f) = &mut self.form else { return };
        let on = resp.contains_pointer();
        let (down, up, right, mods, pos) = ui.input(|i| {
            let p = &i.pointer;
            (on && p.button_pressed(PointerButton::Primary), p.button_released(PointerButton::Primary), on && p.button_pressed(PointerButton::Secondary), i.modifiers, p.latest_pos().unwrap_or_default())
        });
        let typing = ui.ctx().wants_keyboard_input();
        let key = |k| !typing && ui.input(|i| i.key_pressed(k));
        let (escape, enter) = (key(Key::Escape), key(Key::Enter));
        let mut next = None;
        match &mut self.hand {
            Hand::Free if down => {
                let hit = point_at(&f.areas, at, reach);
                if let (Some((i, k)), true) = (hit, mods.shift) {
                    if let Some(p) = f.areas[i].points.as_mut().filter(|p| p.len() > 3) {
                        p.remove(k);
                    }
                } else if let Some((area, point)) = hit {
                    next = Some(Hand::Point { area, point, from: pos, old: f.areas.clone() });
                } else if let (Some((area, point)), true) = (border_at(&f.areas, at, reach), mods.command) {
                    let old = f.areas.clone();
                    f.areas[area].points.as_mut().unwrap().insert(point, at);
                    next = Some(Hand::Point { area, point, from: pos, old });
                } else if !mods.shift && !mods.command {
                    next = Some(Hand::Draw(vec![at]));
                }
            }
            Hand::Free => {}
            Hand::Draw(points) => {
                let near = |a: [f32; 2]| (a[0] - at[0]).hypot(a[1] - at[1]) <= reach;
                let close = enter || (down && points.len() > 2 && near(points[0]));
                if escape || (right && points.len() < 2) {
                    next = Some(Hand::Free);
                } else if right {
                    points.pop();
                } else if close {
                    // The CK refuses such an area too.
                    let a = Area { falloff: f.areas.first().map_or(FALLOFF, |a| a.falloff), points: Some(points.clone()) };
                    if a.points().len() > 2 && !a.self_crossing() {
                        f.areas.push(a);
                        next = Some(Hand::Free);
                    }
                } else if down && points.last().is_none_or(|p| !near(*p)) {
                    points.push(at);
                }
            }
            Hand::Point { area, point, from, old } => {
                if escape || right {
                    f.areas = std::mem::take(old);
                    next = Some(Hand::Free);
                } else {
                    let a = &mut f.areas[*area];
                    let was = std::mem::replace(&mut a.points.as_mut().unwrap()[*point], at);
                    // The border may not cross itself: the point waits at the last good place.
                    if a.self_crossing() {
                        a.points.as_mut().unwrap()[*point] = was;
                    }
                    if down || (up && from.distance(pos) > 3.0) {
                        next = Some(Hand::Free);
                    }
                }
            }
            Hand::Area { area, last, old } => {
                if escape || right {
                    f.areas = std::mem::take(old);
                    next = Some(Hand::Free);
                } else {
                    shift(&mut f.areas[*area], [at[0] - last[0], at[1] - last[1]]);
                    *last = at;
                    if down {
                        next = Some(Hand::Free);
                    }
                }
            }
        }
        if right && self.hand == Hand::Free {
            self.under = Under {
                regions: self.rows.iter().filter(|r| r.world == self.world && r.areas.iter().any(|a| Area::new(a.clone()).contains(at))).map(|r| r.form).collect(),
                areas: (0..f.areas.len()).filter(|&i| f.areas[i].contains(at)).collect(),
                at,
            };
        } else if right {
            // The button was for the hand: no menu.
            self.under = Under::default();
        }
        if let Some(h) = next {
            self.hand = h;
        }
    }

    /// The menu of the map: the regions under the pointer and what can be done with the area.
    fn menu(&mut self, resp: &egui::Response, at: Option<[f32; 2]>, s: &mut Session, out: &mut RegionOut) {
        if self.hand != Hand::Free || at.is_none() {
            return;
        }
        // Without a chosen region the click is not looked at elsewhere.
        if self.form.is_none()
            && resp.secondary_clicked()
            && let Some(at) = at
        {
            let regions = self.rows.iter().filter(|r| r.world == self.world && r.areas.iter().any(|a| Area::new(a.clone()).contains(at))).map(|r| r.form).collect();
            self.under = Under { regions, areas: Vec::new(), at };
        }
        let mut pick = None;
        let mut drop = None;
        let mut carry = None;
        resp.context_menu(|ui| {
            for &i in &self.under.areas {
                if ui.button(format!("{} {}", tl("Move Region Area"), i + 1)).clicked() {
                    carry = Some(i);
                    ui.close_menu();
                }
                if ui.button(format!("{} {}", tl("Delete Region Area"), i + 1)).clicked() {
                    drop = Some(i);
                    ui.close_menu();
                }
            }
            if !self.under.areas.is_empty() && !self.under.regions.is_empty() {
                ui.separator();
            }
            for g in &self.under.regions {
                let current = self.form.as_ref().and_then(|f| f.form) == Some(*g);
                if let Some(r) = self.rows.iter().find(|r| r.form == *g)
                    && ui.add_enabled(!current, egui::Button::new(format!("{} {}", tl("Switch to"), r.edid))).clicked()
                {
                    pick = Some(*g);
                    ui.close_menu();
                }
            }
            if self.under.areas.is_empty() && self.under.regions.is_empty() {
                ui.label(RichText::new(tl("No regions here")).weak());
            }
        });
        let Some(f) = &mut self.form else {
            if let Some(g) = pick {
                self.open_region(s, g, out);
            }
            return;
        };
        if let Some(i) = drop.filter(|i| *i < f.areas.len()) {
            f.areas.remove(i);
        } else if let Some(area) = carry.filter(|i| *i < f.areas.len()) {
            self.hand = Hand::Area { area, last: self.under.at, old: f.areas.clone() };
        } else if let Some(g) = pick {
            self.open_region(s, g, out);
        }
    }
}

#[derive(Clone, Copy)]
enum ObjectAct {
    Pick(usize),
    Up,
    Down,
    Remove,
}

/// How many parents an object has.
fn depth(rows: &[Object], i: usize) -> usize {
    let mut n = 0;
    let mut p = rows[i].parent;
    // A parent stands before its children; a file may say otherwise.
    while p != NO_PARENT && usize::from(p) < rows.len() && n < 8 {
        n += 1;
        p = rows[usize::from(p)].parent;
    }
    n
}

/// Move a row one place; parents are named by their places and follow. A child does not go over its parent.
fn swap_rows(rows: &mut [Object], i: usize, down: bool) -> usize {
    let Some(j) = (if down { i.checked_add(1).filter(|j| *j < rows.len()) } else { i.checked_sub(1) }) else { return i };
    let (a, b) = (i.min(j), i.max(j));
    if usize::from(rows[b].parent) == a {
        return i;
    }
    rows.swap(a, b);
    for o in rows.iter_mut() {
        if usize::from(o.parent) == a {
            o.parent = b as u16;
        } else if usize::from(o.parent) == b {
            o.parent = a as u16;
        }
    }
    j
}

/// Remove a row with everything placed around it.
fn remove_row(rows: &mut Vec<Object>, i: usize) {
    let mut gone = vec![false; rows.len()];
    for k in 0..rows.len() {
        gone[k] = k == i || gone.get(usize::from(rows[k].parent)).copied().unwrap_or(false);
    }
    let place: Vec<u16> = gone.iter().scan(0, |n, g| Some(std::mem::replace(n, *n + u16::from(!g)))).collect();
    let mut k = 0;
    rows.retain(|_| {
        k += 1;
        !gone[k - 1]
    });
    for o in rows.iter_mut() {
        if let Some(p) = place.get(usize::from(o.parent)) {
            o.parent = *p;
        }
    }
}

fn object_fields(ui: &mut egui::Ui, s: &Session, o: &mut Object, more: bool) {
    ui.label(format!("{}: {}", tl("Object Name"), s.editor_id(GlobalId(o.object))));
    let bit = |ui: &mut egui::Ui, flags: &mut u8, bit: u8, name: &'static str| {
        let mut on = *flags & bit != 0;
        if ui.checkbox(&mut on, tl(name)).changed() {
            *flags ^= bit;
        }
    };
    egui::Grid::new(("region_object", more)).num_columns(4).spacing([8.0, 4.0]).show(ui, |ui| {
        if more {
            for (i, (axis, both)) in [("X", flag::X_BOTH), ("Y", flag::Y_BOTH), ("Z", flag::Z_BOTH)].into_iter().enumerate() {
                ui.label(format!("{} {axis}", tl("Angle Variance")));
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(&mut o.angle[i]).range(0..=360));
                    bit(ui, &mut o.flags, both, "+/-");
                });
                match i {
                    0 => {
                        ui.label(tl("Sink Variance"));
                        ui.add(DragValue::new(&mut o.sink[1]));
                    }
                    1 => {
                        ui.label(tl("Sink"));
                        ui.add(DragValue::new(&mut o.sink[0]));
                    }
                    _ => {
                        ui.label(tl("Size Variance"));
                        ui.horizontal(|ui| {
                            ui.add(DragValue::new(&mut o.size).speed(0.01).range(0.0..=0.99));
                            bit(ui, &mut o.flags, flag::SIZE_BOTH, "+/-");
                        });
                    }
                }
                ui.end_row();
            }
            return;
        }
        ui.label(tl("Density"));
        ui.add(DragValue::new(&mut o.density).range(0.0..=100.0).suffix(" %"));
        ui.label(tl("Clustering"));
        ui.add(DragValue::new(&mut o.clustering).range(0..=100));
        ui.end_row();
        ui.label(tl("Min Slope"));
        let top = o.slope[1];
        ui.add(DragValue::new(&mut o.slope[0]).range(0..=top).suffix("°"));
        ui.label(tl("Radius"));
        ui.add(DragValue::new(&mut o.radius));
        ui.end_row();
        ui.label(tl("Max Slope"));
        let least = o.slope[0];
        ui.add(DragValue::new(&mut o.slope[1]).range(least..=90).suffix("°"));
        ui.label(tl("Radius wrt Parent"));
        ui.add_enabled(o.parent != NO_PARENT, DragValue::new(&mut o.parent_radius));
        ui.end_row();
        ui.label(tl("Min Height"));
        let top = o.height[1];
        ui.add(DragValue::new(&mut o.height[0]).speed(16.0).range(f32::MIN..=top));
        ui.label(tl("Max Height"));
        let least = o.height[0];
        ui.add(DragValue::new(&mut o.height[1]).speed(16.0).range(least..=f32::MAX));
        ui.end_row();
    });
    ui.horizontal(|ui| {
        if more {
            bit(ui, &mut o.flags, flag::CONFORM, "Conform to slope");
            bit(ui, &mut o.flags, flag::PAINT, "Paint Vertices");
            let mut c = o.color();
            if ui.color_edit_button_srgb(&mut c).changed() {
                o.set_color(c);
            }
            // For a texture under an object it is the size of its spot too.
            let mut v = o.spread();
            if ui.add(DragValue::new(&mut v).suffix(" %")).on_hover_text(tl("The size of the spot, in percent of the object")).changed() {
                o.set_spread(v);
            }
        } else {
            bit(ui, &mut o.flags, flag::TREE, "Is a Tree");
            bit(ui, &mut o.flags, flag::HUGE, "Is a Huge Rock");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(areas: Vec<Area>) -> RegionWin {
        let mut w = RegionWin::new("");
        let mut f = RegionForm::new(None, "Woods".into(), [200, 100, 50]);
        f.areas = areas;
        w.put(Some(f), true);
        w
    }

    fn square() -> Area {
        Area::new(vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]])
    }

    /// Mouse events over a map of 400 × 400 where a unit is a screen point and the middle of the world is in the middle.
    struct Mouse {
        ctx: egui::Context,
        w: RegionWin,
    }

    impl Mouse {
        fn new(w: RegionWin) -> Mouse {
            let mut m = Mouse { ctx: egui::Context::default(), w };
            m.frame(vec![], Default::default());
            m.frame(vec![], Default::default());
            m
        }

        fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
            let size = Vec2::splat(400.0);
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events, modifiers, ..Default::default() };
            let w = &mut self.w;
            let _ = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
                    let at = ui.input(|i| i.pointer.latest_pos()).map(|p| [p.x - rect.center().x, rect.center().y - p.y]);
                    w.act(ui, &resp, at, 7.0);
                    let busy = ui.input(|i| i.pointer.any_down());
                    w.keep(busy);
                });
            });
        }

        fn at(p: [f32; 2]) -> Pos2 {
            Pos2::new(200.0 + p[0], 200.0 - p[1])
        }

        fn go(&mut self, p: [f32; 2]) {
            self.frame(vec![egui::Event::PointerMoved(Self::at(p))], Default::default());
        }

        fn button(&mut self, p: [f32; 2], button: PointerButton, pressed: bool, modifiers: egui::Modifiers) {
            self.frame(vec![egui::Event::PointerButton { pos: Self::at(p), button, pressed, modifiers }], modifiers);
        }

        fn click(&mut self, p: [f32; 2], modifiers: egui::Modifiers) {
            self.go(p);
            self.button(p, PointerButton::Primary, true, modifiers);
            self.button(p, PointerButton::Primary, false, modifiers);
        }

        fn areas(&self) -> &[Area] {
            &self.w.form.as_ref().unwrap().areas
        }
    }

    #[test]
    fn areas_with_the_mouse() {
        let none = egui::Modifiers::default();
        let mut m = Mouse::new(window(vec![square()]));
        // Picked up with a click, put down with another.
        m.click([100.0, 100.0], none);
        m.go([120.0, 130.0]);
        assert_eq!(m.areas()[0].points()[2], [120.0, 130.0]);
        m.click([120.0, 130.0], none);
        m.go([150.0, 150.0]);
        assert_eq!((m.areas()[0].points()[2], m.w.hand.clone()), ([120.0, 130.0], Hand::Free));
        // Carried with the button held; the right button puts it back.
        m.go([0.0, 0.0]);
        m.button([0.0, 0.0], PointerButton::Primary, true, none);
        m.go([-30.0, -20.0]);
        m.button([-30.0, -20.0], PointerButton::Primary, false, none);
        assert_eq!((m.areas()[0].points()[0], m.w.hand.clone()), ([-30.0, -20.0], Hand::Free));
        m.click([-30.0, -20.0], none);
        m.go([-60.0, -60.0]);
        m.button([-60.0, -60.0], PointerButton::Secondary, true, none);
        m.button([-60.0, -60.0], PointerButton::Secondary, false, none);
        assert_eq!((m.areas()[0].points()[0], m.w.hand.clone()), ([-30.0, -20.0], Hand::Free));
        // Ctrl on a border adds a point, Shift removes it.
        m.click([0.0, 50.0], none);
        assert!(matches!(m.w.hand, Hand::Draw(_)), "a border without Ctrl is an empty place");
        m.frame(vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: none }], none);
        assert_eq!(m.w.hand, Hand::Free);
        m.click([50.0, 116.0], egui::Modifiers::COMMAND | egui::Modifiers::CTRL);
        m.click([50.0, 116.0], none);
        assert_eq!(m.areas()[0].points().len(), 5);
        m.click([50.0, 116.0], egui::Modifiers::SHIFT);
        assert_eq!(m.areas()[0].points().len(), 4);
        // A new area.
        for p in [[-150.0, -150.0], [-100.0, -150.0], [-100.0, -100.0], [-150.0, -150.0]] {
            m.click(p, none);
        }
        assert_eq!((m.areas().len(), m.areas()[1].points().len(), m.w.hand.clone()), (2, 3, Hand::Free));
        m.go([0.0, 0.0]);
        assert!(m.w.edited());
        // Undo goes edit by edit to the beginning.
        let mut n = 0;
        while m.w.turn(false) {
            n += 1;
        }
        assert_eq!((n, m.areas()), (5, &[square()][..]));
        assert!(!m.w.edited());
        assert!(m.w.turn(true));
        assert_eq!(m.areas()[0].points()[2], [120.0, 130.0]);
    }

    #[test]
    fn a_border_does_not_cross_itself() {
        let none = egui::Modifiers::default();
        let mut m = Mouse::new(window(vec![square()]));
        m.click([100.0, 100.0], none);
        m.go([50.0, 60.0]);
        m.go([-50.0, 50.0]);
        assert_eq!(m.areas()[0].points()[2], [50.0, 60.0]);
        assert!(!m.areas()[0].self_crossing());
    }

    #[test]
    fn rows_of_objects() {
        let o = |id: u32, parent: u16| Object { parent, ..openck_session::region_object(GlobalId(id)) };
        let mut v = vec![o(1, NO_PARENT), o(2, 0), o(3, NO_PARENT), o(4, 2), o(5, 3)];
        assert_eq!(depth(&v, 4), 2);
        assert_eq!(swap_rows(&mut v, 1, false), 1, "a child stays under its parent");
        assert_eq!(swap_rows(&mut v, 2, false), 1);
        assert_eq!(v.iter().map(|o| (o.object, o.parent)).collect::<Vec<_>>(), [(1, NO_PARENT), (3, NO_PARENT), (2, 0), (4, 1), (5, 3)]);
        remove_row(&mut v, 0);
        assert_eq!(v.iter().map(|o| (o.object, o.parent)).collect::<Vec<_>>(), [(3, NO_PARENT), (4, 0), (5, 1)]);
        remove_row(&mut v, 0);
        assert!(v.is_empty());
    }
}
