//! Cell View, as in the CK (docs/ck/cell-view.md): the world and its cells on the left, the objects of the chosen
//! cell on the right. Loaded, «All loaded» and «Loaded at top» are not made yet.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use eframe::egui::{self, Color32, Key, RichText};
use egui_extras::{Column, TableBuilder};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{BatchAction, CellRow, ObjectKind, ObjectRow, RowState, Session};
use openck_world::CellKind;

use crate::categories::place;
use crate::look;
use crate::i18n::tl;
use crate::objects::Action;

/// The CK's name for a cell without an editor ID (setting sDefaultCellName).
pub const DEFAULT_CELL_NAME: &str = "Wilderness";
const CELL: Sig = Sig(*b"CELL");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CellCol {
    Edid,
    Form,
    Name,
    Coords,
    Location,
    Owner,
}

const CELL_COLS: [(CellCol, &str, f32); 6] = [
    (CellCol::Edid, "Editor ID", 170.0),
    (CellCol::Form, "Form ID", 70.0),
    (CellCol::Name, "Name", 120.0),
    (CellCol::Coords, "Coords", 64.0),
    (CellCol::Location, "Location", 130.0),
    (CellCol::Owner, "Owner", 110.0),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ObjCol {
    Edid,
    Form,
    Type,
    Ownership,
    Lock,
    LocRefType,
    Persist,
    Disabled,
    Leveled,
}

const OBJ_COLS: [(ObjCol, &str, f32); 9] = [
    (ObjCol::Edid, "Editor ID", 200.0),
    (ObjCol::Form, "Form ID", 70.0),
    (ObjCol::Type, "Type", 90.0),
    (ObjCol::Ownership, "Ownership", 130.0),
    (ObjCol::Lock, "Lock Level", 76.0),
    (ObjCol::LocRefType, "Loc Ref Type", 100.0),
    (ObjCol::Persist, "Persist Location", 130.0),
    (ObjCol::Disabled, "Initially Disabled", 110.0),
    (ObjCol::Leveled, "LeveledItem", 120.0),
];

/// A list as it was last read: rows and the order they are shown in.
struct List<R, K, C> {
    rows: Vec<R>,
    read: Option<K>,
    view: Vec<usize>,
    shown: Option<(String, (C, bool))>,
    filter: String,
    sort: (C, bool),
    /// Scroll to the selected row once.
    reveal: bool,
}

impl<R, K: PartialEq, C: Copy + PartialEq> List<R, K, C> {
    fn new(col: C) -> Self {
        List { rows: Vec::new(), read: None, view: Vec::new(), shown: None, filter: String::new(), sort: (col, true), reveal: false }
    }

    fn read(&mut self, key: K, rows: impl FnOnce() -> Vec<R>) {
        if self.read.as_ref() != Some(&key) {
            self.rows = rows();
            self.read = Some(key);
            self.shown = None;
        }
    }

    /// Filter and sort again if the rows, the filter or the sorting changed.
    fn arrange(&mut self, keep: impl Fn(&R, &str) -> bool, cmp: impl Fn(&R, &R, C) -> Ordering) {
        let now = (self.filter.trim().to_lowercase(), self.sort);
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        let (rows, (col, asc)) = (&self.rows, self.sort);
        self.view = (0..rows.len()).filter(|&i| now.0.is_empty() || keep(&rows[i], &now.0)).collect();
        // The rows come in the default order, which a stable sort keeps for equal ones.
        self.view.sort_by(|&a, &b| {
            let o = cmp(&rows[a], &rows[b], col);
            if asc { o } else { o.reverse() }
        });
        self.shown = Some(now);
    }
}

fn header<C: Copy + PartialEq>(ui: &mut egui::Ui, sort: &mut (C, bool), col: C, title: &str) {
    let arrow = match *sort {
        (c, true) if c == col => " ▲",
        (c, false) if c == col => " ▼",
        _ => "",
    };
    let r = ui.add(egui::Label::new(RichText::new(format!("{title}{arrow}")).strong()).sense(egui::Sense::click()));
    if r.clicked() {
        *sort = if sort.0 == col { (col, !sort.1) } else { (col, true) };
    }
}

fn text_cell(ui: &mut egui::Ui, t: &str, state: RowState, deleted: bool) {
    let mut t = RichText::new(t);
    match state {
        RowState::Untouched => {}
        RowState::Override => t = t.color(Color32::from_rgb(40, 110, 200)),
        RowState::New => t = t.color(Color32::from_rgb(30, 150, 60)),
    }
    if deleted {
        t = t.strikethrough();
    }
    ui.add(egui::Label::new(t).selectable(false).truncate());
}

fn star(state: RowState) -> &'static str {
    if state == RowState::Untouched { "" } else { " *" }
}

fn cell_name(c: &CellRow) -> &str {
    if c.edid.is_empty() { DEFAULT_CELL_NAME } else { &c.edid }
}

fn cell_text(c: &CellRow, col: CellCol) -> String {
    match col {
        CellCol::Edid => format!("{}{}", cell_name(c), star(c.state)),
        CellCol::Form => format!("{:08X}", c.form.0),
        CellCol::Name => c.name.clone(),
        CellCol::Coords => match c.kind {
            CellKind::Interior => "Interior".into(),
            CellKind::Exterior { x, y, .. } => format!("{x}, {y}"),
            // Not a word of the CK's: how it shows this cell is unknown.
            CellKind::Persistent { .. } => "Persistent".into(),
        },
        CellCol::Location => c.location.clone(),
        CellCol::Owner => c.owner.clone(),
    }
}

/// The filter finds a cell by editor ID, name, FormID or grid (`-3,12`).
fn keep_cell(c: &CellRow, f: &str) -> bool {
    let compact: String = f.chars().filter(|c| !c.is_whitespace()).collect();
    cell_name(c).to_lowercase().contains(f)
        || c.name.to_lowercase().contains(f)
        || format!("{:08x}", c.form.0).contains(f.trim_start_matches("0x"))
        || c.grid().is_some_and(|(x, y)| format!("{x},{y}") == compact)
}

fn cmp_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

fn cmp_cells(a: &CellRow, b: &CellRow, col: CellCol) -> Ordering {
    match col {
        CellCol::Edid => cmp_text(cell_name(a), cell_name(b)),
        CellCol::Form => a.form.cmp(&b.form),
        CellCol::Name => cmp_text(&a.name, &b.name),
        CellCol::Coords => a.grid().cmp(&b.grid()),
        CellCol::Location => cmp_text(&a.location, &b.location),
        CellCol::Owner => cmp_text(&a.owner, &b.owner),
    }
}

fn object_name(o: &ObjectRow) -> String {
    let name = match o.kind {
        ObjectKind::Reference => o.edid.clone(),
        ObjectKind::Landscape => " Landscape".into(),
        ObjectKind::NavMesh { triangles, island, auto } => format!(
            "NavMesh {} ({triangles} Tris{}) {}",
            o.edid,
            if island { " ISLAND" } else { "" },
            if auto { "(AutoGen)" } else { "" }
        ),
    };
    name.trim_end().to_string()
}

fn object_text(o: &ObjectRow, col: ObjCol) -> String {
    match col {
        ObjCol::Edid => format!("{}{}", object_name(o), star(o.state)),
        ObjCol::Form => format!("{:08X}", o.form.0),
        ObjCol::Type => match (o.kind, place(o.sig)) {
            (_, Some((_, name))) => name.to_string(),
            _ => openck_defs::record(o.sig.0).map_or_else(|| o.sig.to_string(), |d| d.name.to_string()),
        },
        ObjCol::Ownership => o.ownership.clone(),
        ObjCol::Lock => o.lock_text(),
        ObjCol::LocRefType => o.loc_ref_type.clone(),
        ObjCol::Persist => o.persist_location.clone(),
        ObjCol::Disabled => if o.disabled { "Y" } else { "" }.into(),
        ObjCol::Leveled => o.leveled_item.clone(),
    }
}

fn keep_object(o: &ObjectRow, f: &str) -> bool {
    object_name(o).to_lowercase().contains(f) || format!("{:08x}", o.form.0).contains(f.trim_start_matches("0x"))
}

fn cmp_objects(a: &ObjectRow, b: &ObjectRow, col: ObjCol) -> Ordering {
    match col {
        ObjCol::Form => a.form.cmp(&b.form),
        ObjCol::Lock => a.lock.cmp(&b.lock),
        _ => cmp_text(&object_text(a, col), &object_text(b, col)),
    }
}

/// The menu of a row.
fn row_menu(ui: &mut egui::Ui, s: &Session, g: GlobalId, action: &mut Option<Action>) {
    if ui.button(tl("Show in Render Window")).clicked() {
        *action = Some(Action::View(g));
        ui.close_menu();
    }
    if ui.button(tl("Edit…")).clicked() {
        *action = Some(Action::Open(g));
        ui.close_menu();
    }
    if ui.add_enabled(s.uses_ready(), egui::Button::new(tl("Use Info…"))).clicked() {
        *action = Some(Action::UseInfo(g));
        ui.close_menu();
    }
    if s.model_of(g).is_some() && ui.button(tl("Preview")).clicked() {
        *action = Some(Action::Preview(g));
        ui.close_menu();
    }
}

/// Delete as in the Object Window: only what the active plugin has.
fn delete_item(ui: &mut egui::Ui, g: GlobalId, state: RowState, label: &'static str, action: &mut Option<Action>) {
    if ui.add_enabled(state != RowState::Untouched, egui::Button::new(tl(label))).clicked() {
        *action = Some(Action::Delete(g));
        ui.close_menu();
    }
}

fn item(ui: &mut egui::Ui, label: &'static str, keys: &str, make: impl FnOnce() -> Action, action: &mut Option<Action>) {
    if ui.add(egui::Button::new(tl(label)).shortcut_text(keys)).clicked() {
        *action = Some(make());
        ui.close_menu();
    }
}

/// The menu of a cell.
fn cell_menu(ui: &mut egui::Ui, s: &Session, c: &CellRow, action: &mut Option<Action>) {
    row_menu(ui, s, c.form, action);
    ui.separator();
    if c.kind == CellKind::Interior {
        item(ui, "New Interior Cell…", "", || Action::New(CELL), action);
        item(ui, "Duplicate Cell", "Ctrl+D", || Action::DuplicateCell(c.form), action);
    }
    item(ui, "Rename…", "F2", || Action::Rename(c.form), action);
    item(ui, "Delete Duplicate References In Cell…", "", || Action::DeleteDuplicates(c.form), action);
    ui.separator();
    delete_item(ui, c.form, c.state, "Delete", action);
}

/// The menu of an object; `refs`: the references chosen, this one among them.
fn object_menu(ui: &mut egui::Ui, s: &Session, o: &ObjectRow, refs: &[GlobalId], action: &mut Option<Action>) {
    row_menu(ui, s, o.form, action);
    if let Some(b) = o.base {
        item(ui, "Edit Base…", "", || Action::Open(b), action);
    }
    ui.separator();
    if refs.is_empty() {
        delete_item(ui, o.form, o.state, "Delete", action);
        return;
    }
    item(ui, "Rename…", "F2", || Action::Rename(o.form), action);
    let link = |a: BatchAction| Action::Link(a, refs.to_vec());
    item(ui, "Set Enable Parent…", "", || link(BatchAction::EnableParent { opposite: false }), action);
    item(ui, "Set Multibound…", "", || link(BatchAction::MultiBound), action);
    item(ui, "Set Linked Ref…", "", || link(BatchAction::LinkedRef { keyword: None }), action);
    ui.separator();
    item(ui, "Delete", "Del", || Action::DeleteRefs(refs.to_vec()), action);
    if refs.len() == 1 && o.state == RowState::Override {
        delete_item(ui, o.form, o.state, "Revert to the Master", action);
    }
}

/// After a click on the row at `at`: what is chosen and the one that leads. `view`: the rows in the order shown.
fn click(marked: &mut BTreeSet<GlobalId>, lead: Option<GlobalId>, view: &[GlobalId], at: usize, ctrl: bool, shift: bool) -> Option<GlobalId> {
    let g = view[at];
    if shift && let Some(from) = lead.and_then(|l| view.iter().position(|x| *x == l)) {
        if !ctrl {
            marked.clear();
        }
        marked.extend(&view[from.min(at)..=from.max(at)]);
        return lead;
    }
    if ctrl {
        if !marked.insert(g) {
            marked.remove(&g);
            return if lead == Some(g) { marked.first().copied() } else { lead };
        }
        return Some(g);
    }
    marked.clear();
    marked.insert(g);
    Some(g)
}

pub struct CellView {
    /// The chosen world; `None` is Interiors.
    world: Option<GlobalId>,
    x: String,
    y: String,
    cell: Option<GlobalId>,
    /// The object that leads and all the chosen ones.
    object: Option<GlobalId>,
    marked: BTreeSet<GlobalId>,
    /// The keys are for the list of objects, not for that of cells.
    in_objects: bool,
    /// Ctrl+F: go to the filter of the list.
    find: bool,
    /// Keyed by the world and the session's generation.
    cells: List<CellRow, (Option<GlobalId>, u64), CellCol>,
    objects: List<ObjectRow, (Option<GlobalId>, u64), ObjCol>,
    /// The world index could not be built in this generation.
    failed: Option<(u64, String)>,
}

impl Default for CellView {
    fn default() -> Self {
        CellView {
            world: None,
            x: String::new(),
            y: String::new(),
            cell: None,
            object: None,
            marked: BTreeSet::new(),
            in_objects: false,
            find: false,
            cells: List::new(CellCol::Edid),
            objects: List::new(ObjCol::Edid),
            failed: None,
        }
    }
}

impl CellView {
    /// Choose a cell, or the cell a reference is seen in. `false` if the set has no such cell.
    pub fn go_to(&mut self, s: &mut Session, g: GlobalId) -> bool {
        let Ok(w) = s.build_world() else { return false };
        let (cell, object) = match w.refs.get(&g) {
            Some(r) => (w.shown_cell(r).unwrap_or(r.cell), Some(g)),
            None => (g, None),
        };
        let Some(c) = w.cells.get(&cell) else { return false };
        self.world = c.kind.world();
        if let CellKind::Exterior { x, y, .. } = c.kind {
            (self.x, self.y) = (x.to_string(), y.to_string());
        }
        self.pick_cell(cell);
        self.lead(object);
        self.cells.filter.clear();
        self.cells.reveal = true;
        self.objects.reveal = object.is_some();
        true
    }

    fn lead(&mut self, g: Option<GlobalId>) {
        // One of the many chosen in the Render Window: they stay.
        if g.is_none_or(|g| !self.marked.contains(&g)) {
            self.marked = g.into_iter().collect();
        }
        self.object = g;
    }

    /// The chosen objects of the cell, the leading one first.
    pub fn objects(&self) -> Vec<GlobalId> {
        let rest = self.marked.iter().copied().filter(|g| Some(*g) != self.object);
        self.object.into_iter().chain(rest).collect()
    }

    /// Those of them that are references.
    fn refs(&self, s: &Session) -> Vec<GlobalId> {
        let mut v = self.objects();
        v.retain(|g| s.world().is_some_and(|w| w.refs.contains_key(g)));
        v
    }

    /// The keys of the lists while the pointer is over the window.
    fn keys(&mut self, ui: &egui::Ui, s: &Session, action: &mut Option<Action>) {
        if ui.ctx().wants_keyboard_input() || !ui.rect_contains_pointer(ui.max_rect()) {
            return;
        }
        let press = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        use egui::Modifiers as M;
        self.find |= press(M::COMMAND, Key::F);
        let one = if self.in_objects { self.object } else { self.cell };
        if press(M::NONE, Key::F2)
            && let Some(g) = one
            && s.world().is_some_and(|w| w.cells.contains_key(&g) || w.refs.contains_key(&g))
        {
            *action = Some(Action::Rename(g));
        }
        if !self.in_objects {
            let inside = self.cell.filter(|c| s.world().is_some_and(|w| w.cells.get(c).is_some_and(|c| c.kind == CellKind::Interior)));
            if press(M::COMMAND, Key::D)
                && let Some(g) = inside
            {
                *action = Some(Action::DuplicateCell(g));
            }
        } else if press(M::NONE, Key::Delete) {
            let refs = self.refs(s);
            if !refs.is_empty() {
                *action = Some(Action::DeleteRefs(refs));
            }
        }
    }

    /// Follow the Render Window: choose a reference, in its cell if that is another one.
    pub fn select(&mut self, s: &mut Session, g: GlobalId) {
        let cell = s.world().and_then(|w| w.refs.get(&g).map(|r| w.shown_cell(r).unwrap_or(r.cell)));
        if cell.is_some() && cell == self.cell {
            self.lead(Some(g));
            self.objects.reveal = true;
        } else {
            self.go_to(s, g);
        }
    }

    fn pick_cell(&mut self, cell: GlobalId) {
        if self.cell != Some(cell) {
            self.cell = Some(cell);
            self.lead(None);
            self.objects.filter.clear();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &mut Session, generation: u64) -> Option<Action> {
        if s.world().is_none() && self.failed.as_ref().is_none_or(|(g, _)| *g != generation) {
            self.failed = s.build_world().err().map(|e| (generation, e.to_string()));
        }
        if s.world().is_none() {
            let text = self.failed.as_ref().map_or("", |(_, e)| e);
            ui.colored_label(Color32::from_rgb(200, 60, 40), text);
            return None;
        }
        let s = &*s;
        let mut action = None;
        self.keys(ui, s, &mut action);
        egui::SidePanel::left("cell_list")
            .resizable(true)
            .default_width(ui.available_width() * 0.45)
            .show_inside(ui, |ui| self.cell_side(ui, s, generation, &mut action));
        let margin = egui::Margin { left: 6, ..Default::default() };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| self.object_side(ui, s, generation, &mut action));
        action
    }

    fn cell_side(&mut self, ui: &mut egui::Ui, s: &Session, generation: u64, action: &mut Option<Action>) {
        let Some(w) = s.world() else { return };
        ui.horizontal(|ui| {
            ui.label(tl("World Space"));
            let name = |g: Option<GlobalId>| g.map_or_else(|| tl("Interiors").to_string(), |g| s.editor_id(g));
            let before = self.world;
            egui::ComboBox::from_id_salt("world").width(170.0).height(420.0).selected_text(name(self.world)).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.world, None, tl("Interiors"));
                for i in w.world_list() {
                    ui.selectable_value(&mut self.world, Some(i.id), i.edid.as_str());
                }
            });
            if self.world != before {
                self.cell = None;
                self.lead(None);
                self.cells.filter.clear();
            }
            // As in the CK, Go works only for a cell that exists.
            ui.add_enabled_ui(self.world.is_some(), |ui| {
                ui.label("X");
                let rx = ui.add(egui::TextEdit::singleline(&mut self.x).desired_width(36.0));
                ui.label("Y");
                let ry = ui.add(egui::TextEdit::singleline(&mut self.y).desired_width(36.0));
                let target = self.world.zip(self.x.trim().parse().ok().zip(self.y.trim().parse().ok())).and_then(|(g, (x, y))| w.cell_at(g, x, y));
                let enter = (rx.lost_focus() || ry.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
                let go = ui.add_enabled(target.is_some(), egui::Button::new(tl("Go"))).clicked();
                if let Some(c) = target
                    && (go || enter)
                {
                    self.pick_cell(c);
                    self.cells.filter.clear();
                    self.cells.reveal = true;
                }
            });
        });
        let world = self.world;
        self.cells.read((world, generation), || s.cell_rows(world));
        ui.horizontal(|ui| {
            ui.label(tl("Filter"));
            let r = ui.add(egui::TextEdit::singleline(&mut self.cells.filter).hint_text(tl("name or X, Y")).desired_width(170.0));
            if !self.in_objects && std::mem::take(&mut self.find) {
                r.request_focus();
            }
            self.cells.arrange(keep_cell, cmp_cells);
            ui.label(RichText::new(format!("{} / {}", self.cells.view.len(), self.cells.rows.len())).weak());
            if world.is_none() && ui.button(tl("New Interior Cell…")).clicked() {
                *action = Some(Action::New(CELL));
            }
        });
        let mut picked = None;
        let List { rows, view, sort, reveal, .. } = &mut self.cells;
        look::list(ui, 20.0);
        egui::ScrollArea::horizontal().id_salt("cells_h").auto_shrink(false).show(ui, |ui| {
            let mut table = TableBuilder::new(ui).id_salt("cells").striped(true).resizable(true).animate_scrolling(false).sense(egui::Sense::click());
            for (_, _, width) in CELL_COLS {
                table = table.column(Column::initial(width).at_least(40.0).clip(true));
            }
            if std::mem::take(reveal)
                && let Some(i) = view.iter().position(|&i| Some(rows[i].form) == self.cell)
            {
                table = table.scroll_to_row(i, Some(egui::Align::Center));
            }
            table
                .header(20.0, |mut h| {
                    for (col, title, _) in CELL_COLS {
                        h.col(|ui| header(ui, sort, col, tl(title)));
                    }
                })
                .body(|body| {
                    body.rows(18.0, view.len(), |mut tr| {
                        let c = &rows[view[tr.index()]];
                        tr.set_selected(self.cell == Some(c.form));
                        for (col, _, _) in CELL_COLS {
                            tr.col(|ui| text_cell(ui, &cell_text(c, col), c.state, c.deleted));
                        }
                        let r = tr.response();
                        if r.clicked() || r.secondary_clicked() {
                            picked = Some(c.form);
                        }
                        if r.double_clicked() {
                            *action = Some(Action::View(c.form));
                        }
                        r.context_menu(|ui| cell_menu(ui, s, c, action));
                    });
                });
        });
        if let Some(c) = picked {
            self.in_objects = false;
            self.pick_cell(c);
        }
    }

    fn object_side(&mut self, ui: &mut egui::Ui, s: &Session, generation: u64, action: &mut Option<Action>) {
        let cell = self.cell;
        self.objects.read((cell, generation), || cell.map(|c| s.object_rows(c)).unwrap_or_default());
        let title = match cell.and_then(|c| self.cells.rows.iter().find(|r| r.form == c)) {
            Some(c) => match c.grid() {
                Some((x, y)) => format!("{} ({x}, {y})", cell_name(c)),
                None => cell_name(c).to_string(),
            },
            None => tl("No Cell Selected").to_string(),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong());
        });
        ui.horizontal(|ui| {
            ui.label(tl("Filter"));
            let r = ui.add(egui::TextEdit::singleline(&mut self.objects.filter).desired_width(170.0));
            if self.in_objects && std::mem::take(&mut self.find) {
                r.request_focus();
            }
            self.objects.arrange(keep_object, cmp_objects);
            ui.label(RichText::new(format!("{} / {} {}", self.objects.view.len(), self.objects.rows.len(), tl("objects"))).weak());
        });
        let refs = self.refs(s);
        let picked = self.object;
        let mut hit = None;
        let marked = &self.marked;
        let List { rows, view, sort, reveal, .. } = &mut self.objects;
        look::list(ui, 20.0);
        egui::ScrollArea::horizontal().id_salt("objects_h").auto_shrink(false).show(ui, |ui| {
            let mut table = TableBuilder::new(ui).id_salt("cell_objects").striped(true).resizable(true).animate_scrolling(false).sense(egui::Sense::click());
            for (_, _, width) in OBJ_COLS {
                table = table.column(Column::initial(width).at_least(40.0).clip(true));
            }
            if std::mem::take(reveal)
                && let Some(i) = view.iter().position(|&i| Some(rows[i].form) == picked)
            {
                table = table.scroll_to_row(i, Some(egui::Align::Center));
            }
            table
                .header(20.0, |mut h| {
                    for (col, title, _) in OBJ_COLS {
                        h.col(|ui| header(ui, sort, col, tl(title)));
                    }
                })
                .body(|body| {
                    body.rows(18.0, view.len(), |mut tr| {
                        let i = tr.index();
                        let o = &rows[view[i]];
                        tr.set_selected(marked.contains(&o.form));
                        for (col, _, _) in OBJ_COLS {
                            tr.col(|ui| text_cell(ui, &object_text(o, col), o.state, false));
                        }
                        let r = tr.response();
                        // The menu is for all the chosen ones, if it is opened over one of them.
                        if r.clicked() || r.secondary_clicked() && !marked.contains(&o.form) {
                            hit = Some((i, r.clicked()));
                        }
                        if r.double_clicked() {
                            *action = Some(Action::View(o.form));
                        }
                        r.context_menu(|ui| object_menu(ui, s, o, if refs.contains(&o.form) { &refs } else { &[] }, action));
                    });
                });
        });
        if let Some((at, keys)) = hit {
            self.in_objects = true;
            let shown: Vec<GlobalId> = self.objects.view.iter().map(|&i| self.objects.rows[i].form).collect();
            let m = ui.input(|i| i.modifiers);
            self.object = click(&mut self.marked, self.object, &shown, at, keys && m.command, keys && m.shift);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(id: u32, edid: &str, kind: CellKind) -> CellRow {
        CellRow {
            form: GlobalId(id),
            edid: edid.into(),
            name: String::new(),
            kind,
            location: String::new(),
            owner: String::new(),
            state: RowState::Untouched,
            deleted: false,
        }
    }

    #[test]
    fn choosing_many() {
        let view = [5, 3, 9, 1].map(GlobalId);
        let mut m = BTreeSet::new();
        let mut lead = None;
        let mut go = |at, ctrl, shift| {
            lead = click(&mut m, lead, &view, at, ctrl, shift);
            (lead.map(|g| g.0), m.iter().map(|g| g.0).collect::<Vec<_>>())
        };
        assert_eq!(go(1, false, true), (Some(3), vec![3]));
        assert_eq!(go(3, false, true), (Some(3), vec![1, 3, 9]));
        assert_eq!(go(0, false, true), (Some(3), vec![3, 5]));
        assert_eq!(go(2, true, false), (Some(9), vec![3, 5, 9]));
        assert_eq!(go(2, true, false), (Some(3), vec![3, 5]));
        assert_eq!(go(2, false, false), (Some(9), vec![9]));
    }

    #[test]
    fn cells_filter_and_sort() {
        let world = GlobalId(0x3C);
        let at = |id, edid, x, y| cell(id, edid, CellKind::Exterior { world, x, y });
        let mut l: List<CellRow, u8, CellCol> = List::new(CellCol::Edid);
        l.read(0, || vec![at(1, "Zed", -3, 12), at(2, "abc", 10, 0), at(3, "", -3, 2)]);
        l.arrange(keep_cell, cmp_cells);
        assert_eq!(l.view, [1, 2, 0]);
        l.sort = (CellCol::Coords, false);
        l.arrange(keep_cell, cmp_cells);
        assert_eq!(l.view, [1, 0, 2]);
        l.filter = "-3, 12".into();
        l.arrange(keep_cell, cmp_cells);
        assert_eq!(l.view, [0]);
        l.filter = "wild".into();
        l.arrange(keep_cell, cmp_cells);
        assert_eq!(l.view, [2]);
        assert_eq!(cell_text(&l.rows[2], CellCol::Coords), "-3, 2");
    }

    #[test]
    fn object_texts() {
        let mut o = ObjectRow {
            form: GlobalId(0xABC),
            kind: ObjectKind::NavMesh { triangles: 12, island: true, auto: false },
            edid: String::new(),
            sig: Sig(*b"NAVM"),
            base: None,
            ownership: String::new(),
            lock: Some((50, true)),
            loc_ref_type: String::new(),
            persist_location: String::new(),
            disabled: true,
            leveled_item: String::new(),
            state: RowState::Override,
        };
        assert_eq!(object_text(&o, ObjCol::Edid), "NavMesh  (12 Tris ISLAND) *");
        assert_eq!(object_text(&o, ObjCol::Lock), "50 - Leveled");
        assert_eq!(object_text(&o, ObjCol::Disabled), "Y");
        o.sig = Sig(*b"MSTT");
        assert_eq!(object_text(&o, ObjCol::Type), "MovableStatic");
        assert!(keep_object(&o, "navmesh") && keep_object(&o, "abc") && !keep_object(&o, "chest"));
    }
}
